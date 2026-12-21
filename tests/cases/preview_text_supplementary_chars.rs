//! 미리보기 글(PrvText)의 보충 문자는 다시 열어도 남는다.
use rhwp::document_core::DocumentCore;

#[test]
fn preview_text_keeps_supplementary_characters_after_reopen() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "한🦦글").unwrap();
    let reopened = DocumentCore::from_bytes(&doc.export_hwp_native().unwrap()).unwrap();
    let preview = reopened.document().preview.as_ref();
    assert_eq!(
        preview.and_then(|preview| preview.text.as_deref()),
        Some("한🦦글\r\n")
    );
}
