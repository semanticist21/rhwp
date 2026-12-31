//! 저장 문단의 서식 기록을 표시 문단 주소에 대응시킨다. 편집할 수 없는 자리가 있으면 전체 결정을 보류하고,
//! 이전 모양을 줄 자리를 하나라도 확인할 수 없으면 거절을 보류한다.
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
    // 병합된 문단에서 뒤 저장 문단의 실제 모양을 소유하는 Break 항목.
    head: Option<usize>,
}

// 한 저장 문단 안에서 이전 모양을 줄 범위.
struct Span {
    start: usize,
    end: usize,
    current: u16,
    // 글자 범위와 함께 바꿀 문단 끝 표지의 UTF-16 자리.
    mark: Option<u32>,
    head: Option<usize>,
}

struct Review {
    id: u32,
    shape_count: usize,
    kind: u8,
    previous: u16,
    locations: Vec<Location>,
    // 삭제된 글 속의 범위 수. 캐럿을 둘 자리가 없어 위치로 보이지 않는다.
    hidden: usize,
    // 편집할 수 없는 자리가 없다.
    editable: bool,
    // 모든 자리의 이전 모양을 되돌릴 수 있다.
    complete: bool,
}

fn invalid_format() -> HwpError {
    HwpError::RenderError("변경 위치와 원래 서식을 모두 확인할 수 없습니다.".into())
}

// 보이는 글자가 이어지는 자리에서는 마지막 모양이 그 글자의 것이므로 문단 끝 표지의 후보에서 뺀다.
fn mark_shapes(p: &Paragraph, at: u32) -> std::ops::Range<usize> {
    let first = p.char_shapes.partition_point(|s| s.start_pos < at);
    let after = p.char_shapes.partition_point(|s| s.start_pos <= at);
    let followed = after > first && at < p.char_count.saturating_sub(1);
    first..after - usize::from(followed)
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
impl Review {
    fn collect(
        &mut self,
        p: &Paragraph,
        section: usize,
        paragraph: usize,
        path: &mut Vec<Step>,
        writable: bool,
        hidden: bool,
    ) {
        let id = self.id;
        if p.range_tags.iter().any(|t| raw_target(t.tag, id)) || (!writable && has_target(p, id)) {
            self.editable = false;
        }
        for (index, c) in p.controls.iter().enumerate() {
            // 도형 그룹의 자식 캡션과 바탕쪽·숨은 메모에는 같은 캐럿 주소가 없다.
            if unaddressed_target(c, id) {
                self.editable = false;
            }
            for (cell, ps) in crate::document_core::hyperlink::child_lists(c) {
                let editable = writable
                    && !matches!(c,Control::Table(table) if table.cells.get(cell).is_some_and(|v|v.cell_protect()));
                for (pi, inner) in ps.iter().enumerate() {
                    path.push((index, cell, pi));
                    self.collect(inner, section, paragraph, path, editable, hidden);
                    path.pop();
                }
            }
        }
        for m in p.tracking.iter().flat_map(|t| &t.items) {
            if let TrackedItem::Break(inner) | TrackedItem::Hidden(inner) = &m.item {
                self.collect(inner, section, paragraph, path, writable, true);
            }
        }
        let (spans, complete) = self.spans(p);
        self.complete &= complete;
        if hidden {
            self.hidden += spans.len();
            return;
        }
        self.locations.extend(spans.into_iter().map(|s| Location {
            section,
            paragraph,
            path: path.clone(),
            start: s.start,
            end: s.end,
            current: s.current,
            head: s.head,
        }));
    }

    // 이 저장 문단에 걸린 범위와, 범위를 빠짐없이 확인했는지.
    fn spans(&self, p: &Paragraph) -> (Vec<Span>, bool) {
        let (id, shape_count) = (self.id, self.shape_count);
        let mut spans = Vec::new();
        let mut complete = true;
        let Some(history) = &p.tracking else {
            return (spans, complete);
        };
        let mut head = None;
        let mut open = None;
        let mut other_format = 0u32;
        for (index, m) in history.items.iter().enumerate() {
            match &m.item {
                TrackedItem::Break(_) => {
                    if open.is_some() {
                        complete = false;
                    }
                    head = Some(index);
                }
                TrackedItem::Hidden(inner) => {
                    if open.is_some()
                        && self.kind == tc::CHAR_SHAPE
                        && !inner.text.is_empty()
                        && !has_target(inner, id)
                    {
                        // 표시 범위 속 다른 저장 글의 모양을 함께 바꾸지 않는다.
                        complete = false;
                    }
                }
                TrackedItem::Begin { kind, change, mark } if *change == id => {
                    if *kind != self.kind || open.replace((index, m.pos, head, *mark)).is_some() {
                        complete = false;
                    }
                }
                TrackedItem::End {
                    kind,
                    change,
                    paraend,
                    ..
                } if *change == id => {
                    let Some((first, from, owner, shape)) = open.take() else {
                        complete = false;
                        continue;
                    };
                    let to = m.pos;
                    if *kind != self.kind || owner != head || from > to {
                        complete = false;
                        continue;
                    }
                    let start = p.utf16_pos_to_char_idx(from);
                    let end = p.utf16_pos_to_char_idx(to);
                    if self.kind == tc::CHAR_SHAPE && from == to {
                        // 글자가 없는 범위는 문단 끝 표지나 빈 run의 모양만 가진다.
                        let shapes = &p.char_shapes[mark_shapes(p, to)];
                        let current = shape
                            .checked_sub(1)
                            .or_else(|| shapes.last().map(|s| s.char_shape_id))
                            .or_else(|| p.char_shape_id_at(start))
                            .and_then(|v| u16::try_from(v).ok())
                            .filter(|v| usize::from(*v) < shape_count);
                        let Some(current) = current else {
                            complete = false;
                            continue;
                        };
                        spans.push(Span {
                            start,
                            end: start,
                            current,
                            mark: Some(to),
                            head: None,
                        });
                        continue;
                    }
                    if self.kind == tc::CHAR_SHAPE
                        && (axis(p, start) != from
                            || ![axis(p, end), format_end(p, start, end)].contains(&to))
                    {
                        complete = false;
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
                        // 문단 모양은 문단 전체의 것이므로 범위가 문단 일부만 덮어도 그 저장 문단을 가리킨다.
                        if from < head_start
                            || (to > head_end
                                && !(to == p.char_count.saturating_sub(1)
                                    && end == p.char_offsets.len()
                                    && head_end == axis(p, end)))
                            || usize::from(shape) >= shape_count
                        {
                            complete = false;
                            continue;
                        }
                        spans.push(Span {
                            start,
                            end,
                            current: shape,
                            mark: None,
                            head,
                        });
                    } else {
                        let crosses_format = history.items[first+1..index].iter().any(|entry| {
                            matches!(&entry.item, TrackedItem::Begin{kind,..} | TrackedItem::End{kind,..} if *kind == tc::CHAR_SHAPE)
                        });
                        if start >= end
                            || !review_span(p, start, end, true)
                            || crosses_format
                            || other_format > 0
                        {
                            complete = false;
                            continue;
                        }
                        let mut at = start;
                        while at < end {
                            let Some(shape) = p
                                .char_shape_id_at(at)
                                .and_then(|id| u16::try_from(id).ok())
                                .filter(|id| usize::from(*id) < shape_count)
                            else {
                                complete = false;
                                break;
                            };
                            let following = p
                                .char_shapes
                                .iter()
                                .find(|r| r.start_pos > p.char_offsets[at] && r.start_pos < to)
                                .map_or(end, |r| p.utf16_pos_to_char_idx(r.start_pos));
                            if following <= at {
                                complete = false;
                                break;
                            }
                            spans.push(Span {
                                start: at,
                                end: following,
                                current: shape,
                                mark: (*paraend && following == end).then_some(to),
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
        (spans, complete && open.is_none())
    }

    // 이전 모양을 되돌리고(수락이면 그대로 두고) 이 기록의 표지를 지운다.
    fn settle(&self, p: &mut Paragraph, accept: bool) -> Result<bool, HwpError> {
        let mut changed = false;
        if has_own_target(p, self.id) {
            changed = true;
            if !accept {
                for span in self.spans(p).0 {
                    self.restore(p, &span)?;
                }
            }
            p.invalidate_format_layout_inputs();
        }
        if let Some(history) = &mut p.tracking {
            history.items.retain(|m| !target(&m.item, self.id));
            for m in &mut history.items {
                if let TrackedItem::Break(inner) | TrackedItem::Hidden(inner) = &mut m.item {
                    changed |= self.settle(inner, accept)?;
                }
            }
            if history.items.is_empty() {
                p.tracking = None;
            }
        }
        visit_owned(p, &mut |children, _, _| {
            for child in children {
                changed |= self.settle(child, accept)?;
            }
            Ok(())
        })?;
        Ok(changed)
    }

    fn restore(&self, p: &mut Paragraph, span: &Span) -> Result<(), HwpError> {
        if self.kind == tc::PARA_SHAPE {
            match span.head {
                None => p.para_shape_id = self.previous,
                Some(i) => match &mut p.tracking.as_mut().ok_or_else(invalid_format)?.items[i].item
                {
                    TrackedItem::Break(head) => head.para_shape_id = self.previous,
                    _ => return Err(invalid_format()),
                },
            }
            return Ok(());
        }
        let previous = u32::from(self.previous);
        if span.start < span.end {
            p.apply_char_shape_range(span.start, span.end, previous);
        }
        let Some(at) = span.mark else {
            return Ok(());
        };
        // 글이 없는 문단은 서식이 개체 자리까지 문단 전체에 걸린다. 끝 표지만 되돌리면 표의 줄 높이와
        // 이어 칠 글의 모양이 바뀐 채 남는다.
        if p.text.is_empty() && !holds_other_storage(p) {
            let mut restored = false;
            for shape in &mut p.char_shapes {
                if shape.char_shape_id == u32::from(span.current) {
                    shape.char_shape_id = previous;
                    restored = true;
                }
            }
            if restored {
                return Ok(());
            }
        }
        let shapes = mark_shapes(p, at);
        if shapes.is_empty() && at >= p.char_count.saturating_sub(1) {
            p.char_shapes.insert(
                shapes.start,
                crate::model::paragraph::CharShapeRef {
                    start_pos: at,
                    char_shape_id: previous,
                },
            );
            return Ok(());
        }
        // 같은 자리에 다른 저장 문단의 끝 표지가 겹치면 이 변경이 준 모양만 되돌린다.
        for shape in &mut p.char_shapes[shapes] {
            if shape.char_shape_id == u32::from(span.current) {
                shape.char_shape_id = previous;
            }
        }
        Ok(())
    }
}

// 합친 문단의 머리나 숨은 원문처럼 다른 저장 글이 함께 들었는가.
fn holds_other_storage(p: &Paragraph) -> bool {
    p.tracking
        .iter()
        .flat_map(|t| &t.items)
        .any(|m| matches!(&m.item, TrackedItem::Break(_) | TrackedItem::Hidden(_)))
}

fn has_own_target(p: &Paragraph, id: u32) -> bool {
    p.tracking
        .iter()
        .flat_map(|t| &t.items)
        .any(|m| target(&m.item, id))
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
            hidden: 0,
            editable: !doc.header.distribution,
            complete: true,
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
                review.editable = false;
            }
            for (pi, p) in sec.paragraphs.iter().enumerate() {
                review.collect(p, si, pi, &mut Vec::new(), true, false);
            }
        }
        review.locations.retain(
            |l| match self.format_path(l.section, l.paragraph, &l.path) {
                Ok(path) => {
                    review.editable &= path.editable;
                    true
                }
                Err(_) => {
                    review.editable = false;
                    false
                }
            },
        );
        // HWPX에서 글과 연결이 끊긴 기록은 되돌릴 자리가 없어 수락만 할 수 있다.
        review.complete &= review.editable && review.locations.len() + review.hidden > 0;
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
        Ok(json!({"previousShapeId":review.previous,"previousProperties":props(review.previous,review.locations.first().map_or(0,|l|l.section))?,"canAccept":review.editable,"canDecide":review.complete,"locations":locations}).to_string())
    }

    pub(super) fn apply_verified_format(
        &self,
        doc: &mut Document,
        id: u32,
        accept: bool,
    ) -> Result<usize, HwpError> {
        let review = self.verified_format(id)?;
        if !review.editable || !(accept || review.complete) {
            return Err(invalid_format());
        }
        for s in &mut doc.sections {
            let mut changed = false;
            for p in &mut s.paragraphs {
                changed |= review.settle(p, accept)?;
            }
            if changed {
                s.raw_stream = None;
            }
        }
        // 연결된 글이 없는 기록을 수락하면 기록만 지운다.
        Ok((review.locations.len() + review.hidden).max(1))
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
    fn every_stored_format_change_can_be_accepted_and_rejected() {
        for (source, orphans) in [(HWP, &[][..]), (HWPX, &[27, 34, 71, 86, 101][..])] {
            let core = DocumentCore::from_bytes(source).unwrap();
            let refused: Vec<_> = (1..=229)
                .filter(|&id| {
                    core.verified_format(id)
                        .is_ok_and(|r| !r.editable || !r.complete)
                })
                .collect();
            assert_eq!(refused, orphans);
            let visible = |core: &DocumentCore| {
                core.document.sections[0]
                    .paragraphs
                    .iter()
                    .map(|p| p.text.clone())
                    .collect::<Vec<_>>()
            };
            let shapes = |core: &DocumentCore| {
                core.document.sections[0]
                    .paragraphs
                    .iter()
                    .map(|p| {
                        (0..p.char_offsets.len())
                            .map(|i| p.char_shape_id_at(i))
                            .collect::<Vec<_>>()
                    })
                    .collect::<Vec<_>>()
            };
            for id in [10, 24, 30, 46, 73, 83, 84, 95] {
                for accept in [true, false] {
                    let mut core = DocumentCore::from_bytes(source).unwrap();
                    let review = core.verified_format(id).unwrap();
                    let mut expected = shapes(&core);
                    if !accept && review.kind == tc::CHAR_SHAPE {
                        for l in review.locations.iter().filter(|l| l.path.is_empty()) {
                            expected[l.paragraph][l.start..l.end]
                                .fill(Some(u32::from(review.previous)));
                        }
                    }
                    core.decide_text_change(id, accept).unwrap();
                    assert_eq!(shapes(&core), expected, "{id} {accept}");
                    for bytes in [
                        core.export_hwpx_native().unwrap(),
                        core.export_hwp_native().unwrap(),
                    ] {
                        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
                        assert_eq!(visible(&reopened), visible(&core), "{id} {accept}");
                        assert_eq!(shapes(&reopened), expected, "{id} {accept} saved");
                        assert_eq!(tc::change_records(&reopened.document.doc_info).count(), 228);
                    }
                }
            }
        }
    }

    #[test]
    fn a_record_without_text_is_only_accepted_and_a_partly_verified_one_is_not_rejected() {
        let mut core = DocumentCore::from_bytes(HWPX).unwrap();
        assert!(core.decide_text_change(27, false).is_err());
        assert_eq!(tc::change_records(&core.document.doc_info).count(), 229);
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
        let before = format!("{:?}", core.document.sections[0].paragraphs);
        assert!(core.decide_text_change(39, false).is_err());
        assert_eq!(
            format!("{:?}", core.document.sections[0].paragraphs),
            before
        );
        core.decide_text_change(39, true).unwrap();
        core.decide_text_change(27, true).unwrap();
        assert_eq!(tc::change_records(&core.document.doc_info).count(), 227);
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
        assert!(!result.locations.is_empty() && !result.editable);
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
