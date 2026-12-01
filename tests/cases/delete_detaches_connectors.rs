//! 한/글은 연결선이 붙은 개체도 지우고, 연결선은 그린 자리에 남긴 채 지운 개체 쪽 끝만 뗀다.
//! 개체 삭제 뒤 남은 연결선이 없는 개체 ID를 가리키지 않고(저장본 포함), 다른 끝의 연결과
//! 그린 모습은 그대로인지 본다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::shape::ShapeObject;
use serde_json::{json, Value};

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

/// 도형을 만들고 그 가로 자리를 돌려준다. 같은 글자 자리에 넣으므로 번호는 [`at`]으로 찾는다.
fn add(doc: &mut DocumentCore, kind: &str, x: u32, y: u32) -> u32 {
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
    x
}

/// 가로 자리가 `x`인 본문 개체 번호.
fn at(doc: &DocumentCore, x: u32) -> usize {
    controls(doc)
        .iter()
        .position(|c| matches!(c, Control::Shape(s) if s.common().horizontal_offset == x))
        .unwrap()
}

fn controls(doc: &DocumentCore) -> &[Control] {
    &doc.document().sections[0].paragraphs[0].controls
}

fn drawing_id(doc: &DocumentCore, ci: usize) -> u32 {
    match &controls(doc)[ci] {
        Control::Shape(shape) => shape.drawing().unwrap().inst_id,
        _ => panic!("도형이 아니다"),
    }
}

/// 첫 연결선의 (시작 ID, 시작 연결점, 끝 ID, 끝 연결점)과 그린 자리.
fn connector(doc: &DocumentCore) -> ((u32, u32, u32, u32), Value) {
    let (ci, line) = controls(doc)
        .iter()
        .enumerate()
        .find_map(|(ci, c)| match c {
            Control::Shape(shape) => match shape.as_ref() {
                ShapeObject::Line(line) if line.connector.is_some() => Some((ci, line)),
                _ => None,
            },
            _ => None,
        })
        .expect("연결선");
    let c = line.connector.as_ref().unwrap();
    let layout = parse(&doc.get_page_control_layout_native(0).unwrap());
    let drawn = layout["controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|item| item["controlIdx"] == json!(ci))
        .map(|item| json!([item["x1"], item["y1"], item["x2"], item["y2"]]))
        .unwrap();
    (
        (
            c.start_subject_id,
            c.start_subject_index,
            c.end_subject_id,
            c.end_subject_index,
        ),
        drawn,
    )
}

/// 사각형 둘을 오른쪽 → 왼쪽 연결점으로 잇는다. (문서, 왼쪽 사각형 가로 자리, 오른쪽 사각형 가로 자리)
fn connected() -> (DocumentCore, u32, u32) {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "연결선 지우기").unwrap();
    let left = add(&mut doc, "rectangle", 5000, 5000);
    let right = add(&mut doc, "rectangle", 30000, 15000);
    let line = add(&mut doc, "connector-straight", 11000, 7250);
    let (start, end) = (
        drawing_id(&doc, at(&doc, left)),
        drawing_id(&doc, at(&doc, right)),
    );
    doc.update_connector_subject_ids(0, 0, at(&doc, line), start, 1, end, 3);
    (doc, left, right)
}

fn reopened(doc: &DocumentCore) -> [DocumentCore; 2] {
    [
        DocumentCore::from_bytes(&doc.export_hwp_native().unwrap()).unwrap(),
        DocumentCore::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap(),
    ]
}

#[test]
fn deleting_a_connected_shape_detaches_only_that_connector_end() {
    let (mut doc, left, right) = connected();
    let start = drawing_id(&doc, at(&doc, left));
    let (_, drawn) = connector(&doc);
    doc.delete_shape_control_native(0, 0, at(&doc, right))
        .unwrap();
    let (ids, after) = connector(&doc);
    assert_eq!(ids, (start, 1, 0, 0), "지운 개체 쪽 끝만 뗀다");
    assert_eq!(after, drawn, "연결선은 그린 자리에 남는다");
    for saved in reopened(&doc) {
        assert_eq!(connector(&saved), ((start, 1, 0, 0), drawn.clone()));
    }
}

#[test]
fn deleting_a_group_detaches_connectors_attached_to_its_children() {
    let (mut doc, left, right) = connected();
    let end = drawing_id(&doc, at(&doc, right));
    let other = add(&mut doc, "ellipse", 6000, 30000);
    doc.group_shapes_native(0, &[(0, at(&doc, left)), (0, at(&doc, other))])
        .unwrap();
    // 묶음 자식은 그리기 ID를 지킨다.
    let group = controls(&doc)
        .iter()
        .position(|c| matches!(c, Control::Shape(s) if matches!(s.as_ref(), ShapeObject::Group(_))))
        .unwrap();
    let (_, drawn) = connector(&doc);
    doc.delete_shape_control_native(0, 0, group).unwrap();
    assert_eq!(connector(&doc), ((0, 0, end, 3), drawn));
}

#[test]
fn deleting_an_unconnected_shape_keeps_connections() {
    let (mut doc, left, right) = connected();
    let ids = (
        drawing_id(&doc, at(&doc, left)),
        1,
        drawing_id(&doc, at(&doc, right)),
        3,
    );
    let lone = add(&mut doc, "ellipse", 6000, 30000);
    let (_, drawn) = connector(&doc);
    doc.delete_shape_control_native(0, 0, at(&doc, lone))
        .unwrap();
    assert_eq!(connector(&doc), (ids, drawn));
}
