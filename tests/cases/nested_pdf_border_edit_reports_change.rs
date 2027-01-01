//! 셀 안 표의 PDF 테두리 그림을 셀 테두리로 바꾸면 되돌릴 번호가 없어도 그림이 바뀐 것을 알린다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::table::Table;

fn nested(core: &DocumentCore) -> (usize, Vec<(usize, usize, usize)>, &Table) {
    for (pi, para) in core.document().sections[0].paragraphs.iter().enumerate() {
        for (ci, control) in para.controls.iter().enumerate() {
            let Control::Table(outer) = control else {
                continue;
            };
            for (cell, value) in outer.cells.iter().enumerate() {
                for (cp, inner) in value.paragraphs.iter().enumerate() {
                    for (ic, control) in inner.controls.iter().enumerate() {
                        if let Control::Table(table) = control {
                            return (pi, vec![(ci, cell, cp), (ic, 0, 0)], table);
                        }
                    }
                }
            }
        }
    }
    panic!("셀 안 표가 없다");
}

#[test]
fn a_border_edit_of_a_nested_table_tells_whether_drawings_changed() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/pdf_cell_borders/pdf-nested-dash.hwp"
    );
    let mut original = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    original.convert_to_editable_native().unwrap();
    let pieces = |core: &DocumentCore| -> usize {
        let paragraphs = nested(core).2.cells.iter().flat_map(|c| &c.paragraphs);
        paragraphs.map(|p| p.controls.len()).sum()
    };
    let document = original.document().clone();
    let edit = |cell: usize, json: &str| {
        let mut core = DocumentCore::new_empty();
        core.set_document(document.clone());
        let before = pieces(&core);
        let (para, mut path, _) = nested(&core);
        path[1].1 = cell;
        // 소유가 확정되지 않은 바깥 변은 거절한다. 표는 그대로다.
        let result = core
            .set_cell_properties_by_cell_path_native(0, para, &path, cell, json)
            .ok()?;
        let result: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert!(result["borderPaintUndoId"].is_null());
        let changed = result["borderPaintChanged"].as_bool().unwrap();
        Some((changed, pieces(&core) != before))
    };
    let mut removed = 0;
    for cell in 0..nested(&original).2.cells.len() {
        let fill = r##"{"fillType":"solid","fillColor":"#ffff00"}"##;
        assert_eq!(edit(cell, fill), Some((false, false)), "{cell}");
        for side in ["borderLeft", "borderRight", "borderTop", "borderBottom"] {
            let line = format!(r##"{{"{side}":{{"type":1,"width":3,"color":"#ff0000"}}}}"##);
            if let Some((changed, fewer)) = edit(cell, &line) {
                assert!(changed || !fewer, "{cell} {side}");
                removed += usize::from(changed && fewer);
            }
        }
    }
    assert!(removed > 0, "그림을 걷은 변이 없다");
}
