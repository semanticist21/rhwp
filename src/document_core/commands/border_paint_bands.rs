//! Exact-width opaque solid bands after a complete source-ink proof.
//! These are owned border paint, not a nearest native BorderFill width.
use super::border_paint_structure::{grid, side_keys, Key, StructureEdit};
use crate::{
    error::HwpError,
    model::{
        border_paint::{bind_outside, CellBorderPaint, Resources},
        control::Control,
        document::Document,
        identity::{used_instance_ids, Allocator},
        paragraph::Paragraph,
        shape::{
            HorzAlign, HorzRelTo, RectangleShape, ShapeObject, SizeCriterion, TextWrap, VertAlign,
            VertRelTo,
        },
        style::{FillType, SolidFill},
    },
};
use std::collections::BTreeMap;
type CellPens = BTreeMap<(u16, u16), [u32; 4]>;
type EdgePens = BTreeMap<Key, u32>;

pub(super) fn physical_pens(
    cell: &crate::model::table::Cell,
    edges: &EdgePens,
) -> Result<[u32; 4], HwpError> {
    let mut pens = [0; 4];
    for (side, pen) in pens.iter_mut().enumerate() {
        let mut intervals = side_keys(cell, side);
        *pen = *edges
            .get(&intervals.next().ok_or_else(error)?)
            .ok_or_else(error)?;
        if intervals.any(|key| edges.get(&key) != Some(pen)) {
            return Err(error()); // One own style cannot explain a varying physical side.
        }
    }
    Ok(pens)
}
#[derive(Clone)]
pub(super) struct Bands {
    /// Full physical pen of each grid-line interval, shared by adjacent cells.
    pub pens: EdgePens,
    pub cells: CellPens,
    pub color: u32,
    pub cell_z: [i32; 2],
    pub outside_z: [i32; 2],
}
impl Bands {
    pub(super) fn cell_pens(
        table: &crate::model::table::Table,
        physical: &EdgePens,
    ) -> Result<CellPens, HwpError> {
        let mut out = BTreeMap::new();
        for cell in &table.cells {
            let mut own = physical_pens(cell, physical)?;
            let mut seen = [false; 4];
            for paint in cell.paragraphs.iter().flat_map(|p| &p.controls) {
                let Control::Shape(shape) = paint else {
                    continue;
                };
                let Some(tag) = shape.common().cell_border_paint else {
                    continue;
                };
                let Some(pen) = tag.cell_pen else { continue };
                tag.mask().ok_or_else(error)?;
                let side = tag.side.index();
                if seen[side] || pen > own[side] {
                    return Err(error());
                }
                seen[side] = true;
                own[side] = pen;
            }
            out.insert((cell.row, cell.col), own);
        }
        // A stored losing style must still account for the complete physical
        // edge together with its neighbour. Metadata cannot authorize new ink.
        if Self::resolve(table, &out)? != *physical {
            return Err(error());
        }
        Ok(out)
    }
    /// `resolve`와 같되 굵기 검사 없이 푼다(제 굵기 0인 셀을 맞추기 전에 쓴다).
    fn resolve_partial(table: &crate::model::table::Table, cells: &CellPens) -> EdgePens {
        let mut edges = BTreeMap::<Key, u32>::new();
        for cell in &table.cells {
            let own = cells.get(&(cell.row, cell.col)).copied().unwrap_or([0; 4]);
            for (side, &own_pen) in own.iter().enumerate() {
                for key in side_keys(cell, side) {
                    let pen = edges.entry(key).or_default();
                    *pen = (*pen).max(own_pen);
                }
            }
        }
        edges
    }
    fn resolve(table: &crate::model::table::Table, cells: &CellPens) -> Result<EdgePens, HwpError> {
        let mut edges = BTreeMap::<Key, u32>::new();
        for cell in &table.cells {
            let own = cells.get(&(cell.row, cell.col)).ok_or_else(error)?;
            for (side, &own_pen) in own.iter().enumerate() {
                // Complete opaque solid pens of one colour: the wider cell
                // border wins, as in native shared-edge resolution. Preserve
                // the losing own width separately for subsequent deletion.
                for key in side_keys(cell, side) {
                    let pen = edges.entry(key).or_default();
                    *pen = (*pen).max(own_pen);
                }
            }
        }
        if edges.values().any(|&p| p < 2 || p > i32::MAX as u32) {
            return Err(error());
        }
        Ok(edges)
    }
    pub(super) fn edit(
        &mut self,
        table: &mut crate::model::table::Table,
        edit: StructureEdit,
    ) -> Result<(), HwpError> {
        if edit.topology() {
            return self.edit_topology(table, edit);
        }
        let mut cells = CellPens::new();
        for cell in &table.cells {
            if let Some(at) = edit.destination(cell) {
                let pens = *self.cells.get(&(cell.row, cell.col)).ok_or_else(error)?;
                cells.insert(at, pens);
            }
        }
        let mut missing = false;
        edit.apply(table, |new, template| {
            if let Some(&pens) = cells.get(&(template.row, template.col)) {
                cells.insert((new.row, new.col), pens);
            } else {
                missing = true;
            }
        })
        .map_err(HwpError::RenderError)?;
        if missing || cells.len() != table.cells.len() {
            return Err(error());
        }
        grid(table)?; // The actual edited cell frames must still describe the same tiling.
        self.pens = Self::resolve(table, &cells)?;
        self.cells = cells;
        Ok(())
    }
}
impl Bands {
    /// 합치기·나누기. 셀 좌표가 바뀌므로 셀 상자의 자리로 원래 띠를 잇는다. 원래 경계선 위의 선은 그 선의
    /// 굵기를, 나누며 새로 생긴 선은 나눈 셀의 같은 방향 선 굵기(둘 중 굵은 것)를 받는다. 한컴처럼 셀의
    /// 한 변은 한 굵기라, 합친 셀의 변이 여러 굵기였으면 가장 굵은 것으로 맞춘다. 상자가 그대로인 셀은
    /// 제 굵기(진 굵기 포함)를 지킨다.
    fn edit_topology(
        &mut self,
        table: &mut crate::model::table::Table,
        edit: StructureEdit,
    ) -> Result<(), HwpError> {
        type Frame = [f64; 4];
        let frame = |g: &super::border_paint_structure::Grid, c: &crate::model::table::Cell| {
            [
                g.x[usize::from(c.col)],
                g.y[usize::from(c.row)],
                g.x[usize::from(c.col + c.col_span)],
                g.y[usize::from(c.row + c.row_span)],
            ]
        };
        let before = grid(table)?;
        let old: Vec<(Frame, [u32; 4], [u32; 4])> = table
            .cells
            .iter()
            .map(|c| {
                Ok((
                    frame(&before, c),
                    physical_pens(c, &self.pens)?,
                    *self.cells.get(&(c.row, c.col)).ok_or_else(error)?,
                ))
            })
            .collect::<Result<_, HwpError>>()?;
        edit.apply(table, |_, _| {})
            .map_err(HwpError::RenderError)?;
        collapse_unused_lines(table);
        let after = grid(table)?;
        let near = |a: f64, b: f64| (a - b).abs() < 0.5;
        let mut pens = EdgePens::new();
        for &(horizontal, b, i) in &after.edges {
            let (line, cross, old_line, old_cross) = if horizontal {
                (&after.y, &after.x, &before.y, &before.x)
            } else {
                (&after.x, &after.y, &before.x, &before.y)
            };
            let (at, s, e) = (line[b], cross[i], cross[i + 1]);
            // 원래 선 위의 구간: 덮는 원래 구간 굵기 가운데 가장 굵은 것(합친 칸의 변은 여러 구간을 덮는다).
            let kept = old_line.iter().position(|&v| near(v, at)).and_then(|ob| {
                old_cross
                    .windows(2)
                    .enumerate()
                    .filter(|(_, w)| w[0] < e - 0.5 && s + 0.5 < w[1])
                    .filter_map(|(oi, _)| self.pens.get(&(horizontal, ob, oi)).copied())
                    .max()
            });
            let pen = match kept {
                Some(pen) => pen,
                None => {
                    // 나누며 새로 생긴 선: 그 선이 지나는 원래 셀의 같은 방향 선을 잇는다.
                    let mid = (s + e) / 2.;
                    let (px, py) = if horizontal { (mid, at) } else { (at, mid) };
                    let (_, physical, _) = old
                        .iter()
                        .find(|(f, _, _)| f[0] < px && px < f[2] && f[1] < py && py < f[3])
                        .ok_or_else(error)?;
                    if horizontal {
                        physical[2].max(physical[3])
                    } else {
                        physical[0].max(physical[1])
                    }
                }
            };
            pens.insert((horizontal, b, i), pen);
        }
        // 상자가 그대로인 셀은 제 굵기를, 바뀐 셀은 실제 선 굵기를 제 굵기로 둔다.
        let mut cells = CellPens::new();
        for cell in &table.cells {
            let f = frame(&after, cell);
            let own = old
                .iter()
                .find(|(o, _, _)| o.iter().zip(&f).all(|(a, b)| near(*a, *b)))
                .map(|(_, _, own)| *own);
            cells.insert((cell.row, cell.col), own.unwrap_or([0; 4]));
        }
        self.settle(table, pens, cells)
    }
    /// 셀 너비·높이를 같게. 셀은 제 굵기를 들고 새 자리로 가고, 실제 선은 그 굵기로 다시 푼다.
    pub(super) fn edit_equalize(
        &mut self,
        table: &mut crate::model::table::Table,
        axis: crate::model::table::CellSizeAxis,
        block: (u16, u16, u16, u16),
        bounds: &[i64],
    ) -> Result<(Vec<usize>, Vec<usize>), HwpError> {
        let own: Vec<[u32; 4]> = table
            .cells
            .iter()
            .map(|c| self.cells.get(&(c.row, c.col)).copied().ok_or_else(error))
            .collect::<Result<_, _>>()?;
        let (moved_to, widened) = table
            .equalize_cell_block(axis, block, bounds)
            .map_err(HwpError::RenderError)?;
        grid(table)?;
        let mut cells = CellPens::new();
        for (from, &to) in moved_to.iter().enumerate() {
            let cell = table.cells.get(to).ok_or_else(error)?;
            cells.insert((cell.row, cell.col), own[from]);
        }
        let pens = Self::resolve(table, &cells)?;
        self.settle(table, pens, cells)?;
        Ok((moved_to, widened))
    }
    /// 실제 선과 셀 제 굵기를 맞춘다. 셀의 한 변은 한 굵기라 여러 굵기에 걸친 변은 가장 굵은 것으로
    /// 맞추고, 제 굵기로 다시 푼 선이 실제 선과 다른 변(제 굵기 0 포함)은 실제 굵기를 제 굵기로 둔다.
    fn settle(
        &mut self,
        table: &crate::model::table::Table,
        mut pens: EdgePens,
        mut cells: CellPens,
    ) -> Result<(), HwpError> {
        // 셀의 한 변은 한 굵기다. 여러 굵기에 걸친 변(합친 셀)은 가장 굵은 것으로 맞춘다.
        for _ in 0..table.cells.len() + 1 {
            let mut changed = false;
            for cell in &table.cells {
                for side in 0..4 {
                    let keys: Vec<Key> = side_keys(cell, side).collect();
                    let widest = keys.iter().filter_map(|k| pens.get(k)).copied().max();
                    let Some(widest) = widest else {
                        return Err(error());
                    };
                    for key in keys {
                        let pen = pens.get_mut(&key).ok_or_else(error)?;
                        if *pen != widest {
                            *pen = widest;
                            changed = true;
                        }
                    }
                }
            }
            if !changed {
                break;
            }
        }
        // 제 굵기로 실제 선을 다시 풀어 맞지 않는 변은 그 변의 실제 굵기를 제 굵기로 둔다.
        let resolved = Self::resolve_partial(table, &cells);
        for cell in &table.cells {
            let physical = physical_pens(cell, &pens)?;
            let own = cells.get_mut(&(cell.row, cell.col)).ok_or_else(error)?;
            for side in 0..4 {
                if own[side] == 0 || side_keys(cell, side).any(|k| resolved.get(&k) != pens.get(&k))
                {
                    own[side] = physical[side];
                }
            }
        }
        if Self::resolve(table, &cells)? != pens {
            return Err(error());
        }
        self.pens = pens;
        self.cells = cells;
        Ok(())
    }
}
/// 어느 셀 경계도 쓰지 않는 격자선을 걷는다. 한컴처럼 줄·칸 전체를 합치면 그 줄·칸이 하나가 된다.
/// 남겨 두면 그 선의 자리를 셀 폭으로 알 수 없어 띠를 그릴 격자를 세우지 못한다.
fn collapse_unused_lines(table: &mut crate::model::table::Table) {
    for rows in [false, true] {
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
        if used.iter().all(|&u| u) {
            continue;
        }
        // 선 번호를 남는 선의 차례로 옮긴다.
        let mut index = Vec::with_capacity(count + 1);
        let mut next = 0u16;
        for &u in &used {
            index.push(next);
            next += u16::from(u);
        }
        let line = |at: u16| index[usize::from(at)];
        for c in &mut table.cells {
            let (start, span) = if rows {
                (&mut c.row, &mut c.row_span)
            } else {
                (&mut c.col, &mut c.col_span)
            };
            let (from, to) = (line(*start), line(*start + *span));
            *start = from;
            *span = to - from;
        }
        let lines = next - 1;
        if rows {
            table.row_count = lines;
        } else {
            table.col_count = lines;
        }
    }
    table.cells.sort_by_key(|c| (c.row, c.col));
    table.rebuild_row_sizes();
    table.rebuild_grid();
}
fn error() -> HwpError {
    HwpError::RenderError("연속 실선 경계 띠의 구조 편집 범위를 표현할 수 없습니다".into())
}
pub(super) fn append(p: &mut Paragraph, c: Control) {
    let mut positions = p.logical_control_positions();
    positions.push(p.text.chars().count());
    p.controls.push(c);
    p.control_mask |= 0x800;
    p.rebuild_char_offsets(&positions);
}
fn rectangle(
    id: u32,
    rect: [i64; 4],
    bands: &Bands,
    outside: bool,
    axis: usize,
) -> Result<Control, HwpError> {
    let [x, y, w, h] = rect;
    let mut r = RectangleShape::default();
    let a = &mut r.common;
    a.instance_id = id;
    a.z_order = if outside {
        bands.outside_z[axis]
    } else {
        bands.cell_z[axis]
    };
    a.ctrl_id = u32::from_be_bytes(*b"gso ");
    a.horizontal_offset = i32::try_from(x).map_err(|_| error())? as u32;
    a.vertical_offset = i32::try_from(y).map_err(|_| error())? as u32;
    a.width = u32::try_from(w).map_err(|_| error())?;
    a.height = u32::try_from(h).map_err(|_| error())?;
    if w <= 0 || h <= 0 || w > i64::from(i32::MAX) || h > i64::from(i32::MAX) {
        return Err(error());
    }
    a.flow_with_text = !outside;
    a.allow_overlap = true;
    a.horz_rel_to = if outside {
        HorzRelTo::Paper
    } else {
        HorzRelTo::Column
    };
    a.vert_rel_to = if outside {
        VertRelTo::Paper
    } else {
        VertRelTo::Para
    };
    a.horz_align = HorzAlign::Left;
    a.vert_align = VertAlign::Top;
    a.width_criterion = SizeCriterion::Absolute;
    a.height_criterion = SizeCriterion::Absolute;
    a.text_wrap = if outside {
        TextWrap::InFrontOfText
    } else {
        TextWrap::BehindText
    };
    r.x_coords = [0, w as i32, w as i32, 0];
    r.y_coords = [0, 0, h as i32, h as i32];
    r.drawing.inst_id = id;
    let s = &mut r.drawing.shape_attr;
    // This is synthesized geometry, not a parsed SHAPE_COMPONENT. Leave the
    // source ID unset so the HWP writer emits the context's required two IDs
    // for a top-level shape (a single ID belongs to group children).
    s.original_width = a.width;
    s.current_width = a.width;
    s.original_height = a.height;
    s.current_height = a.height;
    r.drawing.border_line.width = 0;
    r.drawing.fill.fill_type = FillType::Solid;
    r.drawing.fill.solid = Some(SolidFill {
        background_color: bands.color,
        pattern_type: -1,
        ..Default::default()
    });
    Ok(Control::Shape(Box::new(ShapeObject::Rectangle(r))))
}
pub(super) fn apply(
    doc: &Document,
    parent: &mut Paragraph,
    ti: usize,
    bands: Bands,
) -> Result<(), HwpError> {
    let mut ids = Allocator {
        used: used_instance_ids(doc),
        next: 1,
    };
    let source = ids.id()?;
    let Control::Table(t) = &mut parent.controls[ti] else {
        return Err(error());
    };
    if t.cells.len() > 4096 {
        return Err(error());
    }
    let grid = grid(t)?;
    if bands
        .pens
        .keys()
        .copied()
        .collect::<std::collections::BTreeSet<_>>()
        != grid.edges
    {
        return Err(error());
    }
    let xs: Vec<_> = grid.x.iter().map(|&x| x as i64).collect();
    let ys: Vec<_> = grid.y.iter().map(|&y| y as i64).collect();
    let ox = i64::from(t.common.horizontal_offset as i32);
    let oy = i64::from(t.common.vertical_offset as i32);
    let mut outside = Vec::new();
    for (ci, cell) in t.cells.iter_mut().enumerate() {
        let pens = physical_pens(cell, &bands.pens)?;
        let negative = pens.map(|pen| i64::from(pen / 2));
        let positive =
            std::array::from_fn::<_, 4, _>(|side| i64::from(pens[side]) - negative[side]);
        let w = i64::from(cell.width);
        let h = i64::from(cell.height);
        if w <= i64::from(pens[0].max(pens[1])) || h <= i64::from(pens[2].max(pens[3])) {
            return Err(error());
        }
        let inside = [
            [0, 0, positive[0], h],
            [w - negative[1], 0, negative[1], h],
            [0, 0, w, positive[2]],
            [0, h - negative[3], w, negative[3]],
        ];
        if cell.paragraphs.is_empty() {
            cell.paragraphs.push(Paragraph::new_empty());
        }
        let mut cell_paint = Vec::with_capacity(4);
        for (side, [x, y, r, b]) in inside.into_iter().enumerate() {
            let mut control = rectangle(
                ids.common()?,
                [
                    x - i64::from(cell.padding.left),
                    y - i64::from(cell.padding.top),
                    r,
                    b,
                ],
                &bands,
                false,
                side / 2,
            )?;
            let Control::Shape(shape) = &mut control else {
                unreachable!()
            };
            let mut tag = CellBorderPaint::from_mask(1 << side, source).ok_or_else(error)?;
            let own = bands.cells.get(&(cell.row, cell.col)).ok_or_else(error)?[side];
            tag.cell_pen = (own != pens[side]).then_some(own);
            shape.common_mut().cell_border_paint = Some(tag);
            cell_paint.push(control);
        }
        crate::model::border_paint::prepend_cell_paint(&mut cell.paragraphs[0], cell_paint);
        let x = ox + xs[cell.col as usize];
        let y = oy + ys[cell.row as usize];
        let outer = [
            (cell.col == 0, [x - negative[0], y, negative[0], h]),
            (
                cell.col + cell.col_span == t.col_count,
                [x + w, y, positive[1], h],
            ),
            (cell.row == 0, [x, y - negative[2], w, negative[2]]),
            (
                cell.row + cell.row_span == t.row_count,
                [x, y + h, w, positive[3]],
            ),
        ];
        for (side, (is_outer, rect)) in outer.into_iter().enumerate() {
            if is_outer {
                outside.push((
                    ci,
                    side,
                    rectangle(ids.common()?, rect, &bands, true, side / 2)?,
                ));
            }
        }
    }
    let mut resources = Resources::new(&doc.bin_data_content);
    let mut bound = Vec::new();
    for (ci, side, mut c) in outside {
        bind_outside(
            &mut c,
            t,
            ci,
            CellBorderPaint::from_mask(1 << side, source).ok_or_else(error)?,
            &mut resources,
        )
        .ok_or_else(error)?;
        bound.push(c);
    }
    for c in bound {
        append(parent, c);
    }
    Ok(())
}
