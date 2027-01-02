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
use crate::model::shape::{CommonObjAttr, SizeCriterion, TextWrap, VertAlign, VertRelTo};
use crate::model::table::Cell;
use crate::renderer::composer::{
    control_slot_line_index, inline_control_occupied_size_hwp, rebreak_vertical_line_segs,
    reflow_line_segs, ComposedParagraph, ParagraphBox,
};
use crate::renderer::hwpunit_to_px;
use crate::renderer::style_resolver::ResolvedStyleSet;

/// 한컴 12.30이 낮은 세로쓰기 칸에서 열을 나누는 최소 길이(HWPUNIT).
pub(crate) const MIN_COLUMN_LENGTH: i32 = 1440;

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
        let Some((width, height)) = inline_control_occupied_size_hwp(control, styles, dpi) else {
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

/// 세로쓰기 칸의 글이 차지하는 높이(px). 저장 줄의 `segment_width`가 열 길이다.
///
/// 한컴 12.30은 열 길이로 행을 늘리지 않는다. 우리가 낸 열과 최소 열 길이(1440)로 나눈 저장 열은
/// 칸보다 길어도 행 높이의 근거가 아니다. 행은 첫 문단 첫 줄의 글자 크기까지만 는다. 기본 높이(282) 행은
/// 10pt 글이면 1282, 20pt면 2282이고 둘째 줄부터는 글자가 커도 늘지 않는다. 첫 줄에 글자처럼 둔 개체가
/// 있으면 줄이 개체만큼 두꺼워도 행은 그대로다(vertical_cell_pictures/hancom.hwpx).
pub(crate) fn cell_text_height(cell: &Cell, padding_px: f64, dpi: f64) -> f64 {
    let declared = i32::try_from(cell.height)
        .ok()
        .filter(|&height| height > 0)
        .map(|height| (hwpunit_to_px(height, dpi) - padding_px).max(0.0));
    let tallest = cell
        .paragraphs
        .iter()
        .flat_map(|para| {
            let ours =
                para.cell_lines_edited || crate::renderer::para_has_no_stored_line_segs(para);
            para.line_segs.iter().map(move |line| (ours, line))
        })
        .map(|(ours, line)| {
            let length = hwpunit_to_px(line.segment_width, dpi);
            match declared {
                Some(room) if ours || line.segment_width <= MIN_COLUMN_LENGTH => length.min(room),
                _ => length,
            }
        })
        .fold(0.0, f64::max);
    let first_line = cell
        .paragraphs
        .first()
        .filter(|para| !has_objects(para))
        .and_then(|para| para.line_segs.first())
        .map_or(0.0, |line| hwpunit_to_px(line.line_height, dpi));
    let tallest = if tallest > 0.0 {
        tallest
    } else {
        hwpunit_to_px(400, dpi)
    };
    tallest.max(first_line)
}

/// 세로쓰기 칸·글상자에서 글자처럼 둔 표·그림이 들었거나 한컴이 저장한 줄이 없는 문단을 `extent_px` 열
/// 길이의 대역 문단으로 짠다. 둘 다 아니면 `None`.
/// ponytail: 저장 줄을 쓰지 않고 늘 다시 나눈다. 표 칸 편집은 칸 너비로 줄을 나눠 두고 예전 파일의 줄은
/// 그림 자리를 빼놓았기 때문이다. 한컴이 저장한 열 경계까지 지키려면 줄 폭으로 그 줄을 가려 쓴다.
pub(crate) fn project(
    para: &Paragraph,
    styles: &ResolvedStyleSet,
    extent_px: f64,
    direction: u8,
    dpi: f64,
) -> Option<Paragraph> {
    (has_objects(para)
        || (!para.text.is_empty()
            && !para.layout_float_band
            && !para.layout_object_projection
            && crate::renderer::para_has_no_stored_line_segs(para)))
    .then(|| rebreak(para, styles, extent_px, direction, dpi))
}

fn rebreak(
    para: &Paragraph,
    styles: &ResolvedStyleSet,
    extent_px: f64,
    direction: u8,
    dpi: f64,
) -> Paragraph {
    let mut para = para.clone();
    stand_in(&mut para, styles, dpi);
    let style = styles.para_styles.get(para.para_shape_id as usize);
    let column = ParagraphBox::content_for_style(extent_px, style, dpi);
    let extent_px = column.width_px(dpi);
    reflow_line_segs(&mut para, column, styles, dpi);
    rebreak_vertical_line_segs(&mut para, styles, extent_px, direction, dpi);
    para
}

/// 떠 있는 그림의 자리: 블록 오른쪽 끝에서 닻이 든 열까지(`column`), 거기 선 그림의 왼쪽 끝까지(`end`) px.
pub(crate) struct FloatAnchor {
    pub control: usize,
    pub column: f64,
    /// 글과 한 덩어리로 정렬되는 그림만 있고 나머지는 0이다. 끌어 옮긴 거리만큼 움직이도록 저장 위치는 빼고 잰다.
    pub end: f64,
}

/// 문단에 떠 있는 그림들의 자리. `starts`는 블록 오른쪽 끝에서 잰 열마다의 시작이다. 한컴 12.30은 그림을
/// 피하기 전에 나눈 열에서 닻이 든 열을 고르므로 저장된 줄 대신 다시 나눈 줄에서 찾는다.
pub(crate) fn float_anchors(
    para: &Paragraph,
    starts: &[f64],
    styles: &ResolvedStyleSet,
    extent_px: f64,
    direction: u8,
    dpi: f64,
) -> Vec<FloatAnchor> {
    let mut broken = None;
    let mut anchors = Vec::new();
    for (control, object) in para.controls.iter().enumerate() {
        let Control::Picture(picture) = object else {
            continue;
        };
        if picture.common.treat_as_char {
            continue;
        }
        let broken = broken.get_or_insert_with(|| rebreak(para, styles, extent_px, direction, dpi));
        let line = control_slot_line_index(broken, control).unwrap_or(0);
        let column = starts.get(line).or(starts.last()).copied().unwrap_or(0.0);
        let common = &picture.common;
        let end = if is_wrapped_picture(object)
            && common.vert_rel_to == VertRelTo::Para
            && common.vert_align == VertAlign::Top
        {
            column + hwpunit_to_px(common.width as i32, dpi)
        } else {
            0.0
        };
        anchors.push(FloatAnchor {
            control,
            column,
            end,
        });
    }
    anchors
}

/// 글이 피해 가는 떠 있는 그림인가.
fn is_wrapped_picture(control: &Control) -> bool {
    matches!(control, Control::Picture(picture) if !picture.common.treat_as_char
        && !matches!(picture.common.text_wrap, TextWrap::BehindText | TextWrap::InFrontOfText))
}

/// 글이 피해 가는 떠 있는 그림이 있는가.
pub(crate) fn has_wrapped_picture(paragraphs: &[Paragraph]) -> bool {
    paragraphs
        .iter()
        .flat_map(|p| &p.controls)
        .any(is_wrapped_picture)
}

/// 한컴이 그림 위아래로 나눠 저장한 한 열의 뒤쪽 줄인가.
pub(crate) fn shares_column(para: &Paragraph, composed: &ComposedParagraph, line: usize) -> bool {
    line > 0
        && composed.lines.len() == para.line_segs.len()
        && para.line_segs[line].vertical_pos == para.line_segs[line - 1].vertical_pos
        && para.line_segs[line].column_start > para.line_segs[line - 1].column_start
}

/// 한컴이 떠 있는 그림을 피해 저장한 `line`번 열: (앞 열과 벌린 폭, 열 머리에서 비운 길이) px.
/// `used`는 이 열 앞까지 쓴 폭, `length`는 열에 든 글의 길이, `area`는 안쪽 (폭, 높이)다. 칸을 넘기는 값은 버린다.
/// ponytail: 저장 줄이 없거나 다시 나눈 글은 그림을 피하지 않는다. 피하려면 열 나누기가 그림 띠를 알아야 한다.
pub(crate) fn stored_detour(
    para: &Paragraph,
    composed: &ComposedParagraph,
    line: usize,
    used: f64,
    length: f64,
    area: (f64, f64),
    dpi: f64,
) -> (f64, f64) {
    let Some(seg) = para.line_segs.get(line) else {
        return (0.0, 0.0);
    };
    if composed.lines.len() != para.line_segs.len() {
        return (0.0, 0.0);
    }
    let within = |value: i32, size: f64, limit: f64| {
        let value = hwpunit_to_px(value, dpi);
        if value + size <= limit + 0.5 {
            value
        } else {
            0.0
        }
    };
    let top = within(
        seg.vertical_pos,
        hwpunit_to_px(seg.line_height, dpi),
        area.0,
    );
    (
        (top - used).max(0.0),
        within(seg.column_start, length, area.1).max(0.0),
    )
}

/// `line`번 열에 글자처럼 놓인 표·그림: (캐럿 자리, 컨트롤 번호, 열을 나아가는 길이 px).
/// `host`는 원래 개체를 든 문단, `para`는 줄을 나눈 문단(대역 문단이나 저장 줄 그대로)이다.
pub(crate) fn objects_in_line(
    host: &Paragraph,
    para: &Paragraph,
    composed: &ComposedParagraph,
    line: usize,
    styles: &ResolvedStyleSet,
    dpi: f64,
) -> Vec<(usize, usize, f64)> {
    let carets = host.logical_control_positions();
    composed
        .tac_controls
        .iter()
        .filter_map(|&(_, _, index)| {
            let control = host
                .controls
                .get(index)
                .filter(|c| common_of(c).is_some())?;
            let (_, height) = inline_control_occupied_size_hwp(control, styles, dpi)?;
            (control_slot_line_index(para, index).unwrap_or(0) == line)
                .then(|| (carets[index], index, hwpunit_to_px(height, dpi)))
        })
        .collect()
}
