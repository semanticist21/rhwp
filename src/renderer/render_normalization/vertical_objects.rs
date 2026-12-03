//! 세로쓰기 구역의 글자처럼 둔 표·그림을 가로·세로를 바꾼 대역 그림으로 짠다.
//!
//! 한컴 12.30은 세로쓰기 본문(눕힌 쪽)의 글자처럼 둔 개체를 돌리지 않고 세워 두므로, 눕힌
//! 쪽에서 개체가 차지하는 자리는 가로·세로가 바뀐다: 열 두께(줄 높이)가 개체의 실제 폭(+좌우
//! 바깥 여백)이고, 열을 따라 나아가는 길이가 실제 높이(+위아래 바깥 여백)다. 줄 나눔·쪽 나눔·
//! 줄 안 배치가 모두 그 크기를 쓰도록 개체를 그 크기의 빈 그림으로 바꿔 짜고, 본문을 세운 뒤
//! 그 자리에 원래 개체를 그린다(`LayoutEngine::place_vertical_objects`).
use crate::model::control::Control;
use crate::model::image::Picture;
use crate::model::paragraph::Paragraph;
use crate::model::shape::{CommonObjAttr, SizeCriterion};
use crate::renderer::style_resolver::ResolvedStyleSet;

/// 세운 뒤 다시 그릴 원래 개체: (문단 번호, 컨트롤 번호, 개체).
pub(crate) type VerticalObject = (usize, usize, Control);

fn common_of(control: &Control) -> Option<&CommonObjAttr> {
    match control {
        Control::Table(table) => Some(&table.common),
        Control::Picture(picture) => Some(&picture.common),
        _ => None,
    }
    .filter(|common| common.treat_as_char)
}

/// 표 옆(왼쪽·오른쪽) 캡션이 더하는 폭. 위·아래 캡션은 표 측정 높이에 이미 들어 있고, 그림은
/// 점유 크기에 캡션이 모두 들어 있다.
fn side_caption_hu(control: &Control) -> i32 {
    use crate::model::shape::CaptionDirection;
    match control {
        Control::Table(table) => table
            .caption
            .as_ref()
            .filter(|c| {
                matches!(
                    c.direction,
                    CaptionDirection::Left | CaptionDirection::Right
                )
            })
            .map_or(0, |c| {
                i32::try_from(c.width)
                    .unwrap_or(i32::MAX)
                    .saturating_add(i32::from(c.spacing).max(0))
            }),
        _ => 0,
    }
}

/// 대역으로 바꿀 개체가 있는 문단인가.
pub(crate) fn has_objects(para: &Paragraph) -> bool {
    para.controls
        .iter()
        .any(|control| common_of(control).is_some())
}

/// 문단의 글자처럼 둔 표·그림을 대역 그림으로 바꾸고 원래 개체를 (컨트롤 번호, 개체)로 돌려준다.
/// 캡션은 한컴처럼 개체와 함께 가로로 서므로 캡션까지 든 상자의 가로·세로를 바꾼다.
pub(crate) fn stand_in(
    para: &mut Paragraph,
    styles: &ResolvedStyleSet,
    dpi: f64,
) -> Vec<(usize, Control)> {
    let mut originals = Vec::new();
    for (index, control) in para.controls.iter_mut().enumerate() {
        let Some(common) = common_of(control) else {
            continue;
        };
        let Some((width, height)) =
            crate::renderer::composer::inline_control_occupied_size_hwp(control, styles, dpi)
        else {
            continue;
        };
        let width = width.saturating_add(side_caption_hu(control));
        let common = CommonObjAttr {
            width: height.max(1) as u32,
            height: width.max(1) as u32,
            margin: Default::default(),
            hwp_shadow_margin: None,
            width_criterion: SizeCriterion::Absolute,
            height_criterion: SizeCriterion::Absolute,
            ..common.clone()
        };
        let mut picture = Picture {
            common,
            ..Default::default()
        };
        picture.shape_attr.current_width = picture.common.width;
        picture.shape_attr.current_height = picture.common.height;
        let original = std::mem::replace(control, Control::Picture(Box::new(picture)));
        originals.push((index, original));
    }
    originals
}

/// `stand_in`이 바꾼 개체를 제자리로 돌린다.
pub(crate) fn restore(para: &mut Paragraph, originals: Vec<(usize, Control)>) {
    for (index, control) in originals {
        para.controls[index] = control;
    }
}
