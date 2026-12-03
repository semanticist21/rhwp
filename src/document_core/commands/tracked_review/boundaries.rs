//! 실제 문단 나누기·합치기가 끝난 자리에 한글의 문단 끝 변경 표지를 붙인다.
use super::*;
use crate::model::paragraph::ParaMeta;

impl DocumentCore {
    /// 내가 방금 바꾼 한 문단 끝에서 반대 키를 누르면 변경을 한 번만 되돌린다.
    pub fn reverse_own_paragraph_boundary(
        &mut self,
        section: usize,
        parent: usize,
        path: &[(usize, usize, usize)],
        offset: usize,
        inserted: bool,
        author: &str,
    ) -> Result<bool, HwpError> {
        let p = self.code_paragraph_mut(section, parent, path)?;
        let Some(history) = p.tracking.as_ref() else {
            return Ok(false);
        };
        let pos = axis(p, offset);
        let kind = if inserted { tc::INSERT } else { tc::DELETE };
        if inserted
            && history.items.iter().any(|entry| {
                entry.pos == pos
                    && matches!(
                        entry.item,
                        TrackedItem::End {
                            kind: tc::CHAR_SHAPE | tc::PARA_SHAPE,
                            paraend: true,
                            ..
                        }
                    )
            })
        {
            return Err(HwpError::RenderError(
                "이 문단 끝의 서식 변경을 먼저 검토해 주세요.".into(),
            ));
        }
        let mut ids = history.items.iter().enumerate().filter_map(|(i, entry)| {
            if entry.pos != pos {
                return None;
            }
            if !inserted {
                if let Some((_, id)) =
                    tc::ParagraphTracking::reopened_paragraph_deletion(&history.items[i..])
                {
                    return Some(id);
                }
            }
            let items = &history.items[i..];
            let (pair_kind, change) = tc::ParagraphTracking::paragraph_end_pair(items)?;
            (pair_kind == kind
                && tc::ParagraphTracking::boundary_len(items) == if inserted { 2 } else { 3 })
            .then_some(change)
        });
        let Some(id) = ids.next() else {
            return Ok(false);
        };
        if ids.next().is_some()
            || !change_belongs_to(
                &self.document.doc_info,
                id,
                if inserted { "Insert" } else { "Delete" },
                author,
            )
        {
            return Err(HwpError::RenderError(
                "이 문단 끝의 변경을 검토 창에서 먼저 수락하거나 거절해 주세요.".into(),
            ));
        }
        self.decide_change(id, false, true)?;
        Ok(true)
    }

    /// 뒤 문단의 같은 자리에 붙은 삭제 원문보다 앞에 문단 끝 기록을 놓는다.
    pub fn record_boundary_before_merge(
        &mut self,
        section: usize,
        parent: usize,
        path: &[(usize, usize, usize)],
        offset: usize,
        author: &str,
        date: &str,
    ) -> Result<(), HwpError> {
        if self
            .code_paragraph_mut(section, parent, path)?
            .text
            .chars()
            .count()
            != offset
        {
            return Err(unsupported());
        }
        let mut next_path = path.to_vec();
        let next_parent = if let Some((_, _, index)) = next_path.last_mut() {
            *index = index.checked_add(1).ok_or_else(unsupported)?;
            parent
        } else {
            parent.checked_add(1).ok_or_else(unsupported)?
        };
        let next = self.code_paragraph_mut(section, next_parent, &next_path)?;
        if !plain_span(next, 0, 0)
            || next
                .controls
                .iter()
                .any(|c| matches!(c, Control::SectionDef(_) | Control::ColumnDef(_)))
        {
            return Err(unsupported());
        }
        let meta = next.capture_meta();
        self.record_paragraph_boundary(section, parent, path, offset, Some(meta), author, date)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_paragraph_boundary(
        &mut self,
        section: usize,
        parent: usize,
        path: &[(usize, usize, usize)],
        offset: usize,
        removed: Option<ParaMeta>,
        author: &str,
        date: &str,
    ) -> Result<(), HwpError> {
        let author = author.trim();
        if self.document.header.distribution
            || author.is_empty()
            || author.encode_utf16().count() > usize::from(u16::MAX)
            || iso_to_filetime(date).is_none()
            || tc::change_records(&self.document.doc_info).count() >= 0x00ff_fffe
        {
            return Err(unsupported());
        }
        for depth in 1..=path.len() {
            if self
                .resolve_cell_by_path(section, parent, &path[..depth])
                .is_ok_and(|cell| cell.cell_protect())
            {
                return Err(unsupported());
            }
        }
        let mut p = self.code_paragraph_mut(section, parent, path)?.clone();
        if !plain_span(&p, offset, offset)
            || (removed.is_none() && offset != p.text.chars().count())
        {
            return Err(unsupported());
        }
        let pos = axis(&p, offset);
        let items = &mut p.tracking.get_or_insert_with(Default::default).items;
        let index = items.partition_point(|entry| entry.pos <= pos);
        // 변경을 기록하며 이미 삽입된 문단 끝을 지우면 일반 합치기가 같은 자리의 빈 쌍을 남긴다.
        // 기존 검토자의 제안을 먼저 판정할 수 있도록 호출 스냅샷이 합치기를 되돌린다.
        let previous_boundary = removed.is_some() && items.windows(2).any(|pair| pair[0].pos == pos && pair[1].pos == pos &&
            matches!((&pair[0].item,&pair[1].item),(TrackedItem::Begin{kind:tc::INSERT,change:a,..},TrackedItem::End{kind:tc::INSERT,change:b,..}) if a==b));
        if previous_boundary || covered_by_other(&items[..index], 0) {
            return Err(unsupported());
        }
        let kind = if removed.is_some() {
            tc::DELETE
        } else {
            tc::INSERT
        };
        let info = &mut self.document.doc_info;
        let author_id = author_record(info, author)?;
        let id = record(info, kind, author_id, date);
        let mut pair = markers(kind, id, pos, pos);
        if let TrackedItem::End { paraend, .. } = &mut pair[1].item {
            *paraend = true;
        }
        let head = removed.map(|meta| {
            let mut next = Paragraph::default();
            next.apply_meta(meta);
            if next.raw_header_extra.len() < 12 {
                next.raw_header_extra.resize(12, 0);
            }
            next.raw_header_extra[10] |= 1;
            TrackedAt {
                pos,
                item: TrackedItem::Break(Box::new(next)),
            }
        });
        items.splice(index..index, pair.into_iter().chain(head));
        info.raw_stream_dirty = true;
        self.finish_recorded_text(section, parent, path, p)
    }
}

/// 한 글자도 덮지 않고 문단 끝 하나만 덮는 표지 쌍만 구조 편집으로 처리한다.
pub(super) fn resolve(
    paragraphs: &mut Vec<Paragraph>,
    id: u32,
    kind: u8,
    accept: bool,
) -> Result<usize, HwpError> {
    let mut count = 0;
    for index in (0..paragraphs.len()).rev() {
        loop {
            let p = &paragraphs[index];
            let Some(history) = p.tracking.as_ref() else {
                break;
            };
            let Some((i, marker_count, deleted_end_shape)) = history
                .items
                .windows(2)
                .enumerate()
                .rev()
                .find_map(|(i, items)| {
                    if kind == tc::DELETE {
                        if let Some((fragment, change)) =
                            tc::ParagraphTracking::reopened_paragraph_deletion(items)
                        {
                            if change == id {
                                return Some((i, 1, fragment.char_shape_id_at(0)));
                            }
                        }
                    }
                    (tc::ParagraphTracking::paragraph_end_pair(items) == Some((kind, id)))
                        .then_some((i, 2, None))
                })
            else {
                break;
            };
            let pos = history.items[i].pos;
            let char_index = p.utf16_pos_to_char_idx(pos);
            if axis(p, char_index) != pos || covered_by_other(&history.items[..i], id) {
                return Err(unsupported());
            }
            if kind == tc::INSERT {
                if index + 1 >= paragraphs.len()
                    || char_index != p.text.chars().count()
                    || (!accept
                        && (paragraphs[index + 1]
                            .controls
                            .iter()
                            .any(|c| matches!(c, Control::SectionDef(_) | Control::ColumnDef(_)))
                            || !plain_span(p, char_index, char_index)
                            || !plain_span(&paragraphs[index + 1], 0, 0)))
                {
                    return Err(unsupported());
                }
                paragraphs[index]
                    .tracking
                    .as_mut()
                    .unwrap()
                    .items
                    .drain(i..i + 2);
                if !accept {
                    let right = paragraphs.remove(index + 1);
                    paragraphs[index].merge_from(&right);
                }
            } else if kind == tc::DELETE {
                let boundary = i + marker_count;
                let Some(TrackedAt {
                    pos: next_pos,
                    item: TrackedItem::Break(head),
                }) = history.items.get(boundary)
                else {
                    return Err(unsupported());
                };
                if *next_pos != pos || (!accept && !plain_span(p, char_index, char_index)) {
                    return Err(unsupported());
                }
                let mut meta = head.capture_meta();
                if let Some(flag) = meta.raw_header_extra.get_mut(10) {
                    *flag &= !1;
                }
                let split = p.control_text_positions();
                // 실제 분할은 글자와 인라인 개체가 함께 쓰는 캐럿 축을 받는다.
                let split = char_index
                    + p.controls
                        .iter()
                        .zip(split)
                        .filter(|(ctrl, at)| {
                            *at < char_index && Paragraph::occupies_split_slot(ctrl)
                        })
                        .count();
                let following_start = boundary + 1;
                if accept
                    && history.items[following_start..]
                        .iter()
                        .take_while(|entry| !matches!(entry.item, TrackedItem::Break(_)))
                        .any(|entry| {
                            matches!(
                                entry.item,
                                TrackedItem::Begin {
                                    kind: tc::PARA_SHAPE,
                                    ..
                                }
                            )
                        })
                {
                    return Err(HwpError::RenderError(
                        "뒤 문단의 서식 변경을 먼저 수락하거나 거절해 주세요.".into(),
                    ));
                }
                if !accept
                    && (history.items[..i].iter().any(|m| m.pos > pos)
                        || history.items[following_start..].iter().any(|m| m.pos < pos))
                {
                    return Err(unsupported());
                }
                let p = &mut paragraphs[index];
                if accept {
                    p.tracking.as_mut().unwrap().items.drain(i..following_start);
                } else {
                    // 경계에 겹친 양쪽의 숨은 원문은 보이는 글자 위치가 같다. 원래 저장 순서로 나눈다.
                    let mut left = p.tracking.take().unwrap();
                    let mut following = left.items.split_off(following_start);
                    left.items.truncate(i);
                    for item in &mut following {
                        item.pos -= pos;
                    }
                    let mut right = p.split_at(split);
                    if let Some(char_shape_id) = deleted_end_shape {
                        if p.char_shape_id_at(char_index) != Some(char_shape_id) {
                            // 문단 끝에만 붙어 있던 서식을 뒤 문단의 첫 글자와 섞지 않는다.
                            let at = axis(p, char_index);
                            p.char_shapes.retain(|shape| shape.start_pos < at);
                            p.char_shapes.push(crate::model::paragraph::CharShapeRef {
                                start_pos: at,
                                char_shape_id,
                            });
                        }
                    }
                    right.apply_meta(meta);
                    p.tracking = (!left.items.is_empty()).then_some(left);
                    right.tracking = (!following.is_empty()).then(|| {
                        Box::new(tc::ParagraphTracking {
                            items: following,
                            ..Default::default()
                        })
                    });
                    paragraphs.insert(index + 1, right);
                }
            } else {
                return Err(unsupported());
            }
            if paragraphs[index]
                .tracking
                .as_ref()
                .is_some_and(|t| t.items.is_empty())
            {
                paragraphs[index].tracking = None;
            }
            paragraphs[index].invalidate_layout_inputs();
            count += 1;
        }
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraph_boundaries_preserve_hancom_empty_format_run_at_enter() {
        let mut p = Paragraph::new_empty();
        let mut marks = markers(tc::CHAR_SHAPE, 196, 0, 0);
        if let TrackedItem::End { paraend, .. } = &mut marks[1].item {
            *paraend = true;
        }
        p.tracking.get_or_insert_with(Default::default).items = Vec::from(marks);
        let right = p.split_at(0);
        assert!(p.tracking.as_ref().is_none_or(|t| t.items.is_empty()));
        let history = right.tracking.unwrap();
        assert_eq!(tc::ParagraphTracking::boundary_len(&history.items), 2);
        assert!(matches!(
            history.items[0].item,
            TrackedItem::Begin {
                kind: tc::CHAR_SHAPE,
                change: 196,
                ..
            }
        ));
    }
    #[test]
    fn paragraph_boundaries_reverse_only_the_single_change_owned_by_the_typist() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.document.sections[0].paragraphs[0].insert_text_at(0, "원고끝");
        core.split_paragraph_native(0, 0, 2, None).unwrap();
        core.record_paragraph_boundary(0, 0, &[], 2, None, "검토자", "2026-12-02T06:15:00Z")
            .unwrap();
        assert!(core
            .reverse_own_paragraph_boundary(0, 0, &[], 2, true, "다른 사람")
            .is_err());
        assert_eq!(core.document.sections[0].paragraphs.len(), 2);
        assert!(core
            .reverse_own_paragraph_boundary(0, 0, &[], 2, true, "검토자")
            .unwrap());
        assert_eq!(core.document.sections[0].paragraphs[0].text, "원고끝");
        assert_eq!(tc::change_records(&core.document.doc_info).count(), 0);
    }

    #[test]
    fn paragraph_boundaries_move_together_when_typing_splitting_and_merging() {
        use crate::model::track_change::ParagraphTracking;
        let mut items = markers(tc::DELETE, 1, 2, 2);
        if let TrackedItem::End { paraend, .. } = &mut items[1].item {
            *paraend = true;
        }
        let mut history = ParagraphTracking {
            items: Vec::from(items),
            ..Default::default()
        };
        history.items.push(TrackedAt {
            pos: 2,
            item: TrackedItem::Break(Box::default()),
        });
        history.insert(2, 3);
        assert_eq!(
            history.items.iter().map(|t| t.pos).collect::<Vec<_>>(),
            [5, 5, 5]
        );
        let right = history.split(5).unwrap();
        assert!(history.items.is_empty());
        assert_eq!(ParagraphTracking::boundary_len(&right.items), 3);
        history.append(Some(&right), 5);
        history.append(None, 5);
        assert_eq!(ParagraphTracking::boundary_len(&history.items), 3);
        history.append(None, 12);
        assert_eq!(ParagraphTracking::boundary_len(&history.items), 3);
    }

    #[test]
    fn paragraph_boundaries_keep_deleted_text_on_its_original_side_after_merge() {
        let date = "2026-12-02T00:00:00Z";
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "하나둘셋").unwrap();
        core.split_paragraph_native(0, 0, 2, None).unwrap();
        core.record_text_edit(0, 0, &[], 1, 2, "", "검토자", date, true)
            .unwrap();
        core.record_text_edit(0, 1, &[], 0, 1, "", "검토자", date, true)
            .unwrap();
        core.record_boundary_before_merge(0, 0, &[], 1, "검토자", date)
            .unwrap();
        core.merge_paragraph_native(0, 1).unwrap();
        assert_eq!(core.document.sections[0].paragraphs[0].text, "하셋");
        for (format, bytes) in [
            ("HWPX", core.export_hwpx_native().unwrap()),
            ("HWP", core.export_hwp_native().unwrap()),
        ] {
            // 각 결정을 마치면 그 뒤에 있던 기록 번호가 하나씩 당겨진다.
            for order in [[3, 2, 1], [2, 1, 1]] {
                let mut copy = DocumentCore::from_bytes(&bytes).unwrap();
                for id in order {
                    copy.decide_text_change(id, false).unwrap_or_else(|error| {
                        panic!("format={format} order={order:?} id={id}: {error}")
                    });
                }
                let lines = copy.document.sections[0]
                    .paragraphs
                    .iter()
                    .map(|p| p.text.as_str())
                    .collect::<Vec<_>>();
                assert_eq!(lines, ["하나", "둘셋"], "format={format} order={order:?}");
            }
        }
    }

    #[test]
    fn multiple_paragraph_deletions_and_composed_replacements_stay_reviewable_in_hwp() {
        let date = "2026-12-02T06:15:00Z";
        let author = "검토자";
        let original = "하나\n둘이\n셋끝";
        for in_cell in [false, true] {
            for (replacement, edited, count) in [("", "하끝", 5), ("한", "하한끝", 6)] {
                let mut core = DocumentCore::new_empty();
                core.create_blank_document_native().unwrap();
                let (parent, control) = if in_cell {
                    let table: serde_json::Value =
                        serde_json::from_str(&core.create_table_native(0, 0, 0, 1, 1).unwrap())
                            .unwrap();
                    (
                        table["paraIdx"].as_u64().unwrap() as usize,
                        table["controlIdx"].as_u64().unwrap() as usize,
                    )
                } else {
                    (0, 0)
                };
                let scope = |index| {
                    if in_cell {
                        (parent, vec![(control, 0, index)])
                    } else {
                        (index, Vec::new())
                    }
                };
                let lines = |doc: &DocumentCore| {
                    let paragraphs = if in_cell {
                        &doc.resolve_cell_by_path(0, parent, &[(control, 0, 0)])
                            .unwrap()
                            .paragraphs
                    } else {
                        &doc.document.sections[0].paragraphs
                    };
                    paragraphs
                        .iter()
                        .map(|p| p.text.as_str())
                        .collect::<Vec<_>>()
                        .join("\n")
                };
                for (index, text) in original.split('\n').enumerate() {
                    let (para, path) = scope(index);
                    core.code_paragraph_mut(0, para, &path)
                        .unwrap()
                        .insert_text_at(0, text);
                    if index < 2 {
                        if in_cell {
                            core.split_paragraph_in_cell_by_path(0, para, &path, 2, None)
                                .unwrap();
                        } else {
                            core.split_paragraph_native(0, para, 2, None).unwrap();
                        }
                    }
                }
                // 세 문단에 걸친 선택을 지우거나 조합 입력으로 덮을 때 앱이 기록하는 순서다.
                for (index, from, to, text) in
                    [(0, 1, 2, replacement), (1, 0, 2, ""), (2, 0, 1, "")]
                {
                    let (para, path) = scope(index);
                    core.record_text_edit(0, para, &path, from, to, text, author, date, true)
                        .unwrap();
                }
                for (index, offset) in [(1, 0), (0, 1 + replacement.chars().count())] {
                    let (para, path) = scope(index);
                    core.record_boundary_before_merge(0, para, &path, offset, author, date)
                        .unwrap();
                    let (next, next_path) = scope(index + 1);
                    if in_cell {
                        core.merge_paragraph_in_cell_by_path(0, next, &next_path)
                            .unwrap();
                    } else {
                        core.merge_paragraph_native(0, next).unwrap();
                    }
                }
                assert_eq!(lines(&core), edited);
                let hwp = core.export_hwp_native().unwrap();
                for accept in [true, false] {
                    let mut reopened = DocumentCore::from_bytes(&hwp).unwrap();
                    assert_eq!(lines(&reopened), edited);
                    assert_eq!(
                        tc::change_records(&reopened.document.doc_info).count(),
                        count
                    );
                    for id in (1..=count as u32).rev() {
                        reopened.decide_text_change(id, accept).unwrap_or_else(|error| {
                            panic!("in_cell={in_cell} replacement={replacement:?} accept={accept} id={id}: {error}")
                        });
                    }
                    assert_eq!(lines(&reopened), if accept { edited } else { original });
                    assert!(!tc::has_changes(&reopened.document.doc_info));
                }
            }
        }
    }

    #[test]
    fn paragraph_boundaries_keep_the_right_paragraph_format_review_actionable() {
        let date = "2026-12-02T06:15:00Z";
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "앞문단뒤문단").unwrap();
        core.split_paragraph_native(0, 0, 3, None).unwrap();
        let previous = core.document.sections[0].paragraphs[1].para_shape_id;
        core.apply_para_format_native(0, 1, r#"{"lineSpacing":200}"#)
            .unwrap();
        let current = core.document.sections[0].paragraphs[1].para_shape_id;
        let rows = serde_json::json!([{"kind":"ParaShape","sectionIndex":0,"paragraphIndex":1,"charOffset":0,"endCharOffset":0,"previousShapeId":previous,"currentShapeId":current}]);
        core.record_format_changes_json(&rows.to_string(), "작성자", date)
            .unwrap();
        core.record_boundary_before_merge(0, 0, &[], 3, "작성자", date)
            .unwrap();
        core.merge_paragraph_native(0, 1).unwrap();

        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
            let format_review = reopened.format_change_review_json(1).unwrap();
            let format = serde_json::from_str::<serde_json::Value>(&format_review).unwrap();
            assert_eq!(format["canDecide"], true);
            let before = reopened.export_hwpx_native().unwrap();
            let error = reopened.decide_text_change(2, true).unwrap_err();
            assert!(error.to_string().contains("뒤 문단의 서식 변경"));
            assert_eq!(reopened.export_hwpx_native().unwrap(), before);
            assert_eq!(
                reopened.format_change_review_json(1).unwrap(),
                format_review
            );

            reopened.decide_text_change(2, false).unwrap();
            let ps = &reopened.document.sections[0].paragraphs;
            assert_eq!(
                (ps[0].text.as_str(), ps[1].text.as_str()),
                ("앞문단", "뒤문단")
            );
            assert_eq!(ps[1].para_shape_id, current);
            reopened.decide_text_change(1, false).unwrap();
            assert_eq!(
                reopened.document.sections[0].paragraphs[1].para_shape_id,
                previous
            );

            let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
            reopened.decide_text_change(1, true).unwrap();
            reopened.decide_text_change(1, true).unwrap();
            let ps = &reopened.document.sections[0].paragraphs;
            assert_eq!(ps.len(), 1);
            assert_eq!(ps[0].text, "앞문단뒤문단");
        }
    }

    #[test]
    fn paragraph_boundaries_review_after_hwp_and_hwpx_roundtrip() {
        for hwp in [true, false] {
            for inserted in [true, false] {
                for accept in [true, false] {
                    let mut core = DocumentCore::new_empty();
                    core.create_blank_document_native().unwrap();
                    core.document.sections[0].paragraphs[0].insert_text_at(0, "원🔎끝");
                    core.split_paragraph_native(0, 0, 2, None).unwrap();
                    if inserted {
                        core.record_paragraph_boundary(
                            0,
                            0,
                            &[],
                            2,
                            None,
                            "검토자",
                            "2026-12-02T06:15:00Z",
                        )
                        .unwrap();
                    } else {
                        core.record_boundary_before_merge(
                            0,
                            0,
                            &[],
                            2,
                            "검토자",
                            "2026-12-02T06:15:00Z",
                        )
                        .unwrap();
                        core.merge_paragraph_native(0, 1).unwrap();
                    }
                    let reopen = |core: &mut DocumentCore| {
                        let doc = if hwp {
                            crate::parser::parse_hwp(
                                &crate::serializer::serialize_document(&core.document).unwrap(),
                            )
                            .unwrap()
                        } else {
                            crate::parser::hwpx::parse_hwpx(
                                &crate::serializer::hwpx::serialize_hwpx(&core.document).unwrap(),
                            )
                            .unwrap()
                        };
                        core.set_document(doc);
                    };
                    reopen(&mut core);
                    if !inserted && !accept {
                        assert!(core
                            .reverse_own_paragraph_boundary(0, 0, &[], 2, false, "다른 작성자")
                            .is_err());
                        // 경계 좌표에서 일반 글을 입력한 후에도 삭제 표지와 문단 머리가 같이 움직인다.
                        core.insert_text_native(0, 0, 2, "추가").unwrap();
                        reopen(&mut core);
                        assert!(core
                            .reverse_own_paragraph_boundary(0, 0, &[], 4, false, "검토자")
                            .unwrap());
                    } else {
                        core.decide_text_change(1, accept).unwrap_or_else(|e| {
                            panic!("hwp={hwp} inserted={inserted} accept={accept}: {e}")
                        });
                    }
                    reopen(&mut core);
                    let lines: Vec<_> = core.document.sections[0]
                        .paragraphs
                        .iter()
                        .map(|p| p.text.as_str())
                        .collect();
                    let expected = match (inserted, accept) {
                        (false, false) => vec!["원🔎추가", "끝"],
                        (true, true) => vec!["원🔎", "끝"],
                        _ => vec!["원🔎끝"],
                    };
                    assert_eq!(
                        lines, expected,
                        "hwp={hwp} inserted={inserted} accept={accept}"
                    );
                    assert_eq!(tc::change_records(&core.document.doc_info).count(), 0);
                }
            }
        }
    }
}
