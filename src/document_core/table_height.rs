//! 표 높이(sz)를 정하는 한컴 규칙. 문서에 적힌 정수(HWPUNIT)만 읽고 조판 결과나 앞선 높이는 보지 않는다.
//!
//! 1. 행은 한 줄짜리 칸마다 칸 높이(cellSz)와 칸 내용의 아래 끝 + 위아래 안 여백 가운데 큰 값이다.
//! 2. 합친 칸이 걸친 행보다 크면 모자란 만큼을 마지막 행에 준다. 마지막 행이 위인 칸부터 준다.
//! 3. 표는 행의 합에 칸 간격 × (행 수 + 1)을 더한 값이다.
//!
//! 한컴 2024가 편집 뒤 저장한 표와 저장소 견본의 글자처럼 취급한 표가 이 값으로 닫힌다(2026-12-30 확인).

use crate::model::control::Control;
use crate::model::paragraph::Paragraph;
use crate::model::shape::{CommonObjAttr, TextWrap, VertAlign, VertRelTo};
use crate::model::table::{Cell, Table};

/// 규칙으로 정한 행 높이(HWPUNIT).
pub(crate) fn row_heights(table: &Table) -> Vec<i64> {
    let mut rows = vec![0i64; usize::from(table.row_count)];
    let mut merged = Vec::new();
    for cell in &table.cells {
        let first = usize::from(cell.row);
        let last = first + usize::from(cell.row_span.max(1)) - 1;
        let Some(row) = rows.get_mut(last) else {
            continue;
        };
        let need = cell_height(table, cell);
        if first == last {
            *row = need.max(*row);
        } else {
            merged.push((last, first, need));
        }
    }
    merged.sort_unstable();
    for (last, first, need) in merged {
        let have = rows[first..=last].iter().sum::<i64>()
            + i64::from(table.cell_spacing) * (last - first) as i64;
        rows[last] += (need - have).max(0);
    }
    rows
}

/// 규칙으로 정한 표 높이(HWPUNIT).
#[doc(hidden)]
pub fn table_height(table: &Table) -> i64 {
    row_heights(table).iter().sum::<i64>()
        + i64::from(table.cell_spacing) * (i64::from(table.row_count) + 1)
}

/// 칸 높이(cellSz)와 내용에 필요한 높이 가운데 큰 값. 세로쓰기 칸의 글줄은 옆으로 늘어서므로 칸 높이만 센다.
fn cell_height(table: &Table, cell: &Cell) -> i64 {
    let declared = i64::from(cell.height);
    if cell.text_direction != 0 {
        return declared;
    }
    // 음수 여백도 적힌 대로 센다.
    let padding = if cell.apply_inner_margin {
        &cell.padding
    } else {
        &table.padding
    };
    let content = cell.paragraphs.iter().map(content_bottom).max();
    let need = content.unwrap_or(0) + i64::from(padding.top) + i64::from(padding.bottom);
    declared.max(need)
}

/// 칸 위에서 잰 문단 내용의 아래 끝. 자리를 차지하는 뜬 개체가 글줄보다 아래로 내려가면 그 끝이다.
fn content_bottom(para: &Paragraph) -> i64 {
    let Some(first) = para.line_segs.first() else {
        return 0;
    };
    let lines = (para.line_segs.iter())
        .map(|line| i64::from(line.vertical_pos) + i64::from(line.line_height));
    let floats = (para.controls.iter())
        .filter_map(common)
        .filter(|common| {
            !common.treat_as_char
                && !matches!(
                    common.text_wrap,
                    TextWrap::BehindText | TextWrap::InFrontOfText
                )
        })
        .map(|common| {
            let base = match common.vert_rel_to {
                VertRelTo::Para => i64::from(first.vertical_pos),
                _ => 0,
            };
            let offset = match common.vert_align {
                VertAlign::Top => i64::from(common.vertical_offset as i32),
                _ => 0,
            };
            base + offset + i64::from(common.height) + i64::from(common.margin.bottom)
        });
    lines.chain(floats).max().unwrap_or(0).max(0)
}

fn common(control: &Control) -> Option<&CommonObjAttr> {
    match control {
        Control::Table(table) => Some(&table.common),
        Control::Shape(shape) => Some(shape.common()),
        Control::Picture(picture) => Some(&picture.common),
        Control::Equation(equation) => Some(&equation.common),
        Control::Form(form) => Some(&form.common),
        _ => None,
    }
}
