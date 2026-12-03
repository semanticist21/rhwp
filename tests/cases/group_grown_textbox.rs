//! 관계형. 넘친 글로 자라 그려진 글상자를 묶어도 묶음 안 개체가 묶기 전 자리·크기로 그려지는지 본다.
//!
//! 입력 `tests/fixtures/group_grown_textbox_hancom.hwp(x)`: 한컴 12.30 Mac(2026-12-03 맥미니)이 묶어 저장한
//! 글상자 두 개. 바깥 여백 0인 왼쪽 글상자(0, 0, 14000×7000)는 넘친 글로 28766까지 아래로 자라 그려지고,
//! 오른쪽 글상자는 (24000, 3000)에 있다. 한컴은 자란 높이를 왼쪽 자식의 크기 행렬(세로 배율 4.109428)에
//! 새기고, 묶음 상자를 38000×28766으로 잡아 두 자식을 제자리에 둔다. 전에는 묶기가 자란 글상자의 그려진
//! 상자 가운데에서 틀 높이의 반을 빼 원점을 잡아 묶음이 쪽 위로 밀렸고, 한컴에서 오른쪽 글상자가 보이지
//! 않았다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::shape::ShapeObject;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

fn load(name: &str) -> DocumentCore {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    DocumentCore::from_bytes(&bytes).unwrap_or_else(|e| panic!("parse: {e:?}"))
}

/// (묶음 세로 위치, 묶음 높이, 글상자마다 묶음 안에 그려지는 높이(원본 높이 × 세로 배율)).
fn group_shape(core: &DocumentCore) -> (u32, u32, Vec<i64>) {
    for para in &core.document().sections[0].paragraphs {
        for control in &para.controls {
            if let Control::Shape(shape) = control {
                if let ShapeObject::Group(g) = shape.as_ref() {
                    let mut boxes: Vec<i64> = g
                        .children
                        .iter()
                        .map(|c| {
                            let sa = c.shape_attr();
                            (f64::from(sa.original_height) * sa.render_sy).round() as i64
                        })
                        .collect();
                    boxes.sort();
                    return (g.common.vertical_offset, g.common.height, boxes);
                }
            }
        }
    }
    panic!("묶음이 없다");
}

fn rects(node: &RenderNode, out: &mut Vec<(i64, i64, i64)>) {
    if matches!(node.node_type, RenderNodeType::Rectangle(_)) {
        out.push((
            node.bbox.x.round() as i64,
            node.bbox.y.round() as i64,
            node.bbox.height.round() as i64,
        ));
    }
    for child in &node.children {
        rects(child, out);
    }
}

/// 쪽 1에 그려진 사각형(글상자)들의 (왼쪽, 위, 높이) px.
fn drawn(core: &DocumentCore) -> Vec<(i64, i64, i64)> {
    let tree = core.build_page_render_tree(0).expect("쪽");
    let mut out = Vec::new();
    rects(&tree.root, &mut out);
    out.sort();
    out
}

fn number(json: &str, key: &str) -> usize {
    let v: serde_json::Value = serde_json::from_str(json).unwrap();
    v[key].as_u64().unwrap() as usize
}

/// 한컴 표본과 같은 묶기 전 문서: 바깥 여백 0인 글상자 두 개, 왼쪽에 넘치는 글.
fn ungrouped() -> (DocumentCore, Vec<(usize, usize)>) {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    let mut boxes: Vec<(usize, usize)> = Vec::new();
    for (x, y) in [(0, 0), (24000, 3000)] {
        let r = doc
            .create_shape_control_native(
                0,
                0,
                0,
                14000,
                7000,
                x,
                y,
                false,
                "InFrontOfText",
                "textbox",
                false,
                false,
                &[],
            )
            .unwrap();
        let at = (number(&r, "paraIdx"), number(&r, "controlIdx"));
        // 뒤 글상자가 앞 글상자 컨트롤 앞에 들어가면 앞 번호가 밀린다.
        for b in boxes.iter_mut() {
            if b.0 == at.0 && at.1 <= b.1 {
                b.1 += 1;
            }
        }
        doc.set_shape_properties_native(
            0,
            at.0,
            at.1,
            r#"{"outerMarginLeft":0,"outerMarginRight":0,"outerMarginTop":0,"outerMarginBottom":0}"#,
        )
        .unwrap();
        boxes.push(at);
    }
    let left = boxes[0];
    doc.insert_text_in_cell_by_path(
        0,
        left.0,
        &[(left.1, 0, 0)],
        0,
        &format!("{}왼쪽 글상자", "가나다라마바사 ".repeat(30)),
    )
    .unwrap();
    (doc, boxes)
}

#[test]
fn grouping_a_grown_text_box_keeps_both_boxes_in_place_like_hancom() {
    let expected = (0, 28766, vec![7000, 28766]);
    let hancom = load("group_grown_textbox_hancom.hwp");
    assert_eq!(group_shape(&hancom), expected, "한컴 HWP 묶음");
    assert_eq!(
        group_shape(&load("group_grown_textbox_hancom.hwpx")),
        expected,
        "한컴 HWPX 묶음"
    );
    let want = drawn(&hancom);
    assert_eq!(want.len(), 2, "글상자 두 개 {want:?}");

    let (mut doc, boxes) = ungrouped();
    assert_eq!(drawn(&doc), want, "묶기 전 자리");
    doc.group_shapes_native(0, &boxes).unwrap();
    assert_eq!(group_shape(&doc), expected, "묶은 묶음");
    assert_eq!(drawn(&doc), want, "묶은 자리");
    for (format, bytes) in [
        ("hwp", doc.export_hwp_native().unwrap()),
        ("hwpx", doc.export_hwpx_native().unwrap()),
    ] {
        let again = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(group_shape(&again), expected, "{format} 다시 연 묶음");
        assert_eq!(drawn(&again), want, "{format} 다시 연 자리");
    }
}
