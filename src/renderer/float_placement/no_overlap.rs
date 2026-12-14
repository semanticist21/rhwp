//! 본문에서 서로 겹침을 허용하지 않은 떠 있는 개체의 자리.
//!
//! 한컴 12.30 Mac Print 실측(20가지 배치): 문단 기준이고 쪽 영역 안으로 제한했으며 겹침을 허용하지
//! 않은 어울림·자리차지 개체끼리만 서로 비킨다. 문서 순서로 놓으면서 바깥 여백까지 포함한 상자가
//! 앞 개체와 만나면 그 개체 바로 아래로 내려가고, 내려간 자리에서 다시 살핀다. 그래서 두 개체 사이
//! 빈자리에 들어갈 수 있으면 거기에 놓인다. 가로로 만나지 않거나 한쪽이라도 겹침을 허용하면,
//! 또 글 앞·글 뒤 개체와는 움직이지 않는다.

use super::{
    hwpunit_to_px, picture_flow_frame_size_hu, signed_hwpunit, stored_picture_anchor_delta,
    ObjectPlacementFrame,
};
use crate::model::control::Control;
use crate::model::paragraph::Paragraph;
use crate::model::shape::{CommonObjAttr, TextWrap, VertAlign, VertRelTo};
use crate::renderer::style_resolver::ResolvedStyleSet;

/// 글 없는 문단의 자리차지 개체인가. 글이 있으면 줄을 짠 계획이 내려갈 자리를 정한다.
pub(crate) fn takes_place_alone(para: &Paragraph, control: &Control) -> bool {
    let common = match control {
        Control::Picture(picture) => &picture.common,
        Control::Shape(shape) => shape.common(),
        _ => return false,
    };
    common.text_wrap == TextWrap::TopAndBottom && para.text.trim().is_empty()
}

/// 바깥 여백까지 포함한 개체 상자(쪽 절대 px).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ObjectBox {
    pub(crate) left: f64,
    pub(crate) right: f64,
    pub(crate) top: f64,
    pub(crate) bottom: f64,
}

/// 맞닿은 상자를 겹침으로 보지 않는 반올림 여유(px).
const TOUCH: f64 = 0.5;

impl ObjectBox {
    fn meets(&self, other: &Self) -> bool {
        self.left < other.right - TOUCH
            && other.left < self.right - TOUCH
            && self.top < other.bottom - TOUCH
            && other.top < self.bottom - TOUCH
    }

    fn moved(self, by: f64) -> Self {
        Self {
            top: self.top + by,
            bottom: self.bottom + by,
            ..self
        }
    }

    /// 앞 개체들과 겹치지 않을 때까지 내려간 거리.
    fn drop_below(&self, placed: &[Self]) -> f64 {
        let mut moved = *self;
        while let Some(bottom) = placed
            .iter()
            .filter(|other| moved.meets(other))
            .map(|other| other.bottom)
            .reduce(f64::max)
        {
            moved = moved.moved(bottom - moved.top);
        }
        moved.top - self.top
    }
}

/// 다음 쪽 맨 위로 넘긴 개체를 먼저 넘긴 개체들 아래에 놓는다.
pub(crate) fn settle_at_top(
    mut own: ObjectBox,
    top: f64,
    placed: &[ObjectBox],
) -> (f64, ObjectBox) {
    own = own.moved(top - own.top);
    let drop = own.drop_below(placed);
    (drop, own.moved(drop))
}

/// 걸린 줄을 따라 놓이며 글줄을 비키게 하는 본문 개체의 속성인가.
fn flows(common: &CommonObjAttr) -> bool {
    !common.treat_as_char
        && common.vert_rel_to == VertRelTo::Para
        && common.vert_align == VertAlign::Top
        && matches!(common.text_wrap, TextWrap::Square | TextWrap::TopAndBottom)
}

/// 다른 개체와 겹치지 않게 비키는 본문 개체의 속성인가.
pub(crate) fn keeps_apart(common: &CommonObjAttr) -> bool {
    flows(common) && !common.allow_overlap && common.flow_with_text
}

/// 글줄을 비키게 하는 개체 하나의 자리.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Settled {
    /// 원래 자리에서 내려간 거리(px).
    pub(crate) drop: f64,
    /// 다른 개체와 겹치지 않게 비키는 개체인가.
    pub(crate) apart: bool,
    /// 개체가 글의 흐름과 떨어져 놓였는가. 뒤 글은 개체 끝이 아니라 글 끝에서 잇는다.
    pub(crate) detached: bool,
    pub(crate) area: ObjectBox,
    /// 문단 위끝에서 개체가 걸린 줄까지의 거리(px).
    pub(crate) anchor: f64,
}

/// 글줄을 비키게 하는 그림·도형의 바깥 상자와 걸린 줄. 캡션은 상자 크기를 따로 재야 하므로 기존 경로에 남긴다.
fn object_box(
    frame: &ObjectPlacementFrame<'_>,
    para: &Paragraph,
    index: usize,
    styles: &ResolvedStyleSet,
) -> Option<(ObjectBox, f64, bool)> {
    let control = para.controls.get(index)?;
    let (common, width, height) = match control {
        Control::Picture(picture) if picture.caption.is_none() => {
            let (width, height) = picture_flow_frame_size_hu(picture);
            (&picture.common, width, height)
        }
        Control::Shape(shape)
            if crate::renderer::composer::shape_caption_for_layout(shape).is_none() =>
        {
            let common = shape.common();
            (
                common,
                signed_hwpunit(common.width),
                signed_hwpunit(common.height),
            )
        }
        _ => return None,
    };
    if !flows(common) || width <= 0 || height <= 0 {
        return None;
    }
    let margin = &common.margin;
    let outer = |size: i32, before: i16, after: i16| {
        hwpunit_to_px(
            size.saturating_add(i32::from(before) + i32::from(after)),
            frame.dpi,
        )
    };
    let width = outer(width, margin.left, margin.right);
    let height = outer(height, margin.top, margin.bottom);
    let anchor = stored_picture_anchor_delta(para, index, frame.column.width, styles, frame.dpi)
        .unwrap_or(0.0);
    let (left, top) = frame.position(common, width, height);
    let top = top + anchor;
    [left, top, width, height]
        .iter()
        .all(|value| value.is_finite())
        .then_some((
            ObjectBox {
                left,
                right: left + width,
                top,
                bottom: top + height,
            },
            anchor,
            keeps_apart(common),
        ))
}

/// 개체를 앞 개체들 아래로 비킨 자리에 놓는다. 글줄을 비키게 하지 않는 개체는 `None`이다.
/// `pushed`는 같은 문단의 앞 개체가 글줄을 밀어 걸린 줄이 내려간 거리다.
pub(crate) fn settle(
    frame: &ObjectPlacementFrame<'_>,
    para: &Paragraph,
    index: usize,
    styles: &ResolvedStyleSet,
    pushed: f64,
    placed: &[ObjectBox],
) -> Option<Settled> {
    let (own, anchor, apart) = object_box(frame, para, index, styles)?;
    let placed = if apart { placed } else { &[] };
    let drop = pushed + own.moved(pushed).drop_below(placed);
    Some(Settled {
        drop,
        apart,
        detached: drop > 0.0,
        area: own.moved(drop),
        anchor,
    })
}
