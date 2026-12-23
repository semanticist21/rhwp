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

/// `쪽 영역 안으로 제한`과 가로·세로 기준을 바꿔 가며 머리말·꼬리말·본문 표의 첫 칸에 둔 높이 1600(그림
/// 1500)HU 개체. 도형·표는 안쪽 글 첫 글자가 이름이고, 그림은 폭 1500+100×차례가 이름이다.
fn named_objects(doc: &HwpDocument, pictures: bool) -> Vec<(char, i32, i32)> {
    fn first_letter(node: &RenderNode) -> Option<char> {
        if let RenderNodeType::TextRun(run) = &node.node_type {
            return run.text.trim().chars().next();
        }
        node.children.iter().find_map(first_letter)
    }
    fn walk(node: &RenderNode, pictures: bool, out: &mut Vec<(char, i32, i32)>) {
        let hu = |px: f64| (px * 75.0).round() as i32;
        let (x, y, width) = (hu(node.bbox.x), hu(node.bbox.y), hu(node.bbox.width));
        let name = match node.node_type {
            RenderNodeType::Image(_) if pictures => {
                char::from_u32('A' as u32 + ((width - 1450) / 100) as u32)
            }
            RenderNodeType::Rectangle(_) | RenderNodeType::Table(_) if width == 2400 => {
                first_letter(node)
            }
            _ => None,
        };
        out.extend(name.map(|name| (name, x, y)));
        node.children
            .iter()
            .for_each(|child| walk(child, pictures, out));
    }
    let mut out = Vec::new();
    walk(
        &doc.build_page_render_tree(0).unwrap().root,
        pictures,
        &mut out,
    );
    out
}

const SHAPES: &[u8] =
    include_bytes!("../fixtures/header_cell_page_objects/restricted-shapes-hancom.hwpx");
const TABLES: &[u8] =
    include_bytes!("../fixtures/header_cell_page_objects/restricted-tables-hancom.hwpx");
const PICTURES: &[u8] =
    include_bytes!("../fixtures/header_cell_page_objects/restricted-pictures-hancom.hwpx");

/// `names`의 개체가 머리말·꼬리말·본문 어디서나 한컴 인쇄 자리에 놓이는지 HWPX와 HWP로 본다.
fn assert_hancom_places(bytes: &[u8], names: &str) {
    let pictures = bytes == PICTURES;
    let hwpx = HwpDocument::from_bytes(bytes).unwrap();
    let hwp = HwpDocument::from_bytes(&hwpx.export_hwp_native().unwrap()).unwrap();
    for (format, doc) in [("HWPX", &hwpx), ("HWP", &hwp)] {
        let objects = named_objects(doc, pictures);
        let margin = (8504, 5668, 42520);
        let foot = (8504, 75682, 42520);
        // (영역, 종이 기준 틀, 쪽 기준 틀, 표를 둔 문단 위끝, 칸 위끝), 틀은 (왼쪽, 위, 폭)
        for (area, paper, page, host, cell_top) in [
            ("머리말", margin, margin, 5668, 5951),
            ("꼬리말", foot, foot, 75682, 75965),
            ("본문", (0, 0, 59528), (8504, 9920, 42520), 11520, 11803),
        ] {
            let body = area == "본문";
            let down = if body { 30000 } else { 1500 };
            let width = |name: char| match pictures {
                true => 1500 + 100 * (name as i32 - 'A' as i32),
                false => 2400,
            };
            let inside = cell_top + 1449;
            for (name, x, y) in [
                // 종이·쪽 기준은 제한을 켜도 칸이 아니라 쪽(머리말·꼬리말에서는 그 틀)에서 잰다.
                ('A', paper.0 + 1000, paper.1 + down),
                ('B', paper.0 + 4000, paper.1 + down),
                ('C', page.0 + 7000, page.1 + down + 3000),
                ('D', page.0 + 10000, page.1 + down + 3000),
                ('J', paper.0 + paper.2 - 1000 - width('J'), paper.1 + down),
                // 제한을 끈 문단 기준은 표를 둔 바깥 문단에서 내려온다.
                ('E', paper.0 + 13000, host + 500),
                ('H', page.0 + 22000, host + 500),
                // 제한을 켠 문단 기준은 종이 기준이 칸 상자, 쪽 기준이 칸 안쪽이다.
                ('F', 8787 + if body { 16000 } else { 3000 }, inside),
                ('G', 8787 + 510 + 6000, inside),
                ('K', 28787 - 1000 - width('K'), inside),
            ] {
                // 칸에 가둔 그림은 세로 가운데에 드는 높이가 1500이라 50HU 낮다.
                let y = y + if pictures && "FGK".contains(name) {
                    50
                } else {
                    0
                };
                assert!(
                    !names.contains(name)
                        || objects.iter().any(|object| object.0 == name
                            && (object.1 - x).abs() <= 20
                            && (object.2 - y).abs() <= 20),
                    "{format} {area} {name}는 ({x}, {y})에 놓인다: {objects:?}"
                );
            }
        }
    }
}

#[test]
fn unrestricted_cell_objects_drop_from_the_paragraph_that_holds_the_table() {
    assert_hancom_places(SHAPES, "EH");
}

#[test]
fn restricted_cell_objects_measure_paper_and_page_from_the_cell() {
    assert_hancom_places(SHAPES, "FGK");
    assert_hancom_places(PICTURES, "FGK");
}

#[test]
fn page_and_paper_relative_pictures_leave_the_cell() {
    assert_hancom_places(PICTURES, "ABCDJ");
}

#[test]
fn page_and_paper_relative_tables_leave_the_cell() {
    assert_hancom_places(TABLES, "ABCDEFGHJK");
}
