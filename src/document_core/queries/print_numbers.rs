//! 연결 인쇄에 쓰는 문서 사본의 시작 번호와 다음 문서에 넘길 번호.

use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::control::{AutoNumberType, Control};
use crate::model::footnote::FootnoteNumbering;
use crate::model::paragraph::Paragraph;

// 각주가 실제로 받은 번호를 읽어 쪽마다 다시 매긴 번호도 반영한다.
// 마지막 각주 뒤에 새 번호 지정만 있으면 그 번호를 다음 문서가 쓴다.
fn last_counter(paragraphs: &[Paragraph]) -> Option<u16> {
    paragraphs
        .iter()
        .rev()
        .flat_map(|p| p.controls.iter().rev())
        .find_map(|control| match control {
            Control::Footnote(note) => Some(note.number),
            Control::NewNumber(n) if n.number_type == AutoNumberType::Footnote => {
                Some(n.number.saturating_sub(1))
            }
            Control::Table(table) => table
                .cells
                .iter()
                .rev()
                .find_map(|cell| last_counter(&cell.paragraphs)),
            Control::Shape(shape) => last_counter(&shape.drawing()?.text_box.as_ref()?.paragraphs),
            _ => None,
        })
}

impl DocumentCore {
    /// 각주가 없는 연결 문서도 앞에서 받은 번호를 다음 문서에 그대로 넘긴다.
    pub fn next_print_footnote(&self) -> Result<u16, HwpError> {
        for section in self.document.sections.iter().rev() {
            if let Some(number) = last_counter(&section.paragraphs) {
                return number
                    .checked_add(1)
                    .ok_or_else(|| HwpError::RenderError("각주 번호가 65535를 넘습니다".into()));
            }
            let shape = &section.section_def.footnote_shape;
            if shape.numbering != FootnoteNumbering::Continue {
                return Ok(shape.start_number.max(1));
            }
        }
        Ok(self.document.doc_properties.footnote_start_num.max(1))
    }

    /// 출력 사본의 첫 구역만 앞 문서에 잇는다. 본문의 새 번호 지정과 이후 구역 설정은 그대로 둔다.
    pub fn continue_print_numbers(
        &mut self,
        page: Option<u32>,
        footnote: Option<u16>,
    ) -> Result<(), HwpError> {
        if page.is_none() && footnote.is_none() {
            return Ok(());
        }
        if page.is_some_and(|n| !(1..=u32::from(u16::MAX)).contains(&n)) || footnote == Some(0) {
            return Err(HwpError::RenderError(
                "시작 번호는 1부터 65535까지 지정할 수 있습니다".into(),
            ));
        }
        let first = self
            .document
            .sections
            .first_mut()
            .ok_or_else(|| HwpError::RenderError("연결할 문서에 구역이 없습니다".into()))?;
        if let Some(page) = page {
            first.section_def.page_num = page as u16;
            self.document.doc_properties.page_start_num = page as u16;
        }
        if let Some(number) = footnote {
            first.section_def.footnote_shape.start_number = number;
            self.document.doc_properties.footnote_start_num = number;
        }
        first.raw_stream = None;
        self.sync_section_def_controls_from_section(0);
        if footnote.is_some() {
            self.number_notes_by_section(AutoNumberType::Footnote, None);
        }
        // 쪽 번호의 홀짝에 따라 뒤 구역의 맞쪽 배치와 바탕쪽도 달라질 수 있다.
        self.mark_all_sections_dirty();
        self.paginate();
        if let Some(number) = footnote {
            for index in 0..self.document.sections.len() {
                if self.document.sections[index]
                    .section_def
                    .footnote_shape
                    .numbering
                    == FootnoteNumbering::RestartPage
                {
                    self.renumber_page_footnotes(index, if index == 0 { number } else { 1 });
                }
            }
        }
        self.invalidate_page_tree_cache();
        Ok(())
    }
}
