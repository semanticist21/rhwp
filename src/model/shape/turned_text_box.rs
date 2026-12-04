//! 돌리거나 뒤집은 글상자. 한/글 12.30은 글을 돌리지 않고, 돌린 외곽의 외접 상자에 똑바로 앉힌다.
//! 글이 넘치면 위 변을 둔 채 외곽을 쪽 세로 방향으로 늘이므로, 비스듬한 글상자는 기울어진다.

use super::{RectangleShape, ShapeComponentAttr, ShapeObject};

/// 글이 도형을 따라 돌지 않고 외접 상자에 똑바로 서는 글상자. 타원·다각형·곡선 안의 글도 그렇다.
pub fn has_upright_text(shape: &ShapeObject) -> bool {
    let Some(drawing) = shape.drawing() else {
        return false;
    };
    let attr = &drawing.shape_attr;
    (attr.rotation_angle != 0 || attr.horz_flip || attr.vert_flip)
        && drawing.text_box.is_some()
        && !matches!(shape, ShapeObject::Rectangle(rect) if is_positioned_line(rect))
}

/// PDF에서 가져온 돌린 글줄. 글줄이 여백 없는 상자의 원본 크기와 같고 상자를 따라 돈다.
// ponytail: HWP·HWPX에 이 출처를 적는 칸이 없어 크기로 가린다. 사용자가 글줄에 꼭 맞춘 여백 없는
// 글상자도 걸리면 저장에 남는 표지를 따로 둔다.
fn is_positioned_line(rect: &RectangleShape) -> bool {
    let attr = &rect.drawing.shape_attr;
    let Some(text_box) = &rect.drawing.text_box else {
        return false;
    };
    let [paragraph] = text_box.paragraphs.as_slice() else {
        return false;
    };
    let [line] = paragraph.line_segs.as_slice() else {
        return false;
    };
    [
        text_box.margin_left,
        text_box.margin_right,
        text_box.margin_top,
        text_box.margin_bottom,
    ] == [0; 4]
        && i64::from(line.segment_width) == i64::from(attr.original_width)
        && i64::from(line.line_height) == i64::from(attr.original_height)
}

/// 돌리기 전 크기(HWPUNIT). 넘친 글로 늘인 저장 행렬이면 늘이기 전 크기를 되찾는다.
/// 한/글의 저장 `cur`은 늘인 행렬의 대각 성분이라 크기가 아니다(14000×7000을 30도 돌려 늘이면 15635×9453).
pub fn unstretched_size(attr: &ShapeComponentAttr) -> (f64, f64) {
    let (ow, oh) = (
        f64::from(attr.original_width),
        f64::from(attr.original_height),
    );
    let k = saved_stretch(attr);
    if k != 1.0 && ow > 0.0 && oh > 0.0 {
        return (
            ow * attr.render_sx.hypot(attr.render_c / k),
            oh * attr.render_b.hypot(attr.render_sy / k),
        );
    }
    let or = |current: u32, original: f64| {
        if current > 0 {
            f64::from(current)
        } else {
            original
        }
    };
    (or(attr.current_width, ow), or(attr.current_height, oh))
}

/// 저장 행렬에 새긴 쪽 세로 배율. 행렬을 이 배율로 나누면 두 축이 다시 직각이 된다.
/// 90도 단위로 돌린 상자는 늘여도 직각이라 1이다(늘인 크기가 그대로 새 크기가 된다).
pub fn saved_stretch(attr: &ShapeComponentAttr) -> f64 {
    let (top, bottom) = (
        attr.render_sx * attr.render_b,
        attr.render_c * attr.render_sy,
    );
    let k = (-bottom / top).sqrt();
    if attr.has_saved_affine_geometry() && top.abs() > 1e-6 && k.is_finite() && k > 1.001 {
        k
    } else {
        1.0
    }
}

/// 돌리기 전 축(가로, 세로)이 쪽에서 가리키는 벡터 `[ax, ay, bx, by]`. 쪽 세로로 `stretch`배 늘인다.
pub fn axes(attr: &ShapeComponentAttr, stretch: f64) -> [f64; 4] {
    let (sin, cos) = f64::from(attr.rotation_angle).to_radians().sin_cos();
    let fx = if attr.horz_flip { -1.0 } else { 1.0 };
    let fy = if attr.vert_flip { -1.0 } else { 1.0 };
    [cos * fx, stretch * sin * fx, -sin * fy, stretch * cos * fy]
}

/// 원본 → 쪽 선형 행렬 `[a, b, c, d]`를 저장용 (크기, 회전) 행렬로 나눈다. 회전은 개체의 회전각이고
/// 나머지(늘임·배율·대칭)가 크기 행렬이 된다.
pub fn scale_and_rotation(
    attr: &ShapeComponentAttr,
    [a, b, c, d]: [f64; 4],
) -> ([f64; 6], [f64; 6]) {
    let (sin, cos) = f64::from(attr.rotation_angle).to_radians().sin_cos();
    (
        [
            cos * a + sin * c,
            cos * b + sin * d,
            0.0,
            cos * c - sin * a,
            cos * d - sin * b,
            0.0,
        ],
        [cos, -sin, 0.0, sin, cos, 0.0],
    )
}
