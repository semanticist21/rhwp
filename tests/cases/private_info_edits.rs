//! 관계형. 보호한 글을 지우거나 바꾸는 편집.
//!
//! 보호한 글을 통째로 지우거나 다른 글로 바꾸면 보호 필드도 함께 없어진다. 빈 필드가 남으면 그 자리에
//! 새로 친 글까지 보호된 글로 다뤄지고, 보호 해제가 지운 글을 새 글 위에 덮어썼다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::{DocumentCore, PrivateInfoRange};
use rhwp::model::control::{Control, FieldType};
use rhwp::model::paragraph::Paragraph;
use rhwp::wasm_api::HwpDocument;

const PASSWORD: &str = "secret1";
/// "연락 "(3) 뒤 전화번호 13글자.
const TEXT: &str = "연락 010-1234-5678 끝";
const START: usize = 3;
const LEN: usize = 13;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Area {
    Body,
    Cell,
    Header,
}

const AREAS: [Area; 3] = [Area::Body, Area::Cell, Area::Header];

/// 영역의 문단에 전화번호를 넣고 그 번호를 보호한 문서와 그 문단의 (문단, 컨트롤).
fn protected(area: Area) -> (HwpDocument, usize, usize) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let (mut para, mut control) = (0, 0);
    match area {
        Area::Body => {
            doc.insert_text_native(0, 0, 0, TEXT).unwrap();
        }
        Area::Cell => {
            doc.create_table_native(0, 0, 0, 1, 1).unwrap();
            (para, control) = place(&doc, |c| matches!(c, Control::Table(_)));
            doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, TEXT)
                .unwrap();
        }
        Area::Header => {
            doc.create_header_footer_native(0, true, 0).unwrap();
            (para, control) = place(&doc, |c| matches!(c, Control::Header(_)));
            doc.insert_text_in_header_footer_native(0, true, 0, 0, 0, TEXT)
                .unwrap();
        }
    }
    let path = match area {
        Area::Body => serde_json::json!([]),
        _ => serde_json::json!([{"controlIndex": control, "cellIndex": 0, "cellParaIndex": 0}]),
    };
    let ranges: Vec<PrivateInfoRange> = serde_json::from_value(serde_json::json!([
        {"section": 0, "para": para, "path": path, "offset": START, "length": LEN}
    ]))
    .unwrap();
    assert_eq!(
        doc.protect_private_info_native(&ranges, PASSWORD, '*')
            .unwrap(),
        1
    );
    assert_eq!(doc.private_info_count_native(), 1);
    (doc, para, control)
}

fn place(doc: &DocumentCore, find: impl Fn(&Control) -> bool) -> (usize, usize) {
    doc.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(p, para)| para.controls.iter().position(&find).map(|c| (p, c)))
        .unwrap()
}

fn target(doc: &DocumentCore, area: Area) -> &Paragraph {
    let paragraphs = &doc.document().sections[0].paragraphs;
    let controls = || paragraphs.iter().flat_map(|p| &p.controls);
    match area {
        Area::Body => &paragraphs[0],
        Area::Cell => controls()
            .find_map(|c| match c {
                Control::Table(t) => Some(&t.cells[0].paragraphs[0]),
                _ => None,
            })
            .unwrap(),
        Area::Header => controls()
            .find_map(|c| match c {
                Control::Header(h) => Some(&h.paragraphs[0]),
                _ => None,
            })
            .unwrap(),
    }
}

fn delete(doc: &mut HwpDocument, area: Area, at: (usize, usize), start: usize, count: usize) {
    match area {
        Area::Body => doc.delete_text_native(0, at.0, start, count),
        Area::Cell => doc.delete_text_in_cell_native(0, at.0, at.1, 0, 0, start, count),
        Area::Header => doc.delete_text_in_header_footer_native(0, true, 0, 0, start, count),
    }
    .unwrap();
}

fn insert(doc: &mut HwpDocument, area: Area, at: (usize, usize), start: usize, text: &str) {
    match area {
        Area::Body => doc.insert_text_native(0, at.0, start, text),
        Area::Cell => doc.insert_text_in_cell_native(0, at.0, at.1, 0, 0, start, text),
        Area::Header => doc.insert_text_in_header_footer_native(0, true, 0, 0, start, text),
    }
    .unwrap();
}

fn assert_unprotected(doc: &HwpDocument, area: Area, text: &str, case: &str) {
    let check = |core: &DocumentCore, format: &str| {
        assert_eq!(target(core, area).text, text, "{case} {format}");
        assert_eq!(core.private_info_count_native(), 0, "{case} {format}");
    };
    check(doc, "편집");
    for (format, bytes) in [
        ("HWP", doc.export_hwp_native().unwrap()),
        ("HWPX", doc.export_hwpx_native().unwrap()),
    ] {
        check(&DocumentCore::from_bytes(&bytes).unwrap(), format);
    }
}

#[test]
fn deleting_all_protected_text_removes_the_protection() {
    for area in AREAS {
        // 보호한 글만, 그 글을 품은 더 넓은 범위.
        for (start, count, left) in [(START, LEN, "연락  끝"), (1, LEN + 3, "연끝")] {
            let case = format!("{area:?} {start}+{count}");
            let (mut doc, para, control) = protected(area);
            delete(&mut doc, area, (para, control), start, count);
            assert_unprotected(&doc, area, left, &case);
            // 그 자리에 새로 친 글은 보호된 글이 아니다.
            insert(&mut doc, area, (para, control), start, "새 글");
            let typed: String = left
                .chars()
                .take(start)
                .chain("새 글".chars())
                .chain(left.chars().skip(start))
                .collect();
            assert_unprotected(&doc, area, &typed, &case);
        }
    }
}

#[test]
fn deleting_a_part_of_protected_text_keeps_the_protection() {
    for area in AREAS {
        let (mut doc, para, control) = protected(area);
        delete(&mut doc, area, (para, control), START, LEN - 1);
        assert_eq!(doc.private_info_count_native(), 1, "{area:?}");
        delete(&mut doc, area, (para, control), START, 1);
        assert_unprotected(&doc, area, "연락  끝", &format!("{area:?}"));
    }
}

#[test]
fn replacing_all_protected_text_removes_the_protection() {
    for (start, count, expected) in [(START, LEN, "연락 새 글 끝"), (1, LEN + 3, "연새 글끝")]
    {
        let mut docs = Vec::new();
        let (mut doc, para, _) = protected(Area::Body);
        doc.replace_text_inheriting_char_shapes_native(0, para, start, count, "새 글")
            .unwrap();
        docs.push((doc, Area::Body, "바꾸기"));
        let (mut doc, para, control) = protected(Area::Cell);
        let path = format!(r#"[{{"controlIndex":{control},"cellIndex":0,"cellParaIndex":0}}]"#);
        doc.replace_text_at_cell_caret_by_path(
            0,
            para as u32,
            &path,
            start as u32,
            count as u32,
            "새 글",
        )
        .unwrap();
        docs.push((doc, Area::Cell, "셀 입력"));
        for (doc, area, case) in &docs {
            assert_unprotected(doc, *area, expected, &format!("{case} {start}+{count}"));
        }
    }
}

/// 누름틀·메모가 함께 있어도 보호 필드만 없어지고 다른 필드는 자기 글을 그대로 감싼다.
#[test]
fn other_fields_keep_their_text_when_the_protection_goes() {
    for replacement in ["", "새 글"] {
        let mut doc = HwpDocument::create_empty();
        doc.create_blank_document_native().unwrap();
        doc.insert_text_native(0, 0, 0, TEXT).unwrap();
        doc.insert_click_here_field_at(0, 0, 17, "안내", "", "틀", true)
            .unwrap();
        doc.set_field_value_by_name("틀", "값").unwrap();
        doc.insert_memo_at(0, 0, START, START + LEN, "쓴이", "메모")
            .unwrap();
        let ranges: Vec<PrivateInfoRange> = serde_json::from_value(serde_json::json!([
            {"section": 0, "para": 0, "offset": START, "length": LEN}
        ]))
        .unwrap();
        doc.protect_private_info_native(&ranges, PASSWORD, '*')
            .unwrap();
        doc.replace_text_inheriting_char_shapes_native(0, 0, START, LEN, replacement)
            .unwrap();
        for core in [
            DocumentCore::from_bytes(&doc.export_hwp_native().unwrap()).unwrap(),
            DocumentCore::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap(),
        ] {
            assert_eq!(core.private_info_count_native(), 0);
            let para = &core.document().sections[0].paragraphs[0];
            let chars: Vec<char> = para.text.chars().collect();
            let mut held: Vec<String> = para
                .field_ranges
                .iter()
                .map(|r| chars[r.start_char_idx..r.end_char_idx].iter().collect())
                .collect();
            held.sort();
            // 글을 통째로 지우면 메모도 함께 없어지고, 바꾸면 메모는 새 글을 감싼다.
            let expected: &[&str] = if replacement.is_empty() {
                &["값"]
            } else {
                &["값", "새 글"]
            };
            assert_eq!(held, expected, "{replacement:?}");
        }
    }
}

/// 여러 문단에 걸친 지우기의 첫 문단에 보호한 글이 있어도 같다.
#[test]
fn deleting_across_paragraphs_removes_the_protection() {
    let (mut doc, para, _) = protected(Area::Body);
    doc.split_paragraph_native(0, para, TEXT.chars().count(), None)
        .unwrap();
    doc.insert_text_native(0, para + 1, 0, "다음 문단").unwrap();
    doc.delete_range_native(0, para, START, para + 1, 2, None)
        .unwrap();
    assert_unprotected(&doc, Area::Body, "연락  문단", "여러 문단");
}

/// 앞의 보호 필드나 메모가 글과 함께 없어져 컨트롤 번호가 당겨져도, 캐럿이 든 누름틀은 이어 친 글을 품고
/// 캐럿이 끝 바깥에 선 누름틀은 품지 않는다.
#[test]
fn the_active_click_here_stays_active_when_the_protection_before_it_goes() {
    for area in AREAS {
        for (guard, route) in [("보호", "글자"), ("보호", "범위"), ("메모", "글자")] {
            if area != Area::Body && guard == "메모" || area == Area::Header && route == "범위"
            {
                continue;
            }
            for inside in [true, false] {
                let case = format!("{area:?} {guard} {route} inside={inside}");
                let (mut doc, para, control) = protected(area);
                if guard == "메모" {
                    doc.unprotect_private_info_native(PASSWORD).unwrap();
                    doc.insert_memo_at(0, para, START, START + LEN, "쓴이", "메모")
                        .unwrap();
                }
                let path = [(control, 0, 0)];
                let end = TEXT.chars().count();
                match area {
                    Area::Body => {
                        doc.insert_click_here_field_at(0, para, end, "안내", "", "틀", true)
                    }
                    _ => doc.insert_click_here_field_at_by_path(
                        0, para, &path, end, "안내", "", "틀", true,
                    ),
                }
                .unwrap();
                let field = |doc: &DocumentCore| {
                    let para = target(doc, area);
                    para.field_ranges
                        .iter()
                        .find(|r| {
                            matches!(&para.controls[r.control_idx],
                                Control::Field(f) if f.field_type == FieldType::ClickHere)
                        })
                        .map(|r| (r.control_idx, r.start_char_idx, r.end_char_idx))
                        .unwrap()
                };
                let before = field(&doc);
                let place = serde_json::from_value(match area {
                    Area::Body => serde_json::json!({"section": 0, "para": para}),
                    Area::Cell => serde_json::json!({"section": 0, "para": para, "cellPath": path}),
                    Area::Header => serde_json::json!({"section": 0, "para": 0,
                        "headerFooter": {"isHeader": true, "applyTo": 0}}),
                })
                .unwrap();
                // 웹용 고유 메서드가 이름이 같아 먼저 잡힌다.
                let core: &mut DocumentCore = &mut doc;
                let set = if inside {
                    core.set_active_field_at(&place, before.0)
                } else {
                    core.mark_field_end_outside_at(&place, before.0)
                };
                assert!(set.unwrap(), "{case}");
                match (route, area) {
                    ("글자", _) => delete(&mut doc, area, (para, control), START, LEN),
                    (_, Area::Body) => {
                        doc.delete_range_native(0, para, START, para, START + LEN, None)
                            .unwrap();
                    }
                    _ => {
                        doc.delete_range_in_cell_by_path(0, para, &path, 0, START, 0, START + LEN)
                            .unwrap();
                    }
                }
                let at = end - LEN;
                assert_eq!(field(&doc), (before.0 - 1, at, at), "{case}");
                insert(&mut doc, area, (para, control), at, "가");
                insert(&mut doc, area, (para, control), at + 1, "나");
                let typed = if inside { at + 2 } else { at };
                assert_eq!(field(&doc), (before.0 - 1, at, typed), "{case}");
            }
        }
    }
}
