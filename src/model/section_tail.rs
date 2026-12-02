//! HWP5 구역 끝 목록의 저장 소유. 적용/렌더링 플래그와 저장 위치는 별개다.

use super::control::{Control, Field};
use super::document::{Document, RawRecord, Section};
use super::paragraph::Paragraph;

/// 미해석 정보까지 포함하는 원본 목록. 본문 편집으로 이 범위를 버리지 않는다.
#[derive(Debug, Clone, Default, serde::Serialize)]
pub struct SectionTail {
    pub records: Vec<RawRecord>,
    /// 마지막 구역 스트림이 보존하는 문서 전체 메모 본문의 봉인.
    #[serde(skip)]
    pub(crate) memo_seal: Option<[u8; 32]>,
    /// 로드 후 모델 정규화가 끝난 시점의 바탕쪽 투영.
    #[serde(skip)]
    pub(crate) projection_seal: Option<[u8; 32]>,
}

impl SectionTail {
    /// 한 메모는 같은 레벨의 MEMO_LIST와 LIST_HEADER, 이어지는 문단으로 구성된다.
    /// 다른 목록과 미해석 레코드도 원본 순서로 돌려준다.
    pub(crate) fn record_groups(&self) -> impl Iterator<Item = (bool, &[RawRecord])> {
        use crate::parser::tags::{HWPTAG_LIST_HEADER, HWPTAG_MEMO_LIST};

        let mut remaining = self.records.as_slice();
        std::iter::from_fn(move || {
            let head = remaining.first()?;
            let memo = head.level == 1
                && head.tag_id == HWPTAG_MEMO_LIST
                && head.data.len() >= 4
                && remaining
                    .get(1)
                    .is_some_and(|r| r.level == 1 && r.tag_id == HWPTAG_LIST_HEADER);
            let headers = if memo { 2 } else { 1 };
            let length = remaining[headers..]
                .iter()
                .position(|r| {
                    r.level == 1 && matches!(r.tag_id, HWPTAG_MEMO_LIST | HWPTAG_LIST_HEADER)
                })
                .map_or(remaining.len(), |offset| headers + offset);
            let (group, rest) = remaining.split_at(length);
            remaining = rest;
            Some((memo, group))
        })
    }

    /// 원본 레코드마다 바탕쪽 목록(메모가 아닌 수준 1 LIST_HEADER로 시작하는 목록)에 속하는지 표시한다.
    pub(crate) fn master_list_mask(&self) -> Vec<bool> {
        use crate::parser::tags::HWPTAG_LIST_HEADER;
        self.record_groups()
            .flat_map(|(memo, group)| {
                let master = !memo && group[0].level == 1 && group[0].tag_id == HWPTAG_LIST_HEADER;
                std::iter::repeat_n(master, group.len())
            })
            .collect()
    }
}

/// 구역 끝 원본 목록이 바탕쪽 목록을 가졌는지. 가졌으면 그 구역의 확장 바탕쪽은 원본이 저장한다.
pub(crate) fn holds_master_lists(tail: &SectionTail) -> bool {
    tail.master_list_mask().contains(&true)
}

/// 본문 글자/캐럿 위치는 제외하고, 원본 목록의 의미·참조를 바꾸는 바탕쪽 모델만 봉인한다.
pub(crate) fn projection_digest(doc: &Document) -> [u8; 32] {
    // 확장 바탕쪽(마지막 쪽·임의 쪽)은 구역 끝 원본 목록이, 기본 바탕쪽은 구역 정의 자식의 원본
    // 레코드가 남아 있는 동안만 원본으로 저장되므로 그때만 봉인한다. 바탕쪽 편집 API가 원본 레코드를
    // 버리면 모델이 저장을 맡는다.
    let masters: Vec<Vec<_>> = doc
        .sections
        .iter()
        .map(|s| {
            let raw_base = s
                .section_def
                .extra_child_records
                .iter()
                .any(|raw| raw.tag_id == crate::parser::tags::HWPTAG_LIST_HEADER);
            let raw_tail = s.trailing_lists.as_ref().is_some_and(holds_master_lists);
            s.section_def
                .master_pages
                .iter()
                .filter(|master| raw_base || (master.is_extension && raw_tail))
                .collect()
        })
        .collect();
    crate::model::raw_provenance::value_digest(&masters, "구역 끝 바탕쪽 투영")
}

/// 버릴 바탕쪽 원본 레코드: 구역 정의 자식에서 기본 바탕쪽이 시작하는 자리와 구역 끝 목록의 확장 바탕쪽 표시.
pub(crate) type RawMasterRelease = (Option<usize>, Option<Vec<bool>>);

impl Section {
    /// 이 구역이 원본 레코드로 저장하는 바탕쪽을 버릴 계획. 바탕쪽이 아닌 원본 목록이 섞여 버리면
    /// 잃는 구역은 오류다. 구역은 바꾸지 않는다.
    pub(crate) fn raw_master_release_plan(&self) -> Result<RawMasterRelease, String> {
        use crate::parser::tags::HWPTAG_LIST_HEADER;
        let records = &self.section_def.extra_child_records;
        let top_level = records
            .iter()
            .filter(|raw| raw.tag_id == HWPTAG_LIST_HEADER)
            .map(|raw| raw.level)
            .min();
        let base_start = top_level.map(|top_level| {
            records
                .iter()
                .position(|raw| raw.tag_id == HWPTAG_LIST_HEADER && raw.level == top_level)
                .unwrap_or(records.len())
        });
        if let (Some(top_level), Some(start)) = (top_level, base_start) {
            // 영역이 0×0인 목록은 바탕쪽이 아니다(파서가 건너뛴 메모 목록). 함께 버리면 잃으므로 막는다.
            let all_masters = records[start..]
                .iter()
                .filter(|raw| raw.tag_id == HWPTAG_LIST_HEADER && raw.level == top_level)
                .all(|raw| raw.data.get(8..16).is_some_and(|area| area != [0u8; 8]));
            if !all_masters {
                return Err("바탕쪽이 아닌 원본 목록이 함께 저장된 구역입니다".to_string());
            }
        }
        let tail_mask = self
            .trailing_lists
            .as_ref()
            .map(|tail| tail.master_list_mask())
            .filter(|mask| mask.contains(&true));
        Ok((base_start, tail_mask))
    }

    /// 계획한 바탕쪽 원본 레코드를 버려 모델이 바탕쪽을 저장하게 한다. 구역 끝의 메모 목록은 남긴다.
    /// 봉인은 부르는 쪽이 다시 맞춘다.
    pub(crate) fn release_raw_master_records(&mut self, (base_start, tail_mask): RawMasterRelease) {
        if let Some(start) = base_start {
            self.section_def.extra_child_records.truncate(start);
        }
        if let Some(mask) = tail_mask {
            if let Some(tail) = self.trailing_lists.as_mut() {
                let mut flags = mask.into_iter();
                tail.records.retain(|_| !flags.next().unwrap_or(false));
                if tail.records.is_empty() {
                    self.trailing_lists = None;
                }
            }
        }
        self.raw_stream = None;
    }
}

/// 원본 바탕쪽 목록이 지금 바탕쪽 모델과 어긋난 문서를, 모델이 바탕쪽을 쓰는 사본으로 바꾼다.
/// 어긋난 원본은 낡은 바탕쪽이므로 다시 쓰지 않는다. 바탕쪽이 아닌 원본 목록이 섞여 버리면 잃는
/// 구역이 있으면 오류다. 봉인이 맞는 문서는 그대로 쓰므로 부르지 않는다.
pub(crate) fn rewrite_stale_master_lists(doc: &Document) -> Result<Document, String> {
    let plans = doc
        .sections
        .iter()
        .map(Section::raw_master_release_plan)
        .collect::<Result<Vec<_>, _>>()?;
    // ponytail: 어긋난 드문 경우에만 문서를 통째로 복제한다. 저장 예산(storage)에 세지 않는다.
    let mut doc = doc.clone();
    for (section, plan) in doc.sections.iter_mut().zip(plans) {
        section.release_raw_master_records(plan);
        // HWP 저장은 첫 문단의 구역 정의 컨트롤을 쓴다. 바탕쪽은 구역 모델이 주인이므로 그 컨트롤에 옮긴다.
        let def = &section.section_def;
        if let Some(Control::SectionDef(control)) = section
            .paragraphs
            .first_mut()
            .and_then(|para| para.controls.first_mut())
        {
            control.master_pages = def.master_pages.clone();
            control.extra_child_records = def.extra_child_records.clone();
        }
    }
    doc.seal_section_tail_provenance();
    Ok(doc)
}

pub(crate) fn validate_preservation(doc: &Document) -> Result<(), String> {
    if !doc.sections.iter().any(|s| s.trailing_lists.is_some()) {
        return Ok(());
    }
    let digest = projection_digest(doc);
    for (index, section) in doc.sections.iter().enumerate() {
        if let Some(tail) = &section.trailing_lists {
            if tail.projection_seal != Some(digest) {
                return Err(format!(
                    "구역 {index}의 원본 바탕쪽 목록과 현재 모델의 참조가 달라졌습니다."
                ));
            }
        }
    }
    Ok(())
}

impl Field {
    pub(crate) fn memo_index_from_command(&self) -> u32 {
        if self.memo_index != 0 {
            return self.memo_index;
        }
        self.command
            .strip_prefix("MEMO/")
            .and_then(|c| c.split('/').nth(1))
            .and_then(|n| n.parse().ok())
            .unwrap_or(0)
    }
}

pub(crate) fn memo_digest(lists: &[(u32, &[Paragraph])]) -> [u8; 32] {
    crate::model::raw_provenance::value_digest(lists, "문서 메모 목록")
}
pub(crate) fn collect<'a, S: crate::storage::Storage>(
    sections: &'a [Section],
    storage: &S,
) -> Result<Vec<(u32, &'a [Paragraph])>, S::Error> {
    fn collect<'a, S: crate::storage::Storage>(
        paragraphs: &'a [Paragraph],
        lists: &mut Vec<(u32, &'a [Paragraph])>,
        storage: &S,
    ) -> Result<(), S::Error> {
        for para in paragraphs {
            for ctrl in &para.controls {
                match ctrl {
                    Control::Field(field)
                        if field.is_memo() && !field.memo_paragraphs.is_empty() =>
                    {
                        // The tail is keyed by the memo number; a field that kept
                        // only its command (HWPX conversion) must still match.
                        storage.push(
                            lists,
                            (
                                field.memo_index_from_command(),
                                field.memo_paragraphs.as_slice(),
                            ),
                        )?;
                    }
                    Control::Table(table) => {
                        for cell in &table.cells {
                            collect(&cell.paragraphs, lists, storage)?;
                        }
                        // 한컴은 캡션 글의 메모도 문서 메모 목록에 둔다.
                        if let Some(caption) = &table.caption {
                            collect(&caption.paragraphs, lists, storage)?;
                        }
                    }
                    Control::Picture(picture) => {
                        if let Some(caption) = &picture.caption {
                            collect(&caption.paragraphs, lists, storage)?;
                        }
                    }
                    Control::Shape(shape) => collect_shape_memos(shape, lists, storage)?,
                    Control::Header(header) => collect(&header.paragraphs, lists, storage)?,
                    Control::Footer(footer) => collect(&footer.paragraphs, lists, storage)?,
                    Control::Footnote(note) => collect(&note.paragraphs, lists, storage)?,
                    Control::Endnote(note) => collect(&note.paragraphs, lists, storage)?,
                    _ => {}
                }
            }
            // 변경 추적으로 숨은 내용 안의 메모도 문서 메모 목록에 둔다.
            for t in para.tracking.iter().flat_map(|t| t.items.iter()) {
                if let crate::model::track_change::TrackedItem::Hidden(fragment) = &t.item {
                    collect(std::slice::from_ref(&**fragment), lists, storage)?;
                }
            }
        }
        Ok(())
    }

    fn collect_shape_memos<'a, S: crate::storage::Storage>(
        shape: &'a crate::model::shape::ShapeObject,
        lists: &mut Vec<(u32, &'a [Paragraph])>,
        storage: &S,
    ) -> Result<(), S::Error> {
        if let Some(drawing) = shape.drawing() {
            if let Some(text_box) = &drawing.text_box {
                collect(&text_box.paragraphs, lists, storage)?;
            }
            if let Some(caption) = &drawing.caption {
                collect(&caption.paragraphs, lists, storage)?;
            }
        }
        match shape {
            crate::model::shape::ShapeObject::Group(group) => {
                if let Some(caption) = &group.caption {
                    collect(&caption.paragraphs, lists, storage)?;
                }
                for child in &group.children {
                    collect_shape_memos(child, lists, storage)?;
                }
            }
            crate::model::shape::ShapeObject::Picture(picture) => {
                if let Some(caption) = &picture.caption {
                    collect(&caption.paragraphs, lists, storage)?;
                }
            }
            _ => {}
        }
        Ok(())
    }

    let mut memo_lists = storage.vec(0)?;
    for section in sections {
        collect(&section.paragraphs, &mut memo_lists, storage)?;
    }
    Ok(memo_lists)
}
