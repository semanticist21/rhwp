//! 셀 높이 편집은 행마다 다른 칸 너비와 표의 선언 너비를 바꾸지 않는다.
//! 모델·HWP 원본 헤더와 두 저장 형식의 속성 보존 계약만 검사한다.

use rhwp::model::control::Control;
use rhwp::model::table::Table;
use rhwp::wasm_api::HwpDocument;

fn table(doc: &HwpDocument, paragraph: usize) -> &Table {
    doc.document().sections[0].paragraphs[paragraph]
        .controls
        .iter()
        .find_map(|control| match control {
            Control::Table(table) => Some(table.as_ref()),
            _ => None,
        })
        .expect("표")
}

fn created_table() -> (HwpDocument, usize, usize) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let created: serde_json::Value =
        serde_json::from_str(&doc.create_table_native(0, 0, 0, 3, 2).unwrap()).unwrap();
    (
        doc,
        created["paraIdx"].as_u64().unwrap() as usize,
        created["controlIdx"].as_u64().unwrap() as usize,
    )
}

fn assert_widths(doc: &HwpDocument, paragraph: usize, width: u32, cells: &[u32]) {
    let table = table(doc, paragraph);
    assert_eq!(table.common.width, width, "높이 편집은 표 너비를 보존한다");
    assert_eq!(
        table
            .cells
            .iter()
            .map(|cell| cell.width)
            .collect::<Vec<_>>(),
        cells,
        "모든 행의 칸 너비를 보존한다"
    );
    // HWP CommonObjAttr에서 너비는 12..16바이트다. HWPX는 원본 헤더가 없다.
    if let Some(raw_width) = table.raw_ctrl_data.get(12..16) {
        assert_eq!(u32::from_le_bytes(raw_width.try_into().unwrap()), width);
    }
}

#[test]
fn height_only_preserves_independent_row_widths_and_both_exports() {
    let (mut original, paragraph, control) = created_table();
    original
        .resize_table_cells(
            0,
            paragraph as u32,
            control as u32,
            r#"[{"cellIdx":2,"widthDelta":900},{"cellIdx":3,"widthDelta":-900}]"#,
        )
        .unwrap();
    let width = table(&original, paragraph).common.width;
    let cells: Vec<u32> = table(&original, paragraph)
        .cells
        .iter()
        .map(|cell| cell.width)
        .collect();
    assert_ne!(cells[0], cells[2], "가운데 행만 경계를 옮긴 표");

    for source in [
        original.export_hwp().unwrap(),
        original.export_hwpx().unwrap(),
    ] {
        let mut doc = HwpDocument::from_bytes(&source).unwrap();
        assert_widths(&doc, paragraph, width, &cells);
        let had_raw = !table(&doc, paragraph).raw_ctrl_data.is_empty();
        doc.set_cell_properties_native(0, paragraph, control, 0, r#"{"height":3000}"#)
            .unwrap();
        assert_widths(&doc, paragraph, width, &cells);
        assert_eq!(table(&doc, paragraph).cells[0].height, 3000);
        assert_eq!(!table(&doc, paragraph).raw_ctrl_data.is_empty(), had_raw);
        for bytes in [doc.export_hwp().unwrap(), doc.export_hwpx().unwrap()] {
            let reopened = HwpDocument::from_bytes(&bytes).unwrap();
            assert_widths(&reopened, paragraph, width, &cells);
            assert_eq!(table(&reopened, paragraph).cells[0].height, 3000);
        }
    }
}

#[test]
fn combined_width_and_height_edit_still_updates_the_declared_width() {
    let (mut doc, paragraph, control) = created_table();
    let width = table(&doc, paragraph).common.width;
    let cell_width = table(&doc, paragraph).cells[0].width;
    doc.set_cell_properties_native(
        0,
        paragraph,
        control,
        0,
        &format!(r#"{{"width":{},"height":3000}}"#, cell_width + 900),
    )
    .unwrap();
    assert_eq!(table(&doc, paragraph).common.width, width + 900);
    assert_eq!(table(&doc, paragraph).cells[0].width, cell_width + 900);
    assert_eq!(table(&doc, paragraph).cells[0].height, 3000);
}

/// 셀 높이를 정해도 저장 높이보다 내용으로 자란 다른 행을 그린 높이로 센다. 저장 셀 높이로 세면 표 높이가
/// 그린 행보다 작아져 다음 조판이 마지막 행을 깎고, 이어서 정할 때마다 표 높이가 어긋난다.
#[test]
fn setting_a_cell_height_counts_other_rows_as_drawn() {
    for merged_from in [None, Some(0), Some(1)] {
        let (mut doc, paragraph, control) = created_table();
        if let Some(row) = merged_from {
            doc.merge_table_cells_native(0, paragraph, control, row, 1, row + 1, 1)
                .unwrap();
        }
        let line = table(&doc, paragraph).common.height / 3;
        let stored: Vec<u32> = table(&doc, paragraph)
            .cells
            .iter()
            .map(|cell| cell.height)
            .collect();
        assert!(stored[0] < line, "새 표의 행은 저장 높이보다 크게 그린다");
        for height in [3000, 5000, 2000] {
            doc.set_cell_properties_native(
                0,
                paragraph,
                control,
                0,
                &format!(r#"{{"height":{height}}}"#),
            )
            .unwrap();
            let table = table(&doc, paragraph);
            let total = i64::from(table.common.height);
            let expected = i64::from(height + line * 2);
            assert!(
                (total - expected).abs() <= 30,
                "merged {merged_from:?} height {height}: {total} != {expected}"
            );
            // 다른 셀의 저장 높이는 그대로다.
            assert!(table
                .cells
                .iter()
                .zip(&stored)
                .skip(1)
                .all(|(cell, height)| cell.height == *height));
        }
    }
}

/// 여러 셀의 높이를 한 번에 값으로 정하면 표 높이는 정한 행 높이의 합이다. 내용으로 자란 새 표의 행 높이가
/// 여유분으로 남지 않고, 이미 키운 행을 다시 줄여도 옛 높이가 남지 않는다.
#[test]
fn resizing_cells_to_given_heights_sets_the_table_height() {
    let (mut doc, paragraph, control) = created_table();
    let line = table(&doc, paragraph).common.height / 3;
    for rows in [
        [1282_u32, 2564, 5000],
        [4000, 1500, 3000],
        [2000, 1500, 9000],
    ] {
        let updates: Vec<_> = (0..6)
            .map(|cell| serde_json::json!({ "cellIdx": cell, "height": rows[cell / 2] }))
            .collect();
        doc.resize_table_cells(
            0,
            paragraph as u32,
            control as u32,
            &serde_json::to_string(&updates).unwrap(),
        )
        .unwrap();
        let table = table(&doc, paragraph);
        assert_eq!(table.common.height, rows.iter().sum::<u32>());
        for (cell, value) in table.cells.iter().enumerate() {
            assert_eq!(value.height, rows[cell / 2]);
        }
    }

    // 정하지 않은 행은 그린 높이로 센다.
    let (mut doc, paragraph, control) = created_table();
    doc.resize_table_cells(
        0,
        paragraph as u32,
        control as u32,
        r#"[{"cellIdx":2,"height":6000},{"cellIdx":3,"height":6000}]"#,
    )
    .unwrap();
    let total = i64::from(table(&doc, paragraph).common.height);
    assert!((total - i64::from(6000 + line * 2)).abs() <= 30, "{total}");
}

/// 줄이기 전에 내용 높이를 재려고 한 행을 잠깐 최소로 적으면 병합 셀이 다음 행을 늘려 그린다. 이어서 두 행의
/// 높이를 함께 정할 때 값이 그대로인 행도 정한 높이로 센다.
#[test]
fn a_row_given_its_own_height_again_is_not_counted_as_drawn() {
    let (mut doc, paragraph, control) = created_table();
    doc.merge_table_cells_native(0, paragraph, control, 1, 1, 2, 1)
        .unwrap();
    let merged = table(&doc, paragraph)
        .cells
        .iter()
        .position(|cell| cell.row_span == 2)
        .unwrap();
    let cell_at = |row: u16| {
        table(&doc, paragraph)
            .cells
            .iter()
            .position(|cell| cell.row == row && cell.col == 0)
            .unwrap()
    };
    let (top, middle, last) = (cell_at(0), cell_at(1), cell_at(2));
    for [first, second, both] in [[2000, 3000, 5000], [200, 3400, 5000], [1600, 3400, 5000]] {
        let updates = serde_json::json!([
            { "cellIdx": top, "height": 1300 },
            { "cellIdx": middle, "height": first },
            { "cellIdx": last, "height": second },
            { "cellIdx": merged, "height": both },
        ]);
        doc.resize_table_cells(0, paragraph as u32, control as u32, &updates.to_string())
            .unwrap();
        assert_eq!(
            table(&doc, paragraph).common.height,
            6300,
            "{first} {second}"
        );
    }
}

/// 병합 셀과 그 첫 행의 높이를 함께 정해도 고치지 않은 마지막 행은 글줄 높이로 센다. 글보다 낮게 정한 행도
/// 표 높이에서는 글 높이로 센다.
#[test]
fn rows_never_count_below_their_text() {
    let (mut doc, paragraph, control) = created_table();
    let line = table(&doc, paragraph).common.height / 3;
    doc.merge_table_cells_native(0, paragraph, control, 0, 1, 1, 1)
        .unwrap();
    let merged = table(&doc, paragraph)
        .cells
        .iter()
        .position(|cell| cell.row_span == 2)
        .unwrap();
    for (first, both, expected) in [(3000, 3282, 3000 + line * 2), (300, 600, line * 3)] {
        let updates = serde_json::json!([
            { "cellIdx": 0, "height": first },
            { "cellIdx": merged, "height": both },
        ]);
        doc.resize_table_cells(0, paragraph as u32, control as u32, &updates.to_string())
            .unwrap();
        let total = i64::from(table(&doc, paragraph).common.height);
        assert!(
            (total - i64::from(expected)).abs() <= 30,
            "{first}: {total} != {expected}"
        );
    }
}

/// 줄 높이 조회는 셀에 적은 높이, 병합하지 않은 셀의 글, 병합 셀의 글로 필요한 높이를 나눠 준다.
#[test]
fn row_heights_separate_the_text_of_merged_cells() {
    let (mut doc, paragraph, control) = created_table();
    doc.merge_table_cells_native(0, paragraph, control, 0, 1, 1, 1)
        .unwrap();
    let merged = table(&doc, paragraph)
        .cells
        .iter()
        .position(|cell| cell.row_span == 2)
        .unwrap();
    let path = serde_json::json!([{ "controlIndex": control, "cellIndex": 0, "cellParaIndex": 0 }])
        .to_string();
    let rows = |doc: &HwpDocument| -> serde_json::Value {
        serde_json::from_str(
            &doc.get_table_row_heights_by_path_native(0, paragraph, &path)
                .unwrap(),
        )
        .unwrap()
    };
    let empty = rows(&doc);
    assert_eq!(empty["own"], empty["merged"]);
    for _ in 0..3 {
        doc.split_paragraph_in_cell_native(0, paragraph, control, merged, 0, 0, None)
            .unwrap();
    }
    let grown = rows(&doc);
    assert_eq!(grown["stored"], empty["stored"]);
    assert_eq!(grown["own"], empty["own"]);
    assert_eq!(grown["merged"][0], empty["merged"][0]);
    assert!(grown["merged"][1].as_u64() > empty["merged"][1].as_u64());
    assert_eq!(grown["merged"][2], empty["merged"][2]);
}
