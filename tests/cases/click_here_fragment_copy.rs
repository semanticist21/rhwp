//! 채운 누름틀의 일부만 복사한 조각은 짝 없는 누름틀 표지를 담지 않는다.
use rhwp::document_core::DocumentCore;
use serde_json::Value;

fn field_values(doc: &DocumentCore) -> Vec<String> {
    let list: Value = serde_json::from_str(&doc.get_field_list_json()).unwrap();
    list.as_array()
        .unwrap()
        .iter()
        .map(|field| field["value"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn copying_part_of_a_filled_click_here_closes_it_at_the_cut() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "가나").unwrap();
    doc.insert_click_here_field_at(0, 0, 1, "안내", "메모", "f1", true)
        .unwrap();
    doc.set_field_value_by_name("f1", "ABCD").unwrap();

    // `가[ABCD]나`에서 누름틀 안의 `BC`만 고르면 글만 든 조각이다.
    doc.copy_selection_native(0, 0, 2, 0, 4).unwrap();
    assert_eq!(doc.get_clipboard_text_native(), "BC");
    assert!(doc.clipboard_is_single_text_native());

    // 누름틀 앞 글과 첫 글자 `가A`는 `A`에서 닫힌 누름틀로 붙고, 두 형식으로 저장해도 그대로다.
    doc.copy_selection_native(0, 0, 0, 0, 2).unwrap();
    doc.paste_internal_native(0, 0, 6).unwrap();
    let saved = [
        DocumentCore::from_bytes(&doc.export_hwp_native().unwrap()).unwrap(),
        DocumentCore::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap(),
    ];
    for state in std::iter::once(&doc).chain(saved.iter()) {
        assert_eq!(
            state.document().sections[0].paragraphs[0].text,
            "가ABCD나가A"
        );
        assert_eq!(field_values(state), ["ABCD", "A"]);
    }
}
