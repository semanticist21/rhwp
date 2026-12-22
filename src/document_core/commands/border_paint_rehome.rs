//! 실선과 같다고 증명할 수 없는 PDF 칸 테두리(점선 그림, 무늬 조각)를 지닌 표의 셀 합치기·나누기.
//! 편집이 건드리지 않는 변의 원본 그림은 화면의 같은 자리 그대로 그 변을 갖게 된 셀로 옮기고
//! (여러 셀로 나뉜 변은 그 경계에서 잘라 나눈다), 셀 안으로 사라진 변의 그림은 지운다.
//! 새로 생긴 경계만 원래 셀 그림의 선 모양(무늬의 켜짐·꺼짐 비율과 주기, 색, 굵기)에 가장 가까운
//! 기본 테두리로 그린다.
use super::border_paint_structure::grid;
use crate::{
    error::HwpError,
    model::{
        bin_data,
        border_paint::{
            bind_outside, outside_binding, outside_owner, prepend_cell_paint, seal_picture,
            valid_paint, CellBorderPaint, PaintRef, Resources,
        },
        control::Control,
        document::Document,
        identity::{used_instance_ids, Allocator},
        paragraph::Paragraph,
        pdf_stroke::PdfStroke,
        shape::{HorzAlign, HorzRelTo, ShapeObject, VertAlign, VertRelTo},
        style::{border_width_index, BorderFill, BorderLineType},
        table::{Table, VerticalAlign},
    },
    renderer::{stroke_pattern::border_dash, StrokeDash},
};

fn error(s: &str) -> HwpError {
    HwpError::RenderError(s.into())
}
const STALE: &str = "PDF 칸 테두리 그림의 소유가 현재 셀 배치와 다릅니다";

/// 원본 칸 테두리 그림 하나. `rect`는 표 왼쪽 위 기준의 [x, y, 오른쪽, 아래].
#[derive(Clone)]
struct Piece {
    control: Control,
    side: usize,
    tag: CellBorderPaint,
    /// 이 그림이 그리는 셀 경계선의 자리(세로 변은 x, 가로 변은 y).
    line: i64,
    /// 편집 전 주인 셀(편집 전 표의 셀 번호).
    owner: usize,
    rect: [i64; 4],
    outside: bool,
}
impl Piece {
    fn along(&self) -> (i64, i64) {
        if self.side < 2 {
            (self.rect[1], self.rect[3])
        } else {
            (self.rect[0], self.rect[2])
        }
    }
}

/// 셀 변의 자리와 그 변이 걸친 구간.
fn side_geometry(
    x: &[i64],
    y: &[i64],
    c: &crate::model::table::Cell,
    side: usize,
) -> (i64, i64, i64) {
    let (r, col) = (usize::from(c.row), usize::from(c.col));
    let (rb, cb) = (r + usize::from(c.row_span), col + usize::from(c.col_span));
    match side {
        0 => (x[col], y[r], y[rb]),
        1 => (x[cb], y[r], y[rb]),
        2 => (y[r], x[col], x[cb]),
        _ => (y[rb], x[col], x[cb]),
    }
}

/// 그림을 경계선 방향의 `[s0, s1)` 구간만 남게 자른다. 그림은 같은 비율의 잘라내기 범위로,
/// 사각형 조각은 크기로 자르므로 남는 부분의 화면은 원본 그대로다.
fn slice(piece: &Piece, s0: i64, s1: i64, id: Option<u32>) -> Result<Piece, HwpError> {
    let (a0, a1) = piece.along();
    let mut out = piece.clone();
    let horizontal = piece.side >= 2;
    let (w, h) = if horizontal {
        (s1 - s0, piece.rect[3] - piece.rect[1])
    } else {
        (piece.rect[2] - piece.rect[0], s1 - s0)
    };
    let (w32, h32) = (
        i32::try_from(w).map_err(|_| error(STALE))?,
        i32::try_from(h).map_err(|_| error(STALE))?,
    );
    if w32 <= 0 || h32 <= 0 {
        return Err(error(STALE));
    }
    let shift = i32::try_from(s0 - a0).map_err(|_| error(STALE))?;
    match &mut out.control {
        Control::Picture(p) => {
            let (c0, c1) = if horizontal {
                (p.crop.left, p.crop.right)
            } else {
                (p.crop.top, p.crop.bottom)
            };
            let span = f64::from(c1 - c0) / (a1 - a0) as f64;
            let n0 = c0 + ((s0 - a0) as f64 * span).round() as i32;
            let n1 = c0 + ((s1 - a0) as f64 * span).round() as i32;
            if horizontal {
                (p.crop.left, p.crop.right) = (n0, n1);
                p.common.horizontal_offset = (p.common.horizontal_offset as i32 + shift) as u32;
            } else {
                (p.crop.top, p.crop.bottom) = (n0, n1);
                p.common.vertical_offset = (p.common.vertical_offset as i32 + shift) as u32;
            }
            p.common.width = w32 as u32;
            p.common.height = h32 as u32;
            p.shape_attr.current_width = w32 as u32;
            p.shape_attr.current_height = h32 as u32;
            p.border_x = [0, 0, w32, 0];
            p.border_y = [w32, h32, 0, h32];
        }
        Control::Shape(s) => {
            let ShapeObject::Rectangle(r) = s.as_mut() else {
                return Err(error(STALE));
            };
            if horizontal {
                r.common.horizontal_offset = (r.common.horizontal_offset as i32 + shift) as u32;
            } else {
                r.common.vertical_offset = (r.common.vertical_offset as i32 + shift) as u32;
            }
            r.common.width = w32 as u32;
            r.common.height = h32 as u32;
            r.x_coords = [0, w32, w32, 0];
            r.y_coords = [0, 0, h32, h32];
            let a = &mut r.drawing.shape_attr;
            (a.original_width, a.current_width) = (w32 as u32, w32 as u32);
            (a.original_height, a.current_height) = (h32 as u32, h32 as u32);
        }
        _ => return Err(error(STALE)),
    }
    if let Some(id) = id {
        reid(&mut out.control, id);
    }
    if horizontal {
        (out.rect[0], out.rect[2]) = (s0, s1);
    } else {
        (out.rect[1], out.rect[3]) = (s0, s1);
    }
    Ok(out)
}

/// 그림에 새 개체 번호를 준다(한 원본을 여러 조각으로 나눌 때).
fn reid(control: &mut Control, id: u32) {
    match control {
        Control::Picture(p) => {
            p.common.instance_id = id;
            p.common.mark = Default::default();
            p.instance_id = id;
        }
        Control::Shape(s) => {
            if let ShapeObject::Rectangle(r) = s.as_mut() {
                r.common.instance_id = id;
                r.common.mark = Default::default();
                r.drawing.inst_id = id;
            }
        }
        _ => {}
    }
}

/// 그림을 `dy`만큼 아래로 옮긴다.
fn shift_down(piece: &Piece, dy: i64) -> Result<Piece, HwpError> {
    let mut out = piece.clone();
    let d = i32::try_from(dy).map_err(|_| error(STALE))?;
    let a = match &mut out.control {
        Control::Picture(p) => &mut p.common,
        Control::Shape(s) => s.common_mut(),
        _ => return Err(error(STALE)),
    };
    a.vertical_offset = (a.vertical_offset as i32 + d) as u32;
    out.rect[1] += dy;
    out.rect[3] += dy;
    Ok(out)
}

/// 줄 높이를 늘리기 전 격자의 세로 자리 `v`가 늘린 격자에서 갈 자리. 표 위·아래 밖은 가장 가까운
/// 끝선과 함께 옮긴다.
fn map_down(v: i64, from: &[i64], to: &[i64]) -> i64 {
    let last = from.len() - 1;
    if v <= from[0] {
        return v - from[0] + to[0];
    }
    if v >= from[last] {
        return v - from[last] + to[last];
    }
    let k = from
        .windows(2)
        .position(|w| w[0] <= v && v < w[1])
        .unwrap_or(last - 1);
    let (f0, f1, t0, t1) = (from[k], from[k + 1], to[k], to[k + 1]);
    if f1 <= f0 {
        return t0 + (v - f0);
    }
    t0 + ((v - f0) as f64 * (t1 - t0) as f64 / (f1 - f0) as f64).round() as i64
}

/// 줄 높이를 늘린 격자로 그림을 옮긴다. 가로 변 그림은 제 선을 따라 내려간다. 세로 변은 늘어난 길이를
/// 그 변의 원본 그림 묶음을 처음부터 다시 이어 붙여 채운다: 늘이면 점선 무늬의 주기가 바뀐다.
fn refit_pieces(
    pieces: Vec<Piece>,
    y: &[i64],
    ny: &[i64],
    ids: &mut Allocator,
) -> Result<Vec<Piece>, HwpError> {
    let mut out = Vec::with_capacity(pieces.len());
    let mut groups: std::collections::BTreeMap<(usize, usize, bool), Vec<Piece>> =
        std::collections::BTreeMap::new();
    let last = y.len() - 1;
    for piece in pieces {
        if piece.side >= 2 {
            let b = y
                .iter()
                .position(|&v| v == piece.line)
                .ok_or_else(|| error(STALE))?;
            let mut moved = shift_down(&piece, ny[b] - y[b])?;
            moved.line = ny[b];
            out.push(moved);
        } else if piece.rect[3] <= y[0] || piece.rect[1] >= y[last] {
            // 표 위·아래 밖의 모서리 조각은 늘어난 변이 아니라 가까운 끝선과 함께 옮긴다.
            let dy = map_down(piece.rect[1], y, ny) - piece.rect[1];
            out.push(shift_down(&piece, dy)?);
        } else {
            groups
                .entry((piece.owner, piece.side, piece.outside))
                .or_default()
                .push(piece);
        }
    }
    for group in groups.into_values() {
        let g0 = group
            .iter()
            .map(|p| p.rect[1])
            .min()
            .ok_or_else(|| error(STALE))?;
        let g1 = group
            .iter()
            .map(|p| p.rect[3])
            .max()
            .ok_or_else(|| error(STALE))?;
        let (n0, n1) = (map_down(g0, y, ny), map_down(g1, y, ny));
        let period = g1 - g0;
        // ponytail: 한 변을 원본 길이의 64배까지 잇는다. 더 길게 늘어나는 셀은 거절한다.
        if period <= 0 || n1 - n0 > period * 64 {
            return Err(error(STALE));
        }
        let mut start = n0;
        let mut first = true;
        while start < n1 {
            for piece in &group {
                let a0 = piece.rect[1] - g0 + start;
                if a0 >= n1 {
                    continue;
                }
                let mut tile = shift_down(piece, a0 - piece.rect[1])?;
                if !first {
                    reid(&mut tile.control, ids.common()?);
                }
                if tile.rect[3] > n1 {
                    tile = slice(&tile, a0, n1, None)?;
                }
                out.push(tile);
            }
            first = false;
            start += period;
        }
    }
    Ok(out)
}

/// 쪽 기준 바깥 조각을 표 왼쪽 위 기준으로 옮길 표의 쪽 위 원점. 표가 쪽 왼쪽 위 기준이면 그 자리를
/// 그대로 쓴다. 아니면 바깥 조각이 제 셀 경계선에서 셀 안 절반과 만나는 자리로 잰다(세로 변은 x,
/// 가로 변은 y). 그 축을 가로지르는 바깥 조각이 없으면 같은 셀 변의 셀 안 조각과 길이 방향 시작을
/// 맞춘다. 조각마다 잰 원점이 1 HWPUNIT 넘게 다르면 자리를 정할 수 없다.
fn table_origin(
    table: &Table,
    outside: &[Piece],
    inside: &[Piece],
) -> Result<(i64, i64), HwpError> {
    let a = &table.common;
    if !a.treat_as_char
        && a.horz_rel_to == HorzRelTo::Paper
        && a.vert_rel_to == VertRelTo::Paper
        && a.horz_align == HorzAlign::Left
        && a.vert_align == VertAlign::Top
    {
        return Ok((
            i64::from(a.horizontal_offset as i32),
            i64::from(a.vertical_offset as i32),
        ));
    }
    let mut at: [Vec<i64>; 2] = [Vec::new(), Vec::new()];
    for o in outside {
        let edge = match o.side {
            0 => o.rect[2],
            1 => o.rect[0],
            2 => o.rect[3],
            _ => o.rect[1],
        };
        at[o.side / 2].push(edge - o.line);
    }
    for axis in 0..2 {
        if !at[axis].is_empty() {
            continue;
        }
        for o in outside.iter().filter(|o| (o.side < 2) == (axis == 1)) {
            let start = |pieces: &[Piece]| {
                pieces
                    .iter()
                    .filter(|p| p.owner == o.owner && p.side == o.side)
                    .map(|p| p.along().0)
                    .min()
            };
            if let (Some(paper), Some(cell)) = (start(outside), start(inside)) {
                at[axis].push(paper - cell);
            }
        }
    }
    let pick = |v: &[i64]| {
        let (lo, hi) = (*v.iter().min()?, *v.iter().max()?);
        (hi - lo <= 1).then_some(lo)
    };
    match (pick(&at[0]), pick(&at[1])) {
        (Some(x), Some(y)) => Ok((x, y)),
        _ => Err(error(
            "표 밖 PDF 테두리 조각의 자리를 표와 맞출 수 없습니다",
        )),
    }
}

/// 원본 그림의 선 모양: (켜짐·꺼짐 길이 HWPUNIT, 선 굵기 HWPUNIT, 색).
fn source_pattern(doc: &Document, pieces: &[&Piece]) -> Option<(Vec<f64>, f64, u32)> {
    let first = pieces.first()?;
    match &first.control {
        Control::Picture(p) => {
            let i = bin_data::content_index(&doc.bin_data_content, p.image_attr.bin_data_id)?;
            let bytes = doc.bin_data_content[i]
                .data
                .load_limited(bin_data::MAX_BIN_DATA_BYTES)?;
            let s = PdfStroke::read(&bytes)?;
            let dim = [
                f64::from(u32::from_be_bytes(bytes.get(16..20)?.try_into().ok()?)) * 75.,
                f64::from(u32::from_be_bytes(bytes.get(20..24)?.try_into().ok()?)) * 75.,
            ];
            let crop = [
                f64::from(p.crop.left) / dim[0] * s.frame[0],
                f64::from(p.crop.top) / dim[1] * s.frame[1],
                f64::from(p.crop.right) / dim[0] * s.frame[0],
                f64::from(p.crop.bottom) / dim[1] * s.frame[1],
            ];
            let scale = [
                f64::from(p.common.width) / (crop[2] - crop[0]),
                f64::from(p.common.height) / (crop[3] - crop[1]),
            ];
            let (along, cross) = if first.side < 2 { (1, 0) } else { (0, 1) };
            let dash = s.dash.iter().map(|d| d * scale[along]).collect();
            Some((dash, s.width * scale[cross], s.color))
        }
        Control::Shape(s) => {
            let ShapeObject::Rectangle(r) = s.as_ref() else {
                return None;
            };
            let color = r.drawing.fill.solid.as_ref()?.background_color;
            let mut runs: Vec<_> = pieces
                .iter()
                .filter(|p| p.side == first.side && matches!(p.control, Control::Shape(_)))
                .map(|p| p.along())
                .collect();
            runs.sort();
            let cross = if first.side < 2 {
                first.rect[2] - first.rect[0]
            } else {
                first.rect[3] - first.rect[1]
            };
            // 칸 안 조각은 경계선 굵기의 셀 쪽 절반이다.
            let dash = match runs.as_slice() {
                [a, b, ..] if b.0 > a.1 => vec![(a.1 - a.0) as f64, (b.0 - a.1) as f64],
                _ => Vec::new(),
            };
            Some((dash, (cross * 2) as f64, color))
        }
        _ => None,
    }
}

/// 무늬의 켜짐·꺼짐 비율과 주기에 가장 가까운 한컴 기본 선 종류.
fn nearest_line(dash: &[f64], width: u8) -> BorderLineType {
    let pattern: Vec<f64> = if dash.len() % 2 == 1 {
        dash.iter().chain(dash).copied().collect()
    } else {
        dash.to_vec()
    };
    let period: f64 = pattern.iter().sum();
    let gaps: f64 = pattern.iter().skip(1).step_by(2).sum();
    if pattern.is_empty() || gaps <= 0. || period <= 0. {
        return BorderLineType::Solid;
    }
    let stats = |p: &[f64]| {
        let period: f64 = p.iter().sum();
        let on: f64 = p.iter().step_by(2).sum();
        let ons = p.iter().step_by(2).filter(|v| **v > 0.).count();
        (period, on / period, ons as f64)
    };
    let (period, ratio, ons) = stats(&pattern);
    [
        BorderLineType::Dot,
        BorderLineType::Dash,
        BorderLineType::DashDot,
        BorderLineType::DashDotDot,
    ]
    .into_iter()
    .filter_map(|kind| {
        let Some(StrokeDash::Explicit(px)) = border_dash(kind, width) else {
            return None;
        };
        // 96dpi 화면 단위 -> HWPUNIT.
        let hu: Vec<f64> = px.iter().map(|v| v * 75.).filter(|v| *v > 0.).collect();
        let (p, r, n) = stats(&hu);
        Some((
            (period / p).ln().abs() + (ratio - r).abs() + (ons - n).abs(),
            kind,
        ))
    })
    .min_by(|a, b| a.0.total_cmp(&b.0))
    .map_or(BorderLineType::Solid, |(_, kind)| kind)
}

/// `parent.controls[ti]`의 표를 `edit`로 고치며 칸 테두리 그림을 옮기거나 나누고, 새 경계에 기본
/// 테두리를 단다. 반환: (`edit` 결과, 새로 더할 테두리 모양).
pub(super) fn edit_unproven<R>(
    doc: &Document,
    parent: &mut Paragraph,
    ti: usize,
    edit: impl FnOnce(&mut Table) -> Result<R, String>,
) -> Result<(R, Vec<BorderFill>), HwpError> {
    rehome(doc, parent, ti, edit, false)
}

/// 고친 표의 줄 높이를 글 높이까지 늘린 `fitted`로 바꾸고 그림을 늘린 격자로 옮긴다. 셀 배치는 그대로라
/// 새 경계는 없다.
pub(super) fn refit_unproven(
    doc: &Document,
    parent: &mut Paragraph,
    ti: usize,
    fitted: &Table,
) -> Result<(), HwpError> {
    let fit = |t: &mut Table| {
        if t.cells.len() != fitted.cells.len() {
            return Err("늘린 표의 셀 배치가 다릅니다".to_string());
        }
        for (cell, fit) in t.cells.iter_mut().zip(&fitted.cells) {
            cell.height = fit.height;
        }
        t.common.height = fitted.common.height;
        Ok(())
    };
    rehome(doc, parent, ti, fit, true).map(|_| ())
}

fn rehome<R>(
    doc: &Document,
    parent: &mut Paragraph,
    ti: usize,
    edit: impl FnOnce(&mut Table) -> Result<R, String>,
    refit: bool,
) -> Result<(R, Vec<BorderFill>), HwpError> {
    let mut resources = Resources::new(&doc.bin_data_content);
    let Some(Control::Table(table)) = parent.controls.get(ti) else {
        return Err(error("표를 찾을 수 없습니다"));
    };
    let id = table.common.instance_id;
    let before = grid(table)?;
    let x: Vec<i64> = before.x.iter().map(|v| *v as i64).collect();
    let y: Vec<i64> = before.y.iter().map(|v| *v as i64).collect();
    let single = |tag: CellBorderPaint| {
        tag.mask()
            .filter(|m| m.count_ones() == 1)
            .map(|m| m.trailing_zeros() as usize)
            .ok_or_else(|| {
                error("여러 변을 한 그림으로 그린 PDF 칸 테두리는 나눠 옮길 수 없습니다")
            })
    };
    let mut pieces = Vec::new();
    let mut outside_pieces = Vec::new();
    let mut outside_at = Vec::new();
    let last_table = parent
        .controls
        .iter()
        .rposition(|c| matches!(c, Control::Table(_)))
        .unwrap_or(ti);
    for (i, ctrl) in parent.controls.iter().enumerate() {
        let Some(p) = PaintRef::from_control(ctrl) else {
            continue;
        };
        if !outside_binding(p).is_some_and(|v| v.0 == id) {
            continue;
        }
        let (owner, tag) = outside_owner(p, table, &mut resources).ok_or_else(|| error(STALE))?;
        if i <= last_table {
            return Err(error(STALE));
        }
        let side = single(tag)?;
        let a = p.common();
        // 쪽 기준 자리. 표 원점은 셀 안 조각을 모은 뒤 잰다(`table_origin`).
        let (rx, ry) = (
            i64::from(a.horizontal_offset as i32),
            i64::from(a.vertical_offset as i32),
        );
        outside_pieces.push(Piece {
            control: ctrl.clone(),
            side,
            tag,
            line: side_geometry(&x, &y, &table.cells[owner], side).0,
            owner,
            rect: [rx, ry, rx + i64::from(a.width), ry + i64::from(a.height)],
            outside: true,
        });
        outside_at.push(i);
    }
    let had_outside = !outside_at.is_empty();
    let mut stripped = Vec::with_capacity(table.cells.len());
    for (owner, cell) in table.cells.iter().enumerate() {
        let mut paragraphs = cell.paragraphs.clone();
        for (pi, p) in cell.paragraphs.iter().enumerate() {
            let mut remove = Vec::new();
            for (i, ctrl) in p.controls.iter().enumerate() {
                let Some(paint) = PaintRef::from_control(ctrl) else {
                    continue;
                };
                if paint.common().cell_border_paint.is_none() {
                    continue;
                }
                let tag =
                    valid_paint(id, cell, paint, &mut resources).ok_or_else(|| error(STALE))?;
                // 셀 위 끝에 붙은 첫 문단의 그림만 셀 기준 자리가 정해진다.
                if pi != 0 || cell.vertical_align != VerticalAlign::Top {
                    return Err(error(
                        "셀 위 끝에 붙지 않은 PDF 칸 테두리 그림은 옮길 자리를 정할 수 없습니다",
                    ));
                }
                let side = single(tag)?;
                let a = paint.common();
                let rx = x[usize::from(cell.col)]
                    + i64::from(cell.padding.left)
                    + i64::from(a.horizontal_offset as i32);
                let ry = y[usize::from(cell.row)]
                    + i64::from(cell.padding.top)
                    + i64::from(a.vertical_offset as i32);
                pieces.push(Piece {
                    control: ctrl.clone(),
                    side,
                    tag,
                    line: side_geometry(&x, &y, cell, side).0,
                    owner,
                    rect: [rx, ry, rx + i64::from(a.width), ry + i64::from(a.height)],
                    outside: false,
                });
                remove.push(i);
            }
            if !remove.is_empty() {
                paragraphs[pi] = super::border_paint_edit::without(p, &remove, &[]);
            }
        }
        stripped.push(paragraphs);
    }
    if had_outside {
        let (ox, oy) = table_origin(table, &outside_pieces, &pieces)?;
        for mut o in outside_pieces {
            o.rect = [
                o.rect[0] - ox,
                o.rect[1] - oy,
                o.rect[2] - ox,
                o.rect[3] - oy,
            ];
            pieces.push(o);
        }
    }
    // 표 밖 절반은 같은 셀 변의 셀 안 절반이 있어야 그 변의 소유로 확정된다.
    if pieces.iter().filter(|p| p.outside).any(|o| {
        !pieces
            .iter()
            .any(|p| !p.outside && p.owner == o.owner && p.side == o.side)
    }) {
        return Err(error(
            "셀 안 절반이 없는 표 밖 PDF 테두리 조각은 소유가 확정되지 않아 옮길 수 없습니다",
        ));
    }
    let old_cells: Vec<_> = table
        .cells
        .iter()
        .map(|c| (c.row, c.col, c.row_span, c.col_span))
        .collect();
    if had_outside {
        *parent = super::border_paint_edit::without(parent, &outside_at, &[]);
    }
    let Control::Table(table) = &mut parent.controls[ti] else {
        unreachable!()
    };
    for (cell, paragraphs) in table.cells.iter_mut().zip(stripped) {
        cell.paragraphs = paragraphs;
    }
    let result = edit(table).map_err(HwpError::RenderError)?;
    let after = grid(table)?;
    let nx: Vec<i64> = after.x.iter().map(|v| *v as i64).collect();
    let ny: Vec<i64> = after.y.iter().map(|v| *v as i64).collect();

    // 1. 원본 그림을 같은 자리의 새 셀 변으로 옮긴다.
    let mut ids = Allocator {
        used: used_instance_ids(doc),
        next: 1,
    };
    if refit {
        if nx != x {
            return Err(error(STALE));
        }
        pieces = refit_pieces(pieces, &y, &ny, &mut ids)?;
    }
    let mut cell_paint: Vec<Vec<Control>> = vec![Vec::new(); table.cells.len()];
    let mut outside = Vec::new();
    for piece in &pieces {
        let (a0, a1) = piece.along();
        // 표 끝에 닿은 셀 변은 표 밖으로 이어진다: 모서리를 덮는 바깥 조각은 표 끝 너머에 있다.
        let ends = if piece.side < 2 {
            (ny[0], ny[ny.len() - 1])
        } else {
            (nx[0], nx[nx.len() - 1])
        };
        let mut hits: Vec<(usize, i64, i64)> = table
            .cells
            .iter()
            .enumerate()
            .filter_map(|(ci, c)| {
                let (line, b0, b1) = side_geometry(&nx, &ny, c, piece.side);
                let e0 = if b0 <= ends.0 { i64::MIN / 2 } else { b0 };
                let e1 = if b1 >= ends.1 { i64::MAX / 2 } else { b1 };
                (line == piece.line && a1.min(e1) - a0.max(e0) > 1).then_some((ci, b0, b1))
            })
            .collect();
        hits.sort_by_key(|h| h.1);
        let count = hits.len();
        if count == 0 {
            // 변이 합친 셀 안으로 사라졌을 때만 그 그림을 지운다. 격자가 움직였으면 거절한다.
            let mid = (a0 + a1) / 2;
            let inside = table.cells.iter().any(|c| {
                let (r, col) = (usize::from(c.row), usize::from(c.col));
                let (rb, cb) = (r + usize::from(c.row_span), col + usize::from(c.col_span));
                if piece.side < 2 {
                    nx[col] < piece.line && piece.line < nx[cb] && ny[r] <= mid && mid < ny[rb]
                } else {
                    ny[r] < piece.line && piece.line < ny[rb] && nx[col] <= mid && mid < nx[cb]
                }
            });
            if !inside {
                return Err(error(
                    "편집이 PDF 칸 테두리의 격자를 옮겨 원본 그림의 자리를 정할 수 없습니다",
                ));
            }
        }
        for (k, (ci, b0, b1)) in hits.into_iter().enumerate() {
            let part = if count == 1 {
                piece.clone()
            } else {
                let s0 = if k == 0 { a0 } else { a0.max(b0) };
                let s1 = if k + 1 == count { a1 } else { a1.min(b1) };
                slice(piece, s0, s1, (k > 0).then(|| ids.common()).transpose()?)?
            };
            if piece.outside {
                outside.push((ci, part));
                continue;
            }
            let cell = &table.cells[ci];
            let mut control = part.control;
            let h = part.rect[0] - nx[usize::from(cell.col)] - i64::from(cell.padding.left);
            let v = part.rect[1] - ny[usize::from(cell.row)] - i64::from(cell.padding.top);
            let a = match &mut control {
                Control::Picture(p) => &mut p.common,
                Control::Shape(s) => s.common_mut(),
                _ => unreachable!(),
            };
            a.horizontal_offset = i32::try_from(h).map_err(|_| error(STALE))? as u32;
            a.vertical_offset = i32::try_from(v).map_err(|_| error(STALE))? as u32;
            seal_picture(&mut control, &mut resources).ok_or_else(|| error(STALE))?;
            cell_paint[ci].push(control);
        }
    }

    // 2. 편집 전 셀 안을 지나는 새 경계에만 그 셀 그림에 가장 가까운 기본 테두리를 단다. 줄 높이만
    // 늘린 표에는 새 경계가 없다.
    let mut fills = Vec::new();
    let mut style_of = std::collections::BTreeMap::new();
    let edited = if refit { 0 } else { table.cells.len() };
    for ci in 0..edited {
        let cell = &table.cells[ci];
        let mut fill: Option<BorderFill> = None;
        for side in 0..4 {
            let (line, b0, b1) = side_geometry(&nx, &ny, cell, side);
            let mid = (b0 + b1) / 2;
            let Some(old) = old_cells.iter().position(|&(r, c, rs, cs)| {
                let (r, c) = (usize::from(r), usize::from(c));
                let (rb, cb) = (r + usize::from(rs), c + usize::from(cs));
                if side < 2 {
                    x[c] < line && line < x[cb] && y[r] <= mid && mid < y[rb]
                } else {
                    y[r] < line && line < y[rb] && x[c] <= mid && mid < x[cb]
                }
            }) else {
                continue;
            };
            let key = (old, side < 2);
            let style = style_of.entry(key).or_insert_with(|| {
                let own: Vec<&Piece> = pieces.iter().filter(|p| p.owner == old).collect();
                let parallel: Vec<&Piece> = own
                    .iter()
                    .copied()
                    .filter(|p| (p.side < 2) == (side < 2))
                    .collect();
                source_pattern(doc, if parallel.is_empty() { &own } else { &parallel }).map(
                    |(dash, pen, color)| {
                        let width = border_width_index(pen * 25.4 / 7200.);
                        (nearest_line(&dash, width), width, color)
                    },
                )
            });
            let Some((line_type, width, color)) = *style else {
                continue;
            };
            if fill.is_none() {
                fill = Some(
                    doc.doc_info
                        .border_fills
                        .get(usize::from(cell.border_fill_id).wrapping_sub(1))
                        .cloned()
                        .ok_or_else(|| error("셀 테두리 모양을 찾을 수 없습니다"))?,
                );
            }
            let Some(fill) = fill.as_mut() else {
                unreachable!()
            };
            if fill.borders[side].line_type == BorderLineType::None {
                fill.borders[side].line_type = line_type;
                fill.borders[side].width = width;
                fill.borders[side].color = color;
            }
        }
        if let Some(mut fill) = fill {
            fill.raw_data = None;
            let id = if let Some(i) = doc.doc_info.border_fills.iter().position(|f| f == &fill) {
                i + 1
            } else if let Some(i) = fills.iter().position(|f| f == &fill) {
                doc.doc_info.border_fills.len() + i + 1
            } else {
                fills.push(fill);
                doc.doc_info.border_fills.len() + fills.len()
            };
            table.cells[ci].border_fill_id =
                u16::try_from(id).map_err(|_| error("테두리 모양이 너무 많습니다"))?;
        }
    }

    for (ci, paint) in cell_paint.into_iter().enumerate() {
        if paint.is_empty() {
            continue;
        }
        let cell = &mut table.cells[ci];
        if cell.paragraphs.is_empty() {
            cell.paragraphs.push(Paragraph::new_empty());
        }
        prepend_cell_paint(&mut cell.paragraphs[0], paint);
        // 옮긴 그림이 새 셀에서 그 변의 소유로 다시 확인되어야 한다.
        for ctrl in &cell.paragraphs[0].controls {
            if let Some(p) = PaintRef::from_control(ctrl) {
                if p.common().cell_border_paint.is_some()
                    && valid_paint(id, cell, p, &mut resources).is_none()
                {
                    return Err(error(STALE));
                }
            }
        }
    }
    let mut bound = Vec::with_capacity(outside.len());
    for (ci, part) in outside {
        let mut control = part.control;
        bind_outside(&mut control, table, ci, part.tag, &mut resources)
            .ok_or_else(|| error(STALE))?;
        bound.push(control);
    }
    for control in bound {
        super::border_paint_bands::append(parent, control);
    }
    Ok((result, fills))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dash_patterns_pick_the_nearest_hancom_line() {
        // 0.5pt 선의 2pt 켜짐·2pt 꺼짐(PDF 점선) -> 파선. 짧은 점 -> 점선. 끊김 없음 -> 실선.
        let width = border_width_index(50. * 25.4 / 7200.);
        assert_eq!(nearest_line(&[200., 200.], width), BorderLineType::Dash);
        assert_eq!(nearest_line(&[200.], width), BorderLineType::Dash);
        assert_eq!(nearest_line(&[50., 70.], width), BorderLineType::Dot);
        assert_eq!(
            nearest_line(&[400., 140., 50., 140.], width),
            BorderLineType::DashDot
        );
        assert_eq!(
            nearest_line(&[400., 140., 50., 140., 50., 140.], width),
            BorderLineType::DashDotDot
        );
        assert_eq!(nearest_line(&[], width), BorderLineType::Solid);
    }
}
