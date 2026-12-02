//! HWPX 차트를 손대지 않고 `export_hwp_native` 로 HWP 저장하면 어댑터를 건너뛰어, 차트가 HWP5 에
//! 없는 가상 저장소(60000+N)를 가리킨 채 저장됐다. 다시 열면 차트 자리가 비어 그려지지 않았다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::shape::ShapeObject;

fn chart_storage(core: &DocumentCore) -> u32 {
    core.document().sections[0]
        .paragraphs
        .iter()
        .flat_map(|p| &p.controls)
        .find_map(|c| match c {
            Control::Shape(s) => match s.as_ref() {
                ShapeObject::Ole(o) => Some(o.bin_data_id),
                _ => None,
            },
            _ => None,
        })
        .expect("차트")
}

#[test]
fn hwpx_chart_saved_as_hwp_draws_after_reopen() {
    let root = env!("CARGO_MANIFEST_DIR");
    for rel in [
        "tests/fixtures/hancom_chart_insert/rchart-body.hwpx",
        "samples/chart/세로막대형/묶은세로막대형.hwpx",
        "samples/chart/원형/2차원원형.hwpx",
    ] {
        let core =
            DocumentCore::from_bytes(&std::fs::read(format!("{root}/{rel}")).unwrap()).unwrap();
        let drawn = core.render_page_svg_native(0).unwrap();
        let chart_text = drawn.matches("<text").count();
        assert!(chart_text > 0, "{rel}: 원본 차트 글자");
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwp_with_adapter_snapshot().unwrap(),
        ] {
            let reopened = DocumentCore::from_bytes(&bytes).unwrap();
            // 차트는 DocInfo 에 등록된 실제 OLE 저장소를 가리킨다.
            let storage = chart_storage(&reopened);
            assert!(storage < 60000, "{rel}: 차트 저장소 {storage}");
            let doc = reopened.document();
            assert!(doc.doc_info.bin_data_list.len() >= storage as usize);
            let svg = reopened.render_page_svg_native(0).unwrap();
            assert_eq!(
                svg.matches("<text").count(),
                chart_text,
                "{rel}: 다시 연 차트"
            );
        }
    }
}

/// HWP 저장은 HWPX 차트를 대체 OLE 로 접는다. 그때 대체 OLE 를 통째로 써서, 앱에서 바꾼 바깥 차트의
/// 위치·크기·설명이 HWP 저장본에서 원본 값으로 돌아갔다.
#[test]
fn edited_hwpx_chart_keeps_its_changes_in_hwp() {
    let path = format!(
        "{}/samples/chart/세로막대형/묶은세로막대형.hwpx",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut core = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    let (para, control) = core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(p, para)| {
            para.controls
                .iter()
                .position(
                    |c| matches!(c, Control::Shape(s) if matches!(s.as_ref(), ShapeObject::Ole(_))),
                )
                .map(|c| (p, c))
        })
        .unwrap();
    core.set_shape_properties_native(
        0,
        para,
        control,
        r#"{"description":"분기 매출","width":20000,"height":12000,"horzOffset":3000}"#,
    )
    .unwrap();
    let reopened =
        DocumentCore::from_bytes(&core.export_hwp_with_adapter_snapshot().unwrap()).unwrap();
    let common = reopened.document().sections[0]
        .paragraphs
        .iter()
        .flat_map(|p| &p.controls)
        .find_map(|c| match c {
            Control::Shape(s) => match s.as_ref() {
                ShapeObject::Ole(o) => Some(o.common.clone()),
                _ => None,
            },
            _ => None,
        })
        .unwrap();
    assert_eq!(common.description, "분기 매출");
    assert_eq!((common.width, common.height), (20000, 12000));
    assert_eq!(common.horizontal_offset, 3000);
}
