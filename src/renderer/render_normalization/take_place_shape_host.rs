//! 자리차지 도형(문단 띠 등)이 글을 민 저장 문단을 렌더 사본에서 rhwp가 낸 줄로 읽는다.
//!
//! 한/글이 저장한 첫 줄 vpos는 이미 도형이 민 자리다. 저장 줄을 그대로 흐르게 하면 조판과 배치가 도형
//! 높이를 다음 문단에 한 번 더 더한다. 우리가 낸 줄이 저장 줄과 같은 글자 분할·같은 자리일 때만 바꾸며
//! 원본 문서는 그대로 둔다.

use crate::model::control::Control;
use crate::model::paragraph::Paragraph;
use crate::renderer::{composer, float_placement, inline_flow, px_to_hwpunit};

/// 저장 좌표는 HWPUNIT 4 단위로 맞춰지기도 한다.
const TOLERANCE_HU: i32 = 4;

/// `index` 문단의 저장 줄이 자기 자리차지 도형을 비킨 자리면 같은 자리의 rhwp 줄을 가진 사본을 낸다.
pub(crate) fn project(
    paragraphs: &[Paragraph],
    index: usize,
    column_width: f64,
    styles: &crate::renderer::style_resolver::ResolvedStyleSet,
    dpi: f64,
) -> Option<Paragraph> {
    let source = &paragraphs[index];
    let mut shapes = source.controls.iter().filter(|control| {
        matches!(control, Control::Shape(_))
            && float_placement::control_splits_text(source, control)
    });
    let shape = shapes.next()?;
    if shapes.next().is_some()
        || crate::renderer::para_has_no_stored_line_segs(source)
        || source.stored_text_partition_is_dirty()
    {
        return None;
    }
    let mut host = source.clone();
    host.line_segs.clear();
    if !inline_flow::supports_square_float_host(&host) {
        return None;
    }
    let band = composer::layout_picture_band(
        std::slice::from_ref(&host),
        0,
        column_width,
        styles,
        dpi,
        (0.0, 0.0),
    )?;
    let (mut rows, spaces) = (
        band.line_segs.into_iter().next()?,
        band.space_metrics.into_iter().next()?,
    );
    let stored = &source.line_segs;
    let first = stored.first()?;
    let near = |a: i32, b: i32| (a - b).abs() <= TOLERANCE_HU;
    if rows.len() != stored.len()
        || !rows.iter().zip(stored).all(|(row, line)| {
            row.text_start == line.text_start
                && row.line_height == line.line_height
                && near(row.vertical_pos, line.vertical_pos - first.vertical_pos)
        })
    {
        return None;
    }
    let spacing = |para: &Paragraph| {
        styles
            .para_styles
            .get(para.para_shape_id as usize)
            .map_or((0, 0), |style| {
                (
                    px_to_hwpunit(style.spacing_before, dpi),
                    px_to_hwpunit(style.spacing_after, dpi),
                )
            })
    };
    let (before, _) = spacing(source);
    let band = float_placement::topbottom_text_exclusion(shape, 0..0, 0)?.vertical;
    // 글보다 아래로 옮긴 도형은 글을 밀지 않았고, 저장 사다리도 그 높이를 세지 않는다.
    let last = rows.last()?;
    if band.start >= before + last.vertical_pos + last.line_height {
        return None;
    }
    // 도형이 첫 줄에 걸렸으면 첫 줄은 위 간격과 도형 아래끝 가운데 아래쪽에서 시작한다.
    let anchored_first = float_placement::stored_picture_anchor_delta(
        &host,
        source
            .controls
            .iter()
            .position(|control| std::ptr::eq(control, shape))?,
        column_width,
        styles,
        dpi,
    )? <= 0.0;
    let top = if anchored_first && band.start < before + first.line_height {
        before.max(band.end)
    } else {
        before
    };
    let origin = index
        .checked_sub(1)
        .and_then(|previous| {
            let previous = &paragraphs[previous];
            let last = previous.line_segs.last()?;
            (last.vertical_pos < first.vertical_pos).then(|| {
                last.vertical_pos + last.line_height + last.line_spacing + spacing(previous).1
            })
        })
        .unwrap_or(0);
    if !near(first.vertical_pos, origin + top) {
        return None;
    }
    for row in &mut rows {
        row.vertical_pos += origin + before;
    }
    host.publish_float_band_rows(rows, spaces);
    Some(host)
}
