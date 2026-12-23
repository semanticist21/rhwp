//! 글자처럼 취급한 개체의 캡션 글이 바뀐 뒤 그 개체가 놓인 본문 줄.
//!
//! 한컴은 글자처럼 취급한 그림·도형·수식·표의 캡션까지 그 줄의 높이로 친다. 캡션 글이 여러 줄로 늘거나
//! 줄면 줄 높이와 뒤 문단 자리도 따라 바뀌어야 한다.

use crate::document_core::DocumentCore;
use crate::model::control::Control;

impl DocumentCore {
    /// 캡션 문단을 다시 짠 뒤 부른다. 줄 높이가 달라질 때만 본문 줄을 새로 쓰고, 같으면 저장된 줄을 둔다.
    pub(super) fn refit_inline_caption_host_line(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
        cell_idx: usize,
    ) {
        let Some(host) = self.document.sections[section_idx]
            .paragraphs
            .get(parent_para_idx)
        else {
            return;
        };
        let caption_cell = cell_idx == crate::document_core::TABLE_CAPTION_CELL_SENTINEL;
        let inline_captioned = match host.controls.get(control_idx) {
            Some(Control::Picture(picture)) => picture.common.treat_as_char,
            Some(Control::Equation(equation)) => equation.common.treat_as_char,
            // 도형의 다른 셀 번호는 글상자 글이다.
            Some(Control::Shape(shape)) => caption_cell && shape.common().treat_as_char,
            // 표의 다른 셀 번호는 칸 글이다.
            Some(Control::Table(table)) => caption_cell && table.common.treat_as_char,
            _ => false,
        };
        if !inline_captioned {
            return;
        }
        let stored = host.line_segs.clone();
        let stored_end = crate::renderer::composer::paragraph_flow_end(host);
        self.reflow_paragraph(section_idx, parent_para_idx);
        let host = &mut self.document.sections[section_idx].paragraphs[parent_para_idx];
        let heights = |segs: &[crate::model::paragraph::LineSeg]| {
            segs.iter()
                .map(|seg| (seg.line_height, seg.baseline_distance))
                .collect::<Vec<_>>()
        };
        if heights(&host.line_segs) == heights(&stored) {
            host.line_segs = stored;
            return;
        }
        let hwp3_layout = self.document.layout_profile().hwp3_layout();
        crate::renderer::composer::recalculate_section_vpos(
            &mut self.document.sections[section_idx].paragraphs,
            parent_para_idx,
            None,
            stored_end,
            &self.styles,
            self.dpi,
            hwp3_layout,
        );
        // 화면이 새 줄 높이로 개체와 뒤 문단을 놓도록 문단 구성을 다시 만든다.
        self.recompose_paragraph(section_idx, parent_para_idx);
    }
}
