//! HWP3에서 바꾼 문단은 쪽 부호(새 번호·쪽 번호 위치)가 글자 자리 표지(U+FFFC)를 차지한다.
//! 표지를 풀면 글을 지워도 쪽 부호가 문단에 남는다. 한컴처럼 문자열을 표로 바꿀 때 쪽 부호를
//! 표 문단에 남기는 바탕이다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

const SAMPLE: &str = "samples/hwp3-sample10.hwp";
const PARA: usize = 26;

fn page_codes(core: &DocumentCore) -> Vec<&'static str> {
    core.document().sections[0].paragraphs[PARA]
        .controls
        .iter()
        .filter_map(|c| match c {
            Control::NewNumber(_) => Some("nwno"),
            Control::PageNumberPos(_) => Some("pgnp"),
            _ => None,
        })
        .collect()
}

#[test]
fn released_page_codes_survive_deleting_the_paragraph_text_and_both_saves() {
    let bytes = std::fs::read(SAMPLE).expect("HWP3 sample");
    let mut core = DocumentCore::from_bytes(&bytes).expect("open");
    let before = page_codes(&core);
    assert_eq!(before, ["nwno", "pgnp"]);
    assert!(core.document().sections[0].paragraphs[PARA]
        .text
        .contains('\u{FFFC}'));
    let result = core.release_page_code_markers_native(0, PARA).unwrap();
    assert_eq!(result, r#"{"ok":true,"count":2}"#);
    let paragraph = &core.document().sections[0].paragraphs[PARA];
    assert!(!paragraph.text.contains('\u{FFFC}'), "{:?}", paragraph.text);
    assert_eq!(paragraph.control_text_positions(), [0, 0]);
    assert_eq!(page_codes(&core), before);
    // 표지를 푼 뒤에는 문단 글을 모두 지워도 쪽 부호가 남는다.
    let length = core.document().sections[0].paragraphs[PARA]
        .text
        .chars()
        .count();
    if length > 0 {
        core.delete_text_native(0, PARA, 0, length).unwrap();
    }
    assert_eq!(page_codes(&core), before);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(page_codes(&reopened), before);
    }
}
