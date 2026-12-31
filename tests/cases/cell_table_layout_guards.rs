//! 고정형: 이미 있는 문서의 칸에 글을 쳐도 칸 안 글과 표의 배치가 지켜진다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

/// 그린 글 (쪽, 글, 위, 아래)
type Run = (u32, String, f64, f64);

fn runs(core: &DocumentCore) -> Vec<Run> {
    fn walk(page: u32, node: &RenderNode, out: &mut Vec<Run>) {
        if let RenderNodeType::TextRun(run) = &node.node_type {
            if !run.text.trim().is_empty() {
                let (top, height) = (node.bbox.y, node.bbox.height);
                out.push((page, run.text.clone(), top, top + height));
            }
        }
        node.children
            .iter()
            .for_each(|child| walk(page, child, out));
    }
    let mut out = Vec::new();
    for page in 0..core.page_count() {
        let tree = core.build_page_render_tree(page).expect("page");
        walk(page, &tree.root, &mut out);
    }
    out
}

fn assert_reopens_where_it_was(core: &DocumentCore) {
    let live = runs(core);
    for (format, bytes) in [
        ("HWP", core.export_hwp_with_adapter().expect("HWP")),
        ("HWPX", core.export_hwpx_native().expect("HWPX")),
    ] {
        let saved = runs(&DocumentCore::from_bytes(&bytes).expect("reopen"));
        assert_eq!(live.len(), saved.len(), "{format}");
        let moved: Vec<_> = live
            .iter()
            .zip(&saved)
            .filter(|(a, b)| a.0 != b.0 || a.1 != b.1 || (a.2 - b.2).abs() > 0.5)
            .collect();
        assert!(moved.is_empty(), "{format} {}: {moved:?}", moved.len());
    }
}

/// 한컴 2024가 저장한 문서: 가운데 칸의 `HEADMIDTAIL` 가운데에 자리차지 표가 매여 글 위에 놓인다.
#[test]
fn typing_beside_a_cell_table_does_not_draw_over_it() {
    let bytes =
        std::fs::read("tests/fixtures/cell_table_layout/nested_table_mid_text.hwpx").expect("표본");
    let mut core = DocumentCore::from_bytes(&bytes).expect("한컴 문서");
    core.insert_text_in_cell_by_path(0, 1, &[(0, 4, 0)], 0, "가나 다라 ")
        .expect("text");
    let drawn = runs(&core);
    let table_end = drawn
        .iter()
        .filter(|run| ["a", "b", "c", "d"].contains(&run.1.as_str()))
        .map(|run| run.3)
        .fold(0.0, f64::max);
    let text: Vec<_> = drawn
        .iter()
        .filter(|run| run.1.contains("가나") || run.1.contains("HEAD"))
        .collect();
    assert_eq!(text.len(), 2, "{drawn:?}");
    for run in text {
        assert!(run.2 >= table_end - 0.5, "{run:?} {table_end}");
    }
    assert_reopens_where_it_was(&core);
}

#[test]
fn typing_in_a_form_keeps_its_lines_after_reopening() {
    let bytes = std::fs::read("samples/issue2020/passport_application_lawgo.hwp").expect("표본");
    let mut core = DocumentCore::from_bytes(&bytes).expect("서식");
    core.insert_text_in_cell_by_path(0, 0, &[(3, 19, 0)], 0, "가")
        .expect("text");
    assert_reopens_where_it_was(&core);
}
