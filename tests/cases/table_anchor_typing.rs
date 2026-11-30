//! 자리차지 표가 걸린 문단 끝(표만 든 문단 포함)은 표 뒤 자리다.
//!
//! 한컴 12.30은 이런 문단 끝을 표 뒤 캐럿 자리 하나로 두고, 그 자리에 친 글을 표 다음 글로 저장하며(조판 부호 차례
//! `[표]글`, 글 뒤 표는 `글[표]새 글`), Enter는 표를 그 문단에 둔 채 빈 문단을 잇는다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::wasm_api::HwpDocument;

fn fixture(name: &str) -> HwpDocument {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/table_anchor_typing")
        .join(name);
    HwpDocument::from_bytes(&std::fs::read(path).unwrap()).unwrap()
}

fn text_and_table(doc: &HwpDocument, para: usize) -> (String, Vec<usize>) {
    let para = &doc.document().sections[0].paragraphs[para];
    (para.text.clone(), para.control_text_positions())
}

/// 앱이 만든 문서: 0 "앞", 1 표만 든 문단(2×2), 2 빈 문단, 3 "뒤".
#[test]
fn typing_in_a_table_only_paragraph_goes_after_the_table() {
    let mut doc = fixture("table-only-paragraph.hwp");
    assert_eq!(text_and_table(&doc, 1), (String::new(), vec![0]));

    doc.insert_text_logical(0, 1, 0, "가").unwrap();
    assert_eq!(text_and_table(&doc, 1), ("가".into(), vec![0]));
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let reopened = HwpDocument::from_bytes(&bytes).unwrap();
        assert_eq!(text_and_table(&reopened, 1), ("가".into(), vec![0]));
    }

    // 글이 생긴 문단의 처음은 보통 글자 자리라 그 앞에 친 글은 글 앞에 놓인다.
    doc.insert_text_logical(0, 1, 0, "나").unwrap();
    assert_eq!(doc.document().sections[0].paragraphs[1].text, "나가");
}

/// 1번 문단 "글앞" 끝에 떠 있는 자리차지 표가 걸린 문서.
#[test]
fn paragraph_end_after_a_trailing_table_types_and_breaks_after_the_table() {
    let mut doc = fixture("table-after-text.hwp");
    assert_eq!(text_and_table(&doc, 1), ("글앞".into(), vec![2]));
    // 한컴 저장본처럼 끝에 친 글은 표 뒤에 놓인다.
    doc.insert_text_logical(0, 1, 2, "ㅌ").unwrap();
    assert_eq!(text_and_table(&doc, 1), ("글앞ㅌ".into(), vec![2]));
    // 글 사이는 보통 자리다.
    doc.insert_text_logical(0, 1, 1, "가").unwrap();
    assert_eq!(text_and_table(&doc, 1), ("글가앞ㅌ".into(), vec![3]));

    // 표가 끝에 걸린 문단 끝의 Enter는 표를 그 문단에 둔 채 빈 문단을 잇는다.
    let mut doc = fixture("table-after-text.hwp");
    let count = doc.document().sections[0].paragraphs.len();
    doc.split_paragraph_native(0, 1, 2, None).unwrap();
    assert_eq!(doc.document().sections[0].paragraphs.len(), count + 1);
    assert_eq!(text_and_table(&doc, 1), ("글앞".into(), vec![2]));
    assert_eq!(text_and_table(&doc, 2), (String::new(), vec![]));
    // 표 뒤 캐럿은 표 아래 줄 처음에 그린다.
    let rect: serde_json::Value =
        serde_json::from_str(&doc.get_cursor_rect_native(0, 1, 2).unwrap()).unwrap();
    let before: serde_json::Value =
        serde_json::from_str(&doc.get_cursor_rect_native(0, 1, 0).unwrap()).unwrap();
    assert!(rect["y"].as_f64() > before["y"].as_f64(), "{before} {rect}");
    assert_eq!(rect["x"].as_f64(), before["x"].as_f64());
}
