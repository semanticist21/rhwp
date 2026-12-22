//! 높이를 정하지 않고 만든 표의 칸 높이는 한컴처럼 위아래 안 여백(282HU)만 적는다.
//!
//! 한/글 12.30 Mac이 칸 안 문자열을 표로 바꿔 저장한 파일은 cellSz 높이가 282, 표 높이가 줄까지 담은
//! 1282 × 행이다(2026-12-22 맥미니). 줄 높이까지 칸에 적으면 글자를 줄여도 행이 낮아지지 않는다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::model::table::Table;
use rhwp::wasm_api::HwpDocument;

fn inner(doc: &HwpDocument, para: usize, control: usize) -> &Table {
    let Control::Table(outer) = &doc.document().sections[0].paragraphs[para].controls[control]
    else {
        panic!("바깥 표");
    };
    outer.cells[0]
        .paragraphs
        .iter()
        .flat_map(|para| &para.controls)
        .find_map(|control| match control {
            Control::Table(table) => Some(&**table),
            _ => None,
        })
        .expect("안쪽 표")
}

#[test]
fn a_new_cell_table_writes_only_its_padding_and_shrinks_with_its_text() {
    for direction in [0, 1] {
        for inline in [false, true] {
            let label = format!("방향 {direction} 글자처럼 {inline}");
            let mut doc = HwpDocument::create_empty();
            doc.create_blank_document_native().unwrap();
            let made: serde_json::Value =
                serde_json::from_str(&doc.create_table_native(0, 0, 0, 1, 2).unwrap()).unwrap();
            let para = made["paraIdx"].as_u64().unwrap() as usize;
            let control = made["controlIdx"].as_u64().unwrap() as usize;
            doc.set_cell_properties_native(
                0,
                para,
                control,
                0,
                &format!(r#"{{"textDirection":{direction},"height":20000}}"#),
            )
            .unwrap();
            doc.create_table_in_cell_by_path_native(
                0,
                para,
                &[(control, 0, 0)],
                0,
                2,
                1,
                None,
                None,
                inline,
            )
            .unwrap();
            assert_eq!(inner(&doc, para, control).common.height, 2564, "{label}");
            for bytes in [
                doc.export_hwp_native().unwrap(),
                doc.export_hwpx_native().unwrap(),
            ] {
                let saved = HwpDocument::from_bytes(&bytes).unwrap();
                let table = inner(&saved, para, control);
                assert!(table.cells.iter().all(|cell| cell.height == 282), "{label}");
                assert_eq!(table.common.height, 2564, "{label}");
            }
            for row in 0..2 {
                let path = [(control, 0, 0), (0, row, 0)];
                doc.insert_text_in_cell_by_path(0, para, &path, 0, "가나")
                    .unwrap();
                doc.apply_char_format_in_cell_by_path(0, para, &path, 0, 2, r#"{"fontSize":500}"#)
                    .unwrap();
            }
            let path = format!(
                r#"[{{"controlIndex":{control},"cellIndex":0,"cellParaIndex":0}},{{"controlIndex":0,"cellIndex":0,"cellParaIndex":0}}]"#
            );
            let boxes: Vec<serde_json::Value> = serde_json::from_str(
                &doc.get_table_cell_bboxes_by_path(0, para as u32, &path)
                    .unwrap(),
            )
            .unwrap();
            for cell in &boxes {
                let height = cell["h"].as_f64().unwrap() * 75.0;
                assert!((height - 782.0).abs() <= 20.0, "{label}: 행 높이 {height}");
            }
        }
    }
}

#[test]
fn a_new_inline_body_table_writes_only_its_padding() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let made: serde_json::Value = serde_json::from_str(
        &doc.create_table_ex_native(0, 0, 0, 2, 2, true, None, None)
            .unwrap(),
    )
    .unwrap();
    let para = made["paraIdx"].as_u64().unwrap() as usize;
    let control = made["controlIdx"].as_u64().unwrap() as usize;
    let Control::Table(table) = &doc.document().sections[0].paragraphs[para].controls[control]
    else {
        panic!("표");
    };
    assert!(table.cells.iter().all(|cell| cell.height == 282));
    assert_eq!(table.common.height, 2564);
}
