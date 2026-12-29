//! 자리차지 표가 든 칸의 글줄 위치를 저장 사본에 한컴처럼 적는다.
//!
//! 편집 중인 칸 줄은 표 높이를 빼고 이어 둔다. 한컴 12.30은 표가 놓인 줄부터 표의 바깥 높이만큼 내린
//! 위치를 적는다(표 6900 + 바깥 여백 141×2 → 줄 7182). 이 자리를 적지 않으면 다시 열 때 칸 높이가 한 줄
//! 모자라게 재어져 바깥 표의 행이 늘어난다. 글 없는 문단의 표는 편집 때 이미 뒤 문단을 내려 두었다.
//!
//! 합성 표식이 남은 줄은 HWPX에 실리지 않아 문단마다 줄이 있고 없고가 갈린다. 한 쪽에 놓인 표의 칸은 자리를
//! 모두 적고 표식을 지운다. 쪽에서 나뉜 표의 칸은 줄 자리가 쪽마다 달라, 표식이 섞였으면 모든 줄에 표식을 두어
//! 다시 열 때 칸 전체를 같은 방법으로 조판하게 한다.
use crate::document_core::DocumentCore;
use crate::model::control::Control;
use crate::model::document::Document;
use crate::model::paragraph::{LineSeg, Paragraph};
use crate::model::table::{Cell, Table};
use crate::renderer::float_placement::{block_table_anchor_line, block_table_host_end};

/// 저장 사본에서 칸 줄을 고칠 본문 표.
pub(super) struct BodyTable {
    section: usize,
    paragraph: usize,
    control: usize,
    /// 한 쪽에 놓였는가. 쪽에서 나뉜 표의 칸 줄은 쪽마다 원점이 다르고 한컴도 표 높이만큼 내리지 않는다.
    whole: bool,
}

fn anchor_line(paragraphs: &[Paragraph], index: usize) -> Option<usize> {
    let paragraph = &paragraphs[index];
    if paragraph.text.trim().is_empty() {
        return None;
    }
    let line = block_table_anchor_line(paragraphs, index, paragraph.line_segs.len())?;
    // 이미 내려 적은 줄은 앞 줄과 이어지지 않는다.
    let lines = &paragraph.line_segs;
    let continues = line == 0 || {
        let above = &lines[line - 1];
        lines[line].vertical_pos <= above.vertical_pos + above.line_height + above.line_spacing
    };
    continues.then_some(line)
}

/// 문단이 차례로 이어진 칸이 자리차지 표를 담았는가. 문단마다 0에서 시작하는 칸은 아직 자리를 정하지 않았다.
fn holds_block_table(cell: &Cell) -> bool {
    let first = |paragraph: &Paragraph| paragraph.line_segs.first().map(|line| line.vertical_pos);
    let placed = cell
        .paragraphs
        .iter()
        .all(|paragraph| first(paragraph).is_some())
        && cell
            .paragraphs
            .windows(2)
            .all(|pair| first(&pair[0]) < first(&pair[1]));
    placed
        && (0..cell.paragraphs.len()).any(|index| {
            block_table_host_end(&cell.paragraphs[index]).is_some()
                || anchor_line(&cell.paragraphs, index).is_some()
        })
}

/// 이번 세션에 조판한 표식이 남은 줄이 있는가.
fn has_composed_line(cell: &Cell) -> bool {
    cell.paragraphs
        .iter()
        .flat_map(|paragraph| &paragraph.line_segs)
        .any(|line| line.tag & LineSeg::TAG_IMPLEMENTATION_PROPERTY != 0)
}

/// 표를 붙인 칸은 글줄이 비어 있어 [`DocumentCore::body_table_reflowed`]가 놓칠 수 있다. 표식이 남은 줄로 가린다.
fn has_composed_block_table_cell(table: &Table) -> bool {
    table.cells.iter().any(|cell| {
        (holds_block_table(cell) && has_composed_line(cell))
            || children(cell).any(has_composed_block_table_cell)
    })
}

fn children(cell: &Cell) -> impl Iterator<Item = &Table> {
    cell.paragraphs
        .iter()
        .flat_map(|paragraph| &paragraph.controls)
        .filter_map(|control| match control {
            Control::Table(table) => Some(table.as_ref()),
            _ => None,
        })
}

fn has_block_table_cell(table: &Table) -> bool {
    table
        .cells
        .iter()
        .any(|cell| holds_block_table(cell) || children(cell).any(has_block_table_cell))
}

fn write_lines(table: &mut Table, whole: bool) {
    for cell in &mut table.cells {
        let holds = holds_block_table(cell);
        let composed = has_composed_line(cell);
        // 앞 문단을 내리면 뒤 문단의 판정이 달라지므로 먼저 모두 찾는다.
        let anchors: Vec<_> = (0..cell.paragraphs.len())
            .map(|index| anchor_line(&cell.paragraphs, index).filter(|_| whole))
            .collect();
        let mut pushed = 0i32;
        for (paragraph, anchor) in cell.paragraphs.iter_mut().zip(anchors) {
            let mut block = 0i32;
            for control in &mut paragraph.controls {
                if let Control::Table(child) = control {
                    write_lines(child, whole);
                    block = (child.common.height as i32)
                        .saturating_add(i32::from(child.outer_margin_top))
                        .saturating_add(i32::from(child.outer_margin_bottom));
                }
            }
            if !holds {
                continue;
            }
            if !whole {
                if composed {
                    for line in &mut paragraph.line_segs {
                        line.tag |= LineSeg::TAG_IMPLEMENTATION_PROPERTY;
                    }
                }
                continue;
            }
            for (index, line) in paragraph.line_segs.iter_mut().enumerate() {
                if anchor == Some(index) {
                    pushed = pushed.saturating_add(block);
                }
                line.vertical_pos = line.vertical_pos.saturating_add(pushed);
                line.tag &= !LineSeg::TAG_IMPLEMENTATION_PROPERTY;
            }
        }
    }
}

impl DocumentCore {
    /// 이번 세션에 다시 짠 본문 표 가운데 칸에 자리차지 표가 든 표.
    pub(super) fn tables_with_lines_below_cell_tables(&self) -> Vec<BodyTable> {
        let mut tables = Vec::new();
        for (section, content) in self.document.sections.iter().enumerate() {
            for (paragraph, host) in content.paragraphs.iter().enumerate() {
                for (control, body) in host.controls.iter().enumerate() {
                    let Control::Table(table) = body else {
                        continue;
                    };
                    if has_block_table_cell(table)
                        && (self.body_table_reflowed(section, paragraph, control, table)
                            || (self.effective_layout_profile().session_edited()
                                && has_composed_block_table_cell(table)))
                    {
                        tables.push(BodyTable {
                            section,
                            paragraph,
                            control,
                            whole: !self.body_table_is_split(section, paragraph, control, table),
                        });
                    }
                }
            }
        }
        tables
    }
}

/// 표 높이를 모두 적은 저장 사본에 부른다.
pub(super) fn write_lines_below_cell_tables(document: &mut Document, tables: &[BodyTable]) {
    for table in tables {
        if let Control::Table(body) = &mut document.sections[table.section].paragraphs
            [table.paragraph]
            .controls[table.control]
        {
            write_lines(body, table.whole);
        }
    }
}
