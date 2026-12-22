//! 관계형 — 오리기 = 복사 + 지우기. 같은 논리 범위를 지우면 범위 안 개체가 빠지고, 복사해 지운 뒤 그
//! 자리에 다시 붙이면 처음 문단들로 돌아온다. 본문, 표 칸, 중첩 표 칸, 칸 안 글상자가 같은 규칙이고
//! HWP·HWPX로 저장해 다시 열어도 같다.
//! - 영역(구역·칸·글상자)의 마지막 문단이 떠 있는 개체만 들었으면 그 0이 영역 끝이라 거기서 끝나는 범위
//!   (모두 선택 포함)가 개체를 담는다.
//! - 문단 논리 끝에서 나누거나(Enter) 여러 문단을 붙이면 그 자리의 떠 있는 개체는 앞 문단에 남는다.
//! - 글 없이 맞붙은 글자처럼 취급한 개체 사이에서 시작한 범위는 뒤 개체만 지우고 담는다.
//! - 같은 글자 자리에서 수식 뒤에 놓인 떠 있는 그림은 그 수식 뒤에서 시작한 범위에 든다.
//! - 떠 있는 개체를 남기는 지우기(글을 표로 바꾸기)는 범위 안 떠 있는 개체를 위치 속성 그대로 범위
//!   시작에 남긴다.
//! - 범위 안에 통째로 든 누름틀·책갈피·숨은 설명은 지우기가 걷고 복사가 담는다. 범위 끝에 걸친 것은
//!   어느 쪽도 하지 않아 문서에 남고, 누름틀은 지운 글만큼 줄어든다. 범위 끝 글자 자리의 표지는
//!   문단을 나눌 때처럼 범위 밖이고, 시작 글자 자리의 표지는 범위 안이다. 다만 범위 시작이나 끝에 닿은 빈
//!   누름틀은 밖이고, 블록 글만 정확히 지운 블록 책갈피는 빈 블록으로 남는다(앱 `#dropCrossedBlocks`와 같다).
//! - 문단 처음에서 Enter로 나누면 그 자리의 숨은 설명·책갈피도 글을 따라 새 문단으로 간다.
//!
//! 시각 측정: 해당 없음 — 문단의 글과 개체 차례만 견준다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::queries::BookmarkPlace;
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use serde_json::Value;

type Step = (usize, usize, usize);
type Range = (usize, usize, usize, usize);

const PNG: &[u8] = include_bytes!("../../assets/logo/logo-16.png");

#[derive(Clone, Copy, Debug, PartialEq)]
enum Area {
    Body,
    Cell,
    Nested,
    TextBox,
}

const AREAS: [Area; 4] = [Area::Body, Area::Cell, Area::Nested, Area::TextBox];

#[derive(Clone, Copy, Debug)]
enum Mark {
    /// 누름틀과 그 값.
    Field(&'static str),
    Bookmark,
    HiddenComment,
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Table,
    Picture,
    TextBox,
    Equation,
}

fn ok(text: &str) -> Value {
    let value: Value = serde_json::from_str(text).unwrap();
    assert_eq!(value["ok"], true, "{value}");
    value
}

fn number(value: &Value, key: &str) -> usize {
    value[key].as_u64().unwrap() as usize
}

fn token(control: &Control) -> &'static str {
    let floating = |treat_as_char: bool, inline, float| if treat_as_char { inline } else { float };
    match control {
        Control::SectionDef(_) | Control::ColumnDef(_) => "",
        Control::Table(t) => floating(t.common.treat_as_char, "[표]", "[표~]"),
        Control::Picture(p) => floating(p.common.treat_as_char, "[그림]", "[그림~]"),
        Control::Shape(s) => floating(s.common().treat_as_char, "[도형]", "[도형~]"),
        Control::Equation(e) => floating(e.common.treat_as_char, "[수식]", "[수식~]"),
        Control::Field(_) => "{",
        Control::Bookmark(_) => "[책갈피]",
        Control::HiddenComment(_) => "[숨은설명]",
        _ => "[기타]",
    }
}

/// 문단마다 글 사이에 개체를 놓인 글자 자리와 저장 차례대로 끼워 읽는다. 글이 없는 문단의 개체는
/// 모두 0 자리다. 필드는 `{`·`}`로 감싼다(다른 문단에서 끝나는 필드는 `{`만, 끝만 든 문단은 `}`만).
fn snapshot(paragraphs: &[Paragraph]) -> Vec<String> {
    paragraphs
        .iter()
        .map(|para| {
            let chars: Vec<char> = para.text.chars().collect();
            let positions = para.control_text_positions();
            let mut out = String::new();
            for at in 0..=chars.len() {
                for end in &para.orphan_field_ends {
                    if end.char_idx == at {
                        out.push('}');
                    }
                }
                for range in &para.field_ranges {
                    if range.start_char_idx < at && range.end_char_idx == at {
                        out.push('}');
                    }
                }
                for (index, (control, &position)) in
                    para.controls.iter().zip(&positions).enumerate()
                {
                    if position.min(chars.len()) == at {
                        out.push_str(token(control));
                        if para.field_ranges.iter().any(|range| {
                            range.control_idx == index && range.end_char_idx == range.start_char_idx
                        }) {
                            out.push('}');
                        }
                    }
                }
                out.extend(chars.get(at));
            }
            out
        })
        .collect()
}

fn strings(rows: &[&str]) -> Vec<String> {
    rows.iter().map(|row| (*row).to_owned()).collect()
}

/// 한 영역의 문단 목록을 고치는 문서. 본문은 구역 문단, 그 밖은 `path` 끝 문단 목록이다.
struct Doc {
    core: DocumentCore,
    area: Area,
    parent: usize,
    path: Vec<Step>,
}

impl Doc {
    fn new(area: Area) -> Self {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        if area == Area::Body {
            return Self {
                core,
                area,
                parent: 0,
                path: Vec::new(),
            };
        }
        // 본문 "앞" 다음 문단에 1×1 표. 중첩은 그 칸에 글자처럼 취급한 1×1 표, 글상자는 칸에 떠 있는 글상자.
        core.insert_text_native(0, 0, 0, "앞").unwrap();
        core.split_paragraph_native(0, 0, 1, None).unwrap();
        let table = ok(&core.create_table_native(0, 1, 0, 1, 1).unwrap());
        let parent = number(&table, "paraIdx");
        let mut path = vec![(number(&table, "controlIdx"), 0, 0)];
        match area {
            Area::Nested => {
                let inner = ok(&core
                    .create_table_in_cell_by_path_native(
                        0, parent, &path, 0, 1, 1, None, None, true,
                    )
                    .unwrap());
                path[0].2 = number(&inner, "cellParaIdx");
                path.push((number(&inner, "controlIdx"), 0, 0));
            }
            Area::TextBox => {
                let shape = ok(&core
                    .create_shape_control_by_path_native(
                        0,
                        parent,
                        &path,
                        0,
                        (14000, 8000),
                        (0, 0),
                        false,
                        "Square",
                        "textbox",
                        (false, false),
                        &[],
                        None,
                    )
                    .unwrap());
                path[0].2 = number(&shape, "cellParaIdx");
                path.push((number(&shape, "controlIdx"), 0, 0));
            }
            _ => {}
        }
        Self {
            core,
            area,
            parent,
            path,
        }
    }

    fn at(&self, para: usize) -> Vec<Step> {
        let mut path = self.path.clone();
        path.last_mut().unwrap().2 = para;
        path
    }

    fn paragraphs(&self) -> &[Paragraph] {
        let section = &self.core.document().sections[0];
        if self.area == Area::Body {
            return &section.paragraphs;
        }
        let mut paragraphs = std::slice::from_ref(&section.paragraphs[self.parent]);
        let mut index = 0;
        for &(control, cell, para) in &self.path {
            paragraphs = match &paragraphs[index].controls[control] {
                Control::Table(table) => table.cells[cell].paragraphs.as_slice(),
                Control::Shape(shape) => shape
                    .drawing()
                    .and_then(|drawing| drawing.text_box.as_ref())
                    .expect("글상자")
                    .paragraphs
                    .as_slice(),
                _ => panic!("표나 글상자 경로여야 한다"),
            };
            index = para;
        }
        paragraphs
    }

    fn snapshot(&self) -> Vec<String> {
        snapshot(self.paragraphs())
    }

    /// Enter.
    fn split(&mut self, para: usize, offset: usize) {
        if self.area == Area::Body {
            ok(&self
                .core
                .split_paragraph_native(0, para, offset, None)
                .unwrap());
        } else {
            let path = self.at(para);
            ok(&self
                .core
                .split_paragraph_in_cell_by_path(0, self.parent, &path, offset, None)
                .unwrap());
        }
    }

    fn type_text(&mut self, para: usize, offset: usize, text: &str) {
        if self.area == Area::Body {
            ok(&self.core.insert_text_native(0, para, offset, text).unwrap());
        } else {
            let path = self.at(para);
            ok(&self
                .core
                .insert_text_in_cell_by_path(0, self.parent, &path, offset, text)
                .unwrap());
        }
    }

    /// `para`를 앞 문단에 합친다.
    fn merge(&mut self, para: usize) {
        if self.area == Area::Body {
            ok(&self.core.merge_paragraph_native(0, para).unwrap());
        } else {
            let path = self.at(para);
            ok(&self
                .core
                .merge_paragraph_in_cell_by_path(0, self.parent, &path)
                .unwrap());
        }
    }

    fn object(&mut self, para: usize, offset: usize, kind: Kind) {
        let before = self.paragraphs().len();
        let path = self.at_or_body(para);
        let parent = self.parent;
        let core = &mut self.core;
        let body = path.is_empty();
        let result = match (kind, body) {
            (Kind::Table, true) => core.create_table_native(0, para, offset, 1, 1),
            (Kind::Table, false) => core.create_table_in_cell_by_path_native(
                0, parent, &path, offset, 1, 1, None, None, false,
            ),
            (Kind::Picture, true) => core.insert_picture_native(
                0,
                para,
                offset,
                &[],
                PNG,
                1200,
                1400,
                16,
                16,
                "png",
                "",
                None,
                None,
            ),
            (Kind::Picture, false) => core.insert_picture_in_cell_native(
                0,
                parent,
                offset,
                &path,
                PNG,
                1200,
                1400,
                16,
                16,
                "png",
                "칸 그림",
                None,
                None,
            ),
            (Kind::TextBox, true) => core.create_shape_control_native(
                0,
                para,
                offset,
                3000,
                3000,
                5000,
                5000,
                false,
                "Square",
                "textbox",
                false,
                false,
                &[],
            ),
            (Kind::TextBox, false) => core.create_shape_control_by_path_native(
                0,
                parent,
                &path,
                offset,
                (4252, 2126),
                (0, 0),
                false,
                "Square",
                "textbox",
                (false, false),
                &[],
                None,
            ),
            (Kind::Equation, true) => core.insert_equation_native(0, para, offset, "x", 1000, 0),
            (Kind::Equation, false) => {
                core.insert_equation_by_path_native(0, parent, &path, offset, "x", 1000, 0)
            }
        };
        ok(&result.unwrap());
        // 표 만들기가 표 문단 뒤에 덧붙인 빈 문단은 표 문단에 합친다.
        if self.paragraphs().len() > before {
            self.merge(para + 1);
        }
    }

    /// 글자 자리 `offset`에 빈 누름틀(`value`가 있으면 그 값을 채운다), 책갈피나 숨은 설명을 둔다.
    fn mark(&mut self, para: usize, offset: usize, mark: Mark) {
        let path = self.at_or_body(para);
        let host = if path.is_empty() { para } else { self.parent };
        let place = self.place(para);
        let core = &mut self.core;
        match mark {
            Mark::Field(value) => {
                let field = ok(&if path.is_empty() {
                    core.insert_click_here_field_at(0, para, offset, "안내", "", "", true)
                } else {
                    core.insert_click_here_field_at_by_path(
                        0, host, &path, offset, "안내", "", "", true,
                    )
                }
                .unwrap());
                if !value.is_empty() {
                    ok(&core
                        .set_field_value_by_id(field["fieldId"].as_u64().unwrap() as u32, value)
                        .unwrap());
                }
                core.clear_active_field();
            }
            Mark::Bookmark => {
                ok(&core.add_bookmark_at_native(&place, offset, "표지").unwrap());
            }
            Mark::HiddenComment => {
                ok(&core
                    .insert_hidden_comment_native(0, host, &path, offset)
                    .unwrap());
            }
        }
    }

    fn place(&self, para: usize) -> BookmarkPlace {
        let cell_path = self.at_or_body(para);
        BookmarkPlace {
            section: 0,
            para: if cell_path.is_empty() {
                para
            } else {
                self.parent
            },
            cell_path,
            header_footer: None,
        }
    }

    fn at_or_body(&self, para: usize) -> Vec<Step> {
        if self.area == Area::Body {
            Vec::new()
        } else {
            self.at(para)
        }
    }

    fn delete(&mut self, (sp, so, ep, eo): Range) {
        if self.area == Area::Body {
            ok(&self
                .core
                .delete_range_logical_native(0, sp, so, ep, eo)
                .unwrap());
        } else {
            let path = self.path.clone();
            ok(&self
                .core
                .delete_range_in_cell_logical_by_path(0, self.parent, &path, sp, so, ep, eo)
                .unwrap());
        }
    }

    /// 범위 안 떠 있는 개체를 남기는 지우기.
    fn delete_keeping_floats(&mut self, (sp, so, ep, eo): Range) {
        if self.area == Area::Body {
            ok(&self
                .core
                .delete_range_logical_keeping_floats_native(0, sp, so, ep, eo)
                .unwrap());
        } else {
            let path = self.path.clone();
            ok(&self
                .core
                .delete_range_in_cell_logical_keeping_floats_by_path(
                    0,
                    self.parent,
                    &path,
                    sp,
                    so,
                    ep,
                    eo,
                )
                .unwrap());
        }
    }

    /// 글을 표로 바꿀 때의 복사(`copySelectionForTable`).
    fn copy_for_table(&mut self, (sp, so, ep, eo): Range) {
        let place = self.place(sp);
        ok(&self
            .core
            .copy_selection_for_table_native(&place, so, ep, eo)
            .unwrap());
    }

    fn copy(&mut self, (sp, so, ep, eo): Range) {
        if self.area == Area::Body {
            ok(&self
                .core
                .copy_selection_logical_native(0, sp, so, ep, eo)
                .unwrap());
        } else {
            let path = self.path.clone();
            ok(&self
                .core
                .copy_selection_in_cell_by_path_logical_native(
                    0,
                    self.parent,
                    &path,
                    sp,
                    so,
                    ep,
                    eo,
                )
                .unwrap());
        }
    }

    fn paste(&mut self, para: usize, logical: usize) {
        if self.area == Area::Body {
            ok(&self
                .core
                .paste_internal_logical_native(0, para, logical)
                .unwrap());
        } else {
            let path = self.at(para);
            ok(&self
                .core
                .paste_internal_in_cell_by_path_logical_native(0, self.parent, &path, logical)
                .unwrap());
        }
    }

    /// 지금과 HWP·HWPX로 저장해 다시 연 영역 문단이 `expected`인가.
    fn assert_saved(&self, expected: &[String], label: &str) {
        assert_eq!(&self.snapshot(), expected, "{label}");
        for (format, bytes) in [
            ("HWP", self.core.export_hwp_native().unwrap()),
            ("HWPX", self.core.export_hwpx_native().unwrap()),
        ] {
            let reopened = Self {
                core: DocumentCore::from_bytes(&bytes).unwrap(),
                area: self.area,
                parent: self.parent,
                path: self.path.clone(),
            };
            assert_eq!(
                &reopened.snapshot(),
                expected,
                "{label}: {format} 다시 열기"
            );
        }
    }
}

/// 영역 문단을 `texts`대로 만들고 (문단, 글자 자리, 종류)마다 개체를 넣은 뒤 `expected`인지 본다.
fn build(area: Area, texts: &[&str], objects: &[(usize, usize, Kind)], expected: &[&str]) -> Doc {
    let mut doc = Doc::new(area);
    for (index, text) in texts.iter().enumerate() {
        if index > 0 {
            doc.split(index - 1, texts[index - 1].chars().count());
        }
        if !text.is_empty() {
            doc.type_text(index, 0, text);
        }
    }
    for &(para, offset, kind) in objects {
        doc.object(para, offset, kind);
    }
    assert_eq!(doc.snapshot(), strings(expected), "{area:?} 준비");
    doc
}

/// 범위를 지운 뒤가 `deleted`이고, 같은 범위를 복사해 지운 다음 시작 자리에 붙이면 처음으로 돌아온다.
fn assert_cut(make: &dyn Fn() -> Doc, range: Range, deleted: &[&str], label: &str) {
    let original = make().snapshot();
    let mut doc = make();
    doc.delete(range);
    doc.assert_saved(&strings(deleted), &format!("{label} 지우기"));
    let mut doc = make();
    doc.copy(range);
    doc.delete(range);
    doc.paste(range.0, range.1);
    doc.assert_saved(&original, &format!("{label} 오려 제자리에 붙이기"));
}

/// 영역의 마지막 문단이 떠 있는 표·그림·글상자만 들었으면 그 0이 영역 끝이다. 모두 선택이나 거기까지
/// 고른 범위는 개체까지 지우고 담는다. 마지막이 아닌 그런 문단의 0은 여전히 개체 앞이다
/// (`range_from_paragraph_end_keeps_trailing_objects`, `cell_logical_range_delete`).
#[test]
fn a_range_to_the_area_end_takes_the_last_paragraph_objects() {
    for area in [Area::Body, Area::Cell, Area::Nested] {
        for kind in [Kind::Table, Kind::Picture, Kind::TextBox] {
            let t = match kind {
                Kind::Table => "[표~]",
                Kind::Picture => "[그림~]",
                _ => "[도형~]",
            };
            let make = || build(area, &["가", "나", ""], &[(2, 0, kind)], &["가", "나", t]);
            let cases: [(&str, Range, &[&str]); 3] = [
                ("모두 선택", (0, 0, 2, 0), &[""]),
                ("나 끝에서 영역 끝까지", (1, 1, 2, 0), &["가", "나"]),
                ("가 끝에서 영역 끝까지", (0, 1, 2, 0), &["가"]),
            ];
            for (case, range, deleted) in cases {
                assert_cut(&make, range, deleted, &format!("{area:?} {kind:?} {case}"));
            }
        }
    }
}

/// 문단 논리 끝은 그 문단 끝 개체 뒤다. 거기서 Enter로 나누면 떠 있는 개체가 앞 문단에 남고, 거기서
/// 시작한 범위를 오려 그 자리에 붙여도 개체가 원래 문단에 돌아간다(붙이기의 문단 나누기도 같다).
#[test]
fn enter_and_paste_at_a_paragraph_end_keep_its_floats() {
    for area in AREAS {
        let kinds: &[Kind] = if area == Area::TextBox {
            &[Kind::Picture]
        } else {
            &[Kind::Picture, Kind::TextBox]
        };
        for &kind in kinds {
            let t = match kind {
                Kind::Picture => "[그림~]",
                _ => "[도형~]",
            };
            let label = format!("{area:?} {kind:?}");
            let one = format!("abc{t}");
            let one = one.as_str();
            let mut doc = build(area, &["abc"], &[(0, 3, kind)], &[one]);
            doc.split(0, 3);
            doc.assert_saved(&strings(&[one, ""]), &format!("{label} 논리 끝 Enter"));

            let make = || build(area, &["abc", "def"], &[(0, 3, kind)], &[one, "def"]);
            let joined = format!("abc{t}def");
            assert_cut(
                &make,
                (0, 3, 1, 0),
                &[joined.as_str()],
                &format!("{label} 문단 나누기만"),
            );
            assert_cut(
                &make,
                (0, 3, 1, 3),
                &[one],
                &format!("{label} 다음 문단까지"),
            );
        }
    }
}

/// 글이 없는 문단의 맞붙은 수식 둘 사이에서 시작한 범위는 뒤 수식만 지우고 담는다. 수식들의 원시 자리
/// 0, 1은 글 길이 0으로 묶여 같은 자리의 차례로 가린다.
#[test]
fn a_range_between_adjacent_inline_objects_in_a_textless_paragraph_takes_the_second() {
    for area in AREAS {
        let make = || {
            build(
                area,
                &["가", "", "나"],
                &[(1, 0, Kind::Equation), (1, 0, Kind::Equation)],
                &["가", "[수식][수식]", "나"],
            )
        };
        let cases: [(&str, Range, &[&str]); 4] = [
            ("둘째 수식", (1, 1, 1, 2), &["가", "[수식]", "나"]),
            ("둘째 수식과 문단 나누기", (1, 1, 2, 0), &["가", "[수식]나"]),
            ("둘째 수식부터 나 끝까지", (1, 1, 2, 1), &["가", "[수식]"]),
            ("가 끝에서 첫 수식까지", (0, 1, 1, 1), &["가[수식]", "나"]),
        ];
        for (case, range, deleted) in cases {
            assert_cut(&make, range, deleted, &format!("{area:?} {case}"));
        }
    }
}

/// `다[수식][떠 있는 그림]라`에서 그림은 같은 글자 자리의 수식 뒤에 놓인다. 수식 뒤에서 시작한 범위는
/// 지우기처럼 복사도 그림을 담는다.
#[test]
fn a_float_after_an_inline_object_at_the_range_start_moves_with_the_cut() {
    for area in AREAS {
        let make = || {
            build(
                area,
                &["다라"],
                &[(0, 1, Kind::Equation), (0, 1, Kind::Picture)],
                &["다[수식][그림~]라"],
            )
        };
        assert_cut(&make, (0, 2, 0, 3), &["다[수식]"], &format!("{area:?} 라"));
    }
}

/// 범위를 지운 뒤가 `deleted`이고, 같은 범위를 복사해 빈 끝 문단에 붙이면 `copied`다. 범위에 걸친 필드는
/// 지우기가 남기고 복사가 담지 않는다.
fn assert_straddle(
    make: &dyn Fn() -> Doc,
    range: Range,
    deleted: &[&str],
    copied: &str,
    label: &str,
) {
    let mut doc = make();
    doc.delete(range);
    doc.assert_saved(&strings(deleted), &format!("{label} 지우기"));
    let mut doc = make();
    let mut expected = doc.snapshot();
    let last = expected.len() - 1;
    doc.copy(range);
    doc.paste(last, 0);
    expected[last] = copied.to_owned();
    doc.assert_saved(&expected, &format!("{label} 복사해 끝 문단에 붙이기"));
}

/// 범위 안에 통째로 든 누름틀·책갈피·숨은 설명은 지우기가 걷고 복사가 담아, 오려 제자리에 붙이면 처음과
/// 같다(겹치지 않는다). 시작 글자 자리의 표지는 범위 안이다.
#[test]
fn whole_fields_bookmarks_and_hidden_comments_move_with_the_cut() {
    for area in [Area::Body, Area::Cell, Area::Nested] {
        let cases: [(&str, Mark, usize, &str, Range, &[&str]); 4] = [
            (
                "값 든 누름틀",
                Mark::Field("XY"),
                1,
                "a{XY}b",
                (0, 0, 0, 4),
                &[""],
            ),
            (
                "책갈피 안",
                Mark::Bookmark,
                1,
                "a[책갈피]b",
                (0, 0, 0, 2),
                &[""],
            ),
            (
                "숨은 설명 시작",
                Mark::HiddenComment,
                1,
                "c[숨은설명]d",
                (0, 1, 0, 2),
                &["c"],
            ),
            (
                "숨은 설명 문단 끝",
                Mark::HiddenComment,
                2,
                "cd[숨은설명]",
                (0, 1, 0, 2),
                &["c"],
            ),
        ];
        for (case, mark, offset, built, range, deleted) in cases {
            let text = if built.starts_with('c') { "cd" } else { "ab" };
            let make = || {
                let mut doc = build(area, &[text], &[], &[text]);
                doc.mark(0, offset, mark);
                assert_eq!(doc.snapshot(), [built], "{area:?} {case} 준비");
                doc
            };
            assert_cut(&make, range, deleted, &format!("{area:?} {case}"));
        }
        // 두 문단 범위의 첫 문단 끝 표지와 통째로 고른 문단의 숨은 설명도 함께 옮긴다.
        let make = || {
            let mut doc = build(area, &["abc", "def"], &[], &["abc", "def"]);
            doc.mark(0, 3, Mark::Bookmark);
            doc
        };
        assert_cut(
            &make,
            (0, 0, 0, 3),
            &["", "def"],
            &format!("{area:?} 문단 끝 책갈피"),
        );
        let make = || {
            let mut doc = build(area, &["가", "", "나"], &[], &["가", "", "나"]);
            doc.mark(1, 0, Mark::HiddenComment);
            doc
        };
        assert_cut(
            &make,
            (1, 0, 2, 0),
            &["가", "나"],
            &format!("{area:?} 숨은 설명 문단"),
        );
    }
}

/// 범위 시작이나 끝에 걸친 누름틀과 범위 밖으로 이어지는 블록 책갈피는 지우기가 남기고(누름틀은 지운
/// 글만큼 줄어든다) 복사가 담지 않는다. 범위 시작 자리에 닿은 빈 누름틀도 밖이라(앱이 바꿔 넣을 글을
/// 그 누름틀에 넣는다) 남고, 문단 논리 끝에서 끝나는 범위도 거기 닿은 빈 누름틀을 남긴다. 블록 책갈피는
/// 한컴 12.30처럼 블록 글만 정확히 지우면 빈 블록으로 남고, 그 앞 글자까지 지워야 걷힌다.
#[test]
fn fields_straddling_a_range_edge_stay_and_are_not_copied() {
    for area in [Area::Body, Area::Cell, Area::Nested] {
        let empty_start = || {
            let mut doc = build(area, &["AB", ""], &[], &["AB", ""]);
            doc.mark(0, 0, Mark::Field(""));
            assert_eq!(doc.snapshot(), ["{}AB", ""], "{area:?} 시작 빈 누름틀 준비");
            doc
        };
        assert_straddle(
            &empty_start,
            (0, 0, 0, 1),
            &["{}B", ""],
            "A",
            &format!("{area:?} 시작 자리 빈 누름틀"),
        );
        // 문단 논리 끝에서 끝나는 범위도 거기 닿은 빈 누름틀을 남긴다.
        let empty_end = || {
            let mut doc = build(area, &["ABC", ""], &[], &["ABC", ""]);
            doc.mark(0, 3, Mark::Field(""));
            assert_eq!(doc.snapshot(), ["ABC{}", ""], "{area:?} 끝 빈 누름틀 준비");
            doc
        };
        assert_straddle(
            &empty_end,
            (0, 0, 0, 3),
            &["{}", ""],
            "ABC",
            &format!("{area:?} 문단 끝 빈 누름틀"),
        );
        // 글을 표로 바꾸는 떠 있는 개체 남기기 지우기도 같다.
        let mut doc = empty_start();
        doc.delete_keeping_floats((0, 0, 0, 1));
        doc.assert_saved(
            &strings(&["{}B", ""]),
            &format!("{area:?} 시작 자리 빈 누름틀 개체 남기기 지우기"),
        );
        let block = || {
            let mut doc = build(area, &["가글나", ""], &[], &["가글나", ""]);
            let place = doc.place(0);
            ok(&doc
                .core
                .add_block_bookmark_logical_native(&place, 1, 0, 2, "블록")
                .unwrap());
            assert_eq!(doc.snapshot(), ["가{글}나", ""], "{area:?} 블록 글 준비");
            doc
        };
        assert_straddle(
            &block,
            (0, 1, 0, 2),
            &["가{}나", ""],
            "글",
            &format!("{area:?} 블록 글만 지우기"),
        );
        assert_cut(
            &block,
            (0, 0, 0, 2),
            &["나", ""],
            &format!("{area:?} 블록 앞 글자까지 지우기"),
        );
        let make = || {
            let mut doc = build(area, &["ab", ""], &[], &["ab", ""]);
            doc.mark(0, 1, Mark::Field("XY"));
            assert_eq!(doc.snapshot(), ["a{XY}b", ""], "{area:?} 준비");
            doc
        };
        assert_straddle(
            &make,
            (0, 2, 0, 4),
            &["a{X}", ""],
            "Yb",
            &format!("{area:?} 시작에 걸친 누름틀"),
        );
        // 범위 끝 글자 자리의 빈 누름틀은 범위 밖이라 지우기가 남기고 복사가 담지 않는다. 그 자리에 다시
        // 붙이면 글이 빈 누름틀을 채우므로(누름틀 입력) 제자리 붙이기는 보지 않는다.
        let empty = || {
            let mut doc = build(area, &["ab", ""], &[], &["ab", ""]);
            doc.mark(0, 1, Mark::Field(""));
            doc
        };
        assert_straddle(
            &empty,
            (0, 0, 0, 1),
            &["{}b", ""],
            "a",
            &format!("{area:?} 끝 자리 빈 누름틀"),
        );
        // 범위 끝 글자 자리의 책갈피도 범위 밖이다. 지우면 범위 시작으로 모이고, 그 자리에 붙인 글은
        // 책갈피 뒤로 들어가므로 제자리 붙이기는 보지 않는다.
        let bookmark = || {
            let mut doc = build(area, &["ab", ""], &[], &["ab", ""]);
            doc.mark(0, 1, Mark::Bookmark);
            doc
        };
        assert_straddle(
            &bookmark,
            (0, 0, 0, 1),
            &["[책갈피]b", ""],
            "a",
            &format!("{area:?} 끝 자리 책갈피"),
        );
        assert_straddle(
            &make,
            (0, 0, 0, 2),
            &["{Y}b", ""],
            "aX",
            &format!("{area:?} 끝에 걸친 누름틀"),
        );

        let make = || {
            let mut doc = build(area, &["ab", "cd", ""], &[], &["ab", "cd", ""]);
            let place = doc.place(0);
            ok(&doc
                .core
                .add_block_bookmark_native(&place, 1, 1, 1, "블록")
                .unwrap());
            assert_eq!(doc.snapshot(), ["a{b", "c}d", ""], "{area:?} 블록 준비");
            doc
        };
        assert_straddle(
            &make,
            (0, 0, 0, 2),
            &["{", "c}d", ""],
            "ab",
            &format!("{area:?} 블록 책갈피"),
        );
    }
}

/// 누름틀이 있는 문단에서도 범위 안 개체는 떠 있는 개체까지 지운다. `[떠 있는 그림]사[수식][누름틀]아`.
#[test]
fn objects_in_a_field_paragraph_follow_the_range() {
    for area in [Area::Body, Area::Cell, Area::Nested] {
        let make = || {
            let mut doc = build(
                area,
                &["사아"],
                &[(0, 0, Kind::Picture), (0, 1, Kind::Equation)],
                &["[그림~]사[수식]아"],
            );
            doc.mark(0, 1, Mark::Field(""));
            assert_eq!(doc.snapshot(), ["[그림~]사[수식]{}아"], "{area:?} 준비");
            doc
        };
        let cases: [(&str, Range, &[&str]); 3] = [
            ("사", (0, 0, 0, 1), &["[수식]{}아"]),
            ("수식", (0, 1, 0, 2), &["[그림~]사{}아"]),
            ("모두", (0, 0, 0, 3), &[""]),
        ];
        for (case, range, deleted) in cases {
            assert_cut(&make, range, deleted, &format!("{area:?} {case}"));
        }
        // 수식 뒤에서 시작하면 그 자리의 빈 누름틀은 범위 시작에 닿아 밖이다. 거기 붙인 글은 누름틀을
        // 채우므로 제자리 붙이기는 보지 않는다.
        let mut doc = make();
        doc.delete((0, 2, 0, 3));
        doc.assert_saved(
            &strings(&["[그림~]사[수식]{}"]),
            &format!("{area:?} 누름틀 뒤 아 지우기"),
        );
    }
}

/// 범위 시작·끝 닿음 규칙은 범위의 실제 첫 문단 시작과 마지막 문단 끝에만 쓴다. 여러 문단 범위 안쪽 문단의
/// 시작·끝에 닿은 빈 누름틀과 블록 책갈피는 범위 안이라 지우기가 걷고 복사가 담는다.
#[test]
fn marks_at_interior_paragraph_edges_are_inside() {
    for area in [Area::Body, Area::Cell, Area::Nested] {
        // (준비, 범위, 지운 뒤, 복사해 끝 문단에 붙인 뒤 붙인 문단들)
        type Make = fn(&mut Doc);
        let cases: [(&str, Make, &str, Range, &[&str], &[&str]); 3] = [
            (
                "첫 문단 끝 빈 누름틀",
                |doc| doc.mark(0, 2, Mark::Field("")),
                "가나{}",
                (0, 0, 1, 2),
                &["", ""],
                &["가나{}", "다라"],
            ),
            (
                "끝 문단 처음 빈 누름틀",
                |doc| doc.mark(1, 0, Mark::Field("")),
                "{}다라",
                (0, 1, 1, 2),
                &["가", ""],
                &["나", "{}다라"],
            ),
            (
                "끝 문단 처음부터의 블록",
                |doc| {
                    let place = doc.place(1);
                    ok(&doc
                        .core
                        .add_block_bookmark_logical_native(&place, 0, 1, 2, "블록")
                        .unwrap());
                },
                "{다라}",
                (0, 1, 1, 2),
                &["가", ""],
                &["나", "{다라}"],
            ),
        ];
        for (case, prepare, marked, range, deleted, pasted) in cases {
            let make = || {
                let mut doc = build(area, &["가나", "다라", ""], &[], &["가나", "다라", ""]);
                prepare(&mut doc);
                assert!(
                    doc.snapshot().iter().any(|para| para == marked),
                    "{area:?} {case} 준비: {:?}",
                    doc.snapshot()
                );
                doc
            };
            let mut doc = make();
            doc.delete(range);
            doc.assert_saved(&strings(deleted), &format!("{area:?} {case} 지우기"));
            let mut doc = make();
            let mut expected = doc.snapshot();
            expected.pop();
            expected.extend(strings(pasted));
            doc.copy(range);
            doc.paste(2, 0);
            doc.assert_saved(&expected, &format!("{area:?} {case} 복사해 붙이기"));
        }
    }
}

/// 글을 표로 바꾸는 복사는 조각을 통째로 칸에 옮기므로, 범위 시작에 닿은 빈 누름틀과 블록 글만 정확히 고른
/// 블록 책갈피를 담는다. 끝에 닿은 빈 누름틀은 범위 끝이 문단 논리 끝일 때만 담는다.
#[test]
fn copy_for_table_carries_edge_touching_marks() {
    for area in [Area::Body, Area::Cell, Area::Nested] {
        type Make = fn(&mut Doc);
        let cases: [(&str, &str, Make, Range, &str); 4] = [
            (
                "시작 빈 누름틀",
                "AB",
                |doc| doc.mark(0, 0, Mark::Field("")),
                (0, 0, 0, 2),
                "{}AB",
            ),
            (
                "끝 빈 누름틀",
                "ABC",
                |doc| doc.mark(0, 3, Mark::Field("")),
                (0, 0, 0, 3),
                "ABC{}",
            ),
            // 문단 논리 끝 앞에서 멈춘 범위의 끝 빈 누름틀은 지우기가 원본에 남기므로 담지 않는다.
            (
                "글 앞 끝 빈 누름틀",
                "ABC",
                |doc| doc.mark(0, 2, Mark::Field("")),
                (0, 0, 0, 2),
                "AB",
            ),
            (
                "블록 글만",
                "가글나",
                |doc| {
                    let place = doc.place(0);
                    ok(&doc
                        .core
                        .add_block_bookmark_logical_native(&place, 1, 0, 2, "블록")
                        .unwrap());
                },
                (0, 1, 0, 2),
                "{글}",
            ),
        ];
        for (case, text, prepare, range, copied) in cases {
            let mut doc = build(area, &[text, ""], &[], &[text, ""]);
            prepare(&mut doc);
            let mut expected = doc.snapshot();
            doc.copy_for_table(range);
            doc.paste(1, 0);
            expected[1] = copied.to_owned();
            doc.assert_saved(&expected, &format!("{area:?} {case} 표로 옮길 복사"));
        }
    }
}

/// 문단 처음에서 Enter로 나누면 글과 함께 개체가 새 문단으로 가듯, 그 자리의 숨은 설명·책갈피도 글을
/// 따라간다. 글 가운데서 나눌 때 나누는 자리 뒤의 숨은 설명도 뒤 글과 함께 간다.
#[test]
fn enter_moves_zero_width_marks_with_the_text() {
    for area in [Area::Body, Area::Cell, Area::Nested] {
        for (mark, token) in [
            (Mark::HiddenComment, "[숨은설명]"),
            (Mark::Bookmark, "[책갈피]"),
        ] {
            let mut doc = build(area, &["ab"], &[], &["ab"]);
            doc.mark(0, 0, mark);
            doc.split(0, 0);
            doc.assert_saved(
                &strings(&["", &format!("{token}ab")]),
                &format!("{area:?} {token} 문단 처음 Enter"),
            );
            let mut doc = build(area, &["abc"], &[], &["abc"]);
            doc.mark(0, 2, mark);
            doc.split(0, 1);
            doc.assert_saved(
                &strings(&["a", &format!("b{token}c")]),
                &format!("{area:?} {token} 뒤 글과 Enter"),
            );
        }
    }
}

/// 떠 있는 개체의 위치 속성(글자처럼 취급·기준·오프셋 따위)을 저장 차례대로 읽는다.
fn float_layouts(paragraphs: &[Paragraph]) -> Vec<String> {
    paragraphs
        .iter()
        .flat_map(|para| &para.controls)
        .filter_map(|control| match control {
            Control::Picture(picture) => Some(format!("{:?}", picture.common)),
            Control::Shape(shape) => Some(format!("{:?}", shape.common())),
            _ => None,
        })
        .collect()
}

/// 떠 있는 개체를 남기는 지우기는 범위 안 떠 있는 그림·글상자를 지우지 않고 남은 첫 문단의 범위 시작에
/// 위치 속성 그대로 둔다. 가운데 문단의 개체도 같다. 되돌리기(스냅숏)는 처음으로 돌리고, HWP·HWPX로 저장해
/// 다시 열어도 같다. 글자처럼 취급한 수식은 여느 지우기처럼 지운다.
#[test]
fn deleting_with_kept_floats_reanchors_them_at_the_range_start() {
    for area in [Area::Body, Area::Cell, Area::Nested] {
        let cases: [(
            &str,
            &[&str],
            &[(usize, usize, Kind)],
            &[&str],
            Range,
            &[&str],
        ); 2] = [
            (
                "첫 문단 그림",
                &["ab", "cd"],
                &[(0, 1, Kind::Picture)],
                &["a[그림~]b", "cd"],
                (0, 0, 1, 2),
                &["[그림~]"],
            ),
            (
                "가운데 문단 글상자와 수식",
                &["ab", "xy", "cd"],
                &[
                    (1, 1, Kind::TextBox),
                    (1, 2, Kind::Equation),
                    (2, 1, Kind::Picture),
                ],
                &["ab", "x[도형~]y[수식]", "c[그림~]d"],
                (0, 1, 2, 1),
                &["a[도형~][그림~]d"],
            ),
        ];
        for (case, texts, objects, built, range, deleted) in cases {
            let label = format!("{area:?} {case}");
            let mut doc = build(area, texts, objects, built);
            let layouts = float_layouts(doc.paragraphs());
            let undo = doc.core.save_snapshot_native();
            doc.delete_keeping_floats(range);
            doc.assert_saved(&strings(deleted), &format!("{label} 지우기"));
            assert_eq!(
                float_layouts(doc.paragraphs()),
                layouts,
                "{label} 위치 속성"
            );
            doc.core.restore_snapshot_native(undo).unwrap();
            assert_eq!(doc.snapshot(), strings(built), "{label} 되돌리기");
        }
    }
}
