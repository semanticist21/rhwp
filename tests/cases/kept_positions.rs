//! 관계형: 편집 앞에 맡긴 자리가 편집·되돌리기·다시 실행 뒤 같은 글자·문단·개체를 가리키는 계약.
//! 주석 갱신: 2026-12-22T20:00:00+09:00 (새 파일).
//! 입력은 메모리에서 공개 편집 API로 만들며 좌표나 그림을 고정하지 않아 시각 측정은 해당이 없다.
//!
//! 정답은 엔진 표지를 쓰지 않는다. 글자가 모두 다른 문서에 같은 편집을 해서, 그 글자가 간 곳을 글로 찾아 견준다.
//! 같은 글과 빈 문단이 되풀이되는 문서는 같은 자리에 같은 결과를 내야 한다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::hyperlink::HyperlinkTarget;
use rhwp::document_core::{
    DocumentCore, FillTemplateRequest, ParagraphBlockPathStep, PrivateInfoRange, TemplateBinding,
    TemplateFillTarget, TemplateScope, MASTER_PAGE_APPLY_BASE, MASTER_PAGE_ROOT_PARA,
};
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::shape::ShapeObject;
use rhwp::wasm_api::HwpDocument;
use serde_json::{json, Value};
use std::collections::HashSet;

type Step = (usize, usize, usize);
const CAPTION: usize = 65534;

/// 글 목록 하나. 본문이면 `path`가 비고, 아니면 마지막 마디의 문단 번호는 쓰지 않는다.
#[derive(Clone, Debug)]
struct Area {
    name: &'static str,
    para: usize,
    path: Vec<Step>,
}

impl Area {
    fn at(&self, para: usize) -> Vec<Step> {
        let mut path = self.path.clone();
        path.last_mut().unwrap().2 = para;
        path
    }

    fn address(&self, para: usize, offset: usize) -> Value {
        if self.path.is_empty() {
            return json!({"section": 0, "para": para, "path": [], "offset": offset});
        }
        let path: Vec<Value> = (self.at(para).into_iter())
            .map(|(control, cell, para)| {
                json!({"controlIndex": control, "cellIndex": cell, "cellParaIndex": para})
            })
            .collect();
        json!({"section": 0, "para": self.para, "path": path, "offset": offset})
    }
}

fn ok(text: &str) -> Value {
    let value: Value = serde_json::from_str(text).unwrap();
    assert_ne!(value["ok"], false, "{value}");
    value
}

fn number(value: &Value, key: &str) -> usize {
    value[key]
        .as_u64()
        .unwrap_or_else(|| panic!("{key}: {value}")) as usize
}

fn blank() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core
}

fn child(control: &Control, cell: usize) -> &[Paragraph] {
    match control {
        Control::Table(table) if cell == CAPTION => &table.caption.as_ref().unwrap().paragraphs,
        Control::Table(table) => &table.cells[cell].paragraphs,
        Control::Shape(shape) => {
            let ShapeObject::Rectangle(shape) = shape.as_ref() else {
                panic!("글상자가 아니다");
            };
            if cell == CAPTION {
                &shape.drawing.caption.as_ref().unwrap().paragraphs
            } else {
                &shape.drawing.text_box.as_ref().unwrap().paragraphs
            }
        }
        Control::Picture(picture) => &picture.caption.as_ref().unwrap().paragraphs,
        Control::Footnote(note) => &note.paragraphs,
        Control::Endnote(note) => &note.paragraphs,
        Control::Header(header) => &header.paragraphs,
        Control::Footer(footer) => &footer.paragraphs,
        other => panic!("{other:?}"),
    }
}

fn paragraphs<'a>(core: &'a DocumentCore, area: &Area) -> &'a [Paragraph] {
    let section = &core.document().sections[0];
    let mut steps = area.path.iter();
    let (mut list, mut para) = if area.para == MASTER_PAGE_ROOT_PARA {
        let root = steps.next().unwrap();
        let masters = &section.section_def.master_pages;
        (masters[root.0].paragraphs.as_slice(), root.2)
    } else {
        (section.paragraphs.as_slice(), area.para)
    };
    for &(control, cell, next) in steps {
        list = child(&list[para].controls[control], cell);
        para = next;
    }
    list
}

fn lines(core: &DocumentCore, area: &Area) -> Vec<Vec<char>> {
    paragraphs(core, area)
        .iter()
        .map(|p| p.text.chars().collect())
        .collect()
}

/// 앱이 영역마다 부르는 편집 함수가 다르다. 본문 주석과 머리말·꼬리말은 셀 경로가 아닌 전용 함수를 쓴다.
enum Kind {
    Body,
    Note(usize),
    /// 머리말인지와 엔진 `apply_to`. 바탕쪽 글은 `MASTER_PAGE_APPLY_BASE`부터다.
    HeaderFooter(bool, u8),
    Path,
}

impl Area {
    fn kind(&self) -> Kind {
        match self.name {
            _ if self.path.is_empty() => Kind::Body,
            "각주" | "미주" => Kind::Note(self.path[0].0),
            "머리말" => Kind::HeaderFooter(true, 0),
            "꼬리말" => Kind::HeaderFooter(false, 0),
            "바탕쪽" => Kind::HeaderFooter(false, MASTER_PAGE_APPLY_BASE),
            _ => Kind::Path,
        }
    }
}

fn insert(core: &mut DocumentCore, area: &Area, para: usize, offset: usize, text: &str) {
    let host = area.para;
    let done = match area.kind() {
        Kind::Body => core.insert_text_native(0, para, offset, text),
        Kind::Note(note) => core.insert_text_in_footnote_native(0, host, note, para, offset, text),
        Kind::HeaderFooter(header, apply_to) => {
            core.insert_text_in_header_footer_native(0, header, apply_to, para, offset, text)
        }
        Kind::Path => core.insert_text_in_cell_by_path(0, host, &area.at(para), offset, text),
    };
    ok(&done.unwrap_or_else(|error| panic!("{} 넣기: {error}", area.name)));
}

fn split(core: &mut DocumentCore, area: &Area, para: usize, offset: usize) {
    let host = area.para;
    let done = match area.kind() {
        Kind::Body => core.split_paragraph_native(0, para, offset, None),
        Kind::Note(note) => {
            core.split_paragraph_in_footnote_native(0, host, note, para, offset, None)
        }
        Kind::HeaderFooter(header, apply_to) => {
            core.split_paragraph_in_header_footer_native(0, header, apply_to, para, offset, None)
        }
        Kind::Path => core.split_paragraph_in_cell_by_path(0, host, &area.at(para), offset, None),
    };
    ok(&done.unwrap_or_else(|error| panic!("{} 나누기: {error}", area.name)));
}

fn merge(core: &mut DocumentCore, area: &Area, para: usize) {
    let host = area.para;
    let done = match area.kind() {
        Kind::Body => core.merge_paragraph_native(0, para),
        Kind::Note(note) => core.merge_paragraph_in_footnote_native(0, host, note, para),
        Kind::HeaderFooter(header, apply_to) => {
            core.merge_paragraph_in_header_footer_native(0, header, apply_to, para)
        }
        Kind::Path => core.merge_paragraph_in_cell_by_path(0, host, &area.at(para)),
    };
    ok(&done.unwrap_or_else(|error| panic!("{} 합치기: {error}", area.name)));
}

fn erase(core: &mut DocumentCore, area: &Area, from: (usize, usize), to: (usize, usize)) {
    let host = area.para;
    let done = match area.kind() {
        Kind::Body => core.delete_range_native(0, from.0, from.1, to.0, to.1, None),
        Kind::Note(note) => {
            // 앱은 여러 문단에 걸친 주석 글을 문단마다 지우고 합친다.
            let cut = |core: &mut DocumentCore, para: usize, start: usize, end: usize| {
                if end > start {
                    core.delete_text_in_footnote_native(0, host, note, para, start, end - start)
                        .unwrap();
                }
            };
            if from.0 == to.0 {
                cut(core, from.0, from.1, to.1);
                return;
            }
            cut(core, to.0, 0, to.1);
            for para in (from.0..to.0).rev() {
                let start = if para == from.0 { from.1 } else { 0 };
                let end = lines(core, area)[para].len();
                cut(core, para, start, end);
                merge(core, area, para + 1);
            }
            return;
        }
        Kind::HeaderFooter(header, apply_to) => core.replace_range_in_header_footer_native(
            0, header, apply_to, from.0, from.1, to.0, to.1, "",
        ),
        Kind::Path => {
            let path = area.at(from.0);
            core.delete_range_in_cell_by_path(0, host, &path, from.0, from.1, to.0, to.1)
        }
    };
    ok(&done.unwrap_or_else(|error| panic!("{} 지우기: {error}", area.name)));
}

/// 영역마다 빈 글 목록 하나를 가진 문서.
fn areas() -> Vec<(DocumentCore, Area)> {
    let mut made = Vec::new();
    let mut push = |core: DocumentCore, name, para, path| {
        made.push((core, Area { name, para, path }));
    };
    push(blank(), "본문", 0, vec![]);

    let table = || {
        let mut core = blank();
        core.insert_text_native(0, 0, 0, "앞").unwrap();
        core.split_paragraph_native(0, 0, 1, None).unwrap();
        let table = ok(&core.create_table_native(0, 1, 0, 2, 2).unwrap());
        let (para, control) = (number(&table, "paraIdx"), number(&table, "controlIdx"));
        (core, para, control)
    };
    let (core, para, control) = table();
    push(core, "표 칸", para, vec![(control, 1, 0)]);

    let (mut core, para, control) = table();
    let path = vec![(control, 1, 0)];
    let inner = ok(&core
        .create_table_in_cell_by_path_native(0, para, &path, 0, 2, 2, None, None, true)
        .unwrap());
    let host = (control, 1, number(&inner, "cellParaIdx"));
    let nested = number(&inner, "controlIdx");
    push(core, "중첩 표 칸", para, vec![host, (nested, 2, 0)]);

    let (mut core, para, control) = table();
    let path = [(control, 0, 0)];
    ok(&core
        .insert_footnote_by_path_native(0, para, &path, 0)
        .unwrap());
    let host = Area {
        name: "",
        para,
        path: vec![(control, 0, 0)],
    };
    let note = paragraphs(&core, &host)[0].controls.iter();
    let note = note
        .enumerate()
        .find(|(_, c)| matches!(c, Control::Footnote(_)))
        .unwrap()
        .0;
    push(
        core,
        "칸 안 각주",
        para,
        vec![(control, 0, 0), (note, 0, 0)],
    );

    let shape = |kind: &str| {
        let mut core = blank();
        let made = ok(&core
            .create_shape_control_native(
                0,
                0,
                0,
                20000,
                9000,
                1000,
                1000,
                false,
                "InFrontOfText",
                kind,
                false,
                false,
                &[],
            )
            .unwrap());
        let (para, control) = (number(&made, "paraIdx"), number(&made, "controlIdx"));
        (core, para, control)
    };
    let (core, para, control) = shape("textbox");
    push(core, "글상자", para, vec![(control, 0, 0)]);
    let (mut core, para, control) = shape("rectangle");
    core.set_shape_properties_native(0, para, control, r#"{"hasCaption":true}"#)
        .unwrap();
    let area = Area {
        name: "",
        para,
        path: vec![(control, CAPTION, 0)],
    };
    let length = lines(&core, &area)[0].len();
    if length > 0 {
        erase(&mut core, &area, (0, 0), (0, length));
    }
    push(core, "캡션", para, area.path);

    for (name, footnote) in [("각주", true), ("미주", false)] {
        let mut core = blank();
        core.insert_text_native(0, 0, 0, "본문").unwrap();
        ok(&if footnote {
            core.insert_footnote_native(0, 0, 1)
        } else {
            core.insert_endnote_native(0, 0, 1)
        }
        .unwrap());
        let controls = &core.document().sections[0].paragraphs[0].controls;
        let note = controls
            .iter()
            .position(|c| matches!(c, Control::Footnote(_) | Control::Endnote(_)))
            .unwrap();
        push(core, name, 0, vec![(note, 0, 0)]);
    }
    for (name, header) in [("머리말", true), ("꼬리말", false)] {
        let mut core = blank();
        core.create_header_footer_native(0, header, 0).unwrap();
        let found = core.document().sections[0]
            .paragraphs
            .iter()
            .enumerate()
            .find_map(|(para, p)| {
                let control = p
                    .controls
                    .iter()
                    .position(|c| matches!(c, Control::Header(_) | Control::Footer(_)))?;
                Some((para, control))
            });
        let (para, control) = found.unwrap();
        push(core, name, para, vec![(control, 0, 0)]);
    }
    let mut core = blank();
    core.create_master_page_native(0, r#"{"applyTo":0}"#)
        .unwrap();
    push(core, "바탕쪽", MASTER_PAGE_ROOT_PARA, vec![(0, 0, 0)]);
    made
}

/// 비어 있던 목록에 줄들을 쓴다. 각주처럼 처음부터 있는 글은 첫 줄 앞에 남는다.
fn write(core: &mut DocumentCore, area: &Area, text: &[String]) {
    let mut at = lines(core, area)[0].len();
    for (index, line) in text.iter().enumerate() {
        if index > 0 {
            split(core, area, index - 1, at);
            at = 0;
        }
        if !line.is_empty() {
            insert(core, area, index, at, line);
        }
        at += line.chars().count();
    }
}

fn check(core: &DocumentCore, name: &str) {
    core.check_position_marks_native()
        .unwrap_or_else(|error| panic!("{name}: {error}"));
}

fn every(core: &DocumentCore, area: &Area) -> Vec<(usize, usize)> {
    lines(core, area)
        .iter()
        .enumerate()
        .flat_map(|(para, line)| (0..=line.len()).map(move |offset| (para, offset)))
        .collect()
}

fn capture(core: &mut DocumentCore, area: &Area, at: &[(usize, usize)]) -> u32 {
    let request: Vec<Value> = at.iter().map(|&(p, o)| area.address(p, o)).collect();
    core.capture_positions_native(&Value::from(request).to_string())
        .unwrap()
}

type Place = ((usize, usize), String);

/// 돌려받은 자리. 이 검사의 편집은 목록 밖을 바꾸지 않으므로 목록 주소도 그대로여야 한다.
fn resolve(core: &mut DocumentCore, area: &Area, id: u32) -> Vec<Place> {
    let places: Value = serde_json::from_str(&core.resolve_positions_native(id).unwrap()).unwrap();
    let places = places.as_array().unwrap();
    places
        .iter()
        .map(|place| {
            let para = if area.path.is_empty() {
                number(place, "para")
            } else {
                number(&place["path"][area.path.len() - 1], "cellParaIndex")
            };
            let offset = number(place, "offset");
            let mut expected = area.address(para, offset);
            expected["textOffset"] = offset.into();
            expected["state"] = place["state"].clone();
            assert_eq!(*place, expected, "{}", area.name);
            ((para, offset), place["state"].as_str().unwrap().to_owned())
        })
        .collect()
}

/// 글자가 모두 다른 글에서 자리가 갈 곳. 곁의 글자가 모두 사라져 글만으로 알 수 없으면 `None`이다.
fn expected(
    before: &[Vec<char>],
    after: &[Vec<char>],
    (para, offset): (usize, usize),
) -> Option<Place> {
    let line = &before[para];
    let find = |c: &char| {
        after.iter().enumerate().find_map(|(para, line)| {
            let offset = line.iter().position(|each| each == c)?;
            Some((para, offset))
        })
    };
    let old: HashSet<char> = before.iter().flatten().copied().collect();
    let start = |(para, offset): (usize, usize)| {
        let merged = after[para][..offset].iter().any(|c| old.contains(c));
        (para, if merged { offset } else { 0 })
    };
    let (left, right) = line.split_at(offset);
    let kept = |place| Some((place, "kept".to_owned()));
    let removed = |place| Some((place, "removed".to_owned()));
    // 주석 첫머리의 빈칸은 되풀이돼 글로 가릴 수 없다.
    if [left.last(), right.first()].contains(&Some(&' ')) {
        return None;
    }
    let Some(last) = left.last() else {
        if let Some(place) = find(right.first()?) {
            return kept(start(place));
        }
        // 첫 글자를 지웠다. 문단이 그 자리에서 시작하면 그대로고, 앞 문단과 합쳐졌으면 지운 자리다.
        let place = start(right.iter().find_map(find)?);
        return if place.1 == 0 {
            kept(place)
        } else {
            removed(place)
        };
    };
    if let Some((para, offset)) = find(last) {
        return kept((para, offset + 1));
    }
    match right.first() {
        // 왼쪽을 지운 문단 끝은 문단 끝을 따라가므로 글로는 알 수 없다.
        None => return None,
        Some(first) => {
            if let Some(place) = find(first) {
                return kept(place);
            }
        }
    }
    if let Some((near, (para, offset))) = left.iter().rev().find_map(|c| Some((c, find(c)?))) {
        return if *near == ' ' {
            None
        } else {
            removed((para, offset + 1))
        };
    }
    removed(start(right.iter().find_map(find)?))
}

type Edit = (&'static str, fn(&mut DocumentCore, &Area, &str));

/// 셋째 인자는 새로 쓸 글 네 글자다. 줄 길이는 [`LENGTHS`]다.
const EDITS: &[Edit] = &[
    ("가운데 넣기", |c, a, new| insert(c, a, 1, 2, new)),
    ("처음에 넣기", |c, a, new| insert(c, a, 1, 0, new)),
    ("끝에 넣기", |c, a, new| insert(c, a, 1, 4, new)),
    ("가운데 지우기", |c, a, _| erase(c, a, (1, 1), (1, 3))),
    ("처음 지우기", |c, a, _| erase(c, a, (1, 0), (1, 2))),
    ("끝 지우기", |c, a, _| erase(c, a, (1, 2), (1, 4))),
    ("문단 글 모두 지우기", |c, a, _| {
        erase(c, a, (1, 0), (1, 4))
    }),
    ("가운데 나누기", |c, a, _| split(c, a, 1, 2)),
    ("처음에서 나누기", |c, a, _| split(c, a, 1, 0)),
    ("끝에서 나누기", |c, a, _| split(c, a, 1, 4)),
    ("빈 문단 나누기", |c, a, _| split(c, a, 2, 0)),
    ("합치기", |c, a, _| merge(c, a, 1)),
    ("빈 문단을 앞에 합치기", |c, a, _| merge(c, a, 2)),
    ("빈 문단에 뒤를 합치기", |c, a, _| merge(c, a, 3)),
    ("여러 문단 지우기", |c, a, _| {
        erase(c, a, (0, 2), (4, 1))
    }),
    ("문단째 지우기", |c, a, _| erase(c, a, (1, 0), (3, 0))),
    (
        "같은 글을 위에 끼우고 아래를 지우기",
        |c, a, new| {
            split(c, a, 1, 0);
            insert(c, a, 1, 0, new);
            erase(c, a, (4, 0), (5, 0));
        },
    ),
    ("지우고 넣기", |c, a, new| {
        erase(c, a, (3, 1), (3, 3));
        insert(c, a, 3, 1, new);
    }),
    ("여러 곳 고치기", |c, a, new| {
        erase(c, a, (0, 0), (0, 1));
        split(c, a, 1, 3);
        insert(c, a, 5, 2, new);
        merge(c, a, 1);
        split(c, a, 4, 2);
        merge(c, a, 3);
    }),
];
const LENGTHS: [usize; 6] = [4, 4, 0, 4, 4, 6];

fn distinct() -> Vec<String> {
    let mut chars = ('가'..='힣').step_by(7);
    (LENGTHS.iter())
        .map(|&length| chars.by_ref().take(length).collect())
        .collect()
}

fn alike() -> Vec<String> {
    LENGTHS.iter().map(|&length| "같".repeat(length)).collect()
}

/// 편집 하나의 앞→뒤, 되돌리기, 다시 실행에서 모든 자리가 간 곳.
fn journey(
    mut core: DocumentCore,
    area: &Area,
    text: &[String],
    new: &str,
    edit: &Edit,
) -> Vec<Vec<Place>> {
    let name = format!("{} {}", area.name, edit.0);
    write(&mut core, area, text);
    check(&core, &name);
    let before = lines(&core, area);
    let snapshot = core.save_snapshot_native();
    let at = every(&core, area);
    let id = capture(&mut core, area, &at);
    (edit.1)(&mut core, area, new);
    check(&core, &name);
    let after = lines(&core, area);
    let forward = resolve(&mut core, area, id);
    // 되돌리기와 다시 실행은 앱처럼 지금 문서를 보관하고 앞 문서로 바꾼다.
    let mut swap = |core: &mut DocumentCore, snapshot: u32| {
        let at = every(core, area);
        let id = capture(core, area, &at);
        let current = core.save_snapshot_native();
        core.restore_snapshot_native(snapshot).unwrap();
        check(core, &name);
        (current, resolve(core, area, id))
    };
    let (redo, undone) = swap(&mut core, snapshot);
    assert_eq!(lines(&core, area), before, "{name}");
    let (_, redone) = swap(&mut core, redo);
    assert_eq!(lines(&core, area), after, "{name}");
    assert_eq!(
        forward, redone,
        "{name}: 다시 실행은 편집과 같은 자리로 간다"
    );
    if text == distinct() {
        let at = |lines: &[Vec<char>]| -> Vec<(usize, usize)> {
            let paras = lines.iter().enumerate();
            paras
                .flat_map(|(para, line)| (0..=line.len()).map(move |offset| (para, offset)))
                .collect()
        };
        for (direction, from, to, got) in [
            ("편집", &before, &after, &forward),
            ("되돌리기", &after, &before, &undone),
        ] {
            let mut known = 0;
            for (&at, place) in at(from).iter().zip(got) {
                if let Some(want) = expected(from, to, at) {
                    known += 1;
                    assert_eq!(*place, want, "{name} {direction}: {at:?}\n{from:?}\n{to:?}");
                }
            }
            assert!(known >= 10, "{name} {direction}: {known}");
        }
    }
    vec![forward, undone, redone]
}

#[test]
fn every_position_follows_its_text_in_every_area_through_edit_undo_and_redo() {
    for edit in EDITS {
        for ((core, area), (twin, _)) in areas().into_iter().zip(areas()) {
            let unique = journey(core, &area, &distinct(), "①②③④", edit);
            let same = journey(twin, &area, &alike(), "같같같같", edit);
            assert_eq!(
                unique, same,
                "{} {}: 같은 글이 되풀이돼도 같다",
                area.name, edit.0
            );
        }
    }
}

fn place(value: &Value) -> (usize, usize, &str) {
    (
        number(value, "para"),
        number(value, "offset"),
        value["state"].as_str().unwrap(),
    )
}

fn resolved(core: &mut DocumentCore, id: u32) -> Vec<Value> {
    let text = core.resolve_positions_native(id).unwrap();
    serde_json::from_str(&text).unwrap()
}

fn body() -> Area {
    Area {
        name: "본문",
        para: 0,
        path: vec![],
    }
}

fn body_with(text: &[&str]) -> DocumentCore {
    let mut core = blank();
    let text: Vec<String> = text.iter().map(|line| line.to_string()).collect();
    write(&mut core, &body(), &text);
    core
}

#[test]
fn blank_paragraphs_keep_their_own_identity() {
    let area = body();
    let mut core = body_with(&["", "", "", ""]);
    let snapshot = core.save_snapshot_native();
    let id = capture(&mut core, &area, &[(0, 0), (1, 0), (2, 0), (3, 0)]);
    // 둘째 문단을 지우고(첫 문단에 합친다) 셋째 앞에 빈 문단을 끼운다.
    merge(&mut core, &area, 1);
    ok(&core.insert_paragraph_native(0, 1).unwrap());
    check(&core, "빈 문단");
    let got = resolved(&mut core, id);
    let got: Vec<_> = got.iter().map(place).collect();
    // 합친 문단에는 뒤 문단의 끝이 남는다. 앞 문단의 자리는 그 이음매라 같은 곳이다.
    assert_eq!(
        got,
        [
            (0, 0, "removed"),
            (0, 0, "kept"),
            (2, 0, "kept"),
            (3, 0, "kept")
        ]
    );
    let id = capture(&mut core, &area, &[(0, 0), (1, 0), (2, 0), (3, 0)]);
    core.restore_snapshot_native(snapshot).unwrap();
    let got = resolved(&mut core, id);
    let got: Vec<_> = got.iter().map(place).collect();
    assert_eq!(
        got,
        [
            (1, 0, "kept"),
            (2, 0, "removed"),
            (2, 0, "kept"),
            (3, 0, "kept")
        ]
    );
}

#[test]
fn a_position_in_a_blank_paragraph_stays_before_a_paragraph_added_after_it() {
    for (mut core, area) in areas() {
        let name = area.name;
        write(&mut core, &area, &["앞", "", "뒤"].map(String::from));
        let snapshot = core.save_snapshot_native();
        let at = [(0, 1), (1, 0), (2, 0)];
        let kept = |at: [(usize, usize); 3]| at.map(|at| (at, "kept".to_owned())).to_vec();
        let id = capture(&mut core, &area, &at);
        split(&mut core, &area, 1, 0);
        insert(&mut core, &area, 2, 0, "새 글");
        check(&core, name);
        let added = kept([(0, 1), (1, 0), (3, 0)]);
        assert_eq!(resolve(&mut core, &area, id), added, "{name}");
        let id = capture(&mut core, &area, &at);
        core.restore_snapshot_native(snapshot).unwrap();
        let back = resolve(&mut core, &area, id);
        assert_eq!(back[..2], kept(at)[..2], "{name} 되돌리기");

        // 나눈 빈 문단을 바로 다시 이어도 원래 빈 문단이다.
        let id = capture(&mut core, &area, &at);
        split(&mut core, &area, 1, 0);
        merge(&mut core, &area, 2);
        check(&core, name);
        assert_eq!(resolve(&mut core, &area, id), kept(at), "{name} 다시 잇기");
    }
}

/// 합치기를 되돌리면 뒤 문단이 제 끝을 되찾는다. 앞 문단이 비었거나 표만 들었어도 같다.
#[test]
fn undoing_a_merge_of_blank_paragraphs_gives_each_its_own_end() {
    for table in [false, true] {
        let mut core = body_with(&["앞", "", "", "뒤"]);
        if table {
            core.create_table_native(0, 1, 0, 1, 1).unwrap();
        }
        let first = (core.document().sections[0].paragraphs.iter())
            .position(|para| para.text.is_empty())
            .unwrap();
        let next = first + 1;
        assert!(core.document().sections[0].paragraphs[next].text.is_empty());
        let id = capture(&mut core, &body(), &[(next, 0)]);
        let merged = ok(&core.merge_paragraph_native(0, next).unwrap());
        let meta = serde_json::from_value(merged["removedParaMeta"].clone()).unwrap();
        let at = number(&merged, "charOffset");
        core.split_paragraph_native(0, first, at, Some(meta))
            .unwrap();
        let back = resolve(&mut core, &body(), id);
        assert_eq!(back, [((next, 0), "kept".to_owned())], "표 {table}");
    }
}

#[test]
fn positions_inside_every_area_follow_their_host_through_body_edits() {
    for (mut core, area) in areas().into_iter().skip(1) {
        write(&mut core, &area, &alike());
        let master = area.para == MASTER_PAGE_ROOT_PARA;
        let at = every(&core, &area);
        let snapshot = core.save_snapshot_native();
        let request: Vec<Value> = at.iter().map(|&(p, o)| area.address(p, o)).collect();
        let request = Value::from(request).to_string();
        let id = core.capture_positions_native(&request).unwrap();
        core.insert_text_native(0, 0, 0, "위").unwrap();
        core.split_paragraph_native(0, 0, 1, None).unwrap();
        core.insert_paragraph_native(0, 1).unwrap();
        check(&core, area.name);
        let pushed = resolved(&mut core, id);
        for (&(para, offset), got) in at.iter().zip(&pushed) {
            let mut moved = area.clone();
            if !master {
                // 구역 정의와 머리말 부호는 구역 첫 문단에 남고 글과 개체는 뒤 문단으로 간다.
                moved.para = number(got, "para");
            }
            assert_eq!(got["state"], "kept", "{}", area.name);
            assert_eq!(got["offset"], offset, "{}", area.name);
            moved.path = (got["path"].as_array().unwrap().iter())
                .map(|step| {
                    let at = |key| number(step, key);
                    (at("controlIndex"), at("cellIndex"), at("cellParaIndex"))
                })
                .collect();
            assert_eq!(moved.path.last().unwrap().2, para, "{}", area.name);
            assert_eq!(
                paragraphs(&core, &moved).len(),
                LENGTHS.len(),
                "{}",
                area.name
            );
        }
        let first = &pushed[0];
        let request = Value::from(pushed.clone()).to_string();
        let id = core.capture_positions_native(&request).unwrap();
        core.restore_snapshot_native(snapshot).unwrap();
        for (&(para, offset), got) in at.iter().zip(resolved(&mut core, id)) {
            let mut want = area.address(para, offset);
            want["textOffset"] = offset.into();
            want["state"] = "kept".into();
            assert_eq!(got, want, "{} {first}", area.name);
        }
    }
}

#[test]
fn deleting_the_host_reports_where_it_was() {
    for (mut core, area) in areas().into_iter().skip(1) {
        if area.para == MASTER_PAGE_ROOT_PARA || area.path.len() > 1 {
            continue;
        }
        write(&mut core, &area, &alike());
        let snapshot = core.save_snapshot_native();
        let id = capture(&mut core, &area, &[(1, 2)]);
        let host =
            core.document().sections[0].paragraphs[area.para].controls[area.path[0].0].clone();
        let control = area.path[0].0;
        match host {
            Control::Table(_) => core.delete_table_control_native(0, area.para, control),
            Control::Shape(_) => core.delete_shape_control_native(0, area.para, control),
            Control::Header(_) => core.delete_header_footer_native(0, true, 0),
            Control::Footer(_) => core.delete_header_footer_native(0, false, 0),
            Control::Footnote(_) | Control::Endnote(_) => {
                core.delete_range_logical_native(0, area.para, 1, area.para, 2)
            }
            other => panic!("{other:?}"),
        }
        .unwrap();
        check(&core, area.name);
        let got = resolved(&mut core, id);
        assert_eq!(got[0]["state"], "removed", "{} {}", area.name, got[0]);
        assert_eq!(got[0]["path"], json!([]), "{}", area.name);
        // 되돌리면 개체와 그 안의 글이 같은 표지로 돌아온다. 지운 자리에 있던 캐럿은 본문에 남는다.
        let id = core
            .capture_positions_native(&Value::from(got).to_string())
            .unwrap();
        core.restore_snapshot_native(snapshot).unwrap();
        assert_eq!(
            resolved(&mut core, id)[0]["path"],
            json!([]),
            "{}",
            area.name
        );
        check(&core, area.name);
    }
}

#[test]
fn table_rows_columns_and_merges_move_cells_exactly() {
    let mut core = blank();
    let made = ok(&core.create_table_native(0, 0, 0, 3, 3).unwrap());
    let (para, control) = (number(&made, "paraIdx"), number(&made, "controlIdx"));
    let cell = |cell: usize| Area {
        name: "칸",
        para,
        path: vec![(control, cell, 0)],
    };
    for index in 0..9 {
        insert(&mut core, &cell(index), 0, 0, "같은 글");
    }
    // 칸 번호가 아니라 행·열로 견준다.
    let grid = |core: &DocumentCore, value: &Value| {
        let Control::Table(table) =
            &core.document().sections[0].paragraphs[number(value, "para")].controls[control]
        else {
            panic!("표가 아니다");
        };
        let step = &value["path"][0];
        let cell = &table.cells[number(step, "cellIndex")];
        (
            cell.row,
            cell.col,
            number(step, "cellParaIndex"),
            number(value, "offset"),
        )
    };
    let all: Vec<Value> = (0..9).map(|index| cell(index).address(0, 2)).collect();
    let all = Value::from(all).to_string();
    let start = core.save_snapshot_native();
    let step = |core: &mut DocumentCore, edit: &dyn Fn(&mut DocumentCore)| {
        core.restore_snapshot_native(start).unwrap();
        let id = core.capture_positions_native(&all).unwrap();
        edit(core);
        check(core, "표");
        resolved(core, id)
    };
    let rows = step(&mut core, &|c| {
        c.insert_table_row_native(0, para, control, 0, true)
            .unwrap();
        c.insert_table_column_native(0, para, control, 1, false)
            .unwrap();
    });
    for (index, got) in rows.iter().enumerate() {
        let (row, col) = (index as u16 / 3, index as u16 % 3);
        let want = (row + u16::from(row > 0), col + u16::from(col > 0), 0, 2);
        assert_eq!(grid(&core, got), want);
        assert_eq!(got["state"], "kept");
    }
    let removed = step(&mut core, &|c| {
        c.delete_table_row_native(0, para, control, 1).unwrap();
    });
    for (index, got) in removed.iter().enumerate() {
        let (row, col) = (index as u16 / 3, index as u16 % 3);
        if row == 1 {
            assert_eq!(got["state"], "removed");
            assert_eq!(
                grid(&core, got),
                (1, col, 0, 0),
                "지운 칸의 자리는 그 행에 온 이웃 칸 처음이다"
            );
        } else {
            assert_eq!(grid(&core, got), (row / 2, col, 0, 2));
        }
    }
    let merged = step(&mut core, &|c| {
        c.merge_table_cells_native(0, para, control, 0, 0, 1, 1)
            .unwrap();
    });
    let first = grid(&core, &merged[0]);
    for index in [0, 1, 3, 4] {
        let got = grid(&core, &merged[index]);
        assert_eq!((got.0, got.1), (0, 0));
        assert_eq!(merged[index]["state"], "kept");
        assert!(index == 0 || got > first);
    }
    let back = step(&mut core, &|c| {
        c.split_table_native(0, para, control, 1).unwrap();
    });
    let hosts: HashSet<usize> = back.iter().map(|got| number(got, "para")).collect();
    assert_eq!(hosts.len(), 2);
    assert!(back.iter().all(|got| got["state"] == "kept"));
}

#[test]
fn emptying_a_paragraph_with_a_note_keeps_its_end() {
    for logical in [true, false] {
        let mut core = body_with(&["앞 글", "뒤"]);
        core.insert_footnote_native(0, 0, 1).unwrap();
        let area = body();
        let id = capture(&mut core, &area, &[(0, 0), (0, 2), (0, 4), (1, 0)]);
        if logical {
            core.delete_range_logical_native(0, 0, 0, 0, 4).unwrap();
        } else {
            core.delete_range_native(0, 0, 0, 0, 3, None).unwrap();
        }
        check(&core, "주석 든 문단 비우기");
        assert_eq!(lines(&core, &area)[0], Vec::<char>::new());
        let got: Vec<_> = resolved(&mut core, id)
            .iter()
            .map(|v| (number(v, "para"), number(v, "offset")))
            .collect();
        assert_eq!(got, [(0, 0), (0, 0), (0, 0), (1, 0)], "{logical}");
    }
}

#[test]
fn a_paragraph_deleted_across_sections_falls_back_to_the_text_left_before_it() {
    let area = body();
    let mut core = body_with(&["a0", "a1xyz", "a2", "b0xyz", "b1"]);
    core.split_section_native(0, 3, 0).unwrap();
    let id = capture(&mut core, &area, &[(1, 1), (1, 4), (2, 1)]);
    core.merge_section_native(1).unwrap();
    core.delete_range_native(0, 1, 2, 3, 2, None).unwrap();
    check(&core, "구역 넘는 지우기");
    let got = resolved(&mut core, id);
    let got: Vec<_> = got.iter().map(place).collect();
    assert_eq!(got, [(1, 1, "kept"), (1, 2, "removed"), (1, 2, "removed")]);
}

#[test]
fn a_range_start_sticks_to_the_character_after_it() {
    type Edit = fn(&mut DocumentCore, &Area);
    // (편집, 앞에 붙는 자리, 뒤에 붙는 자리)
    let cases: [(&str, Edit, usize, usize); 6] = [
        ("바로 앞에 넣기", |c, a| insert(c, a, 0, 2, "XY"), 2, 4),
        ("뒤 글자 지우기", |c, a| erase(c, a, (0, 2), (0, 3)), 2, 2),
        (
            "뒤 글자 바꾸기",
            |c, _| {
                ok(&c.replace_text_native(0, 0, 2, 1, "XY").unwrap());
            },
            2,
            2,
        ),
        (
            "앞뒤를 함께 바꾸기",
            |c, _| {
                ok(&c.replace_text_native(0, 0, 1, 2, "XYZ").unwrap());
            },
            1,
            4,
        ),
        (
            "앞 글자 바꾸기",
            |c, _| {
                ok(&c.replace_text_native(0, 0, 1, 1, "XY").unwrap());
            },
            3,
            3,
        ),
        ("앞에서 넣기", |c, a| insert(c, a, 0, 0, "XY"), 4, 4),
    ];
    let area = body();
    for (name, edit, caret, start) in cases {
        let mut core = body_with(&["가나다라", "마"]);
        let mut request = vec![area.address(0, 2), area.address(0, 2)];
        request[1]["next"] = true.into();
        let id = core
            .capture_positions_native(&Value::from(request).to_string())
            .unwrap();
        edit(&mut core, &area);
        check(&core, name);
        let got: Vec<_> = resolved(&mut core, id)
            .iter()
            .map(|v| (number(v, "para"), number(v, "offset")))
            .collect();
        assert_eq!(got, [(0, caret), (0, start)], "{name}");
    }
    // 문단 처음에서 시작한 범위도 그 앞에 나눈 문단을 넣지 않는다.
    let mut core = body_with(&["가나"]);
    let mut request = area.address(0, 0);
    request["next"] = true.into();
    let id = core
        .capture_positions_native(&json!([request]).to_string())
        .unwrap();
    insert(&mut core, &area, 0, 0, "앞");
    split(&mut core, &area, 0, 1);
    let got = resolved(&mut core, id);
    assert_eq!(place(&got[0]), (1, 0, "kept"));
}

#[test]
fn sections_and_delete_fragments_keep_positions() {
    let area = body();
    let mut core = body_with(&["같은 글", "같은 글", "같은 글", "같은 글"]);
    let snapshot = core.save_snapshot_native();
    let at = every(&core, &area);
    let id = capture(&mut core, &area, &at);
    core.split_section_native(0, 2, 0).unwrap();
    check(&core, "구역 나누기");
    let apart = resolved(&mut core, id);
    for (&(para, offset), got) in at.iter().zip(&apart) {
        assert_eq!(
            (
                number(got, "section"),
                number(got, "para"),
                number(got, "offset")
            ),
            (para / 2, para % 2, offset)
        );
        assert_eq!(got["state"], "kept");
    }
    let request = Value::from(apart).to_string();
    let id = core.capture_positions_native(&request).unwrap();
    core.merge_section_native(1).unwrap();
    check(&core, "구역 합치기");
    let joined: Vec<_> = resolved(&mut core, id)
        .iter()
        .map(|v| (number(v, "para"), number(v, "offset")))
        .collect();
    assert_eq!(joined, at);

    core.restore_snapshot_native(snapshot).unwrap();
    let fragment = core.capture_delete_range_native(0, 1, 2).unwrap();
    let id = capture(&mut core, &area, &at);
    erase(&mut core, &area, (1, 1), (2, 3));
    check(&core, "범위 지우기");
    let erased = resolved(&mut core, id);
    let request = Value::from(erased.clone()).to_string();
    let id = core.capture_positions_native(&request).unwrap();
    core.restore_delete_fragment_native(fragment).unwrap();
    check(&core, "조각 되살리기");
    for ((&at, erased), got) in at.iter().zip(&erased).zip(resolved(&mut core, id)) {
        let want = if erased["state"] == "removed" || at == (2, 3) {
            (1, 1)
        } else {
            at
        };
        assert_eq!(
            (number(&got, "para"), number(&got, "offset")),
            want,
            "{at:?} {erased}"
        );
    }
}

/// 본문에 글자처럼 놓인 수식들의 문서. 글은 `글`과 수식 `count`개와 `글`이다.
fn equations(count: usize) -> DocumentCore {
    let mut core = body_with(&["글글"]);
    for index in 0..count {
        core.insert_equation_native(0, 0, 1 + index, "x", 1000, 0)
            .unwrap();
    }
    core
}

#[test]
fn a_caret_between_inline_objects_and_an_object_target_follow_the_object() {
    let mut core = equations(3);
    let controls = &core.document().sections[0].paragraphs[0].controls;
    let first = controls
        .iter()
        .position(|c| matches!(c, Control::Equation(_)))
        .unwrap();
    let snapshot = core.save_snapshot_native();
    let mut request: Vec<Value> = (0..=5).map(|offset| body().address(0, offset)).collect();
    for index in 0..3 {
        request.push(json!({"section": 0, "para": 0, "path": [], "control": first + index}));
    }
    let request = Value::from(request).to_string();
    let id = core.capture_positions_native(&request).unwrap();
    core.delete_equation_control_native(0, 0, first).unwrap();
    check(&core, "수식 지우기");
    let got = resolved(&mut core, id);
    let offsets: Vec<_> = got[..6]
        .iter()
        .map(|v| (number(v, "offset"), v["state"].as_str().unwrap()))
        .collect();
    assert_eq!(
        offsets,
        [
            (0, "kept"),
            (1, "kept"),
            (1, "kept"),
            (2, "kept"),
            (3, "kept"),
            (4, "kept")
        ]
    );
    assert_eq!(
        (&got[6]["state"], got[6].get("control")),
        (&json!("removed"), None)
    );
    assert_eq!(
        (&got[7]["state"], number(&got[7], "control")),
        (&json!("kept"), first)
    );
    assert_eq!(
        (&got[8]["state"], number(&got[8], "control")),
        (&json!("kept"), first + 1)
    );
    let after: Vec<Value> = got[7..].to_vec();
    let id = core
        .capture_positions_native(&Value::from(after).to_string())
        .unwrap();
    core.restore_snapshot_native(snapshot).unwrap();
    let got = resolved(&mut core, id);
    assert_eq!(
        (number(&got[0], "control"), number(&got[1], "control")),
        (first + 1, first + 2)
    );
}

fn replaced((mut core, area): (DocumentCore, Area), old: &str, new: &str) -> Vec<Vec<Place>> {
    write(&mut core, &area, &[format!("앞{old}뒤")]);
    let start = lines(&core, &area)[0].len() - old.chars().count() - 1;
    let at: Vec<_> = (0..=old.chars().count()).map(|i| (0, start + i)).collect();
    let snapshot = core.save_snapshot_native();
    let mut result = Vec::new();
    let id = capture(&mut core, &area, &at);
    replace_all(&mut core, &area, start, new);
    check(&core, area.name);
    result.push(resolve(&mut core, &area, id));
    let at: Vec<_> = (0..=new.chars().count()).map(|i| (0, start + i)).collect();
    let id = capture(&mut core, &area, &at);
    let redo = core.save_snapshot_native();
    core.restore_snapshot_native(snapshot).unwrap();
    result.push(resolve(&mut core, &area, id));
    let at: Vec<_> = (0..=old.chars().count()).map(|i| (0, start + i)).collect();
    let id = capture(&mut core, &area, &at);
    core.restore_snapshot_native(redo).unwrap();
    result.push(resolve(&mut core, &area, id));
    for places in &mut result {
        for place in places {
            place.0 .1 -= start;
        }
    }
    result
}

/// 글을 한 번에 바꾸는 엔진 편집. 본문·칸 경로·머리말마다 부르는 함수가 다르다.
fn replace_all(core: &mut DocumentCore, area: &Area, start: usize, new: &str) {
    let end = lines(core, area)[0].len() - 1;
    if area.path.is_empty() {
        ok(&core
            .replace_text_native(0, 0, start, end - start, new)
            .unwrap());
    } else if let Kind::HeaderFooter(header, apply_to) = area.kind() {
        ok(&core
            .replace_range_in_header_footer_native(0, header, apply_to, 0, start, 0, end, new)
            .unwrap());
    } else {
        let mut doc = HwpDocument::from(DocumentCore::new_empty());
        std::mem::swap(&mut *doc, core);
        let steps = area.address(0, 0)["path"].to_string();
        let changed = doc.replace_text_in_cell_by_path_js(
            0,
            area.para as u32,
            &steps,
            start as u32,
            (end - start) as u32,
            new,
        );
        assert!(changed.is_ok(), "{}", area.name);
        std::mem::swap(&mut *doc, core);
    }
}

fn offsets(places: &[Place]) -> Vec<(usize, &str)> {
    places
        .iter()
        .map(|((_, offset), state)| (*offset, state.as_str()))
        .collect()
}

#[test]
fn replacing_text_keeps_the_shared_beginning_and_end() {
    for index in 0..areas().len() {
        let run = |old: &str, new: &str| replaced(areas().swap_remove(index), old, new);
        let kept =
            |range: std::ops::RangeInclusive<usize>| range.map(|i| (i, "kept")).collect::<Vec<_>>();
        // `회의는 |월요일에 합니다`: `월`만 바뀐다.
        let [forward, undo, redo] = &run("회의는 월요일에 합니다", "회의는 화요일에 합니다")[..]
        else {
            panic!()
        };
        assert_eq!(offsets(forward), kept(0..=12));
        assert_eq!(offsets(undo), kept(0..=12));
        assert_eq!(forward, redo);
        // 바뀐 낱말 안의 캐럿은 바뀐 곳 처음으로 간다. 바뀐 곳 끝의 캐럿은 새 글 뒤다.
        let [forward, undo, redo] = &run("회의는 월요일에 합니다", "회의는 다음 주에 합니다")[..]
        else {
            panic!()
        };
        let mut want = kept(0..=4);
        want.extend([(4, "removed"), (4, "removed")]);
        want.extend(kept(8..=13));
        assert_eq!(offsets(forward), want);
        let mut want = kept(0..=4);
        want.extend([(4, "removed"); 3]);
        want.extend(kept(7..=12));
        assert_eq!(offsets(undo), want);
        assert_eq!(forward, redo);
        // 겹치는 글이 없으면 안쪽은 모두 바뀐 곳 처음이다.
        let [forward, undo, _] = &run("월요일", "abcd")[..] else {
            panic!()
        };
        assert_eq!(
            offsets(forward),
            [(0, "kept"), (0, "removed"), (0, "removed"), (4, "kept")]
        );
        assert_eq!(
            offsets(undo),
            [
                (0, "kept"),
                (0, "removed"),
                (0, "removed"),
                (0, "removed"),
                (3, "kept")
            ]
        );
        // 되풀이된 글자는 처음부터 세고 끝과 겹쳐 세지 않는다.
        let [forward, undo, _] = &run("하하하", "하하")[..] else {
            panic!()
        };
        assert_eq!(
            offsets(forward),
            [(0, "kept"), (1, "kept"), (2, "kept"), (2, "kept")]
        );
        assert_eq!(offsets(undo), [(0, "kept"), (1, "kept"), (2, "kept")]);
        let [forward, ..] = &run("하하", "하하하하")[..] else {
            panic!()
        };
        assert_eq!(offsets(forward), [(0, "kept"), (1, "kept"), (2, "kept")]);
        // 화면에 한 글자로 보이는 묶음은 가르지 않는다. 앞은 피부색만, 뒤는 첫가끝 종성만 다르다.
        let [forward, ..] = &run("👍🏻나", "👍🏿나")[..] else {
            panic!()
        };
        assert_eq!(
            offsets(forward),
            [(0, "kept"), (0, "removed"), (2, "kept"), (3, "kept")]
        );
        let [forward, ..] = &run("\u{1112}\u{119e}\u{11ab}", "\u{1112}\u{119e}\u{11af}")[..] else {
            panic!()
        };
        assert_eq!(
            offsets(forward),
            [(0, "kept"), (0, "removed"), (0, "removed"), (3, "kept")]
        );
    }
}

/// 본문 첫 문단의 모든 자리가 편집 뒤 간 (글자 자리, 상태).
fn moved(core: &mut DocumentCore, edit: impl FnOnce(&mut DocumentCore)) -> Vec<(usize, String)> {
    let length = lines(core, &body())[0].len();
    let at: Vec<_> = (0..=length).map(|offset| (0, offset)).collect();
    let id = capture(core, &body(), &at);
    edit(core);
    check(core, "제자리 편집");
    resolved(core, id)
        .iter()
        .map(|value| {
            let state = value["state"].as_str().unwrap().to_owned();
            (number(value, "textOffset"), state)
        })
        .collect()
}

fn kept(offsets: impl IntoIterator<Item = usize>) -> Vec<(usize, String)> {
    let offsets = offsets.into_iter();
    offsets.map(|offset| (offset, "kept".to_owned())).collect()
}

#[test]
fn converting_characters_in_place_keeps_every_position() {
    let mut core = body_with(&["전화 010-1234-5678 끝"]);
    let all = || kept(0..=18);
    let range = PrivateInfoRange {
        section: 0,
        para: 0,
        path: Vec::new(),
        offset: 3,
        length: 13,
        display: None,
    };
    let protect = |c: &mut DocumentCore| {
        c.protect_private_info_native(std::slice::from_ref(&range), "secret1", '*')
            .unwrap();
    };
    assert_eq!(moved(&mut core, protect), all(), "개인 정보 가리기");
    let open = |c: &mut DocumentCore| {
        c.unprotect_private_info_native("secret1").unwrap();
    };
    assert_eq!(moved(&mut core, open), all(), "개인 정보 되살리기");
    let mask = |c: &mut DocumentCore| {
        c.mask_text_at_path(0, 0, &[], None, 3, "010", '*').unwrap();
    };
    assert_eq!(moved(&mut core, mask), all(), "글자 가리기");

    let mut core = body_with(&["aガbガ"]);
    let half = |c: &mut DocumentCore| {
        let to = |at| (at, "ガ".to_owned(), "ｶﾞ".to_owned());
        c.convert_letters_at_path(0, 0, &[], None, &[to(1), to(3)])
            .unwrap();
    };
    assert_eq!(
        moved(&mut core, half),
        kept([0, 1, 3, 4, 6]),
        "두 글자로 바꾸기"
    );
    let full = |c: &mut DocumentCore| {
        let to = |at| (at, "ｶﾞ".to_owned(), "ガ".to_owned());
        c.convert_letters_at_path(0, 0, &[], None, &[to(1), to(4)])
            .unwrap();
    };
    assert_eq!(
        moved(&mut core, full),
        kept([0, 1, 2, 2, 3, 4, 4]),
        "한 글자로 바꾸기"
    );
}

#[test]
fn every_engine_replacement_keeps_the_shared_beginning_and_end() {
    // `월`만 바뀌는 바꾸기다. 앞뒤 글과 바꾼 글의 나머지는 모두 제자리다.
    let whole = "앞월요일뒤";
    let same = || kept(0..=5);
    let target = HyperlinkTarget::body(0, 0);
    let mut core = body_with(&[whole]);
    core.insert_hyperlink_native(&target, 1, 4, "https://a.example")
        .unwrap();
    let link = core.hyperlinks_native(&target).unwrap()[0].field_id;
    let relabel = |c: &mut DocumentCore| {
        assert!(c
            .replace_hyperlink_text_native(&target, link, "화요일")
            .unwrap());
    };
    assert_eq!(moved(&mut core, relabel), same(), "하이퍼링크 글");

    let mut core = body_with(&[whole]);
    let snapshot = core.save_snapshot_native();
    let propose = |c: &mut DocumentCore| {
        c.propose_text_change(0, 0, &[], 1, 4, "화요일", "검토자", "2026-12-22T00:00:00Z")
            .unwrap();
    };
    assert_eq!(moved(&mut core, propose), same(), "변경 제안");
    let again = |c: &mut DocumentCore| {
        c.record_text_edit(
            0,
            0,
            &[],
            1,
            4,
            "수요일",
            "검토자",
            "2026-12-22T00:00:00Z",
            true,
        )
        .unwrap();
    };
    assert_eq!(moved(&mut core, again), same(), "제안한 글 고치기");
    let undo = |c: &mut DocumentCore| {
        c.restore_snapshot_native(snapshot).unwrap();
    };
    assert_eq!(moved(&mut core, undo), same(), "변경 제안 되돌리기");
    // 둘 다 거절하면 원문만 남고, 새 글을 받아들이고 지우기를 거절하면 둘 다 보인다. 어느 쪽도 같은 표지가 둘 생기지 않는다.
    for (accept, text) in [(false, whole), (true, "앞월요일화요일뒤")] {
        let mut core = body_with(&[whole]);
        core.save_snapshot_native();
        propose(&mut core);
        for (id, accept) in [(2, accept), (1, false)] {
            core.decide_text_change(id, accept).unwrap();
            check(&core, "변경 검토");
        }
        assert_eq!(lines(&core, &body())[0].iter().collect::<String>(), text);
    }

    // 바꾼 글에 각주가 끼어 있어도 앞뒤 글은 제자리고, 거절하면 되살린 각주도 원래 각주다.
    let mut core = body_with(&[whole]);
    core.insert_footnote_native(0, 0, 3).unwrap();
    let is_note = |c: &Control| matches!(c, Control::Footnote(_));
    let note = |c: &DocumentCore| {
        let controls = &c.document().sections[0].paragraphs[0].controls;
        controls.iter().position(is_note)
    };
    let at = json!([{"section": 0, "para": 0, "control": note(&core).unwrap()}]).to_string();
    let id = core.capture_positions_native(&at).unwrap();
    assert_eq!(moved(&mut core, propose), kept([0, 1, 2, 3, 3, 4]), "각주");
    assert_eq!(note(&core), None);
    for change in [2, 1] {
        core.decide_text_change(change, false).unwrap();
        check(&core, "각주 되살리기");
    }
    let back = resolved(&mut core, id)[0].clone();
    assert_eq!(back["state"], "kept", "{back}");
    assert_eq!(back["control"].as_u64(), note(&core).map(|at| at as u64));

    // 떠 있는 개체가 걸린 글은 개체 앞뒤 슬롯을 지키는 다른 경로로 바꾼다.
    let mut core = body_with(&[whole]);
    core.create_shape_control_native(
        0,
        0,
        2,
        3000,
        3000,
        1000,
        1000,
        false,
        "InFrontOfText",
        "rectangle",
        false,
        false,
        &[],
    )
    .unwrap();
    assert_eq!(core.document().sections[0].paragraphs.len(), 1);
    let over = |c: &mut DocumentCore| {
        ok(&c.replace_text_native(0, 0, 1, 3, "화요일").unwrap());
    };
    assert_eq!(moved(&mut core, over), same(), "떠 있는 개체를 품은 글");

    let mut core = body_with(&["첫 문단", whole]);
    let id = capture(
        &mut core,
        &body(),
        &[(1, 0), (1, 1), (1, 2), (1, 3), (1, 4), (1, 5)],
    );
    core.fill_template_native(&FillTemplateRequest {
        scope: TemplateScope {
            section_index: 0,
            start: 1,
            end: 2,
            limits: Default::default(),
        },
        bindings: vec![TemplateBinding {
            key: "day".into(),
            target: TemplateFillTarget::TextRange {
                path: vec![ParagraphBlockPathStep::Paragraph(0)],
                start: 1,
                end: 4,
            },
        }],
        record: [("day".to_owned(), "화요일".to_owned())].into(),
    })
    .unwrap();
    check(&core, "서식 채우기");
    let got = resolved(&mut core, id);
    let got: Vec<_> = got.iter().map(place).collect();
    assert_eq!(got, (0..=5).map(|at| (1, at, "kept")).collect::<Vec<_>>());
}

#[test]
fn editing_or_converting_an_inline_control_keeps_the_control() {
    let object = |core: &DocumentCore| {
        let controls = &core.document().sections[0].paragraphs[0].controls;
        controls
            .iter()
            .position(|c| {
                matches!(
                    c,
                    Control::Ruby(_)
                        | Control::CharOverlap(_)
                        | Control::Footnote(_)
                        | Control::Endnote(_)
                )
            })
            .unwrap()
    };
    type Change = (
        &'static str,
        fn(&mut DocumentCore),
        fn(&mut DocumentCore, usize),
    );
    let changes: [Change; 4] = [
        (
            "덧말",
            |c| {
                c.insert_ruby_native(0, 0, 1, r#"{"mainText":"漢字","rubyText":"한자"}"#)
                    .unwrap();
            },
            |c, at| {
                c.set_compose_control_native(0, 0, at, r#"{"mainText":"韓字","rubyText":"글자"}"#)
                    .unwrap();
            },
        ),
        (
            "글자 겹침",
            |c| {
                c.insert_char_overlap_native(0, 0, 1, r#"{"text":"1","shape":1}"#)
                    .unwrap();
            },
            |c, at| {
                c.set_compose_control_native(0, 0, at, r#"{"text":"2","shape":3}"#)
                    .unwrap();
            },
        ),
        (
            "각주를 미주로",
            |c| {
                c.insert_footnote_native(0, 0, 1).unwrap();
            },
            |c, _| {
                c.convert_notes_native("toEndnotes").unwrap();
            },
        ),
        (
            "미주를 각주로",
            |c| {
                c.insert_endnote_native(0, 0, 1).unwrap();
            },
            |c, _| {
                c.convert_notes_native("toFootnotes").unwrap();
            },
        ),
    ];
    for (name, make, change) in changes {
        let mut core = body_with(&["글글"]);
        make(&mut core);
        let control = object(&core);
        let request = json!([
            {"section": 0, "para": 0, "path": [], "control": control},
            body().address(0, 1),
            body().address(0, 2),
        ]);
        let id = core.capture_positions_native(&request.to_string()).unwrap();
        change(&mut core, control);
        // 같은 문단에 개체를 하나 더 넣어도 처음 개체를 따라간다.
        core.insert_equation_native(0, 0, 1, "x", 1000, 0).unwrap();
        check(&core, name);
        let got = resolved(&mut core, id);
        assert_eq!(
            (&got[0]["state"], number(&got[0], "control")),
            (&json!("kept"), object(&core)),
            "{name}"
        );
        assert_eq!(got[1]["state"], "kept", "{name}");
        assert_eq!(
            place(&got[2]),
            (0, number(&got[0], "offset") + 1, "kept"),
            "{name}"
        );
    }
}

/// 복사하는 편집 뒤의 검사는 겹친 표지의 종류를 한 줄로 남기고, 겹치지 않은 문서에는 아무것도 남기지 않는다.
#[test]
fn repeated_marks_are_reported_right_after_the_copy() {
    let area = body();
    let mut core = blank();
    write(&mut core, &area, &["가나다".into(), "라마바".into()]);
    assert!(!core.check_repeated_marks_native());
    let id = capture(&mut core, &area, &[(0, 1)]);
    core.discard_positions_native(id);
    assert!(!core.check_repeated_marks_native());
    assert_eq!(core.take_diagnostics(), Vec::<String>::new());
    // 표지를 지우지 않은 사본.
    let copy = core.document().sections[0].paragraphs[1].clone();
    core.document_mut().sections[0].paragraphs.push(copy);
    assert!(core.check_repeated_marks_native());
    assert_eq!(
        core.take_diagnostics(),
        ["position-marks-repeated chars=1 ends=1 objects=0"]
    );
}

#[test]
fn copies_never_share_marks_and_a_deleted_original_is_not_followed_to_its_copy() {
    let area = body();
    /// 복사하고 원본을 지운다. 원본에 있던 자리는 지운 자리로 가야 하고 사본으로 가면 안 된다.
    fn run(
        name: &str,
        mut core: DocumentCore,
        original: Value,
        copy: impl Fn(&mut DocumentCore),
        remove: impl Fn(&mut DocumentCore),
    ) {
        let request = Value::from(vec![original]).to_string();
        let id = core.capture_positions_native(&request).unwrap();
        copy(&mut core);
        check(&core, name);
        let got = resolved(&mut core, id);
        assert_eq!(
            got[0]["state"], "kept",
            "{name}: 원본이 남으면 원본이다 {}",
            got[0]
        );
        let request = Value::from(got).to_string();
        let id = core.capture_positions_native(&request).unwrap();
        remove(&mut core);
        check(&core, name);
        let got = resolved(&mut core, id);
        assert_eq!(
            got[0]["state"], "removed",
            "{name}: 사본을 따라가지 않는다 {}",
            got[0]
        );
        // 원본이 있는 채로 맡기고 복사와 삭제를 한 편집으로 해도 같다.
    }
    fn both(name: &str, mut core: DocumentCore, original: Value, edit: impl Fn(&mut DocumentCore)) {
        let request = Value::from(vec![original]).to_string();
        let id = core.capture_positions_native(&request).unwrap();
        edit(&mut core);
        check(&core, name);
        let got = resolved(&mut core, id);
        assert_eq!(
            got[0]["state"], "removed",
            "{name}: 한 편집에서도 사본을 따라가지 않는다 {}",
            got[0]
        );
    }
    macro_rules! copy_site {
        ($name:expr, $make:expr, $original:expr, $copy:expr, $remove:expr) => {{
            run($name, $make, $original, $copy, $remove);
            both($name, $make, $original, |c: &mut DocumentCore| {
                $copy(c);
                $remove(c);
            });
        }};
    }
    let three = || body_with(&["원본 글", "가운데", "끝"]);
    let copy_first = |c: &mut DocumentCore| {
        c.copy_selection_native(0, 0, 0, 1, 0).unwrap();
        ok(&c.paste_internal_native(0, 2, 1).unwrap());
    };
    let drop_first = |c: &mut DocumentCore| erase(c, &body(), (0, 0), (0, 4));
    copy_site!(
        "본문 붙이기",
        three(),
        area.address(0, 2),
        copy_first,
        drop_first
    );

    let table = || {
        let mut core = body_with(&["원본 글", "가운데", "끝"]);
        let made = ok(&core.create_table_native(0, 2, 1, 2, 2).unwrap());
        let (para, control) = (number(&made, "paraIdx"), number(&made, "controlIdx"));
        let cell = Area {
            name: "칸",
            para,
            path: vec![(control, 0, 0)],
        };
        insert(&mut core, &cell, 0, 0, "칸 글");
        (core, cell)
    };
    let (_, cell) = table();
    let (para, control) = (cell.para, cell.path[0].0);
    copy_site!(
        "칸에 붙이기",
        table().0,
        area.address(0, 2),
        |c: &mut DocumentCore| {
            c.copy_selection_native(0, 0, 0, 1, 0).unwrap();
            ok(&c
                .paste_internal_in_cell_native(0, para, control, 3, 0, 0)
                .unwrap());
        },
        drop_first
    );
    let drop_cell = |c: &mut DocumentCore| {
        c.delete_table_row_native(0, para, control, 0).unwrap();
    };
    copy_site!(
        "셀 블록 붙이기",
        table().0,
        cell.address(0, 2),
        |c: &mut DocumentCore| {
            c.copy_table_cells_native(0, para, control, 0, 0, 0, 0)
                .unwrap();
            c.paste_table_cells_native(0, para, control, 1, 1, "overwrite")
                .unwrap();
        },
        drop_cell
    );
    copy_site!(
        "행·열 바꿔 붙이기",
        table().0,
        cell.address(0, 2),
        |c: &mut DocumentCore| {
            c.copy_table_cells_transposed_native(0, para, control, 0, 0, 0, 0)
                .unwrap();
            c.paste_table_cells_transposed_native(0, para, control, 1, 1)
                .unwrap();
        },
        drop_cell
    );
    let object = json!({"section": 0, "para": para, "path": [], "control": control});
    let drop_table = |c: &mut DocumentCore| {
        c.delete_table_control_native(0, para, control).unwrap();
    };
    for original in [object, cell.address(0, 2)] {
        copy_site!(
            "표째 붙이기",
            table().0,
            original.clone(),
            |c: &mut DocumentCore| {
                c.copy_control_native(0, para, &[], control).unwrap();
                let last = c.document().sections[0].paragraphs.len() - 1;
                ok(&c.paste_control_native(0, last, 0).unwrap());
            },
            drop_table
        );
    }
    copy_site!(
        "다른 문서 붙이기",
        three(),
        area.address(0, 2),
        |c: &mut DocumentCore| {
            // 같은 문서를 외부 문서로 받으면 표지까지 같은 문단이 들어온다.
            let foreign = c.document().clone();
            c.paste_foreign_document_native(0, 2, 1, foreign).unwrap();
        },
        drop_first
    );
    copy_site!(
        "구역 되풀이",
        three(),
        area.address(0, 2),
        |c: &mut DocumentCore| {
            c.repeat_sections_native(2, None).unwrap();
        },
        drop_first
    );
    copy_site!(
        "문단 묶음 되풀이",
        three(),
        area.address(1, 2),
        |c: &mut DocumentCore| {
            c.repeat_paragraph_block_native(&rhwp::document_core::RepeatParagraphBlockRequest {
                section_index: 0,
                source_start: 1,
                source_end: 2,
                insert_before: 3,
                count: 1,
                limits: Default::default(),
            })
            .unwrap_or_else(|error| panic!("{error}"));
        },
        |c: &mut DocumentCore| erase(c, &body(), (1, 0), (1, 3))
    );
    let master = || {
        let mut core = three();
        core.create_master_page_native(0, r#"{"applyTo":0}"#)
            .unwrap();
        let area = Area {
            name: "바탕쪽",
            para: MASTER_PAGE_ROOT_PARA,
            path: vec![(0, 0, 0)],
        };
        insert(&mut core, &area, 0, 0, "바탕쪽 글");
        core
    };
    let area = Area {
        name: "바탕쪽",
        para: MASTER_PAGE_ROOT_PARA,
        path: vec![(0, 0, 0)],
    };
    copy_site!(
        "구역 나누기의 바탕쪽",
        master(),
        area.address(0, 2),
        |c: &mut DocumentCore| {
            c.split_section_native(0, 1, 0).unwrap();
        },
        |c: &mut DocumentCore| {
            c.delete_master_page_native(0, 16).unwrap();
        }
    );
    copy_site!(
        "구역 되풀이의 바탕쪽",
        master(),
        area.address(0, 2),
        |c: &mut DocumentCore| {
            c.repeat_sections_native(2, None).unwrap();
        },
        |c: &mut DocumentCore| {
            c.delete_master_page_native(0, 16).unwrap();
        }
    );
}

#[test]
fn a_table_put_in_an_empty_paragraph_keeps_that_paragraph() {
    // 구역·단 정의만 든 문서 첫 문단은 정의를 남기고 갈아 끼운다.
    let mut core = blank();
    let id = capture(&mut core, &body(), &[(0, 0)]);
    core.create_table_native(0, 0, 0, 1, 1).unwrap();
    check(&core, "문서 첫 문단에 표");
    assert_eq!(place(&resolved(&mut core, id)[0]), (0, 0, "kept"));
    let mut core = body_with(&["앞", "", "뒤"]);
    let id = capture(&mut core, &body(), &[(1, 0), (2, 0)]);
    core.create_table_native(0, 1, 0, 1, 1).unwrap();
    check(&core, "빈 문단에 표");
    let got = resolved(&mut core, id);
    assert_eq!(place(&got[0]), (1, 0, "kept"));
    assert_eq!(got[1]["state"], "kept");
    let mut core = body_with(&["앞", "", "뒤"]);
    core.create_table_native(0, 0, 1, 1, 1).unwrap();
    let paragraphs = &core.document().sections[0].paragraphs;
    let at = paragraphs
        .iter()
        .position(|p| p.controls.iter().any(|c| matches!(c, Control::Table(_))))
        .unwrap();
    let table = paragraphs[at]
        .controls
        .iter()
        .position(|c| matches!(c, Control::Table(_)))
        .unwrap();
    let empty = paragraphs.len() - 2;
    core.copy_control_native(0, at, &[], table).unwrap();
    let id = capture(&mut core, &body(), &[(empty, 0)]);
    ok(&core.paste_control_native(0, empty, 0).unwrap());
    check(&core, "빈 문단에 표 붙이기");
    assert_eq!(place(&resolved(&mut core, id)[0]), (empty, 0, "kept"));
}

/// 빈 줄에 붙인 HTML이 그 줄을 갈아 끼워도 그 줄의 자리는 붙인 내용에 남는다.
#[test]
fn html_pasted_on_a_blank_line_keeps_that_line() {
    let table = "<table><tr><td>칸</td></tr></table>";
    for (html, last) in [
        (table.to_owned(), 1),
        (format!("<p>글</p>{table}"), 2),
        (format!("{table}<p>글</p>"), 2),
    ] {
        let mut core = body_with(&["앞", "", "뒤"]);
        let id = capture(&mut core, &body(), &[(0, 1), (1, 0), (2, 0)]);
        ok(&core.paste_html_native(0, 1, 0, &html).unwrap());
        check(&core, &html);
        let got = resolved(&mut core, id);
        let got: Vec<_> = got.iter().map(place).collect();
        assert_eq!(got[0], (0, 1, "kept"), "{html}");
        assert_eq!((got[1].0, got[1].2), (1, "kept"), "{html} {got:?}");
        assert_eq!(got[2], (last + 1, 0, "kept"), "{html}");
    }
}

/// 표를 넣을 수 있는 모든 영역의 빈 줄. 표 줄이 그 줄을 대신하므로 그 줄의 자리도 표 줄이 잇는다.
#[test]
fn a_table_put_on_a_blank_line_inside_another_area_keeps_that_line() {
    let text = ["앞", "", "뒤"].map(String::from);
    let mut made = Vec::new();
    for (mut core, area) in areas() {
        if area.path.is_empty() {
            continue;
        }
        write(&mut core, &area, &text);
        let id = capture(&mut core, &area, &[(0, 1), (1, 0), (2, 0)]);
        let path = area.at(1);
        let table = core
            .create_table_in_cell_by_path_native(0, area.para, &path, 0, 1, 1, None, None, true);
        // 표를 받지 않는 영역도 있다.
        if table.is_err() {
            continue;
        }
        check(&core, area.name);
        let at = lines(&core, &area);
        let got = resolve(&mut core, &area, id);
        let kept = |para, offset| ((para, offset), "kept".to_owned());
        assert_eq!(got[..2], [kept(0, 1), kept(1, 0)], "{} {at:?}", area.name);
        made.push(area.name);
    }
    assert!(made.contains(&"표 칸"), "{made:?}");
}

#[test]
fn marks_never_reach_saved_bytes_debug_text_or_serialization() {
    for (mut core, area) in areas() {
        write(&mut core, &area, &distinct());
        let look = |core: &DocumentCore| {
            (
                core.export_hwp_native().unwrap(),
                core.export_hwpx_native().unwrap(),
                format!("{:?}", core.document()),
                serde_json::to_string(&core.document().sections[0].paragraphs).unwrap(),
            )
        };
        let before = look(&core);
        let id = capture(&mut core, &area, &[(0, 0)]);
        assert!(
            before == look(&core),
            "{}: 표지를 받은 뒤 문서가 달라 보인다",
            area.name
        );
        core.discard_positions_native(id);
        assert!(core.resolve_positions_native(id).is_err());
    }
}

#[test]
fn unreadable_positions_are_lost_and_bad_requests_are_refused() {
    let mut core = body_with(&["글"]);
    assert!(core.capture_positions_native("{}").is_err());
    assert!(core.capture_positions_native(r#"[{"para":0}]"#).is_err());
    assert!(core.resolve_positions_native(999).is_err());
    let request = json!([
        null,
        {"section": 0, "para": 7, "path": [], "offset": 1},
        {"section": 3, "para": 0, "path": [], "offset": 0},
        {"section": 0, "para": 0, "path": [{"controlIndex": 9, "cellIndex": 0, "cellParaIndex": 0}], "offset": 0},
        {"section": 0, "para": 0, "path": [], "control": 99},
        {"section": 0, "para": 0, "path": [], "offset": 99}
    ]);
    let id = core.capture_positions_native(&request.to_string()).unwrap();
    let got = resolved(&mut core, id);
    assert_eq!(got[0], Value::Null);
    for lost in &got[1..5] {
        assert_eq!(place(lost), (0, 0, "lost"));
    }
    assert_eq!(
        place(&got[5]),
        (0, 1, "kept"),
        "문단 끝을 넘는 자리는 문단 끝이다"
    );
}
