//! 복사한 뒤 되돌리면 조각이 쓰던 글자 모양이나 그림이 문서에서 사라진다. 그 번호는 비거나 뒤에 만든 다른 모양의
//! 것이 되므로, 붙일 때 복사하던 때의 모양과 그림을 다시 들인다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::{control::Control, style::CharShape};
use rhwp::wasm_api::HwpDocument;

const PNG: &[u8] = include_bytes!("../../assets/logo/logo-32.png");

fn value(json: &str, key: &str) -> usize {
    let json: serde_json::Value = serde_json::from_str(json).unwrap();
    json[key].as_u64().unwrap() as usize
}

/// 2×2 표의 각 칸에 글을 넣은 새 문서와 표의 (문단, 컨트롤).
fn with_table() -> (HwpDocument, usize, usize) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let made = doc.create_table_native(0, 0, 0, 2, 2).unwrap();
    let (para, control) = (value(&made, "paraIdx"), value(&made, "controlIdx"));
    for (cell, text) in ["가", "나", "다", "라"].iter().enumerate() {
        doc.insert_text_in_cell_native(0, para, control, cell, 0, 0, text)
            .unwrap();
    }
    (doc, para, control)
}

/// 칸 글의 글자 모양. 번호가 문서에 없으면 실패한다.
fn shape(doc: &HwpDocument, para: usize, control: usize, cell: usize) -> &CharShape {
    let Control::Table(table) = &doc.document().sections[0].paragraphs[para].controls[control]
    else {
        panic!("표가 아니다");
    };
    let id = table.cells[cell].paragraphs[0].char_shapes[0].char_shape_id as usize;
    let shapes = &doc.document().doc_info.char_shapes;
    shapes
        .get(id)
        .unwrap_or_else(|| panic!("없는 글자 모양 {id}/{}", shapes.len()))
}

#[test]
fn transposed_cells_keep_the_shape_they_were_copied_with() {
    for aside in [false, true] {
        let (mut doc, para, control) = with_table();
        let before = doc.save_snapshot_native();
        doc.apply_char_format_in_cell_native(0, para, control, 1, 0, 0, 1, r#"{"bold":true}"#)
            .unwrap();
        doc.copy_table_cells_transposed_native(0, para, control, 0, 0, 1, 1)
            .unwrap();
        if aside {
            doc.swap_table_transpose_clipboard_native();
        }
        doc.restore_snapshot_native(before).unwrap();
        // 사라진 번호를 다른 모양이 물려받는다.
        doc.apply_char_format_in_cell_native(0, para, control, 3, 0, 0, 1, r#"{"italic":true}"#)
            .unwrap();
        if aside {
            doc.swap_table_transpose_clipboard_native();
        }
        doc.paste_table_cells_transposed_native(0, para, control, 0, 0)
            .unwrap();
        // 첫 줄 둘째 칸의 굵은 글이 둘째 줄 첫 칸으로 간다.
        let moved = shape(&doc, para, control, 2);
        assert!(moved.bold && !moved.italic, "{aside}: {moved:?}");
        for cell in [0, 1, 3] {
            let plain = shape(&doc, para, control, cell);
            assert!(!plain.bold && !plain.italic, "{aside} {cell}: {plain:?}");
        }
    }
}

#[test]
fn copied_text_keeps_the_shape_it_was_copied_with() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "가나다").unwrap();
    let before = doc.save_snapshot_native();
    doc.apply_char_format_native(0, 0, 0, 3, r#"{"bold":true}"#)
        .unwrap();
    doc.copy_selection_native(0, 0, 0, 0, 3).unwrap();
    doc.restore_snapshot_native(before).unwrap();
    let count = doc.document().doc_info.char_shapes.len();
    doc.apply_char_format_native(0, 0, 0, 1, r#"{"italic":true}"#)
        .unwrap();
    doc.paste_internal_native(0, 0, 3).unwrap();
    let paragraph = &doc.document().sections[0].paragraphs[0];
    assert_eq!(paragraph.text, "가나다가나다");
    let id = paragraph.char_shapes.last().unwrap().char_shape_id as usize;
    let pasted = &doc.document().doc_info.char_shapes[id];
    assert!(pasted.bold && !pasted.italic, "{id}: {pasted:?}");
    assert_eq!(doc.document().doc_info.char_shapes.len(), count + 2);
}

#[test]
fn a_restored_document_stays_as_it_was_saved() {
    let (mut doc, para, control) = with_table();
    let saved = doc.export_hwp_native().unwrap();
    let before = doc.save_snapshot_native();
    doc.apply_char_format_in_cell_native(0, para, control, 1, 0, 0, 1, r#"{"bold":true}"#)
        .unwrap();
    doc.copy_table_cells_transposed_native(0, para, control, 0, 0, 1, 1)
        .unwrap();
    doc.restore_snapshot_native(before).unwrap();
    assert_eq!(
        doc.export_hwp_native().unwrap(),
        saved,
        "복사해 둔 모양을 되돌린 문서에 더하지 않는다"
    );
}

#[test]
fn a_picture_copied_before_its_insert_was_undone_still_shows() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let before = doc.save_snapshot_native();
    let made = doc
        .insert_picture_native(0, 0, 0, &[], PNG, 2400, 2400, 32, 32, "png", "", None, None)
        .unwrap();
    doc.copy_control_native(
        0,
        value(&made, "paraIdx"),
        &[],
        value(&made, "controlIdx"),
    )
    .unwrap();
    doc.restore_snapshot_native(before).unwrap();
    assert!(doc.document().bin_data_content.is_empty());
    let pasted = doc.paste_control_native(0, 0, 0).unwrap();
    let paragraph = &doc.document().sections[0].paragraphs[value(&pasted, "paraIdx")];
    let Control::Picture(picture) = &paragraph.controls[value(&pasted, "controlIdx")] else {
        panic!("그림이 아니다");
    };
    let slot = usize::from(picture.image_attr.bin_data_id) - 1;
    assert_eq!(doc.document().bin_data_content[slot].data.load(), PNG);
}
