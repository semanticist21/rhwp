//! 계산식 토크나이저: 문자열 → 토큰 스트림

use super::evaluator::{stored_formula_references, TableContext};
use std::ops::Range;

/// 와일드카드 행을 나타내는 내부 센티널 값. 실제 행 번호(1부터 시작)와
/// 절대 충돌하지 않도록 0이 아닌 u32::MAX를 사용한다.
pub const WILDCARD_ROW: u32 = u32::MAX;

const MAX_FORMULA_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub enum Token {
    /// 읽을 수 없는 숫자·문자 또는 자원 상한 초과
    Invalid,
    /// 숫자 리터럴
    Number(f64),
    /// 셀 참조 (column_name, row_num) — 예: ("A", 1), ("AA", 3), ("?", 3)
    CellRef(String, u32),
    /// 함수 이름 (대문자)
    Function(String),
    /// 방향 지정자
    Direction(DirectionKind),
    /// 연산자
    Plus,
    Minus,
    Star,
    Slash,
    /// 구분자
    LParen,
    RParen,
    Comma,
    Colon,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum DirectionKind {
    Left,
    Right,
    Above,
    Below,
}

/// 새로 받은 식을 한/글이 읽는 글자로 바꾼다: `×`·`÷`는 `*`·`/`, 전각 기호·글자는 반각으로.
///
/// 한/글 12.30 계산식 창은 `=A1×B1`·`=A1÷B1`·`＝A1+B1`·`=A1－B1`에 "잘못된 계산식"을 쓴다. 뜻이
/// 하나뿐인 글자라 받되, 저장본은 한/글에서도 계산되도록 바꾼 식을 남긴다. 이미 문서에 든 식은
/// 한/글과 같은 결과를 내도록 바꾸지 않고 읽는다.
pub(crate) fn normalize_formula(input: &str) -> String {
    // 빈칸을 자르거나 글자를 줄이면 상한을 넘은 입력이 통과하므로, 그대로 넘겨 `tokenize`가 거절하게 한다.
    if input.len() > MAX_FORMULA_BYTES {
        return input.to_string();
    }
    input
        .trim()
        .chars()
        .map(|ch| match ch {
            '×' => '*',
            '÷' => '/',
            '−' => '-',
            '\u{3000}' => ' ',
            '\u{FF01}'..='\u{FF5E}' => char::from_u32(u32::from(ch) - 0xFEE0).unwrap_or(ch),
            _ => ch,
        })
        .collect()
}

/// 계산식 문자열을 토큰 스트림으로 변환한다.
/// 선행 '=' 또는 '@'는 제거한다.
pub fn tokenize(input: &str) -> Vec<Token> {
    let spans = tokenize_with_spans(input);
    spans.into_iter().map(|(token, _)| token).collect()
}

/// 토큰과 그 토큰이 `input`에서 차지하는 글자(char) 범위.
fn tokenize_with_spans(input: &str) -> Vec<(Token, Range<usize>)> {
    // 자유 입력은 WASM에서도 길이·토큰 수를 제한해 큰 할당과 깊은 AST를 막는다.
    if input.len() > MAX_FORMULA_BYTES {
        return vec![(Token::Invalid, 0..0)];
    }
    let chars: Vec<char> = input.trim_end().chars().collect();
    let len = chars.len();
    let mut tokens = Vec::new();
    let mut i = chars.iter().take_while(|ch| ch.is_whitespace()).count();
    if matches!(chars.get(i), Some('=' | '@')) {
        i += 1;
    }

    while i < len {
        let ch = chars[i];

        // 공백 건너뛰기
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if tokens.len() >= 1024 {
            return vec![(Token::Invalid, 0..0)];
        }

        // 숫자 (정수 또는 소수)
        if ch.is_ascii_digit() || (ch == '.' && i + 1 < len && chars[i + 1].is_ascii_digit()) {
            let start = i;
            while i < len && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            let num_str: String = chars[start..i].iter().collect();
            match num_str.parse::<f64>() {
                Ok(n) if n.is_finite() => tokens.push((Token::Number(n), start..i)),
                _ => return vec![(Token::Invalid, 0..0)],
            }
            continue;
        }

        // 알파벳 또는 '?': 셀 참조, 함수, 방향 지정자
        if ch.is_ascii_alphabetic() || ch == '?' {
            let start = i;
            while i < len
                && (chars[i].is_ascii_alphanumeric() || chars[i] == '?' || chars[i] == '_')
            {
                i += 1;
            }
            let word: String = chars[start..i].iter().collect();
            let upper = word.to_uppercase();

            // 방향 지정자
            match upper.as_str() {
                "LEFT" => {
                    tokens.push((Token::Direction(DirectionKind::Left), start..i));
                    continue;
                }
                "RIGHT" => {
                    tokens.push((Token::Direction(DirectionKind::Right), start..i));
                    continue;
                }
                "ABOVE" => {
                    tokens.push((Token::Direction(DirectionKind::Above), start..i));
                    continue;
                }
                "BELOW" => {
                    tokens.push((Token::Direction(DirectionKind::Below), start..i));
                    continue;
                }
                _ => {}
            }

            // 셀 참조: 한 글자 이상 열(A-Z, AA...) 또는 와일드카드 `?` + 행 숫자/`?`.
            // 뒤에 `(`가 오면 LOG10(...) 같은 함수 이름이므로 셀 참조로 오인하지 않는다.
            if chars[i..].iter().find(|ch| !ch.is_whitespace()) != Some(&'(') {
                let col_len = if upper.starts_with('?') {
                    1
                } else {
                    upper
                        .chars()
                        .take_while(|c| c.is_ascii_alphabetic())
                        .count()
                };
                if col_len > 0 && col_len < upper.len() {
                    let col: String = upper.chars().take(col_len).collect();
                    let rest: String = upper.chars().skip(col_len).collect();
                    let valid_col = col == "?" || col.chars().all(|c| c.is_ascii_alphabetic());
                    if valid_col && (rest.chars().all(|c| c.is_ascii_digit()) || rest == "?") {
                        // 행은 1부터 시작한다 (mydocs/plans/archives/task_370.md).
                        // 명시적 0행은 와일드카드와 구분해 0으로 둔다. 셀이 없는 주소라 넣을 때는 거절하고,
                        // 저장된 식을 다시 계산할 때는 없는 셀로 센다.
                        let row = if rest == "?" {
                            Some(WILDCARD_ROW)
                        } else {
                            match rest.parse::<u32>() {
                                Ok(WILDCARD_ROW) => None,
                                Ok(n) => Some(n),
                                Err(_) => None,
                            }
                        };
                        if let Some(row) = row {
                            tokens.push((Token::CellRef(col, row), start..i));
                            continue;
                        }
                    }
                }
            }

            // 단일 문자 셀 참조 + 뒤에 숫자가 오는 패턴 확인
            // 이미 단어에 포함됨 (예: A1)

            // 함수 이름 (다음 문자가 '(' 인지 확인)
            tokens.push((Token::Function(upper), start..i));
            continue;
        }

        // 연산자 및 구분자
        let token = match ch {
            '+' => Token::Plus,
            '-' => Token::Minus,
            '*' => Token::Star,
            '/' => Token::Slash,
            '(' => Token::LParen,
            ')' => Token::RParen,
            ',' => Token::Comma,
            ':' => Token::Colon,
            _ => return vec![(Token::Invalid, 0..0)],
        };
        tokens.push((token, i..i + 1));
        i += 1;
    }

    tokens
}

/// 셀이 없어진 주소를 옮길 0부터 센 행. 행의 수가 `u16`이라 표는 이 행(`A65536`)에 닿지 못한다.
const GONE_ROW: u16 = u16::MAX;

/// 표에서 셀이 시작하지 않는 행을 지울 때 식의 셀 주소가 같은 셀을 가리키게 고친 식. 고칠 것이 없으면 없다.
/// `ctx`는 지우기 전의 표와 식이 든 셀이고, `above`는 경계 번호마다 그 위에 남는 행의 수다. 범위는 남은 행으로 좁히고,
/// 지운 행만 가리키던 주소와 범위는 어느 표에도 없는 행(`GONE_ROW`)으로 옮긴다. 셀이 없던 자리는 옮겨도 셀이 없으므로
/// 다시 계산한 값과 오류가 모두 그대로고, 아래에 행을 더해도 되살아나지 않는다. 표 밖 주소와 읽을 수 없는 식은 그대로 둔다.
///
/// 지운 행의 자리는 모두 위에서 시작한 병합 셀이 덮는다. 범위로 자기 셀이나 서로 참조해 값을 내지 않는 식
/// (`refers_back`)은 범위를 그 병합 셀이 남은 가장 가까운 윗행으로 옮겨 참조를 지킨다. 그러지 않으면 오류나 멈춘 결과가
/// 그럴듯한 숫자로 바뀐다.
pub(crate) fn formula_after_row_removal(
    formula: &str,
    ctx: &TableContext,
    above: &[u16],
    refers_back: bool,
) -> Option<String> {
    stored_formula_references(formula, ctx, &|_, _| true).ok()?;
    let tokens = tokenize_with_spans(formula);
    let chars: Vec<char> = formula.chars().collect();
    let rows = ctx.row_count;
    // 남은 행은 제 번호, 지운 행은 바로 위에 남은 행의 번호.
    let kept_at_or_above = |row: usize| above[row + 1].saturating_sub(1);
    let row_of = |at: usize| match tokens.get(at) {
        Some((Token::CellRef(_, WILDCARD_ROW), _)) => Some(ctx.current_row),
        Some((Token::CellRef(_, row), _)) => (*row as usize).checked_sub(1),
        _ => None,
    };
    let rewritten = |at: usize, row: u16| {
        let (token, span) = &tokens[at];
        let text = &chars[span.clone()];
        if matches!(token, Token::CellRef(_, WILDCARD_ROW)) || row_of(at) >= Some(rows) {
            return text.iter().collect::<String>();
        }
        let column = text.iter().take_while(|ch| !ch.is_ascii_digit());
        format!("{}{}", column.collect::<String>(), u32::from(row) + 1)
    };
    let mut out = String::new();
    let mut copied = 0;
    let mut at = 0;
    while at < tokens.len() {
        let first = at;
        at += 1;
        let text = if let Some(start) = row_of(first) {
            let end = match tokens.get(at) {
                Some((Token::Colon, _)) => {
                    at += 2;
                    row_of(at - 1)?
                }
                _ => start,
            };
            let (low, high) = (start.min(end), start.max(end).min(rows - 1));
            let gone = low > high || above[low] == above[high + 1];
            let range = at - first > 1;
            let place = |row: usize| match row {
                _ if row >= rows || gone && !(refers_back && range) => GONE_ROW,
                _ if row == low && !refers_back => above[low],
                _ => kept_at_or_above(row),
            };
            let mut text = rewritten(first, place(start));
            if range {
                text = format!("{text}:{}", rewritten(at - 1, place(end)));
            }
            text
        } else {
            // 바로 아래 행이 없어지면 식이 든 병합 셀이 그 행을 덮고 있었다. `BELOW`는 새 표에서 자기 셀을 빼므로 자기
            // 행부터 끝까지의 범위로 쓴다.
            let next = ctx.current_row + 1;
            if !refers_back
                || !matches!(tokens[first].0, Token::Direction(DirectionKind::Below))
                || next >= rows
                || above[next] < above[next + 1]
            {
                continue;
            }
            format!("?{}:?{}", above[next], above[rows])
        };
        out.extend(&chars[copied..tokens[first].1.start]);
        out.push_str(&text);
        copied = tokens[at - 1].1.end;
    }
    out.extend(&chars[copied..]);
    (out != formula).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::super::evaluator::evaluate_formula_in_table;
    use super::*;

    #[test]
    fn test_simple_number() {
        let tokens = tokenize("=123");
        assert_eq!(tokens, vec![Token::Number(123.0)]);
    }

    #[test]
    fn test_cell_ref() {
        let tokens = tokenize("=A1+B3");
        assert_eq!(
            tokens,
            vec![
                Token::CellRef("A".into(), 1),
                Token::Plus,
                Token::CellRef("B".into(), 3),
            ]
        );
    }

    #[test]
    fn test_function_call() {
        let tokens = tokenize("=SUM(A1:B5)");
        assert_eq!(
            tokens,
            vec![
                Token::Function("SUM".into()),
                Token::LParen,
                Token::CellRef("A".into(), 1),
                Token::Colon,
                Token::CellRef("B".into(), 5),
                Token::RParen,
            ]
        );
    }

    #[test]
    fn test_direction() {
        let tokens = tokenize("=sum(left)");
        assert_eq!(
            tokens,
            vec![
                Token::Function("SUM".into()),
                Token::LParen,
                Token::Direction(DirectionKind::Left),
                Token::RParen,
            ]
        );
    }

    #[test]
    fn test_complex_formula() {
        let tokens = tokenize("=a1+(b3-3)*2+sum(a1:b5,avg(c3,e5-3))");
        assert!(tokens.len() > 10);
        assert_eq!(tokens[0], Token::CellRef("A".into(), 1));
        assert_eq!(tokens[1], Token::Plus);
    }

    #[test]
    fn test_wildcard() {
        let tokens = tokenize("=SUM(?1:?3)");
        assert_eq!(
            tokens,
            vec![
                Token::Function("SUM".into()),
                Token::LParen,
                Token::CellRef("?".into(), 1),
                Token::Colon,
                Token::CellRef("?".into(), 3),
                Token::RParen,
            ]
        );
    }

    #[test]
    fn test_at_prefix() {
        let tokens = tokenize("@SUM(A1:A5)");
        assert_eq!(tokens[0], Token::Function("SUM".into()));
    }

    #[test]
    fn addresses_follow_removed_rows() {
        // 여섯 행 가운데 둘째·다섯째 행(0부터 1·4)이 없어진다.
        let above = [0, 1, 1, 2, 3, 3, 4];
        for (formula, want) in [
            ("=A4+B4", Some("=A3+B3")),
            (" = a6 * 2 ", Some(" = a4 * 2 ")),
            ("=SUM(A1:C1)", None),
            // 범위 끝이 지운 행이면 남은 행으로 좁힌다.
            ("=SUM(A2:A5)", Some("=SUM(A2:A3)")),
            ("=SUM(A5:A2)", Some("=SUM(A3:A2)")),
            ("=SUM(?1:?6)+A?", Some("=SUM(?1:?4)+A?")),
            ("=SUM(A?:A3)", Some("=SUM(A?:A2)")),
            ("=A2+A3", Some("=A65536+A2")),
            // 함수 이름·방향·표 밖 주소·읽을 수 없는 식은 그대로다.
            ("=LOG10(A6)+SUM(ABOVE)", Some("=LOG10(A4)+SUM(ABOVE)")),
            ("=A7", None),
            ("=A6#", None),
            // 읽지 못하던 식은 읽을 수 있게 되지 않는다.
            ("=Z2", Some("=Z65536")),
            ("=MIN(Z2,A3)", Some("=MIN(Z65536,A2)")),
            ("=A2:A2", Some("=A65536:A65536")),
            ("=ABS(A5:A5)", Some("=ABS(A65536:A65536)")),
            // 지운 행만 가리키던 주소와 범위는 어느 표에도 없는 행으로 옮긴다.
            (
                "=SUM(A2:C2)+PRODUCT(A5:C5)",
                Some("=SUM(A65536:C65536)+PRODUCT(A65536:C65536)"),
            ),
            ("=SUM(A3:C9)+MAX(C9:A5)", Some("=SUM(A2:C9)+MAX(C9:A4)")),
            ("=PRODUCT(A2,B3)", Some("=PRODUCT(A65536,B2)")),
            ("=PRODUCT(A2:B2, B3)", Some("=PRODUCT(A65536:B65536, B2)")),
            ("=avg(B3, A2, A5, C6)", Some("=avg(B2, A65536, A65536, C4)")),
            ("=COUNT(B1,A2)*2", Some("=COUNT(B1,A65536)*2")),
            (
                "=MAX((A2),+A5,-A2,B4)",
                Some("=MAX((A65536),+A65536,-A65536,B3)"),
            ),
            (
                "=MIN(A2+1,SUM(A5,A3))",
                Some("=MIN(A65536+1,SUM(A65536,A2))"),
            ),
            ("=SUM(A2:A2,B3)", Some("=SUM(A65536:A65536,B2)")),
            ("=SUM(A2,A5:C5)", Some("=SUM(A65536,A65536:C65536)")),
            (
                "=MIN(A2, A5)+MAX(A2)",
                Some("=MIN(A65536, A65536)+MAX(A65536)"),
            ),
            ("=SUM(A2)", Some("=SUM(A65536)")),
            ("=+count((a5))", Some("=+count((a65536))")),
            ("=PRODUCT(+B2)", Some("=PRODUCT(+B65536)")),
            ("=MAX(A3)", Some("=MAX(A2)")),
            (
                "=COUNT(A2)+AVG(A2:C2)+PRODUCT(A5,A2)",
                Some("=COUNT(A65536)+AVG(A65536:C65536)+PRODUCT(A65536,A65536)"),
            ),
        ] {
            let ctx = TableContext {
                row_count: 6,
                col_count: 3,
                current_row: 5,
                current_col: 0,
            };
            let got = formula_after_row_removal(formula, &ctx, &above, false);
            assert_eq!(
                got.as_deref(),
                want.filter(|want| *want != formula),
                "{formula}"
            );
            // 지운 행의 셀에는 값이 없다. 고친 식의 값이나 오류가 고치기 전과 같다.
            let value = |col: usize, row: usize| Some((row * 10 + col + 2) as f64);
            let kept = [0, 2, 3, 5];
            let before = evaluate_formula_in_table(
                formula,
                &ctx,
                &|col, row| kept.contains(&row).then(|| value(col, row)).flatten(),
                &|_, _, _| false,
                &|col, row| col < 3 && kept.contains(&row),
            );
            let after_ctx = TableContext {
                row_count: 4,
                current_row: 3,
                ..ctx
            };
            let after = evaluate_formula_in_table(
                got.as_deref().unwrap_or(formula),
                &after_ctx,
                &|col, row| value(col, kept[row]),
                &|_, _, _| false,
                &|col, row| col < 3 && row < 4,
            );
            let [before, after] = [before, after].map(|value| value.map(|(value, _)| value));
            assert_eq!(before, after, "{formula} 값");
        }
        // 값을 내지 않는 식은 지운 행의 자리를 덮던 윗행의 병합 셀을 계속 참조한다. 식은 0부터 0·3행에 있다.
        for (current_row, formula, want) in [
            (0, "=SUM(A2:A3)", "=SUM(A1:A2)"),
            (0, "=A2+A3", "=A65536+A2"),
            (0, "=SUM(A2,A2:A3)", "=SUM(A65536,A1:A2)"),
            (0, "=SUM(BELOW)", "=SUM(?1:?4)"),
            (3, "=SUM(A3:B5)+SUM(BELOW)", "=SUM(A2:B3)+SUM(?3:?4)"),
            (3, "=SUM(A5:A5,ABOVE)", "=SUM(A3:A3,ABOVE)"),
        ] {
            let ctx = TableContext {
                row_count: 6,
                col_count: 3,
                current_row,
                current_col: 0,
            };
            let got = formula_after_row_removal(formula, &ctx, &above, true);
            assert_eq!(got.as_deref(), Some(want), "{formula}");
        }
    }
}
