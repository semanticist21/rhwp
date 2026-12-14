//! 글맵시 배치: 글자를 글맵시 모양(틀)의 윗선·아랫선 사이에 한 글자씩 놓는다.
//!
//! 실제 글꼴을 받으면 획을 틀에 맞춰 휘고, 윤곽이 없으면 글자별 크기·장평·회전으로 그린다.
//! 개체 상자를 0~1로 두고 윗선 T(u)와 아랫선 B(u) 사이에 글자 띠를 맞춘다.

use crate::model::shape::{DrawingObjAttr, TextArt};
use crate::model::style::FillType;
use crate::model::text_paint::TextPaint;
use crate::model::ColorRef;
use crate::renderer::layout::text_measurement::estimate_text_width;
use crate::renderer::render_tree::{BoundingBox, FieldMarkerType, TextRunNode};
use crate::renderer::{StrokeDash, TextArtBrush, TextArtPaint, TextStyle};
use std::f64::consts::PI;

pub(crate) mod outline;

type Pt = (f64, f64);

// 한컴 12.30 인쇄본의 글자 기둥 양 끝을 상자 크기에 대한 천분율로 잰다.
// 각 표본은 [위 x, 위 y, 아래 x, 아래 y]이고 사이를 Catmull–Rom 곡선으로 잇는다.
fn printed_frame(shape: i32, u: f64) -> (Pt, Pt) {
    let samples: &[[i16; 4]] = match shape {
        20 | 21 => &[
            [0, 420, 250, 1000],
            [95, 283, 342, 868],
            [191, 161, 435, 750],
            [289, 69, 527, 662],
            [387, 23, 620, 619],
            [487, 36, 715, 633],
            [588, 94, 810, 692],
            [691, 183, 906, 782],
            [795, 287, 1000, 887],
        ],
        22 | 23 => &[
            [193, 3, 4, 818],
            [284, 71, 147, 890],
            [349, 118, 270, 943],
            [411, 148, 382, 978],
            [501, 168, 502, 999],
            [606, 146, 640, 975],
            [677, 114, 761, 938],
            [738, 68, 878, 886],
            [806, 3, 999, 817],
        ],
        24..=27 => &[
            [1, 398, 0, 987],
            [99, 347, 77, 854],
            [189, 351, 162, 785],
            [273, 391, 254, 765],
            [359, 439, 353, 763],
            [451, 473, 458, 754],
            [553, 464, 570, 709],
            [628, 415, 676, 640],
            [698, 362, 769, 540],
            [769, 298, 848, 425],
            [841, 221, 913, 307],
            [917, 123, 964, 203],
            [999, 4, 1000, 122],
        ],
        28 | 29 => &[
            [3, 7, 120, 639],
            [120, 146, 193, 765],
            [231, 254, 266, 858],
            [353, 324, 360, 931],
            [504, 351, 503, 989],
            [644, 327, 654, 919],
            [760, 259, 746, 849],
            [873, 150, 813, 762],
            [996, 4, 881, 645],
        ],
        30 | 31 => &[
            [0, 6, 428, 1000],
            [132, 6, 514, 897],
            [272, 12, 605, 804],
            [403, 18, 720, 715],
            [570, 78, 816, 669],
            [730, 171, 909, 650],
            [871, 302, 999, 650],
        ],
        34 | 35 => &[
            [340, 142, 6, 993],
            [400, 71, 167, 916],
            [444, 28, 295, 867],
            [485, 6, 401, 843],
            [541, 0, 498, 835],
            [598, 8, 594, 846],
            [641, 28, 709, 870],
            [686, 70, 844, 915],
            [745, 143, 999, 988],
        ],
        47 => &[
            [0, 8, 1, 1000],
            [87, 178, 107, 992],
            [177, 297, 213, 974],
            [269, 376, 322, 942],
            [364, 421, 436, 892],
            [463, 449, 557, 813],
            [610, 442, 678, 731],
            [741, 404, 775, 645],
            [850, 344, 858, 551],
            [937, 267, 930, 449],
            [1000, 182, 1000, 340],
        ],
        _ => unreachable!(),
    };
    let mirror = matches!(shape, 21 | 26 | 27 | 31);
    let u = if mirror { 1. - u } else { u };
    let values = interpolate_frame(samples, u);
    let at = |i: usize| {
        if (0.0..=1.).contains(&u) {
            values[i].clamp(0., 1.)
        } else {
            values[i]
        }
    };
    let x = |k| if mirror { 1.0 - at(k) } else { at(k) };
    if matches!(shape, 23 | 25 | 26 | 29 | 35) {
        ((x(2), 1.0 - at(3)), (x(0), 1.0 - at(1)))
    } else {
        ((x(0), at(1)), (x(2), at(3)))
    }
}

fn interpolate_frame(samples: &[[i16; 4]], u: f64) -> [f64; 4] {
    let last = samples.len() - 1;
    let pos = u * last as f64;
    let i = (pos as usize).min(last - 1);
    let t = pos - i as f64;
    let at = |k: usize| {
        let value = |j: usize| f64::from(samples[j][k]);
        let b = value(i);
        let c = value(i + 1);
        let a = if i > 0 { value(i - 1) } else { 2.0 * b - c };
        let d = if i + 1 < last {
            value(i + 2)
        } else {
            2.0 * c - b
        };
        // 글자 간격이 좁아 틀 밖으로 나간 획은 끝 기울기를 잇는다.
        if !(0.0..=1.0).contains(&t) {
            return (b + t * (c - b)) / 1000.;
        }
        let p = b + 0.5
            * t
            * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)));
        p / 1000.
    };
    std::array::from_fn(at)
}

// 원통·손톱·은행잎과 물결·부채꼴은 양쪽 옆선도 휜다. 한컴에서 줄 간격을 바꿔 글자 기둥의
// 중간 지점을 잰 뒤 직선에서 벗어나는 양을 왼쪽과 오른쪽 사이에서 보간한다.
fn frame_point(shape: i32, u: f64, v: f64) -> Pt {
    let ((tx, ty), (bx, by)) = envelope(shape, u);
    let (x, y) = (tx + (bx - tx) * v, ty + (by - ty) * v);
    let sides: &[[i16; 4]] = match shape {
        20 | 21 => &[[0; 4], [0, 1, 3, 9], [0, 1, 4, 12], [0; 4]],
        24..=27 => &[[0; 4], [0, 3, 0, -1], [0, 3, 0, -1], [0; 4]],
        47 => &[[0; 4], [0, 2, 0, 3], [0, 2, 0, 4], [0; 4]],
        22 | 23 => &[[0; 4], [7, -32, -6, -22], [4, -21, -8, -30], [0; 4]],
        28 | 29 => &[
            [0; 4],
            [-18, -14, 17, -15],
            [-31, -29, 31, -28],
            [-29, 9, 31, 11],
            [-27, 18, 25, 15],
            [-22, 0, 18, 5],
            [0; 4],
        ],
        30 | 31 => &[
            [0; 4],
            [14, -15, 5, 15],
            [6, -43, 8, 22],
            [-16, -85, 4, 14],
            [0; 4],
        ],
        _ => return (x, y),
    };
    let flip_x = matches!(shape, 21 | 26 | 27 | 31);
    let flip_y = matches!(shape, 23 | 25 | 26 | 29);
    let across = if flip_x { 1. - u } else { u };
    let [lx, ly, rx, ry] = interpolate_frame(sides, if flip_y { 1. - v } else { v });
    let dx = lx + (rx - lx) * across;
    let dy = ly + (ry - ly) * across;
    (
        if flip_x { x - dx } else { x + dx },
        if flip_y { y - dy } else { y + dy },
    )
}

/// 글맵시 모양 번호(HWP 값)의 윗선·아랫선 점. u는 글줄 방향 0~1이다.
pub(crate) fn envelope(shape: i32, u: f64) -> (Pt, Pt) {
    let s = (PI * u).sin();
    let v = 1.0 - (2.0 * u - 1.0).abs(); // 가운데 1, 양 끝 0인 산
    let shoulder = 1.0 - s * s;
    let flat = |t: f64, b: f64| ((u, t), (u, b));
    match shape {
        // 한컴 12.30의 인쇄 PDF에서 Arial I를 17개·29개 놓고 두 높이로 잰 글자 띠의 비율.
        0 => ((0.3 + 0.7 * u, 0.0), (0.7 * u, 1.0)),
        1 => ((0.7 * u, 0.0), (0.3 + 0.7 * u, 1.0)),
        2 => flat(0.71 * u, 1.0),
        3 => flat(0.71 * (1.0 - u), 1.0),
        4 => flat(0.0, 1.0 - 0.71 * u),
        5 => flat(0.0, 1.0 - 0.71 * (1.0 - u)),
        6 => flat(0.34 * u, 1.0 - 0.34 * u),
        7 => flat(0.34 * (1.0 - u), 1.0 - 0.34 * (1.0 - u)),
        8 => ((0.3 + 0.4 * u, 0.0), (u, 1.0)),
        9 => ((u, 0.0), (0.3 + 0.4 * u, 1.0)),
        10 => flat(0.38 * v, 1.0),
        11 => flat(0.0, 1.0 - 0.38 * v),
        12 => flat(0.25 * v, 0.75 + 0.25 * v),
        13 => flat(0.25 * (1.0 - v), 1.0 - 0.25 * v),
        14 => flat(0.38 * v, 1.0 - 0.38 * v),
        15 => flat(0.25 * (1.0 - v), 1.0 - 0.25 * (1.0 - v)),
        16 | 17 => {
            // 물결 1·2는 양끝과 가운데가 같은 높이고 양쪽 1/4 지점의 굽이가 반대다.
            let wave = if u <= 0.5 {
                3. * u * (0.5 - u)
            } else {
                3. * (u - 0.5) * (u - 1.)
            };
            let y = if shape == 16 { wave } else { -wave };
            flat(0.25 + y, 0.75 + y)
        }
        18 | 19 => {
            // 한컴 12.30에서 물결 3·4의 각 반쪽은 가로·세로 모두 3차 곡선이다.
            // 같은 폭의 글자도 양끝과 한가운데에서 넓어지고 1/4·3/4 지점에서 좁아진다.
            let t = 2. * u.min(1. - u);
            let bend = t * t * (3. - 2. * t);
            let x = t - 0.5 * bend;
            let x = if u <= 0.5 { x } else { 1. - x };
            let y = 0.25 * if shape == 18 { bend } else { 1. - bend };
            ((x, y), (x, y + 0.75))
        }
        20..=31 | 34 | 35 | 47 => printed_frame(shape, u),
        32 | 33 => {
            let x = if shape == 32 { u } else { 1.0 - u };
            // 오른쪽·왼쪽으로 팽창은 가운데에서 기울기가 달라지는 두 직선이다.
            let k = 0.35 - 0.2 * x - 0.3 * (x - 0.5).max(0.0);
            flat(k, 1.0 - k)
        }
        36 => flat(0.58 * s, 1.0),
        37 => flat(0.0, 1.0 - 0.58 * s),
        38 => flat(0.305 * s, 1.0 - 0.305 * s),
        39 => flat(0.195 * shoulder, 1.0 - 0.195 * shoulder),
        40 => flat(0.27 * shoulder, 1.0),
        41 => flat(0.0, 1.0 - 0.27 * shoulder),
        43..=46 => (rounded_point(shape, u, 0.), rounded_point(shape, u, 1.)),
        // 모양 견본의 띠 너비. 본문에서는 글줄의 실제 폭에 따라 안쪽 반지름을 정한다.
        48..=51 => arc_frame(shape, u, 0.45),
        // 두 줄·세 줄 견본은 위아래 호를 함께 나타낸다.
        52..=54 => arc_frame(50, u, 0.45),
        _ => flat(0.0, 1.0),
    }
}

// 한컴 12.30 인쇄본에서 원통은 양 끝에서 가운데로 갈수록 옆면의 기울기가
// 줄어든다. 왼쪽·오른쪽 원통은 글줄의 절반만 좁아진다.
fn rounded_point(shape: i32, u: f64, v: f64) -> Pt {
    let t = (1. - 2. * v).abs();
    if shape == 46 {
        // 원은 글자를 둘레에 놓지 않고 위아래 90도 호 사이에 세운다.
        let (sin, cos) = ((u - 0.5) * PI / 2.).sin_cos();
        let rim = 0.5 + 0.5 * sin;
        let mid = u - 0.013 * (2. * PI * u).sin();
        return (mid + (rim - mid) * t * t, 0.5 + (v - 0.5) * cos);
    }
    let u = if shape == 45 { 1. - u } else { u };
    let (rim, mid) = if shape == 44 {
        (0.2 + 0.6 * u, u)
    } else {
        (
            (0.2 + 0.6 * u).max(u),
            0.635 * u + 0.395 * (u - 0.5).max(0.),
        )
    };
    let x = mid + (rim - mid) * t.powi(3);
    (if shape == 45 { 1. - x } else { x }, v)
}

fn arc_sweep(shape: i32) -> f64 {
    if matches!(shape, 50 | 51) {
        2.0 * PI
    } else {
        PI
    }
}

/// 아치와 한 줄 원의 윗선·아랫선. 아래쪽에서 시작하면 글자 윗면이 안을 향한다.
fn arc_frame(shape: i32, u: f64, inner: f64) -> (Pt, Pt) {
    let lower = matches!(shape, 49 | 51);
    let full = matches!(shape, 50 | 51);
    let sweep = arc_sweep(shape);
    let angle = PI + if lower { -u } else { u } * sweep;
    let (sin, cos) = angle.sin_cos();
    let at = |r: f64| {
        let x = 0.5 + 0.5 * r * cos;
        let y = if full {
            0.5 + 0.5 * r * sin
        } else if lower {
            r * sin
        } else {
            1.0 + r * sin
        };
        (x, y)
    };
    if lower {
        (at(inner), at(1.0))
    } else {
        (at(1.0), at(inner))
    }
}

// 안쪽 호 길이가 글줄 폭이 되도록 띠 높이를 정하되 세 줄이면 가운데 줄의 자리를 남긴다.
fn arc_inner(shape: i32, rows: usize, width_em: f64) -> f64 {
    let inner = width_em / (width_em + arc_sweep(shape));
    if rows == 3 {
        inner.max(1.0 / 3.0)
    } else {
        inner
    }
}

// 한컴 12.30 인쇄본에서 세 줄 원의 둘째 줄은 수평이고 마지막 줄은 원 2만 거꾸로 돈다.
fn arc_point(
    shape: i32,
    line: usize,
    rows: usize,
    single: bool,
    width_em: f64,
    u: f64,
    v: f64,
) -> Pt {
    if rows == 3 && line == 1 {
        return (0.2 + 0.6 * u, (1.0 + v) / 3.0);
    }
    let lower = line > 0;
    if single {
        // 한 글자로 한 바퀴를 돌면 양 끝이 겹쳐 폭이 사라진다. 한컴처럼 상자에 맞춰 세운다.
        let n = rows as f64;
        return match shape {
            50 => (1.0 - v, u),
            51 => (v, 1.0 - u),
            _ if !lower => (u, v / n),
            53 => (1.0 - u, 1.0 - v / n),
            _ => (u, 1.0 - (1.0 - v) / n),
        };
    }
    let inner = arc_inner(shape, rows, width_em);
    let (u, v) = if lower && shape == 53 {
        (1.0 - u, 1.0 - v)
    } else {
        (u, v)
    };
    let ((tx, ty), (bx, by)) = arc_frame(if lower { 49 } else { shape }, u, inner);
    let y = ty + (by - ty) * v;
    let y = if rows == 1 {
        y
    } else if lower {
        0.5 + y / 2.0
    } else {
        y / 2.0
    };
    (tx + (bx - tx) * v, y)
}

/// 글맵시 한 글자의 그리기 자리와 글자.
pub(crate) struct TextArtGlyph {
    pub bbox: BoundingBox,
    pub run: TextRunNode,
}

impl TextArtGlyph {
    /// 글자 축을 묶음 행렬로 옮기고, 회전 뒤의 두 축으로 분해한다.
    pub(super) fn apply_group(&mut self, [a, b, c, d]: [f64; 4]) -> Option<(f64, f64)> {
        let (sin, cos) = if self.run.rotation == 1e-6 {
            (0., 1.)
        } else {
            self.run.rotation.to_radians().sin_cos()
        };
        let (ux, uy) = (a * cos + c * sin, b * cos + d * sin);
        // 원통의 기울어진 세로축을 먼저 적용한 뒤 묶음 좌표로 옮긴다.
        let lean = self
            .run
            .style
            .text_art_paint
            .as_ref()
            .and_then(|paint| paint.cross_axis)
            .map_or(0., |(skew, _)| skew);
        let (vx, vy) = (c * cos - a * sin + lean * ux, d * cos - b * sin + lean * uy);
        let sx = ux.hypot(uy);
        let sy = (a * d - b * c) / sx;
        if !(sx.is_finite() && sx > 0. && sy.is_finite() && sy != 0.) {
            return None;
        }
        let skew = (ux * vx + uy * vy) / (sx * sy.abs());
        let angle = uy.atan2(ux).to_degrees();
        // 묶음과 글자 회전이 상쇄되어도 글자 칸 중앙 정렬 경로를 유지한다.
        self.run.rotation = if angle.abs() < 1e-6 { 1e-6 } else { angle };
        self.run.style.font_size *= sy.abs();
        self.run.style.ratio *= sx / sy.abs();
        self.run.baseline *= sy.abs();
        if lean != 0. || skew.abs() > 1e-9 || sy < 0. {
            let art = self
                .run
                .style
                .text_art_paint
                .get_or_insert_with(Default::default);
            std::sync::Arc::make_mut(art).cross_axis = Some((skew, sy.signum()));
        }
        Some((self.bbox.width * sx, self.bbox.height * sy.abs()))
    }
}

/// 그림을 읽지 못하면 기존 글자색을 유지한다.
fn image_brush(
    drawing: &DrawingObjAttr,
    resources: &[super::BinDataContent],
    dpi: f64,
) -> Option<Box<crate::renderer::TextArtImage>> {
    use crate::renderer::image_header::{
        canvaskit_encoded_image_header, CanvasKitEncodedImageFormat as Format,
    };
    if drawing.fill.fill_type != FillType::Image {
        return None;
    }
    let fill = drawing.fill.image.as_ref()?;
    let bytes = super::find_bin_data_bytes(resources, fill.bin_data_id)?;
    let header = canvaskit_encoded_image_header(&bytes)?;
    let format = match header.format {
        Format::Png => image::ImageFormat::Png,
        Format::Jpeg => image::ImageFormat::Jpeg,
        Format::Bmp => image::ImageFormat::Bmp,
        _ => return None,
    };
    if !header.is_within_decode_limits() {
        return None;
    }
    // 일반 도형처럼 효과를 한 번만 굽는다. 변환하지 않은 그림도 헤더만 남은
    // 경우가 있어 채우기로 채택하기 전에 실제로 읽을 수 있는지 확인한다.
    use crate::renderer::image_resolver::{
        image_node_with_resolved_payload, resolve_image_payload, validate_brush_image,
    };
    // 한컴은 글맵시 틀의 원래 크기와 무관하게 그림 픽셀을 96 dpi로 배치한다.
    let scale = dpi / 96.;
    let size = (header.width as f64 * scale, header.height as f64 * scale);
    let node = super::image_fill_node(fill, Some(bytes), Some(size));
    let image = if let Some(payload) = resolve_image_payload(&node) {
        image_node_with_resolved_payload(&node, Some(&payload))
    } else {
        validate_brush_image(node.data.as_deref()?, format)?;
        node
    };
    Some(Box::new(crate::renderer::TextArtImage(image)))
}

/// 개체 상자(x, y, w, h, px)에 글맵시 글자들을 놓는다. 그림자가 있으면 그림자 글자를 먼저 낸다.
pub(crate) fn layout_text_art(
    art: &TextArt,
    drawing: &DrawingObjAttr,
    layout: &crate::renderer::layout::LayoutEngine,
    bbox: BoundingBox,
    to_page: [f64; 4],
    parent: crate::renderer::render_tree::ShapeTransform,
    bin_data_content: &[super::BinDataContent],
) -> Vec<TextArtGlyph> {
    let (x, y, w, h) = (bbox.x, bbox.y, bbox.width, bbox.height);
    let source: Vec<_> = art.text.split('\n').collect();
    let count = source.len();
    // 원문 줄을 한컴이 그리는 띠에 나눈다. 두 줄 원에서 홀수로 남는 한 줄은
    // 위쪽에 붙이고, 세 줄 원에서 두 줄이 남으면 위와 아래에 하나씩 붙인다.
    let counts = match art.shape {
        52 | 53 if count >= 3 => {
            let top = count.div_ceil(3);
            [top, count / 3, count - top - count / 3]
        }
        52..=54 if count > 1 => [count.div_ceil(2), count / 2, 0],
        _ => [count, 0, 0],
    };
    let joined;
    let lines = if counts.iter().any(|&n| n > 1) {
        let mut start = 0;
        joined = counts
            .iter()
            .take_while(|&&n| n > 0)
            .map(|&n| {
                let line = source[start..start + n].concat();
                start += n;
                line
            })
            .collect::<Vec<_>>();
        joined.iter().map(String::as_str).collect()
    } else {
        source
    };
    if w <= 0.0 || h <= 0.0 || art.text.trim().is_empty() {
        return Vec::new();
    }
    let dpi = layout.dpi;
    let face = layout.text_art_fonts.face(&art.font_name);
    // 매우 긴 글맵시나 복잡한 글꼴도 윤곽을 담는 메모리는 한 개체당 약 4MiB로 제한한다.
    let mut budget = 4 * 1024 * 1024 / std::mem::size_of::<crate::renderer::PathCommand>();
    let image = image_brush(drawing, bin_data_content, dpi);
    let (shape, gradient) = super::drawing_to_shape_style(drawing, dpi);
    let color = gradient
        .as_ref()
        .and_then(|g| g.colors.first().copied())
        .or(shape.fill_color)
        .or_else(|| shape.pattern.as_ref().map(|p| p.background_color))
        .unwrap_or(0);
    // 채우기 없음으로 바꿔도 이전 단색 정보가 남아 있을 수 있다.
    let fill = match drawing.fill.fill_type {
        FillType::None => false,
        FillType::Solid => shape.fill_color.is_some() || shape.pattern.is_some(),
        _ => true,
    };
    let paint = (shape.stroke_color.is_some() || !fill || drawing.fill.alpha != 0).then(|| {
        TextPaint {
            fill,
            width_mpt: (shape.stroke_width * 72_000.0 / dpi).round() as u32,
            stroke_color: shape.stroke_color.unwrap_or(0) & 0x00ff_ffff,
            fill_alpha: 255 - drawing.fill.alpha,
            stroke_alpha: shape.stroke_color.map_or(0, |_| 255 - shape.stroke_alpha),
            line_join: 1,
            miter_limit_milli: 4000,
        }
        .at_dpi(dpi)
    });
    let (mut left, mut top, mut right, mut bottom) = (0.0_f64, 0.0_f64, w, h);
    // 기준 글꼴 크기에서 글자 폭을 재고 틀에 맞춰 늘인다.
    let base = 100.0;
    let style = TextStyle {
        font_family: art.font_name.clone(),
        font_size: base,
        ratio: 1.0,
        color,
        ..Default::default()
    };
    let char_scale = f64::from(art.char_spacing.max(1)) / 100.0;
    let line_scale = f64::from(art.line_spacing.max(1)) / 100.0;
    let measured: Vec<Vec<(char, f64)>> = lines
        .iter()
        .map(|line| {
            line.chars()
                .map(|c| {
                    let width = face
                        .as_ref()
                        .and_then(|f| outline::advance(f, c))
                        .map(|em| em * base)
                        .unwrap_or_else(|| estimate_text_width(&c.to_string(), &style));
                    (c, width * char_scale)
                })
                .collect()
        })
        .collect();
    let widths: Vec<f64> = measured
        .iter()
        .map(|l| l.iter().map(|(_, a)| a).sum::<f64>())
        .collect();
    let block_w = widths.iter().cloned().fold(0.0, f64::max).max(1.0);
    let n = count as f64;
    // 줄 높이는 글자 크기 × 줄 간격이고, 마지막 줄은 글자 크기만 차지한다.
    let block_h = base * (1.0 + (n - 1.0) * line_scale);

    // 한컴 12.30 비연속 그림자(X·Y는 상자 너비·높이의 %): 글자를 그만큼 줄인 상자에 놓고, 그림자는 같은
    // 글자를 그 거리만큼 옮겨 그린다. 그림자가 상자 밖으로 나가지 않게 글자 상자를 그림자 반대쪽에 붙인다.
    let shadow = (art.shadow_type != 0).then(|| {
        (
            f64::from(art.shadow_offset_x) / 100.0 * w,
            f64::from(art.shadow_offset_y) / 100.0 * h,
            ColorRef::from(art.shadow_color),
        )
    });
    let (sx, sy) = shadow.map_or((0.0, 0.0), |(sx, sy, _)| (sx, sy));
    let (x, y) = (x + (-sx).max(0.0), y + (-sy).max(0.0));
    let (w, h) = ((w - sx.abs()).max(1.0), (h - sy.abs()).max(1.0));
    let mut main = Vec::new();
    let mut shadows = Vec::new();
    let circular = matches!(art.shape, 48..=54);
    let mut arc = face
        .as_ref()
        .filter(|_| circular)
        .and_then(|f| outline::arc_glyphs(f, art, &measured, &counts, base, &mut budget));
    for (li, line) in measured.iter().enumerate() {
        let lw = widths[li];
        if lw <= 0.0 {
            continue;
        }
        let ink = face
            .as_ref()
            .filter(|_| arc.is_none())
            .and_then(|f| outline::ink_band(f, line).map(|band| (f, band)));
        let rounded = matches!(art.shape, 43..=46);
        // 폭 없는 공백이 앞뒤에 붙어도 눈에 보이는 한 글자가 한 바퀴를 차지한다.
        let single = circular
            && line
                .iter()
                .filter(|(_, advance)| *advance > 0.0)
                .take(2)
                .count()
                == 1;
        let point = |u: f64, v: f64| {
            // 50% 간격의 마지막 글자는 칸 너비의 두 배까지 뻗는다.
            let u = u.clamp(-1., 3.);
            let (px, py) = if circular {
                arc_point(art.shape, li, lines.len(), single, lw / base, u, v)
            } else if rounded {
                rounded_point(art.shape, u, v)
            } else {
                frame_point(art.shape, u, v)
            };
            (x + px * w, y + py * h)
        };
        let block_w = if circular { lw } else { block_w };
        let chars = line.len().max(1) as f64;
        // 정렬: 0 왼쪽, 1 오른쪽, 2 가운데, 3·4 양 끝(글자 사이를 고르게 벌린다).
        let (mut cursor, gap) = match art.align {
            1 => (block_w - lw, 0.0),
            2 => ((block_w - lw) / 2.0, 0.0),
            3 if li + 1 < lines.len() => (0.0, (block_w - lw) / (chars - 1.0).max(1.0)),
            4 => (0.0, (block_w - lw) / (chars - 1.0).max(1.0)),
            _ => (0.0, 0.0),
        };
        // 한컴 12.30에서 아치 앞의 틀은 개행마다 0.1em을 전체 폭에만 더한다.
        // 개행 자리에서 글자를 띄우지 않고, 정렬에 관계없이 오른쪽 끝을 그만큼 비운다.
        let block_w = if circular {
            block_w
        } else {
            block_w + (n - 1.) * 0.1 * base * char_scale
        };
        // 한컴 12.30 인쇄본에서 글자 간격을 바꿔도 각 칸의 시작점은 같다.
        // 칸의 중심에서, 간격을 곱하기 전 글자 폭의 절반이 되는 자리까지 옮긴다.
        let shift = (0.5 / char_scale).min(1.0) - 0.5;
        let shift = if !circular || (lines.len() == 3 && li == 1) {
            shift
        } else if single {
            0.
        } else {
            // 원과 아치는 안쪽 호의 이동 거리를 글자 띠 가운데 호의 각도로 바꾼다.
            let inner = arc_inner(art.shape, lines.len(), lw / base);
            shift * 2. * inner / (1. + inner)
        };
        let line_top = base * line_scale * li as f64;
        let (v0, v1) = if circular {
            (0.0, 1.0)
        } else {
            (line_top / block_h, (line_top + base) / block_h)
        };
        for &(c, adv) in line {
            let u0 = cursor / block_w;
            let u1 = (cursor + adv) / block_w;
            cursor += adv + gap;
            if c.is_whitespace() {
                continue;
            }
            let arc_glyph = arc.as_mut().and_then(Iterator::next);
            let uc = (u0 + u1) / 2.0 + (u1 - u0) * shift;
            let vc = (v0 + v1) / 2.0;
            // 획을 직접 휘지 못하는 글꼴에서는 기둥의 평균 위치에 글자를 놓는다.
            // 한 줄은 양쪽 절반의 3차 곡선을, 여러 줄은 위쪽 띠만 적분한다.
            let column = |u: f64| {
                let (mx, my) = point(u, vc);
                if !rounded {
                    return (mx, my);
                }
                let edge = (point(u, v0).0 + point(u, v1).0) / 2.;
                let weight = if count == 1 && art.shape != 46 {
                    0.25
                } else {
                    1. / 3.
                };
                (mx + (edge - mx) * weight, my)
            };
            let (lx, ly) = column(u0);
            let (rx, ry) = column(u1);
            let (mut cx, cy) = point(uc, vc);
            if rounded {
                // 한 글자가 원통 가운데의 굽이를 걸쳐도 칸의 양 끝에 맞춘다.
                cx = (lx + rx) / 2. + (rx - lx) * shift;
            }
            let (tx, ty) = point(uc, v0);
            let (bx, by) = point(uc, v1);
            // 한컴은 세로 기둥이 곧은 틀(물결·팽창 따위)에서 글자를 세운 채 위아래로만 늘이므로 돌리지 않는다.
            // 아치·원처럼 기둥이 기운 틀에서만 글자를 기둥 방향으로 돌린다.
            let rotation = if rounded || (by >= ty && (bx - tx).abs() < 1e-6 * w.max(1.0)) {
                0.0
            } else {
                (-(bx - tx)).atan2(by - ty).to_degrees()
            };
            let glyph_w = if rotation == 0.0 {
                (rx - lx).abs()
            } else {
                ((rx - lx).powi(2) + (ry - ly).powi(2)).sqrt()
            };
            let glyph_h = if rounded {
                by - ty
            } else {
                ((bx - tx).powi(2) + (by - ty).powi(2)).sqrt()
            };
            // 여러 줄을 한 띠에 이으면 한 글자 폭이 0.1px 아래로 내려가도 인쇄·확대할 수 있다.
            if glyph_w <= 0. || !glyph_w.is_finite() || glyph_h < 0.1 {
                continue;
            }
            // 원통·원의 가로획은 수평으로 두고 세로획만 기울인다.
            let lean = if rounded { (bx - tx) / glyph_h } else { 0. };
            let font_size = glyph_h;
            let natural = adv / base * font_size;
            let ratio = if natural > 0.0 {
                glyph_w / natural
            } else {
                1.0
            };
            let outline = if arc_glyph.is_none() && ink.is_none() {
                None
            } else {
                let (sin, cos) = rotation.to_radians().sin_cos();
                let to_glyph = |(px, py): Pt| {
                    let (dx, dy) = (px - cx, py - cy);
                    let ly = dy * cos - dx * sin;
                    (
                        (dx * cos + dy * sin - lean * ly) / (font_size * ratio),
                        ly / font_size,
                    )
                };
                if let Some(mut path) = arc_glyph {
                    outline::map_contour(&mut path, |(u, v)| to_glyph((x + u * w, y + v * h)));
                    Some(path.into())
                } else {
                    ink.and_then(|(face, band)| {
                        outline::bend(
                            face,
                            c,
                            band,
                            |x, y| {
                                // 대체 글자가 섞이면 윤곽을 읽은 글자도 각 칸의 회전축을 쓴다.
                                if circular {
                                    return ((x - 0.5) * adv / (base * char_scale), y - 0.5);
                                }
                                let u = uc + (x - 0.5) * (u1 - u0) / char_scale;
                                to_glyph(point(u, v0 + y * (v1 - v0)))
                            },
                            &mut budget,
                        )
                    })
                }
            };
            let glyph = |cx: f64, cy: f64, color: ColorRef| {
                let run_style = TextStyle {
                    font_family: art.font_name.clone(),
                    font_size,
                    ratio,
                    text_art_paint: (outline.is_some() || lean.abs() > 1e-9).then(|| {
                        std::sync::Arc::new(TextArtPaint {
                            outline: outline.clone(),
                            cross_axis: (lean.abs() > 1e-9).then_some((lean, 1.)),
                            ..Default::default()
                        })
                    }),
                    color,
                    ..Default::default()
                };
                TextArtGlyph {
                    bbox: BoundingBox::new(
                        cx - glyph_w / 2.0,
                        cy - font_size / 2.0,
                        glyph_w,
                        font_size,
                    ),
                    run: TextRunNode {
                        text: c.to_string(),
                        style: run_style,
                        char_shape_id: None,
                        para_shape_id: None,
                        section_index: None,
                        para_index: None,
                        char_start: None,
                        cell_context: None,
                        is_para_end: false,
                        is_line_break_end: false,
                        // 회전 경로는 글자 칸 가운데를 기준으로 그리므로 0도도 아주 작게 둔다.
                        rotation: if rotation.abs() < 1e-6 {
                            1e-6
                        } else {
                            rotation
                        },
                        is_vertical: false,
                        char_overlap: None,
                        border_fill_id: 0,
                        baseline: font_size * 0.85,
                        field_marker: FieldMarkerType::None,
                        layout_positions: None,
                        display_text: None,
                    },
                }
            };
            if let Some((sx, sy, scolor)) = shadow {
                shadows.push(glyph(cx + sx, cy + sy, scolor));
            }
            if gradient.is_some() || image.is_some() {
                // 글자 간격은 칸 너비만 줄인다. 실제 잉크는 원래 전진 폭과 글꼴 여유까지
                // 회전해 도형을 넘을 수 있다. 채우기 축은 두고 타일만 넓힌다.
                let (sin, cos) = rotation.to_radians().sin_cos();
                let half_w = (glyph_w / char_scale + 0.5 * font_size * ratio) / 2.;
                let half_h = font_size * 0.75;
                let dx = half_w * cos.abs() + half_h * (sin.abs() + lean.abs());
                let dy = half_w * sin.abs() + half_h * cos.abs();
                let (x, y) = (cx - bbox.x, cy - bbox.y);
                left = left.min(x - dx);
                top = top.min(y - dy);
                right = right.max(x + dx);
                bottom = bottom.max(y + dy);
                // 좁은 물결처럼 글자가 틀 위아래로 휠 때에는 실제 윤곽까지 타일을 늘린다.
                if let Some(bounds) = outline.as_ref().and_then(|path| {
                    crate::renderer::filled_path_bounds::path_bounds(path, |(u, v)| {
                        let dx = font_size * (u * ratio + lean * v);
                        let dy = font_size * v;
                        (x + dx * cos - dy * sin, y + dx * sin + dy * cos)
                    })
                }) {
                    left = left.min(bounds.x);
                    top = top.min(bounds.y);
                    right = right.max(bounds.x + bounds.width);
                    bottom = bottom.max(bounds.y + bounds.height);
                }
            }
            main.push(glyph(cx, cy, color));
        }
    }
    let size = (bbox.width, bbox.height);
    let coverage = (left, top, right - left, bottom - top);
    let brush = match drawing.fill.fill_type {
        FillType::Image => image.map(|image| TextArtBrush::Image {
            image,
            size,
            coverage,
            to_page,
        }),
        FillType::Gradient => {
            gradient
                .filter(|g| g.colors.len() >= 2)
                .map(|g| TextArtBrush::Gradient {
                    info: *g,
                    size,
                    to_page,
                    coverage,
                })
        }
        FillType::Solid => shape.pattern.and_then(|info| {
            let [a, b, c, d, e, f] = parent
                .paint_skew(bbox)
                .unwrap_or_else(|| parent.matrix_about(bbox));
            let det = a * d - b * c;
            if !det.is_finite() || det.abs() < 1e-12 {
                return None;
            }
            let (x, y) = (bbox.x, bbox.y);
            Some(TextArtBrush::Pattern {
                info,
                inverse_axes: [d / det, -b / det, -c / det, a / det],
                origin_shift: (a * x + c * y + e - x, b * x + d * y + f - y),
            })
        }),
        _ => None,
    }
    .map(std::sync::Arc::new);
    for glyph in &mut main {
        glyph.run.style.text_paint = paint;
        if brush.is_some() || shape.stroke_dash != StrokeDash::Solid {
            let b = glyph.bbox;
            let paint = glyph
                .run
                .style
                .text_art_paint
                .get_or_insert_with(Default::default);
            let paint = std::sync::Arc::make_mut(paint);
            paint.brush = brush.clone();
            paint.center = (b.x + b.width / 2. - bbox.x, b.y + b.height / 2. - bbox.y);
            paint.stroke_dash = shape.stroke_dash;
        }
    }
    shadows.extend(main);
    shadows
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounded_stems_follow_printed_sides() {
        // 한컴 12.30에서 Arial I 17개를 102.5×30pt에 놓고 잰 첫째·가운데·마지막 기둥.
        for (shape, top, middle) in [
            (43, [0.215, 0.502, 0.971], [0.019, 0.320, 0.803]),
            (44, [0.215, 0.497, 0.780], [0.030, 0.500, 0.971]),
            (45, [0.030, 0.498, 0.785], [0.197, 0.680, 0.982]),
            (46, [0.167, 0.500, 0.836], [0.028, 0.500, 0.973]),
        ] {
            for (i, u) in [0.5 / 17., 0.5, 16.5 / 17.].into_iter().enumerate() {
                let (up, down) = envelope(shape, u);
                assert!((up.0 - top[i]).abs() < 0.012, "모양 {shape}, 윗선 {i}");
                assert!((down.0 - top[i]).abs() < 0.012, "모양 {shape}, 아랫선 {i}");
                let x = rounded_point(shape, u, 0.5).0;
                assert!((x - middle[i]).abs() < 0.012, "모양 {shape}, 가운데 {i}");
            }
        }
    }

    #[test]
    fn curved_sides_follow_printed_stems_inside_the_frame() {
        // 한컴 12.30에서 Arial I를 두 줄에 아홉 글자씩 넣고 줄 간격을 100%로 지정했다.
        // 첫째 띠의 둘째와 열일곱째 기둥은 틀의 높이 절반까지 내려온다.
        for (shape, left, right) in [
            (22, (0.181, 0.423), (0.818, 0.431)),
            (23, (0.186, 0.574), (0.819, 0.564)),
            (28, (0.101, 0.422), (0.884, 0.445)),
            (29, (0.102, 0.577), (0.883, 0.554)),
            (30, (0.276, 0.455), (0.876, 0.453)),
            (31, (0.110, 0.458), (0.716, 0.441)),
            (20, (0.186, 0.624), (0.819, 0.510)),
            (21, (0.166, 0.528), (0.800, 0.603)),
            (25, (0.086, 0.395), (0.935, 0.824)),
            (26, (0.053, 0.851), (0.893, 0.410)),
            (27, (0.052, 0.171), (0.895, 0.594)),
            (47, (0.078, 0.574), (0.931, 0.365)),
        ] {
            for (u, (x, y)) in [(0.082, left), (0.899, right)] {
                let (px, py) = frame_point(shape, u, 0.5);
                assert!(
                    (px - x).abs() < 0.01 && (py - y).abs() < 0.018,
                    "모양 {shape} 위치 {u}: {px} {py}"
                );
            }
        }
    }

    #[test]
    fn every_shape_keeps_top_above_bottom_inside_box() {
        for shape in 0..55 {
            for i in 0..=20 {
                let u = f64::from(i) / 20.0;
                let ((tx, ty), (bx, by)) = envelope(shape, u);
                for v in [tx, ty, bx, by] {
                    assert!((-0.01..=1.01).contains(&v), "shape {shape} u {u}: {v}");
                }
                if !matches!(shape, 46..=54) {
                    assert!(ty < by, "shape {shape} u {u}");
                }
            }
        }
    }
}
