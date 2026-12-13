//! 캡션 안 그림. 한컴 12.30은 그림·표 캡션 문단에도 그림을 넣는다.
//! - `insertPictureInCell`이 그림 캡션(셀 0)·표 캡션(셀 65534) 경로를 거절했다. 이제 주석처럼 그 문단에 글자처럼 넣는다.
//! - 캡션 조판은 자리차지 그림만 그려, 붙여 넣은 어울림·글 앞 그림이 보이지 않았다.
//! - 개체가 든 캡션도 캡션 간격을 바꾸면 그 개체가 함께 움직인다.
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

/// 쪽의 그림 노드 (x, y, 폭).
fn images(doc: &HwpDocument) -> Vec<(f64, f64, f64)> {
    fn walk(node: &RenderNode, out: &mut Vec<(f64, f64, f64)>) {
        if matches!(node.node_type, RenderNodeType::Image(_)) {
            out.push((node.bbox.x, node.bbox.y, node.bbox.width));
        }
        for child in &node.children {
            walk(child, out);
        }
    }
    let mut out = Vec::new();
    walk(&doc.build_page_render_tree(0).unwrap().root, &mut out);
    out
}

/// 캡션 그림(폭 40px로 넣은 작은 그림)의 자리.
fn caption_image(doc: &HwpDocument) -> (f64, f64) {
    let small: Vec<_> = images(doc).into_iter().filter(|i| i.2 < 50.0).collect();
    assert_eq!(small.len(), 1, "캡션 그림 하나: {:?}", images(doc));
    (small[0].0, small[0].1)
}

fn path(control: usize, cell: usize) -> String {
    format!(r#"[{{"controlIndex":{control},"cellIndex":{cell},"cellParaIndex":0}}]"#)
}

#[test]
fn picture_in_picture_caption_is_inserted_drawn_moved_and_saved() {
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
    doc.insert_picture_in_cell_native(
        0,
        0,
        2,
        &[(pc as usize, 0, 0)],
        &png(),
        3000,
        3000,
        1,
        1,
        "png",
        "",
        None,
        None,
    )
    .unwrap();
    let (x, y) = caption_image(&doc);
    let main = images(&doc).into_iter().find(|i| i.2 > 50.0).unwrap();
    assert!(
        y >= main.1 + 100.0,
        "캡션 그림은 그림 아래 캡션에: {y} {main:?}"
    );

    // 캡션 간격을 기본 3mm(850)에서 1000 넓히면 캡션 그림도 그만큼 내려간다(1000 HWPUNIT = 13.33px).
    doc.set_picture_properties(0, 0, pc, r#"{"hasCaption":true,"captionSpacing":1850}"#)
        .unwrap();
    let (moved_x, moved_y) = caption_image(&doc);
    assert!((moved_x - x).abs() < 0.5);
    assert!(moved_y > y + 5.0, "간격만큼 내려간다: {y} → {moved_y}");

    // 떠 있는 그림(어울림)으로 바꿔도 캡션 안에 그린다.
    doc.set_cell_picture_properties_by_path_native(
        0,
        0,
        &path(pc as usize, 0),
        0,
        r#"{"treatAsChar":false,"textWrap":"Square"}"#,
    )
    .unwrap();
    caption_image(&doc);

    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let reopened = HwpDocument::from_bytes(&bytes).unwrap();
        caption_image(&reopened);
    }
}

#[test]
fn picture_in_table_caption_is_inserted_and_drawn() {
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
    doc.insert_picture_in_cell_native(
        0,
        tp,
        0,
        &[(tc, 65534, 0)],
        &png(),
        3000,
        3000,
        1,
        1,
        "png",
        "",
        None,
        None,
    )
    .unwrap();
    caption_image(&doc);
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        caption_image(&HwpDocument::from_bytes(&bytes).unwrap());
    }
}

#[test]
fn caption_picture_keeps_its_outer_address_when_floated() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "가").unwrap();
    doc.split_paragraph_native(0, 0, 1, None).unwrap();
    doc.split_section_native(0, 1, 0).unwrap();
    doc.insert_text_native(1, 0, 0, "나").unwrap();
    doc.split_paragraph_native(1, 0, 1, None).unwrap();
    doc.insert_text_native(1, 1, 0, "본문").unwrap();
    let pic: serde_json::Value = serde_json::from_str(
        &doc.insert_picture(1, 1, 0, "", &png(), 9600, 9600, 1, 1, "png", "", None, None)
            .unwrap(),
    )
    .unwrap();
    let pc = pic["controlIdx"].as_u64().unwrap() as u32;
    doc.set_picture_properties(
        1, 1, pc,
        r#"{"treatAsChar":false,"horzOffset":3000,"vertOffset":5000,"textWrap":"TopAndBottom","hasCaption":true,"captionDirection":"Bottom"}"#,
    ).unwrap();
    let address = path(pc as usize, 0);
    doc.insert_picture_in_cell_native(
        1,
        1,
        0,
        &[(pc as usize, 0, 0)],
        &png(),
        3000,
        3000,
        1,
        1,
        "png",
        "",
        None,
        None,
    )
    .unwrap();

    // 안쪽 그림도 캡션을 갖고 그 안에 작은 그림이 하나 더 있다.
    doc.set_cell_picture_properties_by_path_native(
        1,
        1,
        &address,
        0,
        r#"{"hasCaption":true,"captionDirection":"Bottom"}"#,
    )
    .unwrap();
    doc.insert_picture_in_cell_native(
        1,
        1,
        0,
        &[(pc as usize, 0, 0), (0, 0, 0)],
        &png(),
        1200,
        1200,
        1,
        1,
        "png",
        "",
        None,
        None,
    )
    .unwrap();

    let check = |doc: &HwpDocument, inline: bool| {
        let props: serde_json::Value = serde_json::from_str(
            &doc.get_cell_picture_properties_by_path_native(1, 1, &address, 0)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(props["treatAsChar"], inline);
        let page: serde_json::Value =
            serde_json::from_str(&doc.get_page_control_layout(1).unwrap()).unwrap();
        let nested: Vec<_> = page["controls"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|c| c["type"] == "image" && c["cellPath"].is_array())
            .collect();
        assert_eq!(nested.len(), 2, "{nested:?}");
        let mut expected: serde_json::Value = serde_json::from_str(&address).unwrap();
        for _ in 0..2 {
            assert!(
                nested.iter().any(|image| image["secIdx"] == 1
                    && image["paraIdx"] == 1
                    && image["controlIdx"] == 0
                    && image["cellPath"] == expected),
                "{nested:?}"
            );
            expected
                .as_array_mut()
                .unwrap()
                .push(serde_json::json!({"controlIndex":0,"cellIndex":0,"cellParaIndex":0}));
        }
    };
    check(&doc, true);
    doc.set_cell_picture_properties_by_path_native(
        1,
        1,
        &address,
        0,
        r#"{"treatAsChar":false,"textWrap":"Square"}"#,
    )
    .unwrap();
    check(&doc, false);
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        check(&HwpDocument::from_bytes(&bytes).unwrap(), false);
    }
}
