//! 표의 번호 범주, 캡션 글 폭과 나뉜 쪽 경계는 표 하나의 속성으로 저장한다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::{model::control::Control, DocumentCore};
use serde_json::{json, Value};

fn fresh() -> (DocumentCore, usize, usize) {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    let created: Value =
        serde_json::from_str(&doc.create_table_native(0, 0, 0, 2, 2).unwrap()).unwrap();
    (
        doc,
        created["paraIdx"].as_u64().unwrap() as usize,
        created["controlIdx"].as_u64().unwrap() as usize,
    )
}

fn props(doc: &DocumentCore, pi: usize, ci: usize) -> Value {
    serde_json::from_str(&doc.get_table_properties_native(0, pi, ci).unwrap()).unwrap()
}

#[test]
fn continued_cell_caret_starts_before_the_first_character_on_the_next_page() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    let created: Value =
        serde_json::from_str(&doc.create_table_native(0, 0, 0, 1, 1).unwrap()).unwrap();
    let pi = created["paraIdx"].as_u64().unwrap() as usize;
    let ci = created["controlIdx"].as_u64().unwrap() as usize;
    doc.set_table_properties_native(0, pi, ci, r#"{"pageBreak":2}"#)
        .unwrap();
    doc.insert_text_in_cell_native(0, pi, ci, 0, 0, 0, &"한글로길게채운셀".repeat(650))
        .unwrap();
    let layout: Value = serde_json::from_str(&doc.get_page_text_layout_native(1).unwrap()).unwrap();
    let run = layout["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["cellIdx"] == 0 && r["charStart"].is_number())
        .unwrap();
    let first = run["charStart"].as_u64().unwrap() as usize;
    let page = |offset| {
        let rect: Value = serde_json::from_str(
            &doc.get_cursor_rect_in_cell_native(0, pi, ci, 0, 0, offset)
                .unwrap(),
        )
        .unwrap();
        rect["pageIndex"].as_u64().unwrap()
    };
    assert!(first > 0);
    assert_eq!(page(first - 1), 0);
    assert_eq!(page(first), 1);
    assert_eq!(page(first + 1), 1);
}

#[test]
fn table_numbering_category_and_caption_margin_roundtrip() {
    for (category, prefix) in [
        ("None", ""),
        ("Picture", "그림 "),
        ("Table", "표 "),
        ("Equation", "수식 "),
    ] {
        let (mut doc, pi, ci) = fresh();
        let patch = json!({"numberingType":category,"hasCaption":true,"outerLeft":620,"outerRight":380,"captionIncludeMargin":true});
        doc.set_table_properties_native(0, pi, ci, &patch.to_string())
            .unwrap();
        let verify = |doc: &DocumentCore| {
            let p = props(doc, pi, ci);
            assert_eq!(p["numberingType"], category);
            assert_eq!(p["captionIncludeMargin"], true);
            let Control::Table(t) = &doc.document().sections[0].paragraphs[pi].controls[ci] else {
                panic!("표가 없다")
            };
            let cap = t.caption.as_ref().unwrap();
            assert!(cap.paragraphs[0].text.starts_with(prefix));
            assert_eq!(
                cap.paragraphs[0]
                    .controls
                    .iter()
                    .any(|c| matches!(c, Control::AutoNumber(_))),
                category != "None"
            );
        };
        verify(&doc);
        let Control::Table(t) = &doc.document().sections[0].paragraphs[pi].controls[ci] else {
            panic!("표가 없다")
        };
        assert_eq!(t.caption.as_ref().unwrap().max_width, t.common.width + 1000);
        for bytes in [
            doc.export_hwp_native().unwrap(),
            doc.export_hwpx_native().unwrap(),
        ] {
            verify(&DocumentCore::from_bytes(&bytes).unwrap());
        }
        doc.set_table_properties_native(0, pi, ci, r#"{"outerLeft":800}"#)
            .unwrap();
        let Control::Table(t) = &doc.document().sections[0].paragraphs[pi].controls[ci] else {
            panic!("표가 없다")
        };
        assert_eq!(t.caption.as_ref().unwrap().max_width, t.common.width + 1180);
    }
}

#[test]
fn table_break_line_is_separate_from_cell_borders() {
    let (mut doc, pi, ci) = fresh();
    let cell_ids = |doc: &DocumentCore| {
        let Control::Table(t) = &doc.document().sections[0].paragraphs[pi].controls[ci] else {
            panic!("표가 없다")
        };
        t.cells
            .iter()
            .map(|cell| cell.border_fill_id)
            .collect::<Vec<_>>()
    };
    let old = cell_ids(&doc);
    doc.set_table_properties_native(
        0,
        pi,
        ci,
        r##"{"breakCellSeparateLine":true,"breakLine":{"type":1,"width":5,"color":"#ab3124"}}"##,
    )
    .unwrap();
    assert_eq!(cell_ids(&doc), old);
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let mut copy = DocumentCore::from_bytes(&bytes).unwrap();
        let saved = props(&copy, pi, ci);
        assert_eq!(saved["breakCellSeparateLine"], true);
        assert_eq!(saved["diagonalLine"], 1);
        assert_eq!(saved["diagonalWidth"], 5);
        assert_eq!(
            saved["diagonalColor"].as_str().unwrap().to_lowercase(),
            "#ab3124"
        );
        let before = cell_ids(&copy);
        copy.set_table_properties_native(0, pi, ci, r#"{"breakCellSeparateLine":false}"#)
            .unwrap();
        assert_eq!(props(&copy, pi, ci)["breakCellSeparateLine"], false);
        assert_eq!(cell_ids(&copy), before);
    }
}
