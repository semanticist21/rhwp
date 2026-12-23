//! 표 정렬처럼 줄을 잇달아 붙이고 지우는 묶음 편집은 하나씩 한 편집과 화면·저장본이 같다.
//! 묶음 안에서는 표를 품은 문단만 다시 짜고 구역은 끝에 한 번 짠다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::wasm_api::HwpDocument;

const ROWS: u16 = 12;

/// 앞뒤에 본문이 있는 표. 칸마다 글이 있고 줄마다 높이가 다르다.
fn document(treat_as_char: bool) -> (HwpDocument, usize, usize) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    for para in 0..40 {
        doc.insert_text_native(0, para, 0, &"본문 글입니다. ".repeat(8))
            .unwrap();
        let end = doc.document().sections[0].paragraphs[para]
            .text
            .chars()
            .count();
        doc.split_paragraph_native(0, para, end, None).unwrap();
    }
    let created: serde_json::Value = serde_json::from_str(
        &doc.create_table_ex_native(0, 5, 0, ROWS, 2, treat_as_char, None, None)
            .unwrap(),
    )
    .unwrap();
    let para = created["paraIdx"].as_u64().unwrap() as usize;
    let control = created["controlIdx"].as_u64().unwrap() as usize;
    for row in 0..ROWS {
        for col in 0..2 {
            let cell = usize::from(row * 2 + col);
            let text = format!("{row}-{col} ").repeat(usize::from(row % 3) * 12 + 1);
            doc.insert_text_in_cell_native(0, para, control, cell, 0, 0, &text)
                .unwrap();
        }
    }
    (doc, para, control)
}

/// 마지막 줄부터 하나씩 맨 위로 옮긴다.
fn reverse_rows(doc: &mut HwpDocument, para: usize, control: usize) {
    for row in 1..ROWS {
        doc.copy_table_cells_native(0, para, control, row, 0, row, 1)
            .unwrap();
        doc.paste_table_cells_native(0, para, control, 0, 0, "up")
            .unwrap();
        doc.delete_table_row_native(0, para, control, row + 1)
            .unwrap();
    }
}

#[test]
fn rows_moved_in_a_batch_match_rows_moved_one_by_one() {
    for treat_as_char in [false, true] {
        let (mut single, para, control) = document(treat_as_char);
        reverse_rows(&mut single, para, control);
        let (mut batched, para, control) = document(treat_as_char);
        batched.begin_batch_native().unwrap();
        reverse_rows(&mut batched, para, control);
        batched.end_batch_native().unwrap();

        assert_eq!(batched.page_count(), single.page_count());
        for page in 0..single.page_count() {
            assert!(
                batched.render_page_svg_native(page).unwrap()
                    == single.render_page_svg_native(page).unwrap(),
                "글자처럼 {treat_as_char}, {page}쪽"
            );
        }
        assert!(batched.export_hwpx().unwrap() == single.export_hwpx().unwrap());
        assert!(batched.export_hwp().unwrap() == single.export_hwp().unwrap());
    }
}
