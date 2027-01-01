//! 셀이 시작하지 않고 위에서 합쳐 내려온 셀만 지나는 행.
//!
//! 한글 2024는 합치기로 그런 행이 생기면 바로 지운다. 그런 행이 든 HWPX는 한컴이 열지 못하고
//! (#7998), HWP는 열 때마다 표 높이가 달라지거나 다시 저장한 HWPX가 열리지 않는다. 행을 지우면
//! 덮고 있던 셀의 줄 수만 줄고 셀의 높이·내용은 그대로다.
//!
//! 합치기로 셀이 시작하지 않게 된 칸도 한글 2024는 바로 지운다. 그런 칸은 한컴이 저장한 문서에도 흔하므로 연 문서의
//! 것은 그대로 둔다.
use super::{
    border_paint::{rebind_outside, TableOwners},
    control::Control,
    document::{Document, Section},
    identity::walk::{walk, walk_ref, Node, RefNode},
    paragraph::Paragraph,
    table::{Table, MAX_TABLE_GRID_CELLS},
};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{borrow::Cow, collections::BTreeMap, ops::Range};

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
    /// 지웠으면 경계 번호마다 그 위에 남은 행의 수를 준다.
    pub(crate) fn remove_rows_without_cells(&mut self, rows: Range<u16>) -> Option<Vec<u16>> {
        let mut kept = self.rows_with_cells();
        for (row, kept) in kept.iter_mut().enumerate() {
            *kept |= !rows.contains(&(row as u16));
        }
        if kept.iter().all(|kept| *kept) || !self.cells_fill_grid() {
            return None;
        }
        // 경계 번호마다 그 위에 남는 행의 수.
        let mut above = vec![0u16];
        for kept in kept {
            above.push(above[above.len() - 1] + u16::from(kept));
        }
        let last = above.len() - 1;
        let line = |line: u16| above[usize::from(line).min(last)];
        // 합친 셀의 가운데에서 끝나던 영역은 시작하던 행이나 끝 바로 아래 행이 없어지면 자리를 적을 수 없다.
        let areas: Vec<_> = (self.zones.iter())
            .map(|zone| {
                let [top, left, bottom, right] = self.zone_area(zone);
                let gone = (self.cell_covering(zone.end_row, zone.end_col)).is_some_and(|cell| {
                    let end = cell.row + cell.row_span;
                    (cell.row, cell.col) != (zone.end_row, zone.end_col)
                        && (line(top) == line(top.saturating_add(1))
                            || end > bottom && line(bottom) == line(bottom.saturating_add(1)))
                });
                // 지운 행에서 시작한 영역은 그 행을 덮던 셀의 행부터다.
                let top = line(top.saturating_add(1)).saturating_sub(1);
                [top, left, if gone { 0 } else { line(bottom) }, right]
            })
            .collect();
        for cell in &mut self.cells {
            let end = above[usize::from(cell.row + cell.row_span)];
            cell.row = above[usize::from(cell.row)];
            cell.row_span = end - cell.row;
        }
        self.row_count = above[above.len() - 1];
        self.rebuild_row_sizes();
        self.rebuild_grid();
        self.place_zones(areas);
        Some(above)
    }

    /// `columns` 가운데 셀이 시작하지 않는 칸을 지운다. 줄과 칸을 바꾼 표에서 `remove_rows_without_cells`로 지우고 되돌린다.
    pub(crate) fn remove_columns_without_cells(&mut self, columns: Range<u16>) {
        if columns
            .clone()
            .all(|column| self.cells.iter().any(|cell| cell.col == column))
        {
            return;
        }
        self.swap_axes();
        self.remove_rows_without_cells(columns);
        self.swap_axes();
    }

    /// 셀과 영역의 줄·칸 번호를 맞바꾼다. 셀의 순서와 크기는 그대로다.
    fn swap_axes(&mut self) {
        use std::mem::swap;
        for cell in &mut self.cells {
            swap(&mut cell.row, &mut cell.col);
            swap(&mut cell.row_span, &mut cell.col_span);
        }
        for zone in &mut self.zones {
            swap(&mut zone.start_row, &mut zone.start_col);
            swap(&mut zone.end_row, &mut zone.end_col);
        }
        swap(&mut self.row_count, &mut self.col_count);
        self.rebuild_row_sizes();
        self.rebuild_grid();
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

fn has_old_rows(table: &Table) -> bool {
    table.has_row_without_cells() && table.cells_fill_grid()
}

fn unsettled(table: &Table) -> bool {
    has_old_rows(table) || !table.zones_settled()
}

/// 문서의 뜻과 보이는 값을 지키며 셀이 없는 행을 지운다. 표 밖에 그린 테두리를 다시 이을 값은 `moved`에 모은다.
// 사용자가 합치거나 줄·칸을 지울 때는 한글 2024처럼 식의 글을 그대로 두므로 이 함수를 쓰지 않는다. 여기서 지우는 행은
// 사용자가 한 일이 아니어서 식의 값이 달라지면 안 된다.
fn drop_rows(table: &mut Table, moved: &mut Vec<(TableOwners, TableOwners)>) {
    if !table.has_row_without_cells() {
        return;
    }
    let before = TableOwners::new(table);
    let rows: Vec<u16> = table.cells.iter().map(|cell| cell.row).collect();
    if has_old_rows(table) {
        // 한글 2024는 셀이 없는 행에서 시작하는 영역을 그리지 않고 저장할 때 지운다. 그 행을 덮던 셀로 옮기면 없던 색이 생긴다.
        table.zones.retain(|zone| rows.contains(&zone.start_row));
    }
    let referring_back = crate::document_core::formulas_referring_back(table);
    if let Some(above) = table.remove_rows_without_cells(0..table.row_count) {
        crate::document_core::follow_removed_rows(table, &rows, &above, &referring_back);
        moved.push((before, TableOwners::new(table)));
    }
}

fn settle(table: &mut Table, moved: &mut Vec<(TableOwners, TableOwners)>) {
    drop_rows(table, moved);
    let areas = table.zone_areas();
    table.place_zones(areas);
}

fn each_control_in(paragraphs: &mut [Paragraph], visit: &mut impl FnMut(&mut Control)) {
    walk(paragraphs, |node| {
        if let Node::Control(control) = node {
            visit(control);
        }
        Ok(())
    })
    .expect("표 정리는 실패하지 않는다");
}

fn each_control(section: &mut Section, mut visit: impl FnMut(&mut Control)) {
    each_control_in(&mut section.paragraphs, &mut visit);
    for master in &mut section.section_def.master_pages {
        each_control_in(&mut master.paragraphs, &mut visit);
    }
}

/// 문서에 새 표로 붙일 조각에서 셀이 없는 행을 지운다. 여러 줄을 합친 칸 하나만 복사하면 그런 행이 생긴다.
pub(crate) fn drop_rows_in(paragraphs: &mut [Paragraph]) {
    let mut moved = Vec::new();
    each_control_in(paragraphs, &mut |control| {
        if let Control::Table(table) = control {
            drop_rows(table, &mut moved);
        }
    });
    if !moved.is_empty() {
        each_control_in(paragraphs, &mut |control| rebind_outside(control, &moved));
    }
}

/// 연 문서에서 이전 판이 남긴, 셀이 없는 행을 지운다. 그 뒤의 편집은 제가 만든 빈 행만 지우므로 편집마다 옛 행의
/// 계산식 주소를 따로 옮기지 않아도 된다. 주소가 잘못된 영역은 저장할 때까지 그대로 둔다.
pub(crate) fn drop_old_rows(doc: &mut Document) {
    settle_tables(doc, has_old_rows);
}

/// `wrong`인 표마다 셀이 없는 행을 지우고 표 밖으로 나간 영역을 자른다. 고친 구역은 원본 바이트를 버린다.
fn settle_tables(doc: &mut Document, wrong: fn(&Table) -> bool) {
    let mut moved = Vec::new();
    for section in (doc.sections.iter_mut()).filter(|section| any_table(section, wrong)) {
        section.raw_stream = None;
        each_control(section, |control| match control {
            Control::Table(table) if wrong(table) => settle(table, &mut moved),
            _ => {}
        });
    }
    if !moved.is_empty() {
        for section in &mut doc.sections {
            each_control(section, |control| rebind_outside(control, &moved));
        }
    }
}

/// 셀이 없는 행을 지우고 표 밖으로 나간 영역을 자른, 저장할 문서. 고칠 표가 없으면 그대로 빌린다.
// ponytail: 고칠 표가 있는 드문 문서만 통째로 복제하고 저장 예산(storage)에 세지 않는다.
pub(crate) fn for_save(doc: &Document) -> Cow<'_, Document> {
    if !(doc.sections.iter()).any(|section| any_table(section, unsettled)) {
        return Cow::Borrowed(doc);
    }
    let mut doc = doc.clone();
    settle_tables(&mut doc, unsettled);
    Cow::Owned(doc)
}

/// 이전 판이 HWPX에 따로 남긴 행 번호. 셀이 없는 행을 뺀 표를 본문에 쓰고 편집하던 표의 행 번호를 여기에 적었다.
/// PDF에서 가져온 테두리의 주인과 계산식 주소는 그 편집하던 표의 행 번호를 쓴다. 읽기만 하고 다시 쓰지 않는다.
pub(crate) const OLD_HWPX_ENTRY: &str = "META-INF/rhwp-table-row-grids.json";
pub(crate) const OLD_MAX_BYTES: usize = 4 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OldRecord {
    id: u32,
    fingerprint: [u8; 32],
    /// 본문에 쓴 표의 행 경계마다 편집하던 표의 행 경계.
    boundaries: Vec<u16>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct OldRecords {
    version: u8,
    records: Vec<OldRecord>,
}

/// 이전 판이 기록할 때 본문에 쓴 표를 알아보던 값.
fn old_fingerprint(table: &Table) -> [u8; 32] {
    let mut hash = Sha256::new();
    let common = &table.common;
    for value in [common.instance_id, common.width, common.height] {
        hash.update(value.to_le_bytes());
    }
    hash.update(table.row_count.to_le_bytes());
    hash.update(table.col_count.to_le_bytes());
    hash.update((table.cells.len() as u64).to_le_bytes());
    let mut cells: Vec<_> = table.cells.iter().collect();
    cells.sort_by_key(|cell| (cell.row, cell.col));
    for cell in cells {
        for value in [cell.row, cell.col, cell.row_span, cell.col_span] {
            hash.update(value.to_le_bytes());
        }
        hash.update(cell.width.to_le_bytes());
        hash.update(cell.height.to_le_bytes());
    }
    hash.update((table.zones.len() as u64).to_le_bytes());
    for zone in &table.zones {
        for value in [zone.start_row, zone.end_row, zone.start_col, zone.end_col] {
            hash.update(value.to_le_bytes());
        }
    }
    hash.finalize().into()
}

/// 기록이 맞는 표를 이전 판이 편집하던 행 번호로 되돌린다. 따로 저장한 값을 그 번호로 다 읽은 뒤
/// `drop_old_rows`가 다시 지운다. 다른 앱이 고쳐 기록이 맞지 않는 표는 그대로 둔다.
pub(crate) fn restore_old_rows(doc: &mut Document, bytes: &[u8]) {
    let Ok(old) = serde_json::from_slice::<OldRecords>(bytes) else {
        return;
    };
    if old.version != 1 {
        return;
    }
    let mut counts = BTreeMap::<u32, usize>::new();
    each_table(doc, |table| {
        *counts.entry(table.common.instance_id).or_default() += 1;
    });
    each_table(doc, |table| {
        let id = table.common.instance_id;
        let mut records = old.records.iter().filter(|record| record.id == id);
        let (Some(record), None) = (records.next(), records.next()) else {
            return;
        };
        let line = &record.boundaries;
        let rows = line.last().copied().unwrap_or(0);
        if counts.get(&id) != Some(&1)
            || record.fingerprint != old_fingerprint(table)
            || line.len() != usize::from(table.row_count) + 1
            || line[0] != 0
            || line.windows(2).any(|pair| pair[0] >= pair[1])
            || usize::from(rows) * usize::from(table.col_count) > MAX_TABLE_GRID_CELLS
            || !table.cells_fill_grid()
            || (table.zones.iter())
                .any(|zone| zone.start_row > zone.end_row || zone.end_row >= table.row_count)
        {
            return;
        }
        for cell in &mut table.cells {
            let end = line[usize::from(cell.row + cell.row_span)];
            cell.row = line[usize::from(cell.row)];
            cell.row_span = end - cell.row;
        }
        for zone in &mut table.zones {
            zone.start_row = line[usize::from(zone.start_row)];
            zone.end_row = line[usize::from(zone.end_row) + 1] - 1;
        }
        table.row_count = rows;
        table.rebuild_row_sizes();
        table.rebuild_grid();
    });
}

fn each_table(doc: &mut Document, mut visit: impl FnMut(&mut Table)) {
    for section in &mut doc.sections {
        each_control(section, |control| {
            if let Control::Table(table) = control {
                visit(table);
            }
        });
    }
}

/// 빈 자리나 겹친 셀 때문에 지우지 못한, 셀이 없는 행이 남았는가. 한컴은 그런 HWPX를 열지 못한다.
pub(crate) fn has_row_without_cells(doc: &Document) -> bool {
    (doc.sections.iter()).any(|section| any_table(section, Table::has_row_without_cells))
}
