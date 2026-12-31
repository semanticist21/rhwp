//! 실제 서식 명령이 읽은 이전 모양과 적용한 모양이 모두 확인된 범위만 기록한다.
use super::*;
use crate::document_core::helpers::{logical_paragraph_length, logical_to_text_offset};
use serde::Deserialize;
use std::collections::{BTreeMap, BTreeSet};

// 글이 없는(비었거나 표 같은 컨트롤만 든) 저장 문단 자체의 끝 글자만 대상으로 삼는다. 이웃한 빈 run의
// 모양은 추측하지 않는다.
fn empty_end_shape(p: &Paragraph) -> Option<u16> {
    if !p.text.is_empty() || !p.char_offsets.is_empty() || holds_other_storage(p) {
        return None;
    }
    let id = p.char_shape_id_at(0)?;
    p.char_shapes
        .iter()
        .all(|s| s.char_shape_id == id)
        .then_some(())?;
    u16::try_from(id).ok()
}

fn paragraph_mut<'a>(
    root: &'a mut Paragraph,
    path: &[Step],
) -> Result<&'a mut Paragraph, HwpError> {
    match path.last() {
        None => Ok(root),
        Some(&(_, _, inner)) => DocumentCore::paragraphs_by_path_from(root, path)?
            .get_mut(inner)
            .ok_or_else(invalid_format),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AddressStep {
    control_index: usize,
    cell_index: usize,
    cell_para_index: usize,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
enum Kind {
    CharShape,
    ParaShape,
}
impl Kind {
    fn code(self) -> u8 {
        match self {
            Self::CharShape => tc::CHAR_SHAPE,
            Self::ParaShape => tc::PARA_SHAPE,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Edit {
    kind: Kind,
    section_index: usize,
    paragraph_index: usize,
    #[serde(default)]
    cell_path: Vec<AddressStep>,
    char_offset: usize,
    end_char_offset: usize,
    previous_shape_id: u16,
    current_shape_id: u16,
}

// 같은 검토자가 이미 고친 범위 안의 서식을 다시 바꾸면 최초의 모양과 작성자를 유지한다.
fn existing_range(p: &Paragraph, kind: Kind, from: u32, to: u32) -> Result<Option<u32>, HwpError> {
    if p.range_tags
        .iter()
        .any(|r| tc::is_tracking_tag(r.tag) && r.start <= to && from <= r.end)
    {
        return Err(invalid_format());
    }
    let Some(history) = &p.tracking else {
        return Ok(None);
    };
    let mut open = None;
    let mut exact = None;
    for at in &history.items {
        match at.item {
            TrackedItem::Begin {
                kind: k, change, ..
            } if k == kind.code() => {
                if open.replace((change, at.pos)).is_some() {
                    return Err(invalid_format());
                }
            }
            TrackedItem::End {
                kind: k, change, ..
            } if k == kind.code() => {
                let Some((begin, start)) = open.take() else {
                    return Err(invalid_format());
                };
                if begin != change {
                    return Err(invalid_format());
                }
                let is_contained_char_shape =
                    kind == Kind::CharShape && start <= from && from < to && to <= at.pos;
                if (start, at.pos) == (from, to) || is_contained_char_shape {
                    if exact.replace(change).is_some() {
                        return Err(invalid_format());
                    }
                } else if kind == Kind::ParaShape
                    || (start < to && from < at.pos)
                    || (start == at.pos && start > from && start < to)
                {
                    return Err(invalid_format());
                }
            }
            TrackedItem::Hidden(_) | TrackedItem::Break(_) if at.pos >= from && at.pos <= to => {
                return Err(invalid_format())
            }
            _ => {}
        }
    }
    if open.is_some() {
        return Err(invalid_format());
    }
    Ok(exact)
}

fn author_owns_format(info: &DocInfo, id: u32, author: &str) -> bool {
    let Some(change) = id
        .checked_sub(1)
        .and_then(|v| tc::change_records(info).nth(v as usize))
        .and_then(|r| tc::change_attrs_from_record(&r.data))
    else {
        return false;
    };
    change
        .author_id
        .checked_sub(1)
        .and_then(|v| tc::author_records(info).nth(v.into()))
        .and_then(|raw| tc::author_from_record(&raw.data))
        .is_some_and(|a| a.name == author)
}

impl DocumentCore {
    pub fn record_format_changes_json(
        &mut self,
        changes: &str,
        author: &str,
        date: &str,
    ) -> Result<(), HwpError> {
        let rows: Vec<Edit> = serde_json::from_str(changes).map_err(|_| invalid_format())?;
        if rows.is_empty() {
            return Ok(());
        }
        let author = author.trim();
        let count = tc::change_records(&self.document.doc_info).count();
        if self.document.header.distribution
            || author.is_empty()
            || author.encode_utf16().count() > u16::MAX as usize
            || iso_to_filetime(date).is_none()
            || count.saturating_add(rows.len()) > 0x00ff_ffff
        {
            return Err(invalid_format());
        }
        let mut doc = self.document.clone();
        let mut author_id = None;
        let mut records = BTreeMap::new();
        let mut amended = BTreeSet::new();
        for row in rows {
            if row.previous_shape_id == row.current_shape_id {
                continue;
            }
            let path: Vec<_> = row
                .cell_path
                .iter()
                .map(|s| (s.control_index, s.cell_index, s.cell_para_index))
                .collect();
            let target = self.format_path(row.section_index, row.paragraph_index, &path)?;
            if !target.editable {
                return Err(invalid_format());
            }
            let shapes = match row.kind {
                Kind::CharShape => doc.doc_info.char_shapes.len(),
                Kind::ParaShape => doc.doc_info.para_shapes.len(),
            };
            if usize::from(row.previous_shape_id) >= shapes
                || usize::from(row.current_shape_id) >= shapes
            {
                return Err(invalid_format());
            }
            let section = &mut doc.sections[row.section_index];
            let p = paragraph_mut(&mut section.paragraphs[row.paragraph_index], &path)?;
            let (from, to) = match row.kind {
                Kind::ParaShape => {
                    if p.para_shape_id != row.current_shape_id {
                        return Err(invalid_format());
                    }
                    (0, p.char_count.saturating_sub(1))
                }
                // 글이 없으면 글자처럼 놓인 개체까지 고른 범위도 문단 전체다.
                Kind::CharShape
                    if row.char_offset == 0
                        && (row.end_char_offset == 0
                            || (p.text.is_empty()
                                && row.end_char_offset <= logical_paragraph_length(p))) =>
                {
                    if empty_end_shape(p) != Some(row.current_shape_id) {
                        return Err(invalid_format());
                    }
                    let end = p.char_count.saturating_sub(1);
                    (end, end)
                }
                Kind::CharShape => {
                    let a = logical_to_text_offset(p, row.char_offset).0;
                    let b = logical_to_text_offset(p, row.end_char_offset).0;
                    if a >= b
                        || b > p.char_offsets.len()
                        || row.end_char_offset > logical_paragraph_length(p)
                        || !review_span(p, a, b, true)
                    {
                        return Err(invalid_format());
                    }
                    let from = axis(p, a);
                    // 링크 끝에서 끝나는 서식은 끝 표지 앞까지만 바뀐다.
                    let to = match p.char_shape_range_bounds(a, b) {
                        Some((_, end, _)) if b < p.char_offsets.len() => end,
                        _ => axis(p, b),
                    };
                    if p.char_shape_id_at(a) != Some(row.current_shape_id.into())
                        || p.char_shapes.iter().any(|r| {
                            r.start_pos > from
                                && r.start_pos < to
                                && r.char_shape_id != u32::from(row.current_shape_id)
                        })
                    {
                        return Err(invalid_format());
                    }
                    (from, to)
                }
            };
            let end_marker = row.kind == Kind::CharShape && from == to;
            let hint = if end_marker {
                u32::from(row.current_shape_id) + 1
            } else {
                0
            };
            if let Some(existing) = existing_range(p, row.kind, from, to)? {
                if !author_owns_format(&doc.doc_info, existing, author) {
                    return Err(invalid_format());
                }
                if end_marker {
                    // 빈 run은 자기 글자가 없어 HWPX 저장기가 표지에 담긴 최신 글자 모양을 사용한다.
                    for entry in &mut p.tracking.as_mut().unwrap().items {
                        if entry.pos == from {
                            match &mut entry.item {
                                TrackedItem::Begin { kind, change, mark }
                                | TrackedItem::End {
                                    kind, change, mark, ..
                                } if *kind == tc::CHAR_SHAPE && *change == existing => {
                                    *mark = hint;
                                }
                                _ => {}
                            }
                        }
                    }
                }
                amended.insert(existing);
                continue;
            }
            let writer = match author_id {
                Some(id) => id,
                None => *author_id.insert(author_record(&mut doc.doc_info, author)?),
            };
            let id = *records
                .entry((row.kind.code(), row.previous_shape_id))
                .or_insert_with(|| {
                    record_with_shape(
                        &mut doc.doc_info,
                        row.kind.code(),
                        writer,
                        date,
                        Some(row.previous_shape_id.into()),
                    )
                });
            let history = p.tracking.get_or_insert_with(Default::default);
            // 같은 위치에 끝나는 앞 마디의 표지는 새 시작 앞에 남긴다. 문단 모양 표지는 문단 전체를 감싼다.
            let begin = if row.kind == Kind::ParaShape {
                history.items.partition_point(|m| m.pos < from)
            } else {
                history.items.partition_point(|m| m.pos <= from)
            };
            history.items.insert(
                begin,
                TrackedAt {
                    pos: from,
                    item: TrackedItem::Begin {
                        kind: row.kind.code(),
                        change: id,
                        mark: hint,
                    },
                },
            );
            let end = if row.kind == Kind::ParaShape || end_marker {
                history.items.partition_point(|m| m.pos <= to)
            } else {
                history.items.partition_point(|m| m.pos < to)
            };
            history.items.insert(
                end,
                TrackedAt {
                    pos: to,
                    item: TrackedItem::End {
                        kind: row.kind.code(),
                        change: id,
                        mark: hint,
                        paraend: row.kind == Kind::ParaShape || end_marker,
                    },
                },
            );
            section.raw_stream = None;
        }
        if author_id.is_none() && amended.is_empty() {
            return Ok(());
        }
        if author_id.is_some() {
            doc.doc_info.raw_stream_dirty = true;
        }
        let original = self.install_review_document(doc, &[])?;
        // 기록의 모든 위치가 최초 모양이 된 경우에만 없앤다. 번호가 당겨지므로 뒤에서부터 결정한다.
        for id in amended.into_iter().rev() {
            let result = self.verified_format(id).and_then(|review| {
                if !review.complete {
                    return Err(invalid_format());
                }
                if review
                    .locations
                    .iter()
                    .all(|l| l.current == review.previous)
                {
                    self.decide_text_change(id, true)?;
                }
                Ok(())
            });
            if let Err(error) = result {
                self.swap_document(original);
                self.rebuild_derived_state();
                return Err(error);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DATE: &str = "2026-12-02T00:00:00Z";
    #[test]
    fn toolbar_format_changes_save_as_native_shapes_and_reject_to_original_values() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "한글 기록").unwrap();
        let p = &core.document.sections[0].paragraphs[0];
        let old_char = p.char_shape_id_at(0).unwrap();
        let old_para = p.para_shape_id;
        core.apply_char_format_native(0, 0, 0, 2, r#"{"fontSize":1800}"#)
            .unwrap();
        core.apply_para_format_native(0, 0, r#"{"lineSpacing":180}"#)
            .unwrap();
        let p = &core.document.sections[0].paragraphs[0];
        let new_char = p.char_shape_id_at(0).unwrap();
        let new_para = p.para_shape_id;
        let rows = json!([
            {"kind":"CharShape","sectionIndex":0,"paragraphIndex":0,"charOffset":0,"endCharOffset":2,"previousShapeId":old_char,"currentShapeId":new_char},
            {"kind":"ParaShape","sectionIndex":0,"paragraphIndex":0,"charOffset":0,"endCharOffset":0,"previousShapeId":old_para,"currentShapeId":new_para}
        ]);
        assert_ne!(old_char, new_char);
        assert_ne!(old_para, new_para);
        core.record_format_changes_json(&rows.to_string(), "검토자", DATE)
            .unwrap();
        assert!(core.verified_format(1).unwrap().complete);
        assert!(core.verified_format(2).unwrap().complete);
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
            let author = tc::author_records(&reopened.document.doc_info)
                .last()
                .unwrap();
            assert_eq!(tc::author_from_record(&author.data).unwrap().name, "검토자");
            assert_eq!(tc::change_records(&reopened.document.doc_info).count(), 2);
            let undo = reopened.save_snapshot_native();
            reopened.decide_text_change(2, false).unwrap();
            reopened.decide_text_change(1, false).unwrap();
            let p = &reopened.document.sections[0].paragraphs[0];
            assert_eq!(p.text, "한글 기록");
            assert_eq!(p.para_shape_id, old_para);
            assert_eq!(p.char_shape_id_at(0), Some(old_char));
            assert_eq!(p.char_shape_id_at(1), Some(old_char));
            assert_eq!(p.char_shape_id_at(2), Some(old_char));
            assert_eq!(tc::change_records(&reopened.document.doc_info).count(), 0);
            reopened.restore_snapshot_native(undo).unwrap();
            reopened.decide_text_change(2, true).unwrap();
            reopened.decide_text_change(1, true).unwrap();
            assert_eq!(
                reopened.document.sections[0].paragraphs[0].char_shape_id_at(0),
                Some(new_char)
            );
            assert_eq!(
                reopened.document.sections[0].paragraphs[0].para_shape_id,
                new_para
            );
        }
    }

    #[test]
    fn mismatched_second_format_leaves_no_first_record_or_author() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "서식").unwrap();
        let old = core.document.sections[0].paragraphs[0]
            .char_shape_id_at(0)
            .unwrap();
        core.apply_char_format_native(0, 0, 0, 2, r#"{"fontSize":1850}"#)
            .unwrap();
        let new = core.document.sections[0].paragraphs[0]
            .char_shape_id_at(0)
            .unwrap();
        let row = json!({"kind":"CharShape","sectionIndex":0,"paragraphIndex":0,"charOffset":0,"endCharOffset":2,"previousShapeId":old,"currentShapeId":new});
        let mut wrong = row.clone();
        wrong["paragraphIndex"] = json!(999999);
        assert!(core
            .record_format_changes_json(&json!([row, wrong]).to_string(), "미등록", DATE)
            .is_err());
        assert_eq!(tc::change_records(&core.document.doc_info).count(), 0);
        assert_eq!(tc::author_records(&core.document.doc_info).count(), 0);
    }
    #[test]
    fn consecutive_formatting_keeps_first_shape_and_removes_a_net_zero_change() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "한글 기록").unwrap();
        let get = |core: &DocumentCore| {
            core.document.sections[0].paragraphs[0]
                .char_shape_id_at(0)
                .unwrap()
        };
        let row = |prev, next| {
            json!([{"kind":"CharShape","sectionIndex":0,"paragraphIndex":0,"charOffset":0,"endCharOffset":2,"previousShapeId":prev,"currentShapeId":next}]).to_string()
        };
        let initial = get(&core);
        core.apply_char_format_native(0, 0, 0, 2, r#"{"bold":true}"#)
            .unwrap();
        let bold = get(&core);
        core.record_format_changes_json(&row(initial, bold), "작성자", DATE)
            .unwrap();
        core.apply_char_format_native(0, 0, 0, 2, r#"{"fontSize":1850}"#)
            .unwrap();
        let large = get(&core);
        assert!(core
            .record_format_changes_json(&row(bold, large), "다른 사람", DATE)
            .is_err());
        core.record_format_changes_json(&row(bold, large), "작성자", DATE)
            .unwrap();
        assert_eq!(tc::change_records(&core.document.doc_info).count(), 1);
        let review = core.verified_format(1).unwrap();
        assert_eq!(u32::from(review.previous), initial);
        assert_eq!(u32::from(review.locations[0].current), large);
        let mut reopened = DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
        reopened.decide_text_change(1, false).unwrap();
        assert_eq!(get(&reopened), initial);
        core.set_char_shape_id_native(0, 0, 0, 2, initial).unwrap();
        core.record_format_changes_json(&row(large, initial), "작성자", DATE)
            .unwrap();
        assert_eq!(tc::change_records(&core.document.doc_info).count(), 0);
        assert_eq!(get(&core), initial);
    }
    #[test]
    fn same_author_can_reformat_part_of_an_existing_change() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "글자모양확인").unwrap();
        let shape = |core: &DocumentCore, offset| {
            core.document.sections[0].paragraphs[0]
                .char_shape_id_at(offset)
                .unwrap()
        };
        let row = |start, end, previous, current| {
            json!([{"kind":"CharShape", "sectionIndex":0, "paragraphIndex":0,
                "charOffset":start, "endCharOffset":end,
                "previousShapeId":previous, "currentShapeId":current}])
            .to_string()
        };
        let initial = shape(&core, 1);
        core.apply_char_format_native(0, 0, 1, 5, r#"{"bold":true}"#)
            .unwrap();
        let bold = shape(&core, 1);
        core.record_format_changes_json(&row(1, 5, initial, bold), "작성자", DATE)
            .unwrap();
        core.apply_char_format_native(0, 0, 2, 4, r#"{"fontSize":2600}"#)
            .unwrap();
        let large = shape(&core, 2);
        let subset = row(2, 4, bold, large);
        assert!(core
            .record_format_changes_json(&subset, "다른 작성자", DATE)
            .is_err());
        core.record_format_changes_json(&subset, "작성자", DATE)
            .unwrap();
        assert_eq!(tc::change_records(&core.document.doc_info).count(), 1);
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
            let review = reopened.verified_format(1).unwrap();
            assert!(review.complete);
            assert_eq!(
                review
                    .locations
                    .iter()
                    .flat_map(|location| location.start..location.end)
                    .collect::<Vec<_>>(),
                [1, 2, 3, 4]
            );
            let p = &reopened.document.sections[0].paragraphs[0];
            assert_ne!(p.char_shape_id_at(1), p.char_shape_id_at(2));
            assert_eq!(p.char_shape_id_at(1), p.char_shape_id_at(4));
            assert_eq!(p.char_shape_id_at(2), p.char_shape_id_at(3));
            reopened.decide_text_change(1, false).unwrap();
            let p = &reopened.document.sections[0].paragraphs[0];
            let initial = p.char_shape_id_at(0).unwrap();
            assert!((0..6).all(|offset| p.char_shape_id_at(offset) == Some(initial)));
            assert_eq!(tc::change_records(&reopened.document.doc_info).count(), 0);
        }
    }

    #[test]
    fn full_selection_includes_the_empty_paragraph_end_between_texts() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "앞").unwrap();
        core.split_paragraph_native(0, 0, 1, None).unwrap();
        core.split_paragraph_native(0, 1, 0, None).unwrap();
        core.insert_text_native(0, 2, 0, "뒤").unwrap();
        let mut rows = Vec::new();
        let mut previous = Vec::new();
        for pi in 0..3 {
            let len = core.document.sections[0].paragraphs[pi].char_offsets.len();
            let old = core.document.sections[0].paragraphs[pi]
                .char_shape_id_at(0)
                .unwrap();
            core.apply_char_format_native(0, pi, 0, len, r#"{"bold":true}"#)
                .unwrap();
            let new = core.document.sections[0].paragraphs[pi]
                .char_shape_id_at(0)
                .unwrap();
            assert_ne!(old, new);
            previous.push(old);
            rows.push(json!({"kind":"CharShape","sectionIndex":0,"paragraphIndex":pi,"charOffset":0,"endCharOffset":len,"previousShapeId":old,"currentShapeId":new}));
        }
        core.record_format_changes_json(&json!(rows).to_string(), "작성자", DATE)
            .unwrap();
        let mut latest = Vec::new();
        for (pi, row) in rows.iter_mut().enumerate() {
            let len = core.document.sections[0].paragraphs[pi].char_offsets.len();
            core.apply_char_format_native(0, pi, 0, len, r#"{"fontSize":1800}"#)
                .unwrap();
            let current = core.document.sections[0].paragraphs[pi]
                .char_shape_id_at(0)
                .unwrap();
            row["previousShapeId"] = row["currentShapeId"].clone();
            row["currentShapeId"] = json!(current);
            latest.push(current);
        }
        core.record_format_changes_json(&json!(rows).to_string(), "작성자", DATE)
            .unwrap();
        for bytes in [
            core.export_hwpx_native().unwrap(),
            core.export_hwp_native().unwrap(),
        ] {
            let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
            let review = reopened.verified_format(1).unwrap();
            assert!(review.complete);
            assert!(review
                .locations
                .iter()
                .any(|l| l.paragraph == 1 && l.start == 0 && l.end == 0));
            let undo = reopened.save_snapshot_native();
            reopened.decide_text_change(1, true).unwrap();
            for (pi, expected) in latest.iter().enumerate() {
                assert_eq!(
                    reopened.document.sections[0].paragraphs[pi].char_shape_id_at(0),
                    Some(*expected)
                );
            }
            reopened.restore_snapshot_native(undo).unwrap();
            reopened.decide_text_change(1, false).unwrap();
            for (pi, old) in previous.iter().enumerate() {
                assert_eq!(
                    reopened.document.sections[0].paragraphs[pi].char_shape_id_at(0),
                    Some(*old)
                );
            }
        }
    }
}
