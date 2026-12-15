//! 관계형 — 형광펜 뒤의 하이퍼링크는 HWPX 를 다시 열어도 같은 글자 범위에 있다.
//! 시각 측정: 해당 없음 — 저장 전후 링크 글자 범위와 형광펜 위치만 견준다.
//!
//! HWPX 읽기는 형광펜 표지를 센티널 조각으로 두는데, 필드 범위를 셀 때 그 센티널 길이를 글자로
//! 세어 뒤 링크가 형광펜마다 몇 글자씩 밀렸다(문단 글 밖까지 밀리기도 했다).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::hyperlink::HyperlinkTarget;
use rhwp::document_core::DocumentCore;
use rhwp::model::paragraph::MarkpenMark;

const TEXT: &str = "Older Middle Newer End";

#[test]
fn link_after_highlighter_keeps_its_range_on_hwpx_reopen() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, TEXT).unwrap();
    let target = HyperlinkTarget::body(0, 0);
    core.insert_hyperlink_native(&target, 13, 18, "https://example.org/")
        .unwrap();
    // "Older"(0..5)에 형광펜.
    core.document_mut().sections[0].paragraphs[0].markpen_marks = vec![
        MarkpenMark {
            char_idx: 0,
            color: Some("#FFFF00".into()),
            utf16_pos: None,
        },
        MarkpenMark {
            char_idx: 5,
            color: None,
            utf16_pos: None,
        },
    ];

    let reopened = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    let paragraph = &reopened.document().sections[0].paragraphs[0];
    assert_eq!(paragraph.text, TEXT);
    assert_eq!(
        paragraph
            .markpen_marks
            .iter()
            .map(|mark| (mark.char_idx, mark.color.is_some()))
            .collect::<Vec<_>>(),
        vec![(0, true), (5, false)]
    );
    let links = reopened.hyperlinks_native(&target).unwrap();
    assert_eq!(links.len(), 1);
    assert_eq!(
        (links[0].start, links[0].end),
        (13, 18),
        "{}",
        links[0].text
    );
    assert_eq!(links[0].text, "Newer");
}
