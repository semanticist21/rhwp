//! #9360: preserve the original HWPX textart during unrelated paragraph edits.
//!
//! 포크는 `hp:textart`를 원문 XML로 붙들지 않고 글맵시 모델(`RectangleShape::text_art`)로 읽고
//! 쓴다(tests/cases/text_art_roundtrip.rs). 같은 요구(열기·저장·다른 문단 편집·다시 저장 뒤에도
//! 글맵시가 그대로)를 그 모델 값으로 본다.
use rhwp::model::control::Control;
use rhwp::model::shape::{ShapeObject, TextArt};
use rhwp::parser::hwpx::parse_hwpx;
use rhwp::wasm_api::HwpDocument;

fn text_art(bytes: &[u8]) -> Vec<TextArt> {
    let doc = parse_hwpx(bytes).unwrap();
    doc.sections[0]
        .paragraphs
        .iter()
        .flat_map(|paragraph| &paragraph.controls)
        .filter_map(|control| match control {
            Control::Shape(shape) => match shape.as_ref() {
                ShapeObject::Rectangle(rect) => rect.text_art.as_deref().cloned(),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

#[test]
fn textart_survives_open_save_other_paragraph_edit_and_repeated_save() {
    let source = include_bytes!("../fixtures/issue9360/wordart-input.hwpx");
    let original = text_art(source);
    assert_eq!(original.len(), 1);
    assert!(original[0].text.contains("Synthetic WordArt"));
    let mut doc = HwpDocument::new(source).unwrap();
    assert_eq!(text_art(&doc.export_hwpx().unwrap()), original);
    doc.insert_text(0, 1, 0, "Edited: ").unwrap();
    let saved = doc.export_hwpx().unwrap();
    assert_eq!(text_art(&saved), original);
    let reopened = HwpDocument::new(&saved).unwrap();
    assert_eq!(
        reopened.get_text_range(0, 1, 0, 30).unwrap(),
        "Edited: Independent paragraph."
    );
    assert_eq!(text_art(&reopened.export_hwpx().unwrap()), original);
}
