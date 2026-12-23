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

/// 표의 행 높이(HWPUNIT). 행마다 첫 칸의 상자를 잰다.
fn drawn_rows(doc: &HwpDocument, para: usize, path: &[(usize, usize, usize)]) -> Vec<f64> {
    let path: Vec<_> = path
        .iter()
        .map(|&(control, cell, paragraph)| {
            serde_json::json!({"controlIndex": control, "cellIndex": cell, "cellParaIndex": paragraph})
        })
        .collect();
    let boxes: Vec<serde_json::Value> = serde_json::from_str(
        &doc.get_table_cell_bboxes_by_path(0, para as u32, &serde_json::to_string(&path).unwrap())
            .unwrap(),
    )
    .unwrap();
    boxes
        .iter()
        .filter(|cell| cell["col"] == 0)
        .map(|cell| cell["h"].as_f64().unwrap() * 75.0)
        .collect()
}

#[test]
fn a_height_set_on_a_cell_of_a_new_nested_table_is_the_height_it_is_drawn_with() {
    for inline in [false, true] {
        let mut doc = HwpDocument::create_empty();
        doc.create_blank_document_native().unwrap();
        let made: serde_json::Value =
            serde_json::from_str(&doc.create_table_native(0, 0, 0, 1, 1).unwrap()).unwrap();
        let para = made["paraIdx"].as_u64().unwrap() as usize;
        let control = made["controlIdx"].as_u64().unwrap() as usize;
        doc.create_table_in_cell_by_path_native(
            0,
            para,
            &[(control, 0, 0)],
            0,
            2,
            2,
            None,
            None,
            inline,
        )
        .unwrap();
        let path = [(control, 0, 0), (0, 0, 0)];
        // 칸에는 여백(282)만 적혀 있고 표 높이(2564)는 글줄을 담는다. 그 차이를 정한 높이에 더하지 않는다.
        for cell in [2, 3] {
            doc.set_cell_properties_by_cell_path_native(0, para, &path, cell, r#"{"height":1362}"#)
                .unwrap();
        }
        let check = |doc: &HwpDocument, step: &str| {
            let rows = drawn_rows(doc, para, &path);
            assert_eq!(rows.len(), 2, "{step} 글자처럼 {inline}");
            for (row, want) in rows.iter().zip([1282.0, 1362.0]) {
                assert!(
                    (row - want).abs() <= 20.0,
                    "{step} 글자처럼 {inline}: {rows:?}"
                );
            }
        };
        check(&doc, "정한 뒤");
        for bytes in [
            doc.export_hwp_native().unwrap(),
            doc.export_hwpx_native().unwrap(),
        ] {
            let mut saved = HwpDocument::from_bytes(&bytes).unwrap();
            check(&saved, "다시 열어");
            // 한컴이 저장한 표처럼 칸에 여백만 적힌 채 연 표도 같다.
            for cell in [0, 1] {
                saved
                    .set_cell_properties_by_cell_path_native(
                        0,
                        para,
                        &path,
                        cell,
                        r#"{"height":2000}"#,
                    )
                    .unwrap();
            }
            let rows = drawn_rows(&saved, para, &path);
            assert!(
                (rows[0] - 2000.0).abs() <= 20.0 && (rows[1] - 1362.0).abs() <= 20.0,
                "다시 정한 뒤 글자처럼 {inline}: {rows:?}"
            );
        }
    }
}
