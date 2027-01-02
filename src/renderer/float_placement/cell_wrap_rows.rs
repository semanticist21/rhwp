//! 칸 글이 어울림 그림·도형을 피해 놓인 줄의 배치 프레임.
//!
//! 밴드 소유자가 낸 줄과 한컴이 저장한 줄은 개체를 피한 자리를 이미 담고 있다. 측정·세로 정렬·그리기가
//! 줄을 다시 쌓으면 그 자리를 잃으므로 같은 프레임을 읽는다.
use super::{
    hwpunit_to_px, signed_hwpunit, Control, Paragraph, ReflowPictureCellFrame, TextWrap, VertAlign,
    VertRelTo,
};

/// 개체의 원시 자리 `slot` 이 걸린 줄. 한컴은 글을 개체 옆으로 좁히기 전 줄로 자리를 정한다. 좁힌 탓에
/// 아랫줄로 밀린 앵커는 같은 개체가 깎은 첫 줄로 되돌린다.
fn anchor_row(para: &Paragraph, slot: u32, paragraph_box: &std::ops::Range<i32>) -> usize {
    let carved = |row: &crate::model::paragraph::LineSeg| {
        crate::renderer::composer::row_is_carved_from_box(
            row.column_start,
            row.segment_width,
            paragraph_box,
        )
    };
    let mut row = para
        .line_segs
        .iter()
        .rposition(|row| row.text_start <= slot)
        .unwrap_or(0);
    while row > 0 && carved(&para.line_segs[row]) && carved(&para.line_segs[row - 1]) {
        row -= 1;
    }
    row
}

pub(super) fn frame(
    paragraphs: &[Paragraph],
    inner_width: f64,
    styles: &crate::renderer::style_resolver::ResolvedStyleSet,
    dpi: f64,
) -> Option<ReflowPictureCellFrame> {
    let published = paragraphs.iter().any(|para| para.layout_float_band);
    let mut pushed = false;
    let mut shape_splits = false;
    let mut pictures = Vec::new();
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
        let mut split = false;
        for (control_index, control) in para.controls.iter().enumerate() {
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
            let splits = super::control_splits_area_text(para, control);
            // 겹치지 않게 서로 미는 자리차지 그림 여럿은 개체 쌓기가 자리를 정한다.
            if (common.text_wrap == TextWrap::TopAndBottom && (!splits || split))
                || common.vert_rel_to != VertRelTo::Para
                || common.vert_align != VertAlign::Top
            {
                return None;
            }
            hosts = true;
            split |= splits;
            shape_splits |= splits && matches!(control, Control::Shape(_));
            let anchor_row = anchor_row(
                para,
                *para.control_utf16_positions().get(control_index)?,
                &crate::renderer::composer::ParagraphBox::body_for_style(inner_width, style, dpi)
                    .effective(),
            );
            let anchor_top = match anchor_row.checked_sub(1) {
                Some(previous) => {
                    let row = &para.line_segs[previous];
                    row.vertical_pos
                        .checked_add(row.line_height)?
                        .checked_add(row.line_spacing)?
                }
                None => flow_end,
            };
            if anchor_row > 0 || splits {
                pictures.push((
                    para_index,
                    control_index,
                    super::LayoutRect {
                        x: 0.0,
                        y: hwpunit_to_px(anchor_top, dpi),
                        width: 0.0,
                        height: 0.0,
                    },
                ));
            }
            let bottom = anchor_top
                .checked_add(signed_hwpunit(common.vertical_offset).max(0))?
                .checked_add(match control {
                    Control::Shape(shape) if splits => super::shape_band_height_hu(shape),
                    _ => signed_hwpunit(common.height),
                })?
                .checked_add(i32::from(common.margin.top) + i32::from(common.margin.bottom))?;
            bottoms.push(bottom);
            // 캡션은 글을 밀지 않지만 칸 내용에는 든다. 그림은 아래 캡션만(`caption_extra`와 같은 규칙), 도형은
            // 위 캡션만큼도 내려가므로 위·아래 캡션을 모두 센다. 줄을 미는 도형의 바닥에는 이미 들어 있다.
            let bottom = match control {
                Control::Picture(picture)
                    if picture.caption.as_ref().is_some_and(|caption| {
                        caption.direction == crate::model::shape::CaptionDirection::Bottom
                    }) =>
                {
                    crate::renderer::composer::captioned_shape_height_px(
                        f64::from(bottom),
                        &picture.caption,
                        crate::renderer::HWPUNIT_PER_INCH,
                    )
                    .round() as i32
                }
                Control::Shape(shape) if !splits => bottom.checked_add(
                    crate::renderer::composer::with_vertical_caption_hu(shape, 0),
                )?,
                _ => bottom,
            };
            content_end = content_end.max(bottom);
            if splits {
                continue;
            }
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
        // 그림이 다음 문단을 민 것이라 저장 줄 자리로 쌓는다(한컴 12.30 저장본: 칸 폭 어울림 그림).
        let blocked = hosts && last.segment_width == 0;
        pushed |= blocked && para_index + 1 < paragraphs.len();
        flow_end = if blocked {
            *bottoms.last()?
        } else {
            last.vertical_pos
                .checked_add(last.line_height)?
                .checked_add(last.line_spacing)?
        }
        .checked_add(after)?;
    }
    // 저장한 줄이 자리차지 도형 아래로 내려가 있지 않으면 줄 높이를 따로 더하는 기존 개체 쌓기가 자리를 정한다.
    if shape_splits && !published && !pushed {
        return None;
    }
    (published || pushed || !pictures.is_empty()).then(|| ReflowPictureCellFrame {
        pictures,
        content_height: hwpunit_to_px(content_end, dpi),
        text_paragraph_offsets: Some(origins),
        rows_are_placed: true,
        stacked: false,
        host_text: false,
    })
}

/// 행 높이를 규칙으로 정한 표에서 개체가 겹쳐 쌓인 칸의 배치 프레임. 개체와 줄을 행 높이를 정한 자리에 둔다.
pub(super) fn stacked_frame(
    table: &crate::model::table::Table,
    cell: &crate::model::table::Cell,
    styles: &crate::renderer::style_resolver::ResolvedStyleSet,
    dpi: f64,
) -> Option<ReflowPictureCellFrame> {
    let stacked = crate::document_core::table_height::stacked_cell(table, cell)?;
    let px = |hu: i64| hu as f64 * dpi / crate::renderer::HWPUNIT_PER_INCH;
    let pictures = (stacked.tops.iter())
        .map(|&(para, control, top)| {
            let rect = super::LayoutRect {
                x: 0.0,
                y: px(top),
                width: 0.0,
                height: 0.0,
            };
            (para, control, rect)
        })
        .collect();
    let origins = (cell.paragraphs.iter().enumerate())
        .map(|(index, para)| {
            let style = styles.para_styles.get(para.para_shape_id as usize);
            let before = crate::renderer::cell_paragraph_spacing_before(
                para,
                index,
                style.map_or(0.0, |style| style.spacing_before),
            );
            let first = para.line_segs.first()?;
            Some(hwpunit_to_px(first.vertical_pos, dpi) - before)
        })
        .collect::<Option<Vec<f64>>>()?;
    Some(ReflowPictureCellFrame {
        pictures,
        content_height: px(stacked.bottom),
        text_paragraph_offsets: Some(origins),
        rows_are_placed: true,
        stacked: true,
        host_text: false,
    })
}
