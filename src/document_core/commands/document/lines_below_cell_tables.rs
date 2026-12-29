//! 편집이 지은 칸 글줄 가운데 자리차지 중첩 표 아래에 놓인 줄의 위치를 저장 사본에 한컴처럼 적는다.
//!
//! 편집 중인 칸 줄은 표 높이를 빼고 이어 둔다. 한컴 12.30은 표가 놓인 줄부터 표의 바깥 높이만큼 내린
//! 위치를 적는다(표 6900 + 바깥 여백 141×2 → 줄 7182). 글이 없는 문단의 줄은 표가 흡수하므로 그대로
//! 두고, 다음 문단이 표 아래에서 시작한다(표 2300 + 282 → 다음 문단 2582). 이 자리를 적지 않으면 다시
//! 열 때 칸 높이가 한 줄 모자라게 재어져 바깥 표의 행이 늘어난다.
use crate::document_core::DocumentCore;
use crate::model::control::Control;
use crate::model::document::Document;
use crate::model::paragraph::Paragraph;
use crate::model::table::Table;
use crate::renderer::float_placement::block_table_anchor_line;
use crate::renderer::para_has_no_stored_line_segs;

/// 저장 사본에서 칸 줄을 내릴 본문 표: (구역, 문단, 컨트롤).
pub(super) type BodyTable = (usize, usize, usize);

/// 줄을 모두 rhwp가 지은 칸에서 문단 `index`의 자리차지 표가 바로 위에 놓이는 줄.
fn anchor_line(paragraphs: &[Paragraph], index: usize) -> Option<usize> {
    block_table_anchor_line(paragraphs, index, paragraphs[index].line_segs.len())
}

fn has_pushed_lines(table: &Table) -> bool {
    table.cells.iter().any(|cell| {
        (cell.paragraphs.iter().all(para_has_no_stored_line_segs)
            && (0..cell.paragraphs.len())
                .any(|index| anchor_line(&cell.paragraphs, index).is_some()))
            || cell
                .paragraphs
                .iter()
                .flat_map(|paragraph| &paragraph.controls)
                .any(|control| matches!(control, Control::Table(child) if has_pushed_lines(child)))
    })
}

fn push_lines(table: &mut Table) {
    for cell in &mut table.cells {
        for control in cell.paragraphs.iter_mut().flat_map(|p| &mut p.controls) {
            if let Control::Table(child) = control {
                push_lines(child);
            }
        }
        if !cell.paragraphs.iter().all(para_has_no_stored_line_segs) {
            continue;
        }
        // 앞 문단을 내리면 뒤 문단의 표 자리 판정이 달라지므로 먼저 모두 찾는다.
        let anchors: Vec<_> = (0..cell.paragraphs.len())
            .map(|index| anchor_line(&cell.paragraphs, index))
            .collect();
        let mut pushed = 0;
        for (paragraph, anchor) in cell.paragraphs.iter_mut().zip(anchors) {
            let block = match (anchor, paragraph.controls.as_slice()) {
                (Some(line), [Control::Table(child)]) => Some((
                    line,
                    (child.common.height as i32)
                        .saturating_add(i32::from(child.outer_margin_top))
                        .saturating_add(i32::from(child.outer_margin_bottom)),
                )),
                _ => None,
            };
            let empty = paragraph.text.is_empty();
            let mut absorbed = 0;
            for (index, line) in paragraph.line_segs.iter_mut().enumerate() {
                if let Some((_, height)) = block.filter(|&(anchor, _)| anchor == index) {
                    if empty {
                        absorbed = height
                            .saturating_sub(line.line_height.saturating_add(line.line_spacing))
                            .max(0);
                    } else {
                        pushed += height;
                    }
                }
                line.vertical_pos = line.vertical_pos.saturating_add(pushed);
            }
            pushed += absorbed;
        }
    }
}

impl DocumentCore {
    /// 이번 세션에 다시 짠, 한 쪽에 놓인 본문 표 가운데 칸 줄을 내릴 표.
    /// 쪽에서 나뉜 표의 칸 줄은 쪽마다 원점이 달라 표 높이만으로 자리를 정할 수 없다.
    pub(super) fn tables_with_lines_below_cell_tables(&self) -> Vec<BodyTable> {
        let mut tables = Vec::new();
        for (section_idx, section) in self.document.sections.iter().enumerate() {
            for (para_idx, paragraph) in section.paragraphs.iter().enumerate() {
                for (control_idx, control) in paragraph.controls.iter().enumerate() {
                    if matches!(control, Control::Table(table)
                        if has_pushed_lines(table)
                            && self.body_table_reflowed(section_idx, para_idx, control_idx, table)
                            && !self.body_table_is_split(section_idx, para_idx, control_idx, table))
                    {
                        tables.push((section_idx, para_idx, control_idx));
                    }
                }
            }
        }
        tables
    }
}

/// 표 높이를 모두 적은 저장 사본에 부른다.
pub(super) fn write_lines_below_cell_tables(document: &mut Document, tables: &[BodyTable]) {
    for &(section, paragraph, control) in tables {
        if let Control::Table(table) =
            &mut document.sections[section].paragraphs[paragraph].controls[control]
        {
            push_lines(table);
        }
    }
}
