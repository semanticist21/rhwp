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
    let mut core = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    core.convert_to_editable_native().unwrap();
    let pieces = |core: &DocumentCore| nested(core).2.cells[0].paragraphs[0].controls.len();
    let before = pieces(&core);
    for (json, changed) in [
        (r##"{"fillType":"solid","fillColor":"#ffff00"}"##, false),
        (
            r##"{"borderTop":{"type":1,"width":3,"color":"#ff0000"}}"##,
            true,
        ),
    ] {
        let (para, path, _) = nested(&core);
        let result = core
            .set_cell_properties_by_cell_path_native(0, para, &path, 0, json)
            .unwrap();
        let result: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_eq!(result["borderPaintChanged"], changed, "{json}");
        assert!(result["borderPaintUndoId"].is_null());
        assert_eq!(pieces(&core) != before, changed, "{json}");
    }
}
