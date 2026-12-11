//! 돌리거나 뒤집거나 기울인 글상자. 한/글 12.30은 글을 돌리지 않고, 돌린 외곽의 외접 상자에 똑바로 앉힌다.
//! 글이 넘치면 위 변을 둔 채 외곽을 쪽 세로 방향으로 늘이므로, 비스듬한 글상자는 기울어진다.

use super::{RectangleShape, ShapeComponentAttr, ShapeObject};

/// 글이 도형을 따라 돌지 않고 외접 상자에 똑바로 서는 글상자. 타원·다각형·곡선 안의 글도 그렇다.
pub fn has_upright_text(shape: &ShapeObject) -> bool {
    let Some(drawing) = shape.drawing() else {
        return false;
    };
    let attr = &drawing.shape_attr;
    (attr.rotation_angle != 0 || attr.horz_flip || attr.vert_flip || attr.is_sheared())
        && drawing.text_box.is_some()
        && !matches!(shape, ShapeObject::Rectangle(rect)
            if is_positioned_line(rect) || rectangle_fills_saved_axes(rect))
}

/// 회전과 역회전이 저장 행렬에서 상쇄되어 최종 축 정렬 프레임을 이미 채운 사각형.
pub(crate) fn rectangle_fills_saved_axes(rect: &RectangleShape) -> bool {
    let sa = &rect.drawing.shape_attr;
    sa.rotation_angle.rem_euclid(360) != 0
        && sa.has_saved_affine_geometry()
        && sa.render_b == 0.0
        && sa.render_c == 0.0
        && sa.render_sx > 0.0
        && sa.render_sy > 0.0
        && !sa.horz_flip
        && !sa.vert_flip
        && sa.current_width > 0
        && sa.current_height > 0
        && (sa.current_width != rect.common.width || sa.current_height != rect.common.height)
        && (f64::from(sa.original_width) * sa.render_sx).round() == f64::from(rect.common.width)
        && (f64::from(sa.original_height) * sa.render_sy).round() == f64::from(rect.common.height)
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
