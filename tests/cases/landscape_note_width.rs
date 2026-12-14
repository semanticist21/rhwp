//! 가로 용지와 제본 여백이 있는 쪽의 각주·머리말도 그 쪽의 글 영역 폭으로 줄을 나눈다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;

/// A4 가로(84188) - 왼쪽 - 오른쪽 - 제본 여백.
const BODY_WIDTH: i32 = 84188 - 8504 - 8504 - 1000;

#[test]
fn note_and_header_lines_follow_the_landscape_text_width() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.set_page_def_native(
        0,
        r#"{"width":59528,"height":84188,"marginLeft":8504,"marginRight":8504,"marginGutter":1000,"landscape":true}"#,
    )
    .unwrap();
    let text = "가로로 놓은 쪽의 글은 넓은 폭에서 줄을 나눈다 ".repeat(8);
    doc.insert_text_native(0, 0, 0, "본문").unwrap();
    let made: serde_json::Value =
        serde_json::from_str(&doc.insert_footnote_native(0, 0, 2).unwrap()).unwrap();
    let note = made["controlIdx"].as_u64().unwrap() as usize;
    doc.insert_text_in_footnote_native(0, 0, note, 0, 2, &text)
        .unwrap();
    doc.create_header_footer_native(0, true, 0).unwrap();
    doc.insert_text_in_header_footer_native(0, true, 0, 0, 0, &text)
        .unwrap();

    let controls = doc.document().sections[0]
        .paragraphs
        .iter()
        .flat_map(|para| &para.controls);
    let written: Vec<&Paragraph> = controls
        .filter_map(|control| match control {
            Control::Footnote(note) => note.paragraphs.first(),
            Control::Header(header) => header.paragraphs.first(),
            _ => None,
        })
        .collect();
    assert_eq!(written.len(), 2);
    for para in written {
        assert!(para.line_segs.len() > 1);
        for line in &para.line_segs {
            // 화면 좌표(1/96인치)로 옮겼다 돌아오며 1 안팎으로 어긋날 수 있다.
            assert!(
                (line.segment_width - BODY_WIDTH).abs() <= 2,
                "{} != {BODY_WIDTH}",
                line.segment_width
            );
        }
    }
}
