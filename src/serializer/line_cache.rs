//! 외부 소비자에게 전달할 문단 줄 캐시의 유효성.

use crate::model::paragraph::{tab_ext_is_placeholder, LineSeg, Paragraph};

/// 원본 저장 위치의 스냅샷은 현재 줄 수와 대응할 때만 유효하다.
pub(super) fn source_vertical_positions(para: &Paragraph) -> Option<&[i32]> {
    para.source_line_seg_vertical_pos
        .as_deref()
        .filter(|positions| positions.len() == para.line_segs.len())
}

/// 본문에 원본 쪽·단 좌표가 있으면, 편집기가 다시 만든 줄은 그 좌표계를 보증할 수 없다.
/// HWPX의 선택적 줄 캐시를 생략하면 소비자가 자기 조판 결과로 경계를 정한다.
pub(super) fn body_uses_source_line_frames(paragraphs: &[Paragraph]) -> bool {
    paragraphs
        .iter()
        .any(|para| para.source_line_seg_vertical_pos.is_some() || para.rebuilt_source_line_frame)
}

/// 편집/재조판 결과의 미계산 탭은 소비자가 다시 계산하도록 캐시를 생략한다.
/// 원본에서 읽은 정상 줄 분할은 미계산 탭 하나만으로 폐기하지 않는다.
/// `layout_space_metrics`는 줄 구성 결과와 함께 게시되는 재조판 출처이며,
/// 원본 저장 행에는 없다. dirty 행과 실제 재생성 행의 계약을 구분한다.
pub(super) fn can_serialize_line_partition(para: &Paragraph) -> bool {
    if para.stored_text_partition_is_dirty() {
        return false;
    }
    if para.source_terminal_inline_shape_line.is_some() || para.layout_space_metrics.is_empty() {
        return true;
    }
    !para
        .text
        .chars()
        .filter(|&ch| ch == '\t')
        .enumerate()
        .any(|(index, _)| {
            para.tab_extended
                .get(index)
                .is_none_or(tab_ext_is_placeholder)
        })
}

/// 재구성된 축의 단독 표 줄은 문자 분할이 없고 원본 쪽 좌표도 아니다.
/// HWPX 소비자가 표의 물리 상자로 줄을 다시 구성하도록 해당 캐시만 생략한다.
pub(super) fn can_serialize_hwpx_line_partition(
    para: &Paragraph,
    body_uses_source_frames: bool,
) -> bool {
    can_serialize_line_partition(para)
        && !para.rebased_single_table_row()
        && (!body_uses_source_frames
            || para.source_terminal_inline_shape_line.is_some()
            || source_vertical_positions(para).is_some())
}

/// #10348: 새 칸의 첫 줄에서 물려받은 임시 표식은 실제 편집으로 만든 줄에만
/// 한해 저장 사본에서 걷는다. 원본 누락 줄과 빈 칸의 견본은 그대로 둔다.
pub(crate) fn publish_edited_cell_lines(para: &Paragraph) -> bool {
    para.created_table_cell
        && para.cell_lines_edited
        && !para.text.is_empty()
        && para.controls.is_empty()
        && !para.stored_text_partition_is_dirty()
        && para.layout_only_fill_lines == 0
        && para.source_terminal_inline_shape_line.is_none()
        && line_segs_are_all_synthetic(&para.line_segs)
        // 글머리표와 번호가 차지하는 폭은 한글에서 다시 계산한다(#5847).
        && !para.line_segs.iter().any(LineSeg::has_paragraph_head)
        && para
            .line_segs
            .iter()
            .all(|line| line.line_height > 0 && line.segment_width > 0)
}

/// [#5847] 문단의 저장 줄이 **모두** reflow 합성(bit 31)인가 — HWPX 저장은 이런 문단의
/// `linesegarray` 를 내지 않는다. `export-hwpx --verify` 의 기대 IR 도 이 판정을 쓴다(#8306).
pub(crate) fn line_segs_are_all_synthetic(line_segs: &[LineSeg]) -> bool {
    !line_segs.is_empty()
        && line_segs
            .iter()
            .all(|s| s.tag & LineSeg::TAG_IMPLEMENTATION_PROPERTY != 0)
}
