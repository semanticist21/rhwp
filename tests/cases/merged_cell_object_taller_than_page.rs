//! 쪽보다 큰 하위 표가 병합 칸에 있어도 쪽 나누기가 끝난다.
//!
//! 병합 칸의 끝 행만 남은 조각은 그 칸이 얻을 수 있는 가장 큰 상자다. 거기에도 안 들어가는 하위 표를 다음
//! 쪽으로 미루면 같은 쪽을 끝없이 만들어 글자를 쳐도 응답이 없었다.

use rhwp::document_core::DocumentCore;

#[test]
fn a_nested_table_taller_than_the_page_in_a_merged_cell_ends_the_table() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().expect("새 문서");
    let made = doc
        .create_table_ex_native(0, 0, 0, 3, 2, false, Some(&[20000; 2]), Some(&[3000; 3]))
        .expect("표");
    let made: serde_json::Value = serde_json::from_str(&made).expect("표 자리");
    let at = |key: &str| made[key].as_u64().expect("번호") as usize;
    let (para, control) = (at("paraIdx"), at("controlIdx"));
    doc.set_table_properties_native(0, para, control, r#"{"pageBreak":2,"repeatHeader":true}"#)
        .expect("쪽 경계에서 나눔");
    doc.merge_table_cells_native(0, para, control, 1, 0, 2, 0)
        .expect("병합");
    // 병합 칸(2번): 글 한 줄, 쪽보다 큰 표, 글 한 줄.
    doc.insert_text_in_cell_native(0, para, control, 2, 0, 0, "앞뒤")
        .expect("글");
    doc.split_paragraph_in_cell_native(0, para, control, 2, 0, 1, None)
        .expect("문단");
    doc.create_table_in_cell_by_path_native(
        0,
        para,
        &[(control, 2, 1)],
        0,
        1,
        1,
        Some(&[15000]),
        Some(&[90000]),
        false,
    )
    .expect("쪽보다 큰 하위 표");

    let pages = doc.page_count();
    assert!((2..=5).contains(&pages), "{pages}쪽");
    let drawn: String = (0..pages)
        .map(|page| doc.extract_page_text_native(page).expect("쪽 글"))
        .collect();
    assert_eq!(drawn.matches('앞').count(), 1, "{drawn}");
    assert_eq!(drawn.matches('뒤').count(), 1, "{drawn}");
}
