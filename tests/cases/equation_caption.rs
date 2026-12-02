//! 수식 캡션. 한컴은 수식에도 캡션을 단다(HWP: CTRL_HEADER(eqed) 뒤 LIST_HEADER, HWPX: `hp:caption`).
//! 종전 모델에는 수식 캡션이 없어 HWPX 를 열면 캡션이 사라지고, HWP 도 구역을 고쳐 저장하면 사라졌다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use rhwp::wasm_api::HwpDocument;

/// 본문 첫 문단의 수식과 그 번호.
fn equation(doc: &HwpDocument) -> (usize, &rhwp::model::control::Equation) {
    doc.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .enumerate()
        .find_map(|(i, c)| match c {
            Control::Equation(eq) => Some((i, eq.as_ref())),
            _ => None,
        })
        .expect("수식")
}

fn caption_text(doc: &HwpDocument) -> Option<String> {
    let (_, eq) = equation(doc);
    Some(
        eq.caption
            .as_ref()?
            .paragraphs
            .iter()
            .map(|p| p.text.clone())
            .collect(),
    )
}

/// 쪽의 (종류, y, 높이): 수식 노드와 캡션 글줄.
fn nodes(doc: &HwpDocument) -> Vec<(&'static str, f64, f64, String)> {
    fn walk(node: &RenderNode, out: &mut Vec<(&'static str, f64, f64, String)>) {
        match &node.node_type {
            RenderNodeType::Equation(_) => {
                out.push(("eq", node.bbox.y, node.bbox.height, String::new()))
            }
            RenderNodeType::TextRun(run) => {
                out.push(("text", node.bbox.y, node.bbox.height, run.text.clone()))
            }
            _ => {}
        }
        for child in &node.children {
            walk(child, out);
        }
    }
    let mut out = Vec::new();
    walk(&doc.build_page_render_tree(0).unwrap().root, &mut out);
    out
}

/// 본문 "앞 " 뒤에 수식 하나를 넣고 캡션을 단 문서(다음 문단 "다음문단"). 캡션 글은 "수식 1 " 뒤에 `text` 다.
fn captioned(text: &str, props: &str) -> (HwpDocument, usize) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "앞 ").unwrap();
    doc.split_paragraph_native(0, 0, 2, None).unwrap();
    doc.insert_text_native(0, 1, 0, "다음문단").unwrap();
    let r: serde_json::Value = serde_json::from_str(
        &doc.insert_equation_native(
            0,
            0,
            2,
            "x = {-b +- sqrt {b^2 - 4ac}} over {2a} + y + z + w",
            1000,
            0,
        )
        .unwrap(),
    )
    .unwrap();
    let ci = r["controlIdx"].as_u64().unwrap() as usize;
    doc.set_equation_properties_native(0, 0, ci, None, None, props)
        .unwrap();
    let len = equation(&doc).1.caption.as_ref().unwrap().paragraphs[0]
        .text
        .chars()
        .count();
    doc.insert_text_in_cell_by_path(0, 0, &[(ci, 0, 0)], len, text)
        .unwrap();
    (doc, ci)
}

#[test]
fn equation_caption_properties_text_and_save() {
    let (mut doc, ci) = captioned("근의 공식", r#"{"hasCaption":true}"#);
    let props: serde_json::Value = serde_json::from_str(
        &doc.get_equation_properties_native(0, 0, ci, None, None)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(props["hasCaption"], true, "{props}");
    assert_eq!(props["captionDirection"], "Bottom");
    let text = caption_text(&doc).unwrap();
    assert!(text.ends_with("근의 공식"), "{text:?}");
    assert!(text.starts_with("수식"), "{text:?}");

    // 위치·간격을 바꾼다.
    doc.set_equation_properties_native(
        0,
        0,
        ci,
        None,
        None,
        r#"{"hasCaption":true,"captionDirection":"Top","captionSpacing":600}"#,
    )
    .unwrap();
    let props: serde_json::Value = serde_json::from_str(
        &doc.get_equation_properties_native(0, 0, ci, None, None)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(props["captionDirection"], "Top");
    assert_eq!(props["captionSpacing"], 600);

    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let reopened = HwpDocument::from_bytes(&bytes).unwrap();
        assert!(caption_text(&reopened).unwrap().ends_with("근의 공식"));
        let cap = equation(&reopened).1.caption.as_ref().unwrap();
        assert_eq!(cap.spacing, 600);
        assert_eq!(cap.direction, rhwp::model::shape::CaptionDirection::Top);
    }

    // 캡션을 빼면 저장본에도 없다.
    doc.set_equation_properties_native(0, 0, ci, None, None, r#"{"hasCaption":false}"#)
        .unwrap();
    assert!(caption_text(&doc).is_none());
    assert!(
        caption_text(&HwpDocument::from_bytes(&doc.export_hwp_native().unwrap()).unwrap())
            .is_none()
    );
}

#[test]
fn inline_equation_caption_is_drawn_below_the_equation() {
    let (doc, _) = captioned("캡션글", r#"{"hasCaption":true}"#);
    // 다음 문단은 캡션 아래로 밀린다(줄 높이가 캡션까지 품는다).
    let nodes = nodes(&doc);
    let next = nodes
        .iter()
        .find(|n| n.3.contains("다음문단"))
        .expect("다음 문단");
    let eq = nodes.iter().find(|n| n.0 == "eq").expect("수식 노드");
    let caption = nodes
        .iter()
        .find(|n| n.0 == "text" && n.3.contains("캡션글"))
        .unwrap_or_else(|| panic!("캡션 글줄: {nodes:?}"));
    assert!(
        caption.1 >= eq.1 + eq.2 - 0.5,
        "캡션은 수식 아래: {caption:?} {eq:?}"
    );
    assert!(
        next.1 >= caption.1 + caption.2 - 0.5,
        "다음 문단은 캡션 아래: {next:?} {caption:?}"
    );
}

#[test]
fn floating_equation_caption_is_drawn_below_the_equation() {
    let (doc, _) = captioned(
        "떠 있는 캡션",
        r#"{"hasCaption":true,"treatAsChar":false,"textWrap":"TopAndBottom","vertRelTo":"Para","horzRelTo":"Column","vertOffset":0,"horzOffset":2000}"#,
    );
    let nodes = nodes(&doc);
    let eq = nodes.iter().find(|n| n.0 == "eq").expect("수식 노드");
    let caption = nodes
        .iter()
        .find(|n| n.0 == "text" && n.3.contains("떠 있는 캡션"))
        .unwrap_or_else(|| panic!("캡션 글줄: {nodes:?}"));
    assert!(
        caption.1 >= eq.1 + eq.2 - 0.5,
        "캡션은 수식 아래: {caption:?} {eq:?}"
    );
}

#[test]
fn clicking_an_equation_caption_places_the_caret_in_it() {
    let (doc, ci) = captioned("캡션글", r#"{"hasCaption":true}"#);
    let nodes = nodes(&doc);
    let caption = nodes
        .iter()
        .find(|n| n.0 == "text" && n.3.contains("캡션글"))
        .expect("캡션 글줄");
    let tree = doc.build_page_render_tree(0).unwrap();
    fn find_x(node: &RenderNode, text: &str) -> Option<f64> {
        if let RenderNodeType::TextRun(run) = &node.node_type {
            if run.text.contains(text) {
                return Some(node.bbox.x + 2.0);
            }
        }
        node.children.iter().find_map(|c| find_x(c, text))
    }
    let x = find_x(&tree.root, "캡션글").unwrap();
    let hit: serde_json::Value = serde_json::from_str(
        &doc.hit_test_native(0, x, caption.1 + caption.2 / 2.0)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(hit["parentParaIndex"], 0, "{hit}");
    let path = &hit["cellPath"];
    assert_eq!(path[0]["controlIndex"], ci, "{hit}");
    assert_eq!(path[0]["cellIndex"], 0, "{hit}");

    let path_json = format!(r#"[{{"controlIndex":{ci},"cellIndex":0,"cellParaIndex":0}}]"#);
    let rect: serde_json::Value =
        serde_json::from_str(&doc.get_cursor_rect_by_path(0, 0, &path_json, 1).unwrap()).unwrap();
    let y = rect["y"].as_f64().unwrap();
    assert!(
        (y - caption.1).abs() < caption.2 + 1.0,
        "캡션 캐럿: {rect} {caption:?}"
    );
}

/// 수식 캡션이 든 저장본(HWP·HWPX)을 열어 구역을 고치고 두 형식으로 저장해도 캡션이 남는다.
/// 종전 엔진은 HWPX 를 열 때 `hp:caption` 을 버렸고, HWP 는 구역을 고치면 캡션 레코드를 쓰지 않았다.
#[test]
fn opened_equation_caption_survives_edit_and_save() {
    for name in ["equation-caption.hwp", "equation-caption.hwpx"] {
        let bytes = std::fs::read(format!(
            "{}/tests/fixtures/{name}",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        let mut doc = HwpDocument::from_bytes(&bytes).unwrap();
        assert!(
            caption_text(&doc).is_some_and(|t| t.ends_with("근의 공식")),
            "{name}: 연 문서의 캡션"
        );
        doc.insert_text_native(0, 1, 0, "고침 ").unwrap();
        for saved in [
            doc.export_hwp_native().unwrap(),
            doc.export_hwpx_native().unwrap(),
        ] {
            let reopened = HwpDocument::from_bytes(&saved).unwrap();
            assert!(
                caption_text(&reopened).is_some_and(|t| t.ends_with("근의 공식")),
                "{name}: 저장 뒤 캡션"
            );
        }
    }
}
