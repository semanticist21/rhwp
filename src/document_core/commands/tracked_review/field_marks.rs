//! 변경을 추적하면서 링크·누름틀·책갈피를 걸거나 걷은 일을 기록한다.
//!
//! 한글처럼 시작과 끝 표지를 한 기록의 두 조각으로 적고, 링크를 걸고 걷으며 바뀐 글자 모양은 따로 적는다. 숨은 조각 하나에는
//! 필드의 표지가 하나만 들 수 있다. 두 조각은 같은 기록이라 함께 수락하고 거절한다.
use super::*;
use crate::document_core::commands::field_marks::goes_with_mark;
use crate::document_core::helpers::text_to_logical_offset;
use crate::document_core::hyperlink::original_link_formats;
use crate::model::control::CTRL_CHAR_CODE_UNITS as WIDTH;

/// 저장 축의 `[from, to)`에 표지가 든 필드의 표지. 한 표지만 들었으면 걷을 수 있는 필드여야 한다.
pub(super) fn marks_crossed(p: &Paragraph, from: u32, to: u32) -> Result<Vec<[u32; 2]>, HwpError> {
    let within = |pos: u32| from <= pos && pos < to;
    let slots = p.stream_slots(&mut Vec::new());
    let closed = |index: usize| p.field_ranges.iter().any(|r| r.control_idx == index);
    // 다른 문단에서 닫히는 필드의 표지는 짝을 함께 숨길 수 없다.
    if slots.iter().any(|entry| {
        within(entry.pos)
            && match entry.slot {
                StreamSlot::OrphanEnd(_) => true,
                StreamSlot::Control(i) => matches!(p.controls[i], Control::Field(_)) && !closed(i),
                _ => false,
            }
    }) {
        return Err(unsupported());
    }
    let mut crossed = Vec::new();
    for range in &p.field_ranges {
        let marks = p.field_marks(range).ok_or_else(unsupported)?;
        let inside = marks.into_iter().filter(|&pos| within(pos)).count();
        let lifts = goes_with_mark(p.controls.get(range.control_idx));
        if inside == 1 && !lifts {
            return Err(unsupported());
        }
        if inside > 0 && lifts {
            crossed.push(marks);
        }
    }
    Ok(crossed)
}

impl DocumentCore {
    fn closed_field(
        &mut self,
        section: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        control: usize,
    ) -> Result<(Paragraph, [u32; 2]), HwpError> {
        let p = self.code_paragraph_mut(section, para, path)?.clone();
        let marks = (p.field_ranges.iter())
            .find(|range| range.control_idx == control)
            .filter(|_| goes_with_mark(p.controls.get(control)))
            .and_then(|range| p.field_marks(range))
            .ok_or_else(unsupported)?;
        Ok((p, marks))
    }

    /// 방금 건 필드의 두 표지를 삽입으로 적는다. 자기가 넣은 글에 건 필드는 그 삽입에 들어 있으므로 따로 적지 않는다. 링크
    /// 글자 모양은 앱이 모양 변경으로 적는다.
    pub fn record_new_field_native(
        &mut self,
        section: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        control: usize,
        author: &str,
        date: &str,
    ) -> Result<(), HwpError> {
        self.check_reviewer(section, para, path, author, date)?;
        let author = author.trim();
        let (mut p, marks) = self.closed_field(section, para, path, control)?;
        let mut history = p.tracking.take().unwrap_or_default();
        let info = &mut self.document.doc_info;
        let mut change = None;
        for from in marks.into_iter().rev() {
            let to = from + WIDTH;
            if own_insertion(&history.items, from, to, info, author).is_some() {
                continue;
            }
            let (id, mark) = match change {
                Some(id) => (id, 0),
                None => {
                    let author_id = author_record(info, author)?;
                    let id = *change.insert(record(info, tc::INSERT, author_id, date));
                    (id, id)
                }
            };
            let marks = piece_markers(tc::INSERT, id, mark, from, to);
            let at = history.items.partition_point(|m| m.pos <= from);
            history.items.splice(at..at, marks);
        }
        if change.is_none() {
            return Ok(());
        }
        info.raw_stream_dirty = true;
        p.tracking = Some(history);
        self.finish_recorded_text(section, para, path, p)
    }

    /// 필드의 두 표지를 삭제로 적고 글을 남긴다. 자기가 건 필드면 그 기록을 거둔다.
    pub(in crate::document_core::commands) fn record_field_removal(
        &mut self,
        section: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        control: usize,
        author: &str,
        date: &str,
    ) -> Result<(), HwpError> {
        self.check_reviewer(section, para, path, author, date)?;
        let author = author.trim();
        let (p, marks) = self.closed_field(section, para, path, control)?;
        let whole = [(0, p.text.chars().count())];
        let items = p.tracking.as_ref().map_or(&[][..], |t| &t.items);
        let info = &self.document.doc_info;
        let own = (marks.into_iter())
            .any(|at| own_insertion(items, at, at + WIDTH, info, author).is_some());
        let original = self.document.clone();
        let removed = (|| {
            if own {
                return self.withdraw_own_field(section, para, path, control, &whole, author, date);
            }
            self.release_link_format(section, para, path, control, &whole, author, date)?;
            let mut joins = false;
            for at in marks.into_iter().rev() {
                let index = p.char_offsets.partition_point(|&offset| offset < at);
                let span = Some(((at, at + WIDTH), joins));
                joins = self.record_text_span(
                    section, para, path, index, index, "", author, date, false, [None; 2], span,
                )?;
            }
            Ok(())
        })();
        if removed.is_err() {
            self.swap_document(original);
            self.rebuild_derived_state();
        }
        removed
    }

    /// 자기가 건 필드를 걷고, 그 표지만 덮던 삽입 기록을 거둔다. 실패하면 부르는 쪽이 문서를 되돌린다.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn withdraw_own_field(
        &mut self,
        section: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        control: usize,
        keep: &[(usize, usize)],
        author: &str,
        date: &str,
    ) -> Result<(), HwpError> {
        self.release_link_format(section, para, path, control, keep, author, date)?;
        let (mut p, marks) = self.closed_field(section, para, path, control)?;
        let items = p.tracking.as_ref().map_or(&[][..], |t| &t.items);
        let info = &self.document.doc_info;
        let pieces: Vec<usize> = (marks.into_iter())
            .filter_map(|at| {
                let (i, _) = own_insertion(items, at, at + WIDTH, info, author)?;
                ([items[i].pos, items[i + 1].pos] == [at, at + WIDTH]).then_some(i)
            })
            .collect();
        if !p.unwrap_field_control(control) {
            return Err(unsupported());
        }
        self.finish_recorded_text(section, para, path, p)?;
        for index in pieces.into_iter().rev() {
            // 뒤 조각의 기록을 거두면 번호가 당겨질 수 있으므로 그때그때 읽는다.
            let p = self.code_paragraph_mut(section, para, path)?;
            let entry = p.tracking.as_ref().and_then(|t| t.items.get(index));
            let Some(&TrackedItem::Begin { change, .. }) = entry.map(|at| &at.item) else {
                return Err(unsupported());
            };
            self.withdraw_own_piece(section, para, path, index, change, author, date, true)?;
        }
        Ok(())
    }

    /// 걷을 링크의 글 가운데 `keep`에 든 글자를 링크를 걸기 전 모양으로 되돌리고 모양 변경으로 적는다. 다른 변경과 겹쳐 적을 수
    /// 없으면 모양을 그대로 둔다. 적지 않고 바꾸면 거절해도 돌아오지 않는다.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn release_link_format(
        &mut self,
        section: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        control: usize,
        keep: &[(usize, usize)],
        author: &str,
        date: &str,
    ) -> Result<(), HwpError> {
        let before = self.code_paragraph_mut(section, para, path)?.clone();
        let Some(range) = before
            .field_ranges
            .iter()
            .find(|r| r.control_idx == control)
        else {
            return Ok(());
        };
        let formats: Vec<_> = original_link_formats(&before, range)
            .into_iter()
            .flat_map(|(start, end, mods)| {
                keep.iter().filter_map(move |&(from, to)| {
                    let (start, end) = (start.max(from), end.min(to));
                    (start < end).then(|| (start, end, mods.clone()))
                })
            })
            .collect();
        if formats.is_empty() {
            return Ok(());
        }
        let ranges: Vec<_> = formats.iter().map(|f| (f.0, f.1)).collect();
        let mut after = before.clone();
        self.restore_link_format(&mut after, formats)?;
        let mut rows: Vec<(usize, usize, u32, u32)> = Vec::new();
        for at in ranges.into_iter().flat_map(|(start, end)| start..end) {
            let (Some(old), Some(new)) = (before.char_shape_id_at(at), after.char_shape_id_at(at))
            else {
                continue;
            };
            match rows.last_mut() {
                _ if old == new => {}
                Some(row) if (row.1, row.2, row.3) == (at, old, new) => row.1 += 1,
                _ => rows.push((at, at + 1, old, new)),
            }
        }
        let steps: Vec<_> = (path.iter())
            .map(|step| {
                serde_json::json!({
                    "controlIndex": step.0, "cellIndex": step.1, "cellParaIndex": step.2,
                })
            })
            .collect();
        let rows: Vec<_> = (rows.into_iter())
            .map(|(start, end, old, new)| {
                serde_json::json!({
                    "kind": "CharShape",
                    "sectionIndex": section,
                    "paragraphIndex": para,
                    "cellPath": steps,
                    "charOffset": text_to_logical_offset(&after, start),
                    "endCharOffset": text_to_logical_offset(&after, end),
                    "previousShapeId": old,
                    "currentShapeId": new,
                })
            })
            .collect();
        self.rebuild_resolved_styles();
        *self.code_paragraph_mut(section, para, path)? = after;
        let rows = serde_json::Value::from(rows).to_string();
        if self
            .record_format_changes_json(&rows, author, date)
            .is_err()
        {
            *self.code_paragraph_mut(section, para, path)? = before;
        }
        Ok(())
    }
}
