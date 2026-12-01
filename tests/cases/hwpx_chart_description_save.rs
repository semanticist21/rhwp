//! HWPX 차트(`hp:chart`) 재방출이 설명(`hp:shapeComment`)을 쓰지 않아 저장 뒤 사라졌다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::shape::ShapeObject;

fn chart_description(core: &DocumentCore) -> String {
    core.document().sections[0]
        .paragraphs
        .iter()
        .flat_map(|p| &p.controls)
        .find_map(|c| match c {
            Control::Shape(s) => match s.as_ref() {
                ShapeObject::Ole(o) => Some(o.common.description.clone()),
                _ => None,
            },
            _ => None,
        })
        .expect("차트")
}

#[test]
fn hwpx_chart_description_survives_hwpx_save() {
    let path = format!(
        "{}/tests/fixtures/hancom_chart_insert/rchart-body.hwpx",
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
                .position(|c| matches!(c, Control::Shape(s) if matches!(s.as_ref(), ShapeObject::Ole(o) if o.chart_id_ref.is_some())))
                .map(|c| (p, c))
        })
        .expect("hp:chart 출신 차트");
    core.set_shape_properties_native(0, para, control, r#"{"description":"분기 매출"}"#)
        .unwrap();
    for bytes in [
        core.export_hwpx_native().unwrap(),
        core.export_hwp_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(chart_description(&reopened), "분기 매출");
    }
}
