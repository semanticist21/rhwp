//! 캡션 안 도형·글맵시·양식 개체. 한컴 12.30은 그림·표·도형 캡션 문단에도 개체를 넣는다.
//! 경로 삽입은 캡션 문단을 받았지만 캡션 조판이 그 안 도형을 그리지 않아 보이지 않았다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use rhwp::wasm_api::HwpDocument;

fn png() -> Vec<u8> {
    vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
        0x44, 0xAE, 0x42, 0x60, 0x82,
    ]
}

/// 쪽의 (종류, x, y, 폭, 높이).
fn nodes(doc: &HwpDocument) -> Vec<(&'static str, f64, f64, f64, f64)> {
    fn walk(node: &RenderNode, out: &mut Vec<(&'static str, f64, f64, f64, f64)>) {
        let kind = match node.node_type {
            RenderNodeType::Image(_) => Some("image"),
            RenderNodeType::Rectangle(_) => Some("rect"),
            RenderNodeType::Ellipse(_) => Some("ellipse"),
            _ => None,
        };
        if let Some(kind) = kind {
            out.push((
                kind,
                node.bbox.x,
                node.bbox.y,
                node.bbox.width,
                node.bbox.height,
            ));
        }
        for child in &node.children {
            walk(child, out);
        }
    }
    let mut out = Vec::new();
    walk(&doc.build_page_render_tree(0).unwrap().root, &mut out);
    out
}

fn path(control: usize, cell: usize) -> String {
    format!(r#"[{{"controlIndex":{control},"cellIndex":{cell},"cellParaIndex":0}}]"#)
}

/// 아래 캡션을 단 떠 있는 그림 하나가 든 문서와 그 그림 번호.
fn captioned_picture() -> (HwpDocument, usize) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "본문").unwrap();
    let pic: serde_json::Value = serde_json::from_str(
        &doc.insert_picture(0, 0, 0, "", &png(), 9600, 9600, 1, 1, "png", "", None, None)
            .unwrap(),
    )
    .unwrap();
    let pc = pic["controlIdx"].as_u64().unwrap() as u32;
    doc.set_picture_properties(
        0,
        0,
        pc,
        r#"{"treatAsChar":false,"horzOffset":3000,"vertOffset":5000,"textWrap":"TopAndBottom","hasCaption":true,"captionDirection":"Bottom"}"#,
    )
    .unwrap();
    doc.insert_text_in_cell_by_path_api(0, 0, &path(pc as usize, 0), 0, "캡션")
        .unwrap();
    (doc, pc as usize)
}

#[test]
fn ellipse_in_picture_caption_is_drawn_under_the_picture_and_saved() {
    let (mut doc, pc) = captioned_picture();
    let picture = nodes(&doc).into_iter().find(|n| n.0 == "image").unwrap();
    // 앱의 그리기 틀처럼 띄운 타원을 캡션 글 뒤에 넣는다.
    let result: serde_json::Value = serde_json::from_str(
        &doc.create_shape_control(&format!(
            r#"{{"sectionIdx":0,"paraIdx":0,"cellPath":{},"charOffset":2,"shapeType":"ellipse","width":2000,"height":1500,"horzOffset":4000,"vertOffset":4000,"treatAsChar":false,"textWrap":"InFrontOfText"}}"#,
            path(pc, 0)
        ))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(result["ok"], true, "{result}");
    let ellipse = |doc: &HwpDocument| {
        let found: Vec<_> = nodes(doc)
            .into_iter()
            .filter(|n| n.0 == "ellipse")
            .collect();
        assert_eq!(found.len(), 1, "캡션 타원 하나: {:?}", nodes(doc));
        found[0]
    };
    let e = ellipse(&doc);
    assert!(
        e.2 >= picture.2 + picture.4 - 0.5,
        "캡션 타원은 그림 아래 캡션 줄에 든다: {e:?} {picture:?}"
    );
    assert!((e.3 - 2000.0 / 75.0).abs() < 1.0, "타원 폭: {e:?}");

    // 캡션 안 개체 속성을 경로로 읽는다.
    let props: serde_json::Value = serde_json::from_str(
        &doc.get_cell_shape_properties_by_path(
            0,
            0,
            &path(pc, 0),
            result["controlIdx"].as_u64().unwrap() as u32,
        )
        .unwrap(),
    )
    .unwrap();
    assert_eq!(props["width"], 2000, "{props}");

    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let reopened = HwpDocument::from_bytes(&bytes).unwrap();
        let r = ellipse(&reopened);
        assert!(
            (r.1 - e.1).abs() < 1.0 && (r.2 - e.2).abs() < 1.0,
            "{r:?} {e:?}"
        );
    }
}

#[test]
fn rectangle_in_table_caption_is_drawn() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let table: serde_json::Value =
        serde_json::from_str(&doc.create_table(0, 0, 0, 2, 2).unwrap()).unwrap();
    let (tp, tc) = (
        table["paraIdx"].as_u64().unwrap() as usize,
        table["controlIdx"].as_u64().unwrap() as usize,
    );
    doc.set_table_properties_native(0, tp, tc, r#"{"hasCaption":true}"#)
        .unwrap();
    let result: serde_json::Value = serde_json::from_str(
        &doc.create_shape_control(&format!(
            r#"{{"sectionIdx":0,"paraIdx":{tp},"cellPath":{},"charOffset":0,"shapeType":"rectangle","width":2400,"height":1200,"treatAsChar":true}}"#,
            path(tc, 65534)
        ))
        .unwrap(),
    )
    .unwrap();
    assert_eq!(result["ok"], true, "{result}");
    let rects = |doc: &HwpDocument| {
        nodes(doc)
            .into_iter()
            .filter(|n| n.0 == "rect" && (n.3 - 2400.0 / 75.0).abs() < 1.0)
            .count()
    };
    assert_eq!(rects(&doc), 1, "{:?}", nodes(&doc));
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        assert_eq!(rects(&HwpDocument::from_bytes(&bytes).unwrap()), 1);
    }
}
