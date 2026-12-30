//! 관계형 회귀: 키운 표 칸에 그림을 넣고 옮겨도 칸이 그림 높이로 줄지 않는다. 고정 rhwp는 칸 그림의 자리를
//! 맞추며 칸 높이를 그림 높이(+안 여백)로 덮어써, 표 크기를 조절해 키운 표(또는 그림보다 글이 높은 칸)가
//! 그림을 넣는 순간 줄고 뒤 본문이 올라갔다(사용자 보고: 붙여넣은 표 크기 조절 → 저장 → 칸에 그림 넣기).
//! 한/글 12.30은 칸에 그림을 넣어도 칸 높이(cellSz)를 줄이지 않는다
//! (`issue_6874/seizure-list-hancom-2020.hwpx` 큰 표 첫 칸에 넣고 한컴이 저장한 파일: 칸 2968 그대로).
//! 그림이 행을 키워도 칸 높이는 그대로고 표 높이(sz)만 따라가므로, 그림을 지우거나 줄이거나 칸 흐름에서 빼면
//! 행이 제 높이로 돌아온다(`samples/ta-pic-001-r*.hwp` 한컴 저장본: 칸은 모두 17476, 표는 19924·45025·18958).
//! 주석 갱신: 2026-12-05 KST(+09:00). 쪽·픽셀 좌표는 고정하지 않는다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

const SAMPLE: &str = "tests/fixtures/table_equal_cell_sizes/original.hwp";

const PNG: [u8; 65] = [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60,
    0x82,
];

/// 쪽 1 첫 본문 표의 (문단, 컨트롤, 윗변, 아랫변).
fn first_table(doc: &DocumentCore) -> (usize, usize, f64, f64) {
    fn find(node: &RenderNode) -> Option<(usize, usize, f64, f64)> {
        if let RenderNodeType::Table(table) = &node.node_type {
            if let (None, Some(para), Some(control)) =
                (&table.cell_context, table.para_index, table.control_index)
            {
                return Some((para, control, node.bbox.y, node.bbox.y + node.bbox.height));
            }
        }
        node.children.iter().find_map(find)
    }
    find(&doc.build_page_render_tree(0).expect("쪽 1").root).expect("쪽 1 본문 표")
}

#[test]
fn picture_in_a_grown_cell_keeps_the_cell_height() {
    let mut doc = DocumentCore::from_bytes(&std::fs::read(SAMPLE).expect("견본")).expect("열기");
    let (para, control, _, _) = first_table(&doc);
    doc.resize_table_cells_by_cell_path_native(
        0,
        para,
        &[(control, 0, 0)],
        "[{\"cellIdx\":0,\"heightDelta\":3000}]",
    )
    .expect("칸 키우기");
    let mut doc =
        DocumentCore::from_bytes(&doc.export_hwp_native().expect("저장")).expect("다시 열기");
    let (_, _, top, bottom) = first_table(&doc);

    doc.insert_picture_in_cell_native(
        0,
        para,
        0,
        &[(control, 0, 0)],
        &PNG,
        1000,
        1000,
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
    doc.set_cell_picture_properties_by_path_native(0, para, &path, picture, "{\"vertOffset\":100}")
        .expect("칸 그림 옮기기");

    let (_, _, after_top, after_bottom) = first_table(&doc);
    assert!(
        (after_top - top).abs() <= 0.5,
        "표 윗변: {after_top:.2} != {top:.2}"
    );
    assert!(
        after_bottom >= bottom - 0.5,
        "작은 그림을 넣어도 키운 표가 줄지 않는다: {after_bottom:.2} < {bottom:.2}"
    );
}

/// 첫 본문 표의 (문단, 컨트롤, 선언 높이, 칸 높이들).
fn declared(doc: &DocumentCore) -> (usize, usize, u32, Vec<u32>) {
    doc.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(para, paragraph)| {
            paragraph
                .controls
                .iter()
                .enumerate()
                .find_map(|(control, item)| match item {
                    Control::Table(table) => Some((
                        para,
                        control,
                        table.common.height,
                        table.cells.iter().map(|cell| cell.height).collect(),
                    )),
                    _ => None,
                })
        })
        .expect("본문 표")
}

fn drawn_height(doc: &DocumentCore) -> f64 {
    let (_, _, top, bottom) = first_table(doc);
    bottom - top
}

#[test]
fn the_row_returns_to_its_height_when_its_picture_goes_away() {
    for (inline_table, inline_picture) in
        [(true, true), (true, false), (false, true), (false, false)]
    {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().expect("빈 문서");
        doc.create_table_ex_native(0, 0, 0, 2, 2, inline_table, None, None)
            .expect("표");
        let (para, control, height, cells) = declared(&doc);
        let drawn = drawn_height(&doc);
        let path = format!("[{{\"controlIndex\":{control},\"cellIndex\":0,\"cellParaIndex\":0}}]");
        doc.insert_picture_in_cell_native(
            0,
            para,
            0,
            &[(control, 0, 0)],
            &PNG,
            9600,
            9600,
            1,
            1,
            "png",
            "그림",
            None,
            None,
        )
        .expect("칸 안 그림 넣기");
        let set = |doc: &mut DocumentCore, props: &str| {
            doc.set_cell_picture_properties_by_path_native(0, para, &path, 0, props)
                .expect("칸 그림 속성");
        };
        set(
            &mut doc,
            &format!("{{\"treatAsChar\":{inline_picture},\"vertOffset\":0}}"),
        );
        let what = format!("글자처럼 취급: 표 {inline_table}, 그림 {inline_picture}");
        let near = |doc: &DocumentCore, extra: f64, step: &str| {
            let now = drawn_height(doc);
            assert!(
                (now - drawn - extra).abs() <= 1.5,
                "{what}, {step}: 표 {now:.1}px, 처음 {drawn:.1}px + {extra:.1}px"
            );
            assert_eq!(declared(doc).3, cells, "{what}, {step}: 칸 높이는 그대로다");
        };
        let grown = drawn_height(&doc);
        assert!(grown > drawn + 100.0, "{what}: 그림이 행을 키운다");

        for saved in [
            doc.export_hwp_native().expect("HWP 저장"),
            doc.export_hwpx_native().expect("HWPX 저장"),
        ] {
            let mut reopened = DocumentCore::from_bytes(&saved).expect("다시 열기");
            near(&reopened, grown - drawn, "다시 열기");
            reopened
                .delete_cell_picture_control_by_path_native(0, para, &path, 0)
                .expect("그림 지우기");
            near(&reopened, 0.0, "다시 열어 지우기");
        }

        set(&mut doc, "{\"height\":3600}");
        near(&doc, grown - drawn - 80.0, "그림 줄이기");
        if !inline_picture {
            set(&mut doc, "{\"restrictInPage\":false}");
            near(&doc, 0.0, "칸 흐름에서 빼기");
            set(&mut doc, "{\"restrictInPage\":true}");
        }
        doc.delete_cell_picture_control_by_path_native(0, para, &path, 0)
            .expect("그림 지우기");
        near(&doc, 0.0, "지우기");
        assert!(
            declared(&doc).2.abs_diff(height) <= 10,
            "{what}: 저장할 표 높이도 돌아온다: {} != {height}",
            declared(&doc).2
        );
    }
}

/// 쪽 1 본문 표의 첫 칸 (윗변, 높이).
fn first_cell(doc: &DocumentCore, para: usize) -> (f64, f64) {
    fn cell(node: &RenderNode) -> Option<(f64, f64)> {
        if matches!(node.node_type, RenderNodeType::TableCell(_)) {
            return Some((node.bbox.y, node.bbox.height));
        }
        node.children.iter().find_map(cell)
    }
    fn find(node: &RenderNode, para: usize) -> Option<(f64, f64)> {
        match &node.node_type {
            RenderNodeType::Table(table)
                if table.cell_context.is_none() && table.para_index == Some(para) =>
            {
                cell(node)
            }
            _ => node.children.iter().find_map(|child| find(child, para)),
        }
    }
    find(&doc.build_page_render_tree(0).expect("쪽 1").root, para).expect("쪽 1 본문 표 칸")
}

/// 문서의 `para` 문단 표 첫 칸에 100px 그림을 넣는다.
fn insert_picture(doc: &mut DocumentCore, para: usize) {
    doc.insert_picture_in_cell_native(
        0,
        para,
        0,
        &[(0, 0, 0)],
        &PNG,
        7500,
        7500,
        1,
        1,
        "png",
        "그림",
        None,
        None,
    )
    .expect("칸 안 그림 넣기");
}

/// 문서의 `para` 문단 표 첫 칸에 100px 그림을 넣고 속성을 정한다.
fn add_picture(doc: &mut DocumentCore, para: usize, props: &str) {
    insert_picture(doc, para);
    let Control::Table(table) = &doc.document().sections[0].paragraphs[para].controls[0] else {
        panic!("표");
    };
    let picture = table.cells[0].paragraphs[0]
        .controls
        .iter()
        .position(
            |control| matches!(control, Control::Picture(picture) if picture.common.width == 7500),
        )
        .expect("넣은 그림");
    let path = "[{\"controlIndex\":0,\"cellIndex\":0,\"cellParaIndex\":0}]";
    doc.set_cell_picture_properties_by_path_native(0, para, path, picture, props)
        .expect("칸 그림 속성");
}

#[test]
fn the_row_holds_the_caption_of_a_wrapped_picture_beside_an_inline_one() {
    // 첫 칸에 아래 캡션이 있는 어울림 그림이 있다. 캡션까지의 높이가 새 그림보다 높다.
    const CAPTIONED: &str = "tests/fixtures/caption_in_caption/table-caption-in-caption.hwp";
    let mut doc = DocumentCore::from_bytes(&std::fs::read(CAPTIONED).expect("견본")).expect("열기");
    let before = first_cell(&doc, 5).1;
    add_picture(&mut doc, 5, "{\"treatAsChar\":true}");
    let after = first_cell(&doc, 5).1;
    assert!(
        after >= before - 0.5,
        "캡션이 잘린다: {after:.1} < {before:.1}"
    );
}

#[test]
fn a_wrapped_picture_grows_its_row_in_an_overlay_table_that_spans_pages() {
    const OVERLAY: &str = "samples/pk40991_overlay_nested/grow-tail-only-continuation.hwpx";
    let mut doc = DocumentCore::from_bytes(&std::fs::read(OVERLAY).expect("견본")).expect("열기");
    let before = first_cell(&doc, 1).1;
    add_picture(
        &mut doc,
        1,
        "{\"treatAsChar\":false,\"textWrap\":\"Square\",\"vertOffset\":0}",
    );
    assert_eq!(doc.page_count(), 2, "표가 두 쪽에 걸친다");
    let after = first_cell(&doc, 1).1;
    assert!(
        after >= before + 75.0,
        "그림이 잘린다: {after:.1}, 처음 {before:.1}"
    );
}

#[test]
fn the_body_below_a_table_without_stored_lines_moves_with_its_picture() {
    const UNSTORED: &str = "tests/fixtures/issue8834/36387608-approval-original.hwpx";
    let mut doc = DocumentCore::from_bytes(&std::fs::read(UNSTORED).expect("견본")).expect("열기");
    let before = first_cell(&doc, 6).0;
    insert_picture(&mut doc, 4);
    let after = first_cell(&doc, 6).0;
    assert!(
        after >= before + 50.0,
        "다음 표가 겹친다: {after:.1}, 처음 {before:.1}"
    );
}

#[test]
fn a_picture_in_a_table_stored_taller_than_its_row_fits_the_row_to_its_content() {
    // 표 높이(10386)가 행보다 크게 적힌 표다. 한컴 2024는 이런 표를 열 때부터 행 높이로 그린다(12000으로 적은 8000짜리
    // 표가 8000). 표 높이를 내용과 행에 번갈아 맞추면 쪽 나누기가 끝나지 않는다.
    const TALL: &str = "tests/fixtures/group_textbox_cell/cell-group-textbox.hwp";
    let mut doc = DocumentCore::from_bytes(&std::fs::read(TALL).expect("견본")).expect("열기");
    insert_picture(&mut doc, 1);
    let row = first_cell(&doc, 1).1;
    let height = f64::from(declared(&doc).2) * 96.0 / 7200.0;
    assert!((row - height).abs() <= 1.0, "행 {row:.1}, 표 {height:.1}");
}

#[test]
fn deleting_a_picture_the_text_wrapped_around_gives_the_text_the_full_cell_width() {
    for wrap in ["Square", "TopAndBottom"] {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().expect("빈 문서");
        doc.create_table_ex_native(0, 0, 0, 2, 1, false, None, None)
            .expect("표");
        let (para, control, ..) = declared(&doc);
        doc.insert_text_in_cell_native(
            0,
            para,
            control,
            0,
            0,
            0,
            "[별지 제13호서식] <개정 2007.11.6> 가나다라마바사",
        )
        .expect("칸 글");
        let before = first_cell(&doc, para).1;
        let path = format!("[{{\"controlIndex\":{control},\"cellIndex\":0,\"cellParaIndex\":0}}]");
        let inserted: serde_json::Value = serde_json::from_str(
            &doc.insert_picture_in_cell_native(
                0,
                para,
                0,
                &[(control, 0, 0)],
                &PNG,
                7500,
                7500,
                1,
                1,
                "png",
                "그림",
                None,
                None,
            )
            .expect("칸 안 그림 넣기"),
        )
        .expect("JSON");
        let picture = inserted["controlIdx"].as_u64().expect("그림 번호") as usize;
        doc.set_cell_picture_properties_by_path_native(
            0,
            para,
            &path,
            picture,
            &format!("{{\"treatAsChar\":false,\"textWrap\":\"{wrap}\",\"vertOffset\":0}}"),
        )
        .expect("칸 그림 속성");
        assert!(
            first_cell(&doc, para).1 > before + 50.0,
            "{wrap}: 그림이 행을 키운다"
        );
        doc.delete_cell_picture_control_by_path_native(0, para, &path, picture)
            .expect("그림 지우기");
        let Control::Table(table) = &doc.document().sections[0].paragraphs[para].controls[control]
        else {
            panic!("표");
        };
        let lines = &table.cells[0].paragraphs[0].line_segs;
        assert_eq!(lines.len(), 1, "{wrap}: 글이 그림 옆 폭으로 접힌 채 남는다");
        let after = first_cell(&doc, para).1;
        assert!(
            (after - before).abs() <= 1.0,
            "{wrap}: 행이 돌아오지 않는다: {after:.1}, 처음 {before:.1}"
        );
    }
}

#[test]
fn typing_and_deleting_in_a_row_stretched_by_the_table_size_keeps_the_row() {
    // 칸 높이(282)보다 표 높이(10386)가 커서 불러온 행이 표 크기로 늘어나 있다.
    const TALL: &str = "tests/fixtures/group_textbox_cell/cell-group-textbox.hwp";
    let loaded = DocumentCore::from_bytes(&std::fs::read(TALL).expect("견본")).expect("열기");
    for (format, bytes) in [
        ("HWP", std::fs::read(TALL).expect("견본")),
        ("HWPX", loaded.export_hwpx_native().expect("HWPX 저장")),
    ] {
        let mut doc = DocumentCore::from_bytes(&bytes).expect("열기");
        let (_, _, height, _) = declared(&doc);
        let before = first_cell(&doc, 1).1;
        doc.insert_text_in_cell_native(0, 1, 0, 0, 0, 0, "가")
            .expect("글자 넣기");
        doc.delete_text_in_cell_native(0, 1, 0, 0, 0, 0, 1)
            .expect("글자 지우기");
        assert_eq!(declared(&doc).2, height, "{format}: 표 높이");
        let after = first_cell(&doc, 1).1;
        assert!(
            (after - before).abs() <= 0.5,
            "{format}: 행이 준다: {after:.1}, 처음 {before:.1}"
        );
    }
}

#[test]
fn a_take_place_picture_keeps_an_inline_table_below_body_text_on_its_page() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().expect("빈 문서");
    for para in 0..10 {
        doc.insert_text_native(0, para, 0, "줄").expect("글");
        doc.split_paragraph_native(0, para, 1, None)
            .expect("문단 나누기");
    }
    doc.create_table_ex_native(0, 10, 0, 1, 1, true, None, None)
        .expect("표");
    let (para, control, ..) = declared(&doc);
    let top = first_cell(&doc, para).0;
    doc.insert_picture_in_cell_native(
        0,
        para,
        0,
        &[(control, 0, 0)],
        &PNG,
        4500,
        4500,
        1,
        1,
        "png",
        "그림",
        None,
        None,
    )
    .expect("칸 안 그림 넣기");
    let path = format!("[{{\"controlIndex\":{control},\"cellIndex\":0,\"cellParaIndex\":0}}]");
    doc.set_cell_picture_properties_by_path_native(
        0,
        para,
        &path,
        0,
        "{\"treatAsChar\":false,\"textWrap\":\"TopAndBottom\"}",
    )
    .expect("자리 차지");
    // 줄의 세로 위치를 0으로 두면 본문 아래 표의 줄이 쪽 맨 위가 되어 표가 다음 쪽으로 넘어간다.
    let after = first_cell(&doc, para).0;
    assert!(
        (after - top).abs() <= 1.0,
        "표가 제자리에 있지 않다: {after:.1}, 처음 {top:.1}"
    );
}

#[test]
fn a_table_made_with_row_heights_keeps_the_height_it_draws() {
    // 앱의 표 만들기(높이 지정)·표 그리기처럼 첫 셀 높이를 정하고 나머지 셀을 같은 높이 값으로 맞춘다.
    for (rows, row_height) in [(5u16, 1600u32), (2, 10000)] {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().expect("빈 문서");
        doc.create_table_ex_native(0, 0, 0, rows, 2, false, None, None)
            .expect("표");
        let (para, control, _, cells) = declared(&doc);
        doc.set_cell_properties_native(
            0,
            para,
            control,
            0,
            &format!("{{\"height\":{row_height}}}"),
        )
        .expect("첫 셀 높이");
        let updates: Vec<String> = (1..cells.len())
            .map(|cell| format!("{{\"cellIdx\":{cell},\"widthDelta\":0,\"height\":{row_height}}}"))
            .collect();
        doc.resize_table_cells_by_cell_path_native(
            0,
            para,
            &[(control, 0, 0)],
            &format!("[{}]", updates.join(",")),
        )
        .expect("나머지 셀 높이");
        let expected = u32::from(rows) * row_height;
        let saved =
            DocumentCore::from_bytes(&doc.export_hwp_native().expect("저장")).expect("다시 열기");
        for (label, doc) in [("편집", &doc), ("다시 연 HWP", &saved)] {
            let height = declared(doc).2;
            assert!(
                height.abs_diff(expected) <= 10,
                "{rows}줄 {label}: 표 높이 {height}, 줄 높이 합 {expected}"
            );
        }
    }
}

#[test]
fn a_row_of_a_table_stored_taller_than_it_reopens_as_edited_after_a_cell_picture() {
    // 표 높이(10386)가 칸 높이(282)보다 크게 적힌 표다. 고치면 행이 내용 높이가 된다. 그림 둘레로 다시 짠 칸 줄이
    // 합성 줄로 남으면 저장 파일에 줄이 빠져 다시 연 행의 높이가 달라진다.
    const TALL: &str = "tests/fixtures/group_textbox_cell/cell-group-textbox.hwp";
    let path = "[{\"controlIndex\":0,\"cellIndex\":0,\"cellParaIndex\":0}]";
    for inline in [false, true] {
        let mut doc = DocumentCore::from_bytes(&std::fs::read(TALL).expect("견본")).expect("열기");
        let inserted: serde_json::Value = serde_json::from_str(
            &doc.insert_picture_in_cell_native(
                0,
                1,
                0,
                &[(0, 0, 0)],
                &PNG,
                2000,
                2000,
                1,
                1,
                "png",
                "그림",
                None,
                None,
            )
            .expect("칸 안 그림 넣기"),
        )
        .expect("JSON");
        let picture = inserted["controlIdx"].as_u64().expect("그림 번호") as usize;
        if inline {
            doc.set_cell_picture_properties_by_path_native(
                0,
                1,
                path,
                picture,
                "{\"treatAsChar\":true}",
            )
            .expect("글자처럼");
        }
        let picture_row = first_cell(&doc, 1).1;
        let with_picture = [
            ("HWP", doc.export_hwp_native().expect("HWP 저장")),
            ("HWPX", doc.export_hwpx_native().expect("HWPX 저장")),
        ];
        doc.delete_cell_picture_control_by_path_native(0, 1, path, picture)
            .expect("그림 지우기");
        let deleted_row = first_cell(&doc, 1).1;
        assert!(
            // 글 두 줄(1600 + 1000)과 위아래 안 여백 282.
            (deleted_row - 2882.0 * 96.0 / 7200.0).abs() <= 0.5,
            "{deleted_row:.1}"
        );
        let deleted = [
            ("HWP", doc.export_hwp_native().expect("HWP 저장")),
            ("HWPX", doc.export_hwpx_native().expect("HWPX 저장")),
        ];
        for (step, edited, saves) in [
            ("그림", picture_row, with_picture),
            ("지운 뒤", deleted_row, deleted),
        ] {
            for (format, bytes) in saves {
                let reopened = DocumentCore::from_bytes(&bytes).expect("다시 열기");
                let row = first_cell(&reopened, 1).1;
                assert!(
                    (row - edited).abs() <= 0.5,
                    "글자처럼 {inline} {step} {format}: 다시 연 행 {row:.1}, 편집한 행 {edited:.1}"
                );
            }
        }
    }
}

#[test]
fn deleting_a_cell_picture_returns_the_table_to_its_loaded_height() {
    // 칸 줄을 저장 줄로 두면 그림이 내린 줄 자리(어울림 띠, 글자처럼 그림 줄 뒤 문단)가 지운 뒤에도,
    // 어울림 그림을 글자처럼으로 바꾼 뒤에도 그대로 남아 표가 그림을 넣었을 때 높이로 머물렀다.
    for (file, inline) in [
        (
            "tests/fixtures/stored_inline_table_suffix/two-digits-table-wrap-2020.hwp",
            false,
        ),
        (
            "tests/fixtures/issue_6874/seizure-list-candidate.hwpx",
            false,
        ),
        (
            "tests/fixtures/issue9276-windows-direct-pdf/guide.hwpx",
            true,
        ),
        // 어울림으로 넣어 띠가 내린 줄을 글자처럼으로 바꾼 뒤 지운다.
        (
            "tests/fixtures/stored_inline_table_suffix/two-digits-wrap-2020.hwp",
            true,
        ),
    ] {
        let mut doc = DocumentCore::from_bytes(&std::fs::read(file).expect("견본")).expect("열기");
        let (para, control, height, _) = declared(&doc);
        let loaded = drawn_height(&doc);
        let path = format!("[{{\"controlIndex\":{control},\"cellIndex\":0,\"cellParaIndex\":0}}]");
        let inserted: serde_json::Value = serde_json::from_str(
            &doc.insert_picture_in_cell_native(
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
            .expect("칸 안 그림 넣기"),
        )
        .expect("JSON");
        let picture = inserted["controlIdx"].as_u64().expect("그림 번호") as usize;
        let props = format!("{{\"vertOffset\":0,\"treatAsChar\":{inline}}}");
        doc.set_cell_picture_properties_by_path_native(0, para, &path, picture, &props)
            .expect("그림 속성");
        doc.delete_cell_picture_control_by_path_native(0, para, &path, picture)
            .expect("그림 지우기");
        assert_eq!(declared(&doc).2, height, "{file}: 표 높이");
        let drawn = drawn_height(&doc);
        assert!(
            (drawn - loaded).abs() <= 0.5,
            "{file}: 지운 뒤 {drawn:.1}, 처음 {loaded:.1}"
        );
        let saved = if file.ends_with(".hwpx") {
            doc.export_hwpx_native().expect("HWPX 저장")
        } else {
            doc.export_hwp_native().expect("HWP 저장")
        };
        let reopened = DocumentCore::from_bytes(&saved).expect("다시 열기");
        let drawn = drawn_height(&reopened);
        assert!(
            (drawn - loaded).abs() <= 0.5,
            "{file}: 다시 연 표 {drawn:.1}, 처음 {loaded:.1}"
        );
    }
}

#[test]
fn a_take_place_picture_moves_the_line_holding_an_inline_table_after_text() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().expect("빈 문서");
    let text = "가나다라마바사아자차카타파하".repeat(10);
    doc.insert_text_native(0, 0, 0, &text).expect("글");
    doc.create_table_ex_native(0, 0, text.chars().count(), 1, 1, true, None, None)
        .expect("표");
    let (para, control, ..) = declared(&doc);
    let inserted: serde_json::Value = serde_json::from_str(
        &doc.insert_picture_in_cell_native(
            0,
            para,
            0,
            &[(control, 0, 0)],
            &PNG,
            4500,
            4500,
            1,
            1,
            "png",
            "그림",
            None,
            None,
        )
        .expect("칸 안 그림 넣기"),
    )
    .expect("JSON");
    let picture = inserted["controlIdx"].as_u64().expect("그림 번호") as usize;
    let path = format!("[{{\"controlIndex\":{control},\"cellIndex\":0,\"cellParaIndex\":0}}]");
    doc.set_cell_picture_properties_by_path_native(
        0,
        para,
        &path,
        picture,
        "{\"treatAsChar\":false,\"textWrap\":\"TopAndBottom\"}",
    )
    .expect("자리 차지");
    let lines = |doc: &DocumentCore| -> Vec<i32> {
        doc.document().sections[0].paragraphs[para]
            .line_segs
            .iter()
            .map(|line| line.vertical_pos)
            .collect()
    };
    let before = lines(&doc);
    assert!(before.len() > 1, "표가 글 뒤 줄에 있어야 한다: {before:?}");
    // 쪽 영역 제한을 끄면 그림이 표가 놓인 줄을 그림 높이만큼 내린다. 앞 글 줄은 제자리다.
    doc.set_cell_picture_properties_by_path_native(
        0,
        para,
        &path,
        picture,
        "{\"restrictInPage\":false}",
    )
    .expect("쪽 영역 제한 끄기");
    let after = lines(&doc);
    let last = before.len() - 1;
    assert_eq!(after[..last], before[..last], "표 앞 글 줄이 움직인다");
    assert!(
        after[last] >= before[last] + 4500 - 10,
        "표가 놓인 줄이 그림만큼 내려가지 않는다: {} → {}",
        before[last],
        after[last]
    );
    // 그림을 지우면 그림이 내린 줄이 제자리로 돌아온다.
    doc.delete_cell_picture_control_by_path_native(0, para, &path, picture)
        .expect("그림 지우기");
    let deleted = lines(&doc);
    assert_eq!(deleted[..last], before[..last], "표 앞 글 줄이 움직인다");
    assert!(
        (deleted[last] - before[last]).abs() <= 10,
        "그림을 지워도 표가 놓인 줄이 내려가 있다: {} → {}",
        before[last],
        deleted[last]
    );
}

#[test]
fn resizing_a_row_of_a_table_stored_taller_than_its_rows_sets_that_row() {
    // 표 높이(20000)가 행 높이 합보다 크게 적힌 표다. 고친 표는 한컴 2024처럼 행 높이의 합이다(12000으로 적은
    // 8000짜리 표가 8000). 끈 행은 정한 높이가 되고 나머지 행은 내용 높이다.
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().expect("빈 문서");
    doc.create_table_ex_native(0, 0, 0, 3, 2, false, None, None)
        .expect("표");
    let (para, control, ..) = declared(&doc);
    let Control::Table(table) =
        &mut doc.document_mut().sections[0].paragraphs[para].controls[control]
    else {
        panic!("표");
    };
    // 다시 연 표는 저장 줄이 있는 칸의 행만 표 높이로 늘리므로 칸 줄을 저장 줄로 둔다.
    for line in table
        .cells
        .iter_mut()
        .flat_map(|cell| cell.paragraphs.iter_mut())
        .flat_map(|para| para.line_segs.iter_mut())
    {
        line.tag &= !rhwp::model::paragraph::LineSeg::TAG_IMPLEMENTATION_PROPERTY;
    }
    table.common.height = 20000;
    let mut doc =
        DocumentCore::from_bytes(&doc.export_hwpx_native().expect("저장")).expect("다시 열기");
    assert_eq!(declared(&doc).2, 20000, "늘린 표");
    let px = |hu: u32| f64::from(hu) * 96.0 / 7200.0;
    assert!(
        (drawn_height(&doc) - px(20000)).abs() <= 1.0,
        "행을 표 높이로 늘려 그린다: {:.1}",
        drawn_height(&doc)
    );

    doc.resize_table_cells_by_cell_path_native(
        0,
        para,
        &[(control, 0, 0)],
        "[{\"cellIdx\":0,\"height\":6766},{\"cellIdx\":1,\"height\":6766}]",
    )
    .expect("첫 행 키우기");
    assert_eq!(declared(&doc).2, 6766 + 2 * 1282, "행 크기 조절");
    assert!(
        (drawn_height(&doc) - px(6766 + 2 * 1282)).abs() <= 1.0,
        "그린 표 {:.1}",
        drawn_height(&doc)
    );
}

#[test]
fn resizing_the_row_of_a_one_row_table_stored_taller_than_it_sets_the_table_height() {
    // 표 높이(10386)가 칸 높이(282)보다 크게 적힌 한 행 표도 정한 행 높이가 표 높이다.
    const TALL: &str = "tests/fixtures/group_textbox_cell/cell-group-textbox.hwp";
    let mut doc = DocumentCore::from_bytes(&std::fs::read(TALL).expect("견본")).expect("열기");
    let (para, control, ..) = declared(&doc);
    doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, "가")
        .expect("칸 글");
    doc.resize_table_cells_by_cell_path_native(
        0,
        para,
        &[(control, 0, 0)],
        "[{\"cellIdx\":0,\"height\":10486}]",
    )
    .expect("행 키우기");
    let resized = declared(&doc).2;
    let row = first_cell(&doc, para).1;
    assert!(
        resized == 10486 && (row - f64::from(resized) * 96.0 / 7200.0).abs() <= 1.0,
        "표 높이 {resized}, 그린 행 {row:.1}"
    );
}

#[test]
fn deleting_a_wrapped_picture_in_a_text_box_restacks_the_text_below() {
    // 한/글 12.30이 저장한 글상자: 어울림 그림 옆으로 접힌 첫 문단 다음 문단이 그림 아래(8000)에 있다.
    // 그림을 지우면 첫 문단이 글상자 폭으로 다시 접히고 다음 문단이 그 바로 아래로 올라온다.
    const BOX: &str = "tests/fixtures/float_anchor_line/hancom-cell-and-box.hwpx";
    const PARA: usize = 28;
    let mut doc = DocumentCore::from_bytes(&std::fs::read(BOX).expect("견본")).expect("열기");
    let lines = |doc: &DocumentCore| -> Vec<Vec<(i32, i32)>> {
        let Control::Shape(shape) = &doc.document().sections[0].paragraphs[PARA].controls[0] else {
            panic!("글상자");
        };
        let text_box = shape
            .drawing()
            .and_then(|drawing| drawing.text_box.as_ref())
            .expect("글상자 글");
        text_box
            .paragraphs
            .iter()
            .map(|para| {
                para.line_segs
                    .iter()
                    .map(|line| (line.vertical_pos, line.column_start))
                    .collect()
            })
            .collect()
    };
    let loaded = lines(&doc);
    assert_eq!(loaded[1], [(8000, 0)], "그림 아래 다음 문단");
    doc.delete_cell_picture_control_by_path_native(
        0,
        PARA,
        "[{\"controlIndex\":0,\"cellIndex\":0,\"cellParaIndex\":0}]",
        0,
    )
    .expect("그림 지우기");
    let deleted = lines(&doc);
    assert!(
        deleted[0].iter().all(|&(_, start)| start == 0),
        "첫 문단이 그림 옆 폭에 남는다: {:?}",
        deleted[0]
    );
    let last = deleted[0].last().expect("첫 문단 줄").0;
    assert_eq!(
        deleted[1],
        [(last + 1600, 0)],
        "다음 문단이 그림 자리에 남는다: {deleted:?}"
    );
}

#[test]
fn deleting_an_in_front_cell_picture_keeps_the_cell_lines() {
    fn cell_paragraph(
        doc: &mut DocumentCore,
        para: usize,
        control: usize,
    ) -> &mut rhwp::model::paragraph::Paragraph {
        let Control::Table(table) =
            &mut doc.document_mut().sections[0].paragraphs[para].controls[control]
        else {
            panic!("표");
        };
        &mut table.cells[0].paragraphs[0]
    }
    // 글 앞으로 놓은 그림은 줄을 차지하지 않는다. 지워도 칸 문단의 저장 줄(한/글이 잰 줄)이 그대로다.
    // 칸 문단을 다시 짜면 글자처럼 취급한 표가 함께 놓인 줄처럼 다시 잴 수 없는 줄 높이가 사라진다.
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().expect("빈 문서");
    doc.create_table_ex_native(0, 0, 0, 1, 1, false, None, None)
        .expect("표");
    let (para, control, ..) = declared(&doc);
    doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, "가나다")
        .expect("글");
    let path = format!("[{{\"controlIndex\":{control},\"cellIndex\":0,\"cellParaIndex\":0}}]");
    for wrap in ["InFrontOfText", "BehindText"] {
        let inserted: serde_json::Value = serde_json::from_str(
            &doc.insert_picture_in_cell_native(
                0,
                para,
                0,
                &[(control, 0, 0)],
                &PNG,
                3000,
                3000,
                1,
                1,
                "png",
                "그림",
                None,
                None,
            )
            .expect("칸 안 그림 넣기"),
        )
        .expect("JSON");
        let picture = inserted["controlIdx"].as_u64().expect("그림 번호") as usize;
        doc.set_cell_picture_properties_by_path_native(
            0,
            para,
            &path,
            picture,
            &format!("{{\"textWrap\":\"{wrap}\"}}"),
        )
        .expect("글 앞·뒤");
        // 한/글이 저장한 줄처럼 조판이 다시 내지 않는 줄 높이를 둔다.
        let paragraph = cell_paragraph(&mut doc, para, control);
        paragraph.layout_float_band = false;
        for line in paragraph.line_segs.iter_mut() {
            line.line_height = 3000;
            line.text_height = 3000;
            line.baseline_distance = 2550;
            line.tag &= !rhwp::model::paragraph::LineSeg::TAG_IMPLEMENTATION_PROPERTY;
        }
        let stored = cell_paragraph(&mut doc, para, control).line_segs.clone();
        doc.delete_cell_picture_control_by_path_native(0, para, &path, picture)
            .expect("그림 지우기");
        let kept = cell_paragraph(&mut doc, para, control).line_segs.clone();
        assert_eq!(
            kept.iter()
                .map(|line| (line.vertical_pos, line.line_height))
                .collect::<Vec<_>>(),
            stored
                .iter()
                .map(|line| (line.vertical_pos, line.line_height))
                .collect::<Vec<_>>(),
            "{wrap}: 지운 그림이 칸 줄을 바꾼다"
        );
    }
}

#[test]
fn a_take_place_picture_moves_the_drawn_inline_table_by_its_height() {
    // 쪽 영역 제한을 끈 자리차지 칸 그림은 표가 놓인 줄을 그림 높이만큼 내린다. 그 줄의 저장 세로 위치는
    // 단 맨 위에서 잰 자리라, 앞 문단·앞 글 줄의 높이를 더 내리면 표가 그만큼 더 아래에 그려졌다.
    // 한/글 12.30은 세로쓰기 칸에서도 같은 만큼 표가 놓인 줄을 내린다.
    for (paras_before, text_before, vertical) in [
        (0, false, false),
        (3, false, false),
        (0, true, false),
        (1, true, false),
        (3, false, true),
        (1, true, true),
    ] {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().expect("빈 문서");
        for para in 0..paras_before {
            doc.insert_text_native(0, para, 0, "줄").expect("글");
            doc.split_paragraph_native(0, para, 1, None)
                .expect("문단 나누기");
        }
        let text = if text_before {
            "가나다라마바사아자차카타파하".repeat(10)
        } else {
            String::new()
        };
        if text_before {
            doc.insert_text_native(0, paras_before, 0, &text)
                .expect("글");
        }
        doc.create_table_ex_native(
            0,
            paras_before,
            text.chars().count(),
            1,
            1,
            true,
            None,
            None,
        )
        .expect("표");
        let (para, control, ..) = declared(&doc);
        if vertical {
            doc.set_cell_properties_native(0, para, control, 0, "{\"textDirection\":1}")
                .expect("세로쓰기");
        }
        let inserted: serde_json::Value = serde_json::from_str(
            &doc.insert_picture_in_cell_native(
                0,
                para,
                0,
                &[(control, 0, 0)],
                &PNG,
                4500,
                4500,
                1,
                1,
                "png",
                "그림",
                None,
                None,
            )
            .expect("칸 안 그림 넣기"),
        )
        .expect("JSON");
        let picture = inserted["controlIdx"].as_u64().expect("그림 번호") as usize;
        let path = format!("[{{\"controlIndex\":{control},\"cellIndex\":0,\"cellParaIndex\":0}}]");
        doc.set_cell_picture_properties_by_path_native(
            0,
            para,
            &path,
            picture,
            "{\"treatAsChar\":false,\"textWrap\":\"TopAndBottom\"}",
        )
        .expect("자리 차지");
        let restricted = first_table(&doc).2;
        doc.set_cell_picture_properties_by_path_native(
            0,
            para,
            &path,
            picture,
            "{\"restrictInPage\":false}",
        )
        .expect("쪽 영역 제한 끄기");
        let moved = first_table(&doc).2 - restricted;
        assert!(
            (moved - 60.0).abs() <= 1.0,
            "앞 문단 {paras_before}, 앞 글 {text_before}, 세로쓰기 {vertical}: 표가 {moved:.1}px 내려간다(그림 60px)"
        );
    }
}

/// 큰 그림째 저장한 파일을 열어 그림을 줄였다가 처음 크기로 되돌리면 표도 처음 높이로 돌아온다.
#[test]
fn a_loaded_picture_made_small_and_large_again_gives_the_table_its_height_back() {
    for (inline_table, inline_picture) in
        [(true, true), (true, false), (false, true), (false, false)]
    {
        for format in ["HWP", "HWPX"] {
            let mut doc = DocumentCore::new_empty();
            doc.create_blank_document_native().expect("빈 문서");
            doc.create_table_ex_native(0, 0, 0, 2, 2, inline_table, None, None)
                .expect("표");
            let (para, control, ..) = declared(&doc);
            doc.insert_picture_in_cell_native(
                0,
                para,
                0,
                &[(control, 0, 0)],
                &PNG,
                9600,
                9600,
                1,
                1,
                "png",
                "그림",
                None,
                None,
            )
            .expect("칸 안 그림 넣기");
            let path =
                format!("[{{\"controlIndex\":{control},\"cellIndex\":0,\"cellParaIndex\":0}}]");
            let set = |doc: &mut DocumentCore, props: String| {
                doc.set_cell_picture_properties_by_path_native(0, para, &path, 0, &props)
                    .expect("칸 그림 속성");
            };
            if !inline_picture {
                set(
                    &mut doc,
                    "{\"treatAsChar\":false,\"textWrap\":\"TopAndBottom\"}".into(),
                );
            }
            // 배치만 바꾸면 표 높이가 그림 아래 글줄을 담지 않는다. 크기를 바꿔 표가 내용을 담게 한다.
            for height in [3000, 9600] {
                set(&mut doc, format!("{{\"height\":{height}}}"));
            }
            let bytes = match format {
                "HWP" => doc.export_hwp_native(),
                _ => doc.export_hwpx_native(),
            };
            let mut doc = DocumentCore::from_bytes(&bytes.expect("저장")).expect("다시 열기");
            let (_, _, height, _) = declared(&doc);
            let drawn = drawn_height(&doc);
            for small in [3000, 1000] {
                set(&mut doc, format!("{{\"height\":{small}}}"));
                assert!(drawn_height(&doc) + 10.0 < drawn);
                set(&mut doc, "{\"height\":9600}".into());
                let label = format!("{format} {inline_table} {inline_picture} {small}");
                assert!(
                    declared(&doc).2.abs_diff(height) <= 10,
                    "{label}: {} != {height}",
                    declared(&doc).2
                );
                assert!(
                    (drawn_height(&doc) - drawn).abs() <= 0.5,
                    "{label}: {} != {drawn}",
                    drawn_height(&doc)
                );
            }
        }
    }
}
