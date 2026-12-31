//! 칸 여백을 한꺼번에 바꾸든 칸마다 바꾸든 표 높이는 그 자리에서 정해지고, 글자를 쳤다 지우거나 다시 열어도 그대로다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use rhwp::wasm_api::HwpDocument;

type Path = Vec<(usize, usize, usize)>;

/// 표마다 (문단, 첫 칸까지의 길, 칸 수).
fn tables(
    paragraphs: &[Paragraph],
    para: Option<usize>,
    outer: &Path,
) -> Vec<(usize, Path, usize)> {
    let mut out = Vec::new();
    for (index, paragraph) in paragraphs.iter().enumerate() {
        for (control, table) in paragraph.controls.iter().enumerate() {
            let Control::Table(table) = table else {
                continue;
            };
            let mut path = outer.clone();
            if let (Some(_), Some(last)) = (para, path.last_mut()) {
                last.2 = index;
            }
            let para = para.unwrap_or(index);
            path.push((control, 0, 0));
            out.push((para, path.clone(), table.cells.len()));
            for (cell, inside) in table.cells.iter().enumerate() {
                path.last_mut().unwrap().1 = cell;
                out.extend(tables(&inside.paragraphs, Some(para), &path));
            }
        }
    }
    out
}

/// 그려진 표의 높이(px). 쪽과 그린 순서대로다.
fn drawn(doc: &HwpDocument) -> Vec<f64> {
    fn walk(node: &RenderNode, out: &mut Vec<f64>) {
        if matches!(node.node_type, RenderNodeType::Table(_)) {
            out.push((node.bbox.height * 10.0).round() / 10.0);
        }
        node.children.iter().for_each(|child| walk(child, out));
    }
    let mut out = Vec::new();
    for page in 0..doc.page_count() {
        walk(&doc.build_page_render_tree(page).unwrap().root, &mut out);
    }
    out
}

#[test]
fn padding_cells_settles_every_table_at_once() {
    const PADDING: &str = r#"{"applyInnerMargin":true,"paddingTop":1000,"paddingBottom":1000}"#;
    let mut wrong = Vec::new();
    for name in [
        "issue6192/cell_behind_text_para_anchor.hwpx",
        "issue6787/16774617-electronic-ballot-form.hwp",
        "valign_fixtures/cell_vcenter_nested_undercount.hwpx",
    ] {
        let file = format!("{}/samples/{name}", env!("CARGO_MANIFEST_DIR"));
        let bytes = std::fs::read(file).unwrap();
        let opened = HwpDocument::new(&bytes).unwrap();
        for (para, path, cells) in tables(&opened.document().sections[0].paragraphs, None, &vec![])
        {
            let edit = |batch: bool| {
                let mut doc = HwpDocument::new(&bytes).unwrap();
                if batch {
                    doc.begin_batch_native().unwrap();
                }
                for cell in 0..cells.min(20) {
                    doc.set_cell_properties_by_cell_path_native(0, para, &path, cell, PADDING)
                        .unwrap();
                }
                if batch {
                    doc.end_batch_native().unwrap();
                }
                doc
            };
            let mut doc = edit(true);
            let at_once = drawn(&doc);
            println!(
                "{name} {para} {path:?} {cells}칸: {:?} -> {at_once:?}",
                drawn(&opened)
            );
            let mut check = |when: &str, now: Vec<f64>| {
                if now != at_once {
                    wrong.push(format!(
                        "{name} {para} {path:?} {when}: {at_once:?} -> {now:?}"
                    ));
                }
            };
            check("칸마다", drawn(&edit(false)));
            for (kind, saved) in [
                ("hwp", doc.export_hwp_native().unwrap()),
                ("hwpx", doc.export_hwpx_native().unwrap()),
            ] {
                check(kind, drawn(&HwpDocument::new(&saved).unwrap()));
            }
            for round in 0..3 {
                doc.insert_text_in_cell_by_path(0, para, &path, 0, "가")
                    .unwrap();
                doc.delete_text_in_cell_by_path(0, para, &path, 0, 1)
                    .unwrap();
                check(&format!("치고 지우기 {round}"), drawn(&doc));
            }
        }
    }
    assert!(wrong.is_empty(), "{}건\n{}", wrong.len(), wrong.join("\n"));
}
