//! 문서 사이 붙이기: 내부 클립보드 조각을 작은 HWP로 내보내고, 다른 문서(다른 엔진 인스턴스)가 그 조각을 제
//! 글자·문단 모양·그림 번호로 옮겨 제 내부 클립보드로 들인다. 들인 뒤에는 같은 문서에서 복사한 조각과 똑같이
//! 본문·칸·글상자·머리말·주석에 붙는다.
use crate::{
    document_core::{ClipboardData, DocumentCore},
    error::HwpError,
    model::{
        document::{Document, Section},
        paragraph::{ColumnBreakType, Paragraph},
    },
};

impl DocumentCore {
    /// 내부 클립보드의 조각과 그 조각이 쓰는 자원만 담은 HWP. 옮길 수 없는 컨트롤이 있으면 거절한다.
    pub fn export_clipboard_native(&self) -> Result<Vec<u8>, HwpError> {
        let clipboard = self
            .clipboard
            .as_ref()
            .filter(|clipboard| !clipboard.paragraphs.is_empty())
            .ok_or_else(|| HwpError::refusal("복사한 내용이 없습니다"))?;
        // 개요 번호는 조각이 온 구역을 따르지만 클립보드는 구역을 적지 않는다. 첫 구역 정의를 쓴다.
        let outline = self
            .document
            .sections
            .first()
            .map_or(0, |section| section.section_def.outline_numbering_id);
        let mut fragment = DocumentCore::new_empty();
        fragment.create_blank_document_native()?;
        let paragraphs = fragment.import_detached_paragraphs(
            detached(&self.document, outline, clipboard.paragraphs.clone()),
            0,
            0,
        )?;
        fragment.document.sections[0].paragraphs.extend(paragraphs);
        fragment.document.sections[0].raw_stream = None;
        fragment.export_hwp_native()
    }

    /// [`Self::export_clipboard_native`]로 만든 조각을 이 문서의 내부 클립보드로 들인다. 쓰는 자원만 이 문서에
    /// 더하고 본문은 바꾸지 않는다.
    pub fn import_clipboard_native(&mut self, source: &Document) -> Result<(), HwpError> {
        let section = source
            .sections
            .first()
            .filter(|section| section.paragraphs.len() > 1)
            .ok_or_else(|| HwpError::refusal("붙일 조각이 없습니다"))?;
        let paragraphs = self.import_detached_paragraphs(
            detached(
                source,
                section.section_def.outline_numbering_id,
                section.paragraphs[1..].to_vec(),
            ),
            0,
            0,
        )?;
        let plain_text = paragraphs
            .iter()
            .map(|paragraph| paragraph.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        self.clipboard = Some(ClipboardData {
            paragraphs,
            plain_text,
            copied_table_text_reflowed: false,
        });
        Ok(())
    }
}

/// `source`의 자원과 문단 묶음만 지닌 문서. 본문 개체와 개체 번호가 겹치지 않게 다른 구역은 싣지 않는다.
fn detached(source: &Document, outline: u16, mut paragraphs: Vec<Paragraph>) -> Document {
    // 구역·단 정의는 복사할 때 이미 빠졌으므로 그 정의가 만든 나누기도 옮기지 않는다.
    for paragraph in &mut paragraphs {
        if matches!(
            paragraph.column_type,
            ColumnBreakType::Section | ColumnBreakType::MultiColumn
        ) {
            paragraph.column_type = ColumnBreakType::None;
        }
        paragraph.raw_break_type &= !3;
    }
    let mut section = Section {
        paragraphs,
        ..Default::default()
    };
    section.section_def.outline_numbering_id = outline;
    Document {
        doc_info: source.doc_info.clone(),
        bin_data_content: source.bin_data_content.clone(),
        sections: vec![section],
        ..Default::default()
    }
}
