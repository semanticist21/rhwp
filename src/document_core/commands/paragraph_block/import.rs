//! Cross-document preflight and staged boundary insertion.
mod remap;
mod resources;
mod section_layout;
use super::{
    invalid, owned, validation, ParagraphBlockBudget, ParagraphBlockLimits,
    RepeatParagraphBlockRequest,
};
use super::{ParagraphBlockCopy, ParagraphBlockMapping, ParagraphBlockPathStep as Step};
use crate::model::{
    identity::{used_instance_ids, Allocator},
    paragraph::Paragraph,
};
use crate::{document_core::DocumentCore, error::HwpError, model::document::Document};
pub use resources::ImportResourceCounts;
use serde::{Deserialize, Serialize};
use std::ops::Range;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportParagraphBlockResult {
    pub target_section: usize,
    pub inserted: Range<usize>,
    pub copies: Vec<ParagraphBlockCopy>,
    pub resources: ImportResourceCounts,
}

struct PreparedImport {
    result: ImportParagraphBlockResult,
    resources: Option<resources::Resources>,
    paragraphs: Vec<Paragraph>,
}

/// Request ceilings, not file-format limits or an RSS guarantee.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportParagraphBlockLimits {
    #[serde(default)]
    pub block: ParagraphBlockLimits,
    pub max_resource_metadata_bytes: usize,
    pub max_binary_bytes: usize,
}

impl Default for ImportParagraphBlockLimits {
    fn default() -> Self {
        Self {
            block: ParagraphBlockLimits::default(),
            max_resource_metadata_bytes: 32 * 1024 * 1024,
            max_binary_bytes: 64 * 1024 * 1024,
        }
    }
}

impl ImportParagraphBlockLimits {
    fn validate(&self) -> Result<(), HwpError> {
        self.block.validate()?;
        let hard = Self::default();
        for (name, value, ceiling) in [
            (
                "maxResourceMetadataBytes",
                self.max_resource_metadata_bytes,
                hard.max_resource_metadata_bytes,
            ),
            (
                "maxBinaryBytes",
                self.max_binary_bytes,
                hard.max_binary_bytes,
            ),
        ] {
            if value == 0 || value > ceiling {
                return Err(invalid(format!("{name} must be in 1..={ceiling}")));
            }
        }
        Ok(())
    }
}

/// Source and target indices belong to different documents, before this request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImportParagraphBlockRequest {
    pub source_section: usize,
    pub source_start: usize,
    pub source_end: usize,
    pub target_section: usize,
    pub insert_before: usize,
    pub count: usize,
    #[serde(default)]
    pub limits: ImportParagraphBlockLimits,
}

/// Structural and reference preflight only. Resource byte loading, ID-space capacity,
/// staged remapping and save compatibility still have to pass before insertion.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportParagraphBlockPreview {
    pub target_section: usize,
    pub inserted: Range<usize>,
    pub added_paragraphs: usize,
    pub added_nodes: usize,
    pub structure_bytes: usize,
    pub mapping_bytes: usize,
    pub source_document_nodes: usize,
    pub target_document_nodes: usize,
    /// Always false for this structural query; not an executable import permit.
    pub resources_prepared: bool,
}

/// 끼워 넣는 파일에만 적용한다. 기존 대상 스타일의 정의는 바꾸지 않는다.
#[derive(Debug, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct InsertStyles {
    pub keep_char: bool,
    pub keep_para: bool,
    pub copy: bool,
    pub initial_style_count: usize,
}

impl DocumentCore {
    /// Full native dry-run: stage the same resources, identities and return paths as execution.
    /// It is a snapshot query, not a persistent permit that can be applied to another head.
    pub fn preview_paragraph_block_import_native(
        &self,
        source: &Document,
        request: &ImportParagraphBlockRequest,
    ) -> Result<ImportParagraphBlockResult, HwpError> {
        Ok(self
            .prepare_paragraph_block_import(source, request, None)?
            .result)
    }

    /// No source mutation or whole-document clone. Every recoverable error precedes commit.
    pub fn import_paragraph_block_native(
        &mut self,
        source: &Document,
        request: &ImportParagraphBlockRequest,
    ) -> Result<ImportParagraphBlockResult, HwpError> {
        self.import_block_with_styles(source, request, None, false)
    }

    pub(super) fn import_block_with_styles(
        &mut self,
        source: &Document,
        request: &ImportParagraphBlockRequest,
        styles: Option<InsertStyles>,
        dry_run: bool,
    ) -> Result<ImportParagraphBlockResult, HwpError> {
        let prepared = self.prepare_paragraph_block_import(source, request, styles)?;
        if dry_run {
            return Ok(prepared.result);
        }
        let Some(resources) = prepared.resources else {
            return Ok(prepared.result);
        };
        resources.reserve(&mut self.document)?;
        self.reserve_block_commit(request.target_section, prepared.paragraphs.len(), 0)?;
        let binary_changed = !resources.binaries.is_empty();
        resources.commit(&mut self.document);
        if binary_changed {
            self.bump_bin_data_epoch();
        }
        self.rebuild_resolved_styles();
        self.commit_block_content(
            request.target_section,
            request.insert_before,
            prepared.result.inserted.clone(),
            prepared.paragraphs,
            Vec::new(),
        );
        Ok(prepared.result)
    }

    /// 한컴 바탕쪽 도구 상자의 바탕쪽 가져오기: `source` 문서에서 바탕쪽을 가진 첫 구역의 바탕쪽을 이 구역의
    /// 바탕쪽으로 들인다(이 구역의 바탕쪽은 바뀐다). 바탕쪽 문단은 문단 블록 가져오기처럼 글자·문단 모양·
    /// 테두리·그림 자원을 이 문서 번호로 옮기고 개체 아이디를 새로 매긴다. 반환: `{"ok":true,"count":N}`.
    pub fn import_master_pages_native(
        &mut self,
        section_idx: usize,
        source: &Document,
    ) -> Result<String, HwpError> {
        let from = source
            .sections
            .iter()
            .position(|sec| !sec.section_def.master_pages.is_empty())
            .ok_or_else(|| HwpError::refusal("가져올 바탕쪽이 없습니다"))?;
        self.import_master_pages_from_section(section_idx, source, from)
    }

    /// 바탕쪽 가져오기는 첫 원본 구역을, 문서 끼워 넣기는 지정한 원본 구역을 쓴다.
    fn import_master_pages_from_section(
        &mut self,
        section_idx: usize,
        source: &Document,
        source_section: usize,
    ) -> Result<String, HwpError> {
        if section_idx >= self.document.sections.len() {
            return Err(invalid(format!("구역 {section_idx} 범위 초과")));
        }
        let masters = &source
            .sections
            .get(source_section)
            .ok_or_else(|| invalid("가져올 원본 구역이 없습니다"))?
            .section_def
            .master_pages;
        if masters.is_empty() {
            return Err(HwpError::refusal("가져올 바탕쪽이 없습니다"));
        }
        // 고치기 전에 이 구역의 원본 바탕쪽 레코드를 버릴 수 있는지 본다.
        self.raw_master_release_plan(section_idx)?;
        // 문단 블록 가져오기는 구역 본문 문단을 읽으므로, 모든 바탕쪽 문단을 잇대어 본문으로 둔 사본에서 한 번에
        // 준비한다(자원 번호를 한 번만 매긴다). 준비한 문단을 바탕쪽마다 다시 나눈다.
        let mut synthetic = source.clone();
        synthetic.sections[source_section].paragraphs = masters
            .iter()
            .flat_map(|master| master.paragraphs.iter().cloned())
            .collect();
        // 문단 블록 가져오기가 받지 않지만 문서 자원을 가리키지 않는 조판 부호(쪽 번호·단 정의·코드 필드 같은
        // 것)는 바탕쪽에 흔하다. 준비하는 동안 자원 없는 자리 개체로 바꿔 두었다가 같은 차례로 되돌린다.
        let mut inert = Vec::new();
        swap_inert_controls(
            &mut synthetic.sections[source_section].paragraphs,
            &mut inert,
            false,
        );
        let total = synthetic.sections[source_section].paragraphs.len();
        if total == 0 {
            return Err(invalid("가져올 바탕쪽 문단이 없습니다"));
        }
        let request = ImportParagraphBlockRequest {
            source_section,
            source_start: 0,
            source_end: total,
            target_section: section_idx,
            insert_before: self.document.sections[section_idx].paragraphs.len(),
            count: 1,
            limits: ImportParagraphBlockLimits::default(),
        };
        let mut prepared = self.prepare_paragraph_block_import(&synthetic, &request, None)?;
        inert.reverse();
        swap_inert_controls(&mut prepared.paragraphs, &mut inert, true);
        let mut paragraphs = prepared.paragraphs.into_iter();
        let mut imported: Vec<_> = masters
            .iter()
            .map(|master| {
                let mut page = master.clone();
                page.paragraphs = paragraphs.by_ref().take(master.paragraphs.len()).collect();
                page
            })
            .collect();
        if let Some(resources) = prepared.resources {
            resources.reserve(&mut self.document)?;
            let binary_changed = !resources.binaries.is_empty();
            resources.commit(&mut self.document);
            if binary_changed {
                self.bump_bin_data_epoch();
            }
        }
        // 차트·OLE 저장소는 글자·문단 모양 자원을 실은 뒤 싣는다(그림 순번이 먼저 정해진다).
        let mut copied = std::collections::HashMap::new();
        for page in &mut imported {
            crate::model::identity::walk::walk(&mut page.paragraphs, |node| {
                if let crate::model::identity::walk::Node::Shape(
                    crate::model::shape::ShapeObject::Ole(ole),
                ) = node
                {
                    self.import_ole_storage(source, ole, &mut copied)?;
                }
                Ok(())
            })?;
        }
        self.rebuild_resolved_styles();
        self.release_raw_master_pages(section_idx)?;
        let count = imported.len();
        self.document.sections[section_idx].section_def.master_pages = imported;
        self.sync_section_def_controls_from_section(section_idx);
        self.document.sections[section_idx].raw_stream = None;
        self.mark_section_dirty(section_idx);
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();
        Ok(format!("{{\"ok\":true,\"count\":{count}}}"))
    }

    fn prepare_paragraph_block_import(
        &self,
        source: &Document,
        request: &ImportParagraphBlockRequest,
        styles: Option<InsertStyles>,
    ) -> Result<PreparedImport, HwpError> {
        let budget = self.inspect_paragraph_block_import_native(source, request)?;
        let mut result = ImportParagraphBlockResult {
            target_section: request.target_section,
            inserted: budget.inserted,
            copies: vec![],
            resources: ImportResourceCounts::default(),
        };
        if request.count == 0 {
            return Ok(PreparedImport {
                result,
                resources: None,
                paragraphs: vec![],
            });
        }
        let source_request = RepeatParagraphBlockRequest {
            section_index: request.source_section,
            source_start: request.source_start,
            source_end: request.source_end,
            insert_before: request.source_end,
            count: request.count,
            limits: request.limits.block,
        };
        let reachable = validation::reachable_resources(source, &source_request)
            .map_err(|e| invalid(e.to_string()))?;
        // An implicit source outline must not silently become the target section's
        // explicit outline. Materializing the built-in definition needs its own contract.
        if source.sections[request.source_section]
            .section_def
            .outline_numbering_id
            == 0
            && self.document.sections[request.target_section]
                .section_def
                .outline_numbering_id
                != 0
            && reachable.iter().any(|resource| match resource {
                validation::Resource::Para(id) => {
                    let para = &source.doc_info.para_shapes[*id as usize];
                    para.head_type == crate::model::style::HeadType::Outline
                        && para.numbering_id == 0
                }
                _ => false,
            })
        {
            return Err(invalid(
                "implicit source outline cannot inherit a different target outline",
            ));
        }
        let resources = resources::Resources::prepare(
            source,
            &self.document,
            &reachable,
            source.sections[request.source_section]
                .section_def
                .outline_numbering_id,
            request.limits,
            styles,
        )?;
        let original = &source.sections[request.source_section].paragraphs
            [request.source_start..request.source_end];
        let paths =
            validation::paths(original, &source_request).map_err(|e| invalid(e.to_string()))?;
        let mut allocator = Allocator {
            used: used_instance_ids(&self.document),
            next: 1,
        };
        let mut paragraphs = Vec::new();
        paragraphs
            .try_reserve_exact(budget.added_paragraphs)
            .map_err(|_| invalid("import staging allocation failed"))?;
        result
            .copies
            .try_reserve_exact(request.count)
            .map_err(|_| invalid("import result allocation failed"))?;
        for index in 0..request.count {
            let mut copy = original.to_vec();
            remap::paragraphs(&mut copy, &resources)?;
            super::super::clone_identity::reidentify_with_allocator(&mut copy, &mut allocator)?;
            let start = request.insert_before + index * original.len();
            let mut mappings = Vec::new();
            mappings
                .try_reserve_exact(paths.len())
                .map_err(|_| invalid("import mapping allocation failed"))?;
            for path in &paths {
                let mut destination = path.clone();
                let Some(Step::Paragraph(p)) = destination.first_mut() else {
                    return Err(invalid("invalid owned root"));
                };
                *p += start;
                mappings.push(ParagraphBlockMapping {
                    source: path.clone(),
                    destination,
                });
            }
            result.copies.push(ParagraphBlockCopy {
                range: start..start + original.len(),
                mappings,
            });
            paragraphs.extend(copy);
        }
        result.resources = resources.counts.clone();
        super::budget::measure(&paragraphs, 1, request.limits.block.max_structure_bytes, 0)?;
        // Native result is small and bounded by the existing mapping ceiling.
        // Serialize before commit so the future transport wrapper cannot first fail after mutation.
        serde_json::to_vec(&result).map_err(|e| invalid(e.to_string()))?;
        Ok(PreparedImport {
            result,
            resources: Some(resources),
            paragraphs,
        })
    }

    /// Inspect a foreign block without constructing/cloning a source DocumentCore.
    /// No BinData load, DocInfo write, identity allocation, clipboard or event mutation.
    pub fn inspect_paragraph_block_import_native(
        &self,
        source: &Document,
        request: &ImportParagraphBlockRequest,
    ) -> Result<ImportParagraphBlockPreview, HwpError> {
        request.limits.validate()?;
        let target = self
            .document
            .sections
            .get(request.target_section)
            .ok_or_else(|| invalid("target section index out of range"))?;
        if request.insert_before > target.paragraphs.len() {
            return Err(invalid("target paragraph boundary out of range"));
        }
        // Reuse B's immutable source/reference contract. A synthetic source-end
        // boundary does not impose same-document insertion rules on the real target.
        let source_request = RepeatParagraphBlockRequest {
            section_index: request.source_section,
            source_start: request.source_start,
            source_end: request.source_end,
            insert_before: request.source_end,
            count: request.count,
            limits: request.limits.block,
        };
        let budget = validation::validate_document_block(source, &source_request)
            .map_err(|error| invalid(format!("source: {error}")))?;
        let inserted_end = request
            .insert_before
            .checked_add(budget.added_paragraphs)
            .ok_or_else(|| invalid("target paragraph boundary overflow"))?;
        target
            .paragraphs
            .len()
            .checked_add(budget.added_paragraphs)
            .ok_or_else(|| invalid("target paragraph count overflow"))?;
        let target_nodes = if request.count == 0 {
            0
        } else {
            let remaining = request
                .limits
                .block
                .max_document_nodes
                .checked_sub(budget.document_nodes)
                .ok_or_else(|| invalid("combined document node budget exceeded"))?;
            owned::document(&self.document, remaining)?
        };
        Ok(preview(request, budget, inserted_end, target_nodes))
    }
}

fn preview(
    request: &ImportParagraphBlockRequest,
    budget: ParagraphBlockBudget,
    end: usize,
    target_nodes: usize,
) -> ImportParagraphBlockPreview {
    ImportParagraphBlockPreview {
        target_section: request.target_section,
        inserted: request.insert_before..end,
        added_paragraphs: budget.added_paragraphs,
        added_nodes: budget.added_nodes,
        structure_bytes: budget.structure_bytes,
        mapping_bytes: budget.mapping_bytes,
        source_document_nodes: budget.document_nodes,
        target_document_nodes: target_nodes,
        resources_prepared: false,
    }
}

/// 바탕쪽 가져오기에서 문단 블록 준비가 받지 않는, 문서 자원을 가리키지 않는 조판 부호·양식 개체인가.
fn inert_control(control: &crate::model::control::Control) -> bool {
    use crate::model::control::{Control, FieldType};
    match control {
        Control::AutoNumber(_)
        | Control::NewNumber(_)
        | Control::PageNumberPos(_)
        | Control::PageNumCtrl(_)
        | Control::ColumnDef(_)
        | Control::Bookmark(_)
        | Control::IndexMark(_)
        | Control::Form(_) => true,
        Control::Field(field) => !matches!(field.field_type, FieldType::ClickHere),
        _ => false,
    }
}

/// `restore`가 거짓이면 자원 없는 조판 부호를 자리 수식으로 바꿔 `saved`에 차례로 담고, 참이면 같은 차례의
/// 자리 수식을 `saved`(뒤집어 둔 차례)에서 되돌린다. 표 칸·캡션·글상자 안까지 같은 차례로 내려간다.
fn swap_inert_controls(
    paragraphs: &mut [Paragraph],
    saved: &mut Vec<crate::model::control::Control>,
    restore: bool,
) {
    use crate::model::control::Control;
    for paragraph in paragraphs {
        for control in &mut paragraph.controls {
            if restore {
                if matches!(control, Control::Equation(eq) if eq.script == INERT_SCRIPT) {
                    if let Some(original) = saved.pop() {
                        *control = original;
                    }
                    continue;
                }
                if matches!(control, Control::Shape(shape) if shape.common().description == INERT_SCRIPT)
                {
                    if let Some(Control::Shape(mut original)) = saved.pop() {
                        if let Control::Shape(placeholder) = std::mem::replace(
                            control,
                            Control::Shape(Box::new(crate::model::shape::ShapeObject::Rectangle(
                                Default::default(),
                            ))),
                        ) {
                            restore_object_shape(&mut original, *placeholder);
                        }
                        *control = Control::Shape(original);
                    }
                    continue;
                }
            } else if let Some(placeholder) = object_placeholder(control) {
                // 차트·OLE 개체는 저장소를 따로 옮긴다. 위치·채우기·캡션은 자리 사각형으로 문단 블록 준비를 거친다.
                saved.push(std::mem::replace(control, placeholder));
                continue;
            } else if inert_control(control) {
                let placeholder = Control::Equation(Box::new(crate::model::control::Equation {
                    script: INERT_SCRIPT.to_string(),
                    ..Default::default()
                }));
                saved.push(std::mem::replace(control, placeholder));
                continue;
            }
            match control {
                Control::Table(table) => {
                    for cell in &mut table.cells {
                        swap_inert_controls(&mut cell.paragraphs, saved, restore);
                    }
                    if let Some(caption) = table.caption.as_mut() {
                        swap_inert_controls(&mut caption.paragraphs, saved, restore);
                    }
                }
                Control::Picture(picture) => {
                    if let Some(caption) = picture.caption.as_mut() {
                        swap_inert_controls(&mut caption.paragraphs, saved, restore);
                    }
                }
                Control::Shape(shape) => {
                    if let Some(text_box) = shape
                        .drawing_mut()
                        .and_then(|drawing| drawing.text_box.as_mut())
                    {
                        swap_inert_controls(&mut text_box.paragraphs, saved, restore);
                    }
                }
                _ => {}
            }
        }
    }
}

/// 차트·OLE 개체를 같은 공통 속성·그리기 속성·캡션을 지닌 자리 사각형으로 바꾼다. 다른 개체는 `None`.
fn object_placeholder(
    control: &crate::model::control::Control,
) -> Option<crate::model::control::Control> {
    use crate::model::control::Control;
    use crate::model::shape::{RectangleShape, ShapeObject};
    let Control::Shape(shape) = control else {
        return None;
    };
    let (common, drawing, caption) = match shape.as_ref() {
        ShapeObject::Ole(ole) => (&ole.common, &ole.drawing, &ole.caption),
        ShapeObject::Chart(chart) => (&chart.common, &chart.drawing, &chart.caption),
        _ => return None,
    };
    let mut rectangle = RectangleShape {
        common: common.clone(),
        drawing: drawing.clone(),
        ..Default::default()
    };
    rectangle.common.description = INERT_SCRIPT.to_string();
    if caption.is_some() {
        rectangle.drawing.caption = caption.clone();
    }
    Some(Control::Shape(Box::new(ShapeObject::Rectangle(rectangle))))
}

/// 준비를 거친 자리 사각형의 공통 속성(새 개체 아이디)·그리기 속성(옮긴 채우기)·캡션(옮긴 글자 모양)을 원래
/// 차트·OLE 개체에 되돌린다. 설명은 원래 값을 둔다.
fn restore_object_shape(
    original: &mut crate::model::shape::ShapeObject,
    placeholder: crate::model::shape::ShapeObject,
) {
    use crate::model::shape::ShapeObject;
    let ShapeObject::Rectangle(mut rectangle) = placeholder else {
        return;
    };
    let (common, drawing, caption) = match original {
        ShapeObject::Ole(ole) => (&mut ole.common, &mut ole.drawing, &mut ole.caption),
        ShapeObject::Chart(chart) => (&mut chart.common, &mut chart.drawing, &mut chart.caption),
        _ => return,
    };
    rectangle.common.description = std::mem::take(&mut common.description);
    *common = rectangle.common;
    if caption.is_some() {
        *caption = rectangle.drawing.caption.take();
    }
    *drawing = rectangle.drawing;
}

/// 바탕쪽 가져오기 자리 수식의 표지 스크립트.
const INERT_SCRIPT: &str = "\u{0}rhwp-master-import-placeholder";

#[cfg(test)]
mod insert_style_tests {
    use super::*;
    use crate::model::paragraph::CharShapeRef;

    #[test]
    fn prefer_the_matching_display_name_when_an_earlier_style_shares_the_english_name() {
        let mut target = DocumentCore::new_empty();
        target.create_blank_document_native().unwrap();
        let mut src = target.document.clone();
        let original_count = target.document.doc_info.styles.len();
        let styles = &mut target.document.doc_info.styles;
        styles[0].local_name = "도표 설명".into();
        styles[0].english_name = "Report".into();
        styles[1].local_name = "보고서 제목".into();
        styles[1].english_name = "Heading".into();
        styles[1].style_type = styles[0].style_type;
        src.doc_info.styles[0].local_name = "보고서 제목".into();
        src.doc_info.styles[0].english_name = "Report".into();
        let mut p = Paragraph::new_empty();
        p.insert_text_at(0, "들어온 제목");
        p.style_id = 0;
        src.sections[0].paragraphs.push(p);
        let request=serde_json::json!({"request":{"sourceSection":0,"sourceStart":1,"sourceEnd":2,"targetSection":0,"insertBefore":1,"count":1},"styles":{"keepChar":false,"keepPara":false,"copy":false,"initialStyleCount":original_count}}).to_string();
        target
            .import_paragraph_block_json_native(&src, &request)
            .unwrap();
        assert_eq!(target.document.sections[0].paragraphs[1].style_id, 1);
    }

    #[test]
    fn same_name_style_choices_keep_source_overrides_and_destination_definitions() {
        for (keep_char, keep_para, copy) in [
            (false, false, false),
            (true, false, false),
            (false, true, false),
            (true, true, false),
            (false, false, true),
        ] {
            let mut target = DocumentCore::new_empty();
            target.create_blank_document_native().unwrap();
            let original_count = target.document.doc_info.styles.len();
            let mut src = target.document.clone();
            let src_style = src.doc_info.styles[0].clone();
            let original = target.document.doc_info.styles[0].clone();
            let mut source_chars =
                src.doc_info.char_shapes[src_style.char_shape_id as usize].clone();
            source_chars.raw_data = None;
            source_chars.base_size = 2400;
            let char_base = src.doc_info.char_shapes.len();
            src.doc_info.char_shapes.push(source_chars.clone());
            source_chars.bold = true;
            source_chars.attr |= 2;
            src.doc_info.char_shapes.push(source_chars);
            let mut source_para =
                src.doc_info.para_shapes[src_style.para_shape_id as usize].clone();
            source_para.raw_data = None;
            source_para.margin_left = 1234;
            let para_base = src.doc_info.para_shapes.len();
            src.doc_info.para_shapes.push(source_para);
            src.doc_info.styles[0].char_shape_id = char_base as u16;
            src.doc_info.styles[0].para_shape_id = para_base as u16;
            let mut p = Paragraph::new_empty();
            p.insert_text_at(0, "가나");
            p.style_id = 0;
            p.para_shape_id = para_base as u16;
            p.char_shapes = vec![
                CharShapeRef {
                    start_pos: 0,
                    char_shape_id: char_base as u32,
                },
                CharShapeRef {
                    start_pos: 1,
                    char_shape_id: (char_base + 1) as u32,
                },
            ];
            src.sections[0].paragraphs.push(p);
            let json=serde_json::json!({"request":{"sourceSection":0,"sourceStart":1,"sourceEnd":2,"targetSection":0,"insertBefore":1,"count":1},
            "styles":{"keepChar":keep_char,"keepPara":keep_para,"copy":copy,"initialStyleCount":original_count}}).to_string();
            target
                .import_paragraph_block_json_native(&src, &json)
                .unwrap();
            let result = &target.document.sections[0].paragraphs[1];
            let info = &target.document.doc_info;
            assert_eq!(info.styles[0].char_shape_id, original.char_shape_id);
            assert_eq!(info.styles[0].para_shape_id, original.para_shape_id);
            if copy {
                assert_eq!(
                    info.styles[result.style_id as usize].local_name,
                    format!("{} 사본(1)", original.local_name)
                );
            } else {
                assert_eq!(result.style_id, 0);
                assert_eq!(info.styles.len(), original_count);
            }
            assert_eq!(
                info.para_shapes[result.para_shape_id as usize].margin_left == 1234,
                keep_para || copy
            );
            assert_eq!(
                info.char_shapes[result.char_shapes[0].char_shape_id as usize].base_size == 2400,
                keep_char || copy
            );
            assert!(info.char_shapes[result.char_shapes[1].char_shape_id as usize].bold);
        }
    }
}
