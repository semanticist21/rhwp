//! 개인 정보 찾기가 보는 자리 가운데 문단 글이 아닌 개체의 글.
//!
//! 덧말·글자 겹침·글맵시·책갈피 이름·찾아보기 표시·양식 개체·누름틀 안내문·메모 안 개체의 글·메모 지은이는
//! 문단 목록([`DocumentCore::private_info_paragraphs_deep_native`])에 없다. 찾기와 가리기가 같은 함수로
//! 문서를 훑으므로 목록의 차례 번호가 곧 자리다. 그림과 도형에 건 링크 주소는 찾기만 한다.

use std::collections::{BTreeMap, HashMap, HashSet};

use super::compose_controls::ComposeHost;
use crate::document_core::queries::{field_query, memo_query};
use crate::document_core::{DocumentCore, MASTER_PAGE_APPLY_BASE, MASTER_PAGE_ROOT_PARA};
use crate::error::HwpError;
use crate::model::control::{Control, Field, FieldType, FormObject};
use crate::model::document::Document;
use crate::model::paragraph::Paragraph;
use crate::model::shape::ShapeObject;

const CAPTION_CELL: usize = crate::document_core::TABLE_CAPTION_CELL_SENTINEL;

/// 찾기 목록의 한 자리.
#[derive(Clone, Debug, PartialEq, serde::Serialize)]
pub struct PrivateObjectText {
    pub kind: &'static str,
    /// 화면에서 바로 보이지 않는 자리(`master`·`hidden`·`memo`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub area: Option<&'static str>,
    pub text: String,
    /// 보호한 셀 안이거나(링크는 늘) 가릴 수 없는 자리.
    pub locked: bool,
}

/// 지금 훑는 문단의 자리.
#[derive(Clone, Default)]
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
    Text(&'a mut String),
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
            Slot::Text(text) => (*text).clone(),
            Slot::Chars(chars) => chars.iter().collect(),
            Slot::Paragraph(p) => p.text.clone(),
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
            Slot::Text(slot) => *slot = text,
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
            Slot::Paragraph(_) | Slot::Link(_) => return Err(stale()),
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

type Visit<'v> = dyn FnMut(&'static str, &Place, Slot<'_>) -> Result<(), HwpError> + 'v;

/// 문서를 차례로 훑는다. 구역 정의 컨트롤 안의 바탕쪽은 구역 바탕쪽의 사본이라 보지 않는다.
fn walk(document: &mut Document, visit: &mut Visit) -> Result<(), HwpError> {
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

impl DocumentCore {
    /// 문단 글이 아닌 개체의 글 목록. 배열 차례가 [`Self::mask_private_info_objects_native`]의 번호다.
    /// 문서는 바꾸지 않는다(가리기와 같은 함수로 훑으려고 가변으로 빌린다).
    pub fn private_info_objects_native(&mut self) -> Vec<PrivateObjectText> {
        let mut out = Vec::new();
        let listed = walk(&mut self.document, &mut |kind, at, slot| {
            out.push(PrivateObjectText {
                kind,
                area: at.area,
                text: slot.text(),
                locked: at.locked || kind == "link",
            });
            Ok(())
        });
        debug_assert!(listed.is_ok());
        out
    }

    /// `(번호, 글자 자리, 원문)`의 글자를 `mask`로 바꾼다. 줄바꿈과 탭은 둔다. 원문이 하나라도 다르거나
    /// 바꿀 수 없는 자리가 있으면 아무것도 바꾸지 않는다. 책갈피 이름이 겹치면 번호를 붙이고, 그 이름을
    /// 가리키던 상호 참조를 함께 옮긴다.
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
        let mut names: HashSet<String> = self
            .private_info_objects_native()
            .into_iter()
            .filter(|slot| slot.kind == "bookmark")
            .map(|slot| slot.text)
            .collect();
        let mut renamed: HashMap<String, String> = HashMap::new();
        let mut hosts: Vec<Place> = Vec::new();
        let (mut touched, mut masters) = (Vec::new(), Vec::new());
        let mut document = self.document.clone();
        let mut index = 0;
        walk(&mut document, &mut |kind, at, slot| {
            let Some(edits) = wanted.remove(&index) else {
                index += 1;
                return Ok(());
            };
            index += 1;
            if at.locked || kind == "link" {
                return Err(HwpError::refusal("바꿀 수 없는 자리의 글입니다."));
            }
            touched.push(at.section);
            if at.master.is_some() {
                masters.push(at.section);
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
            // 덧말과 글자 겹침은 줄 안에서 폭을 차지한다. 숨은 설명과 메모 안은 쪽에 그리지 않는다.
            if matches!(kind, "ruby" | "overlap") && matches!(at.area, None | Some("master")) {
                let mut host = at.clone();
                // 바탕쪽 안 개체의 문단은 바탕쪽 뿌리 경로로 짚는다.
                if let Some(slot) = at.master.filter(|_| !at.path.is_empty()) {
                    host.path.insert(0, (slot, 0, at.para));
                    host.para = MASTER_PAGE_ROOT_PARA;
                }
                hosts.push(host);
            }
            slot.write(new)
        })?;
        if !wanted.is_empty() {
            return Err(stale());
        }
        for list in [&mut touched, &mut masters] {
            list.sort_unstable();
            list.dedup();
        }
        for &section in &touched {
            document.sections[section].raw_stream = None;
        }
        let original = self.install_review_document(document, &masters)?;
        let moved = renamed
            .iter()
            .try_for_each(|(old, new)| self.rename_with_bookmark_references(old, new, |_| Ok(())));
        if let Err(error) = moved {
            self.document = original;
            self.rebuild_derived_state();
            return Err(error);
        }
        for host in &hosts {
            self.after_compose_edit(compose_host(host));
        }
        for section in touched {
            self.mark_section_dirty(section);
            self.recompose_section(section);
        }
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();
        Ok(())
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

fn compose_host(at: &Place) -> ComposeHost<'_> {
    let sec = at.section;
    match (at.master, at.path.as_slice()) {
        (Some(slot), []) => ComposeHost::HeaderFooter {
            sec,
            is_header: true,
            apply_to: MASTER_PAGE_APPLY_BASE + slot as u8,
            para: at.para,
        },
        (None, []) => ComposeHost::Body { sec, para: at.para },
        (_, path) => ComposeHost::Cell {
            sec,
            parent_para: at.para,
            path,
        },
    }
}
