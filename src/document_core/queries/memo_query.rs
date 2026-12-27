//! Memo (HWP `MEMO/` field) reading and editing.
//!
//! A memo is a field control whose command starts with `MEMO/` and whose body
//! paragraphs are stored in the model (`Field::memo_paragraphs`). HWP5 keeps the
//! body in a list after the section's last body paragraph; HWPX keeps it in the
//! field's `subList`. This module exposes one document-order list and the edits
//! the editor needs: insert, set text, remove.
//!
//! The field command is the HWP5 shape:
//! `MEMO/<memoShapeIDRef>/<Number>/<id1>/<id2>/<Author>/\;;`.
//! Hancom writes the control record with `%unk` and the opening field character
//! with `%%me`; the serializer keeps that split for every memo field.

use std::collections::{HashMap, HashSet};

use super::field_slots::{field_anchor, wrap_field_slots, FieldAnchor, FieldPoint};
use crate::document_core::helpers::json_escape;
use crate::document_core::queries::field_query::{shape_lists, FieldLocation, NestedEntry};
use crate::document_core::DocumentCore;
use crate::model::control::{Control, Field, FieldType, Parameter};
use crate::model::document::Document;
use crate::model::paragraph::{OrphanFieldEnd, Paragraph};
use crate::parser::tags;

/// Maximum memo text size in UTF-16 code units.
pub const MEMO_TEXT_MAX_UNITS: usize = 100_000;
/// Maximum memo author size in UTF-16 code units.
pub const MEMO_AUTHOR_MAX_UNITS: usize = 64;

/// What went wrong with a memo request. The wasm layer turns this into the
/// `{ok:false,code,message}` envelope the app expects.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MemoErrorCode {
    NotFound,
    InvalidRange,
    Overlap,
    UnsupportedPlace,
    ReadOnly,
    TextTooLong,
    InvalidAuthor,
    InsertFailed,
    RemoveFailed,
}

impl MemoErrorCode {
    pub fn as_str(self) -> &'static str {
        match self {
            MemoErrorCode::NotFound => "memo_not_found",
            MemoErrorCode::InvalidRange => "memo_invalid_range",
            MemoErrorCode::Overlap => "memo_overlap",
            MemoErrorCode::UnsupportedPlace => "memo_unsupported_place",
            MemoErrorCode::ReadOnly => "memo_read_only",
            MemoErrorCode::TextTooLong => "memo_text_too_long",
            MemoErrorCode::InvalidAuthor => "memo_invalid_author",
            MemoErrorCode::InsertFailed => "memo_insert_failed",
            MemoErrorCode::RemoveFailed => "memo_remove_failed",
        }
    }
}

#[derive(Debug, Clone)]
pub struct MemoError {
    pub code: MemoErrorCode,
    pub message: String,
}

impl MemoError {
    pub fn new(code: MemoErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
        }
    }

    pub fn to_json(&self) -> String {
        format!(
            "{{\"ok\":false,\"code\":\"{}\",\"message\":\"{}\"}}",
            self.code.as_str(),
            json_escape(&self.message)
        )
    }

    fn not_found(id: u32) -> Self {
        Self::new(MemoErrorCode::NotFound, format!("메모 {} 없음", id))
    }

    fn invalid_range(message: impl Into<String>) -> Self {
        Self::new(MemoErrorCode::InvalidRange, message)
    }

    fn overlap() -> Self {
        Self::new(MemoErrorCode::Overlap, "이미 메모가 있는 범위")
    }

    fn unsupported_place(place: &str) -> Self {
        Self::new(
            MemoErrorCode::UnsupportedPlace,
            format!("{place} 안의 메모는 고칠 수 없음"),
        )
    }

    fn read_only(reason: &str) -> Self {
        Self::new(
            MemoErrorCode::ReadOnly,
            format!("메모를 고칠 수 없음: {reason}"),
        )
    }

    fn text_too_long() -> Self {
        Self::new(MemoErrorCode::TextTooLong, "메모 글자가 너무 김")
    }

    fn invalid_author() -> Self {
        Self::new(MemoErrorCode::InvalidAuthor, "메모 작성자 이름이 너무 김")
    }

    fn insert_failed(message: impl Into<String>) -> Self {
        Self::new(MemoErrorCode::InsertFailed, message)
    }

    fn remove_failed(message: impl Into<String>) -> Self {
        Self::new(MemoErrorCode::RemoveFailed, message)
    }
}

/// One memo found in the document, in document order.
#[derive(Debug, Clone)]
struct MemoHit {
    id: u32,
    place: &'static str,
    /// Present only where the API can edit (body, table cell, text box).
    location: Option<FieldLocation>,
    control_idx: usize,
    field: Field,
    anchor: FieldAnchor,
    section_index: usize,
    para_index: Option<usize>,
}

#[derive(Default)]
struct MemoInput {
    author: String,
    text: String,
    created: Option<MemoTime>,
    end_para_index: Option<usize>,
    logical: bool,
}

/// Memo numbers are document-wide; the next one is one past the largest.
pub(crate) fn max_memo_number(doc: &Document) -> u32 {
    fn walk(paragraphs: &[Paragraph], max: &mut u32) {
        for para in paragraphs {
            for ctrl in &para.controls {
                match ctrl {
                    Control::Field(field) if field.is_memo() => {
                        *max = (*max).max(memo_number(field));
                    }
                    Control::Table(table) => {
                        for cell in &table.cells {
                            walk(&cell.paragraphs, max);
                        }
                    }
                    Control::Equation(eq) => {
                        if let Some(cap) = &eq.caption {
                            walk(&cap.paragraphs, max);
                        }
                    }
                    Control::Shape(shape) => {
                        for (_, list) in shape_lists(shape) {
                            walk(list, max);
                        }
                    }
                    Control::Header(h) => walk(&h.paragraphs, max),
                    Control::Footer(f) => walk(&f.paragraphs, max),
                    Control::Footnote(note) => walk(&note.paragraphs, max),
                    Control::Endnote(note) => walk(&note.paragraphs, max),
                    _ => {}
                }
            }
        }
    }

    let mut max = 0;
    for section in &doc.sections {
        walk(&section.paragraphs, &mut max);
    }
    max
}

/// The memo number a field names, from the trailing slot or else the command.
pub(crate) fn memo_number(field: &Field) -> u32 {
    if field.memo_index != 0 {
        return field.memo_index;
    }
    field
        .command
        .split('/')
        .nth(2)
        .and_then(|token| token.parse().ok())
        .unwrap_or(0)
}

fn command_tokens(field: &Field) -> Vec<&str> {
    field.command.split('/').collect()
}

/// 메모 지은이를 바꾼다. 필드 명령과 HWPX 매개변수에 겹쳐 적힌 자리를 모두 고친다.
pub(crate) fn set_memo_author(field: &mut Field, author: &str) -> Result<(), MemoError> {
    if author.contains(['/', '\\', ';']) {
        return Err(MemoError::invalid_author());
    }
    let mut parts: Vec<_> = field.command.split('/').collect();
    if parts.first() == Some(&"MEMO") && parts.len() > 5 {
        parts[5] = author;
        field.command = parts.join("/");
    }
    field.raw_parameters_xml = None;
    for item in &mut field.parameters.items {
        if let Parameter::String {
            name: Some(key),
            value,
            ..
        } = item
        {
            match key.as_str() {
                "Author" => *value = author.to_string(),
                "Command" => *value = field.command.clone(),
                _ => {}
            }
        }
    }
    Ok(())
}

pub(crate) fn memo_author(field: &Field) -> String {
    parameter_string(field, "Author")
        .or_else(|| command_tokens(field).get(5).map(|s| (*s).to_string()))
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn memo_date(field: &Field) -> Option<String> {
    crate::model::memo_time::utc_date(&field.command)
        .or_else(|| parameter_string(field, "CreateDateTime"))
        .or_else(|| parameter_string(field, "Date"))
}

fn parameter_string(field: &Field, name: &str) -> Option<String> {
    field.parameters.items.iter().find_map(|item| match item {
        Parameter::String {
            name: Some(key),
            value,
            ..
        } if key == name => Some(value.clone()),
        _ => None,
    })
}

fn memo_text(field: &Field) -> String {
    field
        .memo_paragraphs
        .iter()
        .map(|para| para.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

/// Only the list number changes on copy. Preserve the source FILETIME and other tokens.
fn rewritten_memo_command(field: &Field, number: u32) -> String {
    let mut parts: Vec<_> = field.command.split('/').collect();
    let number = number.to_string();
    if parts.first() == Some(&"MEMO") && parts.len() >= 3 {
        parts[2] = &number;
    }
    parts.join("/")
}

/// Carry a new memo number into the HWPX parameters. The HWPX writer prefers
/// the parameters over the command, so a renumbered memo must not keep the
/// copied `Number`, `ID` and `Command`; the verbatim original is dropped.
fn set_memo_parameters(field: &mut Field, number: u32) {
    field.raw_parameters_xml = None;
    for item in &mut field.parameters.items {
        match item {
            Parameter::Integer {
                name: Some(key),
                value,
            } if key == "Number" => *value = number as i64,
            Parameter::String {
                name: Some(key),
                value,
                ..
            } => match key.as_str() {
                "Number" => *value = number.to_string(),
                "ID" => *value = format!("memo{number}"),
                "Command" => *value = field.command.clone(),
                _ => {}
            },
            _ => {}
        }
    }
}

/// Give every memo in a detached copy a fresh document-wide number. Used after
/// clipboard identities are remapped; the body travels with the field.
pub(crate) fn renumber_memos(paragraphs: &mut [Paragraph], mut next: u32) -> u32 {
    let mut numbers = HashMap::new();

    fn walk(paragraphs: &mut [Paragraph], next: &mut u32, numbers: &mut HashMap<u32, u32>) {
        for para in paragraphs {
            for ctrl in &mut para.controls {
                match ctrl {
                    Control::Field(field) if field.is_memo() => {
                        *next = (*next).max(1);
                        field.memo_index = *next;
                        field.command = rewritten_memo_command(field, *next);
                        set_memo_parameters(field, *next);
                        numbers.insert(field.field_id, *next);
                        *next = next.saturating_add(1).max(1);
                        walk(&mut field.memo_paragraphs, next, numbers);
                    }
                    Control::Table(table) => {
                        for cell in &mut table.cells {
                            walk(&mut cell.paragraphs, next, numbers);
                        }
                    }
                    Control::Shape(shape) => walk_shape(shape, next, numbers),
                    Control::Equation(eq) => {
                        if let Some(cap) = &mut eq.caption {
                            walk(&mut cap.paragraphs, next, numbers);
                        }
                    }
                    Control::Header(header) => walk(&mut header.paragraphs, next, numbers),
                    Control::Footer(footer) => walk(&mut footer.paragraphs, next, numbers),
                    Control::Footnote(note) => walk(&mut note.paragraphs, next, numbers),
                    Control::Endnote(note) => walk(&mut note.paragraphs, next, numbers),
                    _ => {}
                }
            }
        }
    }

    fn walk_shape(
        shape: &mut crate::model::shape::ShapeObject,
        next: &mut u32,
        numbers: &mut HashMap<u32, u32>,
    ) {
        use crate::model::shape::ShapeObject;
        if let Some(drawing) = shape.drawing_mut() {
            if let Some(text_box) = &mut drawing.text_box {
                walk(&mut text_box.paragraphs, next, numbers);
            }
            if let Some(caption) = &mut drawing.caption {
                walk(&mut caption.paragraphs, next, numbers);
            }
        }
        if let ShapeObject::Group(group) = shape {
            for child in &mut group.children {
                walk_shape(child, next, numbers);
            }
            if let Some(caption) = &mut group.caption {
                walk(&mut caption.paragraphs, next, numbers);
            }
        }
    }

    fn update_ends(paragraphs: &mut [Paragraph], numbers: &HashMap<u32, u32>) {
        for para in paragraphs {
            for end in &mut para.orphan_field_ends {
                if let Some(number) = numbers.get(&end.begin_id_ref) {
                    end.memo_index = *number;
                    if end.begin_ctrl_id == 0 {
                        end.begin_ctrl_id = tags::FIELD_MEMO;
                    }
                }
            }
            for ctrl in &mut para.controls {
                match ctrl {
                    Control::Field(field) => update_ends(&mut field.memo_paragraphs, numbers),
                    Control::Table(table) => {
                        for cell in &mut table.cells {
                            update_ends(&mut cell.paragraphs, numbers);
                        }
                    }
                    Control::Shape(shape) => update_shape(shape, numbers),
                    Control::Equation(eq) => {
                        if let Some(cap) = &mut eq.caption {
                            update_ends(&mut cap.paragraphs, numbers);
                        }
                    }
                    Control::Header(header) => update_ends(&mut header.paragraphs, numbers),
                    Control::Footer(footer) => update_ends(&mut footer.paragraphs, numbers),
                    Control::Footnote(note) => update_ends(&mut note.paragraphs, numbers),
                    Control::Endnote(note) => update_ends(&mut note.paragraphs, numbers),
                    _ => {}
                }
            }
        }
    }

    fn update_shape(shape: &mut crate::model::shape::ShapeObject, numbers: &HashMap<u32, u32>) {
        use crate::model::shape::ShapeObject;
        if let Some(drawing) = shape.drawing_mut() {
            if let Some(text_box) = &mut drawing.text_box {
                update_ends(&mut text_box.paragraphs, numbers);
            }
            if let Some(caption) = &mut drawing.caption {
                update_ends(&mut caption.paragraphs, numbers);
            }
        }
        if let ShapeObject::Group(group) = shape {
            for child in &mut group.children {
                update_shape(child, numbers);
            }
            if let Some(caption) = &mut group.caption {
                update_ends(&mut caption.paragraphs, numbers);
            }
        }
    }

    walk(paragraphs, &mut next, &mut numbers);
    update_ends(paragraphs, &numbers);
    next
}

/// 넣는 쪽이 정한 메모 만든 때: HWP 명령의 UTC FILETIME(100ns, 1601년부터)과 쓴 사람의 UTC 차(분).
#[derive(Debug, Clone, Copy)]
pub(crate) struct MemoTime {
    filetime: u64,
    offset_minutes: Option<i32>,
}

impl MemoTime {
    fn filetime(self) -> u64 {
        self.filetime
    }

    /// 한컴 `CreateDateTime`: 쓴 사람의 지역 시각 뒤에 Z(한컴 12.30은 서울 00:33:20 UTC를
    /// `2026-11-05T09:33:20Z`로 썼다). UTC 차를 모르면 None.
    fn hancom_date_time(self) -> Option<String> {
        let offset = chrono::FixedOffset::east_opt(self.offset_minutes? * 60)?;
        let time = chrono::DateTime::from_timestamp_millis(
            (self.filetime / 10_000) as i64 - 11_644_473_600_000,
        )?;
        Some(
            time.with_timezone(&offset)
                .format("%Y-%m-%dT%H:%M:%SZ")
                .to_string(),
        )
    }
}

/// insert 입력의 선택 값 `time`(Unix ms)과 `offset`(UTC 차, 분). 없으면 엔진 시계를 쓴다.
/// FILETIME 두 칸에 담고 다시 읽을 수 있는 1980–2200년만 받는다.
fn parse_memo_time(value: &serde_json::Value) -> Result<Option<MemoTime>, MemoError> {
    let invalid = || MemoError::insert_failed("메모 만든 때는 1980–2200년의 Unix ms여야 함");
    let number = |key: &str| match value.get(key) {
        None => Ok(None),
        Some(number) => number
            .as_f64()
            .filter(|n| n.is_finite())
            .map(Some)
            .ok_or_else(invalid),
    };
    let Some(ms) = number("time")? else {
        return Ok(None);
    };
    if !(315_532_800_000.0..7_258_118_400_000.0).contains(&ms) {
        return Err(invalid());
    }
    Ok(Some(MemoTime {
        filetime: (ms as i64 + 11_644_473_600_000).max(0) as u64 * 10_000,
        offset_minutes: number("offset")?.map(|minutes| minutes.clamp(-1440.0, 1440.0) as i32),
    }))
}

/// 한컴 12.30이 새 메모에 쓰는 HWPX 매개변수 일곱 개. 만든 때는 쓴 사람의 지역 시각이다.
fn memo_parameters(command: &str, date: String) -> crate::model::control::ParameterList {
    let tokens: Vec<&str> = command.split('/').collect();
    let number: i64 = tokens.get(2).and_then(|t| t.parse().ok()).unwrap_or(0);
    let text = |name: &str, value: String| Parameter::String {
        name: Some(name.to_string()),
        value,
        preserve_space: false,
    };
    let integer = |name: &str, value: i64| Parameter::Integer {
        name: Some(name.to_string()),
        value,
    };
    let items = vec![
        integer("Prop", 0),
        text("Command", command.to_string()),
        text("ID", format!("memo{number}")),
        integer("Number", number),
        text("Author", tokens.get(5).copied().unwrap_or("").to_string()),
        text(
            "MemoShapeIDRef",
            tokens.get(1).copied().unwrap_or("65535").to_string(),
        ),
        text("CreateDateTime", date),
    ];
    crate::model::control::ParameterList { name: None, items }
}

/// 메모 명령의 만든 때(UTC FILETIME 하위·상위 칸)를 Unix ms로. 시각이 없거나 1980–2200년 밖이면 None.
pub(crate) fn memo_created_ms(command: &str) -> Option<i64> {
    const FILETIME_UNIX_EPOCH_MS: i64 = 11_644_473_600_000;
    let tokens: Vec<&str> = command.split('/').collect();
    if tokens.first() != Some(&"MEMO") {
        return None;
    }
    let low: u32 = tokens.get(3)?.parse().ok()?;
    let high: u32 = tokens.get(4)?.parse().ok()?;
    let ticks = (u64::from(high) << 32) | u64::from(low);
    let unix_ms = (ticks / 10_000) as i64 - FILETIME_UNIX_EPOCH_MS;
    (315_532_800_000..7_258_118_400_000)
        .contains(&unix_ms)
        .then_some(unix_ms)
}

/// 문서 안에서 번호가 겹치는 메모에 새 번호를 준다(옛 한컴의 구역별 번호, 다른 도구가 만든 HWPX).
/// HWP는 모든 구역의 메모 본문 목록을 마지막 구역 끝에 번호로 적으므로, 번호가 겹치면 다시 열 때
/// 본문이 다른 메모로 간다. 문서 차례로 처음 나온 메모는 번호를 지킨다.
pub(crate) fn make_memo_numbers_unique(doc: &mut Document) {
    use crate::model::identity::walk::{walk, Node};
    let mut next = max_memo_number(doc);
    let mut seen = HashSet::new();
    let mut renumbered: HashMap<u32, u32> = HashMap::new();
    let mut touched = vec![false; doc.sections.len()];
    for (index, section) in doc.sections.iter_mut().enumerate() {
        let _ = walk(&mut section.paragraphs, |node| {
            if let Node::Control(Control::Field(field)) = node {
                let number = memo_number(field);
                if field.is_memo() && number != 0 && !seen.insert(number) {
                    next = next.saturating_add(1);
                    field.memo_index = next;
                    field.command = rewritten_memo_command(field, next);
                    set_memo_parameters(field, next);
                    renumbered.insert(field.field_id, next);
                    seen.insert(next);
                    touched[index] = true;
                }
            }
            Ok(())
        });
    }
    if renumbered.is_empty() {
        return;
    }
    // 여러 문단에 걸친 메모의 끝 표시도 새 번호를 가리킨다.
    for (index, section) in doc.sections.iter_mut().enumerate() {
        let _ = walk(&mut section.paragraphs, |node| {
            if let Node::Paragraph(para) = node {
                for end in &mut para.orphan_field_ends {
                    if let Some(number) = renumbered.get(&end.begin_id_ref) {
                        end.memo_index = *number;
                    }
                }
            }
            Ok(())
        });
        if touched[index] {
            section.raw_stream = None;
        }
    }
    // 메모 목록은 마지막 구역 끝에 있다.
    if let Some(last) = doc.sections.last_mut() {
        last.raw_stream = None;
    }
}

/// A clipboard can hold a memo's opening paragraph without the paragraph that
/// closes it (or the closing paragraph alone). Such a fragment would paste a
/// dangling field; drop the field and keep the visible text instead.
pub(crate) fn prune_incomplete_memos(paragraphs: &mut [Paragraph]) -> Result<(), MemoError> {
    let mut memo_ids = HashSet::new();
    let mut closed = HashSet::new();

    fn scan(paragraphs: &[Paragraph], memo_ids: &mut HashSet<u32>, closed: &mut HashSet<u32>) {
        for para in paragraphs {
            for range in &para.field_ranges {
                if let Some(Control::Field(field)) = para.controls.get(range.control_idx) {
                    if field.is_memo() {
                        memo_ids.insert(field.field_id);
                        closed.insert(field.field_id);
                    }
                }
            }
            for ctrl in &para.controls {
                match ctrl {
                    Control::Field(field) if field.is_memo() => {
                        memo_ids.insert(field.field_id);
                    }
                    Control::Field(field) => scan(&field.memo_paragraphs, memo_ids, closed),
                    Control::Table(table) => {
                        for cell in &table.cells {
                            scan(&cell.paragraphs, memo_ids, closed);
                        }
                    }
                    Control::Shape(shape) => scan_shape(shape, memo_ids, closed),
                    Control::Equation(eq) => {
                        if let Some(cap) = &eq.caption {
                            scan(&cap.paragraphs, memo_ids, closed);
                        }
                    }
                    Control::Header(header) => scan(&header.paragraphs, memo_ids, closed),
                    Control::Footer(footer) => scan(&footer.paragraphs, memo_ids, closed),
                    Control::Footnote(note) => scan(&note.paragraphs, memo_ids, closed),
                    Control::Endnote(note) => scan(&note.paragraphs, memo_ids, closed),
                    _ => {}
                }
            }
            for end in &para.orphan_field_ends {
                if closes_memo(end) {
                    closed.insert(end.begin_id_ref);
                }
            }
        }
    }

    fn scan_shape(
        shape: &crate::model::shape::ShapeObject,
        memo_ids: &mut HashSet<u32>,
        closed: &mut HashSet<u32>,
    ) {
        use crate::model::shape::ShapeObject;
        if let Some(drawing) = shape.drawing() {
            if let Some(text_box) = &drawing.text_box {
                scan(&text_box.paragraphs, memo_ids, closed);
            }
            if let Some(caption) = &drawing.caption {
                scan(&caption.paragraphs, memo_ids, closed);
            }
        }
        if let ShapeObject::Group(group) = shape {
            for child in &group.children {
                scan_shape(child, memo_ids, closed);
            }
            if let Some(caption) = &group.caption {
                scan(&caption.paragraphs, memo_ids, closed);
            }
        }
    }

    fn drop_fields(paragraphs: &mut [Paragraph], closed: &HashSet<u32>) -> Result<(), MemoError> {
        for para in paragraphs {
            let drop: Vec<usize> = para
                .controls
                .iter()
                .enumerate()
                .filter_map(|(index, ctrl)| match ctrl {
                    Control::Field(field)
                        if field.is_memo() && !closed.contains(&field.field_id) =>
                    {
                        Some(index)
                    }
                    _ => None,
                })
                .collect();
            for index in drop.into_iter().rev() {
                remove_begin_slot(para, index)?;
            }
            for ctrl in &mut para.controls {
                match ctrl {
                    Control::Field(field) => drop_fields(&mut field.memo_paragraphs, closed)?,
                    Control::Table(table) => {
                        for cell in &mut table.cells {
                            drop_fields(&mut cell.paragraphs, closed)?;
                        }
                    }
                    Control::Shape(shape) => drop_shape_fields(shape, closed)?,
                    Control::Equation(eq) => {
                        if let Some(cap) = &mut eq.caption {
                            drop_fields(&mut cap.paragraphs, closed)?;
                        }
                    }
                    Control::Header(header) => drop_fields(&mut header.paragraphs, closed)?,
                    Control::Footer(footer) => drop_fields(&mut footer.paragraphs, closed)?,
                    Control::Footnote(note) => drop_fields(&mut note.paragraphs, closed)?,
                    Control::Endnote(note) => drop_fields(&mut note.paragraphs, closed)?,
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn drop_shape_fields(
        shape: &mut crate::model::shape::ShapeObject,
        closed: &HashSet<u32>,
    ) -> Result<(), MemoError> {
        use crate::model::shape::ShapeObject;
        if let Some(drawing) = shape.drawing_mut() {
            if let Some(text_box) = &mut drawing.text_box {
                drop_fields(&mut text_box.paragraphs, closed)?;
            }
            if let Some(caption) = &mut drawing.caption {
                drop_fields(&mut caption.paragraphs, closed)?;
            }
        }
        if let ShapeObject::Group(group) = shape {
            for child in &mut group.children {
                drop_shape_fields(child, closed)?;
            }
            if let Some(caption) = &mut group.caption {
                drop_fields(&mut caption.paragraphs, closed)?;
            }
        }
        Ok(())
    }

    fn drop_ends(paragraphs: &mut [Paragraph], memo_ids: &HashSet<u32>) -> Result<(), MemoError> {
        for para in paragraphs {
            let drop: Vec<usize> = para
                .orphan_field_ends
                .iter()
                .enumerate()
                .filter_map(|(index, end)| {
                    (closes_memo(end) && !memo_ids.contains(&end.begin_id_ref)).then_some(index)
                })
                .collect();
            for index in drop.into_iter().rev() {
                para.remove_orphan_field_end(index);
            }
            for ctrl in &mut para.controls {
                match ctrl {
                    Control::Field(field) => drop_ends(&mut field.memo_paragraphs, memo_ids)?,
                    Control::Table(table) => {
                        for cell in &mut table.cells {
                            drop_ends(&mut cell.paragraphs, memo_ids)?;
                        }
                    }
                    Control::Shape(shape) => drop_shape_ends(shape, memo_ids)?,
                    Control::Equation(eq) => {
                        if let Some(cap) = &mut eq.caption {
                            drop_ends(&mut cap.paragraphs, memo_ids)?;
                        }
                    }
                    Control::Header(header) => drop_ends(&mut header.paragraphs, memo_ids)?,
                    Control::Footer(footer) => drop_ends(&mut footer.paragraphs, memo_ids)?,
                    Control::Footnote(note) => drop_ends(&mut note.paragraphs, memo_ids)?,
                    Control::Endnote(note) => drop_ends(&mut note.paragraphs, memo_ids)?,
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn drop_shape_ends(
        shape: &mut crate::model::shape::ShapeObject,
        memo_ids: &HashSet<u32>,
    ) -> Result<(), MemoError> {
        use crate::model::shape::ShapeObject;
        if let Some(drawing) = shape.drawing_mut() {
            if let Some(text_box) = &mut drawing.text_box {
                drop_ends(&mut text_box.paragraphs, memo_ids)?;
            }
            if let Some(caption) = &mut drawing.caption {
                drop_ends(&mut caption.paragraphs, memo_ids)?;
            }
        }
        if let ShapeObject::Group(group) = shape {
            for child in &mut group.children {
                drop_shape_ends(child, memo_ids)?;
            }
            if let Some(caption) = &mut group.caption {
                drop_ends(&mut caption.paragraphs, memo_ids)?;
            }
        }
        Ok(())
    }

    scan(paragraphs, &mut memo_ids, &mut closed);
    drop_fields(paragraphs, &closed)?;
    // The dropped fields are no longer present; an end that pointed at one is
    // now dangling too.
    let dangling: Vec<u32> = memo_ids.difference(&closed).copied().collect();
    for id in dangling {
        memo_ids.remove(&id);
    }
    drop_ends(paragraphs, &memo_ids)?;
    Ok(())
}

/// 여러 문단을 지울 때 함께 사라질 기준 글의 양쪽 표지를 걷는다. 일부만 지우면 통째로
/// 사라질 중간 문단의 표지를 합칠 두 문단의 경계로 옮긴다. 개체 번호를 수집하기 전에 부른다.
pub(crate) fn prepare_memo_merge(
    paragraphs: &mut [Paragraph],
    first: usize,
    last: usize,
    offsets: (usize, usize),
    logical: bool,
) {
    if first >= last || last >= paragraphs.len() {
        return;
    }
    let mut remove_begins = Vec::new();
    let mut remove_ends = HashSet::new();
    let mut begins = Vec::new();
    let mut ends = Vec::new();
    let offset = |point: FieldPoint| if logical { point.logical } else { point.text };
    for index in 0..last {
        for (ci, field, anchor) in memo_anchors(paragraphs, index) {
            let Some(end) = anchor.end else {
                continue;
            };
            if end.paragraph == index || end.paragraph <= first {
                continue;
            }
            let from = (index, offset(anchor.start));
            let to = (end.paragraph, offset(end));
            if (first, offsets.0) <= from && to <= (last, offsets.1) {
                if index == first {
                    remove_begins.push(ci);
                }
                if end.paragraph == last {
                    remove_ends.insert(field.field_id);
                }
            } else if index > first {
                begins.push((
                    field.clone(),
                    paragraphs[index]
                        .ctrl_data_records
                        .get(ci)
                        .cloned()
                        .flatten(),
                ));
            } else if end.paragraph < last {
                if let Some(marker) = paragraphs[end.paragraph]
                    .orphan_field_ends
                    .iter()
                    .find(|end| end.begin_id_ref == field.field_id)
                {
                    ends.push(OrphanFieldEnd {
                        char_idx: 0,
                        control_count: 0,
                        ..marker.clone()
                    });
                }
            }
        }
    }
    let para = &mut paragraphs[first];
    for ci in remove_begins.into_iter().rev() {
        para.remove_unclosed_field_begin(ci);
    }
    for (field, data) in begins {
        para.align_ctrl_data_records();
        para.controls.push(Control::Field(field));
        para.ctrl_data_records.push(data);
        para.char_count += 8;
        para.has_para_text = true;
        para.invalidate_layout_inputs();
    }
    let para = &mut paragraphs[last];
    for i in (0..para.orphan_field_ends.len()).rev() {
        if remove_ends.contains(&para.orphan_field_ends[i].begin_id_ref) {
            para.remove_orphan_field_end(i);
        }
    }
    if !ends.is_empty() {
        let units = 8 * ends.len() as u32;
        para.shift_position_metadata_for_stream_insertion(0, units);
        for position in &mut para.char_offsets {
            *position += units;
        }
        para.orphan_field_ends.splice(..0, ends.into_iter().rev());
        para.char_count += units;
        para.has_para_text = true;
        para.invalidate_layout_inputs();
    }
}

/// Delete text, but drop a memo whose whole non-empty anchor disappears in this
/// edit. A memo whose anchor is only shortened stays. Memos that were already
/// zero-length anchors are untouched. 글을 모두 지운 개인 정보 보호 필드도 함께 지운다.
/// 사용자 편집 지우기 전용이라 지운 글자를 차지한 자동 번호 같은 컨트롤도 함께 지운다.
pub(crate) fn delete_text_at_keeping_memos(
    para: &mut Paragraph,
    char_offset: usize,
    count: usize,
) -> usize {
    if count == 0 {
        return 0;
    }
    para.unwrap_private_info_within(char_offset, char_offset.saturating_add(count), None);
    let mut anchored_memos: Vec<(usize, u32)> = Vec::new();
    for range in &para.field_ranges {
        if range.start_char_idx >= range.end_char_idx {
            continue;
        }
        if let Some(Control::Field(field)) = para.controls.get(range.control_idx) {
            if field.is_memo() {
                anchored_memos.push((range.control_idx, field.field_id));
            }
        }
    }
    let deleted = para.delete_text_at_removing_owned_controls(char_offset, count);
    if deleted == 0 {
        return 0;
    }

    // Later controls first: removing one shifts the indices after it.
    anchored_memos.sort_by(|a, b| b.0.cmp(&a.0));
    for (control_idx, field_id) in anchored_memos {
        let Some(range_idx) = memo_field_range_index(para, control_idx) else {
            continue;
        };
        let collapsed = {
            let range = &para.field_ranges[range_idx];
            range.start_char_idx == range.end_char_idx && !range.contains_inline(&para.controls)
        };
        if !collapsed {
            continue;
        }
        let still_memo = matches!(
            para.controls.get(control_idx),
            Some(Control::Field(field))
                if field.is_memo() && (field_id == 0 || field.field_id == field_id)
        );
        if !still_memo {
            continue;
        }
        if remove_memo_field_in_para(para, control_idx, range_idx).is_err() {
            // The raw slot layout was already unusual; rebuild the paragraph
            // without the field rather than leave a zero-length memo behind.
            drop_memo_control_fallback(para, control_idx);
        }
    }
    deleted
}

/// 메모를 닫는 종료 마커인가. 교정 부호의 종료 마커도 번호를 갖는다.
fn closes_memo(end: &OrphanFieldEnd) -> bool {
    end.begin_ctrl_id == tags::FIELD_MEMO || (end.begin_ctrl_id == 0 && end.memo_index != 0)
}

fn drop_memo_control_fallback(para: &mut Paragraph, control_idx: usize) {
    // 자리는 메모를 빼기 전에 센다. 뺀 뒤에는 메모가 쓰던 빈 슬롯이 다음 컨트롤의 것으로 세어진다.
    let mut positions = para.control_text_positions();
    para.field_ranges
        .retain(|range| range.control_idx != control_idx);
    for range in &mut para.field_ranges {
        if range.control_idx > control_idx {
            range.control_idx -= 1;
        }
    }
    if control_idx < para.controls.len() {
        para.controls.remove(control_idx);
        if control_idx < positions.len() {
            positions.remove(control_idx);
        }
    }
    if control_idx < para.ctrl_data_records.len() {
        para.ctrl_data_records.remove(control_idx);
    }
    para.rebuild_char_offsets(&positions);
    para.invalidate_layout_inputs();
}

/// Drop memo fields that arrived through foreign/HTML paste: their HWPX body is
/// not part of that clipboard, so keeping the anchor would leave a dangling
/// field. The visible text stays.
pub(crate) fn drop_memo_fields(paragraphs: &mut [Paragraph]) {
    fn walk(paragraphs: &mut [Paragraph]) {
        for para in paragraphs {
            let remove: Vec<bool> = para
                .controls
                .iter()
                .map(|ctrl| matches!(ctrl, Control::Field(field) if field.is_memo()))
                .collect();
            if remove.iter().any(|drop| *drop) {
                // 자리는 메모를 빼기 전에 센다(`drop_memo_control_fallback` 과 같은 이유).
                let positions: Vec<usize> = para
                    .control_text_positions()
                    .into_iter()
                    .zip(&remove)
                    .filter_map(|(position, drop)| (!*drop).then_some(position))
                    .collect();
                let old_controls = std::mem::take(&mut para.controls);
                let old_records = std::mem::take(&mut para.ctrl_data_records);
                let mut index_map = vec![None; old_controls.len()];
                let mut controls = Vec::new();
                let mut records = Vec::new();
                for (index, control) in old_controls.into_iter().enumerate() {
                    if remove.get(index).copied().unwrap_or(false) {
                        continue;
                    }
                    index_map[index] = Some(controls.len());
                    controls.push(control);
                    records.push(old_records.get(index).cloned().flatten());
                }
                para.controls = controls;
                para.ctrl_data_records = records;
                para.field_ranges = para
                    .field_ranges
                    .drain(..)
                    .filter_map(|mut range| {
                        range.control_idx = index_map.get(range.control_idx).copied().flatten()?;
                        Some(range)
                    })
                    .collect();
                para.rebuild_char_offsets(&positions);
                para.invalidate_layout_inputs();
            }
            for ctrl in &mut para.controls {
                match ctrl {
                    Control::Table(table) => {
                        for cell in &mut table.cells {
                            walk(&mut cell.paragraphs);
                        }
                    }
                    Control::Shape(shape) => walk_shape(shape),
                    Control::Equation(eq) => {
                        if let Some(cap) = &mut eq.caption {
                            walk(&mut cap.paragraphs);
                        }
                    }
                    Control::Header(header) => walk(&mut header.paragraphs),
                    Control::Footer(footer) => walk(&mut footer.paragraphs),
                    Control::Footnote(note) => walk(&mut note.paragraphs),
                    Control::Endnote(note) => walk(&mut note.paragraphs),
                    _ => {}
                }
            }
        }
    }

    fn walk_shape(shape: &mut crate::model::shape::ShapeObject) {
        use crate::model::shape::ShapeObject;
        if let Some(drawing) = shape.drawing_mut() {
            if let Some(text_box) = &mut drawing.text_box {
                walk(&mut text_box.paragraphs);
            }
            if let Some(caption) = &mut drawing.caption {
                walk(&mut caption.paragraphs);
            }
        }
        if let ShapeObject::Group(group) = shape {
            for child in &mut group.children {
                walk_shape(child);
            }
            if let Some(caption) = &mut group.caption {
                walk(&mut caption.paragraphs);
            }
        }
    }

    walk(paragraphs);
}

/// 일반 글자로 고칠 때 개체나 필드가 사라질 수 있는 메모는 보호한다.
fn memo_readonly_reason(paragraphs: &[Paragraph]) -> Option<&'static str> {
    paragraphs
        .iter()
        .any(|para| {
            !para.controls.is_empty()
                || !para.field_ranges.is_empty()
                || !para.orphan_field_ends.is_empty()
                || para.text.contains('\u{fffc}')
        })
        .then_some("object")
}

fn effective_id(field: &Field, location: &FieldLocation, control_idx: usize) -> u32 {
    if field.field_id != 0 {
        return field.field_id;
    }
    // Broken files can carry field id 0. Keep a stable address for this session
    // without inventing an id in the document until the memo is edited.
    let mut parts = vec![
        location.section_index,
        location.para_index,
        control_idx,
        0x4d45_4d4f,
    ];
    for entry in &location.nested_path {
        match entry {
            NestedEntry::TableCell {
                control_index,
                cell_index,
                para_index,
            } => parts.extend_from_slice(&[*control_index, *cell_index, *para_index]),
            NestedEntry::TextBox {
                control_index,
                para_index,
            } => parts.extend_from_slice(&[*control_index, 0, *para_index]),
        }
    }
    let mut hash: u32 = 2_166_136_261;
    for part in parts {
        for byte in (part as u64).to_le_bytes() {
            hash ^= u32::from(byte);
            hash = hash.wrapping_mul(16_777_619);
        }
    }
    hash | 1
}

fn unsupported_id(field: &Field, section_index: usize, control_idx: usize, ordinal: usize) -> u32 {
    if field.field_id != 0 {
        return field.field_id;
    }
    let mut hash: u32 = 2_166_136_261;
    for part in [section_index, control_idx, ordinal, 0x554e_5355] {
        for byte in (part as u64).to_le_bytes() {
            hash ^= u32::from(byte);
            hash = hash.wrapping_mul(16_777_619);
        }
    }
    hash | 1
}

/// 시작과 끝 모두 같은 문단 목록에서 찾는다. 표 칸이면 안쪽 문단 번호를 쓴다.
fn memo_anchors(
    paragraphs: &[Paragraph],
    index: usize,
) -> impl Iterator<Item = (usize, &Field, FieldAnchor)> {
    let para = &paragraphs[index];
    let mut positions = None;
    para.controls
        .iter()
        .enumerate()
        .filter_map(move |(ci, control)| {
            let Control::Field(field) = control else {
                return None;
            };
            if !field.is_memo() {
                return None;
            }
            let anchor = field_anchor(paragraphs, index, ci, field, || {
                positions
                    .get_or_insert_with(|| para.control_edit_positions())
                    .get(ci)
                    .copied()
                    .unwrap_or(0)
            });
            Some((ci, field, anchor))
        })
}

fn hits_in_paragraph(
    paragraphs: &[Paragraph],
    index: usize,
    location: Option<&FieldLocation>,
    place: &'static str,
    section_index: usize,
    out: &mut Vec<MemoHit>,
) {
    for (control_idx, field, anchor) in memo_anchors(paragraphs, index) {
        let (id, para_index) = match location {
            Some(location) => (
                effective_id(field, location, control_idx),
                Some(location.para_index),
            ),
            None => (
                unsupported_id(field, section_index, control_idx, anchor.start.text),
                None,
            ),
        };
        out.push(MemoHit {
            id,
            place,
            location: location.cloned(),
            control_idx,
            field: field.clone(),
            anchor,
            section_index,
            para_index,
        });
    }
}

fn hits_in_supported(
    paragraphs: &[Paragraph],
    index: usize,
    base: &FieldLocation,
    place: &'static str,
    out: &mut Vec<MemoHit>,
) {
    hits_in_paragraph(
        paragraphs,
        index,
        Some(base),
        place,
        base.section_index,
        out,
    );
    for (control_idx, ctrl) in paragraphs[index].controls.iter().enumerate() {
        match ctrl {
            Control::Table(table) => {
                for (cell_index, cell) in table.cells.iter().enumerate() {
                    for para_index in 0..cell.paragraphs.len() {
                        let mut location = base.clone();
                        location.nested_path.push(NestedEntry::TableCell {
                            control_index: control_idx,
                            cell_index,
                            para_index,
                        });
                        hits_in_supported(
                            &cell.paragraphs,
                            para_index,
                            &location,
                            "tableCell",
                            out,
                        );
                    }
                }
            }
            Control::Equation(eq) => {
                if let Some(cap) = &eq.caption {
                    hits_in_any(&cap.paragraphs, base.section_index, "unknown", out);
                }
            }
            Control::Shape(shape) => {
                for (node, list) in shape_lists(shape) {
                    if node == 0 {
                        for para_index in 0..list.len() {
                            let mut location = base.clone();
                            location.nested_path.push(NestedEntry::TextBox {
                                control_index: control_idx,
                                para_index,
                            });
                            hits_in_supported(list, para_index, &location, "textBox", out);
                        }
                    } else {
                        hits_in_any(list, base.section_index, "unknown", out);
                    }
                }
            }
            _ => {}
        }
    }
}

/// Memos the API cannot address (header/footer/notes/captions): still reported,
/// but read-only.
fn hits_in_any(
    paragraphs: &[Paragraph],
    section_index: usize,
    place: &'static str,
    out: &mut Vec<MemoHit>,
) {
    for (index, para) in paragraphs.iter().enumerate() {
        hits_in_paragraph(paragraphs, index, None, place, section_index, out);
        for ctrl in &para.controls {
            match ctrl {
                Control::Table(table) => {
                    for cell in &table.cells {
                        hits_in_any(&cell.paragraphs, section_index, place, out);
                    }
                }
                Control::Equation(eq) => {
                    if let Some(cap) = &eq.caption {
                        hits_in_any(&cap.paragraphs, section_index, place, out);
                    }
                }
                Control::Shape(shape) => {
                    for (_, list) in shape_lists(shape) {
                        hits_in_any(list, section_index, place, out);
                    }
                }
                Control::Header(header) => {
                    hits_in_any(&header.paragraphs, section_index, "header", out)
                }
                Control::Footer(footer) => {
                    hits_in_any(&footer.paragraphs, section_index, "footer", out)
                }
                Control::Footnote(note) => {
                    hits_in_any(&note.paragraphs, section_index, "footnote", out)
                }
                Control::Endnote(note) => {
                    hits_in_any(&note.paragraphs, section_index, "endnote", out)
                }
                _ => {}
            }
        }
    }
}

impl DocumentCore {
    /// A distribution document is read-only in Hancom. A password only guards
    /// opening: once opened, the document edits like any other, memos included.
    fn document_protected(&self) -> bool {
        self.document.header.distribution
    }

    fn memo_hits(&self) -> Vec<MemoHit> {
        let mut hits = Vec::new();
        for (section_index, section) in self.document.sections.iter().enumerate() {
            for (para_index, para) in section.paragraphs.iter().enumerate() {
                let location = FieldLocation {
                    section_index,
                    para_index,
                    nested_path: Vec::new(),
                };
                hits_in_supported(
                    &section.paragraphs,
                    para_index,
                    &location,
                    "body",
                    &mut hits,
                );
                for ctrl in &para.controls {
                    match ctrl {
                        Control::Header(header) => {
                            hits_in_any(&header.paragraphs, section_index, "header", &mut hits)
                        }
                        Control::Footer(footer) => {
                            hits_in_any(&footer.paragraphs, section_index, "footer", &mut hits)
                        }
                        Control::Footnote(note) => {
                            hits_in_any(&note.paragraphs, section_index, "footnote", &mut hits)
                        }
                        Control::Endnote(note) => {
                            hits_in_any(&note.paragraphs, section_index, "endnote", &mut hits)
                        }
                        _ => {}
                    }
                }
            }
        }
        // 같은 글자 위치라도 개체를 사이에 두면 다른 기준 글이다.
        hits.sort_by(|a, b| {
            a.section_index
                .cmp(&b.section_index)
                .then_with(|| {
                    a.para_index
                        .unwrap_or(usize::MAX)
                        .cmp(&b.para_index.unwrap_or(usize::MAX))
                })
                .then_with(|| a.anchor.start.logical.cmp(&b.anchor.start.logical))
                .then_with(|| memo_number(&a.field).cmp(&memo_number(&b.field)))
                .then_with(|| a.id.cmp(&b.id))
        });
        hits
    }

    /// `getMemoList`: JSON array in document order.
    pub fn get_memo_list_json(&self) -> String {
        let protected = self.document_protected();
        let hits = self.memo_hits();
        let parents = self.memo_parent_map(&hits);
        let entries: Vec<String> = hits
            .iter()
            .map(|hit| {
                let parent = parents.get(&hit.id).copied();
                let Some(location) = &hit.location else {
                    return memo_json(hit, protected, "unsupported_place", 0, parent);
                };
                let page = self
                    .find_pages_for_paragraph(location.section_index, location.para_index)
                    .ok()
                    .and_then(|pages| pages.first().copied())
                    .map(|page| page + 1)
                    .unwrap_or(0);
                let reason = memo_readonly_reason(&hit.field.memo_paragraphs).unwrap_or("");
                memo_json(hit, protected, reason, page, parent)
            })
            .collect();
        format!("[{}]", entries.join(","))
    }

    fn memo_hit(&self, id: u32) -> Result<MemoHit, MemoError> {
        self.memo_hits()
            .into_iter()
            .find(|hit| hit.id == id)
            .ok_or_else(|| MemoError::not_found(id))
    }

    fn memo_paragraph_mut(
        &mut self,
        location: &FieldLocation,
    ) -> Result<&mut Paragraph, MemoError> {
        if location.nested_path.is_empty() {
            return self
                .document
                .sections
                .get_mut(location.section_index)
                .and_then(|section| section.paragraphs.get_mut(location.para_index))
                .ok_or_else(|| MemoError::insert_failed("문단 위치를 찾을 수 없음"));
        }
        let path: Vec<(usize, usize, usize)> = location
            .nested_path
            .iter()
            .map(|entry| match entry {
                NestedEntry::TableCell {
                    control_index,
                    cell_index,
                    para_index,
                } => (*control_index, *cell_index, *para_index),
                NestedEntry::TextBox {
                    control_index,
                    para_index,
                } => (*control_index, 0, *para_index),
            })
            .collect();
        self.get_cell_paragraph_mut_by_path(location.section_index, location.para_index, &path)
            .map_err(|_| MemoError::insert_failed("문단 위치를 찾을 수 없음"))
    }

    fn memo_paragraphs_mut(
        &mut self,
        location: &FieldLocation,
    ) -> Result<&mut Vec<Paragraph>, MemoError> {
        if location.nested_path.is_empty() {
            return self
                .document
                .sections
                .get_mut(location.section_index)
                .map(|section| &mut section.paragraphs)
                .ok_or_else(|| MemoError::remove_failed("구역 위치를 찾을 수 없음"));
        }
        let path = Self::flat_path(location);
        self.get_cell_paragraphs_mut_by_path(location.section_index, location.para_index, &path)
            .map_err(|_| MemoError::remove_failed("문단 위치를 찾을 수 없음"))
    }

    /// 여러 문단 메모는 첫 문단의 시작 표지와 끝 문단의 고아 끝 표지가 한 쌍이다.
    fn remove_multi_paragraph_memo(
        &mut self,
        location: &FieldLocation,
        hit: &MemoHit,
    ) -> Result<(), MemoError> {
        let missing = || MemoError::remove_failed("메모 끝 표시를 찾을 수 없음");
        let end = hit.anchor.end.ok_or_else(missing)?;
        let paragraphs = self.memo_paragraphs_mut(location)?;
        let index = paragraphs[end.paragraph]
            .orphan_field_ends
            .iter()
            .position(|end| end.begin_id_ref == hit.field.field_id)
            .ok_or_else(missing)?;
        remove_begin_slot(&mut paragraphs[hit.anchor.start.paragraph], hit.control_idx)?;
        paragraphs[end.paragraph].remove_orphan_field_end(index);
        Ok(())
    }

    fn flat_path(location: &FieldLocation) -> Vec<(usize, usize, usize)> {
        location
            .nested_path
            .iter()
            .map(|entry| match entry {
                NestedEntry::TableCell {
                    control_index,
                    cell_index,
                    para_index,
                } => (*control_index, *cell_index, *para_index),
                NestedEntry::TextBox {
                    control_index,
                    para_index,
                } => (*control_index, 0, *para_index),
            })
            .collect()
    }

    /// 본문 메모. endParaIndex가 없으면 한 문단, logical이 없으면 기존 글자 좌표다.
    pub fn insert_memo_json_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        start_char_idx: usize,
        end_char_idx: usize,
        json: &str,
    ) -> Result<String, MemoError> {
        self.insert_memo_checked(
            section_idx,
            para_idx,
            &[],
            start_char_idx,
            end_char_idx,
            parse_memo_input(json)?,
            true,
        )
    }

    /// 표 칸·글상자의 안쪽 문단 목록에 단다.
    pub fn insert_memo_by_path_json_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        path_json: &str,
        start_char_idx: usize,
        end_char_idx: usize,
        json: &str,
    ) -> Result<String, MemoError> {
        let path = Self::parse_cell_path(path_json)
            .map_err(|e| MemoError::invalid_range(e.to_string()))?;
        if path.is_empty() {
            return Err(MemoError::invalid_range("cellPath가 비어 있음"));
        }
        self.insert_memo_checked(
            section_idx,
            para_idx,
            &path,
            start_char_idx,
            end_char_idx,
            parse_memo_input(json)?,
            true,
        )
    }

    /// 한 문단의 글자 범위에 메모를 단다. 시작과 끝이 같으면 그 자리에 단다.
    pub fn insert_memo_at(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        start_char_idx: usize,
        end_char_idx: usize,
        author: &str,
        text: &str,
    ) -> Result<String, MemoError> {
        self.insert_memo_checked(
            section_idx,
            para_idx,
            &[],
            start_char_idx,
            end_char_idx,
            MemoInput {
                author: author.into(),
                text: text.into(),
                ..Default::default()
            },
            true,
        )
    }

    /// 표 칸·글상자의 한 문단에 메모를 단다.
    #[allow(clippy::too_many_arguments)]
    pub fn insert_memo_by_path(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        path: &[(usize, usize, usize)],
        start_char_idx: usize,
        end_char_idx: usize,
        author: &str,
        text: &str,
    ) -> Result<String, MemoError> {
        if path.is_empty() {
            return Err(MemoError::invalid_range("cellPath가 비어 있음"));
        }
        self.insert_memo_checked(
            section_idx,
            para_idx,
            path,
            start_char_idx,
            end_char_idx,
            MemoInput {
                author: author.into(),
                text: text.into(),
                ..Default::default()
            },
            true,
        )
    }

    /// 댓글만 부모와 같은 기준 글을 허용한다.
    #[allow(clippy::too_many_arguments)]
    fn insert_memo_checked(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        path: &[(usize, usize, usize)],
        start_char_idx: usize,
        end_char_idx: usize,
        input: MemoInput,
        check_overlap: bool,
    ) -> Result<String, MemoError> {
        if self.document_protected() {
            return Err(MemoError::read_only("protected"));
        }
        let author = sanitize_author(&input.author)?;
        let text = normalize_memo_text(&input.text);
        check_text_size(&text)?;
        let (number, field_id) = self.next_memo_identity()?;
        let first = path.last().map_or(para_idx, |entry| entry.2);
        let last = input.end_para_index.unwrap_or(first);
        let section = self
            .document
            .sections
            .get(section_idx)
            .ok_or_else(|| MemoError::invalid_range("구역 위치를 찾을 수 없음"))?;
        let shape_ref = match section.section_def.memo_shape_id {
            0 => 65535,
            id => id as u32,
        };
        let parent = section
            .paragraphs
            .get(para_idx)
            .ok_or_else(|| MemoError::invalid_range("문단 위치를 찾을 수 없음"))?;
        let stored_end_for_reset = crate::renderer::composer::paragraph_flow_end(parent);
        let template = if path.is_empty() {
            self.memo_body_template(parent)
        } else {
            let anchor = self
                .get_cell_paragraph_mut_by_path(section_idx, para_idx, path)
                .map_err(|_| MemoError::invalid_range("문단 위치를 찾을 수 없음"))?
                .clone();
            self.memo_body_template(&anchor)
        };
        let field = new_memo_field(
            field_id,
            number,
            shape_ref,
            &author,
            &text,
            &template,
            input.created,
        )?;
        let paragraphs = if path.is_empty() {
            &mut self.document.sections[section_idx].paragraphs
        } else {
            self.get_cell_paragraphs_mut_by_path(section_idx, para_idx, path)
                .map_err(|_| MemoError::invalid_range("문단 위치를 찾을 수 없음"))?
        };
        insert_memo_range(
            paragraphs,
            (first, start_char_idx),
            (last, end_char_idx),
            input.logical,
            field,
            check_overlap,
        )?;
        self.forget_reply_links_of_new_memo(field_id);
        self.document.sections[section_idx].raw_stream = None;
        if path.is_empty() {
            self.reflow_paragraph(section_idx, first);
            if last != first {
                self.reflow_paragraph(section_idx, last);
            }
            let hwp3_layout = self.document.layout_profile().hwp3_layout();
            crate::renderer::composer::recalculate_section_vpos(
                &mut self.document.sections[section_idx].paragraphs,
                first,
                None,
                stored_end_for_reset,
                &self.styles,
                self.dpi,
                hwp3_layout,
            );
            self.recompose_paragraph(section_idx, first);
            if last != first {
                self.recompose_paragraph(section_idx, last);
            }
        } else {
            self.reflow_cell_paragraph_by_path(section_idx, para_idx, path, first);
            if last != first {
                self.reflow_cell_paragraph_by_path(section_idx, para_idx, path, last);
            }
            self.recalculate_cell_paragraph_vpos_by_path(section_idx, para_idx, path, first, None);
            self.mark_cell_control_dirty(section_idx, para_idx, path[0].0);
        }
        self.mark_section_dirty(section_idx);
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();

        Ok(format!(
            r#"{{"ok":true,"id":{},"index":{}}}"#,
            field_id, number
        ))
    }

    /// 본문 메모를 한컴 교정 부호 `메모 고침표`(`PROOFREADING_MARKS_CHANGE`)로 바꾼다. 내용과 자리는 메모 그대로다.
    pub fn mark_memo_as_proof(&mut self, id: u32) -> Result<(), MemoError> {
        let hit = self.memo_hit(id)?;
        if self.document_protected() {
            return Err(MemoError::read_only("protected"));
        }
        let location = hit
            .location
            .ok_or_else(|| MemoError::unsupported_place(hit.place))?;
        let para = self.memo_paragraph_mut(&location)?;
        let field = match para.controls.get_mut(hit.control_idx) {
            Some(Control::Field(field)) if field.is_memo() => field,
            _ => return Err(MemoError::not_found(id)),
        };
        field.field_type = FieldType::Unknown;
        field.raw_type = Some("PROOFREADING_MARKS_CHANGE".into());
        field.ctrl_id = tags::FIELD_PROOFREADING_CHANGE;
        field.instance_id = Some(tags::FIELD_PROOFREADING_CHANGE);
        if let Some(end) = hit
            .anchor
            .end
            .filter(|end| end.paragraph != hit.anchor.start.paragraph)
        {
            let paragraphs = self.memo_paragraphs_mut(&location)?;
            if let Some(marker) = paragraphs[end.paragraph]
                .orphan_field_ends
                .iter_mut()
                .find(|end| end.begin_id_ref == hit.field.field_id)
            {
                marker.begin_ctrl_id = tags::FIELD_PROOFREADING_CHANGE;
            }
        }
        if let Some(&(control, _, _)) = Self::flat_path(&location).first() {
            self.mark_cell_control_dirty(location.section_index, location.para_index, control);
        }
        self.document.sections[location.section_index].raw_stream = None;
        Ok(())
    }

    /// 메모·댓글의 글자 모양과 문단 모양을 유지하며 바뀐 글만 고친다.
    pub fn set_memo_text(&mut self, id: u32, text: &str) -> Result<String, MemoError> {
        let text = &normalize_memo_text(text);
        check_text_size(text)?;
        let hit = self.memo_hit(id)?;
        if self.document_protected() {
            return Err(MemoError::read_only("protected"));
        }
        let location = hit
            .location
            .clone()
            .ok_or_else(|| MemoError::unsupported_place(hit.place))?;
        let reason = memo_readonly_reason(&hit.field.memo_paragraphs);
        if let Some(reason) = reason {
            return Err(MemoError::read_only(reason));
        }
        let paragraphs = if hit.field.memo_paragraphs.is_empty() {
            memo_paragraphs_from_text(text, self.memo_paragraph_mut(&location)?)?
        } else {
            super::memo_text_edit::edit(hit.field.memo_paragraphs, text)
        };
        let stored_end_for_reset = self
            .document
            .sections
            .get(location.section_index)
            .and_then(|section| section.paragraphs.get(location.para_index))
            .map(crate::renderer::composer::paragraph_flow_end)
            .ok_or_else(|| MemoError::not_found(id))?;
        {
            let para = self.memo_paragraph_mut(&location)?;
            let field = match para.controls.get_mut(hit.control_idx) {
                Some(Control::Field(field)) if field.is_memo() => field,
                _ => return Err(MemoError::not_found(id)),
            };
            field.memo_paragraphs = paragraphs;
            // Keep the session address stable for files that carried id 0.
            if field.field_id == 0 {
                field.field_id = id;
            }
        }
        if location.nested_path.is_empty() {
            self.reflow_paragraph(location.section_index, location.para_index);
            let hwp3_layout = self.document.layout_profile().hwp3_layout();
            crate::renderer::composer::recalculate_section_vpos(
                &mut self.document.sections[location.section_index].paragraphs,
                location.para_index,
                None,
                stored_end_for_reset,
                &self.styles,
                self.dpi,
                hwp3_layout,
            );
            self.recompose_paragraph(location.section_index, location.para_index);
        } else {
            let path = Self::flat_path(&location);
            let inner_para = path.last().map(|entry| entry.2).unwrap_or(0);
            self.reflow_cell_paragraph_by_path(
                location.section_index,
                location.para_index,
                &path,
                inner_para,
            );
            self.recalculate_cell_paragraph_vpos_by_path(
                location.section_index,
                location.para_index,
                &path,
                inner_para,
                None,
            );
            self.mark_cell_control_dirty(location.section_index, location.para_index, path[0].0);
            self.recompose_section(location.section_index);
        }
        if let Some(section) = self.document.sections.get_mut(location.section_index) {
            section.raw_stream = None;
        }
        self.mark_section_dirty(location.section_index);
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();
        Ok(r#"{"ok":true}"#.to_string())
    }

    /// Remove a memo's field and body, keeping the anchor text.
    pub fn remove_memo(&mut self, id: u32) -> Result<String, MemoError> {
        self.memo_hit(id)?;
        if self.document_protected() {
            return Err(MemoError::read_only("protected"));
        }
        // 삭제 전에 전체 자손을 확인한다. 손상된 부모 순환은 문서를 바꾸지 않고
        // 거절하며, 깊은 댓글도 호출 스택을 늘리지 않고 자식부터 지운다.
        let hits = self.memo_hits();
        let parents = self.memo_parent_map(&hits);
        let mut children: HashMap<u32, Vec<u32>> = HashMap::new();
        for hit in &hits {
            if let Some(&parent) = parents.get(&hit.id) {
                children.entry(parent).or_default().push(hit.id);
            }
        }
        let mut pending = vec![id];
        let mut visited = HashSet::new();
        let mut order = Vec::new();
        while let Some(current) = pending.pop() {
            if !visited.insert(current) {
                return Err(MemoError::invalid_range("메모 댓글 부모 관계가 순환함"));
            }
            order.push(current);
            if let Some(replies) = children.get(&current) {
                pending.extend(replies.iter().copied());
            }
        }
        // [#9624] 지우기는 전부 되거나 전혀 안 된다. `remove_memo_only` 는 답글 관계를 먼저 정리한 뒤
        // 실패할 수 있는 단계(메모 자리·원시 위치·필드 범위·끝 표시 확인)를 지나고, 뒤 메모의 성공 여부는 앞
        // 답글을 지운 뒤의 문단에 달려 있어 미리 다 확인할 수 없다. 그래서 시작할 때 문서를 떠 두고, 하나라도
        // 실패하면 관계·앞서 지운 답글까지 통째로 되돌린다.
        // - 첫 메모에서 실패하면 문서만 되돌린다. `remove_memo_only` 는 필드를 다 지운 뒤에야 재배치·조판을
        //   고치므로, 그 전에 실패하면 바뀐 것은 문서 모델(답글 관계, 반쯤 지운 자리)뿐이다(표 칸 문단을 꺼낼 때의
        //   관리 줄 캐시 인계는 구역을 dirty·정규화 무효로 둘 뿐이라 되돌린 문서에서 다시 파생된다).
        //   이 경우에는 큰 문서에서도 파생 상태를 다시 만들지 않는다.
        // - 앞서 지운 메모가 있으면 그 재배치·조판까지 되돌려야 하므로 되돌리기 스냅샷 복원
        //   (`restore_snapshot_native`)과 같은 순서로 파생 상태를 다시 만든다. 뜨기도 `save_snapshot_native` 와 같다.
        self.flush_cell_format_vpos();
        let backup = (
            self.document.clone(),
            self.text_reflowed_table_paths_for_snapshot(),
            self.loaded_rows(),
        );
        let mut removed_any = false;
        for current in order.into_iter().rev() {
            if let Err(error) = self.remove_memo_only(current) {
                let (document, text_reflowed_table_paths, loaded_rows) = backup;
                self.document = document;
                if removed_any {
                    self.restore_text_reflowed_tables_from_snapshot(&text_reflowed_table_paths);
                    self.bump_bin_data_epoch();
                    self.rebuild_derived_state_after(loaded_rows);
                }
                return Err(error);
            }
            removed_any = true;
        }
        Ok(r#"{"ok":true}"#.to_string())
    }

    fn remove_memo_only(&mut self, id: u32) -> Result<String, MemoError> {
        self.document
            .memo_parents
            .retain(|(reply, parent)| *reply != id && *parent != id);
        let hit = self.memo_hit(id)?;
        let location = hit
            .location
            .clone()
            .ok_or_else(|| MemoError::unsupported_place(hit.place))?;
        let stored_end_for_reset = self
            .document
            .sections
            .get(location.section_index)
            .and_then(|section| section.paragraphs.get(location.para_index))
            .map(crate::renderer::composer::paragraph_flow_end)
            .ok_or_else(|| MemoError::remove_failed("문단 위치를 찾을 수 없음"))?;

        if hit
            .anchor
            .end
            .is_some_and(|end| end.paragraph == hit.anchor.start.paragraph)
        {
            let para = self.memo_paragraph_mut(&location)?;
            let control_idx = memo_field_range_index(para, hit.control_idx)
                .ok_or_else(|| MemoError::remove_failed("메모 필드 범위를 찾을 수 없음"))?;
            remove_memo_field_in_para(para, hit.control_idx, control_idx)?;
        } else {
            self.remove_multi_paragraph_memo(&location, &hit)?;
        }
        let other_end = hit
            .anchor
            .end
            .filter(|end| end.paragraph != hit.anchor.start.paragraph);
        if location.nested_path.is_empty() {
            self.reflow_paragraph(location.section_index, location.para_index);
            if let Some(end) = other_end {
                self.reflow_paragraph(location.section_index, end.paragraph);
            }
            let hwp3_layout = self.document.layout_profile().hwp3_layout();
            crate::renderer::composer::recalculate_section_vpos(
                &mut self.document.sections[location.section_index].paragraphs,
                location.para_index,
                None,
                stored_end_for_reset,
                &self.styles,
                self.dpi,
                hwp3_layout,
            );
            self.recompose_section(location.section_index);
        } else {
            let path = Self::flat_path(&location);
            let inner_para = path.last().map(|entry| entry.2).unwrap_or(0);
            self.reflow_cell_paragraph_by_path(
                location.section_index,
                location.para_index,
                &path,
                inner_para,
            );
            if let Some(end) = other_end {
                self.reflow_cell_paragraph_by_path(
                    location.section_index,
                    location.para_index,
                    &path,
                    end.paragraph,
                );
            }
            self.recalculate_cell_paragraph_vpos_by_path(
                location.section_index,
                location.para_index,
                &path,
                inner_para,
                None,
            );
            self.mark_cell_control_dirty(location.section_index, location.para_index, path[0].0);
            self.recompose_section(location.section_index);
        }
        if let Some(section) = self.document.sections.get_mut(location.section_index) {
            section.raw_stream = None;
        }
        self.mark_section_dirty(location.section_index);
        self.paginate();
        self.invalidate_page_tree_cache();
        Ok(r#"{"ok":true}"#.to_string())
    }

    /// 댓글 번호 → 부모 메모 번호. 부모와 댓글이 모두 목록에 있는 관계만 쓴다.
    fn memo_parent_map(&self, hits: &[MemoHit]) -> HashMap<u32, u32> {
        if self.document.memo_parents.is_empty() {
            return HashMap::new();
        }
        let ids: HashSet<u32> = hits.iter().map(|hit| hit.id).collect();
        self.document
            .memo_parents
            .iter()
            .filter(|(id, parent)| ids.contains(id) && ids.contains(parent) && id != parent)
            .copied()
            .collect()
    }

    /// `insertMemoReply`: 한컴 12.30 메모 풍선의 댓글. 부모 메모와 같은 기준 글에 메모를 달고
    /// 부모 관계를 적는다. 댓글의 댓글은 한컴처럼 맨 위 메모의 댓글이 된다. `json` = insertMemo와 같다.
    pub fn insert_memo_reply_json_native(
        &mut self,
        parent_id: u32,
        json: &str,
    ) -> Result<String, MemoError> {
        let mut input = parse_memo_input(json)?;
        let hits = self.memo_hits();
        let parents = self.memo_parent_map(&hits);
        let mut root = parent_id;
        let mut visited = HashSet::new();
        while let Some(&parent) = parents.get(&root) {
            if !visited.insert(root) {
                return Err(MemoError::invalid_range("메모 댓글 부모 관계가 순환함"));
            }
            root = parent;
        }
        let parent = hits
            .into_iter()
            .find(|hit| hit.id == root)
            .ok_or_else(|| MemoError::not_found(parent_id))?;
        let location = parent
            .location
            .clone()
            .ok_or_else(|| MemoError::unsupported_place(parent.place))?;
        let end = parent
            .anchor
            .end
            .ok_or_else(|| MemoError::invalid_range("메모 끝 표시를 찾을 수 없음"))?;
        if parent.field.field_id == 0 {
            return Err(MemoError::unsupported_place("번호가 없는 메모"));
        }
        input.end_para_index = Some(end.paragraph);
        input.logical = true;
        let result = self.insert_memo_checked(
            location.section_index,
            location.para_index,
            &Self::flat_path(&location),
            parent.anchor.start.logical,
            end.logical,
            input,
            false,
        )?;
        let id = serde_json::from_str::<serde_json::Value>(&result)
            .ok()
            .and_then(|value| value.get("id")?.as_u64())
            .ok_or_else(|| MemoError::insert_failed("댓글 번호를 읽을 수 없음"))?
            as u32;
        self.document.memo_parents.push((id, root));
        Ok(result)
    }

    fn next_memo_identity(&self) -> Result<(u32, u32), MemoError> {
        let number = max_memo_number(&self.document).saturating_add(1).max(1);
        Ok((number, self.next_click_here_field_id()))
    }

    /// 새 메모 본문 문단은 한컴처럼 문서의 메모 스타일 모양을 쓴다. 그 스타일이 없으면 기준 문단을 따른다.
    fn memo_body_template(&self, anchor: &Paragraph) -> Paragraph {
        let memo_style = self
            .document
            .doc_info
            .styles
            .iter()
            .find(|style| style.local_name == "메모" || style.english_name == "Memo");
        match memo_style {
            Some(style) => Paragraph {
                para_shape_id: style.para_shape_id,
                char_shapes: vec![crate::model::paragraph::CharShapeRef {
                    start_pos: 0,
                    char_shape_id: u32::from(style.char_shape_id),
                }],
                ..Paragraph::new_empty()
            },
            None => anchor.clone(),
        }
    }

    /// [#9623] 방금 넣은 메모의 필드 id 가 든 답글 관계를 지운다.
    ///
    /// 답글 관계(`memo_parents`)는 메모 필드의 필드 id 로 적힌다(메모 번호 `number` 가 아니다). 메모 지우기는
    /// 제 관계를 정리하지만, 글·문단 지우기로 메모 필드가 사라지면 관계가 모델에 남는다. 새 메모의 id 는
    /// 모든 필드 id 의 가장 큰 값 + 1 이라 사라진 id 를 다시 받을 수 있고, 그러면 남은 관계가 살아나 따로 단
    /// 메모가 답글이 된다(저장의 `live_links` 도 두 id 가 모두 있어 거르지 못한다). 이 id 의 메모는 방금
    /// 생겼으므로 이 id 가 든 관계는 모두 지난 메모의 것이다. 답글 넣기는 이 뒤에 제 관계를 넣는다.
    /// 넣기가 성공한 뒤에만 부른다(넣기가 실패하면 관계를 건드리지 않는다).
    fn forget_reply_links_of_new_memo(&mut self, field_id: u32) {
        self.document
            .memo_parents
            .retain(|(reply, parent)| *reply != field_id && *parent != field_id);
    }
}

fn memo_json(
    hit: &MemoHit,
    protected: bool,
    reason: &str,
    page: u32,
    parent: Option<u32>,
) -> String {
    let (editable, readonly_reason) = if protected {
        (false, "protected")
    } else if !reason.is_empty() {
        (false, reason)
    } else {
        (true, "")
    };
    let field = &hit.field;
    let date = memo_date(field)
        .map(|value| format!("\"{}\"", json_escape(&value)))
        .unwrap_or_else(|| "null".to_string());
    let path = hit
        .location
        .as_ref()
        .map(|location| {
            if location.nested_path.is_empty() {
                "null".to_string()
            } else {
                let entries: Vec<String> = location
                    .nested_path
                    .iter()
                    .map(|entry| match entry {
                        NestedEntry::TableCell {
                            control_index,
                            cell_index,
                            para_index,
                        } => format!(
                            "{{\"type\":\"cell\",\"controlIndex\":{},\"cellIndex\":{},\"paraIndex\":{}}}",
                            control_index, cell_index, para_index
                        ),
                        NestedEntry::TextBox {
                            control_index,
                            para_index,
                        } => format!(
                            "{{\"type\":\"textbox\",\"controlIndex\":{},\"paraIndex\":{}}}",
                            control_index, para_index
                        ),
                    })
                    .collect();
                format!("[{}]", entries.join(","))
            }
        })
        .unwrap_or_else(|| "null".to_string());
    let start = hit.anchor.start;
    let end = hit.anchor.end.unwrap_or(start);
    let coordinate = |n: usize| {
        if hit.location.is_some() {
            n.to_string()
        } else {
            "null".into()
        }
    };
    format!(
        "{{\"id\":{},\"index\":{},\"parentId\":{},\"author\":\"{}\",\"date\":{},\"time\":{},\"text\":\"{}\",\"place\":\"{}\",\"sectionIndex\":{},\"paraIndex\":{},\"endParaIndex\":{},\"startCharIdx\":{},\"endCharIdx\":{},\"startLogical\":{},\"endLogical\":{},\"path\":{},\"page\":{},\"editable\":{},\"readOnlyReason\":{}}}",
        hit.id,
        memo_number(field),
        parent.map_or_else(|| "null".to_string(), |id| id.to_string()),
        json_escape(&memo_author(field)),
        date,
        memo_created_ms(&field.command).map_or_else(|| "null".to_string(), |ms| ms.to_string()),
        json_escape(&memo_text(field)),
        hit.place,
        hit.section_index,
        coordinate(hit.para_index.unwrap_or(0)),
        coordinate(end.paragraph),
        coordinate(start.text),
        coordinate(end.text),
        coordinate(start.logical),
        coordinate(end.logical),
        path,
        page,
        editable,
        if readonly_reason.is_empty() {
            "null".to_string()
        } else {
            format!("\"{}\"", readonly_reason)
        },
    )
}

/// 문자열 본문과 선택한 범위·시각을 읽는다. 잘못된 좌표를 한 문단 범위로 줄이지 않는다.
/// 시각은 `date`(RFC 3339, 그 순간만)나 `time`·`offset`(쓴 사람의 지역 시각까지)으로 받는다.
fn parse_memo_input(json: &str) -> Result<MemoInput, MemoError> {
    let invalid = || MemoError::insert_failed("메모 입력은 {author,text} 문자열 객체여야 함");
    let value: serde_json::Value = serde_json::from_str(json).map_err(|_| invalid())?;
    let object = value.as_object().ok_or_else(invalid)?;
    let member = |key: &str| match object.get(key) {
        None => Ok(String::new()),
        Some(serde_json::Value::String(text)) => Ok(text.clone()),
        Some(_) => Err(invalid()),
    };
    let end_para_index = object
        .get("endParaIndex")
        .map(|n| {
            n.as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or_else(|| MemoError::invalid_range("메모 끝 문단 번호가 잘못됨"))
        })
        .transpose()?;
    let logical = object
        .get("logical")
        .map(|value| value.as_bool().ok_or_else(invalid))
        .transpose()?
        .unwrap_or(false);
    let created = match object.get("date") {
        None => parse_memo_time(&value)?,
        Some(serde_json::Value::String(date)) => Some(MemoTime {
            filetime: crate::model::memo_time::parse_rfc3339(date).ok_or_else(|| {
                MemoError::insert_failed("메모 작성 시각은 유효한 RFC 3339 날짜여야 함")
            })?,
            offset_minutes: None,
        }),
        Some(_) => return Err(invalid()),
    };
    Ok(MemoInput {
        author: member("author")?,
        text: member("text")?,
        created,
        end_para_index,
        logical,
    })
}

/// Trim, drop `/`, `\`, `;` and control characters, cap at 64 UTF-16 units.
pub(crate) fn sanitize_author(author: &str) -> Result<String, MemoError> {
    let mut out = String::new();
    for ch in author.trim().chars() {
        if ch == '/' || ch == '\\' || ch == ';' || ch.is_control() {
            continue;
        }
        out.push(ch);
    }
    if out.encode_utf16().count() > MEMO_AUTHOR_MAX_UNITS {
        return Err(MemoError::invalid_author());
    }
    Ok(out)
}

/// Memo text as the file can hold it: `\r\n` and `\r` become `\n` (a body
/// paragraph break) and other C0 controls except `\t` are dropped. A raw `\r`
/// would be written as a paragraph end and cut the memo on reopen.
fn normalize_memo_text(text: &str) -> String {
    text.replace("\r\n", "\n")
        .replace('\r', "\n")
        .chars()
        .filter(|&ch| ch >= ' ' || ch == '\n' || ch == '\t')
        .collect()
}

fn check_text_size(text: &str) -> Result<(), MemoError> {
    if text.encode_utf16().count() > MEMO_TEXT_MAX_UNITS {
        return Err(MemoError::text_too_long());
    }
    Ok(())
}

fn new_memo_field(
    field_id: u32,
    number: u32,
    shape_ref: u32,
    author: &str,
    text: &str,
    template: &Paragraph,
    created: Option<MemoTime>,
) -> Result<Field, MemoError> {
    let time = created.map_or_else(crate::model::memo_time::now, MemoTime::filetime);
    let command = format!(
        "MEMO/{shape_ref}/{number}/{}/{}/{author}/\\;;",
        time as u32,
        time >> 32
    );
    // 넣는 쪽이 UTC 차를 주면 한컴처럼 그 사람의 지역 시각을 HWPX 만든 때로 남긴다.
    let parameters = created
        .and_then(|created| created.hancom_date_time())
        .map(|date| memo_parameters(&command, date))
        .unwrap_or_default();
    Ok(Field {
        field_type: FieldType::Memo,
        command,
        properties: 0x8001,
        extra_properties: 0,
        field_id,
        ctrl_id: tags::FIELD_UNKNOWN,
        instance_id: None,
        raw_type: None,
        ctrl_data_name: None,
        memo_index: number,
        memo_paragraphs: memo_paragraphs_from_text(text, template)?,
        memo_text_direction: None,
        raw_parameters_xml: None,
        meta_tag: None,
        parameters,
        guide_residue: None,
        hyperlink_format: None,
    })
}

fn memo_paragraphs_from_text(
    text: &str,
    template: &Paragraph,
) -> Result<Vec<Paragraph>, MemoError> {
    let mut paragraphs = Vec::new();
    for line in text.split('\n') {
        let mut para = Paragraph::new_empty_like(template);
        if !line.is_empty() {
            para.insert_text_at(0, line);
            para.has_para_text = true;
        } else {
            para.has_para_text = false;
        }
        paragraphs.push(para);
    }
    if paragraphs.is_empty() {
        paragraphs.push(Paragraph::new_empty());
    }
    Ok(paragraphs)
}

fn insert_memo_range(
    paragraphs: &mut [Paragraph],
    start: (usize, usize),
    end: (usize, usize),
    logical: bool,
    field: Field,
    check_overlap: bool,
) -> Result<(), MemoError> {
    if start > end || end.0 >= paragraphs.len() {
        return Err(MemoError::invalid_range("메모 범위가 문단과 맞지 않음"));
    }
    for (index, offset) in [start, end] {
        let para = &paragraphs[index];
        let length = if logical {
            crate::document_core::helpers::logical_paragraph_length(para)
        } else {
            para.text.chars().count()
        };
        if offset > length {
            return Err(MemoError::invalid_range("메모 범위가 문단 끝을 넘음"));
        }
    }
    if check_overlap {
        let position = |point: FieldPoint| {
            (
                point.paragraph,
                if logical { point.logical } else { point.text },
            )
        };
        for index in 0..=end.0 {
            for (_, _, anchor) in memo_anchors(paragraphs, index) {
                let other_start = position(anchor.start);
                let other_end = anchor.end.map_or(other_start, position);
                if start < other_end && other_start < end {
                    return Err(MemoError::overlap());
                }
            }
        }
    }
    wrap_field_slots(paragraphs, start, end, logical, field)
        .map_err(|error| MemoError::insert_failed(error.to_string()))?;
    Ok(())
}

fn memo_field_range_index(para: &Paragraph, control_idx: usize) -> Option<usize> {
    para.field_ranges
        .iter()
        .position(|range| range.control_idx == control_idx)
}

pub(crate) fn insert_memo_field_in_para(
    para: &mut Paragraph,
    start: usize,
    end: usize,
    field: Field,
    check_overlap: bool,
) -> Result<(), MemoError> {
    insert_memo_range(
        std::slice::from_mut(para),
        (0, start),
        (0, end),
        false,
        field,
        check_overlap,
    )
}

fn remove_begin_slot(para: &mut Paragraph, control_idx: usize) -> Result<(), MemoError> {
    if !para.remove_unclosed_field_begin(control_idx) {
        return Err(MemoError::remove_failed("메모 시작 표시를 찾을 수 없음"));
    }
    Ok(())
}

fn remove_memo_field_in_para(
    para: &mut Paragraph,
    control_idx: usize,
    range_idx: usize,
) -> Result<(), MemoError> {
    super::field_query::raw_slot_gaps(para)
        .map_err(|_| MemoError::remove_failed("메모 자리의 원시 위치를 확인할 수 없음"))?;
    let range = para
        .field_ranges
        .get(range_idx)
        .ok_or_else(|| MemoError::remove_failed("메모 필드 범위를 찾을 수 없음"))?;
    if range.start_char_idx > range.end_char_idx || range.end_char_idx > para.text.chars().count() {
        return Err(MemoError::remove_failed("메모 범위가 문단과 맞지 않음"));
    }
    if !para.unwrap_field_control(control_idx) {
        return Err(MemoError::remove_failed("메모 표시를 찾을 수 없음"));
    }
    Ok(())
}
