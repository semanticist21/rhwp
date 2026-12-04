//! 칸 글이 어울림 그림·도형을 피해 놓인 줄의 배치 프레임.
//!
//! 밴드 소유자가 낸 줄과 한컴이 저장한 줄은 개체를 피한 자리를 이미 담고 있다. 측정·세로 정렬·그리기가
//! 줄을 다시 쌓으면 그 자리를 잃으므로 같은 프레임을 읽는다.
use super::{
    hwpunit_to_px, signed_hwpunit, Control, Paragraph, ReflowPictureCellFrame, TextWrap, VertAlign,
    VertRelTo,
};

pub(super) fn frame(
    paragraphs: &[Paragraph],
    inner_width: f64,
    styles: &crate::renderer::style_resolver::ResolvedStyleSet,
    dpi: f64,
) -> Option<ReflowPictureCellFrame> {
    let published = paragraphs.iter().any(|para| para.layout_float_band);
    let mut pushed = false;
    let mut origins = Vec::with_capacity(paragraphs.len());
    // 앞 문단 아래 간격까지의 끝, 마지막 줄 위치, 내용 끝(HWPUNIT).
    let (mut flow_end, mut previous, mut content_end) = (0i32, 0i32, 0i32);
    // 아직 확인하지 않은 그림 바닥. 이 자리에서 시작하는 줄이 있으면 그림이 글을 민 것이다.
    let mut bottoms: Vec<i32> = Vec::new();
    // 개체 옆에 남은 폭.
    let mut beside = -1;
    for (para_index, para) in paragraphs.iter().enumerate() {
        if para.line_segs.is_empty()
            || (!published
                && (para.stored_text_partition_is_dirty()
                    || para.cell_format_vpos_dirty
                    || crate::renderer::para_has_no_stored_line_segs(para)))
        {
            return None;
        }
        let style = styles.para_styles.get(para.para_shape_id as usize);
        let before = style.map_or(0, |style| {
            crate::renderer::px_to_hwpunit(style.spacing_before, dpi)
        });
        let after = style.map_or(0, |style| {
            crate::renderer::px_to_hwpunit(style.spacing_after, dpi)
        });
        let mut hosts = false;
        for control in &para.controls {
            let common = match control {
                Control::Picture(picture) => &picture.common,
                Control::Shape(shape) => shape.common(),
                Control::Table(table) if !table.common.treat_as_char => return None,
                _ => continue,
            };
            if common.treat_as_char
                || super::leaves_cell_frame(common)
                || matches!(
                    common.text_wrap,
                    TextWrap::BehindText | TextWrap::InFrontOfText
                )
            {
                continue;
            }
            if common.text_wrap == TextWrap::TopAndBottom
                || common.vert_rel_to != VertRelTo::Para
                || common.vert_align != VertAlign::Top
            {
                return None;
            }
            hosts = true;
            let bottom = flow_end
                .checked_add(signed_hwpunit(common.vertical_offset).max(0))?
                .checked_add(signed_hwpunit(common.height))?
                .checked_add(i32::from(common.margin.top) + i32::from(common.margin.bottom))?;
            bottoms.push(bottom);
            content_end = content_end.max(bottom);
            beside = beside.max(
                crate::renderer::px_to_hwpunit(inner_width, dpi)
                    .saturating_sub(signed_hwpunit(common.width))
                    .saturating_sub(i32::from(common.margin.left) + i32::from(common.margin.right)),
            );
        }
        // 개체 옆에 들어가는 인라인 표를 아래로 내린 저장 줄은 지금 폭의 줄이 아니다.
        let table_fits_beside = para.controls.iter().any(|control| {
            matches!(control, Control::Table(table) if table.common.treat_as_char
                && signed_hwpunit(table.common.width)
                    .saturating_add(i32::from(table.outer_margin_left))
                    .saturating_add(i32::from(table.outer_margin_right))
                    <= beside)
        });
        // 칸 끝의 글 없는 그림 문단은 그림 아래에 줄을 더하지 않는다.
        let bare_anchor = hosts
            && para_index + 1 == paragraphs.len()
            && para.text.trim().is_empty()
            && !para.controls.iter().any(Control::is_treat_as_char_object);
        let first = para.line_segs[0].vertical_pos;
        let top = first.saturating_sub(if origins.is_empty() { 0 } else { before });
        let top = if hosts { top.min(flow_end) } else { top };
        origins.push(hwpunit_to_px(top, dpi));
        for (index, line) in para.line_segs.iter().enumerate() {
            if line.vertical_pos < previous || line.line_height <= 0 {
                return None;
            }
            let natural = if index == 0 {
                flow_end + before
            } else {
                previous
            };
            let below_object = line.vertical_pos > natural + 2
                && bottoms
                    .iter()
                    .any(|bottom| (-2..=before + 2).contains(&(line.vertical_pos - bottom)));
            if below_object && table_fits_beside && !published {
                return None;
            }
            pushed |= below_object;
            previous = line.vertical_pos;
            if !bare_anchor {
                content_end = content_end.max(line.vertical_pos.checked_add(line.line_height)?);
            }
        }
        let last = para.line_segs.last()?;
        // 폭 없는 줄은 옆에 자리가 없는 그림 문단이다. 다음 문단은 그 그림 아래에서 시작한다.
        flow_end = if hosts && last.segment_width == 0 {
            *bottoms.last()?
        } else {
            last.vertical_pos
                .checked_add(last.line_height)?
                .checked_add(last.line_spacing)?
        }
        .checked_add(after)?;
    }
    (published || pushed).then(|| ReflowPictureCellFrame {
        pictures: Vec::new(),
        content_height: hwpunit_to_px(content_end, dpi),
        text_paragraph_offsets: Some(origins),
        rows_are_placed: true,
    })
}
