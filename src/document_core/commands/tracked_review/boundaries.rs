//! 실제 문단 나누기·합치기가 끝난 자리에 한글의 문단 끝 변경 표지를 붙인다.
use super::*;
use crate::model::paragraph::ParaMeta;

impl DocumentCore {
    /// 내가 방금 바꾼 문단 끝에서 반대 키를 누르면 변경을 한 번만 되돌린다. 여러 문단에 걸쳐 지운 자리에는 지운
    /// 문단 끝이 여럿 모이므로 마지막 것을 되살린다. 남은 뒤 글이 제 문단 모양으로 새 줄에 선다.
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
        // 표·각주 앞뒤는 글자 인덱스가 같아도 캐럿 한 칸만큼 떨어져 있다.
        // 반대로 필드와 떠 있는 개체의 슬롯은 캐럿을 한 칸도 차지하지 않는다.
        let inline: Vec<u32> = p
            .controls
            .iter()
            .zip(p.control_utf16_positions())
            .filter_map(|(control, pos)| control.is_logical_inline().then_some(pos))
            .collect();
        let at_caret = |pos: u32| {
            p.char_offsets.partition_point(|&at| at < pos)
                + inline.iter().filter(|&&at| at < pos).count()
                == offset
        };
        let kind = if inserted { tc::INSERT } else { tc::DELETE };
        let ids = history.items.iter().enumerate().filter_map(|(i, entry)| {
            if !at_caret(entry.pos) {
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
        let ids: Vec<u32> = ids.collect();
        if ids.is_empty() {
            return Ok(false);
        }
        if inserted
            && history.items.iter().any(|entry| {
                at_caret(entry.pos)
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
        let kind = if inserted { "Insert" } else { "Delete" };
        let info = &self.document.doc_info;
        let Some(id) = ids
            .into_iter()
            .rev()
            .find(|&id| change_belongs_to(info, id, kind, author))
        else {
            return Err(HwpError::RenderError(
                "이 문단 끝의 변경을 검토 창에서 먼저 수락하거나 거절해 주세요.".into(),
            ));
        };
        if !inserted {
            if let Some(shape) = self.joined_shape_change(section, parent, path, id)? {
                self.decide_change(shape, false, true)?;
            }
        } else {
            // 지운 문단 끝을 지닌 뒤 문단은 이어도 제 마지막 저장 문단의 모양으로 보인다.
            let date = tc::change_records(&self.document.doc_info)
                .nth(id as usize - 1)
                .and_then(|r| tc::change_attrs_from_record(&r.data))
                .ok_or_else(unsupported)?
                .date;
            let front = self.code_paragraph_mut(section, parent, path)?;
            let front_shape = front.para_shape_id;
            let (next_parent, next_path) = following(parent, path)?;
            let joined = (self.code_paragraph_mut(section, next_parent, &next_path))
                .is_ok_and(|p| joined_first_shape(p).is_some());
            if joined {
                self.show_shape(section, next_parent, &next_path, front_shape, author, &date)?;
            }
        }
        self.decide_change(id, false, true)?;
        Ok(true)
    }

    /// 문단 끝 삭제(`id`)가 뒤 문단을 앞 문단의 모양에 맞추며 함께 남긴 문단 모양 기록의 번호. 같은 사람이 같은 때
    /// 바로 이어 남긴다.
    fn joined_shape_change(
        &mut self,
        section: usize,
        parent: usize,
        path: &[(usize, usize, usize)],
        id: u32,
    ) -> Result<Option<u32>, HwpError> {
        if !self.made_by_join(id + 1) {
            return Ok(None);
        }
        let p = self.code_paragraph_mut(section, parent, path)?;
        let items = p.tracking.as_ref().map_or(&[][..], |t| &t.items);
        let has = |t: &TrackedAt, id: u32| match &t.item {
            TrackedItem::Hidden(inner) => has_target(inner, id),
            item => target(item, id),
        };
        // 저장 문단마다 여는 경계에서 끊는다. 지운 끝은 앞 저장 문단에, 기록은 그 뒤 저장 문단 하나에 있다.
        let stored: Vec<&[TrackedAt]> = items
            .split_inclusive(|t| matches!(t.item, TrackedItem::Break(_)))
            .collect();
        let holders = |id: u32| -> Vec<usize> {
            (0..stored.len())
                .filter(|&at| stored[at].iter().any(|t| has(t, id)))
                .collect()
        };
        let paired = matches!(
            (holders(id).as_slice(), holders(id + 1).as_slice()),
            ([.., front], [behind]) if front < behind
        );
        Ok(paired.then_some(id + 1))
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
        let (next_parent, next_path) = following(parent, path)?;
        let front_shape = self
            .code_paragraph_mut(section, parent, path)?
            .para_shape_id;
        let mut next = (self.code_paragraph_mut(section, next_parent, &next_path)?).clone();
        if !paragraph_edge(&next, 0)
            || next
                .controls
                .iter()
                .any(|c| matches!(c, Control::SectionDef(_) | Control::ColumnDef(_)))
        {
            return Err(unsupported());
        }
        // 이은 문단은 살아남은 마지막 문단 끝의 모양으로 보인다. 앞 문단의 모양을 지키려고 한컴처럼 마지막 문단을 앞
        // 문단의 모양에 맞추고 문단 모양 변경으로 남긴다. 거절하면 그 문단의 제 모양이 돌아온다. 사람이 바꾼 문단 모양이
        // 이미 기록된 문단은 그대로 둔다. 기록은 바꾸기 전 모양만 지니므로 맞추면 바꾼 모양을 되찾을 수 없다.
        let shape = match next.visible_shape_change() {
            Some(change) if !self.made_by_join(change) => next.para_shape_id,
            _ => front_shape,
        };
        next.set_visible_shape(shape);
        let mut meta = next.capture_meta();
        // 뒤 문단도 숨은 경계로 이은 문단이면 이 경계가 여는 것은 그 첫 저장 문단이다.
        (meta.para_shape_id, meta.style_id) = next.stored_format(None);
        self.record_paragraph_boundary(section, parent, path, offset, Some(meta), author, date)?;
        self.show_shape(section, next_parent, &next_path, shape, author, date)
    }

    /// 문단 모양 변경 `shape`가 문단 끝을 지우며 함께 남긴 것인지. 같은 사람이 같은 때 삭제 바로 뒤에 남긴다.
    fn made_by_join(&self, shape: u32) -> bool {
        let attrs = |id: u32| {
            tc::change_records(&self.document.doc_info)
                .nth(id.checked_sub(1)? as usize)
                .and_then(|r| tc::change_attrs_from_record(&r.data))
        };
        let deletion = shape.checked_sub(1).and_then(attrs);
        matches!((deletion, attrs(shape)), (Some(d), Some(s))
            if d.kind == "Delete" && s.kind == "ParaShape" && (d.author_id, &d.date) == (s.author_id, &s.date))
    }

    /// 문단을 `shape` 모양으로 보이고 문단 모양 변경으로 남긴다. 이미 그 모양이면 아무것도 하지 않는다.
    fn show_shape(
        &mut self,
        section: usize,
        parent: usize,
        path: &[(usize, usize, usize)],
        shape: u16,
        author: &str,
        date: &str,
    ) -> Result<(), HwpError> {
        let mut p = self.code_paragraph_mut(section, parent, path)?.clone();
        let own = p.para_shape_id;
        if own == shape {
            return Ok(());
        }
        p.set_visible_shape(shape);
        let info = &mut self.document.doc_info;
        let author = author_record(info, author.trim())?;
        p.record_visible_shape(|| {
            record_with_shape(info, tc::PARA_SHAPE, author, date, Some(own.into()))
        });
        self.finish_recorded_text(section, parent, path, p)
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
        let inserted = removed.is_none();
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
        let len = p.text.chars().count();
        let pos = if offset == len && paragraph_edge(&p, offset) {
            // 메모 끝 표지나 개체 슬롯이 마지막 글자 뒤에 있어도 문단 끝은 그 뒤다.
            p.stream_len()
        } else if removed.is_some() && offset < len && plain_span(&p, offset, offset) {
            axis(&p, offset)
        } else {
            return Err(unsupported());
        };
        let items = &mut p.tracking.get_or_insert_with(Default::default).items;
        let index = items.partition_point(|entry| entry.pos <= pos);
        // 변경을 기록하며 이미 삽입된 문단 끝을 지우면 일반 합치기가 같은 자리의 빈 쌍을 남긴다.
        // 기존 검토자의 제안을 먼저 판정할 수 있도록 호출 스냅샷이 합치기를 되돌린다.
        let previous_boundary = removed.is_some() && items.windows(2).any(|pair| pair[0].pos == pos && pair[1].pos == pos &&
            matches!((&pair[0].item,&pair[1].item),(TrackedItem::Begin{kind:tc::INSERT,change:a,..},TrackedItem::End{kind:tc::INSERT,change:b,..}) if a==b));
        if previous_boundary || !tc::open_ranges(&items[..index]).is_empty() {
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
        let removed = head.as_ref().and_then(|head| match &head.item {
            TrackedItem::Break(next) => Some((next.para_shape_id, next.style_id)),
            _ => None,
        });
        items.splice(index..index, pair.into_iter().chain(head));
        if let Some(format) = removed {
            p.join_stored_format(index + 2, format);
        }
        info.raw_stream_dirty = true;
        let split = p.split_tail.map(|tail| tail.own.0);
        self.finish_recorded_text(section, parent, path, p)?;
        if inserted {
            // 붙인 문단이 지운 문단 끝을 지닌 글과 이어졌으면 첫 저장 문단만 붙인 모양이다. 기록하지 않을 때처럼 이은
            // 문단이 그 모양으로 보이게 한다. 그런 문단을 가운데서 나눈 뒤쪽은 보이던 모양을 그대로 쓴다.
            let (next_parent, next_path) = following(parent, path)?;
            let pasted = (self.code_paragraph_mut(section, next_parent, &next_path))
                .ok()
                .and_then(|next| joined_first_shape(next))
                .filter(|&shape| split != Some(shape));
            if let Some(shape) = pasted {
                self.show_shape(section, next_parent, &next_path, shape, author, date)?;
            }
        }
        Ok(())
    }
}

/// 바로 뒤 문단의 자리.
#[allow(clippy::type_complexity)]
fn following(
    parent: usize,
    path: &[(usize, usize, usize)],
) -> Result<(usize, Vec<(usize, usize, usize)>), HwpError> {
    let mut path = path.to_vec();
    let Some((_, _, index)) = path.last_mut() else {
        return Ok((parent.checked_add(1).ok_or_else(unsupported)?, path));
    };
    *index = index.checked_add(1).ok_or_else(unsupported)?;
    Ok((parent, path))
}

/// 숨은 문단 끝으로 이은 문단의 첫 저장 문단이 지닌 문단 모양. 보이는 모양은 마지막 저장 문단의 것이다.
fn joined_first_shape(p: &Paragraph) -> Option<u16> {
    Some(p.tracking.as_ref()?.first_format?.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paragraph_boundaries_keep_the_note_on_its_side_and_only_reverse_at_the_seam() {
        for note_on_left in [false, true] {
            let mut core = DocumentCore::new_empty();
            core.create_blank_document_native().unwrap();
            core.document.sections[0].paragraphs[0].insert_text_at(0, "앞🔎뒤글");
            core.split_paragraph_native(0, 0, 2, None).unwrap();
            let (para, at) = if note_on_left { (0, 2) } else { (1, 0) };
            core.insert_footnote_native(0, para, at).unwrap();
            core.record_boundary_before_merge(0, 0, &[], 2, "검토자", "2026-12-02T06:15:00Z")
                .unwrap();
            core.merge_paragraph_native(0, 1).unwrap();
            for bytes in [
                core.export_hwp_native().unwrap(),
                core.export_hwpx_native().unwrap(),
            ] {
                let mut reverse = DocumentCore::from_bytes(&bytes).unwrap();
                let (seam, other) = if note_on_left { (3, 2) } else { (2, 3) };
                assert!(!reverse
                    .reverse_own_paragraph_boundary(0, 0, &[], other, false, "검토자")
                    .unwrap());
                assert!(reverse
                    .reverse_own_paragraph_boundary(0, 0, &[], seam, false, "검토자")
                    .unwrap());
                for accept in [true, false] {
                    let mut copy = DocumentCore::from_bytes(&bytes).unwrap();
                    copy.decide_text_change(1, accept).unwrap();
                    let ps = &copy.document.sections[0].paragraphs;
                    assert_eq!(ps.len(), if accept { 1 } else { 2 });
                    assert_eq!(
                        ps.iter().map(|p| p.text.as_str()).collect::<String>(),
                        "앞🔎뒤글"
                    );
                    let host = &ps[if accept { 0 } else { para }];
                    let index = host
                        .controls
                        .iter()
                        .position(|c| matches!(c, Control::Footnote(_)))
                        .unwrap();
                    assert_eq!(
                        host.control_edit_positions()[index],
                        if accept { 2 } else { at }
                    );
                }
            }
        }
    }

    #[test]
    fn paragraph_boundaries_keep_closed_fields_on_each_side() {
        for memo_first in [true, false] {
            let mut core = DocumentCore::new_empty();
            core.create_blank_document_native().unwrap();
            core.document.sections[0].paragraphs[0].insert_text_at(0, "앞🔎뒤글");
            core.split_paragraph_native(0, 0, 2, None).unwrap();
            let (memo_para, start, click_at) = if memo_first { (0, 1, 0) } else { (1, 0, 2) };
            core.insert_memo_json_native(
                0,
                memo_para,
                start,
                start + 1,
                r#"{"author":"저자","text":"메모"}"#,
            )
            .unwrap();
            core.insert_click_here_field_at(0, 1 - memo_para, click_at, "안내", "", "이름", true)
                .unwrap();
            core.record_boundary_before_merge(0, 0, &[], 2, "검토자", "2026-12-02T06:15:00Z")
                .unwrap();
            core.merge_paragraph_native(0, 1).unwrap();
            for (format, bytes) in [
                ("HWPX", core.export_hwpx_native().unwrap()),
                ("HWP", core.export_hwp_native().unwrap()),
            ] {
                for accept in [true, false] {
                    let mut copy = DocumentCore::from_bytes(&bytes).unwrap();
                    copy.decide_text_change(1, accept).unwrap_or_else(|error| {
                        panic!("{format} memo_first={memo_first} accept={accept}: {error}")
                    });
                    let ps = &copy.document.sections[0].paragraphs;
                    assert_eq!(ps.len(), if accept { 1 } else { 2 });
                    assert_eq!(
                        ps.iter().map(|p| p.text.as_str()).collect::<String>(),
                        "앞🔎뒤글"
                    );
                    assert_eq!(
                        ps[0].field_ranges.len(),
                        if accept { 2 } else { 1 },
                        "{format} memo_first={memo_first} accept={accept}"
                    );
                    if !accept {
                        assert_eq!(ps[1].field_ranges.len(), 1);
                        assert_eq!(ps[memo_para].field_ranges[0].start_char_idx, start);
                        assert_eq!(ps[1 - memo_para].field_ranges[0].start_char_idx, click_at);
                    }
                }
                let mut reversed = DocumentCore::from_bytes(&bytes).unwrap();
                assert!(reversed
                    .reverse_own_paragraph_boundary(0, 0, &[], 2, false, "검토자")
                    .unwrap());
                assert_eq!(reversed.document.sections[0].paragraphs.len(), 2);
            }
        }
    }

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
            let format = serde_json::from_str::<serde_json::Value>(
                &reopened.format_change_review_json(1).unwrap(),
            )
            .unwrap();
            assert_eq!(format["canDecide"], true);
            // 문단 합치기를 수락하면 뒤 문단이 사라지므로 그 문단의 서식 변경도 함께 사라진다.
            let (joined, ..) = reopened.decided_document(2, true, false).unwrap();
            assert_eq!(joined.sections[0].paragraphs.len(), 1);
            assert_eq!(tc::change_records(&joined.doc_info).count(), 0);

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
