//! 개인 정보 찾기가 보는 자리 가운데 문단 글이 아닌 개체의 글.
//!
//! 덧말·글자 겹침·글맵시·책갈피 이름·찾아보기 표시·양식 개체·누름틀 안내문·메모 안 개체의 글·메모 지은이는
//! 문단 목록([`DocumentCore::private_info_paragraphs_deep_native`])에 없다. 찾기와 가리기가 같은 함수로
//! 문서를 훑으므로 목록의 차례 번호가 곧 자리다. 그림과 도형에 건 링크 주소는 찾기만 한다.
//!
//! 책갈피 이름이 바뀌면 그 이름을 가리키던 상호 참조와 링크를 함께 옮긴다. 이름 바꾸기도 같은 길을 쓴다.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use super::compose_controls::ComposeHost;
use crate::document_core::hyperlink::{drawing_href, set_drawing_href};
use crate::document_core::queries::{field_query, memo_query};
use crate::document_core::{DocumentCore, MASTER_PAGE_APPLY_BASE, MASTER_PAGE_ROOT_PARA};
use crate::error::HwpError;
use crate::model::control::{Control, Field, FieldType, FormObject, Parameter};
use crate::model::document::Document;
use crate::model::form_script;
use crate::model::hyperlink::{command_bookmark, with_bookmark};
use crate::model::paragraph::Paragraph;
use crate::model::shape::ShapeObject;

const CAPTION_CELL: usize = crate::document_core::TABLE_CAPTION_CELL_SENTINEL;

/// 문서의 하이퍼링크 필드 하나. 끝 표지를 잃거나 글이 없어 화면에 없는 링크도 주소는 파일에 남는다.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct HyperlinkFieldEntry {
    pub command: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<&'static str>,
    pub section: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub master: Option<usize>,
    pub para: usize,
    pub path: Vec<(usize, usize, usize)>,
    pub control: usize,
    /// 화면에 링크로 보이는가. 짝이 맞고 글이나 개체를 품었다.
    pub shown: bool,
    /// 보호한 셀 안이다.
    pub locked: bool,
}

/// 찾기 목록의 한 자리.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct PrivateObjectText {
    pub kind: &'static str,
    /// 화면에서 바로 보이지 않는 자리(`master`·`hidden`·`memo`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<&'static str>,
    pub text: String,
    /// 가릴 수 없는 자리. 보호한 셀 안, 보호한 셀의 상호 참조가 가리키는 책갈피, 고칠 수 없는 스크립트, 링크다.
    pub locked: bool,
}

/// 지금 훑는 문단의 자리.
#[derive(Clone, Default, PartialEq)]
struct Place {
    section: usize,
    master: Option<usize>,
    para: usize,
    path: Vec<(usize, usize, usize)>,
    area: Option<&'static str>,
    locked: bool,
    /// 메모 본문에서 들어간 깊이. 메모 본문의 글은 메모로 찾으므로 안쪽 개체의 글만 낸다.
    memo: Option<usize>,
}

/// 글 하나. 여러 곳에 겹쳐 저장된 글은 문단이나 필드로 받아 함께 고친다.
enum Slot<'a> {
    /// 문단에 들어선 자리. 글이 아니라 목록에 넣지 않는다.
    Enter(&'a mut Paragraph),
    Text(&'a mut String),
    /// 문서 스크립트의 글. 구역에 있지 않다.
    Script(&'a mut String),
    Chars(&'a mut Vec<char>),
    Paragraph(&'a mut Paragraph),
    Guide(&'a mut Paragraph, usize),
    Help(&'a mut Paragraph, usize),
    Bookmark(&'a mut Paragraph, usize),
    Author(&'a mut Field),
    Link(&'a str),
}

fn field(paragraph: &Paragraph, control: usize) -> Option<&Field> {
    match paragraph.controls.get(control) {
        Some(Control::Field(field)) => Some(field),
        _ => None,
    }
}

impl Slot<'_> {
    fn text(&self) -> String {
        let guide = |p: &Paragraph, c| field(p, c).and_then(Field::guide_text).map(str::to_string);
        let help = |p: &Paragraph, c| field(p, c).and_then(Field::memo_text).map(str::to_string);
        match self {
            Slot::Text(text) | Slot::Script(text) => (*text).clone(),
            Slot::Chars(chars) => chars.iter().collect(),
            Slot::Enter(p) | Slot::Paragraph(p) => p.text.clone(),
            Slot::Guide(p, c) => guide(p, *c).unwrap_or_default(),
            Slot::Help(p, c) => help(p, *c).unwrap_or_default(),
            Slot::Bookmark(p, c) => match &p.controls[*c] {
                Control::Bookmark(bookmark) => bookmark.name.clone(),
                Control::Field(field) => field.ctrl_data_name.clone().unwrap_or_default(),
                _ => String::new(),
            },
            Slot::Author(field) => memo_query::memo_author(field),
            Slot::Link(href) => href.to_string(),
        }
    }

    fn write(self, text: String) -> Result<(), HwpError> {
        match self {
            Slot::Text(slot) | Slot::Script(slot) => *slot = text,
            Slot::Chars(chars) => *chars = text.chars().collect(),
            Slot::Guide(p, c) | Slot::Help(p, c) if field(p, c).is_none() => {}
            Slot::Guide(p, c) => {
                let help = Slot::Help(p, c).text();
                write_guide(p, c, &text, &help);
            }
            Slot::Help(p, c) => {
                let guide = Slot::Guide(p, c).text();
                write_guide(p, c, &guide, &text);
            }
            Slot::Bookmark(p, c) => {
                match &mut p.controls[c] {
                    Control::Bookmark(bookmark) => bookmark.name = text,
                    Control::Field(field) => field.ctrl_data_name = Some(text),
                    _ => {}
                }
                // 저장기가 새 이름으로 CTRL_DATA를 다시 만든다.
                if let Some(record) = p.ctrl_data_records.get_mut(c) {
                    *record = None;
                }
            }
            Slot::Author(field) => memo_query::set_memo_author(field, &text).map_err(|_| {
                HwpError::refusal("메모 지은이에는 이 문자를 쓸 수 없습니다. 다른 문자를 고르세요.")
            })?,
            Slot::Enter(_) | Slot::Paragraph(_) | Slot::Link(_) => return Err(stale()),
        }
        Ok(())
    }
}

/// 누름틀 명령을 다시 만들면 명령에만 적힌 필드 이름이 사라지므로 이름을 먼저 옮긴다.
fn write_guide(p: &mut Paragraph, control: usize, guide: &str, help: &str) {
    let name = field(p, control)
        .filter(|f| f.ctrl_data_name.as_deref().unwrap_or("").is_empty())
        .and_then(|f| f.extract_wstring_value("Name:"))
        .map(str::to_string);
    field_query::set_click_here_guide(p, control, guide, help);
    if let Some(name) = name {
        field_query::write_ctrl_data_name(&mut p.ctrl_data_records, control, &name);
        if let Control::Field(field) = &mut p.controls[control] {
            field.ctrl_data_name = Some(name);
        }
    }
}

fn stale() -> HwpError {
    HwpError::InvalidField("가릴 원문의 글자나 위치가 바뀌었습니다".into())
}

fn hyperlink(control: &Control) -> Option<&Field> {
    match control {
        Control::Field(field) if field.field_type == FieldType::Hyperlink => Some(field),
        _ => None,
    }
}

/// 문단이 든 목록의 자리. 같은 목록의 문단은 모두 같다.
fn list_of(at: &Place) -> Place {
    let mut list = at.clone();
    match list.path.last_mut() {
        Some(step) => step.2 = 0,
        None => list.para = 0,
    }
    list
}

type Visit<'v> = dyn FnMut(&'static str, &Place, Slot<'_>) -> Result<(), HwpError> + 'v;

/// 문서를 차례로 훑고 끝에 문서 스크립트의 글을 본다. 구역 정의 컨트롤 안의 바탕쪽은 구역 바탕쪽의 사본이라
/// 보지 않는다.
fn walk(document: &mut Document, visit: &mut Visit) -> Result<(), HwpError> {
    // 스크립트는 양식 개체를 이름으로 짚는다. 보호한 셀 안 개체의 글이면 함께 막는다.
    let mut protected = HashSet::new();
    let mut forms = |kind, at: &Place, slot: Slot<'_>| {
        if let (true, Slot::Enter(p)) = (at.locked, &slot) {
            protected.extend(p.controls.iter().filter_map(|control| match control {
                Control::Form(form) => Some(form.name.clone()),
                _ => None,
            }));
        }
        visit(kind, at, slot)
    };
    sections(document, &mut forms)?;
    let fixed = !form_script::scripts_writable(document);
    form_script::edit_shown_texts(document, &mut |owner, text| {
        let at = Place {
            locked: fixed || protected.contains(owner),
            ..Default::default()
        };
        visit("form", &at, Slot::Script(text))
    })
}

fn sections(document: &mut Document, visit: &mut Visit) -> Result<(), HwpError> {
    for (section, s) in document.sections.iter_mut().enumerate() {
        let mut at = Place {
            section,
            ..Default::default()
        };
        paragraphs(&mut s.paragraphs, &mut at, visit)?;
        for (slot, master) in s.section_def.master_pages.iter_mut().enumerate() {
            let mut at = Place {
                section,
                master: Some(slot),
                area: Some("master"),
                ..Default::default()
            };
            paragraphs(&mut master.paragraphs, &mut at, visit)?;
        }
    }
    Ok(())
}

fn paragraphs(list: &mut [Paragraph], at: &mut Place, visit: &mut Visit) -> Result<(), HwpError> {
    for (i, p) in list.iter_mut().enumerate() {
        match at.path.last_mut() {
            Some(step) => step.2 = i,
            None => at.para = i,
        }
        visit("", at, Slot::Enter(p))?;
        if at.memo.is_some_and(|depth| depth > 0) {
            visit("memoObject", at, Slot::Paragraph(p))?;
        }
        for c in 0..p.controls.len() {
            control(p, c, at, visit)?;
        }
    }
    Ok(())
}

/// 컨트롤이 품은 문단 목록 하나로 들어간다.
fn enter(
    list: &mut [Paragraph],
    at: &Place,
    step: (usize, usize),
    visit: &mut Visit,
) -> Result<(), HwpError> {
    let mut inner = at.clone();
    inner.path.push((step.0, step.1, 0));
    inner.memo = at.memo.map(|depth| depth + 1);
    paragraphs(list, &mut inner, visit)
}

fn control(p: &mut Paragraph, c: usize, at: &mut Place, visit: &mut Visit) -> Result<(), HwpError> {
    match &p.controls[c] {
        Control::Bookmark(_) => return visit("bookmark", at, Slot::Bookmark(p, c)),
        Control::Field(f) if f.field_type == FieldType::Bookmark => {
            return visit("bookmark", at, Slot::Bookmark(p, c));
        }
        Control::Field(f) if f.field_type == FieldType::ClickHere => {
            visit("guide", at, Slot::Guide(p, c))?;
            return visit("guide", at, Slot::Help(p, c));
        }
        _ => {}
    }
    match &mut p.controls[c] {
        Control::Ruby(ruby) => {
            visit("ruby", at, Slot::Text(&mut ruby.main_text))?;
            visit("ruby", at, Slot::Text(&mut ruby.ruby_text))
        }
        Control::CharOverlap(overlap) => visit("overlap", at, Slot::Chars(&mut overlap.chars)),
        Control::IndexMark(mark) => {
            visit("index", at, Slot::Text(&mut mark.first_key))?;
            visit("index", at, Slot::Text(&mut mark.second_key))
        }
        Control::Form(form) => form_texts(form, at, visit),
        Control::Field(f) if f.is_memo() => {
            visit("memoAuthor", at, Slot::Author(f))?;
            let mut inner = Place {
                area: at.area.or(Some("memo")),
                memo: Some(0),
                ..at.clone()
            };
            inner.path.push((c, 0, 0));
            paragraphs(&mut f.memo_paragraphs, &mut inner, visit)
        }
        Control::HiddenComment(comment) => {
            let inner = Place {
                area: at.area.or(Some("hidden")),
                ..at.clone()
            };
            enter(&mut comment.paragraphs, &inner, (c, 0), visit)
        }
        Control::Table(table) => {
            for (i, cell) in table.cells.iter_mut().enumerate() {
                let inner = Place {
                    locked: at.locked || cell.cell_protect(),
                    ..at.clone()
                };
                enter(&mut cell.paragraphs, &inner, (c, i), visit)?;
            }
            match &mut table.caption {
                Some(caption) => enter(&mut caption.paragraphs, at, (c, CAPTION_CELL), visit),
                None => Ok(()),
            }
        }
        Control::Shape(shape) => {
            shape_texts(shape, at, visit)?;
            for i in 0..shape.textbox_shape_count() {
                if let Some(text_box) = crate::document_core::helpers::get_textbox_at_mut(shape, i)
                {
                    enter(&mut text_box.paragraphs, at, (c, i), visit)?;
                }
            }
            match DocumentCore::shape_caption_mut(shape) {
                Some(caption) => enter(&mut caption.paragraphs, at, (c, CAPTION_CELL), visit),
                None => Ok(()),
            }
        }
        Control::Picture(picture) => {
            if let Some(href) = &picture.href {
                visit("link", at, Slot::Link(href))?;
            }
            match &mut picture.caption {
                Some(caption) => enter(&mut caption.paragraphs, at, (c, 0), visit),
                None => Ok(()),
            }
        }
        Control::Equation(equation) => match &mut equation.caption {
            Some(caption) => enter(&mut caption.paragraphs, at, (c, 0), visit),
            None => Ok(()),
        },
        Control::Footnote(note) => enter(&mut note.paragraphs, at, (c, 0), visit),
        Control::Endnote(note) => enter(&mut note.paragraphs, at, (c, 0), visit),
        Control::Header(header) => enter(&mut header.paragraphs, at, (c, 0), visit),
        Control::Footer(footer) => enter(&mut footer.paragraphs, at, (c, 0), visit),
        _ => Ok(()),
    }
}

/// 글맵시의 글과 도형 링크. 묶음은 안쪽 개체까지 본다.
fn shape_texts(shape: &mut ShapeObject, at: &Place, visit: &mut Visit) -> Result<(), HwpError> {
    let href = match shape {
        ShapeObject::Picture(picture) => picture.href.as_deref(),
        _ => shape.common().drawing_href.as_deref(),
    };
    if let Some(href) = href {
        visit("link", at, Slot::Link(href))?;
    }
    match shape {
        ShapeObject::Rectangle(rect) => match &mut rect.text_art {
            Some(art) => visit("wordArt", at, Slot::Text(&mut art.text)),
            None => Ok(()),
        },
        ShapeObject::Group(group) => group
            .children
            .iter_mut()
            .try_for_each(|child| shape_texts(child, at, visit)),
        _ => Ok(()),
    }
}

/// 양식 개체의 캡션과 내용, 콤보 상자 항목의 값과 보이는 글.
fn form_texts(form: &mut FormObject, at: &Place, visit: &mut Visit) -> Result<(), HwpError> {
    visit("form", at, Slot::Text(&mut form.caption))?;
    visit("form", at, Slot::Text(&mut form.text))?;
    for i in 0.. {
        let keys = [format!("listItem{i}"), format!("listItemDisplay{i}")];
        if !keys.iter().any(|key| form.properties.contains_key(key)) {
            break;
        }
        for key in keys {
            if let Some(value) = form.properties.get_mut(&key) {
                visit("form", at, Slot::Text(value))?;
            }
        }
    }
    Ok(())
}

/// 다시 조판할 문단과, 고치기 전 줄 흐름의 끝(본문 문단만).
struct Host {
    at: Place,
    end: Option<i32>,
}

/// 문서 사본에 한 고치기. [`DocumentCore::install_object_edit`]이 문서에 넣고 다시 조판한다.
#[derive(Default)]
struct ObjectEdit {
    hosts: Vec<Host>,
    touched: BTreeSet<usize>,
    masters: BTreeSet<usize>,
}

impl ObjectEdit {
    fn touch(&mut self, at: &Place) {
        self.touched.insert(at.section);
        if at.master.is_some() {
            self.masters.insert(at.section);
        }
    }

    /// 줄 안에서 폭이 바뀐 문단. 숨은 설명과 메모 안은 쪽에 그리지 않는다.
    fn reflow(&mut self, at: &Place, end: Option<i32>) {
        if matches!(at.area, None | Some("master")) && self.hosts.last().is_none_or(|h| h.at != *at)
        {
            self.hosts.push(Host {
                at: at.clone(),
                end,
            });
        }
    }
}

/// 문단의 줄 흐름 끝. 상자 안은 상자가 스스로 다시 짜므로 본문만 본다.
fn flow_end(at: &Place, p: &Paragraph) -> Option<i32> {
    (at.path.is_empty() && at.master.is_none())
        .then(|| crate::renderer::composer::paragraph_flow_end(p))
        .flatten()
}

/// `renamed`의 옛 이름을 가리키던 상호 참조와 링크를 새 이름으로 옮긴다. 이름을 표시하는 참조는 보이는 글도
/// 바꾼다. 묶음 안 도형의 링크는 옮기지 않는다.
fn move_bookmark_references(
    document: &mut Document,
    renamed: &HashMap<String, String>,
    edit: &mut ObjectEdit,
) -> Result<(), HwpError> {
    sections(document, &mut |_, at, slot| {
        let Slot::Enter(p) = slot else {
            return Ok(());
        };
        let end = flow_end(at, p);
        let mut changed = false;
        let mut shown = Vec::new();
        for c in 0..p.controls.len() {
            if let Control::Field(field) = &mut p.controls[c] {
                match field.field_type {
                    FieldType::CrossRef => {
                        let Some((old, rest)) = field_query::bookmark_reference(&field.command)
                        else {
                            continue;
                        };
                        let Some(new) = renamed.get(&old) else {
                            continue;
                        };
                        let rest = rest.to_owned();
                        let path = field_query::bookmark_path(new);
                        field_query::set_reference_path(field, &path, &rest)?;
                        if rest.starts_with("1;") {
                            shown.push((c, new));
                        }
                        changed = true;
                    }
                    FieldType::Hyperlink => {
                        if let Some(new) = moved_link(&field.command, renamed)? {
                            for item in &mut field.parameters.items {
                                if let Parameter::String {
                                    name: Some(name),
                                    value,
                                    ..
                                } = item
                                {
                                    if name == "Command" {
                                        *value = new.clone();
                                    }
                                }
                            }
                            field.raw_parameters_xml = None;
                            field.command = new;
                            changed = true;
                        }
                    }
                    _ => {}
                }
                continue;
            }
            let href = drawing_href(&p.controls[c]).map(|href| moved_link(href, renamed));
            if let Some(new) = href.transpose()?.flatten() {
                // 링크 자리에 다른 속성을 둔 개체는 옛 주소를 남긴다. 찾기는 고치지 못한 링크로 계속 알린다.
                changed |= set_drawing_href(p, c, Some(new)).is_ok();
            }
        }
        // 뒤쪽 범위부터 고쳐야 앞 범위의 자리가 밀리지 않는다.
        for index in (0..p.field_ranges.len()).rev() {
            let control = p.field_ranges[index].control_idx;
            if let Some((_, new)) = shown.iter().find(|(c, _)| *c == control) {
                field_query::write_field_text_keeping_properties(p, index, new)?;
                edit.reflow(at, end);
            }
        }
        if changed {
            edit.touch(at);
        }
        Ok(())
    })
}

fn moved_link(
    command: &str,
    renamed: &HashMap<String, String>,
) -> Result<Option<String>, HwpError> {
    command_bookmark(command)
        .and_then(|old| renamed.get(&old))
        .map(|new| with_bookmark(command, new))
        .transpose()
}

impl DocumentCore {
    /// 문단 글이 아닌 개체의 글 목록. 배열 차례가 [`Self::mask_private_info_objects_native`]의 번호다.
    /// 문서는 바꾸지 않는다(가리기와 같은 함수로 훑으려고 가변으로 빌린다).
    pub fn private_info_objects_native(&mut self) -> Vec<PrivateObjectText> {
        let mut out = Vec::new();
        // 보호한 셀의 상호 참조가 가리키는 책갈피는 이름을 바꿀 수 없다.
        let mut referred = HashSet::new();
        let listed = walk(&mut self.document, &mut |kind, at, slot| {
            if let Slot::Enter(p) = slot {
                if at.locked {
                    referred.extend(p.controls.iter().filter_map(bookmark_target));
                }
                return Ok(());
            }
            out.push(PrivateObjectText {
                kind,
                area: at.area,
                text: slot.text(),
                locked: at.locked || kind == "link",
            });
            Ok(())
        });
        debug_assert!(listed.is_ok());
        for slot in out.iter_mut().filter(|slot| slot.kind == "bookmark") {
            slot.locked |= referred.contains(&slot.text);
        }
        out
    }

    /// 문서의 모든 하이퍼링크 필드. 묶음 안 글상자·숨은 설명·바탕쪽·메모까지 보고, 시작과 끝의 짝을 따지지 않는다.
    /// 배열 차례가 [`Self::remove_hyperlink_fields_native`]의 번호다. 문서는 바꾸지 않는다.
    pub fn hyperlink_fields_native(&mut self) -> Vec<HyperlinkFieldEntry> {
        let mut out: Vec<HyperlinkFieldEntry> = Vec::new();
        // 뒤 문단의 끝 표지를 기다리는 링크: 문단 목록의 자리, 필드 번호, out의 번호, 글이나 개체를 품었는가.
        let mut open: Vec<(Place, u32, usize, bool)> = Vec::new();
        let listed = sections(&mut self.document, &mut |_, at, slot| {
            let Slot::Enter(p) = slot else {
                return Ok(());
            };
            let list = list_of(at);
            for end in &p.orphan_field_ends {
                let pair = (open.iter())
                    .position(|(place, id, ..)| *id == end.begin_id_ref && *place == list);
                if let Some(pair) = pair {
                    let (_, _, index, filled) = open.swap_remove(pair);
                    out[index].shown = filled || end.char_idx > 0;
                }
            }
            let holds = !p.text.is_empty() || p.controls.iter().any(Control::is_logical_inline);
            for (place, _, _, filled) in &mut open {
                *filled |= holds && *place == list;
            }
            for (c, control) in p.controls.iter().enumerate() {
                let Some(field) = hyperlink(control) else {
                    continue;
                };
                let range = p.field_ranges.iter().position(|r| r.control_idx == c);
                if range.is_none() && field.field_id != 0 {
                    let filled = p.control_text_positions()[c] < p.text.chars().count()
                        || p.controls[c..].iter().any(Control::is_logical_inline);
                    open.push((list.clone(), field.field_id, out.len(), filled));
                }
                out.push(HyperlinkFieldEntry {
                    command: field.command.clone(),
                    area: at.area,
                    section: at.section,
                    master: at.master,
                    para: at.para,
                    path: at.path.clone(),
                    control: c,
                    shown: range.is_some_and(|r| {
                        let range = &p.field_ranges[r];
                        range.start_char_idx < range.end_char_idx || p.holds_inline(r)
                    }),
                    locked: at.locked,
                });
            }
            Ok(())
        });
        debug_assert!(listed.is_ok());
        out
    }

    /// 번호로 고른 하이퍼링크 필드를 끝 표지와 함께 걷는다. 글과 서식은 남긴다.
    pub fn remove_hyperlink_fields_native(&mut self, indices: &[usize]) -> Result<(), HwpError> {
        let mut wanted: BTreeSet<usize> = indices.iter().copied().collect();
        if wanted.is_empty() {
            return Ok(());
        }
        let mut edit = ObjectEdit::default();
        let mut document = self.document.clone();
        let mut next = 0;
        let mut open: Vec<(Place, u32)> = Vec::new();
        sections(&mut document, &mut |_, at, slot| {
            let Slot::Enter(p) = slot else {
                return Ok(());
            };
            let list = list_of(at);
            for index in (0..p.orphan_field_ends.len()).rev() {
                let id = p.orphan_field_ends[index].begin_id_ref;
                let pair = (open.iter()).position(|(place, open)| *open == id && *place == list);
                if let Some(pair) = pair {
                    open.swap_remove(pair);
                    p.remove_orphan_field_end(index);
                    edit.touch(at);
                }
            }
            let mut chosen = Vec::new();
            for (c, control) in p.controls.iter().enumerate() {
                let Some(field) = hyperlink(control) else {
                    continue;
                };
                if wanted.remove(&next) {
                    chosen.push((c, field.field_id));
                }
                next += 1;
            }
            for (c, id) in chosen.into_iter().rev() {
                edit.touch(at);
                if p.unwrap_field_control(c) {
                    continue;
                }
                if !p.remove_unclosed_field_begin(c) {
                    return Err(stale());
                }
                if id != 0 {
                    open.push((list.clone(), id));
                }
            }
            Ok(())
        })?;
        if !wanted.is_empty() {
            return Err(stale());
        }
        self.install_object_edit(document, edit)
    }

    /// `(번호, 글자 자리, 원문)`의 글자를 `mask`로 바꾼다. 줄바꿈과 탭은 둔다. 원문이 하나라도 다르거나
    /// 바꿀 수 없는 자리가 있으면 아무것도 바꾸지 않는다. 책갈피 이름이 겹치면 번호를 붙이고, 그 이름을
    /// 가리키던 상호 참조와 링크를 함께 옮긴다. 이름을 표시하는 상호 참조는 글자 수가 달라질 수 있다.
    pub fn mask_private_info_objects_native(
        &mut self,
        edits: &[(usize, usize, String)],
        mask: char,
    ) -> Result<(), HwpError> {
        if mask.is_control() || mask.is_whitespace() || mask == '\u{fffc}' {
            return Err(stale());
        }
        let mut wanted: BTreeMap<usize, Vec<(usize, &str)>> = BTreeMap::new();
        for (index, start, text) in edits {
            wanted.entry(*index).or_default().push((*start, text));
        }
        if wanted.is_empty() {
            return Ok(());
        }
        let listed = self.private_info_objects_native();
        for index in wanted.keys() {
            if listed.get(*index).ok_or_else(stale)?.locked {
                return Err(HwpError::refusal("바꿀 수 없는 자리의 글입니다."));
            }
        }
        let mut names: HashSet<String> = listed
            .into_iter()
            .filter(|slot| slot.kind == "bookmark")
            .map(|slot| slot.text)
            .collect();
        let mut renamed: HashMap<String, String> = HashMap::new();
        let mut edit = ObjectEdit::default();
        let mut document = self.document.clone();
        let (mut next, mut end) = (0, None);
        walk(&mut document, &mut |kind, at, slot| {
            if let Slot::Enter(p) = slot {
                if at.path.is_empty() {
                    end = flow_end(at, p);
                }
                return Ok(());
            }
            let index = next;
            next += 1;
            let Some(edits) = wanted.remove(&index) else {
                return Ok(());
            };
            if !matches!(slot, Slot::Script(_)) {
                edit.touch(at);
            }
            if let Slot::Paragraph(p) = slot {
                return edits
                    .into_iter()
                    .try_for_each(|(start, text)| mask_paragraph(p, start, text, mask));
            }
            let old = slot.text();
            let mut chars: Vec<char> = old.chars().collect();
            for (start, text) in edits {
                let count = text.chars().count();
                let range = chars
                    .get_mut(start..start.checked_add(count).ok_or_else(stale)?)
                    .filter(|range| count > 0 && range.iter().copied().eq(text.chars()))
                    .ok_or_else(stale)?;
                for ch in range.iter_mut().filter(|ch| !matches!(ch, '\n' | '\t')) {
                    *ch = mask;
                }
            }
            let mut new: String = chars.into_iter().collect();
            if kind == "bookmark" {
                new = renamed
                    .entry(old)
                    .or_insert_with(|| {
                        let unique = (1..)
                            .map(|n| match n {
                                1 => new.clone(),
                                _ => format!("{new} {n}"),
                            })
                            .find(|name| !names.contains(name))
                            .unwrap_or_default();
                        names.insert(unique.clone());
                        unique
                    })
                    .clone();
            }
            // 덧말과 글자 겹침은 줄 안에서 폭을 차지한다.
            if matches!(kind, "ruby" | "overlap") {
                edit.reflow(at, end.filter(|_| at.path.is_empty()));
            }
            slot.write(new)
        })?;
        if !wanted.is_empty() {
            return Err(stale());
        }
        if !renamed.is_empty() {
            move_bookmark_references(&mut document, &renamed, &mut edit)?;
        }
        self.install_object_edit(document, edit)
    }

    /// `rename`으로 책갈피 이름을 바꾸고 그 이름을 가리키던 상호 참조와 링크를 옮긴다. 보호한 셀에 상호 참조가
    /// 있으면 아무것도 바꾸지 않는다.
    pub(crate) fn rename_with_bookmark_references(
        &mut self,
        old: &str,
        new: &str,
        rename: impl FnOnce(&mut Self) -> Result<(), HwpError>,
    ) -> Result<(), HwpError> {
        if old.is_empty() || old == new {
            return rename(self);
        }
        let mut document = self.document.clone();
        let mut protected = false;
        sections(&mut document, &mut |_, at, slot| {
            if let (true, Slot::Enter(p)) = (at.locked, slot) {
                protected |= p
                    .controls
                    .iter()
                    .filter_map(bookmark_target)
                    .any(|name| name == old);
            }
            Ok(())
        })?;
        if protected {
            return Err(HwpError::refusal(
                "보호한 셀에 이 책갈피를 가리키는 상호 참조가 있어 이름을 바꿀 수 없습니다",
            ));
        }
        let renamed = HashMap::from([(old.to_owned(), new.to_owned())]);
        // 책갈피 이름은 rename이 고친다. 옮길 참조를 먼저 다 고쳐 보고, 하나라도 못 고치면 시작하지 않는다.
        move_bookmark_references(&mut document, &renamed, &mut ObjectEdit::default())?;
        rename(self)?;
        let mut edit = ObjectEdit::default();
        let mut document = self.document.clone();
        move_bookmark_references(&mut document, &renamed, &mut edit)?;
        if edit.touched.is_empty() {
            return Ok(());
        }
        self.install_object_edit(document, edit)
    }

    /// 고친 사본을 문서로 삼고, 폭이 바뀐 문단을 다시 짠 다음 쪽을 한 번만 나눈다.
    fn install_object_edit(
        &mut self,
        mut document: Document,
        edit: ObjectEdit,
    ) -> Result<(), HwpError> {
        for &section in &edit.touched {
            document.sections[section].raw_stream = None;
        }
        let masters: Vec<usize> = edit.masters.into_iter().collect();
        self.install_review_document(document, &masters)?;
        let batch = std::mem::replace(&mut self.batch_mode, true);
        for Host { at, end } in &edit.hosts {
            match (at.master, at.path.as_slice()) {
                (Some(slot), []) => self.after_compose_edit(ComposeHost::HeaderFooter {
                    sec: at.section,
                    is_header: true,
                    apply_to: MASTER_PAGE_APPLY_BASE + slot as u8,
                    para: at.para,
                }),
                // 바탕쪽 안 개체의 문단은 바탕쪽 뿌리 경로로 짚는다.
                (Some(slot), path) => {
                    let path: Vec<_> = std::iter::once((slot, 0, at.para))
                        .chain(path.iter().copied())
                        .collect();
                    self.reflow_field_path_paragraph(at.section, MASTER_PAGE_ROOT_PARA, &path, None)
                }
                (None, path) => {
                    self.reflow_field_path_paragraph(at.section, at.para, path, *end);
                }
            }
        }
        self.batch_mode = batch;
        for &section in &masters {
            self.sync_section_def_controls_from_section(section);
        }
        for section in edit.touched {
            self.mark_section_dirty(section);
            self.recompose_section(section);
        }
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();
        Ok(())
    }
}

/// 상호 참조가 가리키는 책갈피 이름.
fn bookmark_target(control: &Control) -> Option<String> {
    match control {
        Control::Field(field) if field.field_type == FieldType::CrossRef => {
            field_query::bookmark_reference(&field.command).map(|(name, _)| name)
        }
        _ => None,
    }
}

/// 줄바꿈과 탭은 글자로 바꿀 수 없어 그 사이만 가린다.
fn mask_paragraph(p: &mut Paragraph, start: usize, text: &str, mask: char) -> Result<(), HwpError> {
    let mut at = start;
    for piece in text.split(['\n', '\t']) {
        if !piece.is_empty() {
            p.mask_text_preserving_review(at, piece, mask)?;
        }
        at += piece.chars().count() + 1;
    }
    Ok(())
}
