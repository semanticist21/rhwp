//! 계약 — 그림과 형광펜이 함께 있는 문단에도 하이퍼링크를 넣는다.
//! 시각 측정: 해당 없음 — 편집 결과, 저장 왕복과 엔진 진단만 견준다.
//!
//! 예전에는 그림이 있는 문단에 형광펜 표지가 있으면 "그림과 함께 있는 형광펜 마커의 위치를
//! 확인할 수 없습니다"로 링크 넣기를 거절했다. 편집은 형광펜 위치를 함께 옮기므로 거절할
//! 까닭이 없다. 편집 뒤 위치 장부 확인은 거절 대신 진단만 남긴다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::hyperlink::HyperlinkTarget;
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::{MarkpenMark, Paragraph};

const TEXT: &str = "😀 Older Middle Newer End";
const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4, 0,
    0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 252, 255, 31, 0, 3, 3, 2, 0,
    239, 191, 151, 217, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

fn body(core: &DocumentCore) -> &Paragraph {
    &core.document().sections[0].paragraphs[0]
}

fn marks(paragraph: &Paragraph) -> Vec<(usize, bool)> {
    paragraph
        .markpen_marks
        .iter()
        .map(|mark| (mark.char_idx, mark.color.is_some()))
        .collect()
}

#[test]
fn link_insert_beside_a_picture_keeps_highlighter_marks() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, TEXT).unwrap();
    core.insert_picture_native(
        0,
        0,
        23,
        &[],
        PNG,
        3000,
        3000,
        1,
        1,
        "png",
        "fixture",
        None,
        None,
    )
    .unwrap();
    // 링크 앞 "Older"(2..7)와 링크 뒤 "En"(21..23)에 형광펜.
    core.document_mut().sections[0].paragraphs[0].markpen_marks = vec![
        MarkpenMark {
            char_idx: 2,
            color: Some("#FFFF00".into()),
            utf16_pos: None,
        },
        MarkpenMark {
            char_idx: 7,
            color: None,
            utf16_pos: None,
        },
        MarkpenMark {
            char_idx: 21,
            color: Some("#FFFF00".into()),
            utf16_pos: None,
        },
        MarkpenMark {
            char_idx: 23,
            color: None,
            utf16_pos: None,
        },
    ];
    core.take_diagnostics();
    let target = HyperlinkTarget::body(0, 0);
    core.insert_hyperlink_native(&target, 15, 20, "https://example.org/new")
        .unwrap_or_else(|error| panic!("그림·형광펜 문단의 링크 넣기가 거절되었다: {error}"));
    assert_eq!(core.take_diagnostics(), Vec::<String>::new());
    assert_eq!(body(&core).text, TEXT);
    assert_eq!(
        marks(body(&core)),
        vec![(2, true), (7, false), (21, true), (23, false)]
    );

    let links = core.hyperlinks_native(&target).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!((links[0].start, links[0].end), (15, 20));
    // HWPX 는 형광펜 표지를 정본으로 저장한다.
    let bytes = core.export_hwpx_native().unwrap();
    let reopened = DocumentCore::from_bytes(&bytes).unwrap();
    let paragraph = body(&reopened);
    assert_eq!(paragraph.text, TEXT);
    assert_eq!(
        marks(paragraph),
        vec![(2, true), (7, false), (21, true), (23, false)]
    );
    assert!(paragraph
        .controls
        .iter()
        .any(|control| matches!(control, Control::Picture(_))));
    let links = reopened.hyperlinks_native(&target).unwrap();
    assert_eq!((links[0].start, links[0].end), (15, 20));
}
