//! 한/글은 연결선이 붙은 개체도 묶고, 묶음을 옮기거나 키우거나 돌리면 연결선이 묶음 안 개체를 따라간다.
//! 묶음 자식의 연결점(그린 외접 상자의 가운데 점)과 연결선 끝이 그린 자리에서 맞는지, 묶음을 풀고 HWP/HWPX로
//! 저장해 다시 연 뒤에도 연결이 남는지 본다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::shape::ShapeObject;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use serde_json::{json, Value};

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn controls(doc: &DocumentCore) -> &[Control] {
    &doc.document().sections[0].paragraphs[0].controls
}

fn add(doc: &mut DocumentCore, kind: &str, x: u32, y: u32, fill: u32) {
    doc.create_shape_control_native(
        0,
        0,
        2,
        6000,
        4500,
        x,
        y,
        false,
        "InFrontOfText",
        kind,
        false,
        false,
        &[],
    )
    .unwrap();
    if fill != 0 {
        let ci = at(doc, x);
        doc.set_shape_properties_native(0, 0, ci, &json!({ "fillBgColor": fill }).to_string())
            .unwrap();
    }
}

fn at(doc: &DocumentCore, x: u32) -> usize {
    controls(doc)
        .iter()
        .position(|c| matches!(c, Control::Shape(s) if s.common().horizontal_offset == x))
        .unwrap()
}

fn index_of(doc: &DocumentCore, pick: impl Fn(&ShapeObject) -> bool) -> usize {
    controls(doc)
        .iter()
        .position(|c| matches!(c, Control::Shape(s) if pick(s)))
        .unwrap()
}

fn connector_ids(doc: &DocumentCore) -> (u32, u32) {
    let ci = index_of(
        doc,
        |s| matches!(s, ShapeObject::Line(l) if l.connector.is_some()),
    );
    match &controls(doc)[ci] {
        Control::Shape(s) => match s.as_ref() {
            ShapeObject::Line(l) => {
                let c = l.connector.as_ref().unwrap();
                (c.start_subject_id, c.end_subject_id)
            }
            _ => unreachable!(),
        },
        _ => unreachable!(),
    }
}

/// 연결선 시작점(쪽 px).
fn connector_start(doc: &DocumentCore) -> (f64, f64) {
    let ci = index_of(
        doc,
        |s| matches!(s, ShapeObject::Line(l) if l.connector.is_some()),
    );
    let layout = parse(&doc.get_page_control_layout_native(0).unwrap());
    let line = layout["controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["controlIdx"] == json!(ci))
        .unwrap()
        .clone();
    (line["x1"].as_f64().unwrap(), line["y1"].as_f64().unwrap())
}

/// 빨간 사각형이 그려진 외접 상자의 오른쪽 가운데 점(쪽 px). 묶기 전에는 사각형, 묶은 뒤에는 경로로 그린다.
fn red_right_middle(doc: &DocumentCore) -> (f64, f64) {
    fn find(node: &RenderNode) -> Option<&RenderNode> {
        let fill = match &node.node_type {
            RenderNodeType::Rectangle(r) => r.style.fill_color,
            RenderNodeType::Path(p) => p.style.fill_color,
            _ => None,
        };
        if fill == Some(RED) {
            return Some(node);
        }
        node.children.iter().find_map(find)
    }
    let tree = doc.build_page_render_tree(0).unwrap();
    let node = find(&tree.root).expect("빨간 사각형");
    let b = node.bbox;
    let (cx, cy) = (b.x + b.width / 2.0, b.y + b.height / 2.0);
    let rotation = match &node.node_type {
        RenderNodeType::Rectangle(r) => r.transform.rotation,
        _ => 0.0,
    };
    // 최상위 사각형은 돌린 경우 회전 변환으로 그린다. 외접 상자로 바꾼다.
    let (sin, cos) = rotation.to_radians().sin_cos();
    let half_w = (b.width * cos.abs() + b.height * sin.abs()) / 2.0;
    (cx + half_w, cy)
}

const RED: u32 = 0x0000ff;

fn assert_near(label: &str, a: (f64, f64), b: (f64, f64)) {
    assert!(
        (a.0 - b.0).abs() < 1.0 && (a.1 - b.1).abs() < 1.0,
        "{label}: 연결선 끝 {a:?}, 연결점 {b:?}"
    );
}

/// 빨간 사각형(오른쪽 가운데)에서 오른쪽 사각형(왼쪽 가운데)으로 이은 문서와 빨간 사각형·타원 묶음.
fn grouped() -> DocumentCore {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "묶음 연결선").unwrap();
    add(&mut doc, "rectangle", 5000, 5000, RED);
    add(&mut doc, "rectangle", 30000, 15000, 0);
    add(&mut doc, "ellipse", 6000, 20000, 0);
    add(&mut doc, "connector-straight", 11000, 7250, 0);
    let id = |doc: &DocumentCore, x| match &controls(doc)[at(doc, x)] {
        Control::Shape(s) => s.drawing().unwrap().inst_id,
        _ => unreachable!(),
    };
    let (start, end) = (id(&doc, 5000), id(&doc, 30000));
    let line = at(&doc, 11000);
    doc.update_connector_subject_ids(0, 0, line, start, 1, end, 3);
    doc.update_connectors_in_section(0);
    assert_near("묶기 전", connector_start(&doc), red_right_middle(&doc));
    doc.group_shapes_native(0, &[(0, at(&doc, 5000)), (0, at(&doc, 6000))])
        .unwrap();
    assert_eq!(connector_ids(&doc), (start, end), "묶어도 연결은 남는다");
    assert_near("묶은 직후", connector_start(&doc), red_right_middle(&doc));
    doc
}

fn group_index(doc: &DocumentCore) -> usize {
    index_of(doc, |s| matches!(s, ShapeObject::Group(_)))
}

#[test]
fn connectors_follow_a_shape_inside_a_moved_resized_or_rotated_group() {
    for props in [
        json!({"horzOffset": 9000, "vertOffset": 12000}),
        json!({"width": 30000, "height": 30000}),
        json!({"rotationAngle": 30}),
        json!({"horzFlip": true}),
    ] {
        let mut doc = grouped();
        let before = connector_start(&doc);
        let group = group_index(&doc);
        doc.set_shape_properties_native(0, 0, group, &props.to_string())
            .unwrap();
        doc.update_connectors_in_section(0);
        let moved = connector_start(&doc);
        assert!(
            (moved.0 - before.0).abs() + (moved.1 - before.1).abs() > 1.0,
            "{props}: 연결선이 따라와야 한다"
        );
        assert_near(&format!("{props}"), moved, red_right_middle(&doc));
        for saved in [
            DocumentCore::from_bytes(&doc.export_hwp_native().unwrap()).unwrap(),
            DocumentCore::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap(),
        ] {
            assert_eq!(connector_ids(&saved), connector_ids(&doc));
            assert_near(
                &format!("{props} 저장 후"),
                connector_start(&saved),
                red_right_middle(&saved),
            );
        }
    }
}

#[test]
fn reopened_and_ungrouped_shapes_keep_their_connectors() {
    let doc = grouped();
    for mut saved in [
        DocumentCore::from_bytes(&doc.export_hwp_native().unwrap()).unwrap(),
        DocumentCore::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap(),
    ] {
        // 다시 연 묶음을 옮겨도 연결선이 따라간다.
        let group = group_index(&saved);
        saved
            .set_shape_properties_native(0, 0, group, r#"{"horzOffset": 9000}"#)
            .unwrap();
        saved.update_connectors_in_section(0);
        assert_near(
            "다시 연 묶음",
            connector_start(&saved),
            red_right_middle(&saved),
        );
        saved
            .ungroup_shape_native(0, 0, group_index(&saved))
            .unwrap();
        assert_near("푼 뒤", connector_start(&saved), red_right_middle(&saved));
        // 빨간 사각형은 오른쪽 사각형(가로 30000)보다 왼쪽에 있다.
        let red = index_of(&saved, |s| {
            matches!(s, ShapeObject::Rectangle(_)) && s.common().horizontal_offset < 25000
        });
        saved
            .set_shape_properties_native(0, 0, red, r#"{"vertOffset": 3000}"#)
            .unwrap();
        saved.update_connectors_in_section(0);
        assert_near(
            "푼 뒤 옮김",
            connector_start(&saved),
            red_right_middle(&saved),
        );
    }
}
