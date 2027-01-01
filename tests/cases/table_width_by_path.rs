//! 표 속성의 `tableWidth`. 칸 안 표와 머리말 표도 본문 표처럼 셀 너비를 두고 표 전체 너비만 적는다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::table::Table;

/// 가장 깊은 표. 바깥 표, 머리말은 지나간다.
fn innermost(paragraphs: &[Paragraph]) -> Option<&Table> {
    paragraphs
        .iter()
        .flat_map(|p| &p.controls)
        .find_map(|control| match control {
            Control::Header(header) => innermost(&header.paragraphs),
            Control::Table(table) => (table
                .cells
                .iter()
                .find_map(|cell| innermost(&cell.paragraphs)))
            .or(Some(table)),
            _ => None,
        })
}

/// 표 너비와 셀 너비들.
fn widths(core: &DocumentCore) -> (u32, Vec<u32>) {
    let table = innermost(&core.document().sections[0].paragraphs).expect("표");
    (
        table.common.width,
        table.cells.iter().map(|cell| cell.width).collect(),
    )
}

#[test]
fn table_width_is_stored_for_body_nested_and_header_tables() {
    for place in ["body", "nested", "header"] {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().unwrap();
        let (json, keys) = if place == "header" {
            let made = doc.create_header_footer_native(0, true, 0).unwrap();
            (made, ["paraIndex", "controlIndex"])
        } else {
            let made = doc.create_table_native(0, 0, 0, 1, 2).unwrap();
            (made, ["paraIdx", "controlIdx"])
        };
        let json: serde_json::Value = serde_json::from_str(&json).unwrap();
        let [host, control] = keys.map(|key| json[key].as_u64().unwrap() as usize);
        let mut path = vec![(control, 0, 0)];
        if place != "body" {
            doc.create_table_in_cell_by_path_native(
                0,
                host,
                &path,
                0,
                1,
                2,
                Some(&[3000, 3000]),
                None,
                true,
            )
            .unwrap();
            path.push((0, 0, 0));
        }
        doc.set_table_properties_by_path_native(0, host, &path, r#"{"cellSpacing":300}"#)
            .unwrap();
        let before = widths(&doc);

        for wrong in ["199", "-1", "2147483648", "\"넓게\""] {
            let json = format!(r#"{{"tableWidth":{wrong},"cellSpacing":0}}"#);
            assert!(
                doc.set_table_properties_by_path_native(0, host, &path, &json)
                    .is_err(),
                "{place} {wrong}"
            );
            assert_eq!(widths(&doc), before, "{place} {wrong}");
        }

        let snapshot = doc.save_snapshot_native();
        let expected = (before.0 + 1234, before.1.clone());
        let json = format!(r#"{{"tableWidth":{}}}"#, expected.0);
        doc.set_table_properties_by_path_native(0, host, &path, &json)
            .unwrap();
        assert_eq!(widths(&doc), expected, "{place}");
        for bytes in [
            doc.export_hwp_native().unwrap(),
            doc.export_hwpx_native().unwrap(),
        ] {
            let reopened = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(widths(&reopened), expected, "{place}");
        }
        doc.restore_snapshot_native(snapshot).unwrap();
        assert_eq!(widths(&doc), before, "{place}");
    }
}
