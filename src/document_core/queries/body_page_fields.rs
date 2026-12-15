//! 본문 쪽번호 필드의 실제 줄 소속에서 표시값을 확정하고 측정·배치에 함께 전달한다.
//!
//! 원문 text/UTF-16 축과 파일의 num 속성은 보존한다. 값이 줄 나눔을 바꾸면 같은
//! composer/frame 입력으로 다시 계산한다. 순환·과도한 반복·소속 불일치는 마지막 값으로
//! 그리고 진단만 남긴다(한컴은 늘 값을 찍는다).
use std::collections::{BTreeMap, HashSet};

use crate::{
    document_core::DocumentCore,
    model::control::{AutoNumber, AutoNumberType, Control},
    renderer::{
        layout::LayoutEngine,
        render_tree::{RenderNode, RenderNodeType},
    },
};

const MAX_FIELD_RESOLUTION_PASSES: usize = 32;
type FieldKey = (usize, usize, usize); // 구역, 문단, 모델 scalar 위치

#[derive(Clone)]
struct BodyField {
    number: AutoNumber,
    logical_position: usize,
}

fn fields(core: &DocumentCore) -> BTreeMap<FieldKey, BodyField> {
    let mut out = BTreeMap::new();
    for (section_index, section) in core.document.sections.iter().enumerate() {
        for (para_index, para) in section.paragraphs.iter().enumerate() {
            if !para.controls.iter().any(|control| matches!(control,
                Control::AutoNumber(number) if matches!(number.number_type, AutoNumberType::Page | AutoNumberType::TotalPage))) {
                continue;
            }
            for kind in [AutoNumberType::Page, AutoNumberType::TotalPage] {
                let positions = LayoutEngine::resolve_auto_number_placeholder_addresses(para, kind);
                for position in positions {
                    let Some(Control::AutoNumber(number)) =
                        para.controls.get(position.control_index)
                    else {
                        continue;
                    };
                    out.insert(
                        (section_index, para_index, position.source),
                        BodyField {
                            number: number.clone(),
                            logical_position: position.logical,
                        },
                    );
                }
            }
        }
    }
    out
}

/// 필드의 쪽 소속을 남긴다. 다른 쪽에 이미 소속이 있으면 처음 쪽을 지키고 진단을 남긴다.
fn own(core: &DocumentCore, owners: &mut BTreeMap<FieldKey, u32>, key: FieldKey, page: u32) {
    let first = *owners.entry(key).or_insert(page);
    if first != page {
        core.record_diagnostic(format!(
            "body-page-field-owner-duplicate section={} para={} pos={} pages={},{}",
            key.0, key.1, key.2, first, page
        ));
    }
}

fn collect_owners(
    core: &DocumentCore,
    node: &RenderNode,
    section: usize,
    page_number: u32,
    candidates: &BTreeMap<FieldKey, BodyField>,
    owners: &mut BTreeMap<FieldKey, u32>,
) {
    // 같은 문단 번호를 쓰더라도 본문과 중첩 흐름은 서로 다른 소유자다.
    if matches!(
        node.node_type,
        RenderNodeType::Header
            | RenderNodeType::Footer
            | RenderNodeType::MasterPage
            | RenderNodeType::TextBox
            | RenderNodeType::FootnoteArea
            | RenderNodeType::Table(_)
    ) {
        return;
    }
    if let RenderNodeType::TextRun(run) = &node.node_type {
        if let (Some(para), Some(start)) = (run.para_index, run.char_start) {
            let end = start + run.logical_char_count();
            // TextRun은 인라인 개체도 한 칸인 편집 주소를 발행한다.
            // 저장 표시값의 원문 키는 유지하고, 소유 판정에서 같은 논리 주소를 쓴다.
            for (&key, field) in candidates.range((section, para, 0)..=(section, para, usize::MAX))
            {
                if field.logical_position < start || field.logical_position >= end {
                    continue;
                }
                own(core, owners, key, page_number);
            }
        }
    }
    for child in &node.children {
        collect_owners(core, child, section, page_number, candidates, owners);
    }
}

impl DocumentCore {
    /// A partial document has no total yet. Preserve the field's source
    /// address and put the provisional display through normal text measurement.
    pub(crate) fn mark_pending_body_page_totals(&mut self) -> Option<(usize, usize)> {
        let mut first_changed = None;
        for (section, source) in self.document.sections.iter_mut().enumerate() {
            for (index, paragraph) in source.paragraphs.iter_mut().enumerate() {
                if !paragraph.controls.iter().any(|control| {
                    matches!(control,
                        Control::AutoNumber(number) if number.number_type == AutoNumberType::TotalPage)
                }) {
                    continue;
                }
                for position in LayoutEngine::resolve_auto_number_placeholder_addresses(
                    paragraph,
                    AutoNumberType::TotalPage,
                ) {
                    match paragraph
                        .layout_field_values
                        .binary_search_by_key(&position.source, |(owner, _)| *owner)
                    {
                        Ok(i) if paragraph.layout_field_values[i].1 == "…" => continue,
                        Ok(i) => paragraph.layout_field_values[i].1 = "…".into(),
                        Err(i) => paragraph
                            .layout_field_values
                            .insert(i, (position.source, "…".into())),
                    }
                    first_changed.get_or_insert((section, index));
                }
            }
        }
        first_changed
    }

    pub(super) fn settle_body_page_fields(&mut self, force_breaks: &[HashSet<usize>]) {
        let candidates = fields(self);
        if candidates.is_empty()
            && self.document.sections.iter().all(|s| {
                s.paragraphs
                    .iter()
                    .all(|p| p.layout_field_values.is_empty())
            })
        {
            return;
        }
        self.resolve_body_page_fields(&candidates, force_breaks);
    }

    fn resolve_body_page_fields(
        &mut self,
        candidates: &BTreeMap<FieldKey, BodyField>,
        force_breaks: &[HashSet<usize>],
    ) {
        let mut seen = HashSet::new();
        for pass in 0..MAX_FIELD_RESOLUTION_PASSES {
            let total_pages = self.page_count();
            let mut owners = BTreeMap::new();
            let mut global_page = 0;
            for (section, pagination) in self.pagination.iter().enumerate() {
                for page in &pagination.pages {
                    let mut partial = BTreeMap::new();
                    for item in page.column_contents.iter().flat_map(|column| &column.items) {
                        let para = item.para_index();
                        let range =
                            candidates.range((section, para, 0)..=(section, para, usize::MAX));
                        match item {
                            crate::renderer::pagination::PageItem::FullParagraph { .. } => {
                                // FullParagraph는 모델 문단 전체의 명시적 소유다. 개체 뒤 run이
                                // char_start를 생략해도 좌표/글꼴로 소속을 추측하지 않는다.
                                for (&key, _) in range {
                                    own(self, &mut owners, key, page.page_number);
                                }
                            }
                            crate::renderer::pagination::PageItem::PartialParagraph { .. } => {
                                partial.extend(range.map(|(&key, value)| (key, value.clone())));
                            }
                            _ => {}
                        }
                    }
                    if !partial.is_empty() {
                        match self.build_page_tree(global_page) {
                            Ok(tree) => collect_owners(
                                self,
                                &tree.root,
                                section,
                                page.page_number,
                                &partial,
                                &mut owners,
                            ),
                            Err(_) => self.record_diagnostic(format!(
                                "body-page-field-tree-failed page={global_page}"
                            )),
                        }
                    }
                    global_page += 1;
                }
            }
            let mut next = BTreeMap::new();
            for (&key, field) in candidates {
                let number = &field.number;
                // 전체 쪽수는 소속 쪽과 상관없다. 소속을 찾지 못한 쪽번호는 지금 값을 그대로 둔다.
                let value = match owners.get(&key) {
                    _ if number.number_type == AutoNumberType::TotalPage => total_pages,
                    Some(&owner) => owner,
                    None => {
                        self.record_diagnostic(format!(
                            "body-page-field-owner-missing section={} para={} pos={}",
                            key.0, key.1, key.2
                        ));
                        continue;
                    }
                };
                let Some(text) = crate::renderer::note_marker::page_number_display(number, value)
                else {
                    self.record_diagnostic(format!(
                        "body-page-field-display-range section={} para={} pos={} value={value}",
                        key.0, key.1, key.2
                    ));
                    continue;
                };
                next.insert(key, text);
            }
            let mut updates = Vec::new();
            for (section_index, section) in self.document.sections.iter().enumerate() {
                for (para_index, para) in section.paragraphs.iter().enumerate() {
                    let current = &para.layout_field_values;
                    let values: Vec<_> = candidates
                        .range(
                            (section_index, para_index, 0)
                                ..=(section_index, para_index, usize::MAX),
                        )
                        .filter_map(|(key, _)| {
                            next.get(key)
                                .cloned()
                                .or_else(|| {
                                    current
                                        .iter()
                                        .find(|(position, _)| *position == key.2)
                                        .map(|(_, value)| value.clone())
                                })
                                .map(|value| (key.2, value))
                        })
                        .collect();
                    if *current != values {
                        updates.push((section_index, para_index, values));
                    }
                }
            }
            if updates.is_empty() {
                return;
            }
            // 이미 낸 값으로 돌아오면 마지막으로 짠 값과 줄을 그대로 둔다.
            if !seen.insert(next) {
                self.record_diagnostic(format!("body-page-field-cycle passes={}", pass + 1));
                return;
            }
            let mut changed_sections = Vec::new();
            for (section_index, para_index, values) in updates {
                self.document.sections[section_index].paragraphs[para_index].layout_field_values =
                    values;
                if changed_sections.last() != Some(&section_index) {
                    changed_sections.push(section_index);
                }
            }
            for section in changed_sections {
                self.recompose_section(section);
            }
            self.paginate_pass(force_breaks);
        }
        self.record_diagnostic(format!(
            "body-page-field-unsettled passes={MAX_FIELD_RESOLUTION_PASSES}"
        ));
    }
}
