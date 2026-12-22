//! 머리말·꼬리말 표의 칸 안에 든 쪽·종이 기준 개체는 머리말·꼬리말 바로 안의 개체처럼 그 틀에서 잰다.
//!
//! 표본은 한/글 12.30 Mac이 저장했고 기대 값은 같은 문서의 인쇄 PDF다(2026-12-23 맥미니). 머리말 틀은
//! (8504, 5668)에서 42520×4252, 꼬리말 틀은 (8504, 75682)에서 42520×4252 HU다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use rhwp::wasm_api::HwpDocument;

/// 상자마다 (안쪽 글, 왼쪽, 위쪽) HU. 그림은 글이 빈 문자열이다.
fn boxes(bytes: &[u8]) -> Vec<(String, i32, i32)> {
    fn text(node: &RenderNode, out: &mut String) {
        if let RenderNodeType::TextRun(run) = &node.node_type {
            out.push_str(&run.text);
        }
        node.children.iter().for_each(|child| text(child, out));
    }
    fn walk(node: &RenderNode, out: &mut Vec<(String, i32, i32)>) {
        let hu = |px: f64| (px * 75.0).round() as i32;
        if matches!(
            node.node_type,
            RenderNodeType::Rectangle(_) | RenderNodeType::Image(_)
        ) && hu(node.bbox.width) == 3000
        {
            let mut label = String::new();
            text(node, &mut label);
            out.push((label.trim().to_string(), hu(node.bbox.x), hu(node.bbox.y)));
        }
        node.children.iter().for_each(|child| walk(child, out));
    }
    let doc = HwpDocument::from_bytes(bytes).unwrap();
    let mut out = Vec::new();
    walk(&doc.build_page_render_tree(0).unwrap().root, &mut out);
    out
}

fn assert_box(boxes: &[(String, i32, i32)], format: &str, label: &str, x: i32, y: i32) {
    assert!(
        boxes
            .iter()
            .any(|b| b.0 == label && (b.1 - x).abs() <= 20 && (b.2 - y).abs() <= 20),
        "{format} {label:?}는 ({x}, {y})에 놓인다: {boxes:?}"
    );
}

#[test]
fn page_and_paper_relative_shapes_in_header_footer_cells_use_the_frame() {
    let source = include_bytes!("../fixtures/header_cell_page_objects/shapes-hancom.hwpx");
    let hwp = HwpDocument::from_bytes(source)
        .unwrap()
        .export_hwp_native()
        .unwrap();
    for (format, bytes) in [("HWPX", source.as_slice()), ("HWP", hwp.as_slice())] {
        let boxes = boxes(bytes);
        for (label, x, y) in [
            // 머리말: 종이 기준(쪽 영역 제한 끔·켬), 쪽 기준, 가운데 정렬
            ("A", 10504, 6668),
            ("B", 14504, 6668),
            ("C", 10504, 13668),
            ("D", 14504, 13668),
            ("F", 28264, 6794),
            // 꼬리말: 종이 기준, 쪽 기준, 오른쪽 아래 정렬
            ("G", 10504, 76682),
            ("H", 14504, 76682),
            ("I", 20504, 77682),
            ("J", 45024, 76934),
            // 본문 표의 칸은 종이와 본문 영역에서 그대로 잰다.
            ("K", 2000, 30000),
            ("L", 6000, 30000),
            ("M", 20504, 39920),
            ("N", 24504, 39920),
        ] {
            assert_box(&boxes, format, label, x, y);
        }
    }
}

#[test]
fn a_paper_relative_picture_in_a_header_cell_uses_the_frame() {
    let boxes = boxes(include_bytes!(
        "../fixtures/header_cell_page_objects/pictures-hancom.hwpx"
    ));
    assert_box(&boxes, "HWPX", "", 10504, 6668);
}
