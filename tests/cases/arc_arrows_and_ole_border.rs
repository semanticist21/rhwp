//! 한컴 12.30 개체 속성 '선' 탭처럼 열린 호의 화살표와 OLE 개체(차트)의 선을 그리고 저장한다.
//! - 열린 호(호 테두리 '호')에 준 화살표는 호 끝 접선 방향으로 화살촉을 그린다.
//! - OLE 선은 HWP 26바이트 OLE 레코드에만 있던 것만 그렸고, 고친 선은 HWP 저장에서 원래 레코드로 되돌아갔다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::shape::ShapeObject;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

fn walk<'a>(node: &'a RenderNode, out: &mut Vec<&'a RenderNode>) {
    out.push(node);
    for child in &node.children {
        walk(child, out);
    }
}

fn nodes(core: &DocumentCore) -> Vec<RenderNodeType> {
    let tree = core.build_page_render_tree(0).unwrap();
    let mut all = Vec::new();
    walk(&tree.root, &mut all);
    all.into_iter().map(|n| n.node_type.clone()).collect()
}

fn blank() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().expect("빈 문서");
    core
}

/// 화살촉을 실은 경로(끝점·선 모양을 단 Path)의 끝점.
fn arrow_paths(core: &DocumentCore) -> Vec<(f64, f64, f64, f64)> {
    nodes(core)
        .into_iter()
        .filter_map(|n| match n {
            RenderNodeType::Path(p) if p.line_style.is_some() => p.connector_endpoints,
            _ => None,
        })
        .collect()
}

#[test]
fn open_arc_draws_arrow_heads_and_keeps_them_after_save() {
    let mut core = blank();
    let made: serde_json::Value = serde_json::from_str(
        &core
            .create_shape_control_native(
                0,
                0,
                0,
                8000,
                6000,
                1000,
                1000,
                false,
                "InFrontOfText",
                "arc",
                false,
                false,
                &[],
            )
            .unwrap(),
    )
    .unwrap();
    let control = made["controlIdx"].as_u64().unwrap() as usize;
    assert!(arrow_paths(&core).is_empty(), "화살표 없는 호");
    core.set_shape_properties_native(
        0,
        0,
        control,
        r#"{"lineType":1,"arrowEnd":1,"arrowStart":2}"#,
    )
    .unwrap();
    let paths = arrow_paths(&core);
    assert_eq!(paths.len(), 1, "호의 화살촉 경로");
    let (x1, y1, x2, y2) = paths[0];
    assert!(
        (x1 - x2).abs() > 1.0 || (y1 - y2).abs() > 1.0,
        "호의 두 끝: {paths:?}"
    );
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(arrow_paths(&reopened).len(), 1);
    }
    // 부채꼴은 닫힌 도형이라 화살촉을 그리지 않는다.
    core.set_shape_properties_native(0, 0, control, r#"{"arcType":1}"#)
        .unwrap();
    assert!(arrow_paths(&core).is_empty());
}

fn ole_border(core: &DocumentCore) -> (u32, i32, u32) {
    core.document().sections[0]
        .paragraphs
        .iter()
        .flat_map(|p| &p.controls)
        .find_map(|c| match c {
            Control::Shape(s) => match s.as_ref() {
                ShapeObject::Ole(o) => Some((
                    o.drawing.border_line.color,
                    o.drawing.border_line.width,
                    o.drawing.border_line.attr & 0x3F,
                )),
                _ => None,
            },
            _ => None,
        })
        .expect("OLE")
}

fn border_rectangles(core: &DocumentCore) -> usize {
    nodes(core)
        .into_iter()
        .filter(
            |n| matches!(n, RenderNodeType::Rectangle(r) if r.style.stroke_color == Some(0x0000FF)),
        )
        .count()
}

#[test]
fn ole_line_draws_and_survives_hwp_and_hwpx_save() {
    for name in ["rchart-body.hwp", "rchart-body.hwpx"] {
        let path = format!(
            "{}/tests/fixtures/hancom_chart_insert/{name}",
            env!("CARGO_MANIFEST_DIR")
        );
        let mut core = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
        let (para, control) = core.document().sections[0]
            .paragraphs
            .iter()
            .enumerate()
            .find_map(|(p, para)| {
                para.controls
                    .iter()
                    .position(|c| matches!(c, Control::Shape(s) if matches!(s.as_ref(), ShapeObject::Ole(_))))
                    .map(|c| (p, c))
            })
            .unwrap();
        assert_eq!(border_rectangles(&core), 0, "{name}: 선 없는 차트");
        core.set_shape_properties_native(
            0,
            para,
            control,
            r#"{"lineType":1,"borderColor":255,"borderWidth":100}"#,
        )
        .unwrap();
        assert_eq!(border_rectangles(&core), 1, "{name}: 고친 선을 그린다");
        for (format, bytes) in [
            ("hwp", core.export_hwp_native().unwrap()),
            ("hwpx", core.export_hwpx_native().unwrap()),
        ] {
            let reopened = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(ole_border(&reopened), (255, 100, 1), "{name} → {format}");
            // HWPX 차트를 HWP로 바꿔 저장한 문서는 rhwp가 차트 자체를 아직 그리지 않는다(선과 무관).
            if !(name.ends_with(".hwpx") && format == "hwp") {
                assert_eq!(border_rectangles(&reopened), 1, "{name} → {format}");
            }
        }
    }
}
