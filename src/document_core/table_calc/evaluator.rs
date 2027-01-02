//! 계산식 평가기: AST → 숫자 결과

use super::parser::{parse_formula, BinOpKind, FormulaNode};
use super::tokenizer::{DirectionKind, WILDCARD_ROW};
use crate::model::table::MAX_TABLE_GRID_CELLS;
use std::collections::BTreeSet;

/// 셀 값 조회 함수 타입
/// (col_index: 0-based, row_index: 0-based) → Option<f64>
pub type CellValueFn<'a> = &'a dyn Fn(usize, usize) -> Option<f64>;

/// 셀의 계산식이 주어진 방향 지정자를 쓰는지 묻는 함수 타입
/// (col_index: 0-based, row_index: 0-based, 방향) → bool
pub type SameDirectionFn<'a> = &'a dyn Fn(usize, usize, DirectionKind) -> bool;

/// 0으로 나눈 계산식의 오류. 한/글 12.30은 이런 셀에 "잘못된 계산식"을 쓴다.
pub(crate) const DIVIDE_BY_ZERO: &str = "0으로 나눌 수 없음";
/// 결과가 유한한 숫자가 아닌 계산식(SQRT(-1)·LN(0) 등)의 오류.
pub(crate) const NOT_FINITE: &str = "계산 결과가 유한한 숫자가 아닙니다";

/// 그 자리에서 시작하는 셀이 없는 주소를 하나로 가리킨 식의 오류. 한글 2024는 행을 지웠거나 합친 셀에 덮였거나 표 밖인
/// 주소가 혼자(`=SUM(A4)`)든 인수 가운데(`=SUM(A2,B4)`)든 식 안(`=A2+A3`, `=ABS(A2)`)이든 "잘못된 계산식"을 쓴다.
pub(crate) const MISSING_CELL: &str = "계산식이 가리키는 셀이 없습니다";

/// 구문·참조는 맞지만 값을 낼 수 없는 계산식인가. 한/글 12.30은 1/0·MOD(5,0)·SQRT(-1)·LN(0)·
/// ASIN(2)를 모두 셀에 "잘못된 계산식"으로 쓴다.
pub(crate) fn is_invalid_result_error(error: &str) -> bool {
    error == DIVIDE_BY_ZERO || error == NOT_FINITE || error == MISSING_CELL
}

/// 인수를 여럿 받는 함수인가.
fn is_list_function(name: &str) -> bool {
    matches!(
        name,
        "SUM" | "AVERAGE" | "AVG" | "PRODUCT" | "MIN" | "MAX" | "COUNT"
    )
}

/// 표에 든 식을 읽을 때 (열, 행)에서 시작하는 셀이 있는가. 없으면(`None`) 새로 치는 식처럼 표 밖 셀
/// 하나를 가리킨 주소를 거절한다.
type CellExistsFn<'a> = &'a dyn Fn(usize, usize) -> bool;

/// 평가 중 셀을 읽는 두 함수와 함수 결과 반올림 여부.
struct Cells<'a> {
    value: CellValueFn<'a>,
    same_direction: SameDirectionFn<'a>,
    exists: Option<CellExistsFn<'a>>,
    round: bool,
}

/// 표 정보
pub struct TableContext {
    /// 행 수
    pub row_count: usize,
    /// 열 수
    pub col_count: usize,
    /// 현재 셀 위치 (계산식이 입력된 셀)
    pub current_row: usize,
    pub current_col: usize,
}

/// 계산식 문자열을 평가하여 결과를 반환한다.
///
/// # Arguments
/// * `formula` - 계산식 문자열 (예: "=SUM(A1:A5)+B3*2")
/// * `ctx` - 표 정보 (행/열 수, 현재 셀)
/// * `get_cell` - 셀 값 조회 함수 (col, row) → Option<f64>
pub fn evaluate_formula(
    formula: &str,
    ctx: &TableContext,
    get_cell: CellValueFn,
) -> Result<f64, String> {
    evaluate_formula_with_cells(formula, ctx, get_cell, None).map(|(result, _)| result)
}

/// 같은 AST에서 모든 분기의 참조를 확인하고 결과와 0-based (열, 행) 목록을 반환한다. `exists`를 주면 합쳐져 덮인 셀을
/// 하나로 가리킨 식은 계산식 넣기처럼 `MISSING_CELL`이고, 표 밖 셀 하나를 가리킨 식은 거절한다.
pub(crate) fn evaluate_formula_with_cells(
    formula: &str,
    ctx: &TableContext,
    get_cell: CellValueFn,
    exists: Option<CellExistsFn>,
) -> Result<(f64, Vec<(usize, usize)>), String> {
    if exists.is_some() {
        formula_references(formula, ctx)?;
    }
    evaluate(
        formula,
        ctx,
        &Cells {
            value: get_cell,
            same_direction: &|_, _, _| false,
            exists,
            round: false,
        },
    )
}

/// 한/글 계산식 필드의 평가. 함수 결과를 소수 여섯째 자리로 맞춘 뒤 다음 연산에 쓰고(한/글 12.30:
/// SQRT(2)*1000000000=1,414,214,000, SUM(0.1234567,0)*10=1.23457, ABS(-1/3)*3=0.999999), 방향
/// 평균(AVG(LEFT) 등)은 같은 방향 계산식이 든 셀을 뺀다. 한/글 12.30: 가로 합계 옆 가로 평균은 합계
/// 칸을, 세로 곱 아래 세로 평균은 곱 칸을 빼고, 다른 방향(SUM(ABOVE))·방향 없는 식(=A5+B5,
/// SUM(A13:B13))·범위 평균(AVG(A6:C6))은 넣는다.
pub(crate) fn evaluate_formula_in_table(
    formula: &str,
    ctx: &TableContext,
    get_cell: CellValueFn,
    same_direction: SameDirectionFn,
    exists: CellExistsFn,
) -> Result<(f64, Vec<(usize, usize)>), String> {
    evaluate(
        formula,
        ctx,
        &Cells {
            value: get_cell,
            same_direction,
            exists: Some(exists),
            round: true,
        },
    )
}

/// 식이 참조하는 0-based (열, 행).
#[derive(Default)]
pub(crate) struct References {
    pub(crate) cells: Vec<(usize, usize)>,
    /// 셀이 없는 주소를 하나로 가리켜 값을 낼 수 없는가(`MISSING_CELL`).
    pub(crate) missing: bool,
}

/// 새로 치는 계산식이 참조하는 0-based (열, 행) 목록. 값은 계산하지 않고, 표 밖 셀 하나를 가리킨 주소는 거절한다.
pub(crate) fn formula_references(
    formula: &str,
    ctx: &TableContext,
) -> Result<Vec<(usize, usize)>, String> {
    parse_with_references(formula, ctx, None).map(|(_, references)| references.cells)
}

/// 표에 든 계산식의 참조. 범위는 표 안까지만 읽고, 셀이 없는 주소를 하나로 가리키면 `missing`이다.
pub(crate) fn stored_formula_references(
    formula: &str,
    ctx: &TableContext,
    exists: CellExistsFn,
) -> Result<References, String> {
    parse_with_references(formula, ctx, Some(exists)).map(|(_, references)| references)
}

fn parse_with_references(
    formula: &str,
    ctx: &TableContext,
    exists: Option<CellExistsFn>,
) -> Result<(FormulaNode, References), String> {
    if ctx.current_row >= ctx.row_count || ctx.current_col >= ctx.col_count {
        return Err("결과 셀이 표 범위 밖에 있습니다".into());
    }
    let ast = parse_formula(formula).ok_or_else(|| "수식 파싱 실패".to_string())?;
    let mut cells = BTreeSet::new();
    let mut count = 0;
    let mut missing = false;
    collect_references(&ast, ctx, exists, &mut cells, &mut count, &mut missing)?;
    let cells = cells.into_iter().map(|(row, col)| (col, row)).collect();
    Ok((ast, References { cells, missing }))
}

fn evaluate(
    formula: &str,
    ctx: &TableContext,
    get_cell: &Cells,
) -> Result<(f64, Vec<(usize, usize)>), String> {
    let (ast, references) = parse_with_references(formula, ctx, get_cell.exists)?;
    if references.missing {
        return Err(MISSING_CELL.into());
    }
    let result = eval_node(&ast, ctx, get_cell)?;
    if !result.is_finite() {
        return Err(NOT_FINITE.into());
    }
    Ok((result, references.cells))
}

fn collect_references(
    node: &FormulaNode,
    ctx: &TableContext,
    exists: Option<CellExistsFn>,
    cells: &mut BTreeSet<(usize, usize)>,
    count: &mut usize,
    missing: &mut bool,
) -> Result<(), String> {
    match node {
        // 0행에는 셀이 없다. 한글 2024는 표에 든 `=A0+1`을 다시 계산할 때 "잘못된 계산식"을 쓴다.
        FormulaNode::CellRef { row: 0, .. } if exists.is_some() => *missing = true,
        FormulaNode::CellRef { col, row } if exists.is_some() => {
            let at = cell_address(col, *row, ctx)?;
            if exists.is_some_and(|exists| exists(at.0, at.1)) {
                *count += 1;
                cells.insert((at.1, at.0));
            } else {
                *missing = true;
            }
        }
        FormulaNode::CellRef { .. } | FormulaNode::Range { .. } | FormulaNode::Direction(_) => {
            let refs = collect_cells(node, ctx)?;
            // 중복 범위를 반복한 식도 기존 그리드 상한보다 많은 좌표를 순회하지 않는다.
            *count = count
                .checked_add(refs.len())
                .filter(|n| *n <= MAX_TABLE_GRID_CELLS)
                .ok_or_else(|| "계산식의 참조 셀이 너무 많습니다".to_string())?;
            cells.extend(refs.into_iter().map(|(col, row)| (row, col)));
        }
        FormulaNode::BinOp { left, right, .. } => {
            collect_references(left, ctx, exists, cells, count, missing)?;
            collect_references(right, ctx, exists, cells, count, missing)?;
        }
        FormulaNode::Negate(inner) => {
            collect_references(inner, ctx, exists, cells, count, missing)?
        }
        FormulaNode::FuncCall { name, args } => {
            validate_function_args(name, args.len())?;
            // IF에서 선택되지 않은 분기도 앱의 셀 보호 검증에 필요한 참조를 반환한다.
            for arg in args {
                collect_references(arg, ctx, exists, cells, count, missing)?;
            }
        }
        FormulaNode::Number(_) => {}
    }
    Ok(())
}

fn eval_node(node: &FormulaNode, ctx: &TableContext, get_cell: &Cells) -> Result<f64, String> {
    match node {
        FormulaNode::Number(n) => Ok(*n),

        FormulaNode::CellRef { col, row } => {
            let (c, r) = resolve_cell_ref(col, *row, ctx)?;
            Ok((get_cell.value)(c, r).unwrap_or(0.0))
        }

        FormulaNode::Negate(inner) => Ok(-eval_node(inner, ctx, get_cell)?),

        FormulaNode::BinOp { op, left, right } => {
            let l = eval_node(left, ctx, get_cell)?;
            let r = eval_node(right, ctx, get_cell)?;
            match op {
                BinOpKind::Add => Ok(l + r),
                BinOpKind::Sub => Ok(l - r),
                BinOpKind::Mul => Ok(l * r),
                BinOpKind::Div => {
                    if r == 0.0 {
                        Err(DIVIDE_BY_ZERO.into())
                    } else {
                        Ok(l / r)
                    }
                }
            }
        }

        FormulaNode::Range { .. } => Err("범위 참조는 함수 인수로만 사용 가능".into()),

        FormulaNode::Direction(_) => Err("방향 지정자는 함수 인수로만 사용 가능".into()),

        FormulaNode::FuncCall { name, args } => {
            let value = eval_function(name, args, ctx, get_cell)?;
            Ok(if get_cell.round {
                round_function_result(value)
            } else {
                value
            })
        }
    }
}

/// 셀 참조를 (col_index, row_index) 0-based로 변환. 표 밖이어도 된다.
fn cell_address(col: &str, row: u32, ctx: &TableContext) -> Result<(usize, usize), String> {
    let c = if col == "?" {
        ctx.current_col
    } else {
        if col.is_empty() || !col.chars().all(|ch| ch.is_ascii_uppercase()) {
            return Err(format!("잘못된 열: {col}"));
        }
        let one_based = col.chars().try_fold(0usize, |acc, ch| {
            acc.checked_mul(26)
                .and_then(|value| value.checked_add((ch as u8 - b'A' + 1) as usize))
        });
        one_based
            .and_then(|value| value.checked_sub(1))
            .ok_or_else(|| format!("잘못된 열: {col}"))?
    };
    let r = if row == WILDCARD_ROW {
        ctx.current_row // 와일드카드 행
    } else {
        (row as usize)
            .checked_sub(1)
            .ok_or_else(|| "행은 1부터 시작".to_string())?
    };
    Ok((c, r))
}

/// 표 안의 셀 참조를 (col_index, row_index) 0-based로 변환
fn resolve_cell_ref(col: &str, row: u32, ctx: &TableContext) -> Result<(usize, usize), String> {
    let (c, r) = cell_address(col, row, ctx)?;
    if c >= ctx.col_count || r >= ctx.row_count {
        return Err(format!("표 범위 밖의 셀 참조: {col}{row}"));
    }
    Ok((c, r))
}

/// 범위/방향에서 셀 좌표 목록을 수집. 범위에서 표 밖의 자리는 뺀다(한글 2024: 한 줄짜리 표의 `=SUM(A1:A99)`는 A1만
/// 더하고, 행을 지워 끝이 표 밖이 된 `=SUM(A2:C4)`는 남은 셀만 더한다).
fn collect_cells(arg: &FormulaNode, ctx: &TableContext) -> Result<Vec<(usize, usize)>, String> {
    match arg {
        FormulaNode::Range { start, end } => {
            if let (
                FormulaNode::CellRef { col: c1, row: r1 },
                FormulaNode::CellRef { col: c2, row: r2 },
            ) = (start.as_ref(), end.as_ref())
            {
                let (sc, sr) = cell_address(c1, *r1, ctx)?;
                let (ec, er) = cell_address(c2, *r2, ctx)?;
                let mut cells = Vec::new();
                let (min_r, max_r) = (sr.min(er), sr.max(er).min(ctx.row_count - 1));
                let (min_c, max_c) = (sc.min(ec), sc.max(ec).min(ctx.col_count - 1));
                if min_r > max_r || min_c > max_c {
                    return Ok(cells);
                }
                let count = (max_r - min_r + 1).checked_mul(max_c - min_c + 1);
                if count.is_none_or(|n| n > MAX_TABLE_GRID_CELLS) {
                    return Err("계산식의 참조 셀이 너무 많습니다".into());
                }
                for r in min_r..=max_r {
                    for c in min_c..=max_c {
                        cells.push((c, r));
                    }
                }
                Ok(cells)
            } else {
                Err("범위 참조 형식 오류".into())
            }
        }
        FormulaNode::Direction(dir) => {
            let count = match dir {
                DirectionKind::Left => ctx.current_col,
                DirectionKind::Right => ctx.col_count - ctx.current_col - 1,
                DirectionKind::Above => ctx.current_row,
                DirectionKind::Below => ctx.row_count - ctx.current_row - 1,
            };
            if count > MAX_TABLE_GRID_CELLS {
                return Err("계산식의 참조 셀이 너무 많습니다".into());
            }
            let mut cells = Vec::new();
            match dir {
                DirectionKind::Left => {
                    for c in 0..ctx.current_col {
                        cells.push((c, ctx.current_row));
                    }
                }
                DirectionKind::Right => {
                    for c in (ctx.current_col + 1)..ctx.col_count {
                        cells.push((c, ctx.current_row));
                    }
                }
                DirectionKind::Above => {
                    for r in 0..ctx.current_row {
                        cells.push((ctx.current_col, r));
                    }
                }
                DirectionKind::Below => {
                    for r in (ctx.current_row + 1)..ctx.row_count {
                        cells.push((ctx.current_col, r));
                    }
                }
            }
            Ok(cells)
        }
        FormulaNode::CellRef { col, row } => {
            let (c, r) = resolve_cell_ref(col, *row, ctx)?;
            Ok(vec![(c, r)])
        }
        _ => Err("함수 인수가 범위/셀/방향이 아님".into()),
    }
}

/// 소수 여섯째 자리로 맞춘다. 기본 표시 형식(printf "%.6f")과 같은 반올림이다.
fn round_function_result(value: f64) -> f64 {
    if !value.is_finite() {
        return value;
    }
    format!("{value:.6}").parse().unwrap_or(value)
}

/// 함수 인수에서 셀 값들을 수집한다. `skip_same_direction`이면 방향 인수에서 같은 방향
/// 계산식이 든 셀을 뺀다(평균).
fn collect_values(
    args: &[FormulaNode],
    ctx: &TableContext,
    get_cell: &Cells,
    skip_same_direction: bool,
) -> Result<Vec<f64>, String> {
    let mut values = Vec::new();
    for arg in args {
        match arg {
            FormulaNode::Range { .. } | FormulaNode::Direction(_) => {
                let direction = match arg {
                    FormulaNode::Direction(dir) if skip_same_direction => Some(*dir),
                    _ => None,
                };
                let cells = collect_cells(arg, ctx)?;
                for (c, r) in cells {
                    if direction.is_some_and(|dir| (get_cell.same_direction)(c, r, dir)) {
                        continue;
                    }
                    if let Some(v) = (get_cell.value)(c, r) {
                        values.push(v);
                    }
                }
            }
            FormulaNode::CellRef { col, row } => {
                let (c, r) = resolve_cell_ref(col, *row, ctx)?;
                // 비었거나 글만 든 셀도 셀 하나로 가리키면 0으로 센다(한글 2024: A2가 비고 C2가 5면 =COUNT(A2,C2)는 2,
                // =AVG(A2,C2)는 2.5).
                values.push((get_cell.value)(c, r).unwrap_or(0.0));
            }
            _ => {
                values.push(eval_node(arg, ctx, get_cell)?);
            }
        }
    }
    Ok(values)
}

/// 시트 함수 평가
fn eval_function(
    name: &str,
    args: &[FormulaNode],
    ctx: &TableContext,
    get_cell: &Cells,
) -> Result<f64, String> {
    validate_function_args(name, args.len())?;
    if is_list_function(name) {
        let skip_same_direction = matches!(name, "AVERAGE" | "AVG");
        let values = collect_values(args, ctx, get_cell, skip_same_direction)?;
        // 범위만 받았는데 그 안에 숫자가 없으면(빈 셀·글 셀·없는 셀) AVERAGE만 오류고 나머지는 0이다(한글 2024).
        if values.is_empty()
            && !args.is_empty()
            && args
                .iter()
                .all(|arg| matches!(arg, FormulaNode::Range { .. }))
        {
            return match name {
                "AVERAGE" => Err(DIVIDE_BY_ZERO.into()),
                _ => Ok(0.0),
            };
        }
        return Ok(match name {
            "SUM" => values.iter().sum(),
            "PRODUCT" => values.iter().product(),
            "MIN" => values.iter().copied().fold(f64::INFINITY, f64::min),
            "MAX" => values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            "COUNT" => values.len() as f64,
            _ if values.is_empty() => 0.0,
            _ => values.iter().sum::<f64>() / values.len() as f64,
        });
    }
    match name {
        // 단항 수학 함수
        "ABS" => unary_fn(args, ctx, get_cell, f64::abs),
        "SQRT" => unary_fn(args, ctx, get_cell, f64::sqrt),
        "EXP" => unary_fn(args, ctx, get_cell, f64::exp),
        // 한컴 도움말·한/글 12.30: LOG는 상용로그(LOG(100)=2), LN이 자연로그다.
        "LOG" | "LOG10" => unary_fn(args, ctx, get_cell, f64::log10),
        "LN" => unary_fn(args, ctx, get_cell, f64::ln),
        "SIN" => unary_fn(args, ctx, get_cell, f64::sin),
        "COS" => unary_fn(args, ctx, get_cell, f64::cos),
        "TAN" => unary_fn(args, ctx, get_cell, f64::tan),
        "ASIN" => unary_fn(args, ctx, get_cell, f64::asin),
        "ACOS" => unary_fn(args, ctx, get_cell, f64::acos),
        "ATAN" => unary_fn(args, ctx, get_cell, f64::atan),
        "DEGTORAD" | "RADIAN" => {
            unary_fn(args, ctx, get_cell, |d| d * std::f64::consts::PI / 180.0)
        }
        "RADTODEG" => unary_fn(args, ctx, get_cell, |r| r * 180.0 / std::f64::consts::PI),
        "SIGN" => unary_fn(args, ctx, get_cell, |v| {
            if v > 0.0 {
                1.0
            } else if v < 0.0 {
                -1.0
            } else {
                0.0
            }
        }),
        "INT" => unary_fn(args, ctx, get_cell, |v| v.trunc()),
        "CEILING" => unary_fn(args, ctx, get_cell, f64::ceil),
        "FLOOR" => unary_fn(args, ctx, get_cell, f64::floor),
        "ROUND" => {
            // 한/글은 ROUND(x, 자릿수)만 받는다. 자릿수를 뺀 ROUND(x)는 rhwp가 받아 온 형태라 0자리로 둔다.
            if args.is_empty() || args.len() > 2 {
                return Err("ROUND는 1~2개 인수 필요 (값, 자릿수)".into());
            }
            let value = eval_node(&args[0], ctx, get_cell)?;
            let digits = match args.get(1) {
                Some(arg) => eval_node(arg, ctx, get_cell)?,
                None => 0.0,
            };
            Ok(round_to_digits(value, digits))
        }
        "TRUNC" => unary_fn(args, ctx, get_cell, f64::trunc),
        "MOD" => {
            let a = eval_node(&args[0], ctx, get_cell)?;
            let b = eval_node(&args[1], ctx, get_cell)?;
            if b == 0.0 {
                Err(DIVIDE_BY_ZERO.into())
            } else {
                Ok(a % b)
            }
        }
        "IF" => {
            let cond = eval_node(&args[0], ctx, get_cell)?;
            if cond != 0.0 {
                eval_node(&args[1], ctx, get_cell)
            } else {
                eval_node(&args[2], ctx, get_cell)
            }
        }
        _ => Err(format!("지원하지 않는 함수: {}", name)),
    }
}

fn validate_function_args(name: &str, count: usize) -> Result<(), String> {
    let expected = match name {
        name if is_list_function(name) => None,
        "ABS" | "SQRT" | "EXP" | "LN" | "LOG" | "LOG10" | "SIN" | "COS" | "TAN" | "ASIN"
        | "ACOS" | "ATAN" | "DEGTORAD" | "RADIAN" | "RADTODEG" | "SIGN" | "INT" | "CEILING"
        | "FLOOR" | "TRUNC" => Some(1),
        // 한/글은 ROUND(x, 자릿수)만 받는다. 자릿수를 뺀 ROUND(x)는 rhwp가 받아 온 형태라 0자리로 둔다.
        "ROUND" if (1..=2).contains(&count) => None,
        "ROUND" => return Err("ROUND 함수에는 인수 2개가 필요합니다".into()),
        "MOD" => Some(2),
        "IF" => Some(3),
        _ => return Err(format!("지원하지 않는 함수: {name}")),
    };
    if let Some(expected) = expected {
        if count != expected {
            return Err(format!("{name} 함수에는 인수 {expected}개가 필요합니다"));
        }
    }
    Ok(())
}

/// 소수점 아래 `digits` 자리에서 반올림한다(음수면 소수점 위, 소수 부분은 버린다). 한/글 12.30처럼
/// 0.5는 0에서 먼 쪽으로 올리고, 이진 표현 오차를 15자리 유효 숫자에서 걷어 ROUND(2.675,2)를
/// 2.68로 낸다.
fn round_to_digits(value: f64, digits: f64) -> f64 {
    let digits = digits.trunc().clamp(-308.0, 308.0) as i32;
    let scale = 10f64.powi(digits.abs());
    let scaled = if digits >= 0 {
        value * scale
    } else {
        value / scale
    };
    if !scaled.is_finite() || !scale.is_finite() {
        return value;
    }
    let rounded = format!("{scaled:.14e}")
        .parse::<f64>()
        .unwrap_or(scaled)
        .round();
    if digits >= 0 {
        rounded / scale
    } else {
        rounded * scale
    }
}

fn unary_fn(
    args: &[FormulaNode],
    ctx: &TableContext,
    get_cell: &Cells,
    f: impl Fn(f64) -> f64,
) -> Result<f64, String> {
    let v = eval_node(&args[0], ctx, get_cell)?;
    Ok(f(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_ctx() -> TableContext {
        TableContext {
            row_count: 5,
            col_count: 5,
            current_row: 4,
            current_col: 0,
        }
    }

    fn sample_cell(col: usize, row: usize) -> Option<f64> {
        // 5x5 표: 값 = (row+1)*10 + (col+1)
        Some((row as f64 + 1.0) * 10.0 + (col as f64 + 1.0))
    }

    #[test]
    fn test_literal() {
        let ctx = make_ctx();
        let r = evaluate_formula("=42", &ctx, &sample_cell).unwrap();
        assert_eq!(r, 42.0);
    }

    #[test]
    fn test_cell_ref() {
        let ctx = make_ctx();
        // A1 = (0,0) = 11.0
        let r = evaluate_formula("=A1", &ctx, &sample_cell).unwrap();
        assert_eq!(r, 11.0);
    }

    #[test]
    fn test_arithmetic() {
        let ctx = make_ctx();
        // A1(11) + B2(22) * 2 = 11 + 44 = 55
        let r = evaluate_formula("=A1+B2*2", &ctx, &sample_cell).unwrap();
        assert_eq!(r, 55.0);
    }

    #[test]
    fn test_sum_range() {
        let ctx = make_ctx();
        // SUM(A1:A3) = 11 + 21 + 31 = 63
        let r = evaluate_formula("=SUM(A1:A3)", &ctx, &sample_cell).unwrap();
        assert_eq!(r, 63.0);
    }

    #[test]
    fn test_sum_direction() {
        // 현재 셀 (0, 4), above = (0,0)~(0,3) = 11+21+31+41 = 104
        let ctx = make_ctx();
        let r = evaluate_formula("=SUM(above)", &ctx, &sample_cell).unwrap();
        assert_eq!(r, 104.0);
    }

    #[test]
    fn test_avg() {
        let ctx = make_ctx();
        // AVG(A1:A3) = (11+21+31)/3 = 21
        let r = evaluate_formula("=AVG(A1:A3)", &ctx, &sample_cell).unwrap();
        assert_eq!(r, 21.0);
    }

    #[test]
    fn test_product() {
        let ctx = make_ctx();
        // PRODUCT(B1,C3) = 12 * 33 = 396
        let r = evaluate_formula("=PRODUCT(B1,C3)", &ctx, &sample_cell).unwrap();
        assert_eq!(r, 396.0);
    }

    #[test]
    fn test_nested_function() {
        let ctx = make_ctx();
        // SUM(A1:A3, AVG(B1,B2)) = 63 + (12+22)/2 = 63 + 17 = 80
        let r = evaluate_formula("=SUM(A1:A3,AVG(B1,B2))", &ctx, &sample_cell).unwrap();
        assert_eq!(r, 80.0);
    }

    #[test]
    fn test_min_max() {
        let ctx = make_ctx();
        let r = evaluate_formula("=MIN(A1:C1)", &ctx, &sample_cell).unwrap();
        assert_eq!(r, 11.0);
        let r = evaluate_formula("=MAX(A1:C1)", &ctx, &sample_cell).unwrap();
        assert_eq!(r, 13.0);
    }

    #[test]
    fn test_abs_sqrt() {
        let ctx = make_ctx();
        let r = evaluate_formula("=ABS(-25)", &ctx, &sample_cell).unwrap();
        assert_eq!(r, 25.0);
        let r = evaluate_formula("=SQRT(16)", &ctx, &sample_cell).unwrap();
        assert_eq!(r, 4.0);
    }

    #[test]
    fn test_if_function() {
        let ctx = make_ctx();
        let r = evaluate_formula("=IF(1,10,20)", &ctx, &sample_cell).unwrap();
        assert_eq!(r, 10.0);
        let r = evaluate_formula("=IF(0,10,20)", &ctx, &sample_cell).unwrap();
        assert_eq!(r, 20.0);
    }

    #[test]
    fn test_mod_function() {
        let ctx = make_ctx();
        let r = evaluate_formula("=MOD(10,3)", &ctx, &sample_cell).unwrap();
        assert_eq!(r, 1.0);
    }

    #[test]
    fn test_complex_formula() {
        let ctx = make_ctx();
        // a1+(b3-3)*2+sum(a1:b5,avg(c3,e5-3))
        // a1=11, b3=32, sum(a1:b5)=11+12+21+22+31+32+41+42+51+52=315
        // avg(c3, e5-3) = avg(33, 55-3) = avg(33, 52) = 42.5
        // = 11 + (32-3)*2 + (315 + 42.5) = 11 + 58 + 357.5 = 426.5
        let r =
            evaluate_formula("=a1+(b3-3)*2+sum(a1:b5,avg(c3,e5-3))", &ctx, &sample_cell).unwrap();
        assert_eq!(r, 426.5);
    }

    #[test]
    fn test_div_by_zero() {
        let ctx = make_ctx();
        let r = evaluate_formula("=1/0", &ctx, &sample_cell);
        assert!(r.is_err());
    }

    #[test]
    fn a_stored_row_zero_address_is_a_missing_cell() {
        let ctx = make_ctx();
        for formula in ["=A0+1", "=SUM(A1,A0)", "=IF(1,A1,-A0)"] {
            let result = evaluate_formula_in_table(
                formula,
                &ctx,
                &sample_cell,
                &|_, _, _| false,
                &|_, _| true,
            );
            assert_eq!(result.unwrap_err(), MISSING_CELL, "{formula}");
        }
    }

    #[test]
    fn a_list_function_reads_each_cell_once() {
        let ctx = make_ctx();
        for name in ["SUM", "AVERAGE", "AVG", "PRODUCT", "MIN", "MAX", "COUNT"] {
            let reads = std::cell::Cell::new(0);
            evaluate_formula(&format!("={name}(A1:E3)"), &ctx, &|col, row| {
                reads.set(reads.get() + 1);
                sample_cell(col, row)
            })
            .unwrap();
            assert_eq!(reads.get(), 15, "{name}");
        }
    }

    #[test]
    fn test_row_zero_is_not_wildcard() {
        // 스펙(mydocs/plans/archives/task_370.md): 행은 1부터 시작하고, 와일드카드는 '?'만 인정한다.
        // "A0"처럼 명시적으로 0행을 참조하는 것은 잘못된 입력이며, 현재 행(current_row)으로
        // 조용히 대체되어서는 안 된다.
        let ctx = make_ctx(); // current_row = 4
        let r = evaluate_formula("=A0", &ctx, &sample_cell);
        assert!(
            r.is_err(),
            "A0은 현재 행(A5=41.0)으로 치환되지 않고 오류가 되어야 하는데 {:?} 를 반환함",
            r
        );
    }
}
