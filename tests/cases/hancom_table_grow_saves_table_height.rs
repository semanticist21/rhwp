//! 관계형·고정형: hancom_table_grow_saves_table_height의 공개 입력·편집·저장 계약.
//! 주석 갱신: 2026-11-04T00:23:31+09:00; 직전 파일 변경 커밋: 2026-11-03T21:45:03+09:00 39b4f81f6aab4cc08c6145ed6911db2a8fe5125e.
//! 측정: 2026-11-03, 96 DPI·색상 경계 보정 전 2px raw 실루엣. grow3-before/after 및 grow-nested 무편집/편집 각 1쪽 Native/fresh WASM 최저 100.00%. 저장 높이 HU는 독립 한컴 AFTER 원본에서 읽으며 live/재열기 내용과 셀 높이 관계를 검사한다.
//! 정식 증거: mydocs/pr/assets/semanticist21-20261103/validation.md 및 전쪽 TSV·확대 PNG.
//! 셀 내용이 넘친 표는 한컴처럼 칸 높이는 두고 표 높이(sz)만 키워 저장한다.
//! 기준 파일은 한컴에서 만든 3행 표(행 높이 10mm)와, 가운데 행에 긴 글을 넣어 저장한 결과다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use serde_json::Value;

const BEFORE: &[u8] = include_bytes!("../fixtures/hancom_table_grow/grow3-before.hwpx");
const AFTER: &[u8] = include_bytes!("../fixtures/hancom_table_grow/grow3-after.hwpx");
const TEXT: &str = "가나다라마바사아자차카타파하가나다라마바사아자차카타파하";

fn table(core: &DocumentCore) -> (usize, u32, Vec<u32>) {
    let paragraph = &core.document().sections[0].paragraphs[0];
    let (index, table) = paragraph
        .controls
        .iter()
        .enumerate()
        .find_map(|(index, control)| match control {
            Control::Table(table) => Some((index, table)),
            _ => None,
        })
        .unwrap();
    (
        index,
        table.common.height,
        table.cells.iter().map(|cell| cell.height).collect(),
    )
}

/// 첫 행 "위"와 마지막 행 "아래"의 y 차이 = 첫 행 + 둘째 행 높이.
fn first_to_last_row(core: &DocumentCore) -> f64 {
    let layout: Value =
        serde_json::from_str(&core.get_page_text_layout_native(0).unwrap()).unwrap();
    let y = |text: &str| {
        layout["runs"]
            .as_array()
            .unwrap()
            .iter()
            .find(|run| run["text"] == text)
            .unwrap()["y"]
            .as_f64()
            .unwrap()
    };
    y("아래") - y("위")
}

#[test]
fn overflowing_cell_text_saves_the_grown_table_height_and_keeps_cell_heights() {
    let hancom = DocumentCore::from_bytes(AFTER).unwrap();
    let (_, hancom_height, hancom_cells) = table(&hancom);
    assert_eq!(hancom_height, 11748);
    assert_eq!(hancom_cells, vec![2834, 2834, 2834]);

    let mut core = DocumentCore::from_bytes(BEFORE).unwrap();
    let (control, ..) = table(&core);
    core.insert_text_in_cell_native(0, 0, control, 1, 0, 0, TEXT)
        .unwrap();
    for saved in [
        core.export_hwpx_native().unwrap(),
        core.export_hwp_with_adapter_snapshot().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&saved).unwrap();
        let (_, height, cells) = table(&reopened);
        assert!(
            height.abs_diff(hancom_height) <= 2,
            "저장 표 높이는 한컴처럼 행 높이 합이다: {height}"
        );
        assert_eq!(cells, hancom_cells, "칸 높이는 선언값을 지킨다");
        assert!((first_to_last_row(&reopened) - first_to_last_row(&hancom)).abs() < 0.2);
    }
}

#[test]
fn grown_table_reopens_with_only_the_overflowing_row_taller() {
    // 표 높이가 행 합보다 커도 넘친 행만 커지고 첫 행은 선언 높이 10mm를 지킨다.
    let before = DocumentCore::from_bytes(BEFORE).unwrap();
    let hancom = DocumentCore::from_bytes(AFTER).unwrap();
    let row = first_to_last_row(&before) / 2.0;
    let (_, total, cells) = table(&hancom);
    let second_row = f64::from(total - cells[0] - cells[2]) * 96.0 / 7200.0;
    assert!((first_to_last_row(&hancom) - (row + second_row)).abs() < 0.2);
}

#[test]
fn unchanged_table_keeps_its_saved_height() {
    let core = DocumentCore::from_bytes(BEFORE).unwrap();
    let reopened = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    assert_eq!(table(&reopened).1, 8502);
}

#[test]
fn spaced_table_copied_into_a_cell_keeps_its_height_when_nothing_overflows() {
    // 칸 간격 표를 셀에 붙여도 내용이 넘치지 않으면 본문 원본처럼 표 높이를 지킨다.
    // 한컴 2024는 줄 3003·4004에 간격 400을 세 번(줄 사이와 위아래 바깥) 더해 8207로 적는다.
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "본문 앞").unwrap();
    core.insert_paragraph_native(0, 1).unwrap();
    core.create_table_ex_native(
        0,
        1,
        0,
        2,
        2,
        true,
        Some(&[6001, 9002]),
        Some(&[3003, 4004]),
    )
    .unwrap();
    core.set_table_properties_native(0, 1, 0, r#"{"cellSpacing":400}"#)
        .unwrap();
    for cell in 0..4 {
        core.insert_text_in_cell_native(0, 1, 0, cell, 0, 0, &format!("칸{cell}"))
            .unwrap();
    }
    core.insert_paragraph_native(0, 2).unwrap();
    core.insert_paragraph_native(0, 3).unwrap();
    core.create_table_ex_native(0, 3, 0, 1, 1, true, Some(&[30005]), Some(&[17017]))
        .unwrap();
    core.copy_selection_native(0, 0, 0, 2, 0).unwrap();
    core.paste_internal_in_cell_native(0, 3, 0, 0, 0, 0)
        .unwrap();

    let heights = |core: &DocumentCore| {
        let paragraphs = &core.document().sections[0].paragraphs;
        let Control::Table(body) = &paragraphs[1].controls[0] else {
            panic!("본문 표가 없다");
        };
        let Control::Table(host) = &paragraphs[3].controls[0] else {
            panic!("붙인 자리의 표가 없다");
        };
        let mut heights = vec![body.common.height];
        heights.extend(
            host.cells[0]
                .paragraphs
                .iter()
                .flat_map(|paragraph| &paragraph.controls)
                .filter_map(|control| match control {
                    Control::Table(table) => Some(table.common.height),
                    _ => None,
                }),
        );
        heights
    };
    for hwpx in [false, true] {
        let save = |core: &DocumentCore| {
            if hwpx {
                core.export_hwpx_native().unwrap()
            } else {
                core.export_hwp_native().unwrap()
            }
        };
        let reopened = DocumentCore::from_bytes(&save(&core)).unwrap();
        assert_eq!(heights(&reopened), vec![8207, 8207]);
        // 다시 연 원본을 그대로 저장해도 키우지 않는다.
        let resaved = DocumentCore::from_bytes(&save(&reopened)).unwrap();
        assert_eq!(heights(&resaved), vec![8207, 8207]);
    }
}

#[test]
fn table_created_after_a_grown_table_starts_below_it() {
    // 내용으로 커진 표 뒤에 새 표를 만들어도 새 표 문단은 커진 표 아래에서 시작한다.
    let y = |json: String| -> f64 {
        serde_json::from_str::<Value>(&json).unwrap()["y"]
            .as_f64()
            .unwrap()
    };
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "바깥").unwrap();
    for paragraph in 1..4 {
        core.insert_paragraph_native(0, paragraph).unwrap();
        core.insert_text_native(0, paragraph, 0, "줄").unwrap();
    }
    core.insert_paragraph_native(0, 4).unwrap();
    core.create_table_native(0, 4, 0, 1, 2).unwrap();
    core.copy_selection_native(0, 1, 0, 3, 1).unwrap();
    core.paste_internal_in_cell_native(0, 4, 0, 0, 0, 0)
        .unwrap();
    let last = core.document().sections[0].paragraphs.len() - 1;
    let before = y(core.get_cursor_rect_native(0, last, 0).unwrap());
    core.create_table_native(0, last, 0, 1, 2).unwrap();
    assert!(y(core.get_cursor_rect_native(0, last, 0).unwrap()) >= before - 0.5);
}

fn nested_document() -> (DocumentCore, usize) {
    let mut core = DocumentCore::from_bytes(BEFORE).unwrap();
    let mut model = core.document().clone();
    let ci = table(&core).0;
    let Control::Table(mut child) = model.sections[0].paragraphs[0].controls[ci].clone() else {
        unreachable!()
    };
    child.common.treat_as_char = true;
    let mut parent = rhwp::model::table::Table {
        row_count: 1,
        col_count: 1,
        cells: vec![rhwp::model::table::Cell {
            width: child.common.width,
            height: child.common.height,
            paragraphs: vec![rhwp::model::paragraph::Paragraph {
                char_count: 9,
                controls: vec![Control::Table(child.clone())],
                has_para_text: true,
                ..Default::default()
            }],
            ..Default::default()
        }],
        ..Default::default()
    };
    parent.common.width = child.common.width;
    parent.common.height = child.common.height;
    parent.common.treat_as_char = true;
    parent.common.instance_id = child.common.instance_id.wrapping_add(1);
    parent.rebuild_grid();
    model.sections[0].paragraphs[0].controls[ci] = Control::Table(Box::new(parent));
    model.sections[0].paragraphs[0].line_segs.clear();
    model.sections[0].raw_stream = None;
    core.set_document(model);
    (core, ci)
}
fn nested_height(core: &DocumentCore, ci: usize) -> (u32, Vec<u32>) {
    let Control::Table(parent) = &core.document().sections[0].paragraphs[0].controls[ci] else {
        panic!("parent")
    };
    let Control::Table(child) = &parent.cells[0].paragraphs[0].controls[0] else {
        panic!("child")
    };
    (
        child.common.height,
        child.cells.iter().map(|c| c.height).collect(),
    )
}
#[test]
fn nested_save_keeps_unedited_height_and_only_grows_edited_content() {
    let expected = DocumentCore::from_bytes(AFTER).unwrap();
    let (_, height, cells) = table(&expected);
    for edited in [false, true] {
        let (mut core, ci) = nested_document();
        if edited {
            core.insert_text_in_cell_by_path(0, 0, &[(ci, 0, 0), (0, 1, 0)], 0, TEXT)
                .unwrap();
        }
        let original = nested_height(&core, ci);
        for bytes in [
            core.export_hwpx_native().unwrap(),
            core.export_hwp_with_adapter_snapshot().unwrap(),
        ] {
            let reopened = DocumentCore::from_bytes(&bytes).unwrap();
            let actual = nested_height(&reopened, ci);
            assert_eq!(actual.1, cells, "중첩 셀의 선언 높이를 보존한다");
            if edited {
                assert!(
                    actual.0.abs_diff(height) <= 2,
                    "성장 높이 {} / 한컴 {height}",
                    actual.0
                );
            } else {
                assert_eq!(actual, original);
            }
        }
        assert_eq!(
            nested_height(&core, ci),
            original,
            "저장은 live IR을 바꾸지 않는다"
        );
    }
}

#[cfg(feature = "pdf-import")]
#[test]
fn grown_snapshot_budget_and_cancellation_preserve_live_content_and_fresh_requests_recover() {
    use rhwp::{parser::pdf::PdfImportPolicy, PdfImportSession};
    use std::sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    };
    const PDF: &[u8] = include_bytes!("../../pdf/issue8174/fonts/cff-cid.pdf");
    let attach = |core: &mut DocumentCore| {
        *core.document_mut() = DocumentCore::from_bytes(BEFORE).unwrap().document().clone();
        let (ci, ..) = table(core);
        core.insert_text_in_cell_native(0, 0, ci, 1, 0, 0, TEXT)
            .unwrap();
    };
    let mut request = PdfImportSession::new(PdfImportPolicy::default()).unwrap();
    let mut core = request.open(PDF, &Default::default()).unwrap();
    let opened = request.resource_usage().decoded_bytes;
    attach(&mut core);
    let original = format!("{:?}", core.document());
    let expected = request.export_hwpx(&mut core, 1024 * 1024).unwrap();
    assert_eq!(format!("{:?}", core.document()), original);
    let used = request.resource_usage().decoded_bytes;
    assert!(used > opened);
    let mut policy = PdfImportPolicy::default();
    policy.backend.decoded_bytes = opened + (used - opened) / 2;
    let mut limited = PdfImportSession::new(policy).unwrap();
    let mut next = limited.open(PDF, &Default::default()).unwrap();
    attach(&mut next);
    let before = format!("{:?}", next.document());
    assert!(limited.export_hwpx(&mut next, 1024 * 1024).is_err());
    assert_eq!(format!("{:?}", next.document()), before);
    let allow = Arc::new(AtomicBool::new(true));
    let flag = Arc::clone(&allow);
    let mut cancelled =
        PdfImportSession::new_with_work_guard(PdfImportPolicy::default(), move || {
            flag.load(Ordering::SeqCst)
        })
        .unwrap();
    let mut last = cancelled.open(PDF, &Default::default()).unwrap();
    attach(&mut last);
    let before = format!("{:?}", last.document());
    allow.store(false, Ordering::SeqCst);
    assert!(cancelled.export_hwpx(&mut last, 1024 * 1024).is_err());
    assert_eq!(format!("{:?}", last.document()), before);
    let mut fresh = PdfImportSession::new(PdfImportPolicy::default()).unwrap();
    let mut recovered = fresh.open(PDF, &Default::default()).unwrap();
    attach(&mut recovered);
    assert_eq!(
        fresh.export_hwpx(&mut recovered, 1024 * 1024).unwrap(),
        expected
    );
}

#[test]
fn cell_char_format_that_grows_a_row_saves_the_grown_table_height() {
    // 칸 서식 적용은 표를 다시 짠 표 목록에 올리지 않는다. HWPX 원본은 세션 편집 표시도 서지
    // 않으므로 칸 편집 표시로 커진 행을 저장 표 높이에 실어야 한다. 다시 연 HWPX의 행 간격은
    // 아직 편집 화면보다 9.6px 넓다(남은 일) — 여기서는 저장 높이만 견준다.
    let mut core = DocumentCore::from_bytes(BEFORE).unwrap();
    let (control, before_height, _) = table(&core);
    core.apply_char_format_in_cell_native(0, 0, control, 0, 0, 0, 1, r#"{"fontSize":4000}"#)
        .unwrap();
    for (format, saved) in [
        ("hwpx", core.export_hwpx_native().unwrap()),
        ("hwp", core.export_hwp_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&saved).unwrap();
        let (_, height, _) = table(&reopened);
        assert!(
            height > before_height,
            "{format}: 커진 행이 저장 표 높이에 실린다: {height}"
        );
    }
}
