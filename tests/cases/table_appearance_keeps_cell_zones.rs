//! 하나의 셀처럼 지정한 범위(cellzone)가 있는 표도 한컴처럼 표 테두리·배경을 바꿀 수 있다.
//! 표 속성과 셀 제 모양을 바꿔도 범위와 그 테두리·배경 정의는 그대로 남고, 저장 뒤에도 같다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::model::table::Table;
use rhwp::wasm_api::HwpDocument;

fn table(doc: &HwpDocument, (para, ctrl): (usize, usize)) -> &Table {
    match &doc.document().sections[0].paragraphs[para].controls[ctrl] {
        Control::Table(table) => table,
        _ => panic!("표 컨트롤"),
    }
}

#[test]
fn table_and_cell_fills_keep_the_zone_and_its_fill() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().expect("빈 문서");
    let created: serde_json::Value =
        serde_json::from_str(&doc.create_table_native(0, 0, 0, 2, 2).expect("표")).unwrap();
    let at = (
        created["paraIdx"].as_u64().unwrap() as usize,
        created["controlIdx"].as_u64().unwrap() as usize,
    );
    doc.set_cell_zone_properties(
        0,
        at.0 as u32,
        at.1 as u32,
        0,
        0,
        1,
        1,
        r##"{"fillType":"solid","fillColor":"#336699"}"##,
    )
    .expect("범위 배경");
    let zones = |doc: &HwpDocument| {
        table(doc, at)
            .zones
            .iter()
            .map(|z| {
                (
                    z.start_row,
                    z.start_col,
                    z.end_row,
                    z.end_col,
                    z.border_fill_id,
                )
            })
            .collect::<Vec<_>>()
    };
    let before = zones(&doc);
    assert_eq!(before.len(), 1);
    let zone_fill = doc.document().doc_info.border_fills[usize::from(before[0].4) - 1].clone();
    doc.set_table_properties_native(
        0,
        at.0,
        at.1,
        r##"{"fillType":"solid","fillColor":"#102030"}"##,
    )
    .expect("표 배경");
    for cell in 0..4 {
        doc.set_cell_properties_native(
            0,
            at.0,
            at.1,
            cell,
            r##"{"fillType":"solid","fillColor":"#102030"}"##,
        )
        .expect("셀 배경");
    }
    assert_eq!(zones(&doc), before);
    let check = |doc: &HwpDocument, label: &str| {
        let zone = table(doc, at).zones[0].border_fill_id;
        assert_eq!(
            doc.document().doc_info.border_fills[usize::from(zone) - 1].fill,
            zone_fill.fill,
            "{label}: 범위 배경"
        );
        for cell in &table(doc, at).cells {
            assert_ne!(cell.border_fill_id, zone, "{label}: 셀은 제 모양을 쓴다");
        }
    };
    check(&doc, "편집");
    for bytes in [
        doc.export_hwp_native().expect("HWP"),
        doc.export_hwpx_native().expect("HWPX"),
    ] {
        check(&HwpDocument::from_bytes(&bytes).expect("다시 열기"), "저장");
    }
}
