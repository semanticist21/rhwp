//! 타자·붙이기로 문단 글에 든 C0 제어 문자는 HWP 저장에서 컨트롤 코드로 읽혀 뒤 글을 삼켰다.
//! 빈칸 한 칸으로 써서 뒤 글과 글자 모양 자리가 그대로 남는다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;

fn blank() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().expect("빈 문서");
    core
}

#[test]
fn control_characters_in_text_do_not_truncate_hwp_save() {
    let mut core = blank();
    // 0x02(확장 컨트롤)·0x01·0x1B는 HWP 코드표에서 글자가 아니다.
    core.insert_text_native(0, 0, 0, "가\u{2}나 다\u{1}라\u{1b}마 끝")
        .unwrap();
    let bytes = core.export_hwp_native().unwrap();
    let reopened = DocumentCore::from_bytes(&bytes).unwrap();
    let text = &reopened.document().sections[0].paragraphs[0].text;
    assert_eq!(text, "가 나 다 라 마 끝");
    // HWPX 저장도 열린다(XML에 쓸 수 없는 문자는 버린다).
    let hwpx = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    assert!(hwpx.document().sections[0].paragraphs[0]
        .text
        .ends_with("마 끝"));
}
