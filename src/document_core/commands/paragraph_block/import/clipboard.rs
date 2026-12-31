//! 문서 사이 붙이기: 내부 클립보드 조각을 작은 문서로 내보내고, 다른 문서(다른 엔진 인스턴스)가 그 조각을 제
//! 글자·문단 모양·그림 번호로 옮겨 제 내부 클립보드로 들인다. 들인 뒤에는 같은 문서에서 복사한 조각과 똑같이
//! 본문·칸·글상자·머리말·주석에 붙는다.
use crate::{
    document_core::{commands::clipboard::opens_column_zone, ClipboardData, DocumentCore},
    error::HwpError,
    model::{
        document::Document,
        paragraph::{ColumnBreakType, Paragraph},
    },
    parser::FileFormat,
};

impl DocumentCore {
    /// 내부 클립보드의 조각과 그 조각이 쓰는 자원만 담은 HWP·HWPX. 쓰는 그림이 원본에 없으면 거절한다.
    pub fn export_clipboard_native(&self) -> Result<Vec<u8>, HwpError> {
        self.check_bin_data(usize::MAX);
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
        // HWPX에만 있는 값(차트 파트·누름틀 설정)은 HWP로 적으면 사라지므로 원본 형식으로 건넨다.
        let hwpx = matches!(self.source_format, FileFormat::Hwpx);
        if hwpx {
            fragment.source_format = FileFormat::Hwpx;
        }
        let paragraphs = fragment.import_detached_paragraphs(
            resources(&self.document),
            outline,
            without_section_breaks(&clipboard.paragraphs),
            None,
        )?;
        fragment.document.sections[0].paragraphs.extend(paragraphs);
        fragment.document.sections[0].raw_stream = None;
        if hwpx {
            fragment.export_hwpx_native()
        } else {
            fragment.export_hwp_native()
        }
    }

    /// [`Self::export_clipboard_native`]로 만든 조각을 이 문서의 내부 클립보드로 들인다. 쓰는 자원만 이 문서에
    /// 더하고 본문은 바꾸지 않는다.
    pub fn import_clipboard_native(&mut self, source: &Document) -> Result<(), HwpError> {
        self.import_clipboard_with_styles_native(source, None)
    }

    /// [`Self::import_clipboard_native`]에 문서 끼워 넣기의 스타일 선택을 더한다.
    ///
    /// `styles`는 문서 끼워 넣기의 스타일 선택(`{"keepChar","keepPara","copy","initialStyleCount"}`)이다. 주면 문단
    /// 블록 가져오기처럼 이 문서의 앞 `initialStyleCount`개 스타일과 이름이 같은 스타일을 그 스타일로 잇고, 고르지
    /// 않은 글자·문단 모양은 이 문서 스타일의 모양으로 바꾼다. 없으면 붙이기처럼 모양이 다른 스타일을 새로 들인다.
    pub fn import_clipboard_with_styles_native(
        &mut self,
        source: &Document,
        styles: Option<&str>,
    ) -> Result<(), HwpError> {
        let styles = styles
            .map(serde_json::from_str::<super::InsertStyles>)
            .transpose()
            .map_err(|e| HwpError::InvalidFile(format!("스타일 선택: {e}")))?;
        let section = source
            .sections
            .first()
            .filter(|section| section.paragraphs.len() > 1)
            .ok_or_else(|| HwpError::InvalidFile("붙일 조각이 없습니다".into()))?;
        let paragraphs = self.import_detached_paragraphs(
            resources(source),
            section.section_def.outline_numbering_id,
            without_section_breaks(&section.paragraphs[1..]),
            styles,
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
            from_other_document: true,
            moves_history: false,
        });
        Ok(())
    }
}

/// `source`의 공유 자원만 지닌 문서.
fn resources(source: &Document) -> Document {
    Document {
        doc_info: source.doc_info.clone(),
        bin_data_content: source.bin_data_content.clone(),
        ..Default::default()
    }
}

/// 구역 정의와 첫 문단의 단 정의는 복사할 때 이미 빠졌으므로 그 정의가 만든 나누기도 옮기지 않는다. 단 정의를
/// 지니고 온 문단(다단 설정 나누기)은 그 다단 나누기를 둔다.
fn without_section_breaks(paragraphs: &[Paragraph]) -> Vec<Paragraph> {
    let mut paragraphs = paragraphs.to_vec();
    for paragraph in &mut paragraphs {
        if opens_column_zone(paragraph) {
            paragraph.raw_break_type &= !1;
            if paragraph.column_type == ColumnBreakType::Section {
                paragraph.column_type = ColumnBreakType::MultiColumn;
            }
            continue;
        }
        if matches!(
            paragraph.column_type,
            ColumnBreakType::Section | ColumnBreakType::MultiColumn
        ) {
            paragraph.column_type = ColumnBreakType::None;
        }
        paragraph.raw_break_type &= !3;
    }
    paragraphs
}
