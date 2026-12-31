//! Structural edits may inherit a native border only after proving the complete
//! retained source ink has that native equivalent. Arbitrary paint is not a style.
use super::table_ops::SplitBorderFills;
use super::table_path_ops::Reflow;
use crate::{
    document_core::DocumentCore,
    error::HwpError,
    model::{
        bin_data::{self, BinDataContent},
        border_paint::{
            outside_binding, outside_owner, picture_digest, valid_paint, CellBorderPaint, PaintRef,
            Resources,
        },
        control::Control,
        document::Document,
        paragraph::Paragraph,
        pdf_stroke::PdfStroke,
        shape::{HorzAlign, HorzRelTo, VertAlign, VertRelTo},
        style::{border_width_index, BorderFill, BorderLineType, BORDER_WIDTHS},
        table::Table,
    },
};
use std::collections::{BTreeMap, BTreeSet};

const UNSUPPORTED: &str = "PDF 경계의 행·열 편집에는 완전한 연속 불투명 실선의 동등성이 필요합니다";
fn error() -> HwpError {
    HwpError::RenderError(UNSUPPORTED.into())
}
type Rect = [f64; 4];
pub(super) type Key = (bool, usize, usize); // horizontal, boundary index, interval index
#[derive(Clone, Copy)]
pub(super) enum StructureEdit {
    InsertRow(u16, bool),
    InsertColumn(u16, bool),
    DeleteRow(u16),
    DeleteColumn(u16),
    /// 셀 합치기: (시작 행, 시작 열, 끝 행, 끝 열).
    Merge(u16, u16, u16, u16),
    /// 합친 셀 풀기: (행, 열).
    Unmerge(u16, u16),
    /// 셀 하나 나누기: (행, 열, 줄 수, 칸 수, 줄 높이를 같게, 먼저 합치기 풀기).
    SplitInto(u16, u16, u16, u16, bool, crate::model::table::CellSplitMode),
    /// 셀 범위 나누기: (시작 행, 시작 열, 끝 행, 끝 열, 줄 수, 칸 수, 줄 높이를 같게).
    SplitRange(u16, u16, u16, u16, u16, u16, bool),
}
impl StructureEdit {
    /// 줄·칸을 지울 때 개체가 사라지거나 남은 칸의 번호 순서가 달라지는지 본다.
    pub(super) fn affects_object_numbers(self, table: &mut Table) -> bool {
        if let Self::DeleteRow(row) = self {
            // 지운 줄에서 시작한 세로 병합 셀보다 다음 줄의 왼쪽 셀이 앞으로 온다.
            let rightmost = table
                .cells
                .iter_mut()
                .filter(|cell| cell.row == row && cell.row_span > 1)
                .filter_map(|cell| {
                    super::clipboard::pasted_numbers(&mut cell.paragraphs)
                        .objects
                        .then_some(cell.col)
                })
                .max();
            if rightmost.is_some_and(|col| {
                table.cells.iter_mut().any(|cell| {
                    row.checked_add(1) == Some(cell.row)
                        && cell.col < col
                        && super::clipboard::pasted_numbers(&mut cell.paragraphs).objects
                })
            }) {
                return true;
            }
        }
        matches!(self, Self::DeleteRow(_) | Self::DeleteColumn(_))
            && table.cells.iter_mut().any(|cell| {
                self.destination(cell).is_none()
                    && cell
                        .paragraphs
                        .iter_mut()
                        .flat_map(|para| &mut para.controls)
                        .any(super::clipboard::erases_object_numbers)
            })
    }

    /// 줄·칸을 지울 때 주석이 사라지거나 남은 칸의 번호 순서가 달라질 수 있는지 본다.
    pub(super) fn affects_note_numbers(self, table: &mut Table) -> bool {
        matches!(self, Self::DeleteRow(_) | Self::DeleteColumn(_))
            && table.cells.iter_mut().any(|cell| {
                let numbers = super::clipboard::pasted_numbers(&mut cell.paragraphs);
                numbers.footnotes || numbers.endnotes
            })
    }

    /// 테두리를 그림으로 그린 표에 쓴다. 그림이 선을 정하므로 나눈 셀의 테두리 정의는 그대로 둔다.
    pub(super) fn apply(
        self,
        table: &mut Table,
        inherit: impl FnMut(&crate::model::table::Cell, &crate::model::table::Cell),
    ) -> Result<(), String> {
        self.apply_with_borders(table, inherit, &mut SplitBorderFills::new(&[]))
    }

    fn apply_with_borders(
        self,
        table: &mut Table,
        inherit: impl FnMut(&crate::model::table::Cell, &crate::model::table::Cell),
        borders: &mut SplitBorderFills,
    ) -> Result<(), String> {
        match self {
            Self::InsertRow(i, below) => table.insert_row_inheriting(i, below, inherit),
            Self::InsertColumn(i, right) => table.insert_column_inheriting(i, right, inherit),
            Self::DeleteRow(i) => table.delete_row(i),
            Self::DeleteColumn(i) => table.delete_column(i),
            Self::Merge(r0, c0, r1, c1) => {
                table.merge_cells(r0, c0, r1, c1)?;
                // 띠는 줄어든 격자의 바깥 변으로 다시 그린다.
                super::table_ops::collapse_merged_grid(table, (r0, c0, r1, c1));
                Ok(())
            }
            Self::Unmerge(r, c) => table.split_cell(r, c),
            Self::SplitInto(r, c, n, m, equal, mode) => {
                table.split_cell_into_with_borders(r, c, n, m, equal, mode, &mut |id, side| {
                    borders.for_new_cell(id, side)
                })
            }
            Self::SplitRange(r0, c0, r1, c1, n, m, equal) => table
                .split_cells_in_range_with_borders(r0, c0, r1, c1, n, m, equal, &mut |id, side| {
                    borders.for_new_cell(id, side)
                }),
        }
    }
    /// 합치기·나누기는 셀 좌표가 아니라 셀 상자의 자리로 원래 테두리를 잇는다.
    pub(super) fn topology(self) -> bool {
        matches!(
            self,
            Self::Merge(..) | Self::Unmerge(..) | Self::SplitInto(..) | Self::SplitRange(..)
        )
    }
    /// Coordinates of a surviving original cell, never a template guess.
    pub(super) fn destination(self, cell: &crate::model::table::Cell) -> Option<(u16, u16)> {
        let (row, col) = (cell.row, cell.col);
        Some(match self {
            Self::InsertRow(i, below) => (
                row.checked_add(u16::from(u32::from(row) >= u32::from(i) + u32::from(below)))?,
                col,
            ),
            Self::InsertColumn(i, right) => (
                row,
                col.checked_add(u16::from(u32::from(col) >= u32::from(i) + u32::from(right)))?,
            ),
            Self::DeleteRow(i) if row == i && cell.row_span == 1 => return None,
            Self::DeleteColumn(i) if col == i && cell.col_span == 1 => return None,
            Self::DeleteRow(i) => (row - u16::from(row > i), col),
            Self::DeleteColumn(i) => (row, col - u16::from(col > i)),
            Self::Merge(..) | Self::Unmerge(..) | Self::SplitInto(..) | Self::SplitRange(..) => {
                return None
            }
        })
    }
}
struct Edge {
    color: u32,
    width: Option<u8>,
    rectangle: bool,
    pen: f64,
    source_pen: f64,
    rects: Vec<Rect>,
}
struct Proof<'a> {
    table: &'a Table,
    x: Vec<f64>,
    y: Vec<f64>,
    resources: Resources<'a>,
    contents: &'a [BinDataContent],
    strokes: BTreeMap<u16, (PdfStroke, [f64; 2])>,
    edges: BTreeMap<Key, Edge>,
    work: usize,
    z: [[Option<i32>; 2]; 2], // inside/outside, vertical/horizontal
    layer_range: Option<(i32, i32)>,
}
fn boundaries(sizes: Vec<u32>) -> Vec<f64> {
    let mut out = vec![0.];
    for n in sizes {
        out.push(out.last().unwrap() + f64::from(n));
    }
    out
}
pub(super) fn side_keys(c: &crate::model::table::Cell, side: usize) -> impl Iterator<Item = Key> {
    let (r, col, rs, cs) = (
        c.row as usize,
        c.col as usize,
        c.row_span as usize,
        c.col_span as usize,
    );
    let (horizontal, boundary, start, end) = match side {
        0 => (false, col, r, r + rs),
        1 => (false, col + cs, r, r + rs),
        2 => (true, r, col, col + cs),
        _ => (true, r + rs, col, col + cs),
    };
    (start..end).map(move |interval| (horizontal, boundary, interval))
}
pub(super) struct Grid {
    pub x: Vec<f64>,
    pub y: Vec<f64>,
    pub edges: BTreeSet<Key>,
}
/// 어느 셀 변도 지나지 않는 격자선(줄·칸 전체를 합친 뒤 남는 선)을 뺀 선 번호. 한컴은 그 선을
/// 지우지 않고 격자에 남겨 두므로 줄·칸 수는 그대로다. `used[line]`이 거짓인 선은 셀 폭·높이로
/// 자리를 알 수 없다.
pub(super) fn used_lines(table: &Table, rows: bool) -> Vec<bool> {
    let count = usize::from(if rows {
        table.row_count
    } else {
        table.col_count
    });
    let mut used = vec![false; count + 1];
    used[0] = true;
    used[count] = true;
    for c in &table.cells {
        let (start, span) = if rows {
            (c.row, c.row_span)
        } else {
            (c.col, c.col_span)
        };
        for line in [usize::from(start), usize::from(start) + usize::from(span)] {
            if let Some(u) = used.get_mut(line) {
                *u = true;
            }
        }
    }
    used
}
/// 쓰는 선만으로 잰 자리를 원래 선 번호로 펼친다. 쓰지 않는 선은 양옆 쓰는 선 사이에 고르게 둔다:
/// 어느 셀 변도 아니므로 그 자리는 테두리 그림에 쓰이지 않고 구간을 나눌 뿐이다.
fn expand(compact: &[f64], used: &[bool]) -> Vec<f64> {
    let mut out = vec![0.; used.len()];
    let mut k = 0;
    let mut prev = 0;
    for line in 1..used.len() {
        if !used[line] {
            continue;
        }
        k += 1;
        out[line] = compact[k];
        for gap in prev + 1..line {
            let t = (gap - prev) as f64 / (line - prev) as f64;
            out[gap] = (out[prev] + (out[line] - out[prev]) * t).round();
        }
        prev = line;
    }
    out
}
/// A complete tiling, not a dense set of 1x1 origins. An interior cut of a
/// merged cell is not a physical border and must never be synthesized.
pub(super) fn grid(table: &Table) -> Result<Grid, HwpError> {
    let slots = usize::from(table.row_count) * usize::from(table.col_count);
    if slots == 0 || slots > 4096 || table.cell_spacing != 0 || !table.zones.is_empty() {
        return Err(error());
    }
    for c in &table.cells {
        let end_row = c.row.checked_add(c.row_span).ok_or_else(error)?;
        let end_col = c.col.checked_add(c.col_span).ok_or_else(error)?;
        if c.row_span == 0
            || c.col_span == 0
            || end_row > table.row_count
            || end_col > table.col_count
        {
            return Err(error());
        }
    }
    let (used_x, used_y) = (used_lines(table, false), used_lines(table, true));
    let (x, y) = if used_x.iter().chain(&used_y).all(|&u| u) {
        (
            boundaries(table.get_column_widths()),
            boundaries(table.get_row_heights()),
        )
    } else {
        // 쓰지 않는 선을 뺀 표에서 칸 폭·줄 높이를 잰다.
        let index = |used: &[bool]| {
            let mut next = 0u16;
            used.iter()
                .map(|&u| {
                    let at = next;
                    next += u16::from(u);
                    at
                })
                .collect::<Vec<u16>>()
        };
        let (ix, iy) = (index(&used_x), index(&used_y));
        let compact = Table {
            row_count: iy[usize::from(table.row_count)],
            col_count: ix[usize::from(table.col_count)],
            cells: table
                .cells
                .iter()
                .map(|c| {
                    let (r, col) = (usize::from(c.row), usize::from(c.col));
                    let (rb, cb) = (r + usize::from(c.row_span), col + usize::from(c.col_span));
                    crate::model::table::Cell {
                        row: iy[r],
                        col: ix[col],
                        row_span: iy[rb] - iy[r],
                        col_span: ix[cb] - ix[col],
                        width: c.width,
                        height: c.height,
                        ..Default::default()
                    }
                })
                .collect(),
            ..Default::default()
        };
        (
            expand(&boundaries(compact.get_column_widths()), &used_x),
            expand(&boundaries(compact.get_row_heights()), &used_y),
        )
    };
    // 한컴처럼 글이 줄보다 크면 칸 높이는 그대로 두고 표 높이만 늘어난다. 그 표도 셀 높이가 격자다.
    if x.last().copied() != Some(f64::from(table.common.width))
        || !y
            .last()
            .is_some_and(|&h| h <= f64::from(table.common.height))
    {
        return Err(error());
    }
    let mut covered = vec![false; slots];
    let mut edges = BTreeSet::new();
    for c in &table.cells {
        let (end_row, end_col) = (c.row + c.row_span, c.col + c.col_span);
        if f64::from(c.width) != x[end_col as usize] - x[c.col as usize]
            || f64::from(c.height) != y[end_row as usize] - y[c.row as usize]
        {
            return Err(error());
        }
        for row in c.row..end_row {
            for col in c.col..end_col {
                if std::mem::replace(
                    &mut covered
                        [usize::from(row) * usize::from(table.col_count) + usize::from(col)],
                    true,
                ) {
                    return Err(error());
                }
            }
        }
        for side in 0..4 {
            edges.extend(side_keys(c, side));
        }
    }
    if covered.iter().any(|v| !v) {
        return Err(error());
    }
    Ok(Grid { x, y, edges })
}
fn intersect(a: Rect, b: Rect) -> Option<Rect> {
    let r = [
        a[0].max(b[0]),
        a[1].max(b[1]),
        a[2].min(b[2]),
        a[3].min(b[3]),
    ];
    (r[0] < r[2] && r[1] < r[3]).then_some(r)
}
impl Proof<'_> {
    fn tick(&mut self) -> Result<(), HwpError> {
        self.work += 1;
        if self.work > 200_000 {
            return Err(error());
        }
        Ok(())
    }
    fn add(
        &mut self,
        ctrl: &Control,
        ci: usize,
        tag: CellBorderPaint,
        outside: bool,
    ) -> Result<(), HwpError> {
        self.tick()?;
        let z = PaintRef::from_control(ctrl)
            .ok_or_else(error)?
            .common()
            .z_order;
        let range = self.layer_range.get_or_insert((z, z));
        range.0 = range.0.min(z);
        range.1 = range.1.max(z);
        let mask = tag.mask().ok_or_else(error)?;
        for side in 0..4 {
            if mask & (1 << side) != 0 {
                let slot = &mut self.z[usize::from(outside)][side / 2];
                slot.get_or_insert(z);
            }
        }
        if let Control::Shape(shape) = ctrl {
            return self.add_rectangle(shape, ci, tag, outside);
        }
        let Control::Picture(p) = ctrl else {
            return Err(error());
        };
        let id = p.image_attr.bin_data_id;
        if let std::collections::btree_map::Entry::Vacant(e) = self.strokes.entry(id) {
            let i = bin_data::content_index(self.contents, id).ok_or_else(error)?;
            let bytes = self.contents[i]
                .data
                .load_limited(bin_data::MAX_BIN_DATA_BYTES)
                .ok_or_else(error)?;
            let s = PdfStroke::read(&bytes).ok_or_else(error)?;
            if s.alpha != 1. || !s.dash.is_empty() {
                return Err(error());
            }
            let dim = [
                u32::from_be_bytes(bytes[16..20].try_into().unwrap()) as f64 * 75.,
                u32::from_be_bytes(bytes[20..24].try_into().unwrap()) as f64 * 75.,
            ];
            e.insert((s, dim));
        }
        let (s, dim) = &self.strokes[&id];
        let c = &self.table.cells[ci];
        let a = &p.common;
        let origin = if outside {
            [
                f64::from(a.horizontal_offset as i32)
                    - f64::from(self.table.common.horizontal_offset as i32),
                f64::from(a.vertical_offset as i32)
                    - f64::from(self.table.common.vertical_offset as i32),
            ]
        } else {
            [
                self.x[c.col as usize]
                    + f64::from(c.padding.left)
                    + f64::from(a.horizontal_offset as i32),
                self.y[c.row as usize]
                    + f64::from(c.padding.top)
                    + f64::from(a.vertical_offset as i32),
            ]
        };
        let crop = [
            f64::from(p.crop.left) / dim[0] * s.frame[0],
            f64::from(p.crop.top) / dim[1] * s.frame[1],
            f64::from(p.crop.right) / dim[0] * s.frame[0],
            f64::from(p.crop.bottom) / dim[1] * s.frame[1],
        ];
        let scale = [
            f64::from(a.width) / (crop[2] - crop[0]),
            f64::from(a.height) / (crop[3] - crop[1]),
        ];
        let map = |r: Rect| {
            [
                origin[0] + (r[0] - crop[0]) * scale[0],
                origin[1] + (r[1] - crop[1]) * scale[1],
                origin[0] + (r[2] - crop[0]) * scale[0],
                origin[1] + (r[3] - crop[1]) * scale[1],
            ]
        };
        let mask = tag.mask().ok_or_else(error)?;
        for side in 0..4 {
            if mask & (1 << side) == 0 {
                continue;
            }
            for k in side_keys(c, side) {
                let (at, lo, hi) = if k.0 {
                    (self.y[k.1], self.x[k.2], self.x[k.2 + 1])
                } else {
                    (self.x[k.1], self.y[k.2], self.y[k.2 + 1])
                };
                let pen = s.width * scale[if k.0 { 1 } else { 0 }];
                let width = border_width_index(pen * 25.4 / 7200.);
                // One source HWPUNIT of quantization, never a nearest-bucket visual approximation.
                let width = ((BORDER_WIDTHS[width as usize].0 * 7200. / 25.4 - pen).abs()
                    <= 1.00001)
                    .then_some(width);
                // PdfStroke already carries the model's ColorRef, like BorderFill.
                let color = s.color;
                let edge = self.edges.entry(k).or_insert_with(|| Edge {
                    color,
                    width,
                    pen: width.map_or(pen, |w| BORDER_WIDTHS[w as usize].0 * 7200. / 25.4),
                    source_pen: pen,
                    rectangle: false,
                    rects: vec![],
                });
                // Promote only when every fragment proves the same native width.
                // Near a bucket boundary, independently quantized halves can have
                // different native eligibility while still describing one source
                // pen. Preserve that pen instead of rejecting it or rounding it.
                let same_native = edge.width.is_some() && edge.width == width;
                if edge.rectangle
                    || edge.color != color
                    || ((if same_native {
                        edge.pen
                    } else {
                        edge.source_pen
                    }) - pen)
                        .abs()
                        > 1.00001
                {
                    return Err(error());
                }
                if !same_native {
                    edge.width = None;
                    edge.pen = edge.source_pen;
                }
                for e in std::iter::once(s.endpoints).chain(s.segments.iter().copied()) {
                    self.work += 1;
                    if self.work > 200_000 {
                        return Err(error());
                    }
                    if (e[1] == e[3]) != k.0 {
                        continue;
                    }
                    let center = map(e);
                    if ((if k.0 { center[1] } else { center[0] }) - at).abs() > 1. {
                        continue;
                    }
                    let band = if k.0 {
                        [
                            e[0].min(e[2]),
                            e[1] - s.width / 2.,
                            e[0].max(e[2]),
                            e[1] + s.width / 2.,
                        ]
                    } else {
                        [
                            e[0] - s.width / 2.,
                            e[1].min(e[3]),
                            e[0] + s.width / 2.,
                            e[1].max(e[3]),
                        ]
                    };
                    if let Some(r) = intersect(band, crop).map(map) {
                        let want = if k.0 {
                            [lo, at - pen / 2., hi, at + pen / 2.]
                        } else {
                            [at - pen / 2., lo, at + pen / 2., hi]
                        };
                        if let Some(r) = intersect(r, want) {
                            edge.rects.push(r);
                        }
                    }
                }
            }
        }
        Ok(())
    }
    fn add_rectangle(
        &mut self,
        shape: &crate::model::shape::ShapeObject,
        ci: usize,
        tag: CellBorderPaint,
        outside: bool,
    ) -> Result<(), HwpError> {
        use crate::model::shape::ShapeObject;
        let ShapeObject::Rectangle(r) = shape else {
            return Err(error());
        };
        let mask = tag.mask().ok_or_else(error)?;
        // A single axial band has an unambiguous cross-section. Other retained
        // fills/compound roles are never reinterpreted as a complete solid pen.
        if mask.count_ones() != 1 {
            return Err(error());
        }
        let side = mask.trailing_zeros() as usize;
        let c = &self.table.cells[ci];
        let a = &r.common;
        let x = f64::from(a.horizontal_offset as i32)
            + if outside {
                -f64::from(self.table.common.horizontal_offset as i32)
            } else {
                self.x[c.col as usize] + f64::from(c.padding.left)
            };
        let y = f64::from(a.vertical_offset as i32)
            + if outside {
                -f64::from(self.table.common.vertical_offset as i32)
            } else {
                self.y[c.row as usize] + f64::from(c.padding.top)
            };
        let color = r
            .drawing
            .fill
            .solid
            .as_ref()
            .ok_or_else(error)?
            .background_color;
        for k in side_keys(c, side) {
            let edge = self.edges.entry(k).or_insert_with(|| Edge {
                color,
                width: None,
                pen: 0.,
                source_pen: 0.,
                rectangle: true,
                rects: Vec::new(),
            });
            if !edge.rectangle || edge.color != color {
                return Err(error());
            }
            edge.rects
                .push([x, y, x + f64::from(a.width), y + f64::from(a.height)]);
        }
        Ok(())
    }
    fn complete(&mut self) -> Result<(), HwpError> {
        for (&(h, line, _), edge) in &mut self.edges {
            if !edge.rectangle {
                continue;
            }
            let at = if h { self.y[line] } else { self.x[line] };
            let cross = if h { 1 } else { 0 };
            let lo = edge
                .rects
                .iter()
                .map(|r| r[cross])
                .fold(f64::INFINITY, f64::min);
            let hi = edge
                .rects
                .iter()
                .map(|r| r[cross + 2])
                .fold(f64::NEG_INFINITY, f64::max);
            if ((lo + hi) / 2. - at).abs() > 0.5 {
                return Err(error());
            }
            edge.pen = hi - lo;
            // Retain the exact band on subsequent edits; do not promote the
            // integer split of an odd pen into a slightly wider native bucket.
        }
        // Cover the full physical pen, including the neighbour/outside half.
        // A narrow crop or a partially erased side never acquires a full border.
        for (&(h, line, interval), edge) in &self.edges {
            let (at, lo, hi) = if h {
                (self.y[line], self.x[interval], self.x[interval + 1])
            } else {
                (self.x[line], self.y[interval], self.y[interval + 1])
            };
            let along = if h { 0 } else { 1 };
            let cross = 1 - along;
            let mut cuts = vec![lo, hi];
            for r in &edge.rects {
                // Physical HWP crop endpoints are integer HWPUNITs; their
                // inverse source projection can differ by one such unit.
                // This bounds proof uncertainty, never changes painted geometry.
                cuts.extend([r[along] - 1., r[along + 2] + 1.]);
            }
            cuts.sort_by(f64::total_cmp);
            cuts.dedup();
            for pair in cuts.windows(2) {
                self.work += edge.rects.len();
                if self.work > 200_000 {
                    return Err(error());
                }
                let mid = (pair[0] + pair[1]) / 2.;
                if mid < lo || mid > hi {
                    continue;
                }
                let mut bands: Vec<_> = edge
                    .rects
                    .iter()
                    .filter(|r| r[along] - 1. <= mid && r[along + 2] + 1. >= mid)
                    .map(|r| (r[cross], r[cross + 2]))
                    .collect();
                bands.sort_by(|a, b| a.0.total_cmp(&b.0));
                let mut end = at - edge.pen / 2.;
                for (a, b) in bands {
                    if a > end + 1. {
                        return Err(error());
                    }
                    end = end.max(b);
                }
                if end < at + edge.pen / 2. - 1. {
                    return Err(error());
                }
            }
        }
        Ok(())
    }
}

struct Prepared {
    parent: Paragraph,
    fills: Vec<BorderFill>,
    bands: Option<super::border_paint_bands::Bands>,
}

/// Opaque ink of one colour commutes with itself. Coalescing its source ranks
/// is safe only if no noncommuting drawing lies between (or ties) those ranks.
/// Inspect the candidate after removing only authenticated border pieces; the
/// nested table/content controls remain in this scan. Unranked drawing types
/// are not presumed harmless. No bbox proximity or hidden-paint assumption.
fn preserves_layer_order(
    doc: &Document,
    si: usize,
    pi: usize,
    candidate: &Paragraph,
    range: (i32, i32),
    strokes: &mut BTreeMap<u16, (PdfStroke, [f64; 2])>,
    color: u32,
) -> bool {
    if range.0 == range.1 {
        return true;
    }
    let mut stack = Vec::new();
    let mut resources = Resources::new(&doc.bin_data_content);
    for (s, section) in doc.sections.iter().enumerate() {
        for (p, paragraph) in section.paragraphs.iter().enumerate() {
            let paragraph = if s == si && p == pi {
                candidate
            } else {
                paragraph
            };
            if paragraph.controls.len() > 200_000 - stack.len() {
                return false;
            }
            stack.extend(&paragraph.controls);
        }
    }
    let mut work = 0;
    while let Some(control) = stack.pop() {
        work += 1;
        if work > 200_000 {
            return false;
        }
        let common = match control {
            Control::Picture(p) => Some(&p.common),
            Control::Table(t) => {
                for cell in &t.cells {
                    for p in &cell.paragraphs {
                        if p.controls.len() > 200_000 - stack.len() {
                            return false;
                        }
                        stack.extend(&p.controls);
                    }
                }
                Some(&t.common)
            }
            Control::Shape(s) => {
                if let Some(tb) = s.drawing().and_then(|d| d.text_box.as_ref()) {
                    for p in &tb.paragraphs {
                        if p.controls.len() > 200_000 - stack.len() {
                            return false;
                        }
                        stack.extend(&p.controls);
                    }
                }
                Some(s.common())
            }
            Control::Equation(e) => Some(&e.common),
            Control::Form(_) | Control::Unknown(_) => return false,
            _ => None,
        };
        if stack.len() > 200_000 {
            return false;
        }
        if !common.is_some_and(|a| (range.0..=range.1).contains(&a.z_order)) {
            continue;
        }
        // After save/reopen every owned border may already be a rectangle.
        // Verify the retained PNG independently of having an owned PNG peer.
        // A successful colour/order proof never grants deletion authority.
        let Control::Picture(p) = control else {
            return false;
        };
        if p.border_attr.width != 0 || picture_digest(p, &mut resources).is_none() {
            return false;
        }
        let id = p.image_attr.bin_data_id;
        if let std::collections::btree_map::Entry::Vacant(entry) = strokes.entry(id) {
            let Some(i) = bin_data::content_index(&doc.bin_data_content, id) else {
                return false;
            };
            let Some(bytes) = doc.bin_data_content[i]
                .data
                .load_limited(bin_data::MAX_BIN_DATA_BYTES)
            else {
                return false;
            };
            let Some(stroke) = PdfStroke::read(&bytes) else {
                return false;
            };
            let dim = [
                u32::from_be_bytes(bytes[16..20].try_into().unwrap()) as f64 * 75.,
                u32::from_be_bytes(bytes[20..24].try_into().unwrap()) as f64 * 75.,
            ];
            entry.insert((stroke, dim));
        }
        let (stroke, _) = &strokes[&id];
        if stroke.color != color || stroke.alpha != 1. {
            return false;
        }
    }
    true
}

fn prepare(doc: &Document, si: usize, pi: usize, ti: usize) -> Result<Option<Prepared>, HwpError> {
    let Some(parent) = doc.sections.get(si).and_then(|s| s.paragraphs.get(pi)) else {
        return Ok(None); // Preserve the ordinary API's index/type diagnostics.
    };
    prepare_in(doc, parent, ti, Some((si, pi)))
}

/// `prepare`를 표가 든 아무 문단(칸 안 표면 바깥 칸의 문단)에서 한다. `layer`는 본문 문단 자리이며,
/// 칸 안 표처럼 없으면 쪽 기준 띠의 그리기 차례를 증명할 수 없어 띠가 필요한 표는 받지 않는다.
fn prepare_in(
    doc: &Document,
    parent: &Paragraph,
    ti: usize,
    layer: Option<(usize, usize)>,
) -> Result<Option<Prepared>, HwpError> {
    let Some(Control::Table(table)) = parent.controls.get(ti) else {
        return Ok(None);
    };
    let has_cell = table
        .cells
        .iter()
        .flat_map(|c| &c.paragraphs)
        .flat_map(|p| &p.controls)
        .filter_map(PaintRef::from_control)
        .any(|p| p.common().cell_border_paint.is_some());
    let has_outside = parent
        .controls
        .iter()
        .filter_map(PaintRef::from_control)
        .filter_map(outside_binding)
        .any(|v| v.0 == table.common.instance_id);
    if !has_cell && !has_outside {
        return Ok(None);
    }
    let Grid {
        x,
        y,
        edges: expected,
    } = grid(table)?;
    if has_outside
        && (table.common.treat_as_char
            || table.common.horz_rel_to != HorzRelTo::Paper
            || table.common.vert_rel_to != VertRelTo::Paper
            || table.common.horz_align != HorzAlign::Left
            || table.common.vert_align != VertAlign::Top)
    {
        return Err(error());
    }
    let mut proof = Proof {
        table,
        x,
        y,
        resources: Resources::new(&doc.bin_data_content),
        contents: &doc.bin_data_content,
        strokes: BTreeMap::new(),
        edges: BTreeMap::new(),
        work: 0,
        z: [[None; 2]; 2],
        layer_range: None,
    };
    let mut remove = Vec::new();
    let last_table = parent
        .controls
        .iter()
        .rposition(|c| matches!(c, Control::Table(_)))
        .unwrap_or(ti);
    for (i, ctrl) in parent.controls.iter().enumerate() {
        let Some(p) = PaintRef::from_control(ctrl) else {
            continue;
        };
        if !outside_binding(p).is_some_and(|v| v.0 == table.common.instance_id) {
            continue;
        }
        let (ci, tag) = outside_owner(p, table, &mut proof.resources).ok_or_else(error)?;
        if i <= last_table {
            return Err(error());
        }
        proof.add(ctrl, ci, tag, true)?;
        remove.push(i);
    }
    let mut candidate = super::border_paint_edit::without(parent, &remove, &[]);
    let Control::Table(out) = &mut candidate.controls[ti] else {
        unreachable!()
    };
    for (ci, cell) in table.cells.iter().enumerate() {
        for (pi, p) in cell.paragraphs.iter().enumerate() {
            let mut remove = Vec::new();
            for (i, ctrl) in p.controls.iter().enumerate() {
                let Some(paint) = PaintRef::from_control(ctrl) else {
                    continue;
                };
                if paint.common().cell_border_paint.is_none() {
                    continue;
                }
                let tag = valid_paint(table.common.instance_id, cell, paint, &mut proof.resources)
                    .ok_or_else(error)?;
                proof.add(ctrl, ci, tag, false)?;
                remove.push(i);
            }
            out.cells[ci].paragraphs[pi] = super::border_paint_edit::without(p, &remove, &[]);
        }
    }
    proof.complete()?;
    let custom = proof.edges.values().any(|e| e.width.is_none());
    if custom {
        // Cell paint uses Para/Column anchors. table_cell_content positions a
        // later paragraph or a vertically aligned text block at a different
        // origin. This proof uses the top cell frame, so it cannot authorize
        // rewriting those drawings into cell-relative bands.
        for c in &table.cells {
            if c.vertical_align != crate::model::table::VerticalAlign::Top {
                return Err(error());
            }
            for (pi, p) in c.paragraphs.iter().enumerate() {
                for paint in p.controls.iter().filter_map(PaintRef::from_control) {
                    let a = paint.common();
                    if a.cell_border_paint.is_some()
                        && (pi != 0
                            || a.horz_align != HorzAlign::Left
                            || a.vert_align != VertAlign::Top)
                    {
                        return Err(error());
                    }
                }
            }
        }
        if parent
            .controls
            .iter()
            .filter_map(PaintRef::from_control)
            .any(|p| {
                outside_binding(p).is_some_and(|v| v.0 == table.common.instance_id)
                    && (p.common().horz_align != HorzAlign::Left
                        || p.common().vert_align != VertAlign::Top)
            })
        {
            return Err(error());
        }
        let first = proof.edges.values().next().ok_or_else(error)?;
        // Prove each complete cell-side interval. A line may change pen at a
        // grid junction; collapsing its intervals would discard cell styles.
        if proof.edges.keys().copied().collect::<BTreeSet<_>>() != expected {
            return Err(error());
        }
        let Some((si, pi)) = layer else {
            return Err(error());
        };
        if !preserves_layer_order(
            doc,
            si,
            pi,
            &candidate,
            proof.layer_range.ok_or_else(error)?,
            &mut proof.strokes,
            first.color,
        ) {
            return Err(error());
        }
        let axis_pens = [false, true].map(|horizontal| {
            proof
                .edges
                .iter()
                .find(|(k, _)| k.0 == horizontal)
                .map(|(_, e)| e.pen)
        });
        let mut lines = BTreeMap::new();
        let mut pens = BTreeMap::new();
        for (&k, edge) in &proof.edges {
            if edge.color != first.color {
                return Err(error());
            }
            let line_pen = *lines.entry((k.0, k.1)).or_insert(edge.pen);
            let axis_pen = axis_pens[usize::from(k.0)].ok_or_else(error)?;
            // Retain prior canonical values within the existing one-HU crop
            // uncertainty, before rounding. Distinct intervals keep their own
            // pen; no tolerance is widened and no source geometry is clamped.
            let observed = if (edge.pen - line_pen).abs() <= 1.00001 {
                line_pen
            } else {
                edge.pen
            };
            let source_pen = if (observed - first.pen).abs() <= 1.00001 {
                first.pen
            } else if (observed - axis_pen).abs() <= 1.00001 {
                axis_pen
            } else {
                observed
            };
            let pen = source_pen.round();
            if pen < 2. || pen > f64::from(i32::MAX) || (pen - source_pen).abs() > 1. {
                return Err(error());
            }
            pens.insert(k, pen as u32);
        }
        for c in &table.cells {
            let f = doc
                .doc_info
                .border_fills
                .get(
                    usize::from(c.border_fill_id)
                        .checked_sub(1)
                        .ok_or_else(error)?,
                )
                .ok_or_else(error)?;
            let physical = super::border_paint_bands::physical_pens(c, &pens)?;
            if f.borders[..4]
                .iter()
                .any(|b| b.line_type != BorderLineType::None)
                || c.width <= physical[0].max(physical[1])
                || c.height <= physical[2].max(physical[3])
            {
                return Err(error());
            }
        }
        return Ok(Some(Prepared {
            parent: candidate,
            fills: Vec::new(),
            bands: Some(super::border_paint_bands::Bands {
                cells: super::border_paint_bands::Bands::cell_pens(table, &pens)?,
                pens,
                color: first.color,
                cell_z: [
                    proof.z[0][0].ok_or_else(error)?,
                    proof.z[0][1].ok_or_else(error)?,
                ],
                outside_z: [
                    proof.z[1][0].ok_or_else(error)?,
                    proof.z[1][1].ok_or_else(error)?,
                ],
            }),
        }));
    }
    let mut fills = Vec::new();
    for (i, c) in table.cells.iter().enumerate() {
        let mut fill = doc
            .doc_info
            .border_fills
            .get(
                usize::from(c.border_fill_id)
                    .checked_sub(1)
                    .ok_or_else(error)?,
            )
            .ok_or_else(error)?
            .clone();
        for side in 0..4 {
            let mut sides = side_keys(c, side).map(|k| proof.edges.get(&k));
            let first = sides.next().ok_or_else(error)?;
            // A native cell has one style per complete side. Missing or unequal
            // intervals cannot be silently reduced to the first interval.
            for other in sides {
                match (first, other) {
                    (None, None) => {}
                    (Some(a), Some(b))
                        if a.color == b.color
                            && a.width == b.width
                            && (a.pen - b.pen).abs() <= 1.00001 => {}
                    _ => return Err(error()),
                }
            }
            if let Some(e) = first {
                if fill.borders[side].line_type != BorderLineType::None {
                    return Err(error());
                }
                fill.borders[side].line_type = BorderLineType::Solid;
                fill.borders[side].color = e.color;
                fill.borders[side].width = e.width.ok_or_else(error)?;
            }
        }
        fill.raw_data = None;
        let id = if let Some(i) = doc.doc_info.border_fills.iter().position(|f| f == &fill) {
            i + 1
        } else if let Some(i) = fills.iter().position(|f| f == &fill) {
            doc.doc_info.border_fills.len() + i + 1
        } else {
            fills.push(fill);
            doc.doc_info.border_fills.len() + fills.len()
        };
        out.cells[i].border_fill_id = u16::try_from(id).map_err(|_| error())?;
    }
    Ok(Some(Prepared {
        parent: candidate,
        fills,
        bands: None,
    }))
}

impl DocumentCore {
    /// Page-owned outer halves and cell-owned inner halves use the same source
    /// grid. If actual content measurement/placement grows a row, that grid no
    /// longer authorizes fixed bands. Do not alter paragraph origins or clamp
    /// the content to manufacture an equivalent frame. 셀 변이 지나지 않는 선은 배치가
    /// 어떻게 나누든 그림에 쓰이지 않으므로 쓰는 선의 자리만 맞춘다.
    fn ensure_banded_layout_grid(
        &self,
        table: &Table,
        si: usize,
        pi: usize,
        ti: usize,
    ) -> Result<(), HwpError> {
        let (columns, rows) = self.banded_layout(table, si, pi, ti);
        let frame = grid(table)?;
        for (actual, axis, used) in [
            (&columns, &frame.x, used_lines(table, false)),
            (&rows, &frame.y, used_lines(table, true)),
        ] {
            let at = self.layout_lines(actual);
            let used: Vec<usize> = (0..used.len()).filter(|&line| used[line]).collect();
            if at.len() != axis.len()
                || used.windows(2).any(|w| {
                    let size = at[w[1]] - at[w[0]];
                    !size.is_finite() || (size - (axis[w[1]] - axis[w[0]])).abs() > 1.00001
                })
            {
                return Err(HwpError::RenderError(
                    "실제 셀 배치가 원본 경계의 물리 격자를 유지하지 않아 이 행·열 편집을 지원하지 않습니다".into(),
                ));
            }
        }
        Ok(())
    }

    /// 배치한 칸 폭·줄 높이(px)를 표 왼쪽 위에서 잰 선 자리(HWPUNIT)로 바꾼다.
    fn layout_lines(&self, sizes: &[f64]) -> Vec<f64> {
        let mut at = vec![0.];
        for &px in sizes {
            at.push(at.last().unwrap() + px * 7200.0 / self.dpi);
        }
        at
    }

    /// 합치거나 나눈 셀의 글이 줄 높이보다 크면 한컴처럼 그 줄을 글 높이까지 늘린다. 띠는 늘린 격자에
    /// 다시 그리므로 실제 배치와 어긋나지 않는다. 줄이지는 않는다. 셀 변이 지나지 않는 선은 셀 높이로
    /// 정해지지 않으므로 쓰는 선 사이를 한 단으로 잰다.
    fn fit_banded_rows(&self, table: &mut Table, si: usize, pi: usize, ti: usize) {
        for _ in 0..3 {
            let Ok(frame) = grid(table) else { return };
            let (_, rows) = self.banded_layout(table, si, pi, ti);
            let at = self.layout_lines(&rows);
            if at.len() != frame.y.len() {
                return;
            }
            let used = used_lines(table, true);
            let mut fitted = frame.y.clone();
            let (mut grown, mut prev) = (0., 0);
            for line in 1..fitted.len() {
                if !used[line] {
                    continue;
                }
                let stored = frame.y[line] - frame.y[prev];
                let measured = (at[line] - at[prev]).round();
                if measured.is_finite() && measured > stored + 1.0 {
                    grown += measured - stored;
                }
                fitted[line] = frame.y[line] + grown;
                prev = line;
            }
            if grown == 0. {
                return;
            }
            for cell in &mut table.cells {
                let (from, to) = (usize::from(cell.row), usize::from(cell.row + cell.row_span));
                cell.height = (fitted[to] - fitted[from]) as u32;
            }
            table.common.height = *fitted.last().unwrap() as u32;
        }
    }

    /// 표의 실제 칸 폭·줄 높이(px). 측정한 줄을 마지막 배치 계산이 다시 정하므로 그 결과를 쓴다.
    fn banded_layout(
        &self,
        table: &Table,
        si: usize,
        pi: usize,
        ti: usize,
    ) -> (Vec<f64>, Vec<f64>) {
        let profile = self.effective_layout_profile();
        let measured = crate::renderer::height_measurer::HeightMeasurer::new(self.dpi)
            .with_hwp3_variant(profile.hwp3_layout())
            .with_legacy_hwp3_stored_geometry(profile.legacy_hwp3_stored_geometry())
            .with_native_hwp5(profile.hwp5_stored_pagination_layout())
            .with_hwpx_stored_layout(profile.hwpx_stored_layout())
            .with_session_edited(profile.session_edited())
            .with_hwp3_origin_flow_spacing_before(profile.hwp3_origin_flow_spacing_before())
            .with_section_column_spacing_hu(i32::from(
                self.document.sections[si].section_def.column_spacing,
            ))
            .with_render_normalization(std::sync::Arc::clone(&self.render_normalization.overlay))
            .measure_table(table, pi, ti, &self.styles);
        // Use the final layout resolver too: it can override the measured rows.
        // A separate engine keeps candidate pointer-keyed caches out of the live
        // engine when this edit is rejected before publication.
        let engine = crate::renderer::layout::LayoutEngine::new(self.dpi);
        engine.set_layout_profile(profile);
        let columns = engine.resolve_column_widths(table, table.col_count as usize);
        let rows = engine.resolve_row_heights(
            table,
            table.col_count as usize,
            table.row_count as usize,
            Some(&measured),
            &self.styles,
            false, // This proof is the direct, non-TAC paper-anchored table.
        );
        (columns, rows)
    }

    /// 본문·칸 안 표(경로)를 `edit`로 고친다. PDF 칸 테두리 그림이 원래 굵기와 같은 기본 테두리로 증명되면
    /// 그 테두리로 바꾼 뒤 고치고, 아니면 원본 그림을 같은 자리의 새 셀 변으로 옮기며 새 경계만 기본
    /// 테두리로 그린다(`border_paint_rehome`). 본문 표처럼 바뀐 칸을 다시 짠 뒤 줄을 글 높이까지 늘린다.
    pub(super) fn edit_painted_table_by_path<R>(
        &mut self,
        si: usize,
        pi: usize,
        path: &[(usize, usize, usize)],
        reflow: Reflow,
        edit: impl FnOnce(&mut Table) -> Result<R, String>,
    ) -> Result<R, HwpError> {
        let Some(&(ti, _, _)) = path.last() else {
            return Err(HwpError::RenderError("경로가 비어있습니다".into()));
        };
        let nested = (path.len() > 1).then_some(path);
        let parent = self.painted_host(si, pi, nested)?.clone();
        let layer = nested.is_none().then_some((si, pi));
        let (result, parent, fills, paint) = match prepare_in(&self.document, &parent, ti, layer) {
            Ok(None) => {
                let table = self.resolve_table_mut_by_cell_path(si, pi, path)?;
                return edit(table).map_err(HwpError::RenderError);
            }
            Ok(Some(mut prepared)) if prepared.bands.is_none() => {
                let Control::Table(table) = &mut prepared.parent.controls[ti] else {
                    unreachable!()
                };
                let result = edit(table).map_err(HwpError::RenderError)?;
                (result, prepared.parent, prepared.fills, Paint::Native)
            }
            // 기본 테두리나 실선 띠로 증명되지 않는 그림은 건드리지 않는 변에 그대로 둔다.
            _ => {
                let mut parent = parent;
                let (result, fills) = super::border_paint_rehome::edit_unproven(
                    &self.document,
                    &mut parent,
                    ti,
                    edit,
                )?;
                (result, parent, fills, Paint::Unproven)
            }
        };
        self.commit_painted(si, pi, nested, ti, parent, fills, paint, reflow)?;
        Ok(result)
    }

    /// PDF 칸 테두리 그림이 든 표의 셀 너비·높이를 같게 맞춘다. 원래 굵기와 같은 기본 테두리로 바꿀 수
    /// 있으면 그 테두리로, 아니면 띠를 셀과 함께 옮겨 다시 그린다. 반환은 `equalize_cell_block`과 같다.
    pub(super) fn equalize_painted_table(
        &mut self,
        si: usize,
        pi: usize,
        ti: usize,
        axis: crate::model::table::CellSizeAxis,
        block: (u16, u16, u16, u16),
        bounds: Option<&[i64]>,
    ) -> Result<Option<(Vec<usize>, Vec<usize>)>, HwpError> {
        let Some(mut prepared) = prepare(&self.document, si, pi, ti)? else {
            return self
                .get_table_mut(si, pi, ti)?
                .equalize_cell_block_for_edit(axis, block, bounds)
                .map_err(HwpError::RenderError);
        };
        let Control::Table(table) = &mut prepared.parent.controls[ti] else {
            unreachable!()
        };
        let result = if let Some(bands) = &mut prepared.bands {
            bands.edit_equalize(table, axis, block, bounds)?
        } else {
            table
                .equalize_cell_block_for_edit(axis, block, bounds)
                .map_err(HwpError::RenderError)?
        };
        let result = match result {
            Some(changed) => changed,
            None => {
                // 칸 크기가 같아도 PDF 경계는 처음 한 번 편집 가능한 선이나 띠로 옮긴다.
                let source = self.get_table_mut(si, pi, ti)?;
                if prepared.bands.is_some()
                    && !source.cells.iter().flat_map(|c| &c.paragraphs).flat_map(|p| &p.controls)
                        .any(|c| matches!(c, Control::Picture(pic) if pic.common.cell_border_paint.is_some()))
                {
                    return Ok(None);
                }
                ((0..source.cells.len()).collect(), Vec::new())
            }
        };
        self.commit_prepared(si, pi, ti, prepared, Reflow::All)?;
        Ok(Some(result))
    }

    /// 표 구조를 바꾼다. 줄을 넣거나 지우고 셀을 합치면 뒤 행이 밀려 한컴이 저장한 쪽 나눔
    /// 자리(되감김)가 낡는다. 글 편집처럼 표가 다시 흘렀다고 적어, 화면과 저장이 모두 살아 있는
    /// 나눔 자리를 쓰게 한다(줄 넣기·합치기만 적다가 줄 지우기가 빠졌다). 셀을 옆으로 나누거나 풀면
    /// 저장 나눔 자리를 그대로 따르는 것이 한글 2024 실측과 같아 적지 않는다(#4138, 197쪽). 줄로 나눠 줄이
    /// 높아진 때는 나누기 명령이 적는다.
    pub(super) fn mutate_table_structure(
        &mut self,
        si: usize,
        pi: usize,
        ti: usize,
        edit: StructureEdit,
    ) -> Result<(u16, u16), HwpError> {
        // 맨 끝에 줄을 더하거나 그 줄만 지우면 앞 행의 저장 나눔 자리가 그대로다.
        // 단, 앞 행부터 걸친 병합 칸이 줄거나 이미 다시 짠 표라면 구조 편집 표시를 남긴다.
        let shifts_rows = match edit {
            StructureEdit::InsertRow(row, true) | StructureEdit::DeleteRow(row) => {
                let table = self.get_table_mut(si, pi, ti)?;
                row.checked_add(1) != Some(table.row_count)
                    || (matches!(edit, StructureEdit::DeleteRow(_))
                        && table.cells.iter().any(|cell| {
                            cell.row < row && cell.row.saturating_add(cell.row_span) > row
                        }))
                    || self.table_text_reflowed_path_exists(si, pi, ti)
            }
            StructureEdit::InsertRow(_, false) | StructureEdit::Merge(..) => true,
            _ => false,
        };
        let renumber = matches!(
            edit,
            StructureEdit::DeleteRow(_) | StructureEdit::DeleteColumn(_)
        ) && edit.affects_object_numbers(self.get_table_mut(si, pi, ti)?);
        let renumber_notes = edit.affects_note_numbers(self.get_table_mut(si, pi, ti)?);
        let rows = self.get_table_mut(si, pi, ti)?.row_count;
        let counts = self.mutate_table_structure_unmarked(si, pi, ti, edit)?;
        // 칸을 지워 셀이 없어진 행도 지워졌으면 줄을 지운 것과 같다.
        let shifts_rows =
            shifts_rows || (matches!(edit, StructureEdit::DeleteColumn(_)) && counts.0 < rows);
        if shifts_rows {
            self.mark_table_text_reflowed_after_edit(si, pi, ti)?;
        }
        if renumber {
            self.refresh_object_numbers(None);
        }
        if renumber_notes {
            self.renumber_notes(si);
        }
        Ok(counts)
    }

    fn mutate_table_structure_unmarked(
        &mut self,
        si: usize,
        pi: usize,
        ti: usize,
        edit: StructureEdit,
    ) -> Result<(u16, u16), HwpError> {
        let reflow = match edit {
            StructureEdit::Merge(r0, c0, ..) => Reflow::Cell(r0, c0),
            _ if edit.topology() => Reflow::Stale,
            _ => Reflow::Lines(edit),
        };
        let prepared = match prepare(&self.document, si, pi, ti) {
            Err(_) if edit.topology() => {
                // 실선과 같다고 증명할 수 없는 그림: 건드리지 않는 변은 원본 그림 그대로, 새 경계만 기본 테두리.
                let mut parent = self.document.sections[si].paragraphs[pi].clone();
                let (_, fills) = super::border_paint_rehome::edit_unproven(
                    &self.document,
                    &mut parent,
                    ti,
                    |t| edit.apply(t, |_, _| {}),
                )?;
                let Control::Table(table) = &parent.controls[ti] else {
                    unreachable!()
                };
                let counts = (table.row_count, table.col_count);
                self.commit_painted(si, pi, None, ti, parent, fills, Paint::Unproven, reflow)?;
                return Ok(counts);
            }
            other => other?,
        };
        if let Some(mut prepared) = prepared {
            let Control::Table(table) = &mut prepared.parent.controls[ti] else {
                unreachable!()
            };
            if let Some(bands) = &mut prepared.bands {
                bands.edit(table, edit)?;
            } else {
                edit.apply(table, |_, _| {})
                    .map_err(HwpError::RenderError)?;
            }
            let counts = (table.row_count, table.col_count);
            self.commit_prepared(si, pi, ti, prepared, reflow)?;
            Ok(counts)
        } else {
            let mut borders = SplitBorderFills::new(&self.document.doc_info.border_fills);
            let table = self.get_table_mut(si, pi, ti)?;
            edit.apply_with_borders(table, |_, _| {}, &mut borders)
                .map_err(HwpError::RenderError)?;
            let counts = (table.row_count, table.col_count);
            self.commit_split_border_fills(borders);
            Ok(counts)
        }
    }

    fn commit_prepared(
        &mut self,
        si: usize,
        pi: usize,
        ti: usize,
        prepared: Prepared,
        reflow: Reflow,
    ) -> Result<(), HwpError> {
        let paint = match prepared.bands {
            Some(bands) => Paint::Bands(bands),
            None => Paint::Native,
        };
        self.commit_painted(
            si,
            pi,
            None,
            ti,
            prepared.parent,
            prepared.fills,
            paint,
            reflow,
        )
    }

    /// 표를 담은 문단: 본문 문단, 또는 경로의 마지막 칸 문단.
    fn painted_host(
        &mut self,
        si: usize,
        pi: usize,
        path: Option<&[(usize, usize, usize)]>,
    ) -> Result<&mut Paragraph, HwpError> {
        let Some(path) = path else {
            return self.document.sections[si]
                .paragraphs
                .get_mut(pi)
                .ok_or_else(error);
        };
        let outer = &path[..path.len().saturating_sub(1)];
        let &(_, _, para) = outer.last().ok_or_else(error)?;
        self.get_cell_paragraphs_mut_by_path(si, pi, outer)?
            .get_mut(para)
            .ok_or_else(error)
    }

    /// 고친 후보 문단을 문서에 올리고 바뀐 칸의 글을 새 폭으로 다시 짠다. 그 글 높이로 줄을 늘리고 띠를
    /// 다시 그리거나 원본 그림을 늘린 격자로 옮긴 뒤, 실제 배치가 그 격자를 지키는지 본다. 지키지
    /// 않으면 원래 문단과 테두리 모양으로 되돌린다. 호출자가 뒤에 다시 짜는 것은 같은 결과를 낸다.
    #[allow(clippy::too_many_arguments)]
    fn commit_painted(
        &mut self,
        si: usize,
        pi: usize,
        path: Option<&[(usize, usize, usize)]>,
        ti: usize,
        parent: Paragraph,
        fills: Vec<BorderFill>,
        paint: Paint,
        reflow: Reflow,
    ) -> Result<(), HwpError> {
        let fill_count = self.document.doc_info.border_fills.len();
        let old = std::mem::replace(self.painted_host(si, pi, path)?, parent);
        self.document.doc_info.border_fills.extend(fills);
        self.rebuild_resolved_styles();
        let fitted = self.fit_painted(si, pi, path, ti, paint, reflow);
        let host = self.painted_host(si, pi, path)?;
        let failed = match fitted {
            Ok(parent) => {
                *host = parent;
                None
            }
            Err(e) => {
                *host = old;
                self.document.doc_info.border_fills.truncate(fill_count);
                Some(e)
            }
        };
        self.document.doc_info.raw_stream_dirty = true;
        self.document.sections[si].raw_stream = None;
        self.mark_paragraph_dirty(si, pi);
        self.rebuild_resolved_styles();
        failed.map_or(Ok(()), Err)
    }

    fn fit_painted(
        &mut self,
        si: usize,
        pi: usize,
        path: Option<&[(usize, usize, usize)]>,
        ti: usize,
        paint: Paint,
        reflow: Reflow,
    ) -> Result<Paragraph, HwpError> {
        match path {
            None => self.reflow_painted_cells(si, pi, ti, reflow),
            Some(path) => {
                let cells = Self::reflow_targets(self.resolve_table_by_path(si, pi, path)?, reflow);
                self.reflow_cells_by_path(si, pi, path, &cells);
            }
        }
        let mut parent = self.painted_host(si, pi, path)?.clone();
        let Control::Table(table) = &mut parent.controls[ti] else {
            return Err(error());
        };
        match paint {
            Paint::Native => return Ok(parent),
            Paint::Bands(bands) => {
                self.fit_banded_rows(table, si, pi, ti);
                super::border_paint_bands::apply(&self.document, &mut parent, ti, bands)?;
            }
            Paint::Unproven => {
                let mut fitted = table.clone();
                self.fit_banded_rows(&mut fitted, si, pi, ti);
                if fitted.common.height != table.common.height {
                    super::border_paint_rehome::refit_unproven(
                        &self.document,
                        &mut parent,
                        ti,
                        &fitted,
                    )?;
                }
            }
        }
        let Control::Table(table) = &parent.controls[ti] else {
            unreachable!()
        };
        self.ensure_banded_layout_grid(table, si, pi, ti)?;
        Ok(parent)
    }

    /// 본문 표에서 칸 테두리 그림을 맞추기 전에 바뀐 칸을 호출자와 같은 규칙으로 다시 짠다.
    fn reflow_painted_cells(&mut self, si: usize, pi: usize, ti: usize, reflow: Reflow) {
        let cells = match self.document.sections[si].paragraphs[pi].controls.get(ti) {
            Some(Control::Table(table)) => Self::reflow_targets(table, reflow),
            _ => return,
        };
        match reflow {
            Reflow::Lines(_) => {}
            Reflow::Stale => self.reflow_stale_cells_after_split(si, pi, ti),
            Reflow::All => self.reflow_table_cell_paragraphs(si, pi, ti, &cells),
            Reflow::Cell(..) => {
                for &(cell, count) in &cells {
                    for para in 0..count {
                        self.reflow_cell_paragraph(si, pi, ti, cell, para);
                    }
                    self.rebuild_table_cell_vpos_ladder_native(si, pi, ti, cell);
                }
            }
        }
    }
}

/// 칸 테두리 그림을 맞추는 방법.
enum Paint {
    /// 원래 굵기의 기본 테두리로 바꿨다. 실제 배치를 따라가므로 맞출 그림이 없다.
    Native,
    /// 실선 띠: 늘린 격자에 다시 그린다.
    Bands(super::border_paint_bands::Bands),
    /// 증명되지 않는 원본 그림: 늘린 격자로 옮긴다.
    Unproven,
}
