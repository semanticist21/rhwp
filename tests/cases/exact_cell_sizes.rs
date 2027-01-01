//! 선을 그어 나눈 셀의 크기. 한글 2024는 나눈 값을 65HU까지 그대로 적는다(2027-01-01, 오른쪽·아래 조각).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::wasm_api::HwpDocument;

/// 첫 표의 셀마다 (너비, 높이).
fn sizes(core: &DocumentCore) -> Vec<(u32, u32)> {
    (core.document().sections[0].paragraphs.iter())
        .flat_map(|p| &p.controls)
        .find_map(|c| match c {
            Control::Table(table) => {
                Some(table.cells.iter().map(|c| (c.width, c.height)).collect())
            }
            _ => None,
        })
        .expect("표")
}

#[test]
fn exact_sizes_are_stored_as_given_and_survive_saving() {
    for (exact, small) in [(true, 65), (false, 200)] {
        let mut doc = HwpDocument::create_empty();
        doc.create_blank_document_native().unwrap();
        let made: serde_json::Value =
            serde_json::from_str(&doc.create_table_native(0, 0, 0, 2, 2).unwrap()).unwrap();
        let (para, control) = (
            made["paraIdx"].as_u64().unwrap() as u32,
            made["controlIdx"].as_u64().unwrap() as u32,
        );
        let width = sizes(&doc)[0].0;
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
        doc.resize_table_cells(0, para, control, &serde_json::json!(updates).to_string())
            .unwrap();
        let expected = [(2000, 1500), (small, 1500), (2000, small), (small, small)];
        assert_eq!(sizes(&doc), expected);
        for bytes in [
            doc.export_hwp_native().unwrap(),
            doc.export_hwpx_native().unwrap(),
        ] {
            assert_eq!(sizes(&DocumentCore::from_bytes(&bytes).unwrap()), expected);
        }
    }
}
