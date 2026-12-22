//! 셀 안 글자처럼 취급한 도형을 누르면 hitTest가 그 셀 문단의 자리를 돌려줘야 한다.
//!
//! 셀 문단 기준 글자 자리를 표를 품은 본문 문단 번호와 함께 돌려주면, 본문 문단 길이를 넘는
//! 자리가 캐럿이 되어 그 선택을 지울 때 엔진이 거절한다.

use std::path::Path;

use rhwp::wasm_api::HwpDocument;
use serde_json::{json, Value};

fn load(sample: &str) -> HwpDocument {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("samples")
        .join(sample);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    HwpDocument::from_bytes(&bytes).expect("parse sample")
}

fn hit(doc: &HwpDocument, page: u32, x: f64, y: f64) -> Value {
    serde_json::from_str(&doc.hit_test_native(page, x, y).expect("hit test")).expect("hit JSON")
}

#[test]
fn inline_shape_in_a_cell_returns_the_cell_paragraph_position() {
    // (문서, 쪽, 누른 자리, 표를 품은 본문 문단, 셀 경로, 셀 문단 안 자리)
    for (sample, page, x, y, host, step, offset) in [
        (
            "issue8441/156669499-tac-logo-line.hwpx",
            0,
            240.0,
            111.0,
            0,
            (2, 0, 0),
            2,
        ),
        (
            "issue5725/2921145_equation_ole.hwpx",
            0,
            240.0,
            247.0,
            2,
            (0, 3, 1),
            5,
        ),
        ("inner-table-01.hwp", 0, 510.0, 230.0, 0, (2, 5, 0), 1),
        (
            "issue7012/synth_cell_nested_float_lead_center.hwp",
            1,
            690.0,
            1000.0,
            7,
            (0, 5, 0),
            31,
        ),
    ] {
        let hit = hit(&load(sample), page, x, y);
        let (control, cell, para) = step;
        assert_eq!(hit["parentParaIndex"], host, "{sample}: {hit}");
        assert_eq!(hit["paragraphIndex"], para, "{sample}: {hit}");
        assert_eq!(hit["charOffset"], offset, "{sample}: {hit}");
        assert_eq!(
            hit["cellPath"],
            json!([{"controlIndex": control, "cellIndex": cell, "cellParaIndex": para}]),
            "{sample}: {hit}"
        );
        let length = load(sample)
            .get_cell_logical_length_by_path(0, host, &hit["cellPath"].to_string())
            .expect("cell paragraph length");
        assert!(offset <= length, "{sample}: {offset} > {length}");
    }
}

#[test]
fn caption_text_over_its_inline_picture_box_keeps_the_caption_position() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/caption_in_caption/picture-caption-top-in-caption.hwp");
    let doc = HwpDocument::from_bytes(&std::fs::read(path).expect("read fixture")).expect("parse");
    let layout: Value =
        serde_json::from_str(&doc.get_page_text_layout_native(0).expect("text layout"))
            .expect("layout JSON");
    let inner: Vec<_> = layout["runs"]
        .as_array()
        .expect("runs")
        .iter()
        .filter(|run| {
            // 3번 문단: 표 캡션 안에 글자처럼 취급한 그림과 그 그림의 캡션.
            run["parentParaIdx"] == 3
                && run["cellPath"]
                    .as_array()
                    .is_some_and(|path| path.len() == 2)
                && run["w"].as_f64().is_some_and(|w| w > 4.0)
        })
        .collect();
    assert!(!inner.is_empty(), "속 캡션 글이 있어야 한다: {layout}");
    for run in inner {
        let x = run["x"].as_f64().unwrap() + 2.0;
        let y = run["y"].as_f64().unwrap() + run["h"].as_f64().unwrap() / 2.0;
        let hit = hit(&doc, 0, x, y);
        assert_eq!(hit["cellPath"], run["cellPath"], "{run} -> {hit}");
    }
}
