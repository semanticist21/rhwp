//! 문단 띠 — 한/글 12.30 `입력 > 개체 > 문단 띠`가 넣는 사각형의 값과 문단에 따른 너비.
//! 근거: 한/글이 저장한 `문단띠로 사각형입니다.` 개체(너비 PARA 100%, 높이 300, 자리 차지,
//! 문단 기준 왼쪽 위, 선 없음, 검정 면)와 도움말 `insert/line.htm`(문단 왼쪽 여백부터 오른쪽 여백까지).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::wasm_api::HwpDocument;
use serde_json::Value;

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn with_band() -> (HwpDocument, usize) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "가나다").unwrap();
    let made = json(
        &doc.create_shape_control_native(
            0,
            0,
            0,
            42520,
            300,
            0,
            0,
            false,
            "TopAndBottom",
            "para-band",
            false,
            false,
            &[],
        )
        .unwrap(),
    );
    let control = made["controlIdx"].as_u64().unwrap() as usize;
    (doc, control)
}

fn frame(doc: &HwpDocument, control: usize) -> (f64, f64, f64) {
    let b = json(&doc.get_shape_bbox(0, 0, control as u32).unwrap());
    let at = |key: &str| b[key].as_f64().unwrap();
    (at("x"), at("width"), at("height"))
}

#[test]
fn para_band_spans_the_paragraph_between_its_margins() {
    let (mut doc, control) = with_band();
    let (x, width, height) = frame(&doc, control);
    assert!((height - 4.0).abs() < 0.2, "두께 300HU {height}");
    doc.apply_para_format_native(0, 0, r#"{"marginLeft":6000}"#)
        .unwrap();
    let (left_x, left_width, _) = frame(&doc, control);
    assert!(left_x > x + 10.0, "왼쪽 여백만큼 옮긴다 {x} {left_x}");
    assert!((x + width - left_x - left_width).abs() < 0.2);
    doc.apply_para_format_native(0, 0, r#"{"marginRight":6000}"#)
        .unwrap();
    let (both_x, both_width, _) = frame(&doc, control);
    assert!((both_x - left_x).abs() < 0.2);
    assert!((left_width - both_width - (left_x - x)).abs() < 0.2);
}

#[test]
fn para_band_keeps_hancom_values_in_both_formats() {
    let (doc, control) = with_band();
    let hwp = doc.export_hwp_native().unwrap();
    let hwpx = doc.export_hwpx_native().unwrap();
    for bytes in [hwp, hwpx] {
        let reopened = HwpDocument::from_bytes(&bytes).unwrap();
        let props = json(&reopened.get_shape_properties_native(0, 0, control).unwrap());
        for (key, value) in [
            ("width", Value::from(10000)),
            ("widthRelTo", Value::from("Para")),
            ("height", Value::from(300)),
            ("treatAsChar", Value::from(false)),
            ("textWrap", Value::from("TopAndBottom")),
            ("vertRelTo", Value::from("Para")),
            ("horzRelTo", Value::from("Para")),
            ("restrictInPage", Value::from(true)),
            ("allowOverlap", Value::from(false)),
            ("fillBgColor", Value::from(0)),
            ("description", Value::from("문단띠로 사각형입니다.")),
        ] {
            assert_eq!(props[key], value, "{key} {props}");
        }
        assert_eq!(frame(&reopened, control), frame(&doc, control));
    }
}

#[test]
fn new_width_makes_a_relative_width_fixed_and_can_be_restored() {
    let (mut doc, control) = with_band();
    let before = frame(&doc, control);
    doc.set_shape_properties_native(0, 0, control, r#"{"width":15000}"#)
        .unwrap();
    assert!((frame(&doc, control).1 - 200.0).abs() < 0.2);
    let props = json(&doc.get_shape_properties_native(0, 0, control).unwrap());
    assert!(props["widthRelTo"].is_null(), "{props}");
    doc.set_shape_properties_native(0, 0, control, r#"{"width":10000,"widthRelTo":"Para"}"#)
        .unwrap();
    assert_eq!(frame(&doc, control), before);
}
