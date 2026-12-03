//! 저장 문단의 서식 기록을 표시 문단 주소에 대응시킨다. 하나라도 확인할 수 없으면 전체 결정을 보류한다.
mod record;

use super::*;
use crate::document_core::helpers::text_to_logical_offset;
use crate::model::{document::Document, shape::ShapeObject};
use serde_json::{json, Value};

type Step = (usize, usize, usize);

struct FormatPath<'a> {
    paragraph: &'a Paragraph,
    areas: Vec<&'static str>,
    header: Option<(bool, u8)>,
    editable: bool,
}

struct Location {
    section: usize,
    paragraph: usize,
    path: Vec<Step>,
    start: usize,
    end: usize,
    current: u16,
    paragraph_end: bool,
    // 병합된 문단에서 뒤 저장 문단의 실제 모양을 소유하는 Break 항목.
    head: Option<usize>,
}

struct Review {
    id: u32,
    shape_count: usize,
    kind: u8,
    previous: u16,
    locations: Vec<Location>,
    complete: bool,
}

fn invalid_format() -> HwpError {
    HwpError::RenderError("변경 위치와 원래 서식을 모두 확인할 수 없습니다.".into())
}

// 실제로 비어 있는 저장 문단 자체의 끝 글자만 대상으로 삼는다. 이웃한 빈 run의 모양은 추측하지 않는다.
fn empty_end_shape(p: &Paragraph) -> Option<u16> {
    if !p.text.is_empty()
        || !p.char_offsets.is_empty()
        || !p
            .controls
            .iter()
            .all(|c| matches!(c, Control::SectionDef(_) | Control::ColumnDef(_)))
        || p.tracking
            .iter()
            .flat_map(|t| &t.items)
            .any(|m| matches!(&m.item, TrackedItem::Break(_) | TrackedItem::Hidden(_)))
    {
        return None;
    }
    let id = p.char_shape_id_at(0)?;
    p.char_shapes
        .iter()
        .all(|s| s.char_shape_id == id)
        .then_some(())?;
    u16::try_from(id).ok()
}

fn raw_target(tag: u32, id: u32) -> bool {
    tc::is_tracking_tag(tag) && (tag & 0x00ff_ffff) == id
}

// 편집 주소가 없는 저장 문단도 검사해, 같은 변경의 일부만 결정하지 않는다.
fn tree_target(p: &Paragraph, id: u32) -> bool {
    p.range_tags.iter().any(|r|raw_target(r.tag,id)) ||
    p.tracking.iter().flat_map(|t|&t.items).any(|m|target(&m.item,id)||matches!(&m.item,TrackedItem::Hidden(child)|TrackedItem::Break(child) if tree_target(child,id))) ||
    p.controls.iter().any(|c|unaddressed_target(c,id)||crate::document_core::hyperlink::child_lists(c).iter().flat_map(|(_,ps)|*ps).any(|p|tree_target(p,id)))
}
fn unaddressed_target(c: &Control, id: u32) -> bool {
    fn shape_target(s: &ShapeObject, id: u32) -> bool {
        s.drawing()
            .and_then(|d| d.text_box.as_ref())
            .is_some_and(|b| b.paragraphs.iter().any(|p| tree_target(p, id)))
            || DocumentCore::shape_caption_ref(s)
                .is_some_and(|c| c.paragraphs.iter().any(|p| tree_target(p, id)))
            || matches!(s,ShapeObject::Group(g) if g.children.iter().any(|s|shape_target(s,id)))
    }
    match c {
        Control::SectionDef(sec) => sec
            .master_pages
            .iter()
            .flat_map(|m| &m.paragraphs)
            .any(|p| tree_target(p, id)),
        Control::HiddenComment(c) => c.paragraphs.iter().any(|p| tree_target(p, id)),
        Control::Field(f) => f.memo_paragraphs.iter().any(|p| tree_target(p, id)),
        Control::Shape(s) if matches!(s.as_ref(), ShapeObject::Group(_)) => shape_target(s, id),
        _ => false,
    }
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

impl Review {
    fn collect(
        &mut self,
        p: &Paragraph,
        section: usize,
        paragraph: usize,
        path: &mut Vec<Step>,
        writable: bool,
    ) {
        let id = self.id;
        let shape_count = self.shape_count;
        if p.range_tags.iter().any(|t| raw_target(t.tag, id)) || (!writable && has_target(p, id)) {
            self.complete = false;
        }
        for (index, c) in p.controls.iter().enumerate() {
            // 도형 그룹의 자식 캡션과 바탕쪽·숨은 메모에는 같은 캐럿 주소가 없다.
            if unaddressed_target(c, id) {
                self.complete = false;
            }
            for (cell, ps) in crate::document_core::hyperlink::child_lists(c) {
                let editable = writable
                    && !matches!(c,Control::Table(table) if table.cells.get(cell).is_some_and(|v|v.cell_protect()));
                for (pi, inner) in ps.iter().enumerate() {
                    path.push((index, cell, pi));
                    self.collect(inner, section, paragraph, path, editable);
                    path.pop();
                }
            }
        }
        let Some(history) = &p.tracking else { return };
        let mut head = None;
        let mut open = None;
        let mut other_format = 0u32;
        for (index, m) in history.items.iter().enumerate() {
            match &m.item {
                TrackedItem::Break(inner) | TrackedItem::Hidden(inner) => {
                    if tree_target(inner, id) {
                        self.complete = false;
                    }
                    if matches!(m.item, TrackedItem::Break(_)) {
                        if open.is_some() {
                            self.complete = false;
                        }
                        head = Some(index);
                    } else if open.is_some()
                        && self.kind == tc::CHAR_SHAPE
                        && !inner.text.is_empty()
                    {
                        // 표시 범위 속 다른 저장 글의 모양을 함께 바꾸지 않는다.
                        self.complete = false;
                    }
                }
                TrackedItem::Begin { kind, change, .. } if *change == id => {
                    if *kind != self.kind || open.replace((index, m.pos, head)).is_some() {
                        self.complete = false;
                    }
                }
                TrackedItem::End {
                    kind,
                    change,
                    paraend,
                    ..
                } if *change == id => {
                    let Some((first, from, owner)) = open.take() else {
                        self.complete = false;
                        continue;
                    };
                    let to = m.pos;
                    if *kind != self.kind || owner != head || from > to {
                        self.complete = false;
                        continue;
                    }
                    let start = p.utf16_pos_to_char_idx(from);
                    let end = p.utf16_pos_to_char_idx(to);
                    if self.kind == tc::CHAR_SHAPE
                        && *paraend
                        && from == to
                        && from == p.char_count.saturating_sub(1)
                    {
                        if let Some(current) =
                            empty_end_shape(p).filter(|v| usize::from(*v) < shape_count)
                        {
                            self.locations.push(Location {
                                section,
                                paragraph,
                                path: path.clone(),
                                start: 0,
                                end: 0,
                                current,
                                paragraph_end: true,
                                head: None,
                            });
                        } else {
                            self.complete = false;
                        }
                        continue;
                    }
                    if self.kind == tc::CHAR_SHAPE && (axis(p, start) != from || axis(p, end) != to)
                    {
                        self.complete = false;
                        continue;
                    }
                    if self.kind == tc::PARA_SHAPE {
                        let shape = match head {
                            None => p.para_shape_id,
                            Some(i) => match &history.items[i].item {
                                TrackedItem::Break(h) => h.para_shape_id,
                                _ => unreachable!(),
                            },
                        };
                        let head_start = head.map_or(0, |i| history.items[i].pos);
                        let head_end = history.items[index + 1..]
                            .iter()
                            .find(|v| matches!(&v.item, TrackedItem::Break(_)))
                            .map_or_else(|| axis(p, p.char_offsets.len()), |v| v.pos);
                        if from != head_start
                            || (to != head_end
                                && !(to == p.char_count.saturating_sub(1)
                                    && end == p.char_offsets.len()
                                    && head_end == axis(p, end)))
                            || usize::from(shape) >= shape_count
                        {
                            self.complete = false;
                            continue;
                        }
                        self.locations.push(Location {
                            section,
                            paragraph,
                            path: path.clone(),
                            start,
                            end,
                            current: shape,
                            paragraph_end: false,
                            head,
                        });
                    } else {
                        let crosses_format = history.items[first+1..index].iter().any(|entry| {
                            matches!(&entry.item, TrackedItem::Begin{kind,..} | TrackedItem::End{kind,..} if *kind == tc::CHAR_SHAPE)
                        });
                        if start >= end
                            || !plain_span(p, start, end)
                            || crosses_format
                            || other_format > 0
                        {
                            self.complete = false;
                            continue;
                        }
                        // 뒤 저장 문단의 첫 글자가 같은 축을 쓰면 왼쪽 문단 끝의 모양을 추측하지 않는다.
                        if *paraend
                            && (end != p.char_offsets.len()
                                || p.char_shape_id_at(end) != p.char_shape_id_at(end - 1)
                                || history.items[index + 1..]
                                    .iter()
                                    .any(|m| matches!(m.item, TrackedItem::Break(_))))
                        {
                            self.complete = false;
                            continue;
                        }
                        let mut at = start;
                        while at < end {
                            let Some(shape) = p
                                .char_shape_id_at(at)
                                .and_then(|id| u16::try_from(id).ok())
                                .filter(|id| usize::from(*id) < shape_count)
                            else {
                                self.complete = false;
                                break;
                            };
                            let following = p
                                .char_shapes
                                .iter()
                                .find(|r| r.start_pos > p.char_offsets[at] && r.start_pos < to)
                                .map_or(end, |r| p.utf16_pos_to_char_idx(r.start_pos));
                            if following <= at {
                                self.complete = false;
                                break;
                            }
                            self.locations.push(Location {
                                section,
                                paragraph,
                                path: path.clone(),
                                start: at,
                                end: following,
                                current: shape,
                                paragraph_end: *paraend && following == end,
                                head: None,
                            });
                            at = following;
                        }
                    }
                }
                TrackedItem::Begin { kind, .. } if *kind == self.kind => other_format += 1,
                TrackedItem::End { kind, .. } if *kind == self.kind => {
                    other_format = other_format.saturating_sub(1)
                }
                _ => {}
            }
        }
        if open.is_some() {
            self.complete = false;
        }
    }
}

impl DocumentCore {
    fn format_path<'a>(
        &'a self,
        section: usize,
        para: usize,
        path: &[Step],
    ) -> Result<FormatPath<'a>, HwpError> {
        let mut p = self
            .document
            .sections
            .get(section)
            .and_then(|s| s.paragraphs.get(para))
            .ok_or_else(invalid_format)?;
        let mut areas = Vec::new();
        let mut header = None;
        let mut editable = true;
        for (depth, &(control, cell, inner)) in path.iter().enumerate() {
            let c = p.controls.get(control).ok_or_else(invalid_format)?;
            let area = match c {
                Control::Table(t) if cell != 65534 => {
                    editable &= !t.cells.get(cell).ok_or_else(invalid_format)?.cell_protect();
                    "table"
                }
                Control::Table(_) | Control::Picture(_) => "caption",
                Control::Shape(s) if matches!(s.as_ref(), ShapeObject::Group(_)) => {
                    return Err(invalid_format())
                }
                Control::Shape(_) if cell == 65534 => "caption",
                Control::Shape(_) => "textBox",
                Control::Footnote(_) => "footnote",
                Control::Endnote(_) => "endnote",
                Control::Header(_) | Control::Footer(_) => {
                    let (is_header, apply) = match c {
                        Control::Header(h) => (true, h.apply_to),
                        Control::Footer(f) => (false, f.apply_to),
                        _ => unreachable!(),
                    };
                    if depth != 0
                        || self.find_header_footer_control(section, is_header, apply)
                            != Some((para, control))
                    {
                        return Err(invalid_format());
                    }
                    header = Some((
                        is_header,
                        crate::document_core::header_footer_apply_to_u8(apply),
                    ));
                    if is_header {
                        "header"
                    } else {
                        "footer"
                    }
                }
                _ => return Err(invalid_format()),
            };
            areas.push(area);
            p = crate::document_core::hyperlink::child_lists(c)
                .into_iter()
                .find(|(index, _)| *index == cell)
                .and_then(|(_, ps)| ps.get(inner))
                .ok_or_else(invalid_format)?;
        }
        Ok(FormatPath {
            paragraph: p,
            areas,
            header,
            editable,
        })
    }

    fn verified_format(&self, id: u32) -> Result<Review, HwpError> {
        let doc = self.document();
        let raw = tc::change_records(&doc.doc_info)
            .nth(id.checked_sub(1).ok_or_else(invalid_format)? as usize)
            .ok_or_else(invalid_format)?;
        let attr = tc::change_attrs_from_record(&raw.data).ok_or_else(invalid_format)?;
        let (kind, count) = match attr.kind.as_str() {
            "CharShape" => (tc::CHAR_SHAPE, doc.doc_info.char_shapes.len()),
            "ParaShape" => (tc::PARA_SHAPE, doc.doc_info.para_shapes.len()),
            _ => return Err(invalid_format()),
        };
        let previous = attr
            .shape_id
            .and_then(|id| u16::try_from(id).ok())
            .filter(|id| usize::from(*id) < count)
            .ok_or_else(invalid_format)?;
        let mut review = Review {
            id,
            shape_count: count,
            kind,
            previous,
            locations: Vec::new(),
            complete: !doc.header.distribution,
        };
        for (si, sec) in doc.sections.iter().enumerate() {
            if sec
                .section_def
                .master_pages
                .iter()
                .flat_map(|m| &m.paragraphs)
                .any(|p| tree_target(p, id))
                || sec
                    .trailing_lists
                    .iter()
                    .flat_map(|tail| &tail.records)
                    .filter(|r| r.tag_id == crate::parser::tags::HWPTAG_PARA_RANGE_TAG)
                    .any(|r| {
                        r.data.chunks_exact(12).any(|tag| {
                            raw_target(u32::from_le_bytes(tag[8..12].try_into().unwrap()), id)
                        })
                    })
            {
                review.complete = false;
            }
            for (pi, p) in sec.paragraphs.iter().enumerate() {
                review.collect(p, si, pi, &mut Vec::new(), true);
            }
        }
        review.locations.retain(
            |l| match self.format_path(l.section, l.paragraph, &l.path) {
                Ok(path) => {
                    review.complete &= path.editable;
                    true
                }
                Err(_) => {
                    review.complete = false;
                    false
                }
            },
        );
        review.complete &= !review.locations.is_empty();
        Ok(review)
    }

    pub fn format_change_review_json(&self, id: u32) -> Result<String, HwpError> {
        let review = self.verified_format(id)?;
        let props = |shape, section| -> Result<Value, HwpError> {
            let data = if review.kind == tc::CHAR_SHAPE {
                self.build_char_properties_json_by_id(shape)
            } else {
                self.build_para_properties_json(shape, section)
            };
            serde_json::from_str(&data).map_err(|_| invalid_format())
        };
        let mut locations = Vec::new();
        for l in &review.locations {
            let FormatPath {
                paragraph,
                areas,
                header,
                ..
            } = self.format_path(l.section, l.paragraph, &l.path)?;
            locations.push(json!({
                "sectionIndex":l.section,
                "areas":areas,
                "headerFooter":header.map(|(is_header,apply)|json!({"isHeader":is_header,"applyTo":apply})),
                "paragraphIndex":l.paragraph,
                "cellPath":l.path.iter().map(|&(control,cell,para)|json!({"controlIndex":control,"cellIndex":cell,"cellParaIndex":para})).collect::<Vec<_>>(),
                "charOffset":text_to_logical_offset(paragraph,l.start),
                "endCharOffset":text_to_logical_offset(paragraph,l.end),
                "currentShapeId":l.current,
                "currentProperties":props(l.current,l.section)?
            }));
        }
        Ok(json!({"previousShapeId":review.previous,"previousProperties":props(review.previous,review.locations.first().map_or(0,|l|l.section))?,"canDecide":review.complete,"locations":locations}).to_string())
    }

    pub(super) fn apply_verified_format(
        &self,
        doc: &mut Document,
        id: u32,
        accept: bool,
    ) -> Result<usize, HwpError> {
        let review = self.verified_format(id)?;
        if !review.complete {
            return Err(invalid_format());
        }
        for l in &review.locations {
            let s = &mut doc.sections[l.section];
            let p = paragraph_mut(&mut s.paragraphs[l.paragraph], &l.path)?;
            if !accept {
                if review.kind == tc::CHAR_SHAPE {
                    p.apply_char_shape_range(l.start, l.end, u32::from(review.previous));
                    if l.paragraph_end {
                        let position = axis(p, l.end);
                        let index = p
                            .char_shapes
                            .partition_point(|shape| shape.start_pos < position);
                        let after = p
                            .char_shapes
                            .partition_point(|shape| shape.start_pos <= position);
                        p.char_shapes.splice(
                            index..after,
                            [crate::model::paragraph::CharShapeRef {
                                start_pos: position,
                                char_shape_id: u32::from(review.previous),
                            }],
                        );
                    }
                } else if let Some(i) = l.head {
                    let TrackedItem::Break(head) = &mut p.tracking.as_mut().unwrap().items[i].item
                    else {
                        return Err(invalid_format());
                    };
                    head.para_shape_id = review.previous;
                } else {
                    p.para_shape_id = review.previous;
                }
                p.invalidate_format_layout_inputs();
            }
            s.raw_stream = None;
        }
        let mut last = None;
        for l in &review.locations {
            if last == Some((l.section, l.paragraph, &l.path)) {
                continue;
            }
            last = Some((l.section, l.paragraph, &l.path));
            let p = paragraph_mut(
                &mut doc.sections[l.section].paragraphs[l.paragraph],
                &l.path,
            )?;
            let history = p.tracking.as_mut().ok_or_else(invalid_format)?;
            history.items.retain(|m| !target(&m.item, id));
            if history.items.is_empty() {
                p.tracking = None;
            }
        }
        Ok(review.locations.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HWP: &[u8] = include_bytes!("../../../../samples/issue5169_viewtext_changetracking.hwp");
    const HWPX: &[u8] = include_bytes!("../../../../tests/fixtures/issue5169_tracked_visibility/issue5169_viewtext_changetracking.hwpx");

    #[test]
    fn original_format_review_uses_this_files_table_and_decides_all_links() {
        for (source, previous_para) in [(HWP, 50), (HWPX, 49)] {
            for (id, previous, attribute, old_value, new_value) in [
                (39, 90, "fontSize", 1400.0, 1300.0),
                (79, previous_para, "lineSpacing", 180.0, 130.0),
            ] {
                for accept in [false, true] {
                    let mut core = DocumentCore::from_bytes(source).unwrap();
                    let review = core.verified_format(id).unwrap();
                    let before: Value =
                        serde_json::from_str(&core.format_change_review_json(id).unwrap()).unwrap();
                    assert!(
                        review.complete,
                        "id {id} shape {previous_para} sites {:?}",
                        review
                            .locations
                            .iter()
                            .map(|l| (l.paragraph, l.start, l.end, l.head, l.current))
                            .collect::<Vec<_>>()
                    );
                    assert_eq!(review.previous, previous);
                    assert_eq!(
                        before["previousProperties"][attribute].as_f64(),
                        Some(old_value)
                    );
                    assert!(before["locations"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|v| v["currentProperties"][attribute].as_f64() == Some(new_value)));
                    let records: Vec<_> = tc::change_records(&core.document.doc_info)
                        .map(|r| r.data.clone())
                        .collect();
                    assert_eq!(records.len(), 229);
                    let original_text: Vec<_> = core.document.sections[0]
                        .paragraphs
                        .iter()
                        .map(|p| p.text.clone())
                        .collect();
                    let undo = core.save_snapshot_native();
                    core.decide_text_change(id, accept).unwrap();
                    let redo = core.save_snapshot_native();
                    for bytes in [
                        core.export_hwpx_native().unwrap(),
                        core.export_hwp_native().unwrap(),
                    ] {
                        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
                        assert_eq!(
                            original_text,
                            reopened.document.sections[0]
                                .paragraphs
                                .iter()
                                .map(|p| p.text.clone())
                                .collect::<Vec<_>>()
                        );
                        assert_eq!(
                            tc::change_records(&reopened.document.doc_info)
                                .filter_map(|r| tc::change_attrs_from_record(&r.data))
                                .collect::<Vec<_>>(),
                            records
                                .iter()
                                .enumerate()
                                .filter(|(i, _)| i + 1 != id as usize)
                                .filter_map(|(_, r)| tc::change_attrs_from_record(r))
                                .collect::<Vec<_>>()
                        );
                        for l in &review.locations {
                            let p = &reopened.document.sections[l.section].paragraphs[l.paragraph];
                            let got = if id == 39 {
                                p.char_shape_id_at(l.start).unwrap() as u16
                            } else if l.head.is_some() {
                                let pos = axis(p, l.start);
                                p.tracking
                                    .iter()
                                    .flat_map(|t| &t.items)
                                    .find_map(|m| match &m.item {
                                        TrackedItem::Break(h) if m.pos == pos => {
                                            Some(h.para_shape_id)
                                        }
                                        _ => None,
                                    })
                                    .unwrap()
                            } else {
                                p.para_shape_id
                            };
                            assert_eq!(
                                got,
                                if accept { l.current } else { previous },
                                "{id} {}-{}",
                                l.start,
                                l.end
                            )
                        }
                    }
                    core.restore_snapshot_native(undo).unwrap();
                    assert_eq!(
                        serde_json::from_str::<Value>(&core.format_change_review_json(id).unwrap())
                            .unwrap(),
                        before
                    );
                    assert_eq!(tc::change_records(&core.document.doc_info).count(), 229);
                    core.restore_snapshot_native(redo).unwrap();
                    assert_eq!(tc::change_records(&core.document.doc_info).count(), 228);
                }
            }
        }
    }

    #[test]
    fn join_evidence_survives_format_decision_but_expires_when_its_text_moves() {
        let mut core = DocumentCore::from_bytes(HWPX).unwrap();
        let location = core.verified_format(39).unwrap().locations.remove(0);
        core.decide_text_change(39, false).unwrap();
        let paragraph =
            &mut core.document.sections[location.section].paragraphs[location.paragraph];
        assert!(paragraph.stored_text_partition_dirty);
        assert!(paragraph.tracking.as_ref().unwrap().keep_hwpx_join_lines);
        paragraph.insert_text_at(0, "앞");
        assert!(!paragraph.tracking.as_ref().unwrap().keep_hwpx_join_lines);
        paragraph.invalidate_format_layout_inputs();
        assert!(!paragraph.tracking.as_ref().unwrap().keep_hwpx_join_lines);
    }

    #[test]
    fn formatting_decision_and_subsequent_text_edits_preserve_visible_paragraphs_on_save() {
        let visible = |core: &DocumentCore| {
            core.document.sections[0]
                .paragraphs
                .iter()
                .map(|paragraph| paragraph.text.clone())
                .collect::<Vec<_>>()
        };
        let reopen = |core: &DocumentCore| {
            DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap()
        };
        for id in [39, 79] {
            let mut core = DocumentCore::from_bytes(HWPX).unwrap();
            let original = visible(&core);
            assert_eq!(original.len(), 99);
            let p = core
                .verified_format(id)
                .unwrap()
                .locations
                .remove(0)
                .paragraph;

            core.decide_text_change(id, false).unwrap();
            assert_eq!(visible(&reopen(&core)), original, "format only: {id}");

            // 옛 줄 183은 48글자를 앞에 넣으면 뒤 저장 문단의 첫 가시 글에 걸린다.
            for (offset, prefix) in [(0, "ㅁ".repeat(48)), (20, "앞".repeat(128))] {
                let mut saved = reopen(&core);
                saved.insert_text_native(0, p, offset, &prefix).unwrap();
                let mut expected = original.clone();
                let byte = expected[p].char_indices().nth(offset).unwrap().0;
                expected[p].insert_str(byte, &prefix);
                assert_eq!(visible(&saved), expected);
                let mut edited = reopen(&saved);
                assert_eq!(visible(&edited), expected, "insert: {id}, {offset}");
                edited
                    .delete_text_native(0, p, offset, prefix.chars().count())
                    .unwrap();
                assert_eq!(visible(&edited), original);
                assert_eq!(
                    visible(&reopen(&edited)),
                    original,
                    "delete: {id}, {offset}"
                );
            }
        }
    }

    #[test]
    fn format_review_refuses_orphans_and_does_not_decide_only_the_visible_part() {
        let mut core = DocumentCore::from_bytes(HWPX).unwrap();
        assert!(!core.verified_format(27).unwrap().complete);
        assert!(core.decide_text_change(27, false).is_err());
        let mut hidden = Paragraph::default();
        hidden.tracking = Some(Box::default());
        hidden
            .tracking
            .as_mut()
            .unwrap()
            .items
            .extend(markers(tc::CHAR_SHAPE, 39, 0, 1));
        core.document.sections[0].paragraphs[0]
            .tracking
            .get_or_insert_with(Default::default)
            .items
            .push(TrackedAt {
                pos: 0,
                item: TrackedItem::Hidden(Box::new(hidden)),
            });
        let before = core.document.sections[0]
            .paragraphs
            .iter()
            .map(|p| p.char_shapes.clone())
            .collect::<Vec<_>>();
        assert!(!core.verified_format(39).unwrap().complete);
        for accept in [true, false] {
            assert!(core.decide_text_change(39, accept).is_err());
            assert_eq!(tc::change_records(&core.document.doc_info).count(), 229);
            assert!(before
                .iter()
                .zip(&core.document.sections[0].paragraphs)
                .all(|(a, p)| a
                    .iter()
                    .map(|s| (s.start_pos, s.char_shape_id))
                    .eq(p.char_shapes.iter().map(|s| (s.start_pos, s.char_shape_id)))));
        }
    }
    #[test]
    fn same_format_in_body_and_protected_cell_remains_atomic() {
        let mut core = DocumentCore::from_bytes(HWPX).unwrap();
        let mut cell = crate::model::table::Cell::default();
        cell.set_cell_protect(true);
        let mut p = Paragraph::default();
        p.insert_text_at(0, "보호");
        p.tracking
            .get_or_insert_with(Default::default)
            .items
            .extend(markers(tc::PARA_SHAPE, 79, 0, 2));
        cell.paragraphs.push(p);
        let table = crate::model::table::Table {
            cells: vec![cell],
            ..Default::default()
        };
        core.document.sections[0].paragraphs[0]
            .controls
            .push(Control::Table(Box::new(table)));
        let original: Vec<_> = core.document.sections[0]
            .paragraphs
            .iter()
            .map(|p| p.para_shape_id)
            .collect();
        let result = core.verified_format(79).unwrap();
        assert!(!result.locations.is_empty() && !result.complete);
        for accept in [true, false] {
            assert!(core.decide_text_change(79, accept).is_err());
            assert_eq!(tc::change_records(&core.document.doc_info).count(), 229);
            assert_eq!(
                original,
                core.document.sections[0]
                    .paragraphs
                    .iter()
                    .map(|p| p.para_shape_id)
                    .collect::<Vec<_>>()
            );
        }
    }
}
