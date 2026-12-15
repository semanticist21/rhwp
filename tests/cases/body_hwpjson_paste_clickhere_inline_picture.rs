//! 관계형 — 본문 빈 누름틀 자리에 한컴 문서모델(hwpjson) 한 문단 글을 붙이면 친 글과 같이 누름틀이
//! 글을 품고, 그 뒤 글자처럼 취급한 그림은 붙인 글만큼 뒤로 간다. 활성 누름틀이 있을 때와 없을 때 모두
//! HWP·HWPX 저장 후 다시 열어도 같다.
//! 시각 측정: 해당 없음 — 본문 문단의 글·그림 글자 자리·누름틀 범위만 견준다.
//!
//! 한 문단 글 붙이기가 누름틀을 모르는 `insert_text_from_paragraph` 로 글을 누름틀 끝 슬롯 뒤에 넣고
//! 범위만 늘려, 뒤 그림이 누름틀 시작 자리로 읽혔다(칸 쪽은 `cell_paste_clickhere_inline_picture`).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::{Control, FieldType};
use rhwp::model::paragraph::Paragraph;
use serde_json::Value;

/// 1×1 PNG (투명 픽셀 하나).
const PNG: [u8; 65] = [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60,
    0x82,
];

/// 한컴 클립보드 조각처럼 구역·단 정의를 단 한 문단 글.
const MODEL: &str = r#"{
    "ro": {
        "hp": "p0",
        "p0": {"id": 0, "ru": [{"cp": "", "ch": [
            {"cc": 2, "ci": 1936024420, "co": "s0"},
            {"cc": 2, "ci": 1668246628, "co": "c0"},
            {"t": "대체"}]}]}
    },
    "cs": {"s0": {}, "c0": {}}
}"#;

const PARA: usize = 1;

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

/// 본문 문단 `가나[빈 누름틀]다[글자처럼 그림]라`를 만든다. `active` 면 친 글처럼 그 누름틀을 활성으로 둔다.
fn fixture(active: bool) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_paragraph_native(0, PARA).unwrap();
    core.insert_text_native(0, PARA, 0, "가나다라").unwrap();
    core.insert_click_here_field_at(0, PARA, 2, "안내", "", "본문", true)
        .unwrap();
    let picture = json(
        &core
            .insert_picture_native(
                0,
                PARA,
                3,
                &[],
                &PNG,
                1000,
                1000,
                1,
                1,
                "png",
                "그림",
                None,
                None,
            )
            .unwrap(),
    );
    core.set_picture_properties_native(
        0,
        PARA,
        picture["controlIdx"].as_u64().unwrap() as usize,
        r#"{"treatAsChar":true}"#,
    )
    .unwrap();
    let paragraph = &core.document().sections[0].paragraphs[PARA];
    let field = control_index(paragraph, |c| matches!(c, Control::Field(_)));
    let picture = control_index(paragraph, |c| matches!(c, Control::Picture(_)));
    assert!(field < picture, "그림이 누름틀 뒤에 있어야 함");
    assert_eq!(summary(&core), ("가나다라".into(), 3, (2, 2)));
    if active {
        assert!(core.set_active_field(0, PARA, 2), "빈 누름틀을 활성으로");
    }
    core
}

fn control_index(paragraph: &Paragraph, f: impl Fn(&Control) -> bool) -> usize {
    paragraph.controls.iter().position(f).unwrap()
}

/// (글, 그림 글자 자리, 누름틀 범위)
fn summary(core: &DocumentCore) -> (String, usize, (usize, usize)) {
    let paragraph = &core.document().sections[0].paragraphs[PARA];
    let positions = paragraph.control_text_positions();
    let picture = paragraph
        .controls
        .iter()
        .zip(&positions)
        .find_map(|(c, &at)| matches!(c, Control::Picture(_)).then_some(at))
        .unwrap();
    let field = paragraph
        .field_ranges
        .iter()
        .find(|r| {
            matches!(
                paragraph.controls.get(r.control_idx),
                Some(Control::Field(f)) if f.field_type == FieldType::ClickHere
            )
        })
        .map(|r| (r.start_char_idx, r.end_char_idx))
        .unwrap();
    (paragraph.text.clone(), picture, field)
}

#[test]
fn hwpjson_paste_at_empty_body_click_here_matches_typing() {
    for active in [false, true] {
        let mut typed = fixture(active);
        typed.insert_text_native(0, PARA, 2, "대체").unwrap();
        let expected = summary(&typed);
        assert_eq!(
            expected,
            ("가나대체다라".into(), 5, (2, 4)),
            "active={active}"
        );

        let mut pasted = fixture(active);
        let result = json(&pasted.paste_hwp_json_native(0, PARA, 2, MODEL).unwrap());
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(result["charOffset"], 4, "{result}");
        assert_eq!(summary(&pasted), expected, "active={active}");

        for (format, bytes) in [
            ("HWP", pasted.export_hwp_native().unwrap()),
            ("HWPX", pasted.export_hwpx_native().unwrap()),
        ] {
            let reopened = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(
                summary(&reopened),
                expected,
                "{format} 다시 열기 active={active}"
            );
        }
    }
}
