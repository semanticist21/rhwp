//! 세로쓰기 칸의 최종 높이 축에서 공통 글줄을 구성한다.

use super::{
    compose_paragraph_in_context, recompose_cell_lines_in_frame, ComposedParagraph, ParagraphBox,
};
use crate::model::paragraph::Paragraph;
use crate::model::provenance::StoredGeometryPolicy;
use crate::renderer::style_resolver::ResolvedStyleSet;

/// 유효한 저장 줄과 별도 개체 흐름이 발행한 줄을 그대로 보존한다. 저장 줄이 없는 문단은
/// `vertical_objects::project`가 먼저 세로 전진으로 짠다.
pub(crate) fn compose_vertical_cell_lines(
    source: &Paragraph,
    styles: &ResolvedStyleSet,
    inner_height: f64,
    dpi: f64,
    stored_policy: StoredGeometryPolicy,
) -> ComposedParagraph {
    let mut composed = compose_paragraph_in_context(source, styles);
    recompose_cell_lines_in_frame(
        &mut composed,
        source,
        ParagraphBox::content_width_px(inner_height, dpi),
        styles,
        dpi,
        stored_policy,
    );
    composed
}
