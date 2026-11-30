//! 캡션 안에 글자처럼 둔 그림의 캡션도 그리고 그 글에 캐럿을 둔다.
//!
//! 한컴 12.30 저장본: 3번 문단 떠 있는 그림의 캡션에 글자처럼 둔 그림이 있고, 그 그림도 아래 캡션을 가진다.
//! 머리말 그림에서는 같은 구조를 그렸지만 본문 그림 캡션에서는 속 그림을 찾지 못해 속 캡션을 그리지 않았다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::wasm_api::HwpDocument;

fn rect(json: &str) -> (f64, f64) {
    let v: serde_json::Value = serde_json::from_str(json).unwrap();
    (v["x"].as_f64().unwrap(), v["y"].as_f64().unwrap())
}

#[test]
fn caption_of_a_picture_inside_a_body_picture_caption_has_a_caret() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/caption_in_caption/picture-caption-in-caption.hwp");
    let doc = HwpDocument::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    let outer = r#"[{"controlIndex":0,"cellIndex":0,"cellParaIndex":0}]"#;
    let inner = r#"[{"controlIndex":0,"cellIndex":0,"cellParaIndex":0},{"controlIndex":0,"cellIndex":0,"cellParaIndex":0}]"#;
    let outer = rect(&doc.get_cursor_rect_by_path(0, 3, outer, 0).unwrap());
    let inner = rect(&doc.get_cursor_rect_by_path(0, 3, inner, 0).unwrap());
    // 속 캡션은 바깥 캡션 줄의 그림 아래에 그린다.
    assert!(inner.1 > outer.1 + 50.0, "{outer:?} {inner:?}");
    let hit: serde_json::Value = serde_json::from_str(
        &doc.hit_test_native(0, inner.0 + 2.0, inner.1 + 6.0)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(hit["parentParaIndex"].as_u64(), Some(3), "{hit}");
    assert_eq!(hit["cellPath"].as_array().map(Vec::len), Some(2), "{hit}");
}
