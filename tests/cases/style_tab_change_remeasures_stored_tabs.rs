//! 스타일의 탭 정의를 바꾸면 그 스타일을 쓰는 저장 문단의 탭도 새 정의로 다시 잰다.
//! 저장 줄은 그대로 이어 쓰지만 탭의 저장 폭은 옛 모양으로 잰 값이라 따르지 않는다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::wasm_api::HwpDocument;
use serde_json::Value;

fn tab_advance(doc: &HwpDocument) -> f64 {
    let x = |offset| {
        let rect: Value =
            serde_json::from_str(&doc.get_cursor_rect(0, 0, offset).unwrap()).unwrap();
        rect["x"].as_f64().unwrap()
    };
    x(2) - x(0)
}

#[test]
fn style_tab_change_remeasures_stored_tabs() {
    let mut blank = HwpDocument::create_empty();
    blank.create_blank_document().unwrap();
    blank.insert_text(0, 0, 0, "A\tB").unwrap();
    // 저장본은 탭의 전진 폭을 문단에 적는다.
    let mut doc = HwpDocument::new(&blank.export_hwp().unwrap()).unwrap();
    let before = tab_advance(&doc);

    assert!(doc.update_style_shapes(
        0,
        "{}",
        r#"{"tabStops":[{"position":30000,"type":0,"fill":0}]}"#
    ));
    let after = tab_advance(&doc);
    assert!(
        after > before + 100.0,
        "탭이 새 정의(30000 HWPUNIT) 자리로 가야 한다: {before} → {after}"
    );
    // 저장하고 다시 열어도 같은 자리다.
    let reopened = HwpDocument::new(&doc.export_hwp().unwrap()).unwrap();
    assert!((tab_advance(&reopened) - after).abs() < 0.5);
}
