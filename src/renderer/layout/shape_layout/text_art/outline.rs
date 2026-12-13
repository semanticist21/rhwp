//! 글맵시 글자의 실제 획을 윗선과 아랫선 사이로 휜다.
use super::{arc_sweep, Pt};
use crate::renderer::filled_path_bounds::path_bounds;
use crate::renderer::legacy_font_outline::{face_contour, MAX_SOURCE_BYTES};
use crate::renderer::render_tree::BoundingBox;
use crate::renderer::PathCommand;
use std::collections::HashMap;
use std::sync::Arc;
use ttf_parser::Face;

/// 문서가 쓰는 글꼴만 보관한다. 같은 파일로 그리는 대체 이름은 바이트를 공유한다.
#[derive(Default)]
pub(crate) struct Fonts(HashMap<String, Arc<[u8]>>);

impl Fonts {
    pub(crate) fn register(&mut self, family: &str, bytes: &[u8]) -> bool {
        if family.is_empty() || family.len() > 512 || bytes.len() > MAX_SOURCE_BYTES {
            return false;
        }
        if bytes.is_empty() {
            return self.0.remove(family).is_some();
        }
        if self.0.get(family).is_some_and(|old| &**old == bytes)
            || (!self.0.contains_key(family) && self.0.len() >= 128)
        {
            return false;
        }
        let source = self.0.values().find(|data| data.as_ref() == bytes);
        let data = if let Some(source) = source {
            source.clone()
        } else {
            let mut total = bytes.len();
            let mut seen = std::collections::HashSet::new();
            for (name, old) in &self.0 {
                if name != family && seen.insert(old.as_ptr()) {
                    total = total.saturating_add(old.len());
                }
            }
            if total > 2 * MAX_SOURCE_BYTES || Face::parse(bytes, 0).is_err() {
                return false;
            }
            Arc::from(bytes)
        };
        self.0.insert(family.to_owned(), data);
        true
    }

    pub(super) fn face(&self, family: &str) -> Option<Face<'_>> {
        Face::parse(self.0.get(family)?, 0).ok()
    }
}

/// 한컴 12.30은 H와 Hapgy의 H 높이가 다르다. 글줄 전체 잉크의 위·아래를 틀에 맞춘다.
pub(super) fn ink_band(face: &Face<'_>, line: &[(char, f64)]) -> Option<(f64, f64)> {
    let (mut top, mut bottom) = (i16::MIN, i16::MAX);
    for &(c, _) in line {
        if !c.is_whitespace() {
            if let Some(bb) = face
                .glyph_index(c)
                .and_then(|id| face.glyph_bounding_box(id))
            {
                top = top.max(bb.y_max);
                bottom = bottom.min(bb.y_min);
            }
        }
    }
    let em = f64::from(face.units_per_em());
    (top > bottom).then(|| {
        (
            -f64::from(top) / em,
            (f64::from(top) - f64::from(bottom)) / em,
        )
    })
}

pub(super) fn advance(face: &Face<'_>, c: char) -> Option<f64> {
    let id = face.glyph_index(c)?;
    Some(f64::from(face.glyph_hor_advance(id)?) / f64::from(face.units_per_em()))
}

fn source(face: &Face<'_>, c: char) -> Option<Vec<PathCommand>> {
    let id = face.glyph_index(c)?;
    if face.is_color_glyph(id) || face.glyph_svg_image(id).is_some() {
        return None;
    }
    face_contour(face, id)
}

fn map_contour(commands: &mut [PathCommand], map: impl Fn(Pt) -> Pt) {
    for cmd in commands {
        match cmd {
            PathCommand::MoveTo(x, y) | PathCommand::LineTo(x, y) => (*x, *y) = map((*x, *y)),
            PathCommand::CurveTo(x1, y1, x2, y2, x, y) => {
                (*x1, *y1) = map((*x1, *y1));
                (*x2, *y2) = map((*x2, *y2));
                (*x, *y) = map((*x, *y));
            }
            PathCommand::ClosePath => {}
            PathCommand::ArcTo(..) => unreachable!("글꼴 윤곽에는 호가 없다"),
        }
    }
}

/// 한컴의 아치와 한 줄 원은 획을 부채꼴로 펴지 않는다. 각 글자를 호의 접선에 맞춰
/// 돌리고, 회전한 글줄 전체의 잉크 경계가 글맵시 틀을 채우도록 늘인다.
pub(super) struct ArcLine {
    bounds: BoundingBox,
    glyphs: std::vec::IntoIter<Vec<PathCommand>>,
}

impl ArcLine {
    pub(super) fn new(
        face: &Face<'_>,
        band: Pt,
        line: &[(char, f64)],
        shape: i32,
        shift: f64,
        scale: f64,
        budget: &mut usize,
    ) -> Option<Self> {
        let width = line.iter().map(|(_, w)| w).sum::<f64>();
        let sweep = arc_sweep(shape);
        let sign = if matches!(shape, 49 | 51) { -1. } else { 1. };
        let radius = width / scale / sweep + 0.5;
        let mut cursor = 0.;
        let mut glyphs = Vec::new();
        let mut left = f64::INFINITY;
        let mut top = f64::INFINITY;
        let mut right = f64::NEG_INFINITY;
        let mut bottom = f64::NEG_INFINITY;
        let mut remaining = *budget;
        for &(c, w) in line {
            let u = (cursor + (0.5 + shift) * w) / width;
            cursor += w;
            if c.is_whitespace() {
                continue;
            }
            if w <= 0. {
                return None;
            }
            let advance = advance(face, c)?;
            let mut path = source(face, c)?;
            remaining = remaining.checked_sub(path.len())?;
            let (sin, cos) = (std::f64::consts::PI + sign * sweep * u).sin_cos();
            map_contour(&mut path, |(x, y)| {
                let along = sign * (x - advance / 2.);
                let r = radius - sign * ((y - band.0) / band.1 - 0.5);
                (r * cos - along * sin, r * sin + along * cos)
            });
            let bb = path_bounds(&path, |p| p)?;
            left = left.min(bb.x);
            top = top.min(bb.y);
            right = right.max(bb.x + bb.width);
            bottom = bottom.max(bb.y + bb.height);
            glyphs.push(path);
        }
        if right <= left || bottom <= top {
            return None;
        }
        *budget = remaining;
        Some(Self {
            bounds: BoundingBox::new(left, top, right - left, bottom - top),
            glyphs: glyphs.into_iter(),
        })
    }

    pub(super) fn next(&mut self, project: impl Fn(f64, f64) -> Pt) -> Option<Arc<[PathCommand]>> {
        let mut path = self.glyphs.next()?;
        let bb = self.bounds;
        map_contour(&mut path, |(x, y)| {
            project((x - bb.x) / bb.width, (y - bb.y) / bb.height)
        });
        Some(path.into())
    }
}

/// 글자 중심을 원점으로 하는 em 단위에 보관해 쪽 이동·묶음 변환·그림자에도 같은 윤곽을 쓴다.
pub(super) fn bend(
    face: &Face<'_>,
    c: char,
    band: (f64, f64),
    project: impl Fn(f64, f64) -> Pt,
    budget: &mut usize,
) -> Option<Arc<[PathCommand]>> {
    if *budget == 0 {
        return None;
    }
    let advance = advance(face, c)?;
    if advance == 0. {
        return None;
    }
    let contour = source(face, c)?;
    let map = |(x, y): Pt| project(x / advance, (y - band.0) / band.1);
    let mut out = Vec::new();
    let limit = (*budget).min(8192);
    let result = warp(&mut out, map, limit, contour);
    *budget -= out.len();
    result?;
    Some(out.into())
}

fn warp(
    out: &mut Vec<PathCommand>,
    map: impl Fn(Pt) -> Pt,
    limit: usize,
    contour: Vec<PathCommand>,
) -> Option<()> {
    let mut start = (0., 0.);
    let mut from = start;
    for command in contour {
        if out.len() >= limit {
            return None;
        }
        match command {
            PathCommand::MoveTo(x, y) => {
                from = (x, y);
                start = from;
                let (x, y) = map(from);
                out.push(PathCommand::MoveTo(x, y));
            }
            PathCommand::LineTo(x, y) => {
                segment(out, &map, line(from, (x, y)), 0, limit)?;
                from = (x, y);
            }
            PathCommand::CurveTo(x1, y1, x2, y2, x, y) => {
                segment(out, &map, [from, (x1, y1), (x2, y2), (x, y)], 0, limit)?;
                from = (x, y);
            }
            PathCommand::ClosePath => {
                if from != start {
                    segment(out, &map, line(from, start), 0, limit)?;
                }
                if out.len() >= limit {
                    return None;
                }
                out.push(PathCommand::ClosePath);
                from = start;
            }
            PathCommand::ArcTo(..) => return None,
        }
    }
    Some(())
}

fn lerp(a: Pt, b: Pt, t: f64) -> Pt {
    (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t)
}

fn line(a: Pt, b: Pt) -> [Pt; 4] {
    [a, lerp(a, b, 1. / 3.), lerp(a, b, 2. / 3.), b]
}

fn cubic([p, a, b, q]: [Pt; 4], t: f64) -> Pt {
    let m = lerp(a, b, t);
    lerp(lerp(lerp(p, a, t), m, t), lerp(m, lerp(b, q, t), t), t)
}

/// 직선도 물결을 가로지를 때는 곡선이 된다. 투영한 네 점을 지나는 3차 곡선을 구하고
/// 중간 오차가 큰 구간만 반씩 나눈다. 양 끝과 중점이 일직선인 물결도 확인한다.
fn segment(
    out: &mut Vec<PathCommand>,
    map: &impl Fn(Pt) -> Pt,
    source: [Pt; 4],
    depth: u8,
    limit: usize,
) -> Option<()> {
    if out.len() >= limit {
        return None;
    }
    let [p, a, b, q] = source;
    let start = map(p);
    let end = map(q);
    let m = map(cubic(source, 1. / 3.));
    let n = map(cubic(source, 2. / 3.));
    let control = |p: Pt, u: Pt, v: Pt, q: Pt| {
        let axis = |p: f64, u: f64, v: f64, q: f64| (18. * u - 9. * v - 5. * p + 2. * q) / 6.;
        (axis(p.0, u.0, v.0, q.0), axis(p.1, u.1, v.1, q.1))
    };
    let c = control(start, m, n, end);
    let d = control(end, n, m, start);
    let curve = [start, c, d, end];
    if !curve.iter().all(|(x, y)| x.is_finite() && y.is_finite()) {
        return None;
    }
    let distance = |a: Pt, b: Pt| (a.0 - b.0).abs().max((a.1 - b.1).abs());
    if depth < 7
        && [1. / 6., 0.5, 5. / 6.]
            .into_iter()
            .any(|t| distance(cubic(curve, t), map(cubic(source, t))) > 0.0005)
    {
        let l = lerp(p, a, 0.5);
        let r = lerp(b, q, 0.5);
        let mid = lerp(a, b, 0.5);
        let u = lerp(l, mid, 0.5);
        let v = lerp(mid, r, 0.5);
        let split = lerp(u, v, 0.5);
        segment(out, map, [p, l, u, split], depth + 1, limit)?;
        segment(out, map, [split, v, r, q], depth + 1, limit)?;
    } else if distance(c, lerp(start, end, 1. / 3.)) < 1e-7
        && distance(d, lerp(start, end, 2. / 3.)) < 1e-7
    {
        out.push(PathCommand::LineTo(end.0, end.1));
    } else {
        out.push(PathCommand::CurveTo(c.0, c.1, d.0, d.1, end.0, end.1));
    }
    Some(())
}
