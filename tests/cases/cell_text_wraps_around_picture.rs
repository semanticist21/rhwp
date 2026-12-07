//! 관계형 회귀: 표 칸의 글이 어울림 그림을 피한다. 고정 rhwp는 칸 너비 그림을 넣으면 글이 그림 위에 겹쳤다.
//! 한/글 12.30에서 같은 칸에 같은 그림을 넣고 저장한 줄 자리(HWPUNIT)와 맞춘다. 너비가 찬 그림은 글을 그림
//! 아래로 내리고, 좁은 그림은 옆에 글을 둔다. 저장해 다시 연 파일과 그림을 지운 칸도 같은 계약을 지킨다.
//! 주석 갱신: 2026-12-04 KST(+09:00).
#![cfg(not(target_arch = "wasm32"))]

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

/// 첫 쪽 표 높이와 첫 칸 글줄의 (문단, 왼끝, 윗변). 좌표는 칸 안쪽 왼쪽 위 기준 HWPUNIT이다.
fn cell_flow(doc: &DocumentCore) -> (i32, Vec<(usize, i32, i32)>) {
    page_flow(doc, 0)
}

fn page_flow(doc: &DocumentCore, page: u32) -> (i32, Vec<(usize, i32, i32)>) {
    fn walk(
        node: &RenderNode,
        origin: (f64, f64),
        table: &mut f64,
        out: &mut Vec<(usize, i32, i32)>,
    ) {
        let hu = |px: f64| (px * 75.0).round() as i32;
        let origin = match &node.node_type {
            RenderNodeType::Table(_) => {
                *table = node.bbox.height;
                (node.bbox.x, node.bbox.y)
            }
            RenderNodeType::TextRun(run) if !run.text.trim().is_empty() => {
                if let Some(entry) = run.cell_context.as_ref().and_then(|ctx| ctx.path.first()) {
                    let row = (
                        entry.cell_para_index,
                        hu(node.bbox.x - origin.0) - 510,
                        hu(node.bbox.y - origin.1) - 141,
                    );
                    if entry.cell_index == 0 && out.last().is_none_or(|last| last.2 != row.2) {
                        out.push(row);
                    }
                }
                origin
            }
            _ => origin,
        };
        for child in &node.children {
            walk(child, origin, table, out);
        }
    }
    let (mut table, mut out) = (0.0, Vec::new());
    walk(
        &doc.build_page_render_tree(page).expect("쪽").root,
        (0.0, 0.0),
        &mut table,
        &mut out,
    );
    ((table * 75.0).round() as i32, out)
}

/// 첫 칸에 `paragraphs`를 적은 두 칸 표.
fn table_with(paragraphs: &[&str]) -> (DocumentCore, usize) {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().expect("새 문서");
    doc.create_table_native(0, 0, 0, 1, 2).expect("표");
    let host = doc.document().sections[0]
        .paragraphs
        .iter()
        .position(|para| para.controls.iter().any(|c| matches!(c, Control::Table(_))))
        .expect("표 문단");
    let control = table_control(&doc, host);
    for (index, text) in paragraphs.iter().enumerate() {
        if index > 0 {
            let end = paragraphs[index - 1].chars().count();
            doc.split_paragraph_in_cell_native(0, host, control, 0, index - 1, end, None)
                .expect("문단 나누기");
        }
        if !text.is_empty() {
            doc.insert_text_in_cell_native(0, host, control, 0, index, 0, text)
                .expect("칸 글");
        }
    }
    (doc, host)
}

fn table_control(doc: &DocumentCore, host: usize) -> usize {
    doc.document().sections[0].paragraphs[host]
        .controls
        .iter()
        .position(|control| matches!(control, Control::Table(_)))
        .expect("표")
}

/// 앱처럼 첫 칸 문단 기준 어울림 그림을 그 문단 왼쪽 위에 넣고 그 컨트롤 번호를 돌려준다.
fn insert_picture(
    doc: &mut DocumentCore,
    host: usize,
    para: usize,
    width: u32,
    height: u32,
) -> (String, usize) {
    let control = table_control(doc, host);
    doc.insert_picture_in_cell_native(
        0,
        host,
        0,
        &[(control, 0, para)],
        &PNG,
        width,
        height,
        1,
        1,
        "png",
        "그림",
        None,
        None,
    )
    .expect("칸 안 그림 넣기");
    let Control::Table(table) = &doc.document().sections[0].paragraphs[host].controls[control]
    else {
        panic!("표");
    };
    let picture = table.cells[0].paragraphs[para]
        .controls
        .iter()
        .position(|control| matches!(control, Control::Picture(_)))
        .expect("칸 그림");
    let path = format!("[{{\"controlIndex\":{control},\"cellIndex\":0,\"cellParaIndex\":{para}}}]");
    doc.set_cell_picture_properties_by_path_native(
        0,
        host,
        &path,
        picture,
        "{\"horzRelTo\":\"Para\",\"vertRelTo\":\"Para\",\"horzOffset\":0,\"vertOffset\":0}",
    )
    .expect("칸 그림 자리");
    (path, picture)
}

fn assert_close(actual: &(i32, Vec<(usize, i32, i32)>), height: i32, rows: &[(usize, i32, i32)]) {
    let close = (actual.0 - height).abs() <= 20
        && actual.1.len() == rows.len()
        && actual
            .1
            .iter()
            .zip(rows)
            .all(|(a, b)| a.0 == b.0 && (a.1 - b.1).abs() <= 20 && (a.2 - b.2).abs() <= 20);
    assert!(close, "한컴 {height} {rows:?}, 결과 {actual:?}");
}

/// 세션, HWP, HWPX 배치가 모두 한컴 줄 자리와 같다.
fn assert_everywhere(doc: &DocumentCore, height: i32, rows: &[(usize, i32, i32)]) {
    assert_close(&cell_flow(doc), height, rows);
    for bytes in [
        doc.export_hwp_native().expect("HWP 저장"),
        doc.export_hwpx_native().expect("HWPX 저장"),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).expect("열기");
        assert_close(&cell_flow(&reopened), height, rows);
    }
}

#[test]
fn text_goes_below_a_picture_as_wide_as_the_cell() {
    let (mut doc, host) = table_with(&["앞 문단 글", "뒤 문단 글입니다"]);
    insert_picture(&mut doc, host, 0, 19956, 6655);
    assert_everywhere(&doc, 9537, &[(0, 0, 6655), (1, 0, 8255)]);

    // 글 없는 그림 문단은 제자리에 남고 다음 문단이 그림 바로 아래에서 시작한다.
    let (mut doc, host) = table_with(&["", "빈 문단 뒤 글입니다"]);
    insert_picture(&mut doc, host, 0, 19956, 6655);
    assert_everywhere(&doc, 7937, &[(1, 0, 6655)]);
}

#[test]
fn text_stays_beside_a_narrow_picture() {
    let (mut doc, host) = table_with(&["앞 문단 글", "뒤 문단 글입니다"]);
    let before = cell_flow(&doc);
    let (path, picture) = insert_picture(&mut doc, host, 0, 9600, 9600);
    assert_everywhere(&doc, 9882, &[(0, 9600, 0), (1, 9600, 1600)]);

    doc.delete_cell_picture_control_by_path_native(0, host, &path, picture)
        .expect("그림 지우기");
    // 넓힌 칸은 남고 글만 전폭으로 돌아온다.
    let after = cell_flow(&doc).1;
    let top = after[0].2;
    assert_eq!(
        after
            .iter()
            .map(|row| (row.0, row.1, row.2 - top))
            .collect::<Vec<_>>(),
        before.1,
        "그림을 지우면 글이 제자리로 돌아온다"
    );
}

/// 쪽을 넘는 칸에서도 글이 그림을 피하고, 쪽 끝에 들어가지 않는 그림은 온전히 다음 쪽에 온다.
#[test]
fn text_keeps_clear_of_the_picture_in_a_cell_split_across_pages() {
    let lines = vec!["줄"; 60];
    // (그림 문단, 너비, 쪽, 그 쪽에서 볼 줄). 한컴 12.30 저장본과 같은 자리다.
    let cases: [(usize, u32, u32, &[(usize, i32, i32)]); 3] = [
        (
            5,
            9600,
            0,
            &[(5, 9600, 8000), (10, 9600, 16000), (11, 0, 17600)],
        ),
        (5, 19956, 0, &[(5, 0, 17600), (6, 0, 19200)]),
        // 그림이 앞 쪽 끝에 들어가지 않으면 한컴은 앵커 줄과 그 뒤 줄을 앞 쪽에 전체 폭으로 남기고 그림만
        // 다음 쪽 위끝에 둔다. 다음 쪽 줄은 0부터 다시 세고 그림 옆 줄은 비켜난다(`hancom-split-38.hwpx`).
        (
            38,
            9600,
            1,
            &[(40, 9600, 0), (45, 9600, 8000), (46, 0, 9600)],
        ),
    ];
    for (para, width, page, rows) in cases {
        let (mut doc, host) = table_with(&lines);
        insert_picture(&mut doc, host, para, width, 9600);
        let reopened = [
            doc.export_hwp_native().expect("HWP 저장"),
            doc.export_hwpx_native().expect("HWPX 저장"),
        ]
        .map(|bytes| DocumentCore::from_bytes(&bytes).expect("열기"));
        for doc in [&doc, &reopened[0], &reopened[1]] {
            if para == 38 {
                let first = page_flow(doc, 0).1;
                assert!(
                    first.iter().any(|line| line.0 == 39 && line.1.abs() <= 20),
                    "앵커 뒤 줄도 앞 쪽에 전체 폭으로 남는다 {first:?}"
                );
            }
            let flow = page_flow(doc, page).1;
            for row in rows {
                assert!(
                    flow.iter().any(|line| line.0 == row.0
                        && (line.1 - row.1).abs() <= 20
                        && (line.2 - row.2).abs() <= 20),
                    "{para}번 문단 그림: {row:?}가 없다 {flow:?}"
                );
            }
        }
    }
}

/// 한/글 12.30이 저장한 칸 폭 어울림 그림. 빈 그림 문단의 줄은 폭이 0이고 다음 문단은 그림 아래에 있다.
#[test]
fn text_saved_by_hancom_below_a_picture_as_wide_as_the_cell_stays_below_it() {
    let doc = DocumentCore::from_bytes(include_bytes!(
        "../fixtures/cell_split_picture/hancom-cell-full-width-square.hwpx"
    ))
    .expect("견본");
    assert_close(&cell_flow(&doc), 7937, &[(1, 0, 6655)]);
}

/// 한/글 12.30이 저장한 쪽에 걸친 칸. 그림은 글이 비켜난 자리에 놓인다.
#[test]
fn a_picture_saved_by_hancom_sits_above_the_text_it_pushed_in_a_split_cell() {
    let doc = DocumentCore::from_bytes(include_bytes!(
        "../fixtures/cell_split_picture/hancom-cell-wide.hwpx"
    ))
    .expect("견본");
    let layout: serde_json::Value =
        serde_json::from_str(&doc.get_page_control_layout_native(0).expect("배치")).expect("JSON");
    let top = |kind: &str| {
        let controls = layout["controls"].as_array().expect("개체");
        let control = controls.iter().find(|control| control["type"] == kind);
        control.expect(kind)["y"].as_f64().expect("y")
    };
    let picture = ((top("image") - top("table")) * 75.0).round() as i32 - 141;
    let (_, rows) = cell_flow(&doc);
    let text = rows.iter().find(|row| row.0 == 5).expect("그림 문단").2;
    assert!(
        (picture - 8000).abs() <= 20 && (text - 17600).abs() <= 20,
        "그림 {picture}, 글 {text}"
    );
}

/// 한/글 12.30이 저장한 쪽에 걸친 칸(60줄, 38번 문단에 9600 너비 어울림 그림). 한컴은 그림이 앞 쪽 끝에
/// 들어가지 않으면 앵커 줄과 그 뒤 줄을 앞 쪽에 전체 폭으로 두고 그림만 다음 쪽 칸 위끝에 놓는다. 다음 쪽
/// 줄은 세로 자리를 0부터 다시 세고 그림 옆 줄은 그림 너비만큼 비켜난다. 그림은 한 번만 그린다.
#[test]
fn a_picture_hancom_moved_to_the_next_page_of_a_split_cell_opens_that_page() {
    let doc = DocumentCore::from_bytes(include_bytes!(
        "../fixtures/cell_split_picture/hancom-split-38.hwpx"
    ))
    .expect("견본");
    let images = |page: u32| {
        let layout: serde_json::Value =
            serde_json::from_str(&doc.get_page_control_layout_native(page).expect("배치"))
                .expect("JSON");
        layout["controls"]
            .as_array()
            .expect("개체")
            .iter()
            .filter(|control| control["type"] == "image")
            .count()
    };
    assert_eq!((images(0), images(1)), (0, 1), "그림은 다음 쪽에만 있다");
    let first = page_flow(&doc, 0).1;
    assert!(
        first.iter().any(|line| line.0 == 39 && line.1.abs() <= 20)
            && first.iter().all(|line| line.0 <= 39 && line.1.abs() <= 20),
        "앞 쪽은 39번 문단까지 전체 폭이다 {first:?}"
    );
    let next = page_flow(&doc, 1).1;
    for row in [(40, 9600, 0), (45, 9600, 8000), (46, 0, 9600)] {
        assert!(
            next.iter().any(|line| line.0 == row.0
                && (line.1 - row.1).abs() <= 20
                && (line.2 - row.2).abs() <= 20),
            "{row:?}가 없다 {next:?}"
        );
    }
}
