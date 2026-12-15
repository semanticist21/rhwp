//! 계약 — 글자·문단 모양 목록 밖 ID 를 가진 문서도 HWPX 로 저장된다.
//! 시각 측정: 해당 없음 — 저장 산출의 ID 와 엔진 진단만 견준다.
//!
//! HWPX·HML 읽기는 모양 목록 밖 charPrIDRef·paraPrIDRef 를 그대로 두고, 렌더러도 그 문서를
//! 그린다. 예전 직렬화기는 마지막 자기 검사("미등록 ID 참조 발견")로 저장 전체를 거절했다.
//! 이제 그 ID 를 기본 모양(0)으로 내려 쓰고 진단 한 줄만 남긴다.

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::{CharShapeRef, Paragraph};

fn table_cell_paragraph(core: &mut DocumentCore) -> &mut Paragraph {
    core.document_mut().sections[0]
        .paragraphs
        .iter_mut()
        .find_map(|paragraph| {
            paragraph
                .controls
                .iter_mut()
                .find_map(|control| match control {
                    Control::Table(table) => Some(&mut table.cells[0].paragraphs[0]),
                    _ => None,
                })
        })
        .expect("표 칸 문단")
}

#[test]
fn shape_ids_outside_the_lists_are_demoted_instead_of_refusing_the_save() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().expect("blank document");
    core.create_table_native(0, 0, 0, 1, 1).expect("1×1 표");
    let table_para = core.document().sections[0]
        .paragraphs
        .iter()
        .position(|p| p.controls.iter().any(|c| matches!(c, Control::Table(_))))
        .unwrap();
    let control = core.document().sections[0].paragraphs[table_para]
        .controls
        .iter()
        .position(|c| matches!(c, Control::Table(_)))
        .unwrap();
    core.insert_text_in_cell_native(0, table_para, control, 0, 0, 0, "칸 글")
        .unwrap();
    let char_id = core.document().doc_info.char_shapes.len() as u32 + 7;
    let para_id = core.document().doc_info.para_shapes.len() as u16 + 7;
    let cell = table_cell_paragraph(&mut core);
    cell.char_shapes = vec![CharShapeRef {
        start_pos: 0,
        char_shape_id: char_id,
    }];
    cell.para_shape_id = para_id;
    core.take_diagnostics();

    let bytes = core
        .export_hwpx_native()
        .unwrap_or_else(|error| panic!("모양 목록 밖 ID 로 저장이 거절되었다: {error}"));
    let diagnostics = core.take_diagnostics();
    assert!(
        diagnostics.contains(&format!(
            "hwpx-unresolved-ref kind=charPr count=1 ids={char_id}"
        )),
        "{diagnostics:?}"
    );
    assert!(
        diagnostics.contains(&format!(
            "hwpx-unresolved-ref kind=paraPr count=1 ids={para_id}"
        )),
        "{diagnostics:?}"
    );

    let mut reopened = DocumentCore::from_bytes(&bytes).expect("저장한 HWPX 다시 열기");
    let char_count = reopened.document().doc_info.char_shapes.len() as u32;
    let para_count = reopened.document().doc_info.para_shapes.len() as u16;
    let cell = table_cell_paragraph(&mut reopened);
    assert_eq!(cell.text, "칸 글");
    assert!(cell.para_shape_id < para_count, "문단 모양은 목록 안 ID 다");
    assert!(
        cell.char_shapes
            .iter()
            .all(|cs| cs.char_shape_id < char_count),
        "글자 모양은 목록 안 ID 다: {:?}",
        cell.char_shapes
    );
}

#[test]
fn a_clean_document_saves_without_diagnostics() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().expect("blank document");
    core.create_table_native(0, 0, 0, 1, 1).expect("1×1 표");
    core.take_diagnostics();
    core.export_hwpx_native().expect("HWPX 저장");
    assert_eq!(core.take_diagnostics(), Vec::<String>::new());
}
