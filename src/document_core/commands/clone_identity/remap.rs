//! Assign identities on a detached clipboard tree, then reconnect owned refs.
use std::collections::BTreeMap;

use crate::document_core::hyperlink::{
    drawing_href, is_outline, paragraph_instance_id, set_drawing_href, set_paragraph_instance_id,
    XREF_TARGET_ENDNOTE, XREF_TARGET_FOOTNOTE,
};
use crate::error::HwpError;
use crate::model::hyperlink::{
    checked_length, hwp_link, LINK_TARGET_EQUATION, LINK_TARGET_FIGURE, LINK_TARGET_OUTLINE,
    LINK_TARGET_TABLE,
};
use crate::model::identity::{
    paragraph_ids, subject_alias, used_instance_ids,
    walk::{walk, Node},
    Allocator,
};
use crate::model::{
    control::{Control, FieldType, Parameter},
    document::Document,
    image::Picture,
    paragraph::Paragraph,
    raw_provenance::record_digest,
    shape::{common_obj_offsets, CommonObjAttr, ShapeObject},
};

/// 옛 번호가 받은 새 번호. 옛 버전에서 셀을 붙인 문서는 칸마다 같은 번호가 있으므로, 문단 목록(칸·글상자·주석)마다
/// 그 안의 번호를 따로 모아 참조를 품은 가장 안쪽 목록에서 찾는다. 겹치지 않은 번호는 어느 목록에서 찾아도 같다.
struct ReferenceMap {
    ids: BTreeMap<(usize, u32), Option<u32>>,
    /// 지금 도는 자리를 품은 목록들. 0은 조각 전체다.
    open: Vec<usize>,
    lists: usize,
}

impl Default for ReferenceMap {
    fn default() -> Self {
        Self {
            ids: BTreeMap::new(),
            open: vec![0],
            lists: 1,
        }
    }
}

impl ReferenceMap {
    fn add(&mut self, old: u32, new: u32) {
        for &list in &self.open {
            self.ids
                .entry((list, old))
                .and_modify(|value| {
                    if *value != Some(new) {
                        *value = None;
                    }
                })
                .or_insert(Some(new));
        }
    }

    fn rewrite(&self, id: &mut u32, kind: &str) -> Result<(), HwpError> {
        let found = (self.open.iter().rev()).find_map(|&list| self.ids.get(&(list, *id)));
        match found {
            Some(Some(new)) => *id = *new,
            Some(None) => {
                return Err(HwpError::RenderError(format!(
                    "ambiguous {kind} identity {id} in copied control tree"
                )))
            }
            // An external reference keeps pointing at the original document.
            None => {}
        }
        Ok(())
    }
}

#[derive(Default)]
struct References {
    subjects: ReferenceMap,
    fields: ReferenceMap,
    links: LinkTargets,
}

impl References {
    fn maps(&mut self) -> [&mut ReferenceMap; 8] {
        let links = &mut self.links;
        [
            &mut self.subjects,
            &mut self.fields,
            &mut links.outline,
            &mut links.table,
            &mut links.figure,
            &mut links.equation,
            &mut links.footnote,
            &mut links.endnote,
        ]
    }

    /// 두 번 도는 차례가 같으므로 목록은 연 차례로 가린다.
    fn follow(&mut self, node: &Node<'_>) {
        for map in self.maps() {
            match node {
                Node::Paragraphs(_) => {
                    map.open.push(map.lists);
                    map.lists += 1;
                }
                Node::End => {
                    map.open.pop();
                }
                _ => return,
            }
        }
    }
}

/// 연결선의 subject는 그리기 번호, 한글 문서 하이퍼링크는 개체 공통 번호를 쓴다.
/// 문단·표·그림·수식 사이에 같은 번호가 있어도 같은 종류의 대상만 바꾼다.
#[derive(Default)]
struct LinkTargets {
    outline: ReferenceMap,
    table: ReferenceMap,
    figure: ReferenceMap,
    equation: ReferenceMap,
    footnote: ReferenceMap,
    endnote: ReferenceMap,
}

impl LinkTargets {
    fn command(&self, command: &str, cross: bool) -> Result<Option<String>, HwpError> {
        let Some(local) = command.strip_prefix("?#") else {
            return Ok(None);
        };
        // 같은 숫자가 하이퍼링크와 상호 참조에서는 서로 다른 종류를 가리킨다.
        let targets = if cross {
            match local.split(';').nth(1) {
                Some("0") => &self.table,
                Some("1") => &self.figure,
                Some("2") => &self.equation,
                Some("3") => &self.footnote,
                Some("4") => &self.endnote,
                Some("5") => &self.outline,
                _ => return Ok(None),
            }
        } else {
            let Some(link) = hwp_link(command) else {
                return Ok(None);
            };
            match link.target_type {
                LINK_TARGET_OUTLINE => &self.outline,
                LINK_TARGET_TABLE => &self.table,
                LINK_TARGET_FIGURE => &self.figure,
                LINK_TARGET_EQUATION => &self.equation,
                _ => return Ok(None),
            }
        };
        let Some((digits, _tail)) = local.split_once([';', '|']) else {
            return Ok(None);
        };
        let Ok(old) = digits.parse::<u32>() else {
            return Ok(None);
        };
        if old == 0 {
            return Ok(None);
        }
        let mut id = old;
        targets.rewrite(&mut id, "hyperlink target")?;
        if id == old {
            return Ok(None);
        }
        // 설명과 외부 프로그램이 덧붙인 값은 다시 인코딩하지 않는다.
        checked_length(format!("?#{id}{}", &local[digits.len()..])).map(Some)
    }

    fn paragraph(
        p: &mut Paragraph,
        mut rewrite: impl FnMut(&str, bool) -> Result<Option<String>, HwpError>,
    ) -> Result<(), HwpError> {
        for index in 0..p.controls.len() {
            match &mut p.controls[index] {
                Control::Field(field)
                    if matches!(field.field_type, FieldType::Hyperlink | FieldType::CrossRef) =>
                {
                    let cross = field.field_type == FieldType::CrossRef;
                    let Some(command) = rewrite(&field.command, cross)? else {
                        continue;
                    };
                    if cross {
                        let path = command
                            .split_inclusive(';')
                            .next()
                            .unwrap_or_default()
                            .to_owned();
                        crate::document_core::queries::field_query::set_reference_command(
                            field, &path, command,
                        )?;
                        continue;
                    }
                    for item in &mut field.parameters.items {
                        if let Parameter::String {
                            name: Some(name),
                            value,
                            ..
                        } = item
                        {
                            if name == "Command" {
                                value.clone_from(&command);
                            }
                        }
                    }
                    field.raw_parameters_xml = None;
                    field.command = command;
                }
                c => {
                    if let Some(href) = drawing_href(c) {
                        if let Some(command) = rewrite(href, false)? {
                            set_drawing_href(p, index, Some(command))?;
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

/// 복사본의 번호만 새로 매기며 조각 밖 대상과 해석하지 않은 자료는 그대로 둔다.
pub(crate) fn reidentify_clipboard(
    doc: &Document,
    paras: &mut [Paragraph],
) -> Result<(), HwpError> {
    let mut used = used_instance_ids(doc);
    used.extend(paragraph_ids(paras)); // clipboard can outlive cut/source deletion
    let mut allocator = Allocator { used, next: 1 };
    reidentify_with_allocator(paras, &mut allocator)?;
    // A pasted memo needs its own number and command ids; otherwise two lists
    // would claim the same number in the same document.
    let next_memo = crate::document_core::queries::memo_query::max_memo_number(doc)
        .saturating_add(1)
        .max(1);
    crate::document_core::queries::memo_query::renumber_memos(paras, next_memo);
    crate::document_core::queries::memo_query::prune_incomplete_memos(paras)
        .map_err(|error| HwpError::RenderError(error.message))?;
    Ok(())
}

/// A request owns the allocator; each copy owns its reference maps.
pub(crate) fn reidentify_with_allocator(
    paras: &mut [Paragraph],
    allocator: &mut Allocator,
) -> Result<(), HwpError> {
    crate::model::marks::clear_position_marks(paras);
    let mut references = References::default();

    // All destinations are assigned before any forward/backward ref is resolved.
    walk(paras, |node| {
        references.follow(node);
        let References {
            subjects,
            fields,
            links,
        } = &mut references;
        match node {
            Node::Paragraphs(_) | Node::End => {}
            Node::Paragraph(para) => {
                if let Some(raw) = para.raw_header_extra.get_mut(6..10) {
                    let id = allocator.id()?;
                    links
                        .outline
                        .add(u32::from_le_bytes(raw.try_into().unwrap()), id);
                    raw.copy_from_slice(&id.to_le_bytes());
                }
            }
            Node::Control(control) => match control {
                Control::Table(table) => remap_common_raw(
                    &mut table.common,
                    &mut table.raw_ctrl_data,
                    &mut table.raw_ctrl_seal,
                    allocator,
                    &mut links.table,
                )?,
                Control::Picture(pic) => {
                    remap_picture(pic, allocator, subjects, &mut links.figure)?
                }
                Control::Equation(eq) => remap_common_raw(
                    &mut eq.common,
                    &mut eq.raw_ctrl_data,
                    &mut eq.raw_ctrl_seal,
                    allocator,
                    &mut links.equation,
                )?,
                Control::Form(form) => form.common.instance_id = allocator.common()?,
                Control::Footnote(note) => {
                    let id = allocator.id()?;
                    links.footnote.add(note.instance_id, id);
                    note.instance_id = id;
                }
                Control::Endnote(note) => {
                    let id = allocator.id()?;
                    links.endnote.add(note.instance_id, id);
                    note.instance_id = id;
                }
                Control::Field(field) => {
                    let old = field.field_id;
                    field.field_id = allocator.id()?;
                    fields.add(old, field.field_id);
                    // field.instance_id / end_field_id are shared HWPX fieldid
                    // metadata, not beginIDRef's unique target. Preserve them.
                }
                _ => {}
            },
            Node::Shape(shape) => {
                if let ShapeObject::Picture(pic) = shape {
                    remap_picture(pic, allocator, subjects, &mut links.figure)?;
                } else {
                    let old_common = shape.common().instance_id;
                    let old_drawing = shape.drawing().map(|d| d.inst_id);
                    let new_common = allocator.common()?;
                    shape.common_mut().instance_id = new_common;
                    links.figure.add(old_common, new_common);
                    let target = if let Some(drawing) = shape.drawing_mut() {
                        drawing.inst_id = allocator.id()?;
                        drawing.inst_id
                    } else {
                        new_common
                    };
                    if let Some(old) = old_drawing.filter(|id| *id != 0) {
                        subjects.add(old, target);
                    }
                    subject_common(subjects, old_common, target);
                    if let ShapeObject::Ole(ole) = shape {
                        if ole.hwpx_ole_id.is_some() {
                            ole.hwpx_ole_id = Some(allocator.id()?);
                        }
                    }
                }
            }
        }
        Ok(())
    })?;

    for map in references.maps() {
        map.lists = 1;
    }
    walk(paras, |node| {
        references.follow(node);
        let References {
            subjects,
            fields,
            links,
        } = &references;
        match node {
            Node::Paragraph(para) => {
                LinkTargets::paragraph(para, |command, cross| links.command(command, cross))?;
                // Same-paragraph ranges use control_idx, so they need no ID edit.
                for end in &mut para.orphan_field_ends {
                    fields.rewrite(&mut end.begin_id_ref, "field begin")?;
                }
            }
            Node::Shape(ShapeObject::Line(line)) => {
                if let Some(connector) = &mut line.connector {
                    if connector.start_subject_id != 0 {
                        subjects.rewrite(&mut connector.start_subject_id, "connector subject")?;
                    }
                    if connector.end_subject_id != 0 {
                        subjects.rewrite(&mut connector.end_subject_id, "connector subject")?;
                    }
                }
            }
            _ => {}
        }
        Ok(())
    })
}

/// 문단 처음에 붙이면 기존 본문은 마지막 문단으로 넘어간다. 중간에서는 첫 문단과 이어진다.
/// 합쳐진 두 개요에는 기존 문단의 번호를 쓰고, 한쪽만 개요이면 그 문단의 모양을 지킨다.
#[derive(Clone, Copy)]
struct JoinedOutline {
    id: u32,
    shape: u16,
    style: u8,
}

impl JoinedOutline {
    fn new(doc: &Document, host: &Paragraph, incoming: &Paragraph, at_start: bool) -> Self {
        let host_heading = is_outline(doc, host);
        let incoming_heading = is_outline(doc, incoming);
        let shape = if (at_start || incoming_heading) && !host_heading {
            incoming
        } else {
            host
        };
        let existing = paragraph_instance_id(host);
        Self {
            id: if existing == 0 {
                paragraph_instance_id(incoming)
            } else {
                existing
            },
            shape: shape.para_shape_id,
            style: shape.style_id,
        }
    }

    fn apply(self, p: &mut Paragraph) {
        if paragraph_instance_id(p) != self.id {
            set_paragraph_instance_id(p, self.id);
        }
        p.para_shape_id = self.shape;
        p.style_id = self.style;
    }
}

/// 붙일 문단 안에 있는 링크만 고친다. 원문에 남은 링크는 원래 개요를 계속 가리킨다.
pub(crate) fn join_clipboard_outline(
    doc: &Document,
    host: &Paragraph,
    paras: &mut [Paragraph],
    at_start: bool,
) -> Result<bool, HwpError> {
    if paras.is_empty() || (paras.len() == 1 && !is_outline(doc, &paras[0])) {
        return Ok(false);
    }
    let edge = if at_start { paras.len() - 1 } else { 0 };
    let incoming = &mut paras[edge];
    let old = paragraph_instance_id(incoming);
    let joined = JoinedOutline::new(doc, host, incoming, at_start);
    joined.apply(incoming);
    if old == 0 || old == joined.id {
        return Ok(true);
    }
    let mut links = LinkTargets::default();
    links.outline.add(old, joined.id);
    walk(paras, |node| {
        if let Node::Paragraph(p) = node {
            LinkTargets::paragraph(p, |command, cross| links.command(command, cross))?;
        }
        Ok(())
    })?;
    Ok(true)
}

/// 문서 끼워 넣기는 구역마다 자원을 따로 옮긴다. 앞뒤 문단을 합치기 전에
/// 원본과 사본의 같은 위치를 짝지어 다른 구역에 있는 링크 대상도 다시 잇는다.
impl crate::document_core::DocumentCore {
    /// 구역 설정만 남길 때 빈 문단이 개요 번호를 가져가지 않게 한다.
    pub fn split_import_head_native(&mut self, section: usize) -> Result<(), HwpError> {
        self.split_paragraph_native(section, 0, 0, None)?;
        let paras = &mut self.document.sections[section].paragraphs;
        let id = paragraph_instance_id(&paras[0]);
        if id != 0 {
            set_paragraph_instance_id(&mut paras[0], 0);
            set_paragraph_instance_id(&mut paras[1], id);
            self.document.sections[section].raw_stream = None;
        }
        Ok(())
    }

    /// 새 구역의 빈 문단에 원문의 첫 문단을 합칠 때는 원문 쪽이 링크 대상이다.
    pub fn merge_import_head_native(
        &mut self,
        section: usize,
        head: usize,
    ) -> Result<(), HwpError> {
        let next = head
            .checked_add(1)
            .ok_or_else(|| HwpError::RenderError("문단 번호 범위 초과".into()))?;
        let id = self
            .document
            .sections
            .get(section)
            .and_then(|s| s.paragraphs.get(next))
            .map_or(0, paragraph_instance_id);
        self.merge_paragraph_native(section, next)?;
        if id != 0 {
            set_paragraph_instance_id(&mut self.document.sections[section].paragraphs[head], id);
            self.document.sections[section].raw_stream = None;
        }
        Ok(())
    }

    pub fn relink_imported_sections_native(
        &mut self,
        source: &Self,
        ranges: &[(usize, usize, usize)],
        with_codes: bool,
        join_at_start: Option<bool>,
    ) -> Result<(), HwpError> {
        let invalid =
            || HwpError::RenderError("옮긴 구역의 하이퍼링크 대상을 찾지 못했습니다".into());
        let source = &source.document;
        let mut commands = Vec::new();
        if ranges.len() != source.sections.len() {
            return Err(invalid());
        }
        // 구역별로 새로 매긴 번호를 원문과 짝짓기 전에 합칠 문단의 최종 번호부터 정한다.
        if let Some(at_start) = join_at_start {
            let &(sec, first, _) = ranges.first().ok_or_else(invalid)?;
            let head = first.checked_sub(1).ok_or_else(invalid)?;
            let (target, edge) = if at_start {
                let &(dest, _, end) = ranges.last().ok_or_else(invalid)?;
                (dest, end.checked_sub(1).ok_or_else(invalid)?)
            } else {
                (sec, first)
            };
            let get = |s: usize, p: usize| {
                self.document
                    .sections
                    .get(s)
                    .and_then(|section| section.paragraphs.get(p))
                    .ok_or_else(invalid)
            };
            let joined = JoinedOutline::new(
                &self.document,
                get(sec, head)?,
                get(target, edge)?,
                at_start,
            );
            joined.apply(&mut self.document.sections[target].paragraphs[edge]);
            let head = &mut self.document.sections[sec].paragraphs[head];
            if at_start {
                if paragraph_instance_id(head) != 0 {
                    set_paragraph_instance_id(head, 0);
                }
            } else {
                joined.apply(head);
            }
        }
        let mut links = LinkTargets::default();
        for (section, &(dest, start, end)) in source.sections.iter().zip(ranges) {
            let original = section.paragraphs.get(1..).ok_or_else(invalid)?;
            let copy = self
                .document
                .sections
                .get(dest)
                .and_then(|s| s.paragraphs.get(start..end))
                .ok_or_else(invalid)?;
            if copy.len() != original.len() {
                return Err(invalid());
            }
            let codes: &[Control] = if with_codes {
                &section.paragraphs[0].controls
            } else {
                &[]
            };
            let from = link_ids(original, codes, Some(&mut commands));
            let to = link_ids(copy, &[], None);
            if from.len() != to.len() {
                return Err(invalid());
            }
            for ((kind, id), (new_kind, new)) in from.into_iter().zip(to) {
                if kind != new_kind {
                    return Err(invalid());
                }
                if id == 0 || new == 0 || id == new {
                    continue;
                }
                let map = match kind {
                    LINK_TARGET_OUTLINE => &mut links.outline,
                    LINK_TARGET_TABLE => &mut links.table,
                    LINK_TARGET_FIGURE => &mut links.figure,
                    LINK_TARGET_EQUATION => &mut links.equation,
                    XREF_TARGET_FOOTNOTE => &mut links.footnote,
                    XREF_TARGET_ENDNOTE => &mut links.endnote,
                    _ => return Err(invalid()),
                };
                map.add(id, new);
            }
        }
        // 한 문서 안에서도 두 구역이 같은 일련번호를 쓸 수 있다. 한 번 더 번호를 바꾸면
        // 이미 연결된 대상을 다른 개체로 잘못 바꾸므로 원문의 명령을 기준으로 한 번만 잇는다.
        let mut commands = commands.into_iter();
        for &(dest, start, end) in ranges {
            let section = &mut self.document.sections[dest];
            section.raw_stream = None;
            walk(&mut section.paragraphs[start..end], |node| {
                if let Node::Paragraph(p) = node {
                    LinkTargets::paragraph(p, |current, cross| {
                        if !current.starts_with("?#") {
                            return Ok(None);
                        }
                        let original = commands.next().ok_or_else(invalid)?;
                        let next = links.command(&original, cross)?.unwrap_or(original);
                        Ok((next != current).then_some(next))
                    })?;
                }
                Ok(())
            })?;
        }
        if commands.next().is_some() {
            return Err(invalid());
        }
        Ok(())
    }
}

fn link_ids(
    paras: &[Paragraph],
    mut codes: &[Control],
    mut commands: Option<&mut Vec<String>>,
) -> Vec<(u8, u32)> {
    use crate::model::identity::walk::{walk_ref, RefNode};
    let mut out = Vec::new();
    let Ok(()) = walk_ref(paras, &crate::storage::Unbounded, |node| {
        match node {
            RefNode::Paragraph(p) => {
                out.push((LINK_TARGET_OUTLINE, paragraph_instance_id(p)));
                if let Some(originals) = commands.as_deref_mut() {
                    originals.extend(p.controls.iter().filter_map(|control| {
                        let command = match control {
                            Control::Field(field)
                                if matches!(
                                    field.field_type,
                                    FieldType::Hyperlink | FieldType::CrossRef
                                ) =>
                            {
                                &field.command
                            }
                            _ => drawing_href(control)?,
                        };
                        command.starts_with("?#").then(|| command.to_owned())
                    }));
                }
                // 원본의 임시 문단에 떼어 둔 머리말과 꼬리말은 사본 첫 문단의 맨 앞에 붙는다.
                for code in std::mem::take(&mut codes) {
                    let paragraphs = match code {
                        Control::Header(header) => &header.paragraphs,
                        Control::Footer(footer) => &footer.paragraphs,
                        _ => continue,
                    };
                    out.extend(link_ids(paragraphs, &[], commands.as_deref_mut()));
                }
            }
            RefNode::Control(Control::Table(t)) => {
                out.push((LINK_TARGET_TABLE, t.common.instance_id))
            }
            RefNode::Control(Control::Picture(p)) => {
                out.push((LINK_TARGET_FIGURE, p.common.instance_id))
            }
            RefNode::Control(Control::Shape(s)) => {
                out.push((LINK_TARGET_FIGURE, s.common().instance_id))
            }
            RefNode::Control(Control::Footnote(n)) => {
                out.push((XREF_TARGET_FOOTNOTE, n.instance_id))
            }
            RefNode::Control(Control::Endnote(n)) => out.push((XREF_TARGET_ENDNOTE, n.instance_id)),
            RefNode::Control(Control::Equation(e)) => {
                out.push((LINK_TARGET_EQUATION, e.common.instance_id))
            }
            _ => {}
        }
        Ok(())
    });
    out
}

fn subject_common(map: &mut ReferenceMap, old: u32, target: u32) {
    if old != 0 {
        map.add(old, target);
        map.add(subject_alias(old), target);
    }
}

fn remap_picture(
    pic: &mut Picture,
    allocator: &mut Allocator,
    subjects: &mut ReferenceMap,
    figures: &mut ReferenceMap,
) -> Result<(), HwpError> {
    let old = pic.common.instance_id;
    pic.common.instance_id = allocator.common()?;
    subject_common(subjects, old, pic.common.instance_id);
    figures.add(old, pic.common.instance_id);
    pic.instance_id = allocator.id()?;
    // 옛 한글이 쓴 짧은 레코드에는 개체 번호 칸이 없다.
    if let Some(raw) = pic.raw_picture_extra.get_mut(1..5) {
        raw.copy_from_slice(&pic.instance_id.to_le_bytes());
    }
    Ok(())
}

fn remap_common_raw(
    common: &mut CommonObjAttr,
    raw: &mut [u8],
    seal: &mut Option<[u8; 32]>,
    allocator: &mut Allocator,
    links: &mut ReferenceMap,
) -> Result<(), HwpError> {
    let sealed_and_valid = seal.is_some_and(|digest| digest == record_digest(common));
    let old = common.instance_id;
    common.instance_id = allocator.common()?;
    links.add(old, common.instance_id);
    if !raw.is_empty() {
        let slot = raw
            .get_mut(common_obj_offsets::INSTANCE_ID)
            .ok_or_else(|| {
                HwpError::RenderError(
                    "truncated common identity payload in copied control tree".into(),
                )
            })?;
        slot.copy_from_slice(&common.instance_id.to_le_bytes());
    }
    // A previously stale seal must stay stale. Re-sealing it would revive other
    // obsolete raw properties. An unsealed source keeps its legacy raw policy.
    if sealed_and_valid {
        *seal = Some(record_digest(common));
    }
    Ok(())
}
#[test]
fn inserted_header_uses_original_link_when_the_clipboard_number_matches_the_new_destination() {
    use crate::{document_core::DocumentCore, model::header_footer::Header};
    fn picture(id: u32, target: u32) -> Control {
        Control::Picture(Box::new(Picture {
            common: CommonObjAttr {
                instance_id: id,
                ..Default::default()
            },
            href: Some(format!("?#{target};0;3;0;")),
            ..Default::default()
        }))
    }
    fn header(id: u32, target: u32) -> Control {
        Control::Header(Box::new(Header {
            paragraphs: vec![paragraph(vec![picture(id, target)])],
            ..Default::default()
        }))
    }
    fn paragraph(controls: Vec<Control>) -> Paragraph {
        Paragraph {
            controls,
            ..Default::default()
        }
    }
    let mut source = DocumentCore::new_empty();
    source.create_blank_document_native().unwrap();
    source.document.sections[0].paragraphs = vec![
        paragraph(vec![header(3, 88)]),
        paragraph(vec![picture(88, 3)]),
    ];
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    // 본문에 새로 매긴 3번이 옮기기 전 머리말 안 그림 번호와 같다.
    doc.document.sections[0].paragraphs = vec![paragraph(vec![header(14, 14), picture(3, 3)])];
    doc.relink_imported_sections_native(&source, &[(0, 0, 1)], true, None)
        .unwrap();
    let controls = &doc.document.sections[0].paragraphs[0].controls;
    let Control::Header(h) = &controls[0] else {
        panic!("머리말이 사라졌습니다")
    };
    assert_eq!(
        drawing_href(&h.paragraphs[0].controls[0]),
        Some("?#3;0;3;0;")
    );
    assert_eq!(drawing_href(&controls[1]), Some("?#14;0;3;0;"));
}

#[test]
fn joined_outline_relinks_only_references_to_its_kind_and_preserves_local_targets() {
    use crate::model::control::{Field, ParameterList};
    fn paragraph(id: u32) -> Paragraph {
        let mut p = Paragraph::default();
        set_paragraph_instance_id(&mut p, id);
        p
    }
    fn field(command: &str) -> Control {
        Control::Field(Field {
            field_type: FieldType::CrossRef,
            command: command.to_owned(),
            parameters: ParameterList {
                name: None,
                items: vec![Parameter::String {
                    name: Some("RefPath".into()),
                    value: "?#12;".into(),
                    preserve_space: false,
                }],
            },
            ..Field::default()
        })
    }
    for front in [true, false] {
        let host = paragraph(45);
        let mut pasted = [paragraph(11), paragraph(12)];
        if !front {
            pasted.reverse()
        }
        pasted[0].controls = vec![
            field("?#12;5;0;1;0;"),
            field("?#12;0;1;1;0;"),
            field("other.hwp?#12;5;0;1;0;"),
            Control::Picture(Box::new(Picture {
                href: Some("?#12;0;1;0;".into()),
                ..Default::default()
            })),
        ];
        assert!(join_clipboard_outline(&Document::default(), &host, &mut pasted, front).unwrap());
        assert_eq!(paragraph_instance_id(&pasted[usize::from(front)]), 45);
        assert_eq!(paragraph_instance_id(&pasted[usize::from(!front)]), 11);
        let [Control::Field(outline), Control::Field(table), Control::Field(ext), Control::Picture(pic)] =
            pasted[0].controls.as_slice()
        else {
            panic!("참조 부호가 달라졌습니다")
        };
        assert_eq!(outline.command, "?#45;5;0;1;0;");
        assert!(
            matches!(&outline.parameters.items[0],Parameter::String{value,..} if value=="?#45;")
        );
        assert_eq!(table.command, "?#12;0;1;1;0;");
        assert_eq!(ext.command, "other.hwp?#12;5;0;1;0;");
        assert_eq!(pic.href.as_deref(), Some("?#45;0;1;0;"));
    }
}
