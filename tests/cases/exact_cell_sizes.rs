//! 선을 그어 나눈 셀의 크기. 한글 2024는 나눈 값을 65HU까지 그대로 적는다(2027-01-01, 오른쪽·아래 조각).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::table::Table;
use rhwp::wasm_api::HwpDocument;

fn table_in(paragraphs: &[Paragraph]) -> &Table {
    (paragraphs.iter().flat_map(|p| &p.controls))
        .find_map(|c| match c {
            Control::Table(table) => Some(&**table),
            _ => None,
        })
        .expect("표")
}

/// 본문 표나 그 첫 셀 안 표의 셀마다 (너비, 높이).
fn sizes(core: &DocumentCore, nested: bool) -> Vec<(u32, u32)> {
    let mut table = table_in(&core.document().sections[0].paragraphs);
    if nested {
        table = table_in(&table.cells[0].paragraphs);
    }
    table.cells.iter().map(|c| (c.width, c.height)).collect()
}

fn index(json: &str, key: &str) -> u32 {
    let json: serde_json::Value = serde_json::from_str(json).unwrap();
    json[key].as_u64().unwrap_or_else(|| panic!("{json}")) as u32
}

#[test]
fn exact_sizes_are_stored_as_given_and_survive_saving() {
    for (nested, exact) in [(false, true), (false, false), (true, true), (true, false)] {
        let small = if exact { 65 } else { 200 };
        let mut doc = HwpDocument::create_empty();
        doc.create_blank_document_native().unwrap();
        let made = doc.create_table_native(0, 0, 0, 2, 2).unwrap();
        let (para, control) = (index(&made, "paraIdx"), index(&made, "controlIdx"));
        let step = |control: u32| serde_json::json!({ "controlIndex": control, "cellIndex": 0, "cellParaIndex": 0 });
        if nested {
            doc.create_table_in_cell_by_path(
                0,
                para,
                &serde_json::json!([step(control)]).to_string(),
                0,
                r#"{"rowCount":2,"colCount":2}"#,
            )
            .unwrap();
        }
        let width = sizes(&doc, nested)[0].0;
        let updates: Vec<_> = (0..4)
            .map(|cell| {
                let wide = if cell % 2 == 0 { 2000 } else { 65 };
                serde_json::json!({
                    "cellIdx": cell,
                    "widthDelta": wide - width as i32,
                    "height": if cell < 2 { 1500 } else { 65 },
                    "exact": exact,
                })
            })
            .collect();
        let updates = serde_json::json!(updates).to_string();
        if nested {
            let path = serde_json::json!([step(control), step(0)]).to_string();
            doc.resize_table_cells_by_path(0, para, &path, &updates)
                .unwrap();
        } else {
            doc.resize_table_cells(0, para, control, &updates).unwrap();
        }
        let expected = [(2000, 1500), (small, 1500), (2000, small), (small, small)];
        assert_eq!(sizes(&doc, nested), expected, "{nested} {exact}");
        for bytes in [
            doc.export_hwp_native().unwrap(),
            doc.export_hwpx_native().unwrap(),
        ] {
            let reopened = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(sizes(&reopened, nested), expected, "{nested} {exact}");
        }
    }
}
