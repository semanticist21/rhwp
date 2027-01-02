//! 문서 사이 붙이기: 내부 클립보드 조각을 작은 문서로 내보내고, 다른 문서(다른 엔진 인스턴스)가 그 조각을 제
//! 글자·문단 모양·그림 번호로 옮겨 제 내부 클립보드로 들인다. 들인 뒤에는 같은 문서에서 복사한 조각과 똑같이
//! 본문·칸·글상자·머리말·주석에 붙는다.
use super::validation::{detached_resources, Resource};
use crate::{
    document_core::{commands::clipboard::opens_column_zone, ClipboardData, DocumentCore},
    error::HwpError,
    model::{
        bin_data::{BinDataBytes, BinDataContent},
        document::Document,
        identity::walk::{walk_ref, RefNode},
        paragraph::{ColumnBreakType, Paragraph},
        shape::ShapeObject,
    },
    parser::FileFormat,
};
use std::sync::Arc;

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
            resources(clipboard.resources.as_deref().unwrap_or(&self.document)),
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
            resources: None,
        });
        Ok(())
    }

    /// 되돌리기가 문서를 `previous`에서 지금 문서로 바꾼 뒤에 부른다. 담아 둔 조각이 쓰는 모양이나 그림이 지금 문서의 같은
    /// 번호에 없으면 `previous`의 자원을 조각에 딸려 둔다. 지금 문서에 바로 더하면 되돌린 문서가 저장한 것과 달라진다.
    pub(in crate::document_core::commands) fn keep_clipboard_resources(
        &mut self,
        previous: Document,
    ) {
        let now = &self.document;
        let mut lost = Vec::new();
        let saved = self.saved_clipboards.iter_mut().map(|s| &mut s.clipboard);
        for clip in saved.chain([&mut self.clipboard]).flatten() {
            if clip.resources.is_none() && loses_resources(&previous, now, &clip.paragraphs) {
                lost.push(&mut clip.resources);
            }
        }
        let transposes = [
            &mut self.table_transpose_clipboard,
            &mut self.aside_table_transpose_clipboard,
        ];
        for copy in transposes.into_iter().flatten() {
            let mut cells = copy.data.cells.iter().flatten();
            if copy.resources.is_none()
                && cells.any(|paragraphs| loses_resources(&previous, now, paragraphs))
            {
                lost.push(&mut copy.resources);
            }
        }
        if lost.is_empty() {
            return;
        }
        let kept = Arc::new(Document {
            doc_info: previous.doc_info,
            bin_data_content: previous.bin_data_content,
            ..Default::default()
        });
        for resources in lost {
            *resources = Some(kept.clone());
        }
    }

    /// [`Self::keep_clipboard_resources`]가 딸려 둔 자원을 이 문서에 들이고 조각의 번호를 맞춘다. 없으면 그대로 돌려준다.
    pub(in crate::document_core::commands) fn bring_back_resources(
        &mut self,
        kept: Option<&Document>,
        paragraphs: Vec<Paragraph>,
    ) -> Result<Vec<Paragraph>, HwpError> {
        // 같은 문서라 구역의 개요 번호를 따르는 문단은 그대로 그 구역을 따른다.
        match kept {
            Some(kept) => self.import_detached_paragraphs(resources(kept), 0, paragraphs, None),
            None => Ok(paragraphs),
        }
    }
}

/// `paragraphs`가 `old`에서 쓰던 자원이 `new`의 같은 번호에 없거나 다른가.
fn loses_resources(old: &Document, new: &Document, paragraphs: &[Paragraph]) -> bool {
    fn differs<T: serde::Serialize>(old: &[T], new: &[T], index: usize) -> bool {
        let value = |list: &[T]| list.get(index).map(|v| serde_json::to_value(v).ok());
        value(old) != value(new)
    }
    // 그림은 순번이 먼저고 저장 번호가 다음이다(`find_bin_data_index`).
    let image = |doc: &Document, id: u16| {
        let content = &doc.bin_data_content;
        let slot = usize::from(id).checked_sub(1).and_then(|i| content.get(i));
        slot.or_else(|| content.iter().find(|c| c.id == id))
            .cloned()
    };
    let stored = |doc: &Document, id: u32| {
        let mut content = doc.bin_data_content.iter();
        content.find(|c| u32::from(c.id) == id).cloned()
    };
    let changed = |old: Option<BinDataContent>, new: Option<BinDataContent>| match (old, new) {
        (Some(old), Some(new)) => {
            (old.id, &old.extension) != (new.id, &new.extension)
                || match (&old.data, &new.data) {
                    (BinDataBytes::Loaded(a), BinDataBytes::Loaded(b)) => a != b,
                    (
                        BinDataBytes::Lazy { resolver, key },
                        BinDataBytes::Lazy {
                            resolver: other,
                            key: other_key,
                        },
                    ) => !Arc::ptr_eq(resolver, other) || key != other_key,
                    _ => true,
                }
        }
        (old, new) => old.is_some() != new.is_some(),
    };
    // 조각은 보통 문서에 있는 자원만 쓰므로, 읽지 못하는 번호가 있으면 들일 때처럼 잃은 것으로 본다.
    let Ok(used) = detached_resources(old, 0, paragraphs, usize::MAX) else {
        return true;
    };
    let (a, b) = (&old.doc_info, &new.doc_info);
    let listed = used.into_iter().any(|resource| match resource {
        Resource::Style(id) => differs(&a.styles, &b.styles, id.into()),
        Resource::Para(id) => differs(&a.para_shapes, &b.para_shapes, id.into()),
        Resource::Char(id) => differs(&a.char_shapes, &b.char_shapes, id as usize),
        Resource::Tab(id) => differs(&a.tab_defs, &b.tab_defs, id.into()),
        Resource::Border(id) => differs(&a.border_fills, &b.border_fills, usize::from(id) - 1),
        Resource::Number(id) => differs(&a.numberings, &b.numberings, usize::from(id) - 1),
        Resource::Bullet(id) => differs(&a.bullets, &b.bullets, usize::from(id) - 1),
        Resource::Font(language, id) => {
            match (a.font_faces.get(language), b.font_faces.get(language)) {
                (Some(a), Some(b)) => differs(a, b, id.into()),
                (a, b) => a.is_some() != b.is_some(),
            }
        }
        Resource::Image(id) | Resource::Storage(id) => changed(image(old, id), image(new, id)),
    });
    // 차트·OLE 저장소는 `detached_resources`가 세지 않는다(`import_ole_storage`가 따로 싣는다).
    let mut lost = listed;
    let _ = walk_ref(paragraphs, &crate::storage::Unbounded, |node| {
        if let RefNode::Shape(ShapeObject::Ole(ole)) = node {
            let parts =
                std::iter::successors(Some(&**ole), |ole| ole.chart_switch_fallback.as_deref());
            for id in parts.map(|ole| ole.bin_data_id) {
                lost |= changed(stored(old, id), stored(new, id));
            }
        }
        Ok(())
    });
    lost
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
