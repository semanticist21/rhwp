//! 실측 — 중첩 분할 표의 행 병합 칸에 글을 길게 넣은 뒤의 쪽 나눔을 한/글 12.30 인쇄와 맞춘다.
//!
//! 표본(`samples/nested-rowspan-edit/`)은 kps-ai의 검토서 표 하나만 남긴 문서다. 바깥 3×6 표의
//! 셋째 행 칸에 "나눔" 중첩 표가 있고, 그 표의 18~23행 병합 칸(칸 39) 넷째 문단은 저장 줄이
//! 쪽 맨 위(vpos 0)에서 시작한다. `cell-spacing-600`은 중첩 표의 칸 간격만 600HU로 바꿔 그
//! 문단이 쪽 가운데에 놓인다(저장 되감김이 낡은 문서).
//!
//! 넷째 문단 둘째 글자 뒤에 "한글 문단의 쪽 배치를 확인합니다. "를 12번 넣고 저장한 문서를
//! 한/글 12.30 Mac에서 PDF로 인쇄했다(2026-12-22, HWP·HWPX 같음).
//! - 칸 간격 0: 5쪽. 넣은 문단 61줄은 3쪽에 35줄, 4쪽에 26줄. 그 아래 '4. 사업의 필요성'
//!   행은 4쪽의 남은 자리에 이어 놓이고 "(기여 방안 :" 줄부터 5쪽으로 넘어간다.
//! - 칸 간격 600HU: 5쪽. 넣은 문단은 앞 문단에 이어 3쪽에서 시작하고(28줄), '4. 사업의
//!   필요성' 행은 5쪽에서 시작한다.
//!
//! - 칸 간격 0, 첫 문단 앞에 같은 문장을 2번: 4쪽(넷째 문단이 쪽 맨 위에서 밀려난다).
//!
//! - 칸 간격 0, 넷째 문단에 "한글"만: 3쪽 그대로. 2쪽에 첫·둘째 문단과 하위 표(A0·A1),
//!   3쪽에 넣은 문단과 하위 표(B0·B1)가 남는다.
//!
//! - 칸 간격 0, '4. 사업의 필요성' 행에 "한글"만: 3쪽 그대로. 병합 칸의 하위 표 A0·A1은 2쪽에
//!   남는다. 종전 rhwp는 그 행을 글줄로 나누면서 병합 칸의 앞 조각을 하위 표 문단 앞에서
//!   끊고 다음 조각을 저장 쪽 원점에서 시작해 A0·A1을 어느 쪽에도 그리지 않았다.
//!
//! 종전 rhwp는 뒤 행을 통째로 다음 쪽에 넘겼고(칸 간격 0), 넣은 문단의 낡은 되감김 자리에서
//! 쪽을 끊어 6쪽이 되었다(칸 간격 600HU). 저장본의 쪽 시작 되감김도 한 줄 늦게 적었다.
//! 칸 간격 600HU의 3쪽은 한/글보다 한 줄 적은 27줄이 들어가 마지막 줄 하나가 5쪽으로
//! 넘어간다(쪽 조각마다 칸 간격을 한/글보다 많이 잡는다, 미해결).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::paint::{LayerNode, LayerNodeKind, PaintOp, RenderProfile};
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use rhwp::wasm_api::HwpDocument;

const TYPED: (usize, usize) = (39, 3);

fn open(name: &str) -> HwpDocument {
    let bytes = std::fs::read(format!("samples/nested-rowspan-edit/{name}.hwp")).expect("표본");
    HwpDocument::new(&bytes).expect("열기")
}

const SENTENCE: &str = "한글 문단의 쪽 배치를 확인합니다. ";

fn type_at(doc: &mut HwpDocument, para: usize, offset: usize, repeat: usize) {
    doc.insert_text_in_cell_by_path(
        0,
        1,
        &[(0, 2, 0), (1, TYPED.0, para)],
        offset,
        &SENTENCE.repeat(repeat),
    )
    .expect("입력");
}

fn type_long_text(doc: &mut HwpDocument) {
    type_at(doc, TYPED.1, 2, 12);
}

fn nested_paragraph(doc: &HwpDocument, cell: usize, para: usize) -> &Paragraph {
    let Control::Table(outer) = &doc.document().sections[0].paragraphs[1].controls[0] else {
        panic!("바깥 표");
    };
    let Control::Table(nested) = &outer.cells[2].paragraphs[0].controls[1] else {
        panic!("중첩 표");
    };
    &nested.cells[cell].paragraphs[para]
}

fn cell_path(cell: usize, para: usize) -> String {
    format!(
        r#"[{{"controlIndex":0,"cellIndex":2,"cellParaIndex":0}},{{"controlIndex":1,"cellIndex":{cell},"cellParaIndex":{para}}}]"#
    )
}

fn page_of(rect: &str) -> u64 {
    serde_json::from_str::<serde_json::Value>(rect).expect("JSON")["pageIndex"]
        .as_u64()
        .expect("쪽")
}

/// 문단 줄마다 첫 글자의 자리.
fn line_starts(paragraph: &Paragraph) -> Vec<usize> {
    paragraph
        .line_segs
        .iter()
        .map(|line| {
            paragraph
                .char_offsets
                .iter()
                .position(|&offset| offset >= line.text_start)
                .unwrap_or(paragraph.char_offsets.len())
        })
        .collect()
}

/// 중첩 표 칸 문단의 줄마다 놓인 쪽. 줄바꿈 자리의 캐럿은 앞 줄 끝에 놓이므로 줄 안쪽에서 읽는다.
fn line_pages(doc: &HwpDocument, cell: usize, para: usize) -> Vec<u64> {
    let paragraph = nested_paragraph(doc, cell, para);
    let path = cell_path(cell, para);
    line_starts(paragraph)
        .into_iter()
        .map(|start| {
            let inside = (start + 1).min(paragraph.char_offsets.len());
            page_of(
                &doc.get_cursor_rect_by_path(0, 1, &path, inside as u32)
                    .expect("캐럿"),
            )
        })
        .collect()
}

/// 그 글을 그린 쪽들. 저장 쪽 원점을 지닌 칸은 캐럿 조회가 닿지 않아 그린 글로 본다.
fn pages_drawing(doc: &HwpDocument, text: &str) -> Vec<u32> {
    (0..doc.page_count())
        .filter(|&page| {
            let layout: serde_json::Value =
                serde_json::from_str(&doc.get_page_text_layout(page).expect("글 배치"))
                    .expect("JSON");
            layout["runs"]
                .as_array()
                .expect("runs")
                .iter()
                .any(|run| run["text"] == text)
        })
        .collect()
}

fn lines_on(pages: &[u64], page: u64) -> usize {
    pages.iter().filter(|&&p| p == page).count()
}

/// 넣은 문단과 '4. 사업의 필요성' 행 오른쪽 칸(칸 51)의 줄별 쪽.
fn placement(doc: &HwpDocument) -> (u32, Vec<u64>, Vec<Vec<u64>>) {
    (
        doc.page_count(),
        line_pages(doc, TYPED.0, TYPED.1),
        (0..14).map(|para| line_pages(doc, 51, para)).collect(),
    )
}

fn assert_saved_like_live(doc: &HwpDocument, case: &str) {
    let live = placement(doc);
    for (format, saved) in [
        ("hwp", doc.export_hwp_native().expect("HWP 저장")),
        ("hwpx", doc.export_hwpx_native().expect("HWPX 저장")),
    ] {
        let reopened = HwpDocument::new(&saved).expect("다시 열기");
        assert_eq!(
            placement(&reopened),
            live,
            "{case} {format}: 다시 연 쪽 나눔"
        );
    }
}

#[test]
fn row_after_long_text_continues_on_the_same_page_and_splits_at_lines() {
    let mut doc = open("cell-spacing-0");
    assert!(
        nested_paragraph(&doc, 51, 9).text.contains("기여 방안"),
        "표본의 '4. 사업의 필요성' 행"
    );
    type_long_text(&mut doc);

    let (pages, typed, row) = placement(&doc);
    assert_eq!(pages, 5);
    assert_eq!((lines_on(&typed, 2), lines_on(&typed, 3)), (35, 26));
    // 한/글 4쪽은 "* Open API …" 두 줄까지, 5쪽은 "(기여 방안 :"부터다.
    assert_eq!(row[0], [3, 3], "행은 넣은 문단이 끝난 4쪽에서 시작한다");
    assert_eq!(row[7], [3, 3]);
    assert_eq!(row[9], [4]);
    // 4쪽에서 시작하는 줄의 첫 글자는 3쪽에 앞 줄의 끝 자리로도 있다. 선택 상자는 4쪽의 것이다.
    let start = line_starts(nested_paragraph(&doc, TYPED.0, TYPED.1))[35] as u32;
    let selected = doc
        .get_selection_rects_in_cell_by_path(
            0,
            1,
            &cell_path(TYPED.0, TYPED.1),
            TYPED.1 as u32,
            start,
            TYPED.1 as u32,
            start + 1,
        )
        .expect("선택");
    let selected: Vec<serde_json::Value> = serde_json::from_str(&selected).expect("JSON");
    assert_eq!(selected.len(), 1, "{selected:?}");
    assert_eq!(selected[0]["pageIndex"], 3);
    assert_saved_like_live(&doc, "칸 간격 0");
}

#[test]
fn short_text_keeps_the_paragraphs_and_child_tables_on_their_pages() {
    let mut doc = open("cell-spacing-0");
    doc.insert_text_in_cell_by_path(0, 1, &[(0, 2, 0), (1, TYPED.0, TYPED.1)], 2, "한글")
        .expect("입력");

    // 병합 칸이 선언 높이 안에 머물면 행이 그대로라 쪽 나눔도 그대로다.
    assert_eq!(doc.page_count(), 3);
    for (text, page) in [("A0", 1), ("A1", 1), ("같음한글", 2), ("B0", 2), ("B1", 2)] {
        assert_eq!(pages_drawing(&doc, text), [page], "{text}");
    }
    for (format, saved) in [
        ("hwp", doc.export_hwp_native().expect("HWP 저장")),
        ("hwpx", doc.export_hwpx_native().expect("HWPX 저장")),
    ] {
        let reopened = HwpDocument::new(&saved).expect("다시 열기");
        assert_eq!(reopened.page_count(), 3, "{format}");
        for (text, page) in [("A0", 1), ("같음한글", 2), ("B0", 2)] {
            assert_eq!(pages_drawing(&reopened, text), [page], "{format} {text}");
        }
    }
}

#[test]
fn typed_paragraph_with_a_stale_page_origin_stays_on_its_page() {
    let mut doc = open("cell-spacing-600");
    type_long_text(&mut doc);

    let (pages, typed, row) = placement(&doc);
    assert_eq!(pages, 5, "낡은 되감김 자리에서 쪽을 끊지 않는다");
    assert_eq!(typed[0], 2, "넣은 문단은 앞 문단에 이어 3쪽에서 시작한다");
    assert_eq!(lines_on(&typed, 3), 33);
    assert_eq!(row[0], [4, 4], "뒤 행은 5쪽에서 시작한다");
    assert_saved_like_live(&doc, "칸 간격 600HU");
}

#[test]
fn typing_above_a_stored_page_origin_keeps_live_and_saved_pages() {
    let mut doc = open("cell-spacing-0");
    type_at(&mut doc, 0, 0, 2);

    assert_eq!(doc.page_count(), 4);
    // 병합 칸 첫 문단이 두 쪽에 걸치고, 쪽 맨 위였던 넷째 문단은 그 아래에 이어진다.
    let first = line_pages(&doc, TYPED.0, 0);
    assert!(first.contains(&1) && first.contains(&2), "{first:?}");
    assert_eq!(line_pages(&doc, TYPED.0, TYPED.1), [2]);
    assert_saved_like_live(&doc, "첫 문단 입력");
}

#[test]
fn typing_in_the_row_below_keeps_the_child_table_before_the_page_origin() {
    // '4. 사업의 필요성' 행(칸 50·51)에 글을 넣으면 그 행이 글줄로 나뉘어 중첩 표를 행 컷으로 그린다.
    // 병합 칸은 3쪽 맨 위에서 다시 시작하는 넷째 문단 앞까지(하위 표 A0·A1)를 2쪽에 남긴다.
    for cell in [50, 51] {
        let mut doc = open("cell-spacing-0");
        doc.insert_text_in_cell_by_path(0, 1, &[(0, 2, 0), (1, cell, 0)], 0, "한글")
            .expect("입력");
        let saved = [
            doc.export_hwp_native().expect("HWP 저장"),
            doc.export_hwpx_native().expect("HWPX 저장"),
        ]
        .map(|bytes| HwpDocument::new(&bytes).expect("다시 열기"));
        for (case, doc) in [("편집 중", &doc), ("hwp", &saved[0]), ("hwpx", &saved[1])] {
            assert_eq!(doc.page_count(), 3, "칸 {cell} {case}");
            for (text, page) in [("A0", 1), ("A1", 1), ("B0", 2), ("B1", 2)] {
                assert_eq!(pages_drawing(doc, text), [page], "칸 {cell} {case} {text}");
            }
        }
    }
}

#[test]
fn typing_beside_the_row_span_cell_keeps_its_child_table_on_its_page() {
    // 병합 칸 옆 첫 칸(칸 40)의 글이 두 줄로 늘어 행이 자라도 하위 표 A0·A1은 2쪽에 남는다. 한/글
    // 12.30에 직접 입력한 문서와 저장본을 다시 연 화면이 그렇다. 종전에는 편집 중 화면만 3쪽으로 넘겼다.
    for text in ["한글", SENTENCE] {
        let mut doc = open("cell-spacing-0");
        doc.insert_text_in_cell_by_path(0, 1, &[(0, 2, 0), (1, 40, 0)], 0, text)
            .expect("입력");
        let hwp = HwpDocument::new(&doc.export_hwp_native().expect("HWP 저장")).expect("다시 열기");
        let hwpx =
            HwpDocument::new(&doc.export_hwpx_native().expect("HWPX 저장")).expect("다시 열기");
        for (case, doc) in [("편집 중", &doc), ("hwp", &hwp), ("hwpx", &hwpx)] {
            assert_eq!(doc.page_count(), 3, "{text} {case}");
            for (child, page) in [("A0", 1), ("A1", 1), ("B0", 2), ("B1", 2)] {
                assert_eq!(pages_drawing(doc, child), [page], "{text} {case} {child}");
            }
        }
    }
}

/// 첫 칸에 짧은 줄 `lines`개와, 글이 `repeat`번 반복되고 `rows`행 하위 표 `children`개를 품은 문단이 있는 문서.
fn split_cell_with_children(
    lines: usize,
    repeat: usize,
    (children, rows): (usize, usize),
    wrap: &str,
) -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().expect("빈 문서");
    doc.create_table_native(0, 0, 0, 2, 2).expect("바깥 표");
    let (host, control) = doc.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(host, para)| {
            let table = |control: &Control| matches!(control, Control::Table(_));
            Some((host, para.controls.iter().position(table)?))
        })
        .expect("바깥 표 자리");
    let paragraphs = |doc: &HwpDocument| -> Vec<Paragraph> {
        let Control::Table(outer) = &doc.document().sections[0].paragraphs[host].controls[control]
        else {
            panic!("바깥 표");
        };
        outer.cells[0].paragraphs.clone()
    };
    let tables = |para: &Paragraph| {
        let table = |control: &&Control| matches!(control, Control::Table(_));
        para.controls.iter().filter(table).count()
    };
    let hosts = |doc: &HwpDocument| -> Vec<usize> {
        let paragraphs = paragraphs(doc);
        (0..paragraphs.len())
            .filter(|&index| tables(&paragraphs[index]) > 0)
            .collect()
    };
    for line in 0..lines {
        let text = format!("줄{line}");
        let at = text.chars().count();
        doc.insert_text_in_cell_native(0, host, control, 0, line, 0, &text)
            .expect("짧은 줄");
        doc.split_paragraph_in_cell_native(0, host, control, 0, line, at, None)
            .expect("줄 나누기");
    }
    for child in 0..children {
        let at = paragraphs(&doc).len() - 1;
        let path = [(control, 0, at)];
        doc.create_table_in_cell_by_path_native(
            0,
            host,
            &path,
            0,
            rows as u16,
            2,
            None,
            Some(&vec![if rows == 1 { 3000 } else { 1500 }; rows]),
            false,
        )
        .expect("하위 표");
        let at = *hosts(&doc).last().expect("하위 표 문단");
        for row in 0..rows {
            doc.insert_text_in_cell_by_path(
                0,
                host,
                &[(control, 0, at), (0, row * 2, 0)],
                0,
                &format!("Q{child}{row}"),
            )
            .expect("하위 표 글");
        }
    }
    // 하위 표를 한 문단에 모으고 그 문단에 글을 넣는다.
    let found = hosts(&doc);
    for _ in found[0]..*found.last().expect("하위 표 문단") {
        doc.merge_paragraph_in_cell_by_path(0, host, &[(control, 0, found[0] + 1)])
            .expect("문단 합치기");
    }
    doc.insert_text_in_cell_by_path(
        0,
        host,
        &[(control, 0, found[0])],
        0,
        &"글줄 채우기 글줄 채우기 글줄 채우기 ".repeat(repeat),
    )
    .expect("글");
    if wrap != "TopAndBottom" {
        doc.set_table_properties_by_path_native(
            0,
            host,
            &[(control, 0, found[0]), (0, 0, 0)],
            &format!(r#"{{"textWrap":"{wrap}"}}"#),
        )
        .expect("배치");
    }
    let last = paragraphs(&doc);
    let at = last[last.len() - 1].text.chars().count();
    doc.insert_text_in_cell_native(0, host, control, 0, last.len() - 1, at, "끝줄")
        .expect("끝줄");
    doc
}

#[test]
fn a_child_table_is_drawn_on_one_page_when_the_next_fragment_owns_it() {
    // 다음 조각의 시작 유닛 뒤에 하위 표가 남으면 자리가 있어도 그 조각이 그리고, 남지 않으면 자리가
    // 없어도 이 조각이 그린다. 앞을 어기면 두 쪽에 겹치고 뒤를 어기면 어느 쪽에도 나오지 않는다.
    let cases = [
        ("cell-spacing-600", 11, 0, usize::MAX, 12),
        ("cell-spacing-600", 4, 0, usize::MAX, 12),
        ("cell-spacing-600", TYPED.0, 2, usize::MAX, 3),
        ("cell-spacing-600", TYPED.0, 2, usize::MAX, 12),
        ("cell-spacing-0", TYPED.0, 2, 0, 1),
        ("cell-spacing-0", TYPED.0, 2, usize::MAX, 3),
        ("cell-spacing-0", TYPED.0, 2, usize::MAX, 12),
        ("cell-spacing-0", TYPED.0, 4, usize::MAX, 1),
    ];
    let mut wrong = Vec::new();
    for (name, cell, para, offset, repeat) in cases {
        let mut doc = open(name);
        let length = nested_paragraph(&doc, cell, para).text.chars().count();
        doc.insert_text_in_cell_by_path(
            0,
            1,
            &[(0, 2, 0), (1, cell, para)],
            offset.min(length),
            &SENTENCE.repeat(repeat),
        )
        .expect("입력");
        let hwpx =
            HwpDocument::new(&doc.export_hwpx_native().expect("HWPX 저장")).expect("다시 열기");
        for (case, doc) in [("편집 중", &doc), ("hwpx", &hwpx)] {
            let pages = ["A0", "A1", "B0", "B1"].map(|child| pages_drawing(doc, child));
            if pages.iter().any(|pages| pages.len() != 1) {
                wrong.push(format!(
                    "{name} 칸 {cell} 문단 {para} ×{repeat} {case}: {pages:?}"
                ));
            }
        }
    }
    // 하위 표의 문단이 쪽 사이에서 나뉘고 하위 표가 유닛을 갖지 않는 칸. 다음 조각도 같은 문단을 그린다.
    let split = [
        (36, 3, 2, 1, "TopAndBottom"),
        (38, 3, 2, 1, "TopAndBottom"),
        (30, 9, 2, 1, "TopAndBottom"),
        (32, 9, 1, 1, "Square"),
        (38, 9, 1, 1, "Square"),
        // 첫 글줄에 놓이는 글 앞 표.
        (34, 9, 1, 3, "InFrontOfText"),
        // 글 앞 표가 첫 쪽의 남은 자리보다 크다.
        (38, 9, 1, 3, "InFrontOfText"),
        // 컷이 두 표의 유닛 사이를 지난다.
        (34, 3, 2, 1, "TopAndBottom"),
        (28, 9, 2, 1, "Square"),
        // 두 표의 유닛이 표 높이보다 적다.
        (34, 9, 2, 3, "TopAndBottom"),
    ];
    for (lines, repeat, children, rows, wrap) in split {
        let doc = split_cell_with_children(lines, repeat, (children, rows), wrap);
        let hwpx =
            HwpDocument::new(&doc.export_hwpx_native().expect("HWPX 저장")).expect("다시 열기");
        for (case, doc) in [("편집 중", &doc), ("hwpx", &hwpx)] {
            for (child, row) in (0..children).flat_map(|c| (0..rows).map(move |r| (c, r))) {
                let pages = pages_drawing(doc, &format!("Q{child}{row}"));
                if pages.len() != 1 {
                    wrong.push(format!(
                        "줄 {lines} ×{repeat} {wrap} 하위 표 {child} 행 {row} {case}: {pages:?}"
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}

#[test]
fn every_child_row_is_drawn_once_after_typing_and_reopening() {
    // 조각마다 병합 칸의 몫을 따로 어림해 다시 연 문서가 하위 표를 두 쪽에 그리거나 빠뜨렸다.
    for (cell, repeat) in [(36, 12), (37, 1), (41, 1), (41, 4)] {
        let mut doc = open("cell-spacing-0");
        doc.insert_text_in_cell_by_path(
            0,
            1,
            &[(0, 2, 0), (1, cell, 0)],
            0,
            &SENTENCE.repeat(repeat),
        )
        .expect("입력");
        let hwp = HwpDocument::new(&doc.export_hwp_native().expect("HWP 저장")).expect("다시 열기");
        let hwpx =
            HwpDocument::new(&doc.export_hwpx_native().expect("HWPX 저장")).expect("다시 열기");
        for (case, doc) in [("편집 중", &doc), ("hwp", &hwp), ("hwpx", &hwpx)] {
            for text in ["A0", "A1", "B0", "B1"] {
                let pages = pages_drawing(doc, text);
                assert_eq!(
                    pages.len(),
                    1,
                    "칸 {cell} ×{repeat} {case} {text}: {pages:?}"
                );
            }
        }
    }
}

/// 칸 하나의 첫 문단 앞에 문장을 `repeat`번 넣은 칸 간격 150HU 문서.
fn wide_spacing_typed(cell: usize, repeat: usize) -> HwpDocument {
    // 편집하지 않아도 글자가 겹쳐 그려지는 문서라 `samples`의 글자 겹침 검사에서 뺀다.
    let bytes = std::fs::read("tests/fixtures/nested-rowspan-edit/cell-spacing-150.hwp");
    let mut doc = HwpDocument::new(&bytes.expect("표본")).expect("열기");
    if repeat > 0 {
        doc.insert_text_in_cell_by_path(
            0,
            1,
            &[(0, 2, 0), (1, cell, 0)],
            0,
            &SENTENCE.repeat(repeat),
        )
        .expect("입력");
    }
    doc
}

#[test]
fn child_table_moves_to_the_page_with_room_when_cell_spacing_grew() {
    // 저장 뒤 칸 간격만 넓힌 문서라 병합 칸의 저장 쪽 원점이 낡았다. 한/글 12.30은 옆 칸에 글을
    // 넣어도 하위 표 두 행(A0·A1)을 3쪽에 둔다. 칸 간격 0의 칸 40은 첫 조각 상자(68.3px)가 같은데도
    // 2쪽이 맞다. 둘을 가르는 것은 병합 칸 위끝에서 쪽 끝까지 남은 높이다.
    for (cell, repeat) in [
        (40, 1),
        (40, 2),
        (42, 1),
        (42, 12),
        (43, 4),
        (44, 4),
        (45, 12),
    ] {
        let doc = wide_spacing_typed(cell, repeat);
        for text in ["A0", "A1", "B0", "B1"] {
            assert_eq!(pages_drawing(&doc, text), [2], "칸 {cell} ×{repeat} {text}");
        }
    }
}

#[test]
fn a_grown_row_beside_a_row_span_cell_splits_at_its_lines() {
    // 병합 칸이 시작하는 행의 옆 칸(칸 40)이 네 줄 넘게 자라도 한/글 12.30은 3쪽이다. 종전에는 그 행을
    // 통째로 3쪽에 넘겨 마지막 행이 4쪽으로 밀렸다.
    let doc = wide_spacing_typed(40, 4);
    let hwp = HwpDocument::new(&doc.export_hwp_native().expect("HWP 저장")).expect("다시 열기");
    let hwpx = HwpDocument::new(&doc.export_hwpx_native().expect("HWPX 저장")).expect("다시 열기");
    for (case, doc) in [("편집 중", &doc), ("hwp", &hwp), ("hwpx", &hwpx)] {
        assert_eq!(doc.page_count(), 3, "{case}");
        for text in ["A0", "A1", "B0", "B1"] {
            assert_eq!(pages_drawing(doc, text), [2], "{case} {text}");
        }
    }
}

/// 칸이나 종이의 아래쪽 밖에 놓여 보이지 않는 글.
fn hidden_text(doc: &HwpDocument) -> Vec<(u32, String)> {
    fn walk(node: &RenderNode, bottom: f64, page: u32, hidden: &mut Vec<(u32, String)>) {
        let bbox = &node.bbox;
        let bottom = match &node.node_type {
            RenderNodeType::TableCell(cell) if cell.clip => bottom.min(bbox.y + bbox.height),
            RenderNodeType::TextRun(run) => {
                if !run.text.trim().is_empty() && bbox.y + bbox.height / 2.0 > bottom + 0.5 {
                    hidden.push((page, run.text.to_string()));
                }
                bottom
            }
            _ => bottom,
        };
        for child in &node.children {
            walk(child, bottom, page, hidden);
        }
    }
    let mut hidden = Vec::new();
    for page in 0..doc.page_count() {
        let tree = doc.build_page_render_tree(page).expect("렌더 트리");
        let paper = &tree.root.bbox;
        walk(&tree.root, paper.y + paper.height, page, &mut hidden);
    }
    hidden
}

#[test]
fn the_last_line_of_a_split_row_span_cell_stays_visible() {
    // 저장한 한 줄이 이 글꼴에서 두 줄로 접히면 병합 칸의 첫 조각이 저장 높이보다 길어진다. 행
    // 상자에서 자르면 마지막 줄이 어느 쪽에도 보이지 않는다.
    for (cell, repeat) in [(40, 0), (56, 2)] {
        let doc = wide_spacing_typed(cell, repeat);
        let hwp = HwpDocument::new(&doc.export_hwp_native().expect("HWP 저장")).expect("다시 열기");
        for (case, doc) in [("편집 중", &doc), ("hwp", &hwp)] {
            let hidden = hidden_text(doc);
            assert!(hidden.is_empty(), "칸 {cell} ×{repeat} {case}: {hidden:?}");
        }
    }
}

#[test]
fn a_merged_cell_cut_between_its_lines_draws_the_rest_on_the_next_page() {
    // 중첩 표의 병합 칸(산림병해/충 방제)이 두 줄 사이에서 나뉘는 쪽을 빈 블록 컷으로 보고 건너뛰면,
    // 다음 쪽이 앞쪽에서 그린 줄을 몰라 남은 줄이 어느 쪽에도 나오지 않았다.
    let mut doc = HwpDocument::new(&std::fs::read("samples/docs1094/82846.hwpx").expect("표본"))
        .expect("열기");
    let lines = |doc: &HwpDocument| -> usize {
        (0..doc.page_count())
            .map(|page| {
                let tree = doc.build_page_render_tree(page).expect("렌더 트리");
                count_text(&tree.root, "충 방제")
            })
            .sum()
    };
    let before = lines(&doc);
    assert!(before > 0, "표본에 병합 칸의 둘째 줄이 있다");
    doc.insert_text_in_cell_by_path(0, 15, &[(0, 2, 53), (0, 7, 0)], 0, &SENTENCE.repeat(9))
        .expect("입력");
    let hwp = HwpDocument::new(&doc.export_hwp_native().expect("HWP 저장")).expect("다시 열기");
    let hwpx = HwpDocument::new(&doc.export_hwpx_native().expect("HWPX 저장")).expect("다시 열기");
    for (case, doc) in [("편집 중", &doc), ("hwp", &hwp), ("hwpx", &hwpx)] {
        assert_eq!(lines(doc), before, "{case}");
    }
}

/// `text`로 그린 글 조각의 수.
fn count_text(node: &RenderNode, text: &str) -> usize {
    let own = matches!(&node.node_type, RenderNodeType::TextRun(run) if run.text.trim() == text);
    usize::from(own)
        + node
            .children
            .iter()
            .map(|child| count_text(child, text))
            .sum::<usize>()
}

#[test]
fn a_guide_text_does_not_push_the_last_line_out_of_a_grown_row_span_cell() {
    // 누름틀 안내문은 화면에서만 한 줄을 더 차지한다. 병합 칸의 작은 표가 자라 행에 남는 자리가 없을 때
    // 그 줄만큼 뒤 문단을 밀면 마지막 줄(가능성)이 칸 아래로 잘린다.
    for file in [
        "samples/nested-rowspan-edit/cell-spacing-0.hwp",
        "tests/fixtures/nested-rowspan-edit/cell-spacing-150.hwp",
        "samples/nested-rowspan-edit/cell-spacing-600.hwp",
    ] {
        for (para, cell) in [(2, 0), (4, 1)] {
            let mut doc = HwpDocument::new(&std::fs::read(file).expect("표본")).expect("열기");
            let path = [(0, 2, 0), (1, 39, para), (0, cell, 0)];
            doc.insert_text_in_cell_by_path(0, 1, &path, 0, &SENTENCE.repeat(2))
                .expect("입력");
            let hwp =
                HwpDocument::new(&doc.export_hwp_native().expect("HWP 저장")).expect("다시 열기");
            for (case, doc) in [("편집 중", &doc), ("hwp", &hwp)] {
                let hidden = hidden_text(doc);
                assert!(hidden.is_empty(), "{file} {path:?} {case}: {hidden:?}");
            }
        }
    }
}

#[test]
fn a_row_taller_than_the_page_is_split_after_typing_and_after_reopening() {
    // 병합 칸이 시작하는 행이 쪽보다 길게 자라면 종전에는 2588px 상자 하나로 그려 넘친 글이 종이
    // 밖으로 나갔다. 편집 중에는 글줄에서 나누고, 저장본은 적어 둔 쪽 시작마다 나눈다. 다시 연 행이
    // 한 쪽에 들어가면(×2) 되감긴 줄까지 센 높이로 가운데 정렬해 끝 줄이 칸 밖으로 밀리지 않는다.
    let policy = "samples/issue9040/1371000-policy-research-application.hwp";
    let review = "samples/task2097/21217935_simsa_jipyo.hwp";
    for (file, para, path, repeat) in [
        (policy, 107, [(0, 11, 42), (0, 61, 0)], 9),
        (review, 3, [(0, 24, 4), (0, 2, 0)], 2),
        (review, 3, [(0, 24, 4), (0, 2, 0)], 9),
    ] {
        let mut doc = HwpDocument::new(&std::fs::read(file).expect("표본")).expect("열기");
        doc.insert_text_in_cell_by_path(0, para, &path, 0, &SENTENCE.repeat(repeat))
            .expect("입력");
        let hwp = HwpDocument::new(&doc.export_hwp_native().expect("HWP 저장")).expect("다시 열기");
        let hwpx =
            HwpDocument::new(&doc.export_hwpx_native().expect("HWPX 저장")).expect("다시 열기");
        for (case, doc) in [("편집 중", &doc), ("hwp", &hwp), ("hwpx", &hwpx)] {
            let hidden = hidden_text(doc);
            assert!(hidden.is_empty(), "{file} ×{repeat} {case}: {hidden:?}");
        }
    }
}

#[test]
fn child_table_is_drawn_once_when_cell_spacing_grew_and_nothing_was_edited() {
    for (cell, repeat) in [(40, 0), (40, 1), (42, 1), (43, 4)] {
        let doc = wide_spacing_typed(cell, repeat);
        for saved in [doc.export_hwp_native(), doc.export_hwpx_native()] {
            let reopened = HwpDocument::new(&saved.expect("저장")).expect("다시 열기");
            for text in ["A0", "A1"] {
                assert_eq!(
                    pages_drawing(&reopened, text),
                    [2],
                    "칸 {cell} ×{repeat} {text}"
                );
            }
        }
    }
}

/// 인쇄한 쪽에서 칸 39 문단마다 첫 글자의 위끝. 하위 표는 첫 칸 글로 읽는다. 화면 배치에는 인쇄하지
/// 않는 누름틀 안내문 줄이 더 있어 한/글 인쇄와 견줄 수 없다.
fn row_span_cell_tops(doc: &HwpDocument, page: u32) -> [Option<f64>; 4] {
    fn walk(node: &LayerNode, tops: &mut [Option<f64>; 4]) {
        let ops = match &node.kind {
            LayerNodeKind::Group { children, .. } => {
                children.iter().for_each(|child| walk(child, tops));
                return;
            }
            LayerNodeKind::ClipPath { child, .. } | LayerNodeKind::ClipRect { child, .. } => {
                return walk(child, tops);
            }
            LayerNodeKind::Leaf { ops } => ops,
        };
        for op in ops {
            let PaintOp::TextRun { bbox, run, .. } = op else {
                continue;
            };
            let path = run.cell_context.as_ref().map_or(&[][..], |ctx| &ctx.path);
            if path.len() < 2 || path[1].cell_index != TYPED.0 || run.text.trim().is_empty() {
                continue;
            }
            let slot = match (path.len(), path[1].cell_para_index, run.text.trim()) {
                (_, _, "A0") => 0,
                (2, 3, _) => 1,
                (_, _, "B0") => 2,
                (2, 4, _) => 3,
                _ => continue,
            };
            tops[slot].get_or_insert(bbox.y);
        }
    }
    let mut tops = [None; 4];
    let page = doc.build_page_layer_tree_with_profile(page, RenderProfile::Print);
    walk(&page.expect("쪽").root, &mut tops);
    tops
}

#[test]
fn a_continued_row_span_cell_keeps_the_order_and_place_of_its_paragraphs() {
    // 저장 뒤 칸 간격만 넓혀 병합 칸의 저장 줄 위치가 낡은 두 문서다. 한/글 12.30 인쇄에서 이어진
    // 조각은 A0 표, "같음", B0 표, "가능성" 차례로 25.6px, 25.6px, 16px 간격이고 칸 가운데에 놓인다
    // (칸 간격 150의 A0는 202px). 종전에는 표 B0을 "가능성" 아래에 그리고 조각을 칸 위끝에 붙였다.
    let bytes = std::fs::read("tests/fixtures/nested-rowspan-edit/cell-spacing-150.hwp");
    let wide = HwpDocument::new(&bytes.expect("표본")).expect("열기");
    let wider = open("cell-spacing-600");
    for (case, doc) in [("150", &wide), ("600", &wider)] {
        let [Some(a), Some(same), Some(b), Some(possible)] = row_span_cell_tops(doc, 2) else {
            panic!("{case}: 네 문단이 3쪽에 놓인다");
        };
        for (gap, hancom) in [(same - a, 25.6), (b - same, 25.6), (possible - b, 16.0)] {
            assert!(
                (gap - hancom).abs() < 1.0,
                "{case}: {a} {same} {b} {possible}"
            );
        }
    }
    let a = row_span_cell_tops(&wide, 2)[0].expect("A0");
    assert!((a - 201.8).abs() < 4.0, "칸 간격 150 A0 {a}");

    // 넷째 문단에 글을 길게 넣어 다음 쪽이 그 문단의 가운데 줄에서 시작해도 B0은 "가능성" 위에 있다.
    for (case, mut doc) in [("150", wide), ("600", wider)] {
        type_long_text(&mut doc);
        let tops = (3..doc.page_count())
            .map(|page| row_span_cell_tops(&doc, page))
            .find(|tops| tops[2].is_some());
        let Some([_, _, Some(b), Some(possible)]) = tops else {
            panic!("{case}: 표 B와 그 문단의 글이 한 쪽에 놓인다");
        };
        assert!((possible - b - 16.0).abs() < 1.0, "{case}: {b} {possible}");
    }
}

/// 병합 칸 옆이나 아래 행을 고쳐도 병합 칸의 조각은 저장하고 다시 연 문서와 같은 자리에 놓인다.
#[test]
fn a_continued_row_span_cell_keeps_its_place_while_another_cell_is_edited() {
    for (cell, repeat) in [(40, 1), (40, 2), (45, 2), (47, 4), (51, 1)] {
        let live = wide_spacing_typed(cell, repeat);
        let saved = HwpDocument::new(&live.export_hwp_native().expect("저장")).expect("열기");
        let [live, saved] = [&live, &saved].map(|doc| row_span_cell_tops(doc, 2));
        for (live, saved) in live.iter().zip(saved) {
            let (live, saved) = (live.expect("3쪽"), saved.expect("3쪽"));
            assert!(
                (live - saved).abs() < 3.0,
                "칸 {cell} {repeat}번: {live} {saved}"
            );
        }
    }
}

#[test]
fn editing_one_cell_keeps_an_untouched_nested_table_on_its_page() {
    // 칸 하나에만 글을 넣어도 문서 전체가 편집된 것으로 보아, 고치지 않은 다른 칸의 중첩 표를 저장
    // 줄과 표 높이로 두 번 세었다. 1쪽에서 끝난 표가 2쪽에 높이 0으로 한 번 더 놓이고 한 쪽이 늘었다.
    let file = std::fs::read("samples/task2097/21217935_simsa_jipyo.hwp").expect("표본");
    let mut doc = HwpDocument::new(&file).expect("열기");
    let path = [(0, 24, 4), (0, 0, 0)];
    doc.insert_text_in_cell_by_path(0, 3, &path, 0, &SENTENCE.repeat(2))
        .expect("입력");
    let hwp = HwpDocument::new(&doc.export_hwp_native().expect("HWP 저장")).expect("다시 열기");
    for (case, doc) in [("편집 중", &doc), ("hwp", &hwp)] {
        assert_eq!(doc.page_count(), 8, "{case}");
        // 고치지 않은 문서와 같다. 다른 항목이 5쪽에서 같은 글을 쓴다.
        assert_eq!(pages_drawing(doc, "행정처분 이력 없음"), [0, 4], "{case}");
    }
}

#[test]
fn a_row_added_to_a_nested_table_keeps_the_table_below_its_text() {
    // 21217935: 표 높이만 바뀐 호스트 문단을 편집한 줄로 표시해, 표가 한 줄(14.7px) 아래에 그려지고
    // 표의 끝 줄 "(지자체에서 미통보 및…"이 칸 밖으로 잘렸다.
    let file = std::fs::read("samples/task2097/21217935_simsa_jipyo.hwp").expect("표본");
    let mut doc = HwpDocument::new(&file).expect("열기");
    let path = [(0, 5, 2), (0, 0, 2), (0, 0, 0)];
    doc.insert_table_row_by_path_native(0, 3, &path, 0, true)
        .expect("줄 추가");
    let saved = HwpDocument::new(&doc.export_hwp_native().expect("저장")).expect("다시 열기");
    fn last_line_top(node: &RenderNode) -> Option<f64> {
        match &node.node_type {
            RenderNodeType::TextRun(run) if run.text.contains("지자체에서 미통보") => {
                Some(node.bbox.y)
            }
            _ => node.children.iter().find_map(last_line_top),
        }
    }
    let top = |doc: &HwpDocument| {
        last_line_top(&doc.build_page_render_tree(0).expect("렌더 트리").root).expect("끝 줄")
    };
    assert_eq!(doc.page_count(), saved.page_count());
    assert!((top(&doc) - top(&saved)).abs() < 1.0);
}

#[test]
fn the_line_above_a_nested_table_stays_on_its_page_after_reopening() {
    // 21217935: 표가 자라 다음 쪽에서 시작하면 저장본은 그 자리를 되감아 적는다. 종전에는 다시 열 때
    // 그 앞 문단을 고아 줄로 보고 한 줄만 다음 쪽에 넘겨 한 쪽이 늘었다.
    let file = std::fs::read("samples/task2097/21217935_simsa_jipyo.hwp").expect("표본");
    let mut doc = HwpDocument::new(&file).expect("열기");
    let path = [(0, 5, 2), (0, 0, 2), (0, 0, 0)];
    doc.insert_text_in_cell_by_path(0, 3, &path, 0, &SENTENCE.repeat(9))
        .expect("입력");
    let hwp = HwpDocument::new(&doc.export_hwp_native().expect("HWP 저장")).expect("다시 열기");
    let hwpx = HwpDocument::new(&doc.export_hwpx_native().expect("HWPX 저장")).expect("다시 열기");
    for (case, saved) in [("hwp", &hwp), ("hwpx", &hwpx)] {
        assert_eq!(saved.page_count(), doc.page_count(), "{case}");
    }
}

/// 문서의 첫 표를 가진 본문 문단.
fn first_table_paragraph(doc: &HwpDocument) -> usize {
    let is_table = |control: &Control| matches!(control, Control::Table(_));
    doc.document().sections[0]
        .paragraphs
        .iter()
        .position(|para| para.controls.iter().any(is_table))
        .expect("표")
}

#[test]
fn a_grown_row_that_starts_low_on_a_page_reopens_on_the_same_pages() {
    // 무작위로 만든 두 문서다. 저장 줄이 없어 되감김도 적을 수 없다. 종전에는 병합 칸이 시작하는 행을
    // 편집 중에만 글줄에서 나눠, 다시 연 행이 통째로 다음 쪽에 놓이고 넘친 글이 가려졌다.
    for (name, path, repeat) in [
        ("grown-row-low-on-page", [(0, 0, 5), (0, 9, 0)], 9),
        ("grown-row-over-three-pages", [(0, 0, 1), (0, 14, 0)], 30),
    ] {
        let file = std::fs::read(format!("tests/fixtures/nested-rowspan-edit/{name}.hwpx"));
        let mut doc = HwpDocument::new(&file.expect("표본")).expect("열기");
        let untouched = hidden_text(&doc).len();
        let para = first_table_paragraph(&doc);
        doc.insert_text_in_cell_by_path(0, para, &path, 0, &SENTENCE.repeat(repeat))
            .expect("입력");
        let hwp = HwpDocument::new(&doc.export_hwp_native().expect("HWP 저장")).expect("다시 열기");
        let hwpx =
            HwpDocument::new(&doc.export_hwpx_native().expect("HWPX 저장")).expect("다시 열기");
        for (case, saved) in [("hwp", &hwp), ("hwpx", &hwpx)] {
            assert_eq!(saved.page_count(), doc.page_count(), "{name} {case}");
        }
        for (case, doc) in [("편집 중", &doc), ("hwp", &hwp), ("hwpx", &hwpx)] {
            assert_eq!(hidden_text(doc).len(), untouched, "{name} {case}");
        }
    }
}

#[test]
fn a_merged_cell_that_runs_past_the_page_keeps_its_text_on_the_page() {
    // 무작위로 만든 문서다. 이어진 병합 칸의 상자가 쪽 아래로 길게 넘친다. 그 상자의 아래쪽에 맞추면
    // 쪽 안에 들어가는 글(글83~글99)까지 종이 밖에 놓인다.
    let file =
        std::fs::read("tests/fixtures/nested-rowspan-edit/merged-cell-past-page-bottom.hwpx");
    let doc = HwpDocument::new(&file.expect("표본")).expect("열기");
    let hidden = hidden_text(&doc);
    for text in ["83 ", "85 ", "91 ", "97 ", "99"] {
        assert!(
            hidden.iter().all(|(page, run)| *page != 1 || run != text),
            "{text}: {hidden:?}"
        );
    }
}

/// 바깥 칸보다 넓은 안쪽 표는 그 칸에 맞춰 줄여 그린다. 글도 줄인 칸 안에서 끝나야 한다.
#[test]
fn right_aligned_text_stays_inside_a_nested_table_shrunk_to_its_cell() {
    fn walk(node: &RenderNode, cell: Option<(u32, f64)>, out: &mut Vec<(u32, String, f64)>) {
        let cell = match &node.node_type {
            RenderNodeType::TableCell(found) => found
                .model_cell_index
                .map(|index| (index, node.bbox.x + node.bbox.width)),
            _ => cell,
        };
        if let (RenderNodeType::TextRun(run), Some((index, right))) = (&node.node_type, cell) {
            if !run.text.trim().is_empty() {
                out.push((
                    index,
                    run.text.clone(),
                    node.bbox.x + node.bbox.width - right,
                ));
            }
        }
        for child in &node.children {
            walk(child, cell, out);
        }
    }
    let doc = open("cell-spacing-600");
    let mut runs = Vec::new();
    walk(
        &doc.build_page_render_tree(3).expect("4쪽").root,
        None,
        &mut runs,
    );
    let last_rows: Vec<_> = runs
        .iter()
        .filter(|(cell, ..)| [55, 56].contains(cell))
        .collect();
    assert!(!last_rows.is_empty());
    let outside: Vec<_> = last_rows.iter().filter(|(.., past)| *past > 0.5).collect();
    assert!(outside.is_empty(), "{outside:?}");
}
