//! 글자처럼 취급한 개체의 캡션이 여러 줄로 늘면 그 개체가 놓인 줄도 캡션만큼 자란다.
//! 기대값은 한컴 12.30 Mac(2026-12-24)이 같은 문서의 캡션 끝에 같은 글을 치고 저장한 줄 높이와 밑선이다
//! (밑선은 줄 높이의 85%).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::model::shape::ShapeObject;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use rhwp::wasm_api::HwpDocument;
use serde_json::{json, Value};

const CAPTION: usize = 65534;
/// 한컴에서 캡션 끝에 친 글. 그림·도형의 캡션은 세 줄이 되고, 다섯 번 이은 표 캡션도 세 줄이 된다.
const TYPED: &str = "aaaa bbbb cccc dddd eeee ffff gggg hhhh";

fn parse(text: String) -> Value {
    serde_json::from_str(&text).unwrap()
}

fn png() -> Vec<u8> {
    vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
        0x44, 0xAE, 0x42, 0x60, 0x82,
    ]
}

/// "앞" 뒤에 글자처럼 취급한 개체를 두고 아래 캡션을 단 문서. 개체가 든 문단과 개체 번호를 준다.
fn document(kind: &str) -> (HwpDocument, usize, usize) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "앞").unwrap();
    doc.split_paragraph_native(0, 0, 1, None).unwrap();
    doc.insert_text_native(0, 1, 0, "다음 문단").unwrap();
    let caption = |direction: Value| {
        json!({"hasCaption":true,"captionDirection":direction,"captionSpacing":850}).to_string()
    };
    let made = |text: String| {
        let made = parse(text);
        (
            made["paraIdx"].as_u64().unwrap_or(0) as usize,
            made["controlIdx"].as_u64().unwrap() as usize,
        )
    };
    match kind {
        "picture" => {
            let (para, control) = made(
                doc.insert_picture_native(
                    0,
                    0,
                    1,
                    &[],
                    &png(),
                    9000,
                    6000,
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
            doc.set_picture_properties_native(0, para, control, &caption(json!("Bottom")))
                .unwrap();
            (doc, para, control)
        }
        "shape" => {
            let (para, control) = made(
                doc.create_shape_control(
                    &json!({"sectionIdx":0,"paraIdx":0,"charOffset":1,"shapeType":"rectangle",
                        "width":9000,"height":6000,"treatAsChar":true})
                    .to_string(),
                )
                .unwrap(),
            );
            doc.set_shape_properties_native(0, para, control, &caption(json!("Bottom")))
                .unwrap();
            (doc, para, control)
        }
        _ => {
            let (para, control) = made(doc.create_table_native(0, 0, 1, 1, 1).unwrap());
            doc.set_table_properties_native(0, para, control, r#"{"treatAsChar":true}"#)
                .unwrap();
            doc.set_table_properties_native(0, para, control, &caption(json!(3)))
                .unwrap();
            (doc, para, control)
        }
    }
}

/// (개체 줄의 높이, 밑선, 다음 문단까지의 거리, 캡션 줄 수, 캡션 글자 수)
fn state(doc: &HwpDocument, para: usize, control: usize) -> (i32, i32, i32, usize, usize) {
    let paragraphs = &doc.document().sections[0].paragraphs;
    let caption = match &paragraphs[para].controls[control] {
        Control::Picture(picture) => picture.caption.as_ref(),
        Control::Table(table) => table.caption.as_ref(),
        Control::Shape(shape) => match shape.as_ref() {
            ShapeObject::Rectangle(rectangle) => rectangle.drawing.caption.as_ref(),
            _ => None,
        },
        _ => None,
    }
    .expect("캡션");
    let line = &paragraphs[para].line_segs[0];
    (
        line.line_height,
        line.baseline_distance,
        paragraphs[para + 1].line_segs[0].vertical_pos - line.vertical_pos,
        caption.paragraphs[0].line_segs.len(),
        caption.paragraphs[0].text.chars().count(),
    )
}

/// 쪽에 그린 글줄과 그림·도형 상자의 (글, 위끝)을 위에서 아래 차례로 준다.
fn drawn(doc: &HwpDocument) -> Vec<(String, i32)> {
    fn walk(node: &RenderNode, out: &mut Vec<(String, i32)>) {
        match &node.node_type {
            RenderNodeType::TextLine(_) => {
                let text: String = node
                    .children
                    .iter()
                    .filter_map(|child| match &child.node_type {
                        RenderNodeType::TextRun(run) => Some(run.text.clone()),
                        _ => None,
                    })
                    .collect();
                out.push((text.trim().to_string(), node.bbox.y.round() as i32));
            }
            RenderNodeType::Image(_) => {
                out.push(("<그림>".to_string(), node.bbox.y.round() as i32))
            }
            RenderNodeType::Rectangle(_) => {
                out.push(("<사각형>".to_string(), node.bbox.y.round() as i32))
            }
            _ => {}
        }
        node.children.iter().for_each(|child| walk(child, out));
    }
    let mut out = Vec::new();
    walk(&doc.build_page_render_tree(0).unwrap().root, &mut out);
    out
}

#[test]
fn inline_object_line_follows_its_caption_lines() {
    // (종류, 친 글을 잇는 횟수, 한 줄 캡션일 때, 한컴이 세 줄 캡션으로 저장한 값)
    for (kind, repeat, one_line, hancom) in [
        ("picture", 1, (7850, 6673, 8450), (11050, 9393, 11650)),
        ("shape", 1, (7850, 6673, 8450), (11050, 9393, 11650)),
        ("table", 5, (3698, 3143, 4298), (6698, 5693, 7298)),
    ] {
        let (mut doc, para, control) = document(kind);
        let (height, baseline, advance, lines, end) = state(&doc, para, control);
        assert_eq!(
            (height, baseline, advance, lines),
            (one_line.0, one_line.1, one_line.2, 1),
            "{kind}"
        );
        let typed = vec![TYPED; repeat].join(" ");
        doc.insert_text_in_cell_native(0, para, control, CAPTION, 0, end, &typed)
            .unwrap();
        let (height, baseline, advance, lines, _) = state(&doc, para, control);
        assert_eq!(
            (height, baseline, advance, lines),
            (hancom.0, hancom.1, hancom.2, 3),
            "{kind} 세 줄"
        );
        // 저장한 뒤 다시 열어도 같다.
        let reopened = HwpDocument::from_bytes(&doc.export_hwp_native().unwrap()).unwrap();
        // 개체 앞뒤의 캐럿은 "앞" 글자와 같은 밑선에 선다. 줄이 캡션만큼 자라 밑선이 개체 아래로 내려가도 같다.
        // 표는 제 문단에 혼자 놓인다.
        let around = if kind == "table" { 0..0 } else { 0..3 };
        let carets: Vec<i64> = around
            .map(|offset| {
                let rect = parse(doc.get_cursor_rect_native(0, para, offset).unwrap());
                rect["y"].as_f64().unwrap().round() as i64
            })
            .collect();
        assert!(
            carets.iter().all(|y| *y == carets[0]),
            "{kind} 캐럿 {carets:?}"
        );
        // 고친 화면도 다시 연 화면과 같은 자리에 개체·캡션·뒤 문단을 그린다.
        assert_eq!(drawn(&doc), drawn(&reopened), "{kind} 화면");
        let (height, baseline, advance, lines, _) = state(&reopened, para, control);
        assert_eq!(
            (height, baseline, advance, lines),
            (hancom.0, hancom.1, hancom.2, 3),
            "{kind} 다시 열기"
        );
        // 글을 지워 한 줄이 되면 줄도 줄어든다.
        doc.delete_text_in_cell_native(0, para, control, CAPTION, 0, end, typed.chars().count())
            .unwrap();
        let (height, baseline, advance, lines, _) = state(&doc, para, control);
        assert_eq!(
            (height, baseline, advance, lines),
            (one_line.0, one_line.1, one_line.2, 1),
            "{kind} 지운 뒤"
        );
    }
}

#[test]
fn caret_after_a_lone_inline_shape_stays_on_its_line() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.create_shape_control(
        &json!({"sectionIdx":0,"paraIdx":0,"charOffset":0,"shapeType":"rectangle",
            "width":9000,"height":6000,"treatAsChar":true})
        .to_string(),
    )
    .unwrap();
    let caret = |offset| parse(doc.get_cursor_rect_native(0, 0, offset).unwrap());
    let (before, after) = (caret(0), caret(1));
    // 도형 오른쪽 끝에서, 도형 앞 캐럿과 같은 높이에 선다.
    assert_eq!(after["y"], before["y"]);
    assert_eq!(after["height"], before["height"]);
    assert!(after["x"].as_f64().unwrap() > before["x"].as_f64().unwrap() + 100.0);
}
