//! 글자처럼 취급한 개체가 놓인 줄은 본문 바닥을 넘으면 캡션까지 통째로 다음 쪽(단)으로 간다.
//!
//! 한/글이 저장한 줄이 기준이다. prism-1140100-201300006(`samples/issue8480`) s3 pi=564는 앞 줄 끝이
//! 22000이고 본문이 65764다. 그림(43465)만 이으면 들어가지만 캡션(2450)까지 이으면 2151이 넘쳐, 한/글은 그
//! 줄을 다음 쪽 맨 위에 두었다. 1480000-201900698 s4 pi=64의 그림은 50(0.7px)만 넘쳐도 다음 쪽이다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use rhwp::wasm_api::HwpDocument;
use serde_json::{json, Value};

const CAPTION: usize = 65534;
/// 새 문서(A4)의 본문 높이와 빈 문단 한 걸음.
const BODY: i32 = 65_766;
const BLANK: i32 = 1_600;

fn png() -> Vec<u8> {
    vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
        0x44, 0xAE, 0x42, 0x60, 0x82,
    ]
}

/// 빈 문단 `blank`개와 그 뒤 빈 문단 하나가 있는 새 문서.
fn blank_document(blank: usize) -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    for para in 0..blank {
        doc.split_paragraph_native(0, para, 0, None).unwrap();
    }
    doc
}

fn made(text: String) -> (usize, usize) {
    let made: Value = serde_json::from_str(&text).unwrap();
    (
        made["paraIdx"].as_u64().unwrap() as usize,
        made["controlIdx"].as_u64().unwrap() as usize,
    )
}

fn caption_props(direction: &str) -> String {
    json!({"hasCaption":true,"captionDirection":direction,"captionSpacing":850}).to_string()
}

fn add_picture(
    doc: &mut HwpDocument,
    para: usize,
    offset: usize,
    size: (u32, u32),
    caption: Option<&str>,
) -> usize {
    let (para, control) = made(
        doc.insert_picture_native(
            0,
            para,
            offset,
            &[],
            &png(),
            size.0,
            size.1,
            1,
            1,
            "png",
            "",
            None,
            None,
        )
        .unwrap(),
    );
    doc.set_picture_properties_native(0, para, control, r#"{"treatAsChar":true}"#)
        .unwrap();
    if let Some(direction) = caption {
        doc.set_picture_properties_native(0, para, control, &caption_props(direction))
            .unwrap();
        doc.insert_text_in_cell_native(0, para, control, CAPTION, 0, 0, "설명")
            .unwrap();
    }
    para
}

fn add_shape(doc: &mut HwpDocument, para: usize, wrap: &str, caption: Option<&str>) -> usize {
    let (para, control) = made(
        doc.create_shape_control(
            &json!({"sectionIdx":0,"paraIdx":para,"charOffset":0,"shapeType":"rectangle",
                "width":22500,"height":22500,"treatAsChar":true,"textWrap":wrap})
            .to_string(),
        )
        .unwrap(),
    );
    if let Some(direction) = caption {
        doc.set_shape_properties_native(0, para, control, &caption_props(direction))
            .unwrap();
    }
    para
}

/// 개체 줄의 높이(HWPUNIT).
fn line_height(doc: &HwpDocument, para: usize) -> i32 {
    doc.document().sections[0].paragraphs[para].line_segs[0].line_height
}

/// 쪽마다 그린 (종류, 위끝, 아래끝). 본문 위끝을 0으로 한다.
fn drawn(doc: &HwpDocument) -> Vec<Vec<(&'static str, f64, f64)>> {
    fn body(node: &RenderNode) -> Option<&RenderNode> {
        if matches!(node.node_type, RenderNodeType::Body { .. }) {
            return Some(node);
        }
        node.children.iter().find_map(body)
    }
    fn walk(node: &RenderNode, origin: f64, out: &mut Vec<(&'static str, f64, f64)>) {
        let kind = match &node.node_type {
            RenderNodeType::Image(_) => Some("그림"),
            RenderNodeType::Rectangle(_) => Some("도형"),
            RenderNodeType::Table(_) => Some("표"),
            RenderNodeType::Equation(_) => Some("수식"),
            RenderNodeType::TextRun(run) if !run.text.trim().is_empty() => Some("글"),
            _ => None,
        };
        if let Some(kind) = kind {
            let top = node.bbox.y - origin;
            out.push((kind, top, top + node.bbox.height));
        }
        node.children
            .iter()
            .for_each(|child| walk(child, origin, out));
    }
    (0..doc.page_count())
        .map(|page| {
            let tree = doc.build_page_render_tree(page).unwrap();
            let body = body(&tree.root).expect("본문");
            let mut out = Vec::new();
            walk(&tree.root, body.bbox.y, &mut out);
            out
        })
        .collect()
}

/// HWP와 HWPX로 저장해 다시 연 문서.
fn reopened(doc: &HwpDocument) -> [HwpDocument; 2] {
    [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ]
    .map(|bytes| HwpDocument::from_bytes(&bytes).unwrap())
}

/// 앞에 빈 문단 `blank`개가 있을 때 개체 줄이 놓일 쪽에 모두 그려지고 본문을 넘지 않는다.
fn assert_moves_whole(doc: &HwpDocument, blank: usize, para: usize, object: &str, name: &str) {
    let fits = blank as i32 * BLANK + line_height(doc, para) <= BODY;
    let [hwp, hwpx] = reopened(doc);
    for (when, doc) in [("편집 화면", doc), ("HWP", &hwp), ("HWPX", &hwpx)] {
        let pages = drawn(doc);
        assert_eq!(pages.len(), if fits { 1 } else { 2 }, "{name} {when} 쪽수");
        let last = pages.last().unwrap();
        assert!(
            last.iter().any(|(kind, _, _)| *kind == object),
            "{name} {when}: {pages:?}"
        );
        if !fits {
            assert!(pages[0].is_empty(), "{name} {when}: {pages:?}");
        }
        for (kind, top, bottom) in last {
            assert!(
                *top >= -0.5 && *bottom <= f64::from(BODY) / 75.0 + 0.5,
                "{name} {when}: {kind} {top:.1}..{bottom:.1}"
            );
        }
    }
}

#[test]
fn inline_picture_moves_with_its_caption() {
    for caption in [
        None,
        Some("Bottom"),
        Some("Top"),
        Some("Left"),
        Some("Right"),
    ] {
        for blank in [25, 26, 27, 28] {
            let mut doc = blank_document(blank);
            let para = add_picture(&mut doc, blank, 0, (22_500, 22_500), caption);
            // 위·아래 캡션은 줄을 간격 850 + 한 줄 1000만큼 높이고, 옆 캡션은 높이지 않는다.
            let room = if matches!(caption, Some("Top" | "Bottom")) {
                1_850
            } else {
                0
            };
            assert_eq!(line_height(&doc, para), 22_500 + room, "{caption:?}");
            assert_moves_whole(&doc, blank, para, "그림", &format!("{caption:?} {blank}"));
        }
    }
}

#[test]
fn inline_shape_moves_with_its_caption() {
    for wrap in ["TopAndBottom", "Square", "InFrontOfText"] {
        for caption in [None, Some("Bottom"), Some("Top"), Some("Left")] {
            for blank in [25, 26, 28] {
                let mut doc = blank_document(blank);
                let para = add_shape(&mut doc, blank, wrap, caption);
                let name = format!("{wrap} {caption:?} {blank}");
                assert_moves_whole(&doc, blank, para, "도형", &name);
            }
        }
    }
}

#[test]
fn inline_objects_and_text_sharing_a_line_move_together() {
    for blank in [25, 26, 28] {
        // 캡션 있는 그림 둘이 한 줄에 놓인다.
        let mut doc = blank_document(blank);
        add_picture(&mut doc, blank, 0, (15_000, 12_000), Some("Bottom"));
        let para = add_picture(&mut doc, blank, 1, (15_000, 22_500), Some("Bottom"));
        assert_moves_whole(&doc, blank, para, "그림", &format!("둘 {blank}"));
        // 글 옆의 그림.
        let mut doc = blank_document(blank);
        doc.insert_text_native(0, blank, 0, "앞글 뒤글").unwrap();
        let para = add_picture(&mut doc, blank, 3, (22_500, 22_500), Some("Bottom"));
        assert_moves_whole(&doc, blank, para, "그림", &format!("글 옆 {blank}"));
    }
}

#[test]
fn inline_picture_taller_than_a_page_is_drawn_once() {
    let mut doc = blank_document(3);
    add_picture(&mut doc, 3, 0, (22_500, 70_000), Some("Bottom"));
    let pages = drawn(&doc);
    let pictures: Vec<usize> = pages
        .iter()
        .map(|page| page.iter().filter(|(kind, _, _)| *kind == "그림").count())
        .collect();
    assert_eq!(pictures, [0, 1], "{pages:?}");
}

#[test]
fn captioned_picture_as_tall_as_the_body_fills_one_page() {
    for blank in [0, 1, 3] {
        let mut doc = blank_document(blank);
        // 캡션이 줄을 1850 높여 줄 높이가 본문과 같다.
        let para = add_picture(&mut doc, blank, 0, (22_500, 63_916), Some("Bottom"));
        assert_eq!(line_height(&doc, para), BODY);
        assert_moves_whole(&doc, blank, para, "그림", &format!("본문 높이 {blank}"));
    }
}

/// 쪽 끝 개체는 본문 안에 저장됐어도, 위 문단에 단 각주가 그 자리를 차지하면 다음 쪽으로 간다.
#[test]
fn footnote_above_moves_the_page_end_object() {
    for object in [
        "그림",
        "캡션 그림",
        "TopAndBottom",
        "Square",
        "InFrontOfText",
    ] {
        // 22개면 개체 아래에 각주(33px)가 들어간다. 캡션이 있으면 25개, 없으면 한 줄 더 내려간 26개부터 들어가지 않는다.
        let full = if object == "캡션 그림" { 25 } else { 26 };
        for (blank, page) in [(22, 0), (full, 1)] {
            let mut doc = blank_document(blank);
            let kind = match object {
                "그림" | "캡션 그림" => {
                    let caption = (object == "캡션 그림").then_some("Bottom");
                    add_picture(&mut doc, blank, 0, (22_500, 22_500), caption);
                    "그림"
                }
                wrap => {
                    add_shape(&mut doc, blank, wrap, None);
                    "도형"
                }
            };
            let at = |doc: &HwpDocument| {
                drawn(doc)
                    .iter()
                    .position(|page| page.iter().any(|(drawn, _, _)| *drawn == kind))
            };
            assert_eq!(at(&doc), Some(0), "{object} {blank} 각주 전");
            doc.insert_footnote_native(0, 0, 0).unwrap();
            let [hwp, hwpx] = reopened(&doc);
            for (when, doc) in [("편집 화면", &doc), ("HWP", &hwp), ("HWPX", &hwpx)] {
                assert_eq!(at(doc), Some(page), "{object} {blank} {when}");
            }
        }
    }
}

#[test]
fn inline_captioned_picture_moves_to_the_next_column() {
    let mut doc = blank_document(28);
    doc.set_column_def_native(0, 2, 0, true, 2_268).unwrap();
    add_picture(&mut doc, 28, 0, (15_000, 22_500), Some("Bottom"));
    let pages = drawn(&doc);
    assert_eq!(pages.len(), 1);
    let (_, top, _) = pages[0]
        .iter()
        .find(|(kind, _, _)| *kind == "그림")
        .unwrap();
    assert!(top.abs() < 0.5, "{pages:?}");
}

#[test]
fn captioned_picture_in_a_cell_moves_with_its_table() {
    for blank in [25, 26, 28] {
        let mut doc = blank_document(blank);
        let (para, control) = made(doc.create_table_native(0, blank, 0, 1, 1).unwrap());
        doc.insert_picture_in_cell_native(
            0,
            para,
            0,
            &[(control, 0, 0)],
            &png(),
            22_500,
            22_500,
            1,
            1,
            "png",
            "",
            None,
            None,
        )
        .unwrap();
        let path = json!([{"controlIndex":control,"cellIndex":0,"cellParaIndex":0}]).to_string();
        for props in [
            r#"{"treatAsChar":true}"#.to_string(),
            caption_props("Bottom"),
        ] {
            doc.set_cell_picture_properties_by_path_native(0, para, &path, 0, &props)
                .unwrap();
        }
        // 칸은 그림 줄 24350에 위·아래 안쪽 여백을 더한다. 26개부터 본문을 넘는다.
        let page = drawn(&doc)
            .iter()
            .position(|page| page.iter().any(|(kind, _, _)| *kind == "그림"));
        assert_eq!(page, Some(usize::from(blank > 25)), "{blank}");
    }
}
