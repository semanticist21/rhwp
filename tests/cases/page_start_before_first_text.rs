//! 쪽 첫 문단이 글로 시작하면 쪽 캐럿은 그 글 앞이다. 뒤에 놓인 각주나 책갈피를 앞머리 개체로 세면
//! 쪽 지우기가 앞 글자를 남긴다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::wasm_api::HwpDocument;

/// 둘째 쪽 첫 문단에 `글자 뒤`를 두고 `edit`로 그 안에 개체를 넣은 뒤 둘째 쪽의 시작 자리를 준다.
/// 그 자리부터 쪽 끝까지 지우면 앞쪽 글만 남는다.
fn second_page_start(edit: impl FnOnce(&mut HwpDocument)) -> serde_json::Value {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "앞쪽").unwrap();
    doc.insert_page_break_native(0, 0, 2).unwrap();
    doc.insert_text_native(0, 1, 0, "글자 뒤").unwrap();
    edit(&mut doc);
    let starts: serde_json::Value =
        serde_json::from_str(&doc.page_caret_starts().unwrap()).unwrap();
    assert_eq!(starts.as_array().unwrap().len(), 2, "{starts}");
    let start = starts[1]["pos"].as_u64().unwrap() as usize;
    let end = doc.document().sections[0].paragraphs[1]
        .text
        .chars()
        .count();
    doc.delete_range_native(0, 1, start, 1, end, None).unwrap();
    let left: Vec<_> = doc.document().sections[0]
        .paragraphs
        .iter()
        .map(|paragraph| paragraph.text.as_str())
        .collect();
    assert_eq!(left, ["앞쪽", ""], "쪽 지우기");
    starts[1].clone()
}

#[test]
fn objects_behind_the_first_text_do_not_move_the_page_start() {
    let expected = serde_json::json!({ "list": 0, "para": 1, "pos": 0 });
    assert_eq!(second_page_start(|_| {}), expected);
    assert_eq!(
        second_page_start(|doc| {
            doc.insert_footnote_native(0, 1, 2).unwrap();
        }),
        expected,
        "글 가운데 각주"
    );
    assert_eq!(
        second_page_start(|doc| {
            doc.add_bookmark_native(0, 1, 4, "끝").unwrap();
        }),
        expected,
        "문단 끝 책갈피"
    );
}
