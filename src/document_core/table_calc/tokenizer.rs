//! 계산식 토크나이저: 문자열 → 토큰 스트림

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
    // 자유 입력은 WASM에서도 길이·토큰 수를 제한해 큰 할당과 깊은 AST를 막는다.
    if input.len() > MAX_FORMULA_BYTES {
        return vec![Token::Invalid];
    }
    let s = input.trim();
    let s = if s.starts_with('=') || s.starts_with('@') {
        &s[1..]
    } else {
        s
    };

    let chars: Vec<char> = s.chars().collect();
    let len = chars.len();
    let mut tokens = Vec::new();
    let mut i = 0;

    while i < len {
        let ch = chars[i];

        // 공백 건너뛰기
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if tokens.len() >= 1024 {
            return vec![Token::Invalid];
        }

        // 숫자 (정수 또는 소수)
        if ch.is_ascii_digit() || (ch == '.' && i + 1 < len && chars[i + 1].is_ascii_digit()) {
            let start = i;
            while i < len && (chars[i].is_ascii_digit() || chars[i] == '.') {
                i += 1;
            }
            let num_str: String = chars[start..i].iter().collect();
            match num_str.parse::<f64>() {
                Ok(n) if n.is_finite() => tokens.push(Token::Number(n)),
                _ => return vec![Token::Invalid],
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
                    tokens.push(Token::Direction(DirectionKind::Left));
                    continue;
                }
                "RIGHT" => {
                    tokens.push(Token::Direction(DirectionKind::Right));
                    continue;
                }
                "ABOVE" => {
                    tokens.push(Token::Direction(DirectionKind::Above));
                    continue;
                }
                "BELOW" => {
                    tokens.push(Token::Direction(DirectionKind::Below));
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
                            tokens.push(Token::CellRef(col, row));
                            continue;
                        }
                    }
                }
            }

            // 단일 문자 셀 참조 + 뒤에 숫자가 오는 패턴 확인
            // 이미 단어에 포함됨 (예: A1)

            // 함수 이름 (다음 문자가 '(' 인지 확인)
            tokens.push(Token::Function(upper));
            continue;
        }

        // 연산자 및 구분자
        match ch {
            '+' => tokens.push(Token::Plus),
            '-' => tokens.push(Token::Minus),
            '*' => tokens.push(Token::Star),
            '/' => tokens.push(Token::Slash),
            '(' => tokens.push(Token::LParen),
            ')' => tokens.push(Token::RParen),
            ',' => tokens.push(Token::Comma),
            ':' => tokens.push(Token::Colon),
            _ => return vec![Token::Invalid],
        }
        i += 1;
    }

    tokens
}

#[cfg(test)]
mod tests {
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
}
