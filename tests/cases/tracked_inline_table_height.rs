//! 글자처럼 취급 표의 칸에 기록한 글을 거절하거나 지우면 표 높이와 표가 놓인 줄, 뒤 글, 쪽 수가 처음으로 돌아온다.
//!
//! 기록하는 입력이 표를 키우는데 결정이 되돌리지 않으면 자란 높이가 저장되고 뒤 글이 아래에 남는다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;

const DATE: &str = "2026-12-24T00:00:00Z";
const LONG: &str = "칸 너비를 넘어 여러 줄이 되는 글입니다. 표가 이 글만큼 자랍니다. ";
type Path = Vec<(usize, usize, usize)>;

fn paragraphs(list: &[Paragraph], out: &mut Vec<String>) {
    for (index, para) in list.iter().enumerate() {
        let lines: Vec<_> = (para.line_segs.iter())
            .map(|line| (line.text_start, line.vertical_pos, line.line_height))
            .collect();
        out.push(format!("{index} {:?} {lines:?}", para.text));
        for control in &para.controls {
            if let Control::Table(table) = control {
                out.push(format!("표 {}", table.common.height));
                for cell in &table.cells {
                    paragraphs(&cell.paragraphs, out);
                }
            }
        }
    }
}

/// 표 높이, 모든 줄의 자리, 쪽 수.
fn state(doc: &DocumentCore) -> Vec<String> {
    let mut out = vec![format!("쪽 {}", doc.page_count())];
    for section in &doc.document().sections {
        paragraphs(&section.paragraphs, &mut out);
    }
    out
}

fn table_at(paras: &[Paragraph]) -> usize {
    (paras[0].controls.iter())
        .position(|c| matches!(c, Control::Table(_)))
        .unwrap()
}

/// 글자처럼 취급 표와 그 아래 글. `depth`만큼 표를 겹치고 가장 안쪽 칸의 경로를 준다.
fn subject(depth: usize) -> (DocumentCore, Path) {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.split_paragraph_native(0, 0, 0, None).unwrap();
    doc.insert_text_native(0, 1, 0, "표 아래 글").unwrap();
    doc.create_table_ex_native(0, 0, 0, 2, 2, true, Some(&[12000, 12000]), None)
        .unwrap();
    let mut path = vec![(table_at(&doc.document().sections[0].paragraphs), 1, 0)];
    for _ in 1..depth {
        doc.create_table_in_cell_by_path_native(0, 0, &path, 0, 1, 1, None, None, true)
            .unwrap();
        let mut list = doc.document().sections[0].paragraphs.as_slice();
        for &(control, cell, _) in &path {
            let Control::Table(table) = &list[0].controls[control] else {
                unreachable!()
            };
            list = &table.cells[cell].paragraphs;
        }
        path.push((table_at(list), 0, 0));
    }
    doc.insert_text_in_cell_by_path(0, 0, &path, 0, &LONG.repeat(2))
        .unwrap();
    (doc, path)
}

fn reopened(doc: &mut DocumentCore, format: usize) -> DocumentCore {
    let bytes = match format {
        0 => doc.export_hwp_native(),
        _ => doc.export_hwpx_native(),
    };
    DocumentCore::from_bytes(&bytes.unwrap()).unwrap()
}

#[test]
fn undoing_a_recorded_change_in_a_cell_puts_the_table_and_the_text_below_back() {
    let long = LONG.repeat(3);
    let length = LONG.chars().count();
    for depth in [1, 2, 3] {
        let (mut start, path) = subject(depth);
        let before = state(&start);
        type Edit<'a> = (&'a str, &'a dyn Fn(&mut DocumentCore));
        let edits: [Edit; 5] = [
            ("넣고 거절", &|doc| {
                doc.record_text_edit(0, 0, &path, 3, 3, &long, "가", DATE, true)
                    .unwrap();
                assert_ne!(state(doc), before);
                doc.decide_text_change(1, false).unwrap();
            }),
            ("넣고 지우기", &|doc| {
                doc.record_text_edit(0, 0, &path, 3, 3, &long, "가", DATE, true)
                    .unwrap();
                let end = 3 + long.chars().count();
                doc.record_text_edit(0, 0, &path, 3, end, "", "가", DATE, true)
                    .unwrap();
            }),
            ("지우고 거절", &|doc| {
                doc.record_text_edit(0, 0, &path, 0, length, "", "가", DATE, true)
                    .unwrap();
                doc.decide_text_change(1, false).unwrap();
            }),
            ("바꾸고 모두 거절", &|doc| {
                doc.record_text_edit(0, 0, &path, 3, length, &long, "가", DATE, true)
                    .unwrap();
                doc.record_text_edit(0, 0, &path, 0, 0, &long, "나", DATE, true)
                    .unwrap();
                for id in [3, 2, 1] {
                    doc.decide_text_change(id, false).unwrap();
                }
            }),
            ("문단 나누고 거절", &|doc| {
                doc.split_paragraph_in_cell_by_path(0, 0, &path, 3, None)
                    .unwrap();
                doc.record_paragraph_boundary(0, 0, &path, 3, None, "가", DATE)
                    .unwrap();
                doc.decide_text_change(1, false).unwrap();
            }),
        ];
        for (name, edit) in edits {
            let (mut doc, _) = subject(depth);
            edit(&mut doc);
            assert_eq!(state(&doc), before, "{depth} {name}");
            for format in 0..2 {
                assert_eq!(
                    state(&reopened(&mut doc, format)),
                    state(&reopened(&mut start, format)),
                    "{depth} {name} {format}"
                );
            }
        }
    }
}

/// 옆 사람의 기록을 남긴 채 한 기록만 결정해도 남은 글만 든 표와 같다.
#[test]
fn deciding_one_change_in_a_cell_sizes_the_table_for_the_rest() {
    let long = LONG.repeat(3);
    let (mut alone, path) = subject(2);
    alone
        .record_text_edit(0, 0, &path, 0, 0, &long, "나", DATE, true)
        .unwrap();
    let both = || {
        let (mut doc, _) = subject(2);
        doc.record_text_edit(0, 0, &path, 3, 3, &long, "가", DATE, true)
            .unwrap();
        doc.record_text_edit(0, 0, &path, 0, 0, &long, "나", DATE, true)
            .unwrap();
        doc
    };
    let mut accepted = both();
    let full = state(&accepted);
    accepted.decide_text_change(2, true).unwrap();
    assert_eq!(state(&accepted), full);
    let mut rejected = both();
    rejected.decide_text_change(1, false).unwrap();
    assert_eq!(state(&rejected), state(&alone));
}

/// 실물 파일의 이어진 표에서도 같다. 문단을 나눴다 합친 기록과 되돌리기도 함께 본다.
#[test]
fn a_saved_document_returns_to_its_start_after_the_recorded_change_is_gone() {
    let file = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/issue7661_backgrounds/verification/gradient.hwpx"
    );
    let original = std::fs::read(file).unwrap();
    let hwp = DocumentCore::from_bytes(&original)
        .unwrap()
        .export_hwp_native()
        .unwrap();
    for (format, bytes) in [("HWPX", original), ("HWP", hwp)] {
        let path = [(2, 1, 0)];
        let long = LONG.repeat(3);
        // 불러온 줄과 고친 뒤의 줄은 짜는 길이 다르므로, 글을 넣었다 뺀 문서를 처음으로 삼는다.
        let open = || {
            let mut doc = DocumentCore::from_bytes(&bytes).unwrap();
            doc.insert_text_in_cell_by_path(0, 0, &path, 0, &long)
                .unwrap();
            doc.delete_text_in_cell_by_path(0, 0, &path, 0, long.chars().count())
                .unwrap();
            doc
        };
        let before = state(&open());
        let grown = |doc: &mut DocumentCore| {
            doc.record_text_edit(0, 0, &path, 0, 0, &long, "가", DATE, true)
                .unwrap();
            assert_ne!(state(doc), before);
        };
        let mut doc = open();
        grown(&mut doc);
        doc.decide_text_change(1, false).unwrap();
        assert_eq!(state(&doc), before, "{format} 거절");
        // 첫 결정이 남긴 높이를 다음 결정이 불러온 높이로 보면 표가 낮아지지 않는다. 결정한 변경의 번호는 뒤에서 당겨진다.
        for order in [[1, 1], [2, 1]] {
            let mut doc = open();
            grown(&mut doc);
            doc.record_text_edit(0, 0, &path, 0, 0, &long, "나", DATE, true)
                .unwrap();
            for id in order {
                doc.decide_text_change(id, false).unwrap();
            }
            assert_eq!(state(&doc), before, "{format} 모두 거절 {order:?}");
        }
        let mut doc = open();
        grown(&mut doc);
        doc.record_text_edit(0, 0, &path, 0, long.chars().count(), "", "가", DATE, true)
            .unwrap();
        assert_eq!(state(&doc), before, "{format} 지우기");
        let mut doc = open();
        let saved = doc.save_snapshot_native();
        grown(&mut doc);
        doc.restore_snapshot_native(saved).unwrap();
        assert_eq!(state(&doc), before, "{format} 되돌리기");
    }
}

/// 표가 자란 채 저장한 파일을 열어 안쪽 표의 글을 지웠다가 다시 쳐도 바깥 표가 안쪽 표를 누르지 않는다.
#[test]
fn text_typed_again_in_an_inner_table_grows_the_outer_table_again() {
    for depth in [2, 3] {
        let (mut doc, path) = subject(depth);
        let text = LONG.repeat(8);
        let length = text.chars().count();
        doc.insert_text_in_cell_by_path(0, 0, &path, 0, &text)
            .unwrap();
        for format in 0..2 {
            let mut doc = reopened(&mut doc, format);
            // 불러온 줄과 고친 뒤의 줄은 짜는 길이 다르므로 한 글자를 고친 문서와 견준다.
            doc.insert_text_in_cell_by_path(0, 0, &path, 0, "가")
                .unwrap();
            doc.delete_text_in_cell_by_path(0, 0, &path, 0, 1).unwrap();
            let grown = state(&doc);
            doc.delete_text_in_cell_by_path(0, 0, &path, 0, length)
                .unwrap();
            assert_ne!(state(&doc), grown);
            doc.insert_text_in_cell_by_path(0, 0, &path, 0, &text)
                .unwrap();
            assert_eq!(state(&doc), grown, "{depth} {format}");
        }
    }
}
