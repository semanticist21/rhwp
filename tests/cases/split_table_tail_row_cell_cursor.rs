//! 쪽에서 나뉜 표의 뒤쪽에만 놓인 줄(앞쪽에 줄이 하나도 걸치지 않은 마지막 줄)의 셀 캐럿.
//! `samples/issue4514/sample1-repro.hwp` 문단 294의 4×5 표는 13쪽에 0~2줄, 14쪽에 3줄(셀 8~10)이 놓인다.
//! 이 표는 쪽 나누기가 개체로 놓아 표 문단의 쪽(13쪽)만 갖고, 넘친 줄은 다음 쪽에 이어 그려진다.
//! 전에는 셀 8~10의 캐럿 자리를 어느 쪽에서도 찾지 못해 "셀 커서 위치를 찾을 수 없습니다"로 던졌다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::wasm_api::HwpDocument;

fn open(sample: &str) -> HwpDocument {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(sample);
    HwpDocument::from_bytes(&std::fs::read(path).unwrap()).unwrap()
}

fn rect(doc: &HwpDocument, cell: usize, para: usize, offset: usize) -> serde_json::Value {
    rect_at(doc, 294, cell, para, offset)
}

fn rect_at(
    doc: &HwpDocument,
    parent: usize,
    cell: usize,
    para: usize,
    offset: usize,
) -> serde_json::Value {
    let json = doc
        .get_cursor_rect_in_cell_native(0, parent, 0, cell, para, offset)
        .unwrap_or_else(|error| panic!("셀 {cell} 문단 {para} 글자 {offset}: {error}"));
    serde_json::from_str(&json).unwrap()
}

#[test]
fn tail_row_cells_of_a_split_table_have_a_caret_on_the_page_that_draws_them() {
    let doc = open("samples/issue4514/sample1-repro.hwp");
    let head = rect(&doc, 0, 0, 0);
    for (cell, para, offset) in [(8, 0, 0), (8, 1, 4), (9, 0, 0), (10, 0, 0), (10, 13, 0)] {
        let tail = rect(&doc, cell, para, offset);
        // 셀 8~10은 표 첫 쪽 다음 쪽에 그려진다.
        assert_eq!(
            tail["pageIndex"].as_u64(),
            head["pageIndex"].as_u64().map(|page| page + 1),
            "셀 {cell} 문단 {para}: {tail}"
        );
    }
    // 같은 셀 안 뒤 문단은 앞 문단보다 아래에 놓인다.
    assert!(rect(&doc, 10, 13, 0)["y"].as_f64() > rect(&doc, 10, 0, 0)["y"].as_f64());
}

/// 셀 안 떠 있는 개체가 키운 표의 마지막 줄만 다음 쪽에 이어 그려진 표본도 같다.
#[test]
fn tail_only_continuation_row_has_a_caret_on_the_next_page() {
    let doc = open("samples/pk40991_overlay_nested/grow-tail-only-continuation.hwpx");
    assert_eq!(rect_at(&doc, 1, 2, 0, 0)["pageIndex"].as_u64(), Some(1));
}
