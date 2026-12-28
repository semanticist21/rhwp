//! 셀이 시작하지 않고 위에서 합쳐 내려온 셀만 지나는 행.
//!
//! 한글 2024는 합치기로 그런 행이 생기면 바로 지운다. 그런 행이 든 HWPX는 한컴이 열지 못하고
//! (#7998), HWP는 열 때마다 표 높이가 달라지거나 다시 저장한 HWPX가 열리지 않는다. 행을 지우면
//! 덮고 있던 셀의 줄 수만 줄고 셀의 높이·내용은 그대로다.
use super::{
    border_paint::{rebind_outside, TableOwners},
    control::Control,
    document::{Document, Section},
    identity::walk::{walk, walk_ref, Node, RefNode},
    paragraph::Paragraph,
    table::{Table, MAX_TABLE_GRID_CELLS},
};
use std::{borrow::Cow, ops::Range};

impl Table {
    /// 행마다 그 행에서 시작하는 셀이 있는지.
    fn rows_with_cells(&self) -> Vec<bool> {
        let mut rows = vec![false; usize::from(self.row_count)];
        for cell in &self.cells {
            if let Some(row) = rows.get_mut(usize::from(cell.row)) {
                *row = true;
            }
        }
        rows
    }

    fn has_row_without_cells(&self) -> bool {
        self.rows_with_cells().contains(&false)
    }

    /// `rows` 가운데 셀이 시작하지 않는 행을 지운다. 셀의 순서와 번호는 그대로다.
    /// 셀이 겹치거나 비는 자리가 있는 표는 어느 칸의 줄인지 알 수 없으므로 고치지 않는다.
    pub(crate) fn remove_rows_without_cells(&mut self, rows: Range<u16>) {
        let mut kept = self.rows_with_cells();
        for (row, kept) in kept.iter_mut().enumerate() {
            *kept |= !rows.contains(&(row as u16));
        }
        if kept.iter().all(|kept| *kept) || !self.cells_fill_grid() {
            return;
        }
        // 경계 번호마다 그 위에 남는 행의 수.
        let mut above = vec![0u16];
        for kept in kept {
            above.push(above[above.len() - 1] + u16::from(kept));
        }
        let areas = self.zone_areas();
        for cell in &mut self.cells {
            let end = above[usize::from(cell.row + cell.row_span)];
            cell.row = above[usize::from(cell.row)];
            cell.row_span = end - cell.row;
        }
        self.row_count = above[above.len() - 1];
        self.rebuild_row_sizes();
        self.rebuild_grid();
        // 지운 행에서 시작한 영역은 그 행을 덮던 셀의 행부터다.
        let last = above.len() - 1;
        self.place_zones(areas.into_iter().map(|[top, left, bottom, right]| {
            [
                above[(usize::from(top) + 1).min(last)].saturating_sub(1),
                left,
                above[usize::from(bottom).min(last)],
                right,
            ]
        }));
    }

    /// 셀이 겹치지 않고 격자를 모두 채우는가.
    fn cells_fill_grid(&self) -> bool {
        let (rows, cols) = (usize::from(self.row_count), usize::from(self.col_count));
        if rows * cols > MAX_TABLE_GRID_CELLS {
            return false;
        }
        let mut covered = vec![false; rows * cols];
        for cell in &self.cells {
            let (top, left) = (usize::from(cell.row), usize::from(cell.col));
            let (bottom, right) = (
                top + usize::from(cell.row_span),
                left + usize::from(cell.col_span),
            );
            if top == bottom || left == right || bottom > rows || right > cols {
                return false;
            }
            for row in top..bottom {
                for slot in &mut covered[row * cols + left..row * cols + right] {
                    if std::mem::replace(slot, true) {
                        return false;
                    }
                }
            }
        }
        covered.into_iter().all(|covered| covered)
    }
}

fn any_table(section: &Section, mut found: impl FnMut(&Table) -> bool) -> bool {
    let mut any = false;
    let mut scan = |paragraphs: &[Paragraph]| {
        let done: Result<(), std::convert::Infallible> =
            walk_ref(paragraphs, &crate::storage::Unbounded, |node| {
                if let RefNode::Control(Control::Table(table)) = node {
                    any = any || found(table);
                }
                Ok(())
            });
        match done {
            Ok(()) => (),
            Err(never) => match never {},
        }
    };
    scan(&section.paragraphs);
    for master in &section.section_def.master_pages {
        scan(&master.paragraphs);
    }
    any
}

fn unsettled(section: &Section) -> bool {
    any_table(section, |table| {
        (table.has_row_without_cells() && table.cells_fill_grid()) || !table.zones_end_at_cells()
    })
}

fn settle(table: &mut Table, moved: &mut Vec<(TableOwners, TableOwners)>) {
    if table.has_row_without_cells() {
        let before = TableOwners::new(table);
        table.remove_rows_without_cells(0..table.row_count);
        moved.push((before, TableOwners::new(table)));
    }
    let areas = table.zone_areas();
    table.place_zones(areas);
}

fn each_control(section: &mut Section, mut visit: impl FnMut(&mut Control)) {
    let mut scan = |paragraphs: &mut [Paragraph]| {
        walk(paragraphs, |node| {
            if let Node::Control(control) = node {
                visit(control);
            }
            Ok(())
        })
        .expect("표 정리는 실패하지 않는다");
    };
    scan(&mut section.paragraphs);
    for master in &mut section.section_def.master_pages {
        scan(&mut master.paragraphs);
    }
}

/// 셀이 없는 행을 지우고 영역의 끝을 실제 셀로 맞춘, 저장할 문서. 고칠 표가 없으면 그대로 빌린다.
// ponytail: 고칠 표가 있는 드문 문서만 통째로 복제하고 저장 예산(storage)에 세지 않는다.
pub(crate) fn for_save(doc: &Document) -> Cow<'_, Document> {
    if !doc.sections.iter().any(unsettled) {
        return Cow::Borrowed(doc);
    }
    let mut doc = doc.clone();
    let mut moved = Vec::new();
    for section in doc.sections.iter_mut().filter(|section| unsettled(section)) {
        section.raw_stream = None;
        each_control(section, |control| {
            if let Control::Table(table) = control {
                settle(table, &mut moved);
            }
        });
    }
    if !moved.is_empty() {
        for section in &mut doc.sections {
            each_control(section, |control| rebind_outside(control, &moved));
        }
    }
    Cow::Owned(doc)
}

/// 빈 자리나 겹친 셀 때문에 지우지 못한, 셀이 없는 행이 남았는가. 한컴은 그런 HWPX를 열지 못한다.
pub(crate) fn has_row_without_cells(doc: &Document) -> bool {
    (doc.sections.iter()).any(|section| any_table(section, Table::has_row_without_cells))
}
