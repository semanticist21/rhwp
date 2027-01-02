//! 겹친 표를 누르면 위에 보이는 표의 칸을 고른다. 전에는 본문은 칸이 작은 표를, 머리말은 먼저 그린 표를 골랐다.
//! 표는 메모리에서 만들고 그리는 차례(z-order)만 바꿔 같은 자리를 눌러 비교한다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::renderer::render_tree::{BoundingBox, RenderNode, RenderNodeType};
use serde_json::Value;

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn index(value: &Value) -> usize {
    value.as_u64().unwrap() as usize
}

const SMALL: &str = r#"{"treatAsChar":false,"textWrap":"InFrontOfText","vertRelTo":"Para","vertAlign":"Top","horzRelTo":"Para","horzAlign":"Left","horzOffset":5000,"vertOffset":2000}"#;
const LARGE: &str = r#"{"treatAsChar":false,"textWrap":"InFrontOfText","vertRelTo":"Para","vertAlign":"Top","horzRelTo":"Para","horzAlign":"Left","horzOffset":0,"vertOffset":0}"#;

/// 칸 글이 `text`인 표의 컨트롤 번호.
fn table_of(paragraph: &Paragraph, text: &str) -> usize {
    paragraph
        .controls
        .iter()
        .position(
            |control| matches!(control, Control::Table(t) if t.cells[0].paragraphs[0].text == text),
        )
        .unwrap()
}

fn set_z(paragraph: &mut Paragraph, text: &str, z: i32) {
    let at = table_of(paragraph, text);
    let Control::Table(table) = &mut paragraph.controls[at] else {
        unreachable!()
    };
    table.common.z_order = z;
}

/// 한 칸짜리 표들의 칸 상자를 작은 것부터.
fn cells(doc: &DocumentCore) -> Vec<BoundingBox> {
    fn collect(node: &RenderNode, out: &mut Vec<BoundingBox>) {
        if matches!(node.node_type, RenderNodeType::TableCell(_)) {
            out.push(node.bbox.clone());
        }
        for child in &node.children {
            collect(child, out);
        }
    }
    let mut out = Vec::new();
    collect(&doc.build_page_render_tree(0).unwrap().root, &mut out);
    out.sort_by(|a, b| (a.width * a.height).total_cmp(&(b.width * b.height)));
    out
}

/// 큰 표 안에 들어가게 겹친 작은 표의 가운데와, 큰 표만 있는 자리.
fn points(doc: &DocumentCore) -> [(f64, f64); 2] {
    let cells = cells(doc);
    let [small, large] = cells.as_slice() else {
        panic!("칸 둘: {cells:?}");
    };
    assert!(small.x > large.x && small.x + small.width < large.x + large.width);
    assert!(small.y > large.y && small.y + small.height < large.y + large.height);
    [
        (small.x + small.width / 2.0, small.y + small.height / 2.0),
        (small.x + small.width / 2.0, small.y + small.height + 4.0),
    ]
}

/// 본문에 작은 표("작은")와 큰 표("큰")를 겹쳐 둔다.
fn body(small_z: i32, large_z: i32) -> DocumentCore {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    for (text, width, height, place) in [
        ("작은", 10_000, 4_000, SMALL),
        ("큰", 30_000, 12_000, LARGE),
    ] {
        let made = json(
            &doc.create_table_ex_native(0, 0, 0, 1, 1, false, Some(&[width]), Some(&[height]))
                .unwrap(),
        );
        let (para, control) = (index(&made["paraIdx"]), index(&made["controlIdx"]));
        assert_eq!(para, 0, "{made}");
        doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, text)
            .unwrap();
        doc.set_table_properties_native(0, para, control, place)
            .unwrap();
    }
    let paragraph = &mut doc.document_mut().sections[0].paragraphs[0];
    set_z(paragraph, "작은", small_z);
    set_z(paragraph, "큰", large_z);
    let large = table_of(paragraph, "큰");
    // 쪽을 다시 그리게 한다.
    doc.set_table_properties_native(0, 0, large, LARGE).unwrap();
    doc
}

#[test]
fn a_click_on_overlapping_body_tables_takes_the_table_on_top() {
    for (small_z, large_z, top) in [(2, 1, "작은"), (1, 2, "큰")] {
        let doc = body(small_z, large_z);
        let [both, large_only] = points(&doc);
        let paragraph = &doc.document().sections[0].paragraphs[0];
        for ((x, y), text) in [(both, top), (large_only, "큰")] {
            let hit = json(&doc.hit_test_native(0, x, y).unwrap());
            assert_eq!(
                index(&hit["controlIndex"]),
                table_of(paragraph, text),
                "{small_z}/{large_z} {text}: {hit}"
            );
        }
        // 아래 표에서 끌기 시작하면 위 표에 가린 자리에서도 그 표에 머문다.
        for text in ["작은", "큰"] {
            let control = table_of(paragraph, text);
            let (x, y) = both;
            let hit = json(
                &doc.hit_test_within_native(0, x, y, Some((0, 0, &[(control, 0, 0)])))
                    .unwrap(),
            );
            assert_eq!(index(&hit["controlIndex"]), control, "{text}: {hit}");
        }
    }
}

/// 머리말에 겹친 두 표. 먼저 만든 표가 `first`다.
fn header(small_z: i32, large_z: i32) -> (DocumentCore, usize, usize) {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.create_header_footer_native(0, true, 0).unwrap();
    let info = json(&doc.get_header_footer_native(0, true, 0).unwrap());
    let (host, hf) = (index(&info["paraIndex"]), index(&info["controlIndex"]));
    for (text, width, height, place) in [
        ("작은", 10_000, 4_000, SMALL),
        ("큰", 30_000, 12_000, LARGE),
    ] {
        let made = json(
            &doc.create_table_in_cell_by_path_native(
                0,
                host,
                &[(hf, 0, 0)],
                0,
                1,
                1,
                Some(&[width]),
                Some(&[height]),
                false,
            )
            .unwrap(),
        );
        let path: Vec<_> = made["cellPath"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                (
                    index(&e["controlIndex"]),
                    index(&e["cellIndex"]),
                    index(&e["cellParaIndex"]),
                )
            })
            .collect();
        doc.insert_text_in_cell_by_path(0, host, &path, 0, text)
            .unwrap();
        doc.set_table_properties_by_path_native(0, host, &path, place)
            .unwrap();
    }
    let Control::Header(header) = &mut doc.document_mut().sections[0].paragraphs[host].controls[hf]
    else {
        unreachable!()
    };
    set_z(&mut header.paragraphs[0], "작은", small_z);
    set_z(&mut header.paragraphs[0], "큰", large_z);
    let large = table_of(&header.paragraphs[0], "큰");
    doc.set_table_properties_by_path_native(0, host, &[(hf, 0, 0), (large, 0, 0)], LARGE)
        .unwrap();
    (doc, host, hf)
}

#[test]
fn a_click_on_overlapping_header_tables_takes_the_table_on_top() {
    for (small_z, large_z, top) in [(2, 1, "작은"), (1, 2, "큰")] {
        let (doc, host, hf) = header(small_z, large_z);
        let [both, large_only] = points(&doc);
        let Control::Header(header) = &doc.document().sections[0].paragraphs[host].controls[hf]
        else {
            unreachable!()
        };
        for ((x, y), text) in [(both, top), (large_only, "큰")] {
            let hit = json(&doc.hit_test_in_header_footer_native(0, true, x, y).unwrap());
            assert_eq!(
                index(&hit["cellPath"][1]["controlIndex"]),
                table_of(&header.paragraphs[0], text),
                "{small_z}/{large_z} {text}: {hit}"
            );
        }
    }
}
