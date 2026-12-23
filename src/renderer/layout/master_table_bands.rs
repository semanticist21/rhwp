//! 바탕쪽의 자리차지 표가 차지한 띠와, 그 띠를 피해 앉는 글줄·표. 한컴 12.30 저장본의 줄 좌표와 PDF로 확인한 규칙이다.

use super::{hwpunit_to_px, LayoutRect, TextWrap};
use crate::model::paragraph::Paragraph;
use crate::model::shape::CommonObjAttr;
use crate::model::table::Table;
use crate::renderer::render_tree::{BoundingBox, RenderNode, RenderNodeType};

/// 글줄이 함께 놓일 수 없는 표인가(글자처럼 취급하지 않은 자리차지).
pub(super) fn takes_place(table: &Table) -> bool {
    !table.common.treat_as_char && table.common.text_wrap == TextWrap::TopAndBottom
}

/// 그린 표 노드에서 바깥 여백까지 넣은 띠를 얻는다.
pub(super) fn table_band(table: &Table, nodes: &[RenderNode], dpi: f64) -> Option<BoundingBox> {
    let node = nodes
        .iter()
        .rev()
        .find(|node| takes_place(table) && matches!(node.node_type, RenderNodeType::Table(_)))?;
    let px = |hu: i16| hwpunit_to_px(i32::from(hu), dpi);
    let (left, top) = (px(table.outer_margin_left), px(table.outer_margin_top));
    Some(BoundingBox {
        x: node.bbox.x - left,
        y: node.bbox.y - top,
        width: node.bbox.width + left + px(table.outer_margin_right),
        height: node.bbox.height + top + px(table.outer_margin_bottom),
    })
}

/// 높이 `height`인 줄을 `top`에서 시작해 어느 띠와도 겹치지 않는 자리까지 내린다.
pub(super) fn clear(
    bands: &[BoundingBox],
    area: &LayoutRect,
    mut top: f64,
    height: f64,
    dpi: f64,
) -> f64 {
    // 맞닿은 줄은 겹친 것이 아니다. px 환산 오차는 반 HWPUNIT까지 봐준다.
    let touch = dpi / 14400.0;
    while let Some(band) = bands.iter().find(|band| {
        band.x < area.x + area.width
            && area.x < band.x + band.width
            && top + touch < band.y + band.height
            && band.y + touch < top + height
    }) {
        top = band.y + band.height;
    }
    top
}

/// 문단 기준 표의 띠 `band`가 앞서 놓인 표의 띠와 겹치지 않으려면 내려가야 할 거리. 한컴은 "서로 겹침 허용"을
/// 켜거나 "쪽 영역 안으로 제한"을 끈 표를 내리지 않고, 가로로 겹치지 않는 표는 나란히 둔다.
pub(super) fn stacking_drop(
    earlier: &[BoundingBox],
    common: &CommonObjAttr,
    band: BoundingBox,
    dpi: f64,
) -> f64 {
    if common.allow_overlap || !common.flow_with_text {
        return 0.0;
    }
    let area = LayoutRect {
        x: band.x,
        y: band.y,
        width: band.width,
        height: band.height,
    };
    clear(earlier, &area, band.y, band.height, dpi) - band.y
}

/// `start`째 줄부터 띠에 걸리지 않고 이어지는 줄 묶음의 (조판을 시작할 y, 끝 줄 번호).
/// 줄간격은 띠에 걸려도 되고, 문단 위 간격 `before`는 띠가 민 거리에 묻힌다.
pub(super) fn seat_lines(
    bands: &[BoundingBox],
    para: &Paragraph,
    area: &LayoutRect,
    start: usize,
    y: f64,
    before: f64,
    dpi: f64,
) -> (f64, usize) {
    let lines = para.line_segs.get(start..).unwrap_or_default();
    let Some(first) = lines.first().filter(|_| !bands.is_empty()) else {
        return (y, para.line_segs.len().max(start + 1));
    };
    let px = |hu| hwpunit_to_px(hu, dpi);
    let before = if start == 0 { before } else { 0.0 };
    let top = clear(bands, area, y + before, px(first.line_height), dpi);
    let mut next = top;
    let seated = lines
        .iter()
        .take_while(|line| {
            let free = clear(bands, area, next, px(line.line_height), dpi) == next;
            next += px(line.line_height + line.line_spacing);
            free
        })
        .count();
    (top - before, start + seated.max(1))
}
