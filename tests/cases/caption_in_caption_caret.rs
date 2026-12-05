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
    let after_picture = rect(&doc.get_cursor_rect_by_path(0, 3, outer, 1).unwrap());
    let outer = rect(&doc.get_cursor_rect_by_path(0, 3, outer, 0).unwrap());
    assert!(
        after_picture.0 > outer.0 + 50.0,
        "{outer:?} {after_picture:?}"
    );
    assert!(
        (after_picture.1 - outer.1).abs() < 0.5,
        "{outer:?} {after_picture:?}"
    );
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

fn open(name: &str) -> HwpDocument {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/caption_in_caption")
        .join(name);
    HwpDocument::from_bytes(&std::fs::read(path).unwrap()).unwrap()
}

/// 속 캡션 첫 자리의 캐럿과, 그 자리를 누르면 닿는 경로.
fn caret_and_hit(doc: &HwpDocument, path: &str) -> ((f64, f64), serde_json::Value) {
    let at = rect(&doc.get_cursor_rect_by_path(0, 3, path, 0).unwrap());
    let hit: serde_json::Value =
        serde_json::from_str(&doc.hit_test_native(0, at.0 + 2.0, at.1 + 6.0).unwrap()).unwrap();
    (at, hit["cellPath"].clone())
}

const INNER_PICTURE: &str = r#"[{"controlIndex":0,"cellIndex":0,"cellParaIndex":0},{"controlIndex":0,"cellIndex":0,"cellParaIndex":0}]"#;

#[test]
fn top_left_right_captions_of_a_picture_inside_a_caption_have_carets() {
    // 한컴 12.30 저장본: 바깥 캡션 안 그림의 캡션 방향만 다르다. 기준은 아래 캡션이다.
    let bottom_doc = open("picture-caption-in-caption.hwp");
    let (bottom, _) = caret_and_hit(&bottom_doc, INNER_PICTURE);
    let outer = r#"[{"controlIndex":0,"cellIndex":0,"cellParaIndex":0}]"#;
    let check_outer = |doc: &HwpDocument, name: &str| {
        let caret = |offset| {
            let json = doc.get_cursor_rect_by_path(0, 3, outer, offset).unwrap();
            serde_json::from_str::<serde_json::Value>(&json).unwrap()
        };
        let before = caret(0);
        let after = caret(1);
        // 네 문서 모두 개체 앞은 같은 왼쪽 끝이고, 앞뒤 캐럿은 같은 글줄을 채운다.
        assert!(
            (before["x"].as_f64().unwrap() - bottom.0).abs() < 0.5,
            "{name}: {before}"
        );
        assert_eq!(before["y"], after["y"], "{name}: {before} {after}");
        assert_eq!(
            before["height"], after["height"],
            "{name}: {before} {after}"
        );
    };
    check_outer(&bottom_doc, "bottom");
    for (name, check) in [
        // 위 캡션은 그림 위(바깥 캡션 줄 위끝), 왼쪽·오른쪽 캡션은 그림 옆 위끝에 둔다.
        (
            "picture-caption-top-in-caption.hwp",
            (|at: (f64, f64), b: (f64, f64)| at.1 < b.1 - 50.0) as fn(_, _) -> bool,
        ),
        ("picture-caption-left-in-caption.hwp", |at, b| {
            at.1 < b.1 - 50.0 && (at.0 - b.0).abs() < 5.0
        }),
        ("picture-caption-right-in-caption.hwp", |at, b| {
            at.1 < b.1 - 50.0 && at.0 > b.0 + 50.0
        }),
    ] {
        let doc = open(name);
        check_outer(&doc, name);
        let (at, hit) = caret_and_hit(&doc, INNER_PICTURE);
        assert!(check(at, bottom), "{name}: {at:?} {bottom:?}");
        assert_eq!(hit.as_array().map(Vec::len), Some(2), "{name}: {hit}");
    }
}

#[test]
fn caption_of_a_table_inside_a_caption_keeps_the_table_when_edited() {
    // 한컴 12.30 저장본: 바깥 캡션 둘째 문단에 글자처럼 둔 표가 있고 그 표가 아래 캡션을 가진다.
    let path = r#"[{"controlIndex":0,"cellIndex":0,"cellParaIndex":1},{"controlIndex":0,"cellIndex":65534,"cellParaIndex":0}]"#;
    let mut doc = open("table-caption-in-caption.hwp");
    let (before, hit) = caret_and_hit(&doc, path);
    assert_eq!(hit[1]["cellIndex"].as_u64(), Some(65534), "{hit}");
    doc.insert_text_in_cell_by_path(0, 3, &[(0, 0, 1), (0, 65534, 0)], 0, "속")
        .unwrap();
    // 캡션 높이를 표 높이로 세면 마지막 행이 늘어나 캡션이 내려갔다.
    let after = rect(&doc.get_cursor_rect_by_path(0, 3, path, 0).unwrap());
    assert!((after.1 - before.1).abs() < 0.5, "{before:?} {after:?}");
}

#[test]
fn caption_of_a_shape_inside_a_caption_is_drawn_with_a_caret() {
    // 한컴 12.30 저장본: 바깥 캡션 문단에 글자처럼 둔 사각형이 아래 캡션을 가진다.
    let doc = open("shape-caption-in-caption.hwp");
    let path = r#"[{"controlIndex":0,"cellIndex":0,"cellParaIndex":0},{"controlIndex":1,"cellIndex":65534,"cellParaIndex":0}]"#;
    let (_, hit) = caret_and_hit(&doc, path);
    assert_eq!(hit[1]["controlIndex"].as_u64(), Some(1), "{hit}");
    assert_eq!(hit[1]["cellIndex"].as_u64(), Some(65534), "{hit}");
}
