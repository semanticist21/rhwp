//! 손상된 문서의 문단이 없는 문단 모양을 가리켜도 모양 번호를 다시 매길 수 있다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

#[test]
fn a_paragraph_with_a_missing_shape_takes_a_new_shape() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "본문").unwrap();
    core.create_table_native(0, 0, 2, 1, 1).unwrap();
    let (para, control) = core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(para, p)| {
            let at = p
                .controls
                .iter()
                .position(|c| matches!(c, Control::Table(_)));
            at.map(|control| (para, control))
        })
        .unwrap();

    let mut document = core.document().clone();
    let missing = document.doc_info.para_shapes.len() as u16;
    let host = &mut document.sections[0].paragraphs[para];
    host.para_shape_id = missing;
    let Control::Table(table) = &mut host.controls[control] else {
        unreachable!()
    };
    table.cells[0].paragraphs[0].para_shape_id = missing;
    core.set_document(document);

    core.set_para_shape_id_native(0, para, 0).unwrap();
    core.set_cell_para_shape_id_native(0, para, control, 0, 0, 0)
        .unwrap();
    let host = &core.document().sections[0].paragraphs[para];
    assert_eq!(host.para_shape_id, 0);
    let Control::Table(table) = &host.controls[control] else {
        unreachable!()
    };
    assert_eq!(table.cells[0].paragraphs[0].para_shape_id, 0);
}
