//! 글상자와 캡션에 바로 든 표의 세로쓰기 칸도 본문 표의 칸처럼 글을 위에서 아래로, 캐럿도 그 글자 자리에 그린다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use rhwp::wasm_api::HwpDocument;

const CAPTION: usize = 65534;
type Path = Vec<(usize, usize, usize)>;

fn number(result: &str, key: &str) -> usize {
    let value: serde_json::Value = serde_json::from_str(result).unwrap();
    value[key].as_u64().unwrap() as usize
}

/// 첫 칸이 세로쓰기인 표를 넣은 문서와 그 칸의 자리.
fn document(host: &str) -> (HwpDocument, usize, Path) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let (para, path) = if host == "본문" {
        let made = doc.create_table_native(0, 0, 0, 1, 2).unwrap();
        (
            number(&made, "paraIdx"),
            vec![(number(&made, "controlIdx"), 0, 0)],
        )
    } else {
        let made = doc
            .create_shape_control_native(
                0,
                0,
                0,
                40000,
                20000,
                0,
                0,
                false,
                "InFrontOfText",
                "textbox",
                false,
                false,
                &[],
            )
            .unwrap();
        let (para, control) = (number(&made, "paraIdx"), number(&made, "controlIdx"));
        let area = if host == "캡션" {
            doc.set_shape_properties_native(0, para, control, r#"{"hasCaption":true}"#)
                .unwrap();
            CAPTION
        } else {
            0
        };
        let host_path = vec![(control, area, 0)];
        let made = doc
            .create_table_in_cell_by_path_native(0, para, &host_path, 0, 1, 2, None, None, true)
            .unwrap();
        let made: serde_json::Value = serde_json::from_str(&made).unwrap();
        let path = (made["cellPath"].as_array().unwrap().iter())
            .map(|step| {
                let field = |key: &str| step[key].as_u64().unwrap() as usize;
                (
                    field("controlIndex"),
                    field("cellIndex"),
                    field("cellParaIndex"),
                )
            })
            .collect();
        (para, path)
    };
    doc.set_cell_properties_by_cell_path_native(
        0,
        para,
        &path,
        0,
        r#"{"textDirection":1,"height":8220,"width":5800}"#,
    )
    .unwrap();
    doc.insert_text_in_cell_by_path(0, para, &path, 0, "가나다")
        .unwrap();
    (doc, para, path)
}

/// 세로쓰기 글자의 (글자, 가운데 x, 위쪽 y).
fn letters(core: &DocumentCore) -> Vec<(String, f64, f64)> {
    fn walk(node: &RenderNode, out: &mut Vec<(String, f64, f64)>) {
        if let RenderNodeType::TextRun(run) = &node.node_type {
            if run.is_vertical && !run.text.trim().is_empty() {
                let b = &node.bbox;
                out.push((run.text.clone(), b.x + b.width / 2.0, b.y));
            }
        }
        node.children.iter().for_each(|child| walk(child, out));
    }
    let mut out = Vec::new();
    walk(&core.build_page_render_tree(0).unwrap().root, &mut out);
    out
}

#[test]
fn a_vertical_cell_of_a_table_in_a_container_is_drawn_like_one_in_the_body() {
    let steps = |doc: &DocumentCore| -> Vec<(String, f64, f64)> {
        let letters = letters(doc);
        let first = letters.first().cloned().unwrap_or_default();
        (letters.into_iter())
            .map(|(text, x, y)| (text, x - first.1, y - first.2))
            .collect()
    };
    let body = steps(&document("본문").0);
    assert_eq!(body.len(), 3);
    assert!(body[2].2 > body[1].2 && body[1].2 > 0.0);
    for host in ["글상자", "캡션"] {
        let (doc, para, path) = document(host);
        let hwp = DocumentCore::from_bytes(&doc.export_hwp_native().unwrap()).unwrap();
        let hwpx = DocumentCore::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
        for (name, core) in [("화면", &*doc), ("HWP", &hwp), ("HWPX", &hwpx)] {
            let got = steps(core);
            assert_eq!(got.len(), 3, "{host}, {name}: {got:?}");
            for (got, want) in got.iter().zip(&body) {
                assert_eq!(got.0, want.0, "{host}, {name}");
                assert!(
                    (got.1 - want.1).abs() < 0.1 && (got.2 - want.2).abs() < 0.1,
                    "{host}, {name}: {got:?} ≠ {want:?}"
                );
            }
        }
        let steps: Vec<_> = (path.iter())
            .map(|&(control, cell, para)| {
                serde_json::json!({
                    "controlIndex": control, "cellIndex": cell, "cellParaIndex": para
                })
            })
            .collect();
        let steps = serde_json::to_string(&steps).unwrap();
        for (offset, (_, _, y)) in letters(&doc).iter().enumerate() {
            let rect = doc
                .get_cursor_rect_by_path(0, para as u32, &steps, offset as u32)
                .unwrap();
            let rect: serde_json::Value = serde_json::from_str(&rect).unwrap();
            let got = rect["y"].as_f64().unwrap();
            assert!(
                (got - y).abs() < 1.0,
                "{host}: 캐럿 {offset} {rect}, 글자 {y}"
            );
        }
    }
}
