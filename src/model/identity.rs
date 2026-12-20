//! Shared identity reservations for editing and serialization (#3587).
//! Existing objects (including duplicate identities) stay untouched. Walk the owned IR;
//! dimensions, clock time and wrapping hashes cannot establish uniqueness.
use std::collections::BTreeSet;

use crate::error::HwpError;
use crate::model::control::Control;
use crate::model::document::Document;
use crate::model::paragraph::Paragraph;
use crate::model::shape::{common_obj_offsets, Caption, ShapeObject};

pub(crate) mod walk;

enum Node<'a> {
    Paragraphs(&'a [Paragraph]),
    Control(&'a Control),
    Shape(&'a ShapeObject),
    Ole(&'a crate::model::shape::OleShape),
}

fn push_caption<'a>(pending: &mut Vec<Node<'a>>, caption: Option<&'a Caption>) {
    if let Some(caption) = caption {
        pending.push(Node::Paragraphs(&caption.paragraphs));
    }
}

fn reserve_raw(used: &mut BTreeSet<u32>, slot: Option<&[u8]>) {
    if let Some([a, b, c, d]) = slot {
        used.insert(u32::from_le_bytes([*a, *b, *c, *d]));
    }
}

/// 같은 문서에서 삭제하거나 되돌린 개체의 번호를 다시 내주지 않는다.
/// 편집을 시작할 때의 시작점과 별개로 중첩 개체와 원본 레코드의 번호도 매번 대조한다.
#[derive(Default)]
pub(crate) struct TargetIds {
    object: std::cell::Cell<u32>,
    equation: std::cell::Cell<u32>,
}

impl TargetIds {
    pub(crate) fn start(&self, seed: u32) {
        self.object.set(self.object.get().max(seed & 0x07ff_ffff));
        self.equation
            .set(self.equation.get().max(seed & 0x01ff_ffff));
    }

    pub(crate) fn allocate(&self, document: &Document, equation: bool) -> Result<u32, HwpError> {
        // 한컴 수식의 상위 비트와 일반 도형의 bit30을 유지한다.
        let (cursor, prefix, limit) = if equation {
            (&self.equation, 0x4400_0000, 0x03ff_ffff)
        } else {
            (&self.object, 0x5000_0000, 0x0fff_ffff)
        };
        let used = used_instance_ids(document);
        for sequence in (cursor.get() + 1)..=limit {
            let id = prefix | sequence;
            if !used.contains(&id) && !used.contains(&subject_alias(id)) {
                cursor.set(sequence);
                return Ok(id);
            }
        }
        Err(HwpError::RenderError(
            "개체 번호를 더 이상 매길 수 없습니다".into(),
        ))
    }
}

pub(crate) fn used_instance_ids(document: &Document) -> BTreeSet<u32> {
    let mut pending = Vec::new();
    for section in &document.sections {
        pending.push(Node::Paragraphs(&section.paragraphs));
        for master in &section.section_def.master_pages {
            pending.push(Node::Paragraphs(&master.paragraphs));
        }
    }
    collect_ids(pending, |_| {})
}

pub(crate) fn paragraph_ids(paragraphs: &[Paragraph]) -> BTreeSet<u32> {
    collect_ids(vec![Node::Paragraphs(paragraphs)], |_| {})
}

pub(crate) fn has_unassigned_forms(section: &crate::model::document::Section) -> bool {
    let mut pending = vec![Node::Paragraphs(&section.paragraphs)];
    for master in &section.section_def.master_pages {
        pending.push(Node::Paragraphs(&master.paragraphs));
    }
    let mut found = false;
    collect_ids(pending, |form| {
        found |= form.common.attr == 0 && form.common.instance_id == 0;
    });
    found
}

fn collect_ids(
    mut pending: Vec<Node<'_>>,
    mut on_form: impl FnMut(&crate::model::control::FormObject),
) -> BTreeSet<u32> {
    let mut used = BTreeSet::new();
    // Explicit work stack avoids recursive calls on nested tables/groups.
    while let Some(node) = pending.pop() {
        match node {
            Node::Paragraphs(paragraphs) => {
                for paragraph in paragraphs {
                    if let Some(raw) = paragraph.raw_header_extra.get(6..10) {
                        used.insert(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]));
                    }
                    used.extend(paragraph.field_ranges.iter().map(|r| r.end_field_id));
                    for end in &paragraph.orphan_field_ends {
                        used.extend([end.begin_id_ref, end.field_id]);
                    }
                    pending.extend(paragraph.controls.iter().map(Node::Control));
                }
            }
            Node::Control(control) => match control {
                Control::Table(table) => {
                    used.insert(table.common.instance_id);
                    if let Some(raw) = table.raw_ctrl_data.get(common_obj_offsets::INSTANCE_ID) {
                        used.insert(u32::from_le_bytes([raw[0], raw[1], raw[2], raw[3]]));
                    }
                    for cell in &table.cells {
                        pending.push(Node::Paragraphs(&cell.paragraphs));
                    }
                    push_caption(&mut pending, table.caption.as_ref());
                }
                Control::Shape(shape) => pending.push(Node::Shape(shape)),
                Control::Picture(picture) => {
                    used.insert(picture.common.instance_id);
                    used.insert(picture.instance_id);
                    reserve_raw(&mut used, picture.raw_picture_extra.get(1..5));
                    used.insert(subject_alias(picture.common.instance_id));
                    push_caption(&mut pending, picture.caption.as_ref());
                }
                Control::Equation(equation) => {
                    push_caption(&mut pending, equation.caption.as_ref());
                    used.insert(equation.common.instance_id);
                    reserve_raw(
                        &mut used,
                        equation.raw_ctrl_data.get(common_obj_offsets::INSTANCE_ID),
                    );
                }
                Control::Form(form) => {
                    used.insert(form.common.instance_id);
                    on_form(form);
                }
                Control::Header(header) => pending.push(Node::Paragraphs(&header.paragraphs)),
                Control::Footer(footer) => pending.push(Node::Paragraphs(&footer.paragraphs)),
                Control::Footnote(note) => {
                    used.insert(note.instance_id);
                    pending.push(Node::Paragraphs(&note.paragraphs));
                }
                Control::Endnote(note) => {
                    used.insert(note.instance_id);
                    pending.push(Node::Paragraphs(&note.paragraphs));
                }
                Control::HiddenComment(comment) => {
                    pending.push(Node::Paragraphs(&comment.paragraphs));
                }
                Control::Field(field) => {
                    used.insert(field.field_id);
                    used.extend(field.instance_id);
                    pending.push(Node::Paragraphs(&field.memo_paragraphs));
                }
                Control::SectionDef(section) => {
                    for master in &section.master_pages {
                        pending.push(Node::Paragraphs(&master.paragraphs));
                    }
                }
                _ => {}
            },
            Node::Shape(shape) => {
                used.insert(shape.common().instance_id);
                used.insert(subject_alias(shape.common().instance_id));
                if let Some(drawing) = shape.drawing() {
                    used.insert(drawing.inst_id);
                    if let Some(textbox) = &drawing.text_box {
                        pending.push(Node::Paragraphs(&textbox.paragraphs));
                    }
                    push_caption(&mut pending, drawing.caption.as_ref());
                }
                match shape {
                    ShapeObject::Line(line) => {
                        if let Some(connector) = &line.connector {
                            used.extend([connector.start_subject_id, connector.end_subject_id]);
                        }
                    }
                    ShapeObject::Group(group) => {
                        pending.extend(group.children.iter().map(Node::Shape));
                        push_caption(&mut pending, group.caption.as_ref());
                    }
                    ShapeObject::Picture(picture) => {
                        used.insert(picture.instance_id);
                        reserve_raw(&mut used, picture.raw_picture_extra.get(1..5));
                        push_caption(&mut pending, picture.caption.as_ref());
                    }
                    ShapeObject::Chart(chart) => {
                        push_caption(&mut pending, chart.caption.as_ref());
                    }
                    ShapeObject::Ole(ole) => {
                        used.extend(ole.hwpx_ole_id);
                        push_caption(&mut pending, ole.caption.as_ref());
                        if let Some(fallback) = &ole.chart_switch_fallback {
                            pending.push(Node::Ole(fallback));
                        }
                    }
                    _ => {}
                }
            }
            Node::Ole(ole) => {
                // Opaque OLE is not a clonable B source, but its modeled fallback
                // still owns IDs that a new block must not capture.
                used.extend([
                    ole.common.instance_id,
                    subject_alias(ole.common.instance_id),
                    ole.drawing.inst_id,
                ]);
                used.extend(ole.hwpx_ole_id);
                if let Some(textbox) = &ole.drawing.text_box {
                    pending.push(Node::Paragraphs(&textbox.paragraphs));
                }
                push_caption(&mut pending, ole.drawing.caption.as_ref());
                push_caption(&mut pending, ole.caption.as_ref());
                if let Some(fallback) = &ole.chart_switch_fallback {
                    pending.push(Node::Ole(fallback));
                }
            }
        }
    }
    used
}

// Same legacy subject alias accepted by update_connected_lines_native.
pub(crate) fn subject_alias(common_id: u32) -> u32 {
    if common_id == 0 {
        0
    } else {
        (common_id & 0x3fff_ffff) + 1
    }
}

pub(crate) struct Allocator {
    pub(crate) used: BTreeSet<u32>,
    pub(crate) next: u64,
}

impl Allocator {
    pub(crate) fn id(&mut self) -> Result<u32, HwpError> {
        // First unused positive ID. The cursor is shared for an entire clone,
        // avoiding repeated rescans from 1 for every nested object.
        while self.next <= u32::MAX as u64 {
            let candidate = self.next as u32;
            self.next += 1;
            if self.used.insert(candidate) {
                return Ok(candidate);
            }
        }
        Err(HwpError::RenderError(
            "object instance identity space exhausted".into(),
        ))
    }

    pub(crate) fn common(&mut self) -> Result<u32, HwpError> {
        loop {
            let candidate = self.id()?;
            // Do not introduce an alias that can capture another object's ref.
            if self.used.insert(subject_alias(candidate)) {
                return Ok(candidate);
            }
        }
    }
}
