//! 문서 비교는 편집 가능한 경로가 없어도 원래 문단의 개체 속성을 견준다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::{model::control::Control, DocumentCore};
use serde_json::Value;

#[test]
fn table_cell_records_nested_equation_shape_and_picture() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    let table: Value =
        serde_json::from_str(&doc.create_table_native(0, 0, 0, 1, 1).unwrap()).unwrap();
    let host = table["paraIdx"].as_u64().unwrap() as usize;
    let ci = table["controlIdx"].as_u64().unwrap() as usize;
    let path = [(ci, 0, 0)];
    doc.insert_equation_by_path_native(0, host, &path, 0, "x over y", 900, 0)
        .unwrap();
    doc.create_shape_control_by_path_native(
        0,
        host,
        &path,
        0,
        (3400, 1300),
        (0, 0),
        true,
        "Square",
        "rectangle",
        (false, false),
        &[],
        None,
    )
    .unwrap();
    let png = include_bytes!("../fixtures/float_anchor_line/dot.png");
    doc.insert_picture_in_cell_native(
        0, host, 0, &path, png, 2400, 2400, 1, 1, "png", "", None, None,
    )
    .unwrap();
    let body = &doc.document().sections[0].paragraphs[host];
    let parent = doc.paragraph_objects_native(body).unwrap();
    let record = parent.iter().find(|o| o["kind"] == "table").unwrap();
    assert_eq!(record["rowCount"], 1);
    assert_eq!(record["colCount"], 1);
    let Control::Table(table) = &body.controls[ci] else {
        unreachable!()
    };
    let objects = doc
        .paragraph_objects_native(&table.cells[0].paragraphs[0])
        .unwrap();
    assert_eq!(objects.len(), 3);
    let get = |kind: &str| objects.iter().find(|o| o["kind"] == kind).unwrap();
    assert_eq!(get("equation")["properties"]["script"], "x over y");
    assert_eq!(get("shape")["properties"]["width"], 3400);
    assert_eq!(
        get("picture")["digest"],
        rhwp::paint::resources::resource_digest_hex(png)
    );
}
