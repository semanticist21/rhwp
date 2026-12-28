//! HWPX cannot reopen a table containing a row without a cell origin (#7998).
//! Project only redundant row cuts, leaving cell geometry/content and the live IR
//! unchanged. A bounded sidecar restores the latent split grid in rhwp; native
//! Hancom sees the ordinary projected table and may drop this private metadata.
use super::{
    control::Control,
    document::Document,
    paragraph::Paragraph,
    shape::ShapeObject,
    table::{Table, TableZone, MAX_TABLE_GRID_CELLS},
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    borrow::Cow,
    collections::{BTreeMap, BTreeSet},
};

pub(crate) const HWPX_ENTRY: &str = "META-INF/rhwp-table-row-grids.json";
pub(crate) const MAX_BYTES: usize = 4 * 1024 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Record {
    id: u32,
    fingerprint: [u8; 32],
    /// Projected row boundary -> original logical row boundary.
    boundaries: Vec<u16>,
    /// 셀이 시작·끝나지 않는 행에 걸쳐 경계 맵만으로 되돌리지 못하는 셀 영역의
    /// 원래 [시작 행, 끝 행]. 그런 영역이 하나라도 있으면 표의 모든 영역을 순서대로 적는다.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    zone_rows: Vec<[u16; 2]>,
}

/// 원래 행이 들어 있는 투영 행. 표 밖을 가리키는 행은 투영 표에서도 같은 거리만큼 밖에 둔다.
fn projected_row(boundaries: &[u16], row: u16) -> u16 {
    let rows = (boundaries.len() - 1) as u16;
    let end = boundaries[usize::from(rows)];
    if row >= end {
        return rows + (row - end);
    }
    boundaries.partition_point(|boundary| *boundary <= row) as u16 - 1
}

/// 경계 맵만으로 되돌린 셀 영역의 [시작 행, 끝 행].
fn restored_zone_rows(boundaries: &[u16], z: &TableZone) -> Option<[u16; 2]> {
    let start = *boundaries.get(usize::from(z.start_row))?;
    let end = *boundaries.get(usize::from(z.end_row) + 1)?;
    Some([start, end - 1])
}

/// 셀 영역이 그려지는 [시작 행, 시작 열, 끝 행, 끝 열)(끝은 다음 행·열). 끝 주소의 칸이 병합돼
/// 있으면 그 칸 끝까지다(렌더러와 같은 환산, #6619). 표 밖에서 시작하면 그리지 않는다.
fn zone_area(t: &Table, z: &TableZone) -> Option<[usize; 4]> {
    if z.start_row >= t.row_count {
        return None;
    }
    let last = t
        .cells
        .iter()
        .find(|c| c.row == z.end_row && c.col == z.end_col);
    let end = |address: u16, span: Option<u16>, count: u16| {
        (usize::from(address) + usize::from(span.unwrap_or(1).max(1))).min(usize::from(count))
    };
    Some([
        usize::from(z.start_row),
        usize::from(z.start_col),
        end(z.end_row, last.map(|c| c.row_span), t.row_count),
        end(z.end_col, last.map(|c| c.col_span), t.col_count),
    ])
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    version: u8,
    records: Vec<Record>,
}

fn fingerprint(t: &Table) -> [u8; 32] {
    fingerprint_with_storage(t, &crate::storage::Unbounded).expect("unbounded fingerprint")
}
fn budget_error(error: impl std::fmt::Display) -> String {
    format!("HWPX table grid: {error}")
}
fn fingerprint_with_storage<S: crate::storage::Storage>(
    t: &Table,
    storage: &S,
) -> Result<[u8; 32], String>
where
    S::Error: std::fmt::Display,
{
    let mut h = Sha256::new();
    for value in [t.common.instance_id, t.common.width, t.common.height] {
        h.update(value.to_le_bytes());
    }
    h.update(t.row_count.to_le_bytes());
    h.update(t.col_count.to_le_bytes());
    h.update((t.cells.len() as u64).to_le_bytes());
    let mut cells: Vec<_> = storage.collect(t.cells.iter()).map_err(budget_error)?;
    storage
        .stable_sort_by(&mut cells, |a, b| (a.row, a.col).cmp(&(b.row, b.col)))
        .map_err(budget_error)?;
    for c in cells {
        for value in [c.row, c.col, c.row_span, c.col_span] {
            h.update(value.to_le_bytes());
        }
        h.update(c.width.to_le_bytes());
        h.update(c.height.to_le_bytes());
    }
    h.update((t.zones.len() as u64).to_le_bytes());
    for z in &t.zones {
        for value in [z.start_row, z.end_row, z.start_col, z.end_col] {
            h.update(value.to_le_bytes());
        }
    }
    Ok(h.finalize().into())
}

fn projection(t: &Table) -> Result<Option<Vec<u16>>, String> {
    projection_with_storage(t, &crate::storage::Unbounded)
}
fn projection_with_storage<S: crate::storage::Storage>(
    t: &Table,
    storage: &S,
) -> Result<Option<Vec<u16>>, String>
where
    S::Error: std::fmt::Display,
{
    let mut origins = storage
        .filled(usize::from(t.row_count), false)
        .map_err(budget_error)?;
    for c in &t.cells {
        if let Some(row) = origins.get_mut(usize::from(c.row)) {
            *row = true;
        }
    }
    if origins.iter().all(|v| *v) {
        return Ok(None);
    }
    let error = || "HWPX 표의 빈 논리 행을 내용·경계 손실 없이 표현할 수 없습니다".to_string();
    let slots = usize::from(t.row_count) * usize::from(t.col_count);
    if slots == 0 || slots > MAX_TABLE_GRID_CELLS {
        return Err(error());
    }
    // Prove complete, nonoverlapping ownership from actual cells, not a cached
    // grid or the absence of visible border ink. A physical gap is not removable.
    let mut covered = storage.filled(slots, false).map_err(budget_error)?;
    let mut boundaries = BTreeSet::new();
    for value in [0, t.row_count] {
        storage.tree_entry::<u16, ()>().map_err(budget_error)?;
        boundaries.insert(value);
    }
    for c in &t.cells {
        let end_row = c.row.checked_add(c.row_span).ok_or_else(error)?;
        let end_col = c.col.checked_add(c.col_span).ok_or_else(error)?;
        if c.row_span == 0 || c.col_span == 0 || end_row > t.row_count || end_col > t.col_count {
            return Err(error());
        }
        for value in [c.row, end_row] {
            if !boundaries.contains(&value) {
                storage.tree_entry::<u16, ()>().map_err(budget_error)?;
                boundaries.insert(value);
            }
        }
        for row in c.row..end_row {
            for col in c.col..end_col {
                let index = usize::from(row) * usize::from(t.col_count) + usize::from(col);
                if std::mem::replace(&mut covered[index], true) {
                    return Err(error());
                }
            }
        }
    }
    if covered.iter().any(|v| !v) {
        return Err(error());
    }
    // 셀 영역의 끝 주소는 칸 주소다(#6619). 셀이 시작하지 않는 행에 걸친 영역은 그 행을
    // 덮는 셀까지 투영하고 원래 행은 기록에 남기므로, 영역이 행 경계를 새로 만들지 않는다.
    let boundaries: Vec<_> = storage.collect(boundaries).map_err(budget_error)?;
    if boundaries[..boundaries.len() - 1]
        .iter()
        .any(|r| !origins[usize::from(*r)])
    {
        return Err(error());
    }
    Ok(Some(boundaries))
}

#[derive(Debug, Default)]
pub(crate) struct Writer {
    ids: BTreeMap<u32, usize>,
    records: Vec<Record>,
    encoded_budget: usize,
    failure: Option<String>,
    /// 표준 XML의 셀 영역이 원래보다 넓게 그려지는 표가 있다.
    zones_widened: bool,
}

impl Writer {
    pub(crate) fn table<'a>(&mut self, t: &'a Table) -> Result<Cow<'a, Table>, String> {
        self.table_with_storage(t, &crate::storage::Unbounded)
    }
    pub(crate) fn table_with_storage<'a, S: crate::storage::Storage>(
        &mut self,
        t: &'a Table,
        storage: &S,
    ) -> Result<Cow<'a, Table>, String>
    where
        S::Error: std::fmt::Display,
    {
        self.table_with_reserved_ids_and_storage(t, &std::collections::HashSet::new(), storage)
    }
    pub(crate) fn table_with_reserved_ids_and_storage<'a, S: crate::storage::Storage>(
        &mut self,
        t: &'a Table,
        original_ids: &std::collections::HashSet<u32>,
        storage: &S,
    ) -> Result<Cow<'a, Table>, String>
    where
        S::Error: std::fmt::Display,
    {
        let result = self.project_with_storage(t, original_ids, storage);
        if let Err(error) = &result {
            if self.failure.is_none() {
                self.failure = Some(storage.string(error).map_err(budget_error)?);
            }
        }
        result
    }

    fn project<'a>(&mut self, t: &'a Table) -> Result<Cow<'a, Table>, String> {
        self.project_with_storage(
            t,
            &std::collections::HashSet::new(),
            &crate::storage::Unbounded,
        )
    }
    fn project_with_storage<'a, S: crate::storage::Storage>(
        &mut self,
        t: &'a Table,
        original_ids: &std::collections::HashSet<u32>,
        storage: &S,
    ) -> Result<Cow<'a, Table>, String>
    where
        S::Error: std::fmt::Display,
    {
        let boundaries = projection_with_storage(t, storage)?;
        let old_id = t.common.instance_id;
        let clashes = if boundaries.is_some() {
            self.ids.contains_key(&old_id)
        } else {
            self.records.iter().any(|record| record.id == old_id)
        };
        let id = if clashes {
            let mut fresh = u32::MAX;
            while self.ids.contains_key(&fresh) || original_ids.contains(&fresh) {
                storage.bytes(0).map_err(budget_error)?;
                fresh = fresh
                    .checked_sub(1)
                    .ok_or("HWPX 표 개체 ID를 발급할 수 없습니다")?;
            }
            fresh
        } else {
            old_id
        };
        if !self.ids.contains_key(&id) {
            storage.tree_entry::<u32, usize>().map_err(budget_error)?;
        }
        *self.ids.entry(id).or_default() += 1;
        let Some(boundaries) = boundaries else {
            return if id == old_id {
                Ok(Cow::Borrowed(t))
            } else {
                let mut renamed = storage.clone_table(t).map_err(budget_error)?;
                renamed.common.instance_id = id;
                Ok(Cow::Owned(renamed))
            };
        };
        // 표준 XML의 영역은 투영 행으로 적고, 경계 맵으로 되돌릴 수 없을 때만 원래 행을 남긴다.
        let mut projected = storage.clone_table(t).map_err(budget_error)?;
        let mut zone_rows_restorable = true;
        for z in &mut projected.zones {
            let original = [z.start_row, z.end_row];
            z.start_row = projected_row(&boundaries, z.start_row);
            z.end_row = projected_row(&boundaries, z.end_row);
            zone_rows_restorable &= restored_zone_rows(&boundaries, z) == Some(original);
        }
        let zone_rows = if zone_rows_restorable {
            Vec::new()
        } else {
            storage
                .collect(t.zones.iter().map(|z| [z.start_row, z.end_row]))
                .map_err(budget_error)?
        };
        // Bound the record allocation before serializing JSON (each u16 takes
        // at most six bytes including its separator, each zone pair at most 14;
        // the fixed record fits 512).
        self.encoded_budget = self
            .encoded_budget
            .checked_add(boundaries.len() * 6 + zone_rows.len() * 14 + 512)
            .filter(|bytes| *bytes <= MAX_BYTES)
            .ok_or("HWPX 표 격자 보존 정보가 크기 한도를 넘습니다")?;
        let index = |row| boundaries.binary_search(&row).expect("proven row boundary") as u16;
        projected.common.instance_id = id;
        projected.row_count = (boundaries.len() - 1) as u16;
        for c in &mut projected.cells {
            let end = index(c.row + c.row_span);
            c.row = index(c.row);
            c.row_span = end - c.row;
        }
        projected
            .rebuild_row_sizes_with_storage(storage)
            .map_err(budget_error)?;
        projected
            .rebuild_grid_with_storage(storage)
            .map_err(budget_error)?;
        self.zones_widened |= t.zones.iter().zip(&projected.zones).any(|(original, z)| {
            let standard = zone_area(&projected, z).map(|[top, left, bottom, right]| {
                let row = |index: usize| usize::from(boundaries[index]);
                [row(top), left, row(bottom), right]
            });
            standard != zone_area(t, original)
        });
        storage
            .push(
                &mut self.records,
                Record {
                    id,
                    fingerprint: fingerprint_with_storage(&projected, storage)?,
                    boundaries,
                    zone_rows,
                },
            )
            .map_err(budget_error)?;
        Ok(Cow::Owned(projected))
    }

    /// 우리 앱은 기록으로 되살리지만 다른 프로그램은 합친 칸까지 넓혀 그리는 셀 영역의 알림.
    pub(crate) fn zone_display_loss_with_storage<S: crate::storage::Storage>(
        &self,
        storage: &S,
    ) -> Result<Option<crate::serializer::content_loss::ContentLoss>, S::Error> {
        use crate::serializer::content_loss::*;
        if !self.zones_widened {
            return Ok(None);
        }
        Ok(Some(ContentLoss {
            code: ContentLossCode::MetadataReduced,
            subject: ContentLossSubject::Control,
            path: storage
                .string("합친 칸의 셀 영역: rhwp 왕복 보존, 한컴에는 합친 칸까지 넓혀 투영")?,
            reason: ContentLossReason::UnsupportedByOutputFormat,
            resource_id: None,
        }))
    }

    pub(crate) fn encode(&self) -> Result<Option<Vec<u8>>, String> {
        self.encode_with_storage(&crate::storage::Unbounded)
    }
    pub(crate) fn encode_with_storage<S: crate::storage::Storage>(
        &self,
        storage: &S,
    ) -> Result<Option<Vec<u8>>, String>
    where
        S::Error: std::fmt::Display,
    {
        // The paragraph writer can catch an individual control's error. Do not
        // turn a failed table projection into a successful package missing it.
        if let Some(error) = &self.failure {
            return Err(storage.string(error).map_err(budget_error)?);
        }
        if self.records.is_empty() {
            return Ok(None);
        }
        if self.records.iter().any(|r| self.ids.get(&r.id) != Some(&1)) {
            return Err("HWPX 표 격자 보존 대상의 개체 ID가 중복됩니다".into());
        }
        let mut writer = crate::serializer::budget_cursor::BudgetCursor::new(storage, MAX_BYTES);
        serde_json::to_writer(
            &mut writer,
            &EnvelopeRef {
                version: 1,
                records: &self.records,
            },
        )
        .map_err(budget_error)?;
        let bytes = writer.into_inner();
        if bytes.len() > MAX_BYTES {
            return Err("HWPX 표 격자 보존 정보가 크기 한도를 넘습니다".into());
        }
        Ok(Some(bytes))
    }
}

#[derive(Serialize)]
struct EnvelopeRef<'a> {
    version: u8,
    records: &'a [Record],
}

// Visit the canonical owned trees once. SectionDef controls mirror the master
// list and are deliberately not traversed a second time.
fn visit(ps: &mut [Paragraph], f: &mut impl FnMut(&mut Table), depth: usize) {
    if depth > 64 {
        return;
    }
    fn shape(s: &mut ShapeObject, f: &mut impl FnMut(&mut Table), depth: usize) {
        if depth > 64 {
            return;
        }
        if let Some(d) = s.drawing_mut() {
            if let Some(tb) = &mut d.text_box {
                visit(&mut tb.paragraphs, f, depth + 1);
            }
            if let Some(c) = &mut d.caption {
                visit(&mut c.paragraphs, f, depth + 1);
            }
        }
        if let ShapeObject::Group(g) = s {
            if let Some(c) = &mut g.caption {
                visit(&mut c.paragraphs, f, depth + 1);
            }
            for child in &mut g.children {
                shape(child, f, depth + 1);
            }
        }
        if let ShapeObject::Picture(p) = s {
            if let Some(c) = &mut p.caption {
                visit(&mut c.paragraphs, f, depth + 1);
            }
        }
    }
    for p in ps {
        for c in &mut p.controls {
            match c {
                Control::Table(t) => {
                    f(t);
                    for cell in &mut t.cells {
                        visit(&mut cell.paragraphs, f, depth + 1);
                    }
                    if let Some(c) = &mut t.caption {
                        visit(&mut c.paragraphs, f, depth + 1);
                    }
                }
                Control::Shape(s) => shape(s, f, depth + 1),
                Control::Picture(p) => {
                    if let Some(c) = &mut p.caption {
                        visit(&mut c.paragraphs, f, depth + 1);
                    }
                }
                Control::Header(h) => visit(&mut h.paragraphs, f, depth + 1),
                Control::Footer(h) => visit(&mut h.paragraphs, f, depth + 1),
                Control::Footnote(n) => visit(&mut n.paragraphs, f, depth + 1),
                Control::Endnote(n) => visit(&mut n.paragraphs, f, depth + 1),
                Control::HiddenComment(c) => visit(&mut c.paragraphs, f, depth + 1),
                Control::Field(c) => visit(&mut c.memo_paragraphs, f, depth + 1),
                _ => {}
            }
        }
    }
}

fn each(doc: &mut Document, mut f: impl FnMut(&mut Table)) {
    for s in &mut doc.sections {
        visit(&mut s.paragraphs, &mut f, 0);
        for master in &mut s.section_def.master_pages {
            visit(&mut master.paragraphs, &mut f, 0);
        }
    }
}

pub(crate) fn decode(doc: &mut Document, bytes: &[u8]) {
    if bytes.len() > MAX_BYTES {
        return;
    }
    let Ok(envelope) = serde_json::from_slice::<Envelope>(bytes) else {
        return;
    };
    if envelope.version != 1 {
        return;
    }
    let mut records = BTreeMap::new();
    for r in envelope.records {
        if r.boundaries.len() < 2
            || r.boundaries.len() > usize::from(u16::MAX) + 1
            || r.boundaries[0] != 0
            || r.boundaries.windows(2).any(|w| w[0] >= w[1])
            || records.insert(r.id, r).is_some()
        {
            return;
        }
    }
    let mut counts = BTreeMap::<u32, usize>::new();
    each(doc, |t| {
        *counts.entry(t.common.instance_id).or_default() += 1
    });
    each(doc, |t| {
        let Some(r) = records.get(&t.common.instance_id) else {
            return;
        };
        if counts.get(&r.id) != Some(&1)
            || fingerprint(t) != r.fingerprint
            || r.boundaries.len() != usize::from(t.row_count) + 1
        {
            return;
        }
        let rows = *r.boundaries.last().unwrap();
        if usize::from(rows) * usize::from(t.col_count) > MAX_TABLE_GRID_CELLS {
            return;
        }
        // Validate every index before mutation; stale/foreign metadata is ignored.
        if t.cells.iter().any(|c| {
            c.row_span == 0
                || c.row
                    .checked_add(c.row_span)
                    .is_none_or(|e| e > t.row_count)
        }) {
            return;
        }
        let zone_rows: Option<Vec<_>> = if r.zone_rows.is_empty() {
            t.zones
                .iter()
                .map(|z| restored_zone_rows(&r.boundaries, z))
                .collect()
        } else {
            // 기록한 원래 행은 표준 XML의 영역으로 다시 투영될 때만 믿는다.
            (r.zone_rows.len() == t.zones.len()
                && t.zones.iter().zip(&r.zone_rows).all(|(z, rows)| {
                    rows.map(|row| projected_row(&r.boundaries, row)) == [z.start_row, z.end_row]
                }))
            .then(|| r.zone_rows.clone())
        };
        let Some(zone_rows) = zone_rows else {
            return;
        };
        for c in &mut t.cells {
            let end = r.boundaries[usize::from(c.row + c.row_span)];
            c.row = r.boundaries[usize::from(c.row)];
            c.row_span = end - c.row;
        }
        for (z, rows) in t.zones.iter_mut().zip(zone_rows) {
            [z.start_row, z.end_row] = rows;
        }
        t.row_count = rows;
        t.rebuild_row_sizes();
        t.rebuild_grid();
    });
}
