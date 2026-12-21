//! 문서 끼워 넣기는 원본 구역을 내부 클립보드 조각으로 옮겨 붙인다. 한컴 12.30(2026-12-21 맥·맥미니)처럼 표 안
//! 책갈피, 양식 개체, 차트·OLE, 자동·새 번호, 찾아보기 표시, 다단 설정 나누기를 본문·표 칸·글상자에 옮기는지 본다.
#![cfg(not(target_arch = "wasm32"))]

use std::collections::BTreeMap;

use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::shape::ShapeObject;
use rhwp::wasm_api::HwpDocument;

#[derive(Clone, Copy, Debug)]
enum Place {
    Body,
    Cell,
    TextBox,
}

/// 문단 목록(표 칸·글상자 안까지)에 든 종류별 컨트롤 수.
fn kinds(paragraphs: &[Paragraph], counts: &mut BTreeMap<&'static str, usize>) {
    for paragraph in paragraphs {
        let section_start = paragraph
            .controls
            .iter()
            .any(|control| matches!(control, Control::SectionDef(_)));
        for control in &paragraph.controls {
            let kind = match control {
                Control::Bookmark(_) => Some("책갈피"),
                Control::Form(_) => Some("양식"),
                Control::Shape(shape)
                    if matches!(**shape, ShapeObject::Chart(_) | ShapeObject::Ole(_)) =>
                {
                    Some("차트·OLE")
                }
                Control::AutoNumber(_) => Some("자동 번호"),
                Control::NewNumber(_) => Some("새 번호"),
                Control::IndexMark(_) => Some("찾아보기 표시"),
                Control::ColumnDef(_) if !section_start => Some("다단 설정 나누기"),
                _ => None,
            };
            if let Some(kind) = kind {
                *counts.entry(kind).or_default() += 1;
            }
            match control {
                Control::Table(table) => {
                    for cell in &table.cells {
                        kinds(&cell.paragraphs, counts);
                    }
                }
                Control::Shape(shape) => {
                    if let Some(text_box) = shape.drawing().and_then(|d| d.text_box.as_ref()) {
                        kinds(&text_box.paragraphs, counts);
                    }
                }
                _ => {}
            }
        }
    }
}

fn counts(doc: &HwpDocument) -> BTreeMap<&'static str, usize> {
    let mut counts = BTreeMap::new();
    for section in &doc.document().sections {
        kinds(&section.paragraphs, &mut counts);
    }
    counts
}

/// "앞뒤" 다음 문단에 빈 표(1×1)나 글상자를 둔 문서와 그 개체의 (문단, 컨트롤) 자리.
fn target(place: Place) -> (HwpDocument, Option<(usize, usize)>) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "앞뒤").unwrap();
    match place {
        Place::Body => return (doc, None),
        Place::Cell => {
            doc.split_paragraph_native(0, 0, 2, None).unwrap();
            doc.create_table_native(0, 1, 0, 1, 1).unwrap();
        }
        Place::TextBox => {
            doc.split_paragraph_native(0, 0, 2, None).unwrap();
            doc.create_shape_control_native(
                0,
                1,
                0,
                20000,
                8000,
                0,
                0,
                true,
                "Square",
                "textbox",
                false,
                false,
                &[],
            )
            .unwrap();
        }
    }
    let host = doc.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(para, paragraph)| {
            paragraph
                .controls
                .iter()
                .position(|control| matches!(control, Control::Table(_) | Control::Shape(_)))
                .map(|control| (para, control))
        })
        .expect("표나 글상자");
    (doc, Some(host))
}

/// `source` 첫 구역을 통째로 복사해 `place`에 붙이고, 저장해 다시 연 문서에서 더해진 종류별 수를 준다.
fn insert(source: &str, place: Place) -> BTreeMap<&'static str, usize> {
    let bytes = std::fs::read(source).unwrap();
    let mut from = HwpDocument::from_bytes(&bytes).unwrap();
    let last = from.document().sections[0].paragraphs.len() - 1;
    let end = from.document().sections[0].paragraphs[last]
        .text
        .chars()
        .count();
    from.copy_selection_native(0, 0, 0, last, end).unwrap();
    let fragment = HwpDocument::from_bytes(&from.export_clipboard_native().unwrap()).unwrap();

    let (mut to, host) = target(place);
    let before = counts(&to);
    to.import_clipboard_native(fragment.document()).unwrap();
    let pasted = match host {
        None => to.paste_internal_native(0, 0, 1).unwrap(),
        Some((para, control)) => to
            .paste_internal_in_cell_native(0, para, control, 0, 0, 0)
            .unwrap(),
    };
    assert!(
        pasted.contains(r#""ok":true"#),
        "{source} {place:?}: {pasted}"
    );
    let saved = HwpDocument::from_bytes(&to.export_hwp_native().unwrap()).unwrap();
    let mut added = counts(&saved);
    for (kind, count) in before {
        let added = added.entry(kind).or_default();
        *added = added.saturating_sub(count);
    }
    added.retain(|_, count| *count > 0);
    added
}

fn expect(source: &str, kind: &'static str, count: usize) {
    for place in [Place::Body, Place::Cell, Place::TextBox] {
        let added = insert(source, place);
        assert_eq!(
            added.get(kind),
            Some(&count),
            "{source} {place:?}: {added:?}"
        );
    }
}

#[test]
fn bookmarks_inside_a_table_move_with_the_document() {
    expect("tests/fixtures/bookmarks/body-bookmarks.hwpx", "책갈피", 5);
}

#[test]
fn form_objects_move_with_the_document() {
    expect("samples/form-01.hwp", "양식", 5);
}

#[test]
fn charts_and_ole_objects_move_with_the_document() {
    expect("samples/chart/세로막대형/묶은세로막대형.hwp", "차트·OLE", 1);
    expect("samples/issue7406/7406_OLE__CHART.hwp", "차트·OLE", 1);
}

#[test]
fn auto_and_new_numbers_move_with_the_document() {
    // 한컴 12.30은 넣은 번호를 다시 매기지 않고 그대로 둔다.
    expect("samples/insert_document/autonum.hwp", "자동 번호", 1);
    expect("samples/insert_document/autonum.hwp", "새 번호", 1);
}

#[test]
fn index_marks_move_with_the_document() {
    expect("samples/HWP5-nopassword-123456.hwpx", "찾아보기 표시", 3);
}

#[test]
fn a_column_definition_break_moves_into_the_body() {
    // 한컴 12.30은 본문에 다단 설정 나누기를 그대로 옮긴다. 표 칸·글상자에는 단 정의를 적어 두기만 하고 단을
    // 나누지 않으므로(2026-12-21 맥미니) 엔진은 단 정의 없이 글만 붙인다.
    let source = "samples/insert_document/multicol.hwp";
    assert_eq!(
        insert(source, Place::Body).get("다단 설정 나누기"),
        Some(&1)
    );
    for place in [Place::Cell, Place::TextBox] {
        let added = insert(source, place);
        assert_eq!(added.get("다단 설정 나누기"), None, "{place:?}: {added:?}");
    }
}
