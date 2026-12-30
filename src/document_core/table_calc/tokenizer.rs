//! 계산식 토크나이저: 문자열 → 토큰 스트림

use super::evaluator::{formula_references, is_list_function, only_cell_is_missing, TableContext};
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
                        // 명시적 0행은 와일드카드와 혼동하지 않고 함수 이름 경로로 넘긴다.
                        let row = if rest == "?" {
                            Some(WILDCARD_ROW)
                        } else {
                            match rest.parse::<u32>() {
                                Ok(0 | WILDCARD_ROW) => None,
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

/// 표에서 셀이 시작하지 않는 행을 지울 때 식의 셀 주소가 같은 셀을 가리키게 고친 식. 고칠 것이 없으면 없다.
/// `ctx`는 지우기 전의 표와 식이 든 셀이고, `above`는 경계 번호마다 그 위에 남는 행의 수다. 지운 행에는 값이
/// 없었으므로 범위는 남은 행으로 좁히고, 지운 행만 가리키던 주소는 0으로 쓴다. 인수를 여럿 받아 빈 셀을 건너뛰는 함수(SUM·AVG 등)의
/// 인수면 그 인수를 뺀다. 표 밖 주소처럼 읽을 수 없던 식은 그대로 두어, 다시 계산한 값과 오류가 모두 그대로다.
///
/// 지운 행의 자리는 모두 위에서 시작한 병합 셀이 덮는다. 자기 셀이나 서로 참조하는 식이어서 값을 내지 않는
/// 식(`refers_back`)은 주소를 그 병합 셀이 남은 가장 가까운 윗행으로 옮겨 참조를 지킨다. 주소를 빼면 오류나 멈춘
/// 결과가 그럴듯한 숫자로 바뀐다.
pub(crate) fn formula_after_row_removal(
    formula: &str,
    ctx: &TableContext,
    above: &[u16],
    refers_back: bool,
) -> Option<String> {
    formula_references(formula, ctx).ok()?;
    let tokens = tokenize_with_spans(formula);
    let chars: Vec<char> = formula.chars().collect();
    // 남은 행은 제 번호, 지운 행은 바로 위에 남은 행의 번호.
    let kept_at_or_above = |row: usize| above[row + 1].saturating_sub(1);
    let row_of = |at: usize| match tokens.get(at) {
        Some((Token::CellRef(_, WILDCARD_ROW), _)) => Some(ctx.current_row),
        Some((Token::CellRef(_, row), _)) => Some(*row as usize - 1),
        _ => None,
    };
    let rewritten = |at: usize, row: u16| {
        let (token, span) = &tokens[at];
        let text = &chars[span.clone()];
        if matches!(token, Token::CellRef(_, WILDCARD_ROW)) {
            return text.iter().collect::<String>();
        }
        let column = text.iter().take_while(|ch| !ch.is_ascii_digit());
        format!("{}{}", column.collect::<String>(), row + 1)
    };
    // 없어진 셀 하나만 받은 함수는 한컴처럼 오류여야 한다. 표 바로 아래의 없는 행을 가리키게 한다.
    if !refers_back && only_cell_is_missing(formula, ctx, &|_, row| above[row] < above[row + 1]) {
        let at = (tokens.iter()).position(|(token, _)| matches!(token, Token::CellRef(..)))?;
        let past_end = rewritten(at, above[ctx.row_count]);
        let mut moved = chars.clone();
        moved.splice(tokens[at].1.clone(), past_end.chars());
        return (moved != chars).then(|| moved.into_iter().collect());
    }
    let span =
        |tokens_in: &Range<usize>| tokens[tokens_in.start].1.start..tokens[tokens_in.end - 1].1.end;
    let mut edits: Vec<(Range<usize>, String)> = Vec::new();
    // 인수가 빠지는 함수마다 (함수 이름 토큰, 인수들, 빠지는 인수 번호들).
    let mut calls: Vec<(usize, Vec<Range<usize>>, Vec<usize>)> = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        let first = at;
        at += 1;
        let Some(start) = row_of(first) else {
            // 바로 아래 행이 없어지면 식이 든 병합 셀이 그 행을 덮고 있었다. `BELOW`는 새 표에서 자기 셀을 빼므로 자기
            // 행부터 끝까지의 범위로 쓴다.
            let next = ctx.current_row + 1;
            if refers_back
                && matches!(tokens[first].0, Token::Direction(DirectionKind::Below))
                && next < ctx.row_count
                && above[next] == above[next + 1]
            {
                let text = format!("?{}:?{}", above[next], above[ctx.row_count]);
                edits.push((span(&(first..at)), text));
            }
            continue;
        };
        let end = match tokens.get(at) {
            Some((Token::Colon, _)) => {
                at += 2;
                row_of(at - 1)?
            }
            _ => start,
        };
        let (low, high) = (start.min(end), start.max(end));
        let (top, below) = (above[low], above[high + 1]);
        if top < below || refers_back {
            let place = |row: usize| match row == low && !refers_back {
                true => top,
                false => kept_at_or_above(row),
            };
            let mut text = rewritten(first, place(start));
            if at - first > 1 {
                text = format!("{text}:{}", rewritten(at - 1, place(end)));
            }
            edits.push((span(&(first..at)), text));
            continue;
        }
        match skipping_call(&tokens, first..at) {
            Some((name, args, gone)) => match calls.iter_mut().find(|call| call.0 == name) {
                Some(call) => call.2.push(gone),
                None => calls.push((name, args, vec![gone])),
            },
            None if at - first == 1 => edits.push((span(&(first..at)), "0".to_string())),
            // 함수 인수가 아닌 범위는 오류다. 남은 행의 범위로 바꾸어도 오류다.
            None => {
                let row = top.min(above[above.len() - 1] - 1);
                let text = format!("{}:{}", rewritten(first, row), rewritten(at - 1, row));
                edits.push((span(&(first..at)), text));
            }
        }
    }
    for (name, args, gone) in calls {
        let whole = |value: &str| {
            let close = args[args.len() - 1].end;
            (span(&(name..close + 1)), value.to_string())
        };
        match &tokens[name].0 {
            _ if gone.len() < args.len() => {
                let kept = (0..args.len()).find(|arg| !gone.contains(arg)).unwrap_or(0);
                edits.extend(gone.into_iter().map(|arg| {
                    let taken = if arg < kept {
                        span(&args[arg]).start..span(&args[arg + 1]).start
                    } else {
                        span(&args[arg - 1]).end..span(&args[arg]).end
                    };
                    (taken, String::new())
                }));
            }
            // 셀 값이 하나도 없는 MIN·MAX는 오류다.
            Token::Function(function) if matches!(function.as_str(), "MIN" | "MAX") => {
                edits.push((
                    span(&args[0]).start..span(&args[args.len() - 1]).end,
                    String::new(),
                ));
            }
            Token::Function(function) if function == "PRODUCT" => edits.push(whole("1")),
            _ => edits.push(whole("0")),
        }
    }
    edits.sort_by_key(|(span, _)| span.start);
    let mut out = String::new();
    let mut copied = 0;
    for (span, text) in edits {
        out.extend(&chars[copied..span.start]);
        out.push_str(&text);
        copied = span.end;
    }
    out.extend(&chars[copied..]);
    (out != formula).then_some(out)
}

/// 토큰 `address`(셀 주소나 범위)가 빈 셀을 건너뛰는 함수의 인수 하나를 통째로 이루면 (함수 이름 토큰, 인수들,
/// 그 인수 번호). 식은 읽을 수 있는 식이어야 한다.
fn skipping_call(
    tokens: &[(Token, Range<usize>)],
    address: Range<usize>,
) -> Option<(usize, Vec<Range<usize>>, usize)> {
    let token = |at: usize| tokens.get(at).map(|(token, _)| token);
    let opens_call = |at: usize| matches!(token(at.wrapping_sub(1)), Some(Token::Function(_)));
    // 주소만 감싼 괄호와 앞에 붙은 + 부호는 값을 바꾸지 않는다.
    let Range { mut start, mut end } = address;
    loop {
        let before = start.wrapping_sub(1);
        let sign = matches!(
            token(before.wrapping_sub(1)),
            Some(Token::LParen | Token::Comma | Token::Plus)
        );
        match (token(before), token(end)) {
            (Some(Token::Plus), _) if sign => start = before,
            (Some(Token::LParen), Some(Token::RParen)) if !opens_call(before) => {
                (start, end) = (before, end + 1);
            }
            _ => break,
        }
    }
    // 둘러싼 괄호를 찾는다.
    let mut depth = 0;
    let open = (0..start).rev().find(|&at| {
        match token(at) {
            Some(Token::RParen) => depth += 1,
            Some(Token::LParen) if depth == 0 => return true,
            Some(Token::LParen) => depth -= 1,
            _ => {}
        }
        false
    })?;
    let name = open.checked_sub(1)?;
    let Some(Token::Function(function)) = token(name) else {
        return None;
    };
    if !is_list_function(function) {
        return None;
    }
    let mut args = Vec::new();
    let mut from = open + 1;
    for at in open + 1..tokens.len() {
        match token(at) {
            Some(Token::LParen) => depth += 1,
            Some(Token::Comma) if depth == 0 => {
                args.push(from..at);
                from = at + 1;
            }
            Some(Token::RParen) if depth == 0 => {
                args.push(from..at);
                break;
            }
            Some(Token::RParen) => depth -= 1,
            _ => {}
        }
    }
    let gone = args.iter().position(|arg| *arg == (start..end))?;
    Some((name, args, gone))
}

#[cfg(test)]
mod tests {
    use super::super::evaluator::evaluate_formula;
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
            ("=A2+A3", Some("=0+A2")),
            // 함수 이름·방향·표 밖 주소·읽을 수 없는 식은 그대로다.
            ("=LOG10(A6)+SUM(ABOVE)", Some("=LOG10(A4)+SUM(ABOVE)")),
            ("=A7", None),
            ("=A6#", None),
            // 읽지 못하던 식은 읽을 수 있게 되지 않는다.
            ("=Z2", None),
            ("=MIN(Z2,A3)", None),
            ("=A2:A2", Some("=A2:A2")),
            ("=ABS(A5:A5)", Some("=ABS(A4:A4)")),
            // 빈 셀을 건너뛰는 함수는 인수를 뺀다.
            ("=PRODUCT(A2,B3)", Some("=PRODUCT(B2)")),
            ("=PRODUCT(A2:B2, B3)", Some("=PRODUCT(B2)")),
            ("=avg(B3, A2, A5, C6)", Some("=avg(B2, C4)")),
            ("=COUNT(B1,A2)*2", Some("=COUNT(B1)*2")),
            ("=MAX((A2),+A5,-A2,B4)", Some("=MAX(-0,B3)")),
            ("=MIN(A2+1,SUM(A5,A3))", Some("=MIN(0+1,SUM(A2))")),
            ("=SUM(A2:A2,B3)", Some("=SUM(B2)")),
            ("=SUM(A2,A5:C5)", Some("=0")),
            ("=MIN(A2, A5)+MAX(A2)", Some("=MIN()+MAX()")),
            // 없어진 셀 하나만 받은 식은 표 아래의 없는 행을 가리켜 오류가 된다.
            ("=SUM(A2)", Some("=SUM(A5)")),
            ("=+count((a5))", Some("=+count((a5))")),
            ("=PRODUCT(+B2)", Some("=PRODUCT(+B5)")),
            ("=MAX(A3)", Some("=MAX(A2)")),
            ("=COUNT(A2)+AVG(A2:C2)+PRODUCT(A5,A2)", Some("=0+0+1")),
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
            let missing = only_cell_is_missing(formula, &ctx, &|_, row| kept.contains(&row));
            let before = evaluate_formula(formula, &ctx, &|col, row| {
                kept.contains(&row).then(|| value(col, row)).flatten()
            })
            .ok()
            .filter(|_| !missing);
            let after_ctx = TableContext {
                row_count: 4,
                current_row: 3,
                ..ctx
            };
            let after = evaluate_formula(
                got.as_deref().unwrap_or(formula),
                &after_ctx,
                &|col, row| value(col, kept[row]),
            );
            assert_eq!(before, after.ok(), "{formula} 값");
        }
        // 값을 내지 않는 식은 지운 행의 자리를 덮던 윗행의 병합 셀을 계속 참조한다. 식은 0부터 0·3행에 있다.
        for (current_row, formula, want) in [
            (0, "=SUM(A2:A3)", "=SUM(A1:A2)"),
            (0, "=A2+A3", "=A1+A2"),
            (0, "=SUM(A2,A3)", "=SUM(A1,A2)"),
            (0, "=sqrt(B2)", "=sqrt(B1)"),
            (0, "=SUM(BELOW)", "=SUM(?1:?4)"),
            (3, "=SUM(A3:B5)+SUM(BELOW)", "=SUM(A2:B3)+SUM(?3:?4)"),
            (3, "=SUM(A5,ABOVE)", "=SUM(A3,ABOVE)"),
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
