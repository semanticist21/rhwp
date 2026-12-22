//! 세로쓰기 칸 안의 표는 바깥 행을 늘리지 않고 칸에서 잘린다.
//!
//! 한/글 12.30 Mac 인쇄·저장(2026-12-22·23 맥미니): 세로쓰기 칸은 안쪽 표가 칸보다 높거나 넓어도 선언한
//! 높이(30000·6000HU)를 지키고, 넘친 표는 칸의 네 변에서 잘린다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::model::table::Table;
use rhwp::renderer::render_tree::{BoundingBox, RenderNode, RenderNodeType};
use rhwp::wasm_api::HwpDocument;

fn hu(px: f64) -> i32 {
    (px * 75.0).round() as i32
}

/// 쪽의 첫 바깥 표와 그 첫 칸, 그 칸 안의 표 상자.
fn outer(doc: &HwpDocument) -> (BoundingBox, BoundingBox, BoundingBox) {
    fn find<'a>(node: &'a RenderNode, cell: bool) -> Option<&'a RenderNode> {
        let hit = match &node.node_type {
            RenderNodeType::Table(_) => !cell,
            RenderNodeType::TableCell(_) => cell,
            _ => false,
        };
        if hit {
            return Some(node);
        }
        node.children.iter().find_map(|child| find(child, cell))
    }
    let tree = doc.build_page_render_tree(0).unwrap();
    let table = find(&tree.root, false).expect("바깥 표");
    let cell = find(table, true).expect("첫 칸");
    let RenderNodeType::TableCell(meta) = &cell.node_type else {
        unreachable!()
    };
    assert!(meta.clip, "칸은 넘친 내용을 자른다");
    let inner = cell
        .children
        .iter()
        .find_map(|child| find(child, false))
        .expect("안쪽 표");
    (table.bbox, cell.bbox, inner.bbox)
}

fn outer_model(doc: &HwpDocument) -> &Table {
    doc.document().sections[0]
        .paragraphs
        .iter()
        .flat_map(|para| &para.controls)
        .find_map(|control| match control {
            Control::Table(table) => Some(&**table),
            _ => None,
        })
        .unwrap()
}

/// 높이 `height`의 세로쓰기 칸에 앞글과 `rows`행 표를 넣은 문서.
fn vertical_cell(height: u32, rows: u16, inline: bool) -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let made: serde_json::Value =
        serde_json::from_str(&doc.create_table_native(0, 0, 0, 1, 2).unwrap()).unwrap();
    let para = made["paraIdx"].as_u64().unwrap() as usize;
    let control = made["controlIdx"].as_u64().unwrap() as usize;
    doc.set_cell_properties_native(
        0,
        para,
        control,
        0,
        &format!(r#"{{"textDirection":1,"height":{height}}}"#),
    )
    .unwrap();
    doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, "앞글")
        .unwrap();
    doc.create_table_in_cell_by_path_native(
        0,
        para,
        &[(control, 0, 0)],
        2,
        rows,
        2,
        None,
        None,
        inline,
    )
    .unwrap();
    doc.insert_text_in_cell_by_path(0, para, &[(control, 0, 1), (0, 0, 0)], 0, "가나")
        .unwrap();
    doc
}

#[test]
fn a_saved_inner_table_with_text_around_it_keeps_the_outer_height() {
    for (format, bytes) in [
        (
            "HWP",
            include_bytes!("../fixtures/vertical_cell_inner_table/text-around-hancom.hwp")
                .as_slice(),
        ),
        (
            "HWPX",
            include_bytes!("../fixtures/vertical_cell_inner_table/text-around-hancom.hwpx")
                .as_slice(),
        ),
    ] {
        let doc = HwpDocument::from_bytes(bytes).unwrap();
        let (table, _, _) = outer(&doc);
        assert!(
            (hu(table.height) - 30000).abs() <= 40,
            "{format}: 바깥 표 높이 {}",
            hu(table.height)
        );
    }
}

#[test]
fn a_table_made_in_a_vertical_cell_keeps_the_outer_height_through_saving() {
    for (height, rows, inline) in [(30000, 8, false), (30000, 8, true), (6000, 9, false)] {
        let label = format!("높이 {height} 행 {rows} 글자처럼 {inline}");
        let doc = vertical_cell(height, rows, inline);
        let saved = [
            ("HWP", doc.export_hwp_native().unwrap()),
            ("HWPX", doc.export_hwpx_native().unwrap()),
        ]
        .map(|(format, bytes)| (format, HwpDocument::from_bytes(&bytes).unwrap()));
        for (state, doc) in
            std::iter::once(("편집", &doc)).chain(saved.iter().map(|(format, doc)| (*format, doc)))
        {
            let (table, _, _) = outer(doc);
            assert!(
                (hu(table.height) - height as i32).abs() <= 40,
                "{label} {state}: 그린 높이 {}",
                hu(table.height)
            );
            assert_eq!(
                outer_model(doc).common.height,
                height,
                "{label} {state}: 적은 높이"
            );
        }
    }
}

#[test]
fn an_inner_table_wider_than_its_vertical_cell_is_clipped_at_the_cell() {
    for inline in [false, true] {
        let doc = vertical_cell(30000, 8, inline);
        let reopened = HwpDocument::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
        for (state, doc) in [("편집", &doc), ("HWPX", &reopened)] {
            let (table, cell, inner) = outer(doc);
            assert!(
                inner.x < table.x - 10.0,
                "{state}: 안쪽 표가 칸보다 넓다: {inner:?}"
            );
            assert!(
                (cell.x - table.x).abs() < 0.5,
                "{state}: 자르는 칸 상자는 바깥 표 왼쪽 {}에서 끝난다: {}",
                table.x,
                cell.x
            );
            let width = f64::from(outer_model(doc).cells[0].width) / 75.0;
            assert!((cell.width - width).abs() < 0.5, "{state}: {cell:?}");
        }
    }
}
