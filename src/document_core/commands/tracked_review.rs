//! 보이는 본문과 숨은 원문을 같은 변경 기록에 연결한다.
use crate::document_core::queries::document_info::iso_to_filetime;
use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::control::Control;
use crate::model::document::{DocInfo, RawRecord};
use crate::model::paragraph::Paragraph;
use crate::model::track_change::{self as tc, TrackedAt, TrackedItem};
use crate::parser::tags::{HWPTAG_TRACK_CHANGE, HWPTAG_TRACK_CHANGE_AUTHOR};

fn unsupported() -> HwpError {
    HwpError::RenderError(
        "다른 변경이나 개체가 걸친 범위에서는 글자 제안을 적용할 수 없습니다.".into(),
    )
}

fn axis(p: &Paragraph, index: usize) -> u32 {
    p.char_offsets.get(index).copied().unwrap_or_else(|| {
        p.char_offsets
            .last()
            .copied()
            .zip(p.text.chars().next_back())
            .map_or_else(
                || p.control_utf16_positions().len() as u32 * 8,
                |(at, c)| at + c.len_utf16() as u32,
            )
    })
}

fn author_record(info: &mut DocInfo, name: &str) -> Result<u16, HwpError> {
    let found = tc::author_records(info)
        .position(|r| tc::author_from_record(&r.data).is_some_and(|a| a.name == name));
    if let Some(index) = found {
        return u16::try_from(index + 1).map_err(|_| unsupported());
    }
    let id = u16::try_from(tc::author_records(info).count() + 1).map_err(|_| unsupported())?;
    let at = info
        .extra_records
        .iter()
        .position(|r| r.tag_id == HWPTAG_TRACK_CHANGE)
        .or_else(|| {
            info.extra_records
                .iter()
                .rposition(|r| r.tag_id == HWPTAG_TRACK_CHANGE_AUTHOR)
                .map(|i| i + 1)
        });
    let data = tc::author_record_from_hwpx(&tc::TrackChangeAuthor {
        name: name.into(),
        mark: true,
    });
    if let Some(at) = at {
        info.extra_records.insert(
            at,
            RawRecord {
                tag_id: HWPTAG_TRACK_CHANGE_AUTHOR,
                level: 1,
                data,
            },
        );
    } else {
        tc::insert_records(info, vec![data], vec![]);
    }
    Ok(id)
}

fn record(info: &mut DocInfo, kind: u8, author_id: u16, date: &str) -> u32 {
    let id = tc::change_records(info).count() as u32 + 1;
    let at = info
        .extra_records
        .iter()
        .rposition(|r| matches!(r.tag_id, HWPTAG_TRACK_CHANGE | HWPTAG_TRACK_CHANGE_AUTHOR))
        .map_or(0, |i| i + 1);
    let data = tc::change_record_from_hwpx(&tc::TrackChangeAttrs {
        kind: if kind == tc::INSERT {
            "Insert"
        } else {
            "Delete"
        }
        .into(),
        date: date.into(),
        author_id,
        hide: kind == tc::DELETE,
        shape_id: None,
    });
    info.extra_records.insert(
        at,
        RawRecord {
            tag_id: HWPTAG_TRACK_CHANGE,
            level: 1,
            data,
        },
    );
    id
}

fn markers(kind: u8, change: u32, a: u32, b: u32) -> [TrackedAt; 2] {
    [
        TrackedAt {
            pos: a,
            item: TrackedItem::Begin {
                kind,
                change,
                mark: change,
            },
        },
        TrackedAt {
            pos: b,
            item: TrackedItem::End {
                kind,
                change,
                mark: change,
                paraend: false,
            },
        },
    ]
}

fn plain_span(p: &Paragraph, a: usize, b: usize) -> bool {
    if b > p.text.chars().count() || a > b {
        return false;
    }
    if !p.field_ranges.is_empty() || !p.range_tags.is_empty() || !p.orphan_field_ends.is_empty() {
        return false;
    }
    p.controls
        .iter()
        .all(|c| matches!(c, Control::SectionDef(_) | Control::ColumnDef(_)))
}

impl DocumentCore {
    /// 한 문단의 선택 원문을 보존하고 새 글을 현재 본문에 표시한다.
    #[allow(clippy::too_many_arguments)]
    pub fn propose_text_change(
        &mut self,
        section: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        start: usize,
        end: usize,
        new_text: &str,
        author: &str,
        date: &str,
    ) -> Result<(), HwpError> {
        if self.document.header.distribution {
            return Err(unsupported());
        }
        let author = author.trim();
        if author.is_empty()
            || author.encode_utf16().count() > usize::from(u16::MAX)
            || iso_to_filetime(date).is_none()
            || new_text.chars().any(char::is_control)
            || (start == end && new_text.is_empty())
            || tc::change_records(&self.document.doc_info).count() > 0x00ff_fffd
        {
            return Err(unsupported());
        }
        for depth in 1..=path.len() {
            if self
                .resolve_cell_by_path(section, para, &path[..depth])
                .is_ok_and(|cell| cell.cell_protect())
            {
                return Err(unsupported());
            }
        }
        let mut p = self.code_paragraph_mut(section, para, path)?.clone();
        let at = axis(&p, start);
        let until = axis(&p, end);
        let touches_change = p.tracking.as_ref().is_some_and(|t| {
            let before = t.items.partition_point(|m| m.pos < at);
            covered_by_other(&t.items[..before], 0)
                || t.items.get(before).is_some_and(|m| m.pos <= until)
        });
        if !plain_span(&p, start, end) || touches_change {
            return Err(unsupported());
        }
        if p.text
            .chars()
            .skip(start)
            .take(end - start)
            .eq(new_text.chars())
        {
            return Err(HwpError::RenderError("바뀐 글자가 없습니다.".into()));
        }
        let mut removed = if end > start {
            let mut head = p.clone();
            head.tracking = None;
            head.split_at_with(end, false);
            let fragment = head.split_at_with(start, false);
            if !fragment.controls.is_empty() {
                return Err(unsupported());
            }
            Some(fragment)
        } else {
            None
        };
        let info = &mut self.document.doc_info;
        let author_id = author_record(info, author)?;
        let mut changes = Vec::new();
        if let Some(ref mut fragment) = removed {
            let change = record(info, tc::DELETE, author_id, date);
            let end_pos = axis(fragment, fragment.text.chars().count());
            fragment
                .tracking
                .get_or_insert_with(Default::default)
                .items
                .extend(markers(tc::DELETE, change, 0, end_pos));
            changes.push(TrackedAt {
                pos: at,
                item: TrackedItem::Hidden(Box::new(std::mem::take(fragment))),
            });
            p.delete_text_at(start, end - start);
        }
        if !new_text.is_empty() {
            let change = record(info, tc::INSERT, author_id, date);
            p.insert_text_at(start, new_text);
            changes.extend(markers(
                tc::INSERT,
                change,
                at,
                at + new_text.encode_utf16().count() as u32,
            ));
        }
        let history = p.tracking.get_or_insert_with(Default::default);
        history.items.extend(changes);
        history.items.sort_by_key(|item| item.pos);
        p.invalidate_layout_inputs();
        info.raw_stream_dirty = true;
        *self.code_paragraph_mut(section, para, path)? = p;
        self.document.sections[section].raw_stream = None;
        let (body, nested) = if path.is_empty() {
            (vec![(section, para)], vec![])
        } else {
            (vec![], vec![(section, para, path.to_vec())])
        };
        self.reflow_after_code_erase(body, nested, &[section]);
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();
        Ok(())
    }
}

fn target(item: &TrackedItem, id: u32) -> bool {
    matches!(item,TrackedItem::Begin{change,..}|TrackedItem::End{change,..} if *change==id)
}

fn has_target(p: &Paragraph, id: u32) -> bool {
    p.tracking.as_ref().is_some_and(|t| t.items.iter().any(|m|
        target(&m.item,id) || matches!(&m.item,TrackedItem::Hidden(f)|TrackedItem::Break(f) if has_target(f,id))))
}

fn covered_by_other(items: &[TrackedAt], id: u32) -> bool {
    let mut active = Vec::new();
    for item in items {
        match item.item {
            TrackedItem::Begin { kind, change, mark } if change != id => {
                active.push((kind, change, mark))
            }
            TrackedItem::End {
                kind, change, mark, ..
            } if change != id => {
                if let Some(at) = active.iter().rposition(|key| *key == (kind, change, mark)) {
                    active.remove(at);
                }
            }
            _ => {}
        }
    }
    !active.is_empty()
}

fn resolve_paragraph(
    p: &mut Paragraph,
    id: u32,
    kind: u8,
    accept: bool,
) -> Result<usize, HwpError> {
    let mut resolved = 0;
    while let Some(tracking) = &p.tracking {
        let relevant=tracking.items.iter().rposition(|entry| target(&entry.item,id) ||
            matches!(&entry.item,TrackedItem::Hidden(f)|TrackedItem::Break(f) if has_target(f,id)));
        let Some(i) = relevant else { break };
        let row = &tracking.items[i];
        let at = row.pos;
        if let TrackedItem::Hidden(original) = &row.item {
            let ok=original.tracking.as_ref().is_some_and(|history|matches!(history.items.as_slice(),
                [TrackedAt{pos:0,item:TrackedItem::Begin{kind:k,change,..}},TrackedAt{pos:end,item:TrackedItem::End{kind:l,change:d,paraend:false,..}}]
                if *k==kind && *l==kind && *change==id && *d==id && *end == axis(original,original.text.chars().count())));
            if !ok
                || !original.controls.is_empty()
                || !plain_span(original, 0, original.text.chars().count())
            {
                return Err(unsupported());
            }
            let show = (kind == tc::INSERT) == accept;
            let mut fragment = original.as_ref().clone();
            fragment.tracking = None;
            let index = p.utf16_pos_to_char_idx(at);
            if show
                && (covered_by_other(&tracking.items[..i], id)
                    || !plain_span(p, index, index)
                    || axis(p, index) != at)
            {
                return Err(unsupported());
            }
            p.tracking.as_mut().unwrap().items.remove(i);
            if show {
                // 갈라진 경계에 놓인 다른 표지는 저장 순서에 따라 원문 앞이나 뒤에 남긴다.
                let mut later = p.tracking.as_mut().unwrap().items.split_off(i);
                let mut right = p.split_at_with(index, false);
                right.tracking = None;
                p.merge_from(&fragment);
                p.merge_from(&right);
                let length = fragment.text.encode_utf16().count() as u32;
                for m in &mut later {
                    m.pos += length;
                }
                p.tracking
                    .get_or_insert_with(Default::default)
                    .items
                    .extend(later);
            }
        } else {
            let TrackedItem::End {
                kind: k,
                change,
                mark,
                paraend: false,
            } = row.item
            else {
                return Err(unsupported());
            };
            if k != kind || change != id || i == 0 {
                return Err(unsupported());
            }
            let begin = &tracking.items[i - 1];
            if !matches!(begin.item,TrackedItem::Begin{kind:k,change,mark:m} if k==kind && change==id && m==mark)
            {
                return Err(unsupported());
            }
            let a = p.utf16_pos_to_char_idx(begin.pos);
            let b = p.utf16_pos_to_char_idx(at);
            let erase = (kind == tc::INSERT) != accept;
            if erase
                && (covered_by_other(&tracking.items[..i - 1], id)
                    || !plain_span(p, a, b)
                    || axis(p, a) != begin.pos
                    || axis(p, b) != at
                    || a >= b)
            {
                return Err(unsupported());
            }
            p.tracking.as_mut().unwrap().items.drain(i - 1..=i);
            if erase {
                p.delete_text_at(a, b - a);
            }
        }
        resolved += 1;
    }
    if p.tracking.as_ref().is_some_and(|t| t.items.is_empty()) {
        p.tracking = None;
    }
    if resolved > 0 {
        p.invalidate_layout_inputs();
    }
    Ok(resolved)
}

// 기록 번호는 파일의 DocInfo 순번이므로 하나를 없애면 뒤 기록을 가리키는 표지도 함께 옮긴다.
fn remap_tag(tag: &mut u32, id: u32, modified: &mut bool) -> Result<(), HwpError> {
    if tc::is_tracking_tag(*tag) {
        let number = *tag & 0x00ff_ffff;
        if number == id {
            return Err(unsupported());
        }
        if number > id {
            *modified = true;
            *tag -= 1;
        }
    }
    Ok(())
}

// 표·글상자·캡션·주석·바탕쪽에 같은 보호 규칙을 적용한다.
fn visit_owned(
    p: &mut Paragraph,
    visit: &mut dyn FnMut(&mut [Paragraph], bool) -> Result<(), HwpError>,
) -> Result<(), HwpError> {
    use crate::model::shape::ShapeObject;
    fn shape(
        s: &mut ShapeObject,
        visit: &mut dyn FnMut(&mut [Paragraph], bool) -> Result<(), HwpError>,
    ) -> Result<(), HwpError> {
        if let ShapeObject::Group(g) = s {
            for child in &mut g.children {
                shape(child, visit)?;
            }
        }
        if let Some(tb) = s.drawing_mut().and_then(|d| d.text_box.as_mut()) {
            visit(&mut tb.paragraphs, true)?;
        }
        if let Some(cap) = DocumentCore::shape_caption_mut(s) {
            visit(&mut cap.paragraphs, true)?;
        }
        Ok(())
    }
    for ctl in &mut p.controls {
        match ctl {
            Control::SectionDef(s) => {
                for m in &mut s.master_pages {
                    visit(&mut m.paragraphs, true)?;
                }
            }
            Control::Table(t) => {
                for c in &mut t.cells {
                    let can_edit = !c.cell_protect();
                    visit(&mut c.paragraphs, can_edit)?;
                }
                if let Some(c) = &mut t.caption {
                    visit(&mut c.paragraphs, true)?;
                }
            }
            Control::Header(h) => visit(&mut h.paragraphs, true)?,
            Control::Footer(h) => visit(&mut h.paragraphs, true)?,
            Control::Footnote(n) => visit(&mut n.paragraphs, true)?,
            Control::Endnote(n) => visit(&mut n.paragraphs, true)?,
            Control::HiddenComment(c) => visit(&mut c.paragraphs, true)?,
            Control::Field(f) => visit(&mut f.memo_paragraphs, true)?,
            Control::Picture(pic) => {
                if let Some(c) = &mut pic.caption {
                    visit(&mut c.paragraphs, true)?;
                }
            }
            Control::Shape(s) => {
                shape(s, visit)?;
            }
            _ => {}
        }
    }
    Ok(())
}

fn visit_paragraphs(
    paragraphs: &mut [Paragraph],
    id: u32,
    kind: u8,
    accept: bool,
    editable: bool,
    modified: &mut bool,
) -> Result<usize, HwpError> {
    let mut found = 0;
    for p in paragraphs {
        if editable {
            let count = resolve_paragraph(p, id, kind, accept)?;
            *modified |= count > 0;
            found += count;
        }
        for tag in &mut p.range_tags {
            remap_tag(&mut tag.tag, id, modified)?;
        }
        if let Some(t) = &mut p.tracking {
            for it in &mut t.items {
                match &mut it.item {
                    TrackedItem::Begin { change, .. } | TrackedItem::End { change, .. } => {
                        if *change == id {
                            return Err(unsupported());
                        }
                        if *change > id {
                            *modified = true;
                            *change -= 1;
                        }
                    }
                    TrackedItem::Hidden(f) | TrackedItem::Break(f) => {
                        found += visit_paragraphs(
                            std::slice::from_mut(f.as_mut()),
                            id,
                            kind,
                            accept,
                            false,
                            modified,
                        )?;
                    }
                }
            }
        }
        visit_owned(p, &mut |ps, writable| {
            found += visit_paragraphs(ps, id, kind, accept, editable && writable, modified)?;
            Ok(())
        })?;
    }
    Ok(found)
}

fn mask_hidden_paragraphs(
    paragraphs: &mut [Paragraph],
    editable: bool,
    edits: &[(u32, String, String)],
    seen: &mut [bool],
) -> Result<bool, HwpError> {
    let mut modified = false;
    for paragraph in paragraphs {
        if let Some(tracking) = &mut paragraph.tracking {
            for entry in &mut tracking.items {
                let TrackedItem::Hidden(original) = &mut entry.item else {
                    continue;
                };
                for (index, (id, before, after)) in edits.iter().enumerate() {
                    if !has_target(original, *id) || original.text != *before {
                        continue;
                    }
                    // 여러 기록·문단 끝·개체가 섞인 원문은 표시 글과 같은 위치인지 보장할 수 없다.
                    let plain = original.tracking.as_ref().is_some_and(|history|
                        matches!(history.items.as_slice(), [TrackedAt { pos: 0, item: TrackedItem::Begin { change, kind, mark } },
                            TrackedAt { pos: end, item: TrackedItem::End { change: last, kind: end_kind, mark: end_mark, paraend: false } }]
                            if change == id && last == id && kind == end_kind && mark == end_mark &&
                                *end == axis(original, original.text.chars().count())));
                    if !editable
                        || !plain
                        || !original.controls.is_empty()
                        || !original.field_ranges.is_empty()
                    {
                        return Err(unsupported());
                    }
                    if before.chars().count() != after.chars().count() {
                        return Err(unsupported());
                    }
                    let changes = before
                        .chars()
                        .zip(after.chars())
                        .enumerate()
                        .filter(|(_, (source, target))| source != target)
                        .map(|(at, (source, target))| (at, source.to_string(), target.to_string()))
                        .collect::<Vec<_>>();
                    original.convert_letters(&changes)?;
                    seen[index] = true;
                    modified = true;
                    break;
                }
            }
        }
        visit_owned(paragraph, &mut |children, writable| {
            modified |= mask_hidden_paragraphs(children, editable && writable, edits, seen)?;
            Ok(())
        })?;
    }
    Ok(modified)
}

impl DocumentCore {
    /// 개인 정보 찾기가 보이지 않는 원문까지 확인해야 하는지 먼저 살핀다.
    pub fn has_hidden_review_text(&self) -> bool {
        tc::change_records(&self.document.doc_info).any(|record| {
            tc::change_attrs_from_record(&record.data)
                .is_some_and(|a| a.hide && matches!(a.kind.as_str(), "Insert" | "Delete"))
        })
    }

    /// 검토 기록의 원문만 같은 위치에서 마스킹해 제안·작성자·서식을 보존한다.
    pub fn mask_hidden_review_text(
        &mut self,
        edits: &[(u32, String, String)],
    ) -> Result<(), HwpError> {
        if edits.is_empty() {
            return Ok(());
        }
        if self.document.header.distribution {
            return Err(unsupported());
        }
        let mut doc = self.document.clone();
        let mut seen = vec![false; edits.len()];
        for section in &mut doc.sections {
            // 원본 HWP의 목록을 그대로 다시 쓰면 그 안의 바꾸기 전 원문이 되살아난다.
            if section.trailing_lists.as_ref().is_some_and(|tail| {
                tail.records
                    .iter()
                    .filter(|r| r.tag_id == crate::parser::tags::HWPTAG_PARA_RANGE_TAG)
                    .flat_map(|r| r.data.chunks_exact(12))
                    .map(|r| u32::from_le_bytes(r[8..12].try_into().unwrap()))
                    .any(|t| {
                        tc::is_tracking_tag(t)
                            && edits.iter().any(|(id, _, _)| *id == t & 0x00ff_ffff)
                    })
            }) {
                return Err(unsupported());
            }
            let mut changed =
                mask_hidden_paragraphs(&mut section.paragraphs, true, edits, &mut seen)?;
            for master in &mut section.section_def.master_pages {
                changed |= mask_hidden_paragraphs(&mut master.paragraphs, true, edits, &mut seen)?;
            }
            if changed {
                section.raw_stream = None
            }
        }
        if seen.contains(&false) {
            return Err(unsupported());
        }
        doc.discard_saved_previews();
        self.document = doc;
        Ok(())
    }

    /// 검증된 삽입·삭제의 원문과 결과를 적용한다. 한 부분이라도 해석할 수 없으면 문서 전체를 유지한다.
    pub fn decide_text_change(&mut self, id: u32, accept: bool) -> Result<(), HwpError> {
        if self.document.header.distribution {
            return Err(unsupported());
        }
        let mut doc = self.document.clone();
        let (index, rec) = doc
            .doc_info
            .extra_records
            .iter()
            .enumerate()
            .filter(|(_, r)| r.tag_id == HWPTAG_TRACK_CHANGE)
            .nth(
                usize::try_from(id.checked_sub(1).ok_or_else(unsupported)?)
                    .map_err(|_| unsupported())?,
            )
            .ok_or_else(unsupported)?;
        let kind = match rec.data.get(..4) {
            Some([0x10, 0, 0, 0]) => tc::INSERT,
            Some([0x11, 0, 0, 0]) => tc::DELETE,
            _ => return Err(unsupported()),
        };
        let mut found = 0;
        for section in &mut doc.sections {
            let mut modified = false;
            if let Some(tail) = &mut section.trailing_lists {
                for record in &mut tail.records {
                    if record.tag_id == crate::parser::tags::HWPTAG_PARA_RANGE_TAG {
                        for r in record.data.chunks_exact_mut(12) {
                            let mut tag = u32::from_le_bytes(r[8..12].try_into().unwrap());
                            remap_tag(&mut tag, id, &mut modified)?;
                            r[8..12].copy_from_slice(&tag.to_le_bytes());
                        }
                    }
                }
            }
            for m in &mut section.section_def.master_pages {
                found +=
                    visit_paragraphs(&mut m.paragraphs, id, kind, accept, true, &mut modified)?;
            }
            found += visit_paragraphs(
                &mut section.paragraphs,
                id,
                kind,
                accept,
                true,
                &mut modified,
            )?;
            if modified {
                section.raw_stream = None;
            }
        }
        if found == 0 {
            return Err(unsupported());
        }
        doc.doc_info.extra_records.remove(index);
        doc.doc_info.raw_stream_dirty = true;
        if !tc::has_changes(&doc.doc_info) {
            doc.header.flags &= !(1 << 14);
            if let Some(byte) = doc.header.raw_data.as_mut().and_then(|d| d.get_mut(37)) {
                *byte &= !0x40;
            }
        }
        self.document = doc;
        self.rebuild_derived_state();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redaction_changes_hidden_fragment_but_keeps_review_and_allows_rejection() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        assert!(!core.has_hidden_review_text());
        let original = "문의 user@example.com 끝";
        let masked = "문의 **************** 끝";
        core.document.sections[0].paragraphs[0].insert_text_at(0, original);
        core.propose_text_change(
            0,
            0,
            &[],
            0,
            original.chars().count(),
            "새 연락처",
            "검토자",
            "2026-12-02T06:15:00Z",
        )
        .unwrap();
        assert!(core.has_hidden_review_text());
        let edit = (1, original.to_owned(), masked.to_owned());
        let before = format!("{:?}", core.document);
        assert!(core
            .mask_hidden_review_text(&[edit.clone(), (42, "다른 원문".into(), "*****".into())])
            .is_err());
        assert_eq!(format!("{:?}", core.document), before);
        core.mask_hidden_review_text(&[edit]).unwrap();
        assert_eq!(core.document.sections[0].paragraphs[0].text, "새 연락처");
        assert_eq!(tc::change_records(&core.document.doc_info).count(), 2);
        core.decide_text_change(2, false).unwrap();
        core.decide_text_change(1, false).unwrap();
        assert_eq!(core.document.sections[0].paragraphs[0].text, masked);
    }

    #[test]
    fn creates_paired_proposal_and_preserves_original_text() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.document.sections[0].paragraphs[0].insert_text_at(0, "연구제안서");
        core.propose_text_change(0, 0, &[], 2, 4, "계획", "검토자", "2026-12-02T06:15:00Z")
            .unwrap();
        let p = &core.document.sections[0].paragraphs[0];
        assert_eq!(p.text, "연구계획서");
        let items = &p.tracking.as_ref().unwrap().items;
        assert!(matches!(&items[0].item, TrackedItem::Hidden(original) if original.text=="제안"));
        assert_eq!(tc::change_records(&core.document.doc_info).count(), 2);
        assert_eq!(tc::author_records(&core.document.doc_info).count(), 1);
        assert!(core
            .propose_text_change(0, 0, &[], 2, 3, "겹침", "별도", "2026-12-02T06:15:00Z")
            .is_err());
        assert_eq!(tc::author_records(&core.document.doc_info).count(), 1);
    }
    #[test]
    fn separate_proposals_in_one_paragraph_keep_the_other_original() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.document.sections[0].paragraphs[0].insert_text_at(0, "가나다라마바사");
        core.propose_text_change(0, 0, &[], 1, 2, "둘", "가", "2026-12-02T06:15:00Z")
            .unwrap();
        core.propose_text_change(0, 0, &[], 4, 5, "다섯", "나", "2026-12-02T06:16:00Z")
            .unwrap();
        let ids: Vec<_> = tc::change_records(&core.document.doc_info)
            .map(|r| tc::change_attrs_from_record(&r.data).unwrap().author_id)
            .collect();
        assert_eq!(ids, [1, 1, 2, 2]);
        core.decide_text_change(1, false).unwrap();
        core.decide_text_change(1, false).unwrap();
        assert_eq!(
            core.document.sections[0].paragraphs[0].text,
            "가나다라다섯바사"
        );
        assert_eq!(tc::change_records(&core.document.doc_info).count(), 2);
    }
    #[test]
    fn individual_decisions_survive_hwp_and_hwpx() {
        for accept in [true, false] {
            for hwp in [true, false] {
                let mut core = DocumentCore::new_empty();
                core.create_blank_document_native().unwrap();
                core.document.sections[0].paragraphs[0].insert_text_at(0, "연구제안서");
                core.propose_text_change(0, 0, &[], 2, 4, "계획", "검토자", "2026-12-02T06:15:00Z")
                    .unwrap();
                let reload = |c: &mut DocumentCore| {
                    let doc = if hwp {
                        crate::parser::parse_hwp(
                            &crate::serializer::serialize_document(&c.document).unwrap(),
                        )
                        .unwrap()
                    } else {
                        crate::parser::hwpx::parse_hwpx(
                            &crate::serializer::hwpx::serialize_hwpx(&c.document).unwrap(),
                        )
                        .unwrap()
                    };
                    c.set_document(doc);
                };
                reload(&mut core);
                assert_eq!(core.document.sections[0].paragraphs[0].text, "연구계획서");
                core.decide_text_change(1, accept).unwrap();
                reload(&mut core);
                core.decide_text_change(1, accept).unwrap();
                reload(&mut core);
                assert_eq!(
                    core.document.sections[0].paragraphs[0].text,
                    if accept {
                        "연구계획서"
                    } else {
                        "연구제안서"
                    }
                );
                assert_eq!(tc::change_records(&core.document.doc_info).count(), 0);
            }
        }
    }

    #[test]
    fn independent_decision_preserves_other_hancom_changes() {
        let bytes=include_bytes!("../../../tests/fixtures/issue5169_tracked_visibility/issue5169_viewtext_changetracking.hwpx");
        for id in [11u32, 12] {
            let mut core = DocumentCore::new_empty();
            core.set_document(crate::parser::hwpx::parse_hwpx(bytes).unwrap());
            let original: Vec<_> = tc::change_records(&core.document.doc_info)
                .map(|r| r.data.clone())
                .collect();
            assert!(core.decide_text_change(27, true).is_err());
            assert_eq!(tc::change_records(&core.document.doc_info).count(), 229);
            core.decide_text_change(id, false).unwrap();
            let after: Vec<_> = tc::change_records(&core.document.doc_info)
                .map(|r| r.data.clone())
                .collect();
            assert_eq!(
                after,
                original
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, r)| (i + 1 != id as usize).then_some(r))
                    .collect::<Vec<_>>()
            );
            let reload = crate::parser::hwpx::parse_hwpx(
                &crate::serializer::hwpx::serialize_hwpx(&core.document).unwrap(),
            )
            .unwrap();
            let text = reload.sections[0]
                .paragraphs
                .iter()
                .map(|p| p.text.as_str())
                .collect::<String>();
            assert!(text.contains(if id == 11 {
                "연구제안계획서"
            } else {
                "연구서"
            }));
        }
    }
}
