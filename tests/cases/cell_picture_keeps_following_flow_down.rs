//! 관계형 회귀: 표 칸에 그림을 넣어 표가 자라도 뒤 본문이 위로 올라가지 않고, 저장한 파일을 다시 열어도 같은
//! 자리에 놓인다. 고정 rhwp는 칸 높이를 그대로 두어도 표 개체 높이를 선언 행 합으로 되돌려 표를 줄였고
//! (planet 3026219, growth-20), 그림이 든 칸은 쪽 아래에서 자르지 못해 다음 표와 겹쳤으며
//! (stored-negative-title-fits), 떠 있는 그림이 든 칸의 글자처럼 취급 표들을 한 줄에 겹쳤다(pr7833-flat).
//! 한/글 12.30에서 같은 칸에 그림을 넣고 저장한 파일의 배치와 맞춘다.
//! 주석 갱신: 2026-12-04 KST(+09:00). 쪽·픽셀 좌표는 고정하지 않는다.
#![cfg(not(target_arch = "wasm32"))]

use std::collections::BTreeMap;

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

const PNG: [u8; 65] = [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60,
    0x82,
];

/// 본문 표(문단, 컨트롤)마다 처음 놓인 (쪽, 윗변, 높이).
type Tables = BTreeMap<(usize, usize), (u32, f64, f64)>;

fn body_tables(doc: &DocumentCore) -> Tables {
    fn walk(node: &RenderNode, page: u32, out: &mut Tables) {
        if let RenderNodeType::Table(table) = &node.node_type {
            if let (None, Some(para), Some(control)) =
                (&table.cell_context, table.para_index, table.control_index)
            {
                out.entry((para, control))
                    .or_insert((page, node.bbox.y, node.bbox.height));
            }
            return;
        }
        for child in &node.children {
            walk(child, page, out);
        }
    }
    let mut out = Tables::new();
    for page in 0..doc.page_count() {
        let tree = doc.build_page_render_tree(page).expect("쪽");
        walk(&tree.root, page, &mut out);
    }
    out
}

fn open(bytes: &[u8]) -> DocumentCore {
    DocumentCore::from_bytes(bytes).expect("열기")
}

/// 표 첫 칸 높이를 늘려 저장한 파일을 연다.
fn grown(bytes: &[u8], para: usize, control: usize) -> DocumentCore {
    let mut doc = open(bytes);
    doc.resize_table_cells_by_cell_path_native(
        0,
        para,
        &[(control, 0, 0)],
        "[{\"cellIdx\":0,\"heightDelta\":3000}]",
    )
    .expect("칸 키우기");
    open(&doc.export_hwp_native().expect("저장"))
}

/// 첫 칸에 그림을 넣은 세션 배치와 HWP·HWPX로 저장해 다시 연 배치.
fn insert_picture(doc: &mut DocumentCore, para: usize, control: usize) -> [Tables; 3] {
    doc.insert_picture_in_cell_native(
        0,
        para,
        0,
        &[(control, 0, 0)],
        &PNG,
        7664,
        7664,
        1,
        1,
        "png",
        "그림",
        None,
        None,
    )
    .expect("칸 안 그림 넣기");
    let Control::Table(table) = &doc.document().sections[0].paragraphs[para].controls[control]
    else {
        panic!("표");
    };
    let picture = table.cells[0].paragraphs[0]
        .controls
        .iter()
        .position(|control| matches!(control, Control::Picture(_)))
        .expect("칸 그림");
    let path = format!("[{{\"controlIndex\":{control},\"cellIndex\":0,\"cellParaIndex\":0}}]");
    doc.set_cell_picture_properties_by_path_native(0, para, &path, picture, "{\"vertOffset\":0}")
        .expect("칸 그림 자리");
    [
        body_tables(doc),
        body_tables(&open(&doc.export_hwp_native().expect("HWP 저장"))),
        body_tables(&open(&doc.export_hwpx_native().expect("HWPX 저장"))),
    ]
}

#[test]
fn a_picture_that_fits_keeps_the_hancom_table_height() {
    let path = std::fs::read_dir("tests/fixtures/planet_review_20260917")
        .expect("견본 폴더")
        .map(|entry| entry.expect("항목").path())
        .find(|path| path.to_string_lossy().contains("3026219_"))
        .expect("3026219");
    let mut doc = open(&std::fs::read(path).expect("견본"));
    let before = body_tables(&doc)[&(2, 0)];
    for after in insert_picture(&mut doc, 2, 0) {
        let after = after[&(2, 0)];
        assert_eq!(after.0, before.0);
        assert!(
            after.2 >= before.2 - 0.5,
            "그림이 들어갈 자리가 있는 표는 줄지 않는다: {after:?} < {before:?}"
        );
    }
}

#[test]
fn a_table_pushed_to_the_next_page_stays_there_after_reopening() {
    let mut doc = grown(
        include_bytes!("../fixtures/pr7491_edited_indent/growth-20.hwp"),
        1,
        0,
    );
    let [session, hwp, hwpx] = insert_picture(&mut doc, 1, 0);
    for reopened in [hwp, hwpx] {
        let (now, then) = (session[&(1, 0)], reopened[&(1, 0)]);
        assert_eq!(then.0, now.0, "다시 열어도 같은 쪽: {then:?} != {now:?}");
        assert!(
            (then.2 - now.2).abs() <= 1.0,
            "표 높이: {then:?} != {now:?}"
        );
    }
}

#[test]
fn a_page_high_cell_with_a_picture_is_still_cut_at_the_page_bottom() {
    let mut doc = grown(
        include_bytes!("../fixtures/stored_leading_float/stored-negative-title-fits.hwp"),
        1,
        0,
    );
    let before = body_tables(&doc);
    assert!(before[&(1, 1)].0 > before[&(1, 0)].0);
    for after in insert_picture(&mut doc, 1, 0) {
        assert!(
            after[&(1, 1)].0 > after[&(1, 0)].0,
            "뒤 표가 앞 표와 같은 쪽에 겹치지 않는다: {after:?}"
        );
        assert!(after[&(1, 0)].1 >= before[&(1, 0)].1 - 0.5, "{after:?}");
    }
}

#[test]
fn inline_tables_keep_their_own_lines_beside_a_cell_picture() {
    let mut doc = open(include_bytes!(
        "../fixtures/hwpx_cell_frame_print/pr7833-flat-true-tables-true-before.hwpx"
    ));
    let before = body_tables(&doc)[&(1, 0)];
    for after in insert_picture(&mut doc, 1, 0) {
        let after = after[&(1, 0)];
        assert!(
            after.2 >= before.2 - 0.5,
            "칸 안 표들이 한 줄에 겹쳐 표가 줄지 않는다: {after:?} < {before:?}"
        );
    }
}
