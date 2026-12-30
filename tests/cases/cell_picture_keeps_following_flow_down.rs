//! 관계형 회귀: 표 칸에 그림을 넣어 표가 자라도 뒤 본문이 위로 올라가지 않고, 저장한 파일을 다시 열어도 같은
//! 자리에 놓인다. 고정 rhwp는 칸 높이를 그대로 두어도 표 개체 높이를 선언 행 합으로 되돌려 표를 줄였고
//! (planet 3026219, growth-20), 그림이 든 칸은 쪽 아래에서 자르지 못해 다음 표와 겹쳤으며
//! (stored-negative-title-fits), 떠 있는 그림이 든 칸의 글자처럼 취급 표들을 한 줄에 겹쳤다(pr7833-flat).
//! 쪽 위 어울림 제목 표가 자라면 본문이 쪽 위로 올라갔다(pr8144). 칸 높이를 바꾼 뒤 다시 열면 뒤 표가 다른
//! 쪽에 놓였다(growth-20). 한/글 12.30에서 같은 칸에 그림을 넣고 저장한 파일의 배치와 맞춘다.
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

/// 쪽마다 본문 문단·표가 처음 놓인 (쪽, 윗변).
fn body_flow(doc: &DocumentCore) -> BTreeMap<usize, (u32, f64)> {
    fn walk(node: &RenderNode, page: u32, out: &mut BTreeMap<usize, (u32, f64)>) {
        let para = match &node.node_type {
            RenderNodeType::Table(table) => table
                .cell_context
                .is_none()
                .then_some(table.para_index)
                .flatten(),
            RenderNodeType::TextLine(line) => line.para_index,
            _ => None,
        };
        if let Some(para) = para {
            out.entry(para).or_insert((page, node.bbox.y));
        }
        // 표와 글상자 안 줄은 본문 문단 번호가 아니다.
        if matches!(
            node.node_type,
            RenderNodeType::Body { .. } | RenderNodeType::Column(_)
        ) {
            for child in &node.children {
                walk(child, page, out);
            }
        }
    }
    let mut out = BTreeMap::new();
    for page in 0..doc.page_count() {
        let tree = doc.build_page_render_tree(page).expect("쪽");
        for node in &tree.root.children {
            if matches!(node.node_type, RenderNodeType::Body { .. }) {
                walk(node, page, &mut out);
            }
        }
    }
    out
}

/// 다시 연 파일의 본문 문단과 표가 세션과 같은 자리에 있다.
fn assert_reopens_in_place(doc: &DocumentCore) {
    let (flow, tables) = (body_flow(doc), body_tables(doc));
    for bytes in [
        doc.export_hwp_native().expect("HWP 저장"),
        doc.export_hwpx_native().expect("HWPX 저장"),
    ] {
        let reopened = open(&bytes);
        assert_eq!(reopened.page_count(), doc.page_count());
        let (flow_then, tables_then) = (body_flow(&reopened), body_tables(&reopened));
        for (para, now) in &flow {
            let then = flow_then[para];
            assert!(
                then.0 == now.0 && (then.1 - now.1).abs() <= 1.0,
                "문단 {para}: {then:?} != {now:?}"
            );
        }
        for (table, now) in &tables {
            let then = tables_then[table];
            assert!(
                then.0 == now.0 && (then.1 - now.1).abs() <= 1.0 && (then.2 - now.2).abs() <= 1.0,
                "표 {table:?}: {then:?} != {now:?}"
            );
        }
    }
}

#[test]
fn nothing_moves_when_a_resized_table_is_reopened() {
    let mut doc = open(include_bytes!(
        "../fixtures/pr7491_edited_indent/growth-20.hwp"
    ));
    let before = body_flow(&doc);
    doc.resize_table_cells_by_cell_path_native(
        0,
        1,
        &[(0, 0, 0)],
        "[{\"cellIdx\":0,\"heightDelta\":3000}]",
    )
    .expect("칸 키우기");
    assert!(
        body_flow(&doc)[&2].0 > before[&2].0,
        "표가 다음 쪽으로 밀린다"
    );
    assert_reopens_in_place(&doc);
    insert_picture(&mut doc, 1, 0);
    assert_reopens_in_place(&doc);
}

/// 표가 조금 자라 쪽마다 끝 문단이 다음 쪽으로 밀려도 저장된 옛 쪽 끝에 맞춰 줄을 쪽 밖에 두지 않는다. 내용보다
/// 낮은 칸 높이를 키워도 표가 그대로면 본문도 그대로다.
#[test]
fn pages_pushed_by_a_growing_table_break_alike_after_reopening() {
    let bytes = include_bytes!("../fixtures/table_equal_cell_sizes/original.hwp");
    for growth in [None, Some(1000), Some(3000)] {
        let mut doc = open(bytes);
        let (para, control) = *body_tables(&doc).keys().next().expect("표");
        let Control::Table(table) = &doc.document().sections[0].paragraphs[para].controls[control]
        else {
            panic!("표");
        };
        let to_content = table.common.height - table.cells[0].height;
        let delta = growth.map_or(1000, |growth| to_content + growth);
        let (pages, before) = (doc.page_count(), body_flow(&doc));
        doc.resize_table_cells_by_cell_path_native(
            0,
            para,
            &[(control, 0, 0)],
            &format!("[{{\"cellIdx\":0,\"heightDelta\":{delta}}}]"),
        )
        .expect("칸 키우기");
        let moved = body_flow(&doc)
            .iter()
            .find(|(para, now)| {
                let then = before[para];
                then.0 != now.0 || (then.1 - now.1).abs() > 0.5
            })
            .map(|(para, now)| (*para, before[para], *now));
        assert_eq!(moved.is_some(), growth.is_some(), "{growth:?} {moved:?}");
        assert_eq!(doc.page_count(), pages, "빈 쪽이 생기지 않는다");
        assert_reopens_in_place(&doc);
    }
}

#[test]
fn a_page_top_title_table_pushes_the_body_down_as_it_grows() {
    for name in ["title-body-edited.hwpx", "title-leading-edited.hwpx"] {
        let bytes = std::fs::read(format!("tests/fixtures/pr8144/{name}")).expect("견본");
        let mut doc = open(&bytes);
        let (flow, title) = (body_flow(&doc), body_tables(&doc)[&(1, 0)]);
        insert_picture(&mut doc, 1, 0);
        let grown = body_tables(&doc)[&(1, 0)].2 - title.2;
        assert!(grown > 50.0, "{name}: 그림이 들어가 제목 표가 자란다");
        for (para, then) in body_flow(&doc) {
            let before = flow[&para];
            assert!(
                para == 1 || (then.0 == before.0 && (then.1 - before.1 - grown).abs() <= 1.0),
                "{name} 문단 {para}: {before:?} -> {then:?}, 표 {grown}"
            );
        }
        assert_reopens_in_place(&doc);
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
    // lr-진단
    for (i, p) in doc.document().sections[0].paragraphs.iter().enumerate() {
        println!(
            "문단 {i} {:?}",
            p.line_segs
                .iter()
                .map(|l| (l.vertical_pos, l.line_height, l.tag))
                .collect::<Vec<_>>()
        );
        for c in &p.controls {
            if let Control::Table(t) = c {
                println!(
                    "표 {} 칸 {} v {} {:?}",
                    t.common.height,
                    t.cells[0].height,
                    t.common.vertical_offset as i32,
                    t.common.text_wrap
                );
            }
        }
    }
    println!("{before:?} 쪽 {}", doc.page_count());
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
