//! 각주 번호는 미주와 같은 규칙으로 구역마다 각주 모양의 번호 매기기를 따른다(한/글 12.30 Mac).
//!
//! - 현재 구역부터 새로 시작: 각주가 없는 구역이라도 그 구역의 시작 번호에서 다시 센다.
//! - 각주 번호의 새 번호로 시작: 다음 각주 번호를 그 값으로 정한다.
//!
//! 고정 문서는 두 구역 문서를 한/글이 열어 번호를 다시 센 뒤 저장한 것이다. 둘 다 구역 0은
//! 5부터 새로 시작이고 각주가 없으며, 구역 1은 앞 구역에 이어서이고 각주가 둘이다.
//! `restart-5-empty`는 저장 번호 1·2를 한/글이 5·6으로, `new-number-20`은 구역 1 첫머리의
//! 각주 번호 20 새 번호로 시작에 따라 7·8을 20·21로 고쳐 저장했다.
//! `page-restart-then-continue`는 구역 0을 쪽마다 새로 시작으로 바꾸고 두 쪽에 각주를 둘씩 둔
//! 것이다. 한/글은 구역 0을 1·2|1·2, 이어 세는 구역 1을 2·3으로 저장했다. 구역 0의 각주를
//! 1·2|1, 1·2|1|1, 1|1·2로 놓아도 구역 1은 2·3이었다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::wasm_api::HwpDocument;
use serde_json::Value;

const DIR: &str = "tests/fixtures/footnote_numbering";

fn open(name: &str) -> HwpDocument {
    HwpDocument::from_bytes(&std::fs::read(format!("{DIR}/{name}")).unwrap()).unwrap()
}

fn collect(paragraphs: &[Paragraph], out: &mut Vec<u16>) {
    for para in paragraphs {
        for ctrl in &para.controls {
            match ctrl {
                Control::Footnote(note) => out.push(note.number),
                Control::Table(table) => {
                    for cell in &table.cells {
                        collect(&cell.paragraphs, out);
                    }
                }
                _ => {}
            }
        }
    }
}

/// 구역마다 각주의 저장 번호.
fn numbers(doc: &HwpDocument) -> Vec<Vec<u16>> {
    doc.document()
        .sections
        .iter()
        .map(|section| {
            let mut out = Vec::new();
            collect(&section.paragraphs, &mut out);
            out
        })
        .collect()
}

fn assert_saved(doc: &HwpDocument, expected: &[Vec<u16>]) {
    assert_eq!(numbers(doc), expected);
    for bytes in [doc.export_hwp().unwrap(), doc.export_hwpx().unwrap()] {
        assert_eq!(numbers(&HwpDocument::from_bytes(&bytes).unwrap()), expected);
    }
}

#[test]
fn inserted_footnote_counts_from_an_empty_restarting_section() {
    let mut doc = open("restart-5-empty.hwpx");
    let inserted: Value =
        serde_json::from_str(&doc.insert_footnote_native(1, 0, 0).unwrap()).unwrap();
    assert_eq!(inserted["footnoteNumber"], 5);
    assert_saved(&doc, &[vec![], vec![5, 6, 7]]);
}

#[test]
fn shape_change_renumbers_the_continuing_section() {
    let mut doc = open("restart-5-empty.hwpx");
    doc.apply_footnote_shape_native(0, r#"{"startNumber":7}"#)
        .unwrap();
    assert_saved(&doc, &[vec![], vec![7, 8]]);
}

#[test]
fn new_number_control_sets_the_next_footnote() {
    let mut doc = open("new-number-20.hwpx");
    let (para, control) = doc.document().sections[1]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(pi, para)| {
            para.controls
                .iter()
                .position(|c| matches!(c, Control::Footnote(_)))
                .map(|ci| (pi, ci))
        })
        .unwrap();
    doc.delete_footnote_native(1, para, control).unwrap();
    assert_saved(&doc, &[vec![], vec![20]]);

    // 문단 끝, 남은 각주 뒤에 넣는다.
    let end = doc.document().sections[1].paragraphs[para]
        .text
        .chars()
        .count();
    let inserted: Value =
        serde_json::from_str(&doc.insert_footnote_native(1, para, end).unwrap()).unwrap();
    assert_eq!(inserted["footnoteNumber"], 21);
    assert_saved(&doc, &[vec![], vec![20, 21]]);
}

#[test]
fn section_after_a_page_restart_continues_from_two() {
    let mut doc = open("page-restart-then-continue.hwpx");
    assert_eq!(numbers(&doc), [vec![1, 2, 1, 2], vec![2, 3]]);
    let end = doc.document().sections[1].paragraphs[0]
        .text
        .chars()
        .count();
    doc.insert_footnote_native(1, 0, end).unwrap();
    assert_saved(&doc, &[vec![1, 2, 1, 2], vec![2, 3, 4]]);

    // 쪽마다 새로 시작 구역의 둘째 쪽에 넣으면 그 쪽만 늘고 뒤 구역은 그대로다.
    let end = doc.document().sections[0].paragraphs[1]
        .text
        .chars()
        .count();
    doc.insert_footnote_native(0, 1, end).unwrap();
    assert_saved(&doc, &[vec![1, 2, 1, 2, 3], vec![2, 3, 4]]);
}

/// 글째 지우거나 붙여도 쪽마다 새로 시작하는 구역의 번호를 쪽 배정에 맞춘다. 묶음 편집은 끝에서
/// 한 번 맞추고, 주석을 건드리지 않은 편집은 저장 번호를 그대로 둔다.
#[test]
fn deleting_and_pasting_text_renumbers_notes_that_restart_on_each_page() {
    for batch in [false, true] {
        // 첫 쪽: 앞글, 각주 둘, 본문, 각주 하나. 둘째 쪽: 각주 둘.
        let mut doc = open("page-restart-then-continue.hwpx");
        doc.insert_text_native(0, 0, 0, "앞글").unwrap();
        let end = doc.document().sections[0].paragraphs[0]
            .text
            .chars()
            .count();
        doc.insert_footnote_native(0, 0, end).unwrap();
        let all = [vec![1, 2, 3, 1, 2], vec![2, 3]];
        assert_saved(&doc, &all);
        let edit = |doc: &mut HwpDocument, run: &dyn Fn(&mut HwpDocument)| {
            if batch {
                doc.begin_batch_native().unwrap();
            }
            run(doc);
            if batch {
                doc.end_batch_native().unwrap();
            }
        };
        // 앞글부터 본문 첫 글자까지 앞의 각주 둘을 담는다.
        doc.copy_selection_native(0, 0, 0, 0, 3).unwrap();
        let snapshot = doc.save_snapshot_native();
        edit(&mut doc, &|doc| {
            doc.delete_range_native(0, 0, 0, 0, 3, None).unwrap();
        });
        assert_saved(&doc, &[vec![1, 1, 2], vec![2, 3]]);
        edit(&mut doc, &|doc| {
            doc.paste_internal_native(0, 0, 0).unwrap();
        });
        assert_saved(&doc, &all);
        doc.restore_snapshot_native(snapshot).unwrap();
        assert_saved(&doc, &all);
    }

    // 규칙과 다른 저장 번호도 주석을 건드리지 않으면 그대로다.
    let bytes = open("page-restart-then-continue.hwpx")
        .export_hwpx()
        .unwrap();
    let mut core = rhwp::document_core::DocumentCore::from_bytes(&bytes).unwrap();
    let mut stored = core.document().clone();
    for control in &mut stored.sections[0].paragraphs[1].controls {
        if let Control::Footnote(note) = control {
            note.number += 6;
        }
    }
    core.set_document(stored);
    let mut doc = HwpDocument::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
    assert_eq!(numbers(&doc)[0], [1, 2, 7, 8]);
    doc.insert_text_native(0, 1, 0, "새 글").unwrap();
    doc.split_paragraph_native(0, 1, 3, None).unwrap();
    assert_eq!(numbers(&doc)[0], [1, 2, 7, 8]);
}

/// 글을 지우거나 붙여 쪽마다 새로 시작하는 번호를 다시 매겨도 각주마다 고친 번호 모양·장식 문자·위 첨자는
/// 그대로다.
#[test]
fn renumbering_after_deleting_and_pasting_keeps_the_shape_of_each_note() {
    use rhwp::document_core::DocumentCore;
    /// 구역 0의 각주마다 (번호, 자동 번호의 매긴 번호)와 모양.
    fn notes(core: &DocumentCore) -> Vec<((u16, u16), String)> {
        core.document().sections[0]
            .paragraphs
            .iter()
            .flat_map(|para| &para.controls)
            .filter_map(|control| match control {
                Control::Footnote(note) => Some(note),
                _ => None,
            })
            .map(|note| {
                let auto = note
                    .paragraphs
                    .iter()
                    .flat_map(|para| &para.controls)
                    .find_map(|control| match control {
                        Control::AutoNumber(auto) => Some(auto),
                        _ => None,
                    })
                    .unwrap();
                let shape = format!(
                    "{} {} {} | {} {:?} {:?} {:?} {}",
                    note.number_shape,
                    note.before_decoration_letter,
                    note.after_decoration_letter,
                    auto.format,
                    auto.prefix_char,
                    auto.suffix_char,
                    auto.user_symbol,
                    auto.superscript,
                );
                ((note.number, auto.assigned_number), shape)
            })
            .collect()
    }
    for batch in [false, true] {
        let mut doc = open("page-restart-then-continue.hwpx");
        doc.insert_text_native(0, 0, 0, "앞글").unwrap();
        let end = doc.document().sections[0].paragraphs[0]
            .text
            .chars()
            .count();
        doc.insert_footnote_native(0, 0, end).unwrap();
        let mut stored = doc.document().clone();
        let superscript = !stored.sections[0]
            .section_def
            .footnote_shape
            .number_code_superscript;
        for control in stored.sections[0]
            .paragraphs
            .iter_mut()
            .flat_map(|para| &mut para.controls)
        {
            let Control::Footnote(note) = control else {
                continue;
            };
            note.number_shape = 1;
            note.before_decoration_letter = '<' as u16;
            note.after_decoration_letter = '>' as u16;
            for control in note.paragraphs.iter_mut().flat_map(|p| &mut p.controls) {
                if let Control::AutoNumber(auto) = control {
                    auto.format = 1;
                    auto.prefix_char = '<';
                    auto.suffix_char = '>';
                    auto.superscript = superscript;
                }
            }
        }
        doc.set_document(stored);
        let original = notes(&doc);
        let numbers = |doc: &HwpDocument| -> Vec<(u16, u16)> {
            notes(doc).into_iter().map(|(number, _)| number).collect()
        };
        assert_eq!(numbers(&doc), [(1, 1), (2, 2), (3, 3), (1, 1), (2, 2)]);
        let edit = |doc: &mut HwpDocument, run: &dyn Fn(&mut HwpDocument)| {
            if batch {
                doc.begin_batch_native().unwrap();
            }
            run(doc);
            if batch {
                doc.end_batch_native().unwrap();
            }
        };
        // 앞의 각주 둘을 지우면 그 쪽에 남은 셋째 각주가 1이 된다.
        doc.copy_selection_native(0, 0, 0, 0, 3).unwrap();
        edit(&mut doc, &|doc| {
            doc.delete_range_native(0, 0, 0, 0, 3, None).unwrap();
        });
        assert_eq!(numbers(&doc), [(1, 1), (1, 1), (2, 2)]);
        let left = notes(&doc);
        assert!(left.iter().all(|note| note.1 == original[0].1), "{left:?}");
        edit(&mut doc, &|doc| {
            doc.paste_internal_native(0, 0, 0).unwrap();
        });
        assert_eq!(notes(&doc), original, "batch={batch}");
    }
}

/// 번호를 쪽이나 구역마다 새로 매긴 HWP5를 열거나 각주를 지워도 각주 안 자동 번호는 각주 번호와 같다.
#[test]
fn opening_and_deleting_match_the_number_inside_each_note() {
    use rhwp::model::control::AutoNumberType;
    /// 각주마다 안쪽 자동 번호의 (저장 번호, 매긴 번호).
    fn inner(doc: &HwpDocument) -> Vec<Vec<(u16, u16)>> {
        let auto = |control: &Control| match control {
            Control::AutoNumber(auto) if auto.number_type == AutoNumberType::Footnote => {
                Some((auto.number, auto.assigned_number))
            }
            _ => None,
        };
        doc.document()
            .sections
            .iter()
            .map(|section| {
                section
                    .paragraphs
                    .iter()
                    .flat_map(|para| &para.controls)
                    .filter_map(|control| match control {
                        Control::Footnote(note) => Some(note),
                        _ => None,
                    })
                    .flat_map(|note| &note.paragraphs)
                    .flat_map(|para| &para.controls)
                    .filter_map(auto)
                    .collect()
            })
            .collect()
    }
    let mut doc = open("page-restart-then-continue.hwpx");
    doc.insert_text_native(0, 0, 0, "앞글").unwrap();
    let end = doc.document().sections[0].paragraphs[0]
        .text
        .chars()
        .count();
    doc.insert_footnote_native(0, 0, end).unwrap();
    let mut doc = HwpDocument::from_bytes(&doc.export_hwp().unwrap()).unwrap();
    assert_eq!(numbers(&doc), [vec![1, 2, 3, 1, 2], vec![2, 3]]);
    assert_eq!(
        inner(&doc),
        [
            vec![(1, 1), (2, 2), (3, 3), (1, 1), (2, 2)],
            vec![(2, 2), (3, 3)]
        ]
    );

    // 첫 쪽의 앞 각주 둘을 지운다. 둘째 쪽과 뒤 구역의 각주 번호는 그대로다.
    doc.delete_range_native(0, 0, 0, 0, 3, None).unwrap();
    assert_eq!(numbers(&doc), [vec![1, 1, 2], vec![2, 3]]);
    assert_eq!(
        inner(&doc),
        [vec![(1, 1), (1, 1), (2, 2)], vec![(2, 2), (3, 3)]]
    );
}

#[test]
fn linked_print_carries_both_numbers_through_a_document_without_notes() {
    use rhwp::document_core::DocumentCore;
    let mut middle = DocumentCore::new_empty();
    middle.create_blank_document_native().unwrap();
    middle.continue_print_numbers(Some(8), Some(12)).unwrap();
    let page: Value = serde_json::from_str(&middle.get_page_info_native(0).unwrap()).unwrap();
    assert_eq!(page["pageNumber"], 8);
    assert_eq!(middle.next_print_footnote().unwrap(), 12);

    let mut next = open("restart-5-empty.hwpx");
    next.continue_print_numbers(None, Some(middle.next_print_footnote().unwrap()))
        .unwrap();
    assert_eq!(numbers(&next), [vec![], vec![12, 13]]);
    assert_eq!(next.next_print_footnote().unwrap(), 14);
}

#[test]
fn linked_print_preserves_explicit_page_and_footnote_restarts() {
    use rhwp::model::control::AutoNumberType;
    let mut doc = open("new-number-20.hwpx");
    doc.insert_new_number_native(0, 1, 0, 42).unwrap();
    doc.continue_print_numbers(Some(8), Some(12)).unwrap();
    let page = |index| {
        serde_json::from_str::<Value>(&doc.get_page_info_native(index).unwrap()).unwrap()
            ["pageNumber"]
            .clone()
    };
    assert_eq!(page(0), 8);
    assert_eq!(page(1), 42);
    assert_eq!(page(2), 43);
    assert_eq!(page(3), 44);
    assert_eq!(numbers(&doc), [vec![], vec![20, 21]]);
    assert_eq!(doc.next_print_footnote().unwrap(), 22);

    let mut empty = rhwp::document_core::DocumentCore::new_empty();
    empty.create_blank_document_native().unwrap();
    empty
        .insert_new_number_of_kind_native(0, 0, 0, 30, AutoNumberType::Footnote)
        .unwrap();
    empty.continue_print_numbers(None, Some(12)).unwrap();
    assert_eq!(empty.next_print_footnote().unwrap(), 30);
}

#[test]
fn linked_print_starts_only_the_first_page_of_a_page_restart_section() {
    let mut doc = open("page-restart-then-continue.hwpx");
    doc.continue_print_numbers(None, Some(8)).unwrap();
    assert_eq!(numbers(&doc), [vec![8, 9, 1, 2], vec![2, 3]]);
    assert_eq!(doc.next_print_footnote().unwrap(), 4);
}

#[test]
fn linked_print_checks_number_limits_before_changing_the_document() {
    use rhwp::document_core::DocumentCore;
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_footnote_native(0, 0, 0).unwrap();
    assert!(doc.continue_print_numbers(Some(65536), Some(10)).is_err());
    assert!(doc.continue_print_numbers(Some(3), Some(0)).is_err());
    assert_eq!(doc.next_print_footnote().unwrap(), 2);
    let page: Value = serde_json::from_str(&doc.get_page_info_native(0).unwrap()).unwrap();
    assert_eq!(page["pageNumber"], 1);
    doc.continue_print_numbers(None, Some(u16::MAX)).unwrap();
    assert!(doc.next_print_footnote().is_err());
}
