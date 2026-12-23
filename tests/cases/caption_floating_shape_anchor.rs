//! 캡션 문단에 띄운 도형(캡션 있음)을 한컴 12.30처럼 걸린 줄에 놓고 캡션 칸에서 자른다.
//!
//! 한컴 12.30 Mac 저장본(2026-12-23): 본문 3번 문단의 떠 있는 그림 캡션에 글 두 줄과, 문단 끝에
//! 걸린 떠 있는 사각형(아래 캡션)이 있다. 한컴 인쇄본에서 속 캡션 첫 줄은 바깥 캡션 첫 줄보다
//! 글 앞(세로 15mm의 1/10) 64.6pt, 어울림·자리차지(세로 0) 49.6pt 아래에 있다. 도형 위끝이
//! 둘째 줄 위끝 + 세로 오프셋이라는 뜻이다. 고치기 전에는 문단 첫 줄에 놓았다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::renderer::render_tree::RenderNode;
use rhwp::wasm_api::HwpDocument;

const OUTER: &str = r#"[{"controlIndex":0,"cellIndex":0,"cellParaIndex":0}]"#;

fn open(name: &str) -> HwpDocument {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/caption_in_caption")
        .join(name);
    HwpDocument::from_bytes(&std::fs::read(path).unwrap()).unwrap()
}

fn caret(doc: &HwpDocument, path: &str, offset: u32) -> (f64, f64) {
    let v: serde_json::Value =
        serde_json::from_str(&doc.get_cursor_rect_by_path(0, 3, path, offset).unwrap()).unwrap();
    (v["x"].as_f64().unwrap(), v["y"].as_f64().unwrap())
}

fn inner(control: usize) -> String {
    format!(
        r#"[{{"controlIndex":0,"cellIndex":0,"cellParaIndex":0}},{{"controlIndex":{control},"cellIndex":65534,"cellParaIndex":0}}]"#
    )
}

/// 속 캡션 첫 줄이 바깥 캡션 첫 줄보다 얼마나 아래인가(pt).
fn inner_caption_drop_pt(doc: &HwpDocument, control: usize) -> f64 {
    (caret(doc, &inner(control), 0).1 - caret(doc, OUTER, 0).1) * 0.75
}

fn clipped_right_of(node: &RenderNode, x: f64, found: &mut usize) {
    if node.paint_clip.is_some() && node.bbox.x + node.bbox.width > x {
        *found += 1;
    }
    for child in &node.children {
        clipped_right_of(child, x, found);
    }
}

#[test]
fn floating_shape_in_a_caption_sits_on_the_line_that_holds_it() {
    // 글 앞(가로 60pt·세로 15pt): 둘째 줄 위끝 16 + 15 + 도형 25 + 캡션 간격 8.5 = 64.5pt.
    let front = open("floating-shape-front.hwp");
    let drop = inner_caption_drop_pt(&front, 0);
    assert!((drop - 64.6).abs() < 0.6, "글 앞: {drop}");
    // 한컴은 캡션 칸(80~165pt) 밖으로 나간 도형과 그 캡션을 칸 오른쪽 끝에서 자른다.
    let mut clipped = 0;
    clipped_right_of(
        &front.build_page_render_tree(0).unwrap().root,
        165.5 / 0.75,
        &mut clipped,
    );
    assert!(clipped > 0, "캡션 칸 밖으로 나간 도형을 자르지 않았다");

    // 어울림(가로 20pt·세로 0): 글이 도형을 비켜 흘러 제어 문자가 셋째 줄로 밀려도 둘째 줄에 놓는다.
    let square = open("floating-shape-square.hwp");
    let drop = inner_caption_drop_pt(&square, 0);
    assert!((drop - 49.6).abs() < 0.6, "어울림: {drop}");

    // 자리차지(세로 0): 도형은 둘째 줄의 밀기 전 위끝에 놓고 둘째 줄 글은 도형과 그 캡션 아래다.
    let topbottom = open("floating-shape-topbottom.hwp");
    let drop = inner_caption_drop_pt(&topbottom, 0);
    assert!((drop - 49.6).abs() < 0.6, "자리차지: {drop}");
    let second_line = (caret(&topbottom, OUTER, 12).1 - caret(&topbottom, OUTER, 0).1) * 0.75;
    assert!(
        (second_line - 91.6).abs() < 0.6,
        "밀린 둘째 줄: {second_line}"
    );
}

#[test]
fn takes_place_shape_pushes_the_caption_line_that_holds_an_inline_picture() {
    // 한컴 12.30 저장본: 바깥 캡션 한 줄에 글자처럼 둔 그림과 자리차지 사각형(세로 15pt, 아래 캡션)이
    // 함께 있다. 한컴은 사각형을 캡션 위끝 + 15pt에 두고 그림 줄을 사각형과 그 캡션 아래(90.5pt)로 민다.
    let doc = open("floating-shape-beside-inline.hwp");
    let line = caret(&doc, OUTER, 0).1;
    let inner_caption = caret(&doc, &inner(1), 0).1;
    // 속 캡션 위끝(15 + 25 + 8.5 = 48.5pt)은 밀린 줄 위끝(90.5pt)보다 42pt 위다.
    let above = (line - inner_caption) * 0.75;
    assert!((above - 42.0).abs() < 0.6, "{above}");
}
