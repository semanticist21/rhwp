//! 관계형 검사. 떠 있는 양식 개체를 다른 떠 있는 개체처럼 쪽 개체 목록에서 찾고, 공통 개체 속성으로 옮기고
//! 크기를 바꾸고 지우며, HWP·HWPX 저장 뒤에도 자리·크기가 남는지 본다. 쪽 좌표는 바꾸기 전후의 차이만 본다.
//! 주석 갱신: 2026-12-02T22:00:00+09:00 (Asia/Seoul).
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use serde_json::Value;

fn first_form(core: &DocumentCore) -> (usize, usize) {
    for (pi, para) in core.document().sections[0].paragraphs.iter().enumerate() {
        for (ci, control) in para.controls.iter().enumerate() {
            if matches!(control, Control::Form(_)) {
                return (pi, ci);
            }
        }
    }
    panic!("양식 개체가 없다");
}

/// 쪽 개체 목록에서 그 양식 항목.
fn layout_entry(core: &DocumentCore, para: usize, ci: usize) -> Option<Value> {
    let layout: Value =
        serde_json::from_str(&core.get_page_control_layout_native(0).unwrap()).unwrap();
    layout["controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| {
            c["type"] == "form" && c["paraIdx"] == para as u64 && c["controlIdx"] == ci as u64
        })
        .cloned()
}

fn props(core: &DocumentCore, para: usize, ci: usize) -> Value {
    serde_json::from_str(&core.get_form_object_layout_native(0, para, ci).unwrap()).unwrap()
}

#[test]
fn floating_form_is_listed_moved_resized_saved_and_deleted_like_other_objects() {
    let bytes = std::fs::read("samples/form-01.hwp").unwrap();
    let mut core = DocumentCore::from_bytes(&bytes).unwrap();
    let (para, ci) = first_form(&core);
    assert_eq!(props(&core, para, ci)["treatAsChar"], true);
    core.set_form_object_layout_native(
        0,
        para,
        ci,
        r#"{"treatAsChar":false,"horzRelTo":"Paper","vertRelTo":"Paper","horzAlign":"Left","vertAlign":"Top","horzOffset":20000,"vertOffset":30000,"textWrap":"InFrontOfText"}"#,
    )
    .unwrap();
    let before = layout_entry(&core, para, ci).expect("떠 있는 양식은 쪽 개체 목록에 든다");
    let width = props(&core, para, ci)["width"].as_u64().unwrap();

    // 1500 HWPUNIT(20px) 오른쪽으로 옮기고 너비를 750 늘린다.
    core.set_form_object_layout_native(
        0,
        para,
        ci,
        &format!(r#"{{"horzOffset":21500,"width":{}}}"#, width + 750),
    )
    .unwrap();
    let after = layout_entry(&core, para, ci).unwrap();
    let dx = after["x"].as_f64().unwrap() - before["x"].as_f64().unwrap();
    assert!((dx - 20.0).abs() < 0.6, "옮긴 거리 {dx}");
    let dw = after["w"].as_f64().unwrap() - before["w"].as_f64().unwrap();
    assert!((dw - 10.0).abs() < 0.6, "늘린 너비 {dw}");
    match &core.document().sections[0].paragraphs[para].controls[ci] {
        Control::Form(form) => assert_eq!(u64::from(form.width), width + 750),
        _ => panic!("양식"),
    }

    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        let saved = props(&reopened, para, ci);
        assert_eq!(saved["treatAsChar"], false);
        assert_eq!(saved["horzOffset"], 21500);
        assert_eq!(saved["vertOffset"], 30000);
        assert_eq!(saved["width"].as_u64().unwrap(), width + 750);
        assert!(layout_entry(&reopened, para, ci).is_some());
    }

    // HWPX에서 읽은 양식은 원래 앵커링 값을 속성으로 지닌다. 옮긴 자리가 그 값보다 앞서 저장돼야 한다.
    let mut hwpx = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    hwpx.set_form_object_layout_native(0, para, ci, r#"{"horzOffset":25000,"vertAlign":"Center"}"#)
        .unwrap();
    let again = DocumentCore::from_bytes(&hwpx.export_hwpx_native().unwrap()).unwrap();
    let saved = props(&again, para, ci);
    assert_eq!(saved["horzOffset"], 25000);
    assert_eq!(saved["vertAlign"], "Center");

    let forms = |core: &DocumentCore| {
        core.document().sections[0]
            .paragraphs
            .iter()
            .flat_map(|p| &p.controls)
            .filter(|c| matches!(c, Control::Form(_)))
            .count()
    };
    let count = forms(&core);
    core.delete_shape_control_native(0, para, ci)
        .expect("떠 있는 양식도 지운다");
    assert_eq!(forms(&core), count - 1);
}
