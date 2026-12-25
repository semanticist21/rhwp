//! 복사·오려 두기·옮기기는 보이는 글만 옮긴다. 지운 글과 변경 기록은 원래 자리에 남고, 붙인 글은 새 글이다.
//! 기록까지 옮기면 기록 하나가 두 곳을 덮어 거절할 때 지운 글이 붙인 자리에도 살아난다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::queries::BookmarkPlace;
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::document::Document;
use rhwp::model::paragraph::{Paragraph, RangeTag};
use rhwp::model::track_change;
use rhwp::serializer::serialize_document;
use rhwp::wasm_api::HwpDocument;

const DATE: &str = "2026-12-24T00:00:00Z";
const LINES: [&str; 3] = ["가나다라마바", "둘째문단", "끝줄"];
type Path = Vec<(usize, usize, usize)>;

/// 세 문단 문서. `cell`이면 표 칸 안이다. 본문 문단 번호와 칸 경로를 함께 돌려준다.
fn document(cell: bool) -> (DocumentCore, usize, Path) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    if !cell {
        for (index, line) in LINES.iter().enumerate() {
            if index > 0 {
                let end = LINES[index - 1].chars().count();
                core.split_paragraph_native(0, index - 1, end, None)
                    .unwrap();
            }
            core.insert_text_native(0, index, 0, line).unwrap();
        }
        return (core, 0, Vec::new());
    }
    core.create_table_ex_native(0, 0, 0, 1, 1, false, None, None)
        .unwrap();
    let is_table = |control: &Control| matches!(control, Control::Table(_));
    let paragraphs = &core.document().sections[0].paragraphs;
    let para = (paragraphs.iter())
        .position(|p| p.controls.iter().any(is_table))
        .unwrap();
    let control = paragraphs[para].controls.iter().position(is_table).unwrap();
    for (index, line) in LINES.iter().enumerate() {
        if index > 0 {
            let end = LINES[index - 1].chars().count();
            core.split_paragraph_in_cell_by_path(0, para, &[(control, 0, index - 1)], end, None)
                .unwrap();
        }
        core.insert_text_in_cell_by_path(0, para, &[(control, 0, index)], 0, line)
            .unwrap();
    }
    (core, para, vec![(control, 0, 0)])
}

fn list<'a>(core: &'a DocumentCore, para: usize, path: &Path) -> &'a [Paragraph] {
    let paragraphs = &core.document().sections[0].paragraphs;
    match path.first() {
        Some(&(control, cell, _)) => match &paragraphs[para].controls[control] {
            Control::Table(table) => &table.cells[cell].paragraphs,
            _ => unreachable!(),
        },
        None => paragraphs,
    }
}

fn lines(core: &DocumentCore, para: usize, path: &Path) -> Vec<String> {
    (list(core, para, path).iter())
        .map(|p| p.text.clone())
        .collect()
}

/// `index`번째 문단의 (본문 문단, 칸 경로)
fn at(para: usize, path: &Path, index: usize) -> (usize, Path) {
    match path.first() {
        Some(&(control, cell, _)) => (para, vec![(control, cell, index)]),
        None => (index, Vec::new()),
    }
}

fn record(
    core: &mut DocumentCore,
    (para, path): &(usize, Path),
    start: usize,
    end: usize,
    text: &str,
) {
    core.record_text_edit(0, *para, path, start, end, text, "김", DATE, true)
        .unwrap();
}

/// 모든 기록을 뒤부터 결정한다. 결정하지 못하고 남은 수를 돌려준다.
fn decide_all(core: &mut DocumentCore, accept: bool) -> usize {
    loop {
        let count = track_change::change_records(&core.document().doc_info).count();
        if !(1..=count as u32)
            .rev()
            .any(|id| core.decide_text_change(id, accept).is_ok())
        {
            return count;
        }
    }
}

fn check(
    core: &mut DocumentCore,
    para: usize,
    path: &Path,
    accepted: &[&str],
    rejected: &[&str],
    case: &str,
) {
    let mut wrong = Vec::new();
    for (accept, want) in [(true, accepted), (false, rejected)] {
        let mut decide = |doc: &mut DocumentCore, name: &str| {
            let left = decide_all(doc, accept);
            let got = lines(doc, para, path);
            if left > 0 || got != want {
                wrong.push(format!(
                    "{name} 수락 {accept}: {got:?} != {want:?}, 남은 기록 {left}"
                ));
            }
        };
        for (name, bytes) in [
            ("HWP", core.export_hwp_native().unwrap()),
            ("HWPX", core.export_hwpx_native().unwrap()),
        ] {
            decide(&mut DocumentCore::from_bytes(&bytes).unwrap(), name);
        }
        let snapshot = core.save_snapshot_native();
        decide(core, "화면");
        core.restore_snapshot_native(snapshot).unwrap();
    }
    assert!(wrong.is_empty(), "{case}\n{}", wrong.join("\n"));
}

/// 첫 문단 `from`부터 `last` 문단 `to`까지 복사해 끝 문단의 첫 글자 뒤에 붙인다. 붙인 뒤 끝 문단이 시작하는 번호다.
fn copy_paste(
    core: &mut DocumentCore,
    para: usize,
    path: &Path,
    from: usize,
    last: usize,
    to: usize,
) {
    if path.is_empty() {
        core.copy_selection_logical_native(0, 0, from, last, to)
            .unwrap();
        core.paste_internal_native(0, 2, 1).unwrap();
    } else {
        core.copy_selection_in_cell_by_path_native(0, para, path, 0, from, last, to)
            .unwrap();
        let (_, target) = at(para, path, 2);
        core.paste_internal_in_cell_by_path_native(0, para, &target, 1)
            .unwrap();
    }
}

#[test]
fn a_copy_over_deleted_or_inserted_text_is_plain() {
    for cell in [false, true] {
        for (marked, several) in [(false, false), (true, false), (false, true), (true, true)] {
            // 가운데를 지우고 다른 자리에 넣은 글까지 담는다.
            let (mut core, para, path) = document(cell);
            let first = at(para, &path, 0);
            record(&mut core, &first, 2, 4, "");
            record(&mut core, &first, 3, 3, "새");
            if marked {
                let place = BookmarkPlace {
                    section: 0,
                    para: first.0,
                    cell_path: first.1.clone(),
                    header_footer: None,
                };
                let end_para = if cell { 0 } else { first.0 };
                core.add_block_bookmark_native(&place, 0, end_para, 1, "블록")
                    .unwrap();
            }
            assert_eq!(lines(&core, para, &path)[0], "가나마새바");
            let pasted: &[&str] = if several {
                copy_paste(&mut core, para, &path, 1, 1, 2);
                &["끝나마새바", "둘째줄"]
            } else {
                copy_paste(&mut core, para, &path, 1, 0, 5);
                &["끝나마새바줄"]
            };
            let with = |first| [&[first, "둘째문단"], pasted].concat();
            check(
                &mut core,
                para,
                &path,
                &with("가나마새바"),
                &with("가나다라마바"),
                &format!("칸 {cell}, 표지 {marked}, 여러 문단 {several}"),
            );
        }
    }
}

/// 기록하며 옮기면 원래 자리의 글은 지운 기록으로 남고, 모두 거절하면 처음 글이 돌아온다. 붙인 글의 기록은 앱처럼
/// 붙인 글을 기록된 글로 다시 넣어 만든다.
#[test]
fn a_recorded_move_can_be_rejected_as_a_whole() {
    for cell in [false, true] {
        let (mut core, para, path) = document(cell);
        let (first, third) = (at(para, &path, 0), at(para, &path, 2));
        record(&mut core, &first, 2, 4, "");
        copy_paste(&mut core, para, &path, 1, 0, 3);
        assert_eq!(lines(&core, para, &path)[2], "끝나마줄");
        record(&mut core, &third, 2, 2, "나마");
        for (start, count) in [(4, 1), (1, 1)] {
            if cell {
                core.delete_text_in_cell_by_path(0, para, &third.1, start, count)
                    .unwrap();
            } else {
                core.delete_text_native(0, 2, start, count).unwrap();
            }
        }
        // 숨은 글이 사이에 있으므로 앱처럼 조각마다 뒤부터 지운다.
        record(&mut core, &first, 2, 3, "");
        record(&mut core, &first, 1, 2, "");
        check(
            &mut core,
            para,
            &path,
            &["가바", "둘째문단", "끝나마줄"],
            &LINES,
            &format!("옮기기, 칸 {cell}"),
        );
    }
}

/// `from`부터 `to`까지(문단, 글자 자리) 기록하지 않고 오려 낸다.
fn cut(
    core: &mut DocumentCore,
    para: usize,
    path: &Path,
    from: (usize, usize),
    to: (usize, usize),
) {
    if path.is_empty() {
        core.copy_selection_logical_native(0, from.0, from.1, to.0, to.1)
            .unwrap();
        core.delete_range_logical_native(0, from.0, from.1, to.0, to.1)
            .unwrap();
    } else {
        core.copy_selection_in_cell_by_path_native(0, para, path, from.0, from.1, to.0, to.1)
            .unwrap();
        core.delete_range_in_cell_by_path(0, para, path, from.0, from.1, to.0, to.1)
            .unwrap();
    }
}

fn paste(core: &mut DocumentCore, para: usize, path: &Path, (index, offset): (usize, usize)) {
    if path.is_empty() {
        core.paste_internal_native(0, index, offset).unwrap();
    } else {
        let (_, target) = at(para, path, index);
        core.paste_internal_in_cell_by_path_native(0, para, &target, offset)
            .unwrap();
    }
}

/// 양 끝 문단의 기록은 원래 자리에 남지만, 통째로 오린 가운데 문단의 기록은 조각에만 있으므로 함께 옮긴다.
#[test]
fn a_whole_paragraph_cut_between_others_takes_its_only_history_along() {
    for cell in [false, true] {
        let (mut core, para, path) = document(cell);
        record(&mut core, &at(para, &path, 0), 2, 4, "");
        record(&mut core, &at(para, &path, 1), 0, 2, "");
        cut(&mut core, para, &path, (0, 1), (2, 1));
        assert_eq!(lines(&core, para, &path), ["가줄"]);
        paste(&mut core, para, &path, (0, 2));
        check(
            &mut core,
            para,
            &path,
            &["가줄나마바", "문단", "끝"],
            &["가다라줄나마바", "둘째문단", "끝"],
            &format!("칸 {cell}"),
        );
    }
}

/// 누름틀 글의 끝을 덮어 쓴 기록도 누름틀 문단을 통째로 오리면 조각에만 남으므로, 거절하면 누름틀의 원래 글이 돌아온다.
#[test]
fn a_cut_field_takes_the_change_at_its_edge_along() {
    let (mut core, para, path) = document(false);
    core.insert_click_here_field_at(0, 1, 2, "안내", "", "틀", true)
        .unwrap();
    core.set_field_value_by_name("틀", "값글").unwrap();
    record(&mut core, &at(para, &path, 0), 2, 4, "");
    record(&mut core, &at(para, &path, 1), 3, 4, "셋넷");
    assert_eq!(lines(&core, para, &path)[1], "둘째값셋넷문단");
    cut(&mut core, para, &path, (0, 1), (2, 1));
    assert_eq!(lines(&core, para, &path), ["가줄"]);
    paste(&mut core, para, &path, (0, 2));
    check(
        &mut core,
        para,
        &path,
        &["가줄나마바", "둘째값셋넷문단", "끝"],
        &["가다라줄나마바", "둘째값글문단", "끝"],
        "누름틀 문단 옮기기",
    );
    assert_eq!(decide_all(&mut core, false), 0);
    let fields = core.collect_all_fields();
    let values: Vec<&str> = fields.iter().map(|field| field.value.as_str()).collect();
    assert_eq!(values, ["값글"]);
}

/// 오린 뒤 앞선 기록을 결정하면 문서의 뒤 기록 번호가 당겨진다. 조각의 기록도 함께 따라가 제 기록과 지운 글을 지키고,
/// 결정을 되돌리면 원래 번호로 돌아온다.
#[test]
fn records_in_the_cut_text_follow_a_decision_and_its_undo() {
    for cell in [false, true] {
        for accept in [false, true] {
            for undone in [false, true] {
                let (mut core, para, path) = document(cell);
                record(&mut core, &at(para, &path, 0), 2, 4, "");
                record(&mut core, &at(para, &path, 1), 0, 2, "");
                cut(&mut core, para, &path, (0, 1), (2, 1));
                let snapshot = core.save_snapshot_native();
                core.decide_text_change(1, accept).unwrap();
                if undone {
                    core.restore_snapshot_native(snapshot).unwrap();
                }
                let end = lines(&core, para, &path)[0].chars().count();
                paste(&mut core, para, &path, (0, end));
                // 되돌리지 않은 결정은 뒤에 어떻게 결정해도 그대로다.
                let first = |later: bool| {
                    let taken = if undone { later } else { accept };
                    if taken {
                        "가줄나마바"
                    } else {
                        "가다라줄나마바"
                    }
                };
                check(
                    &mut core,
                    para,
                    &path,
                    &[first(true), "문단", "끝"],
                    &[first(false), "둘째문단", "끝"],
                    &format!("칸 {cell}, 수락 {accept}, 되돌림 {undone}"),
                );
            }
        }
    }
}

/// 여러 문단에 걸친 삽입 기록은 조각에서 통째로 빠지고, 같은 문단에서 조각에만 남은 삭제 기록은 옮겨진다.
#[test]
fn a_record_shared_with_the_source_leaves_the_others_in_its_paragraph() {
    for cell in [false, true] {
        let (mut core, para, path) = document(cell);
        record(&mut core, &at(para, &path, 0), 3, 3, "새롬");
        if cell {
            core.split_paragraph_in_cell_by_path(0, para, &path, 4, None)
                .unwrap();
        } else {
            core.split_paragraph_native(0, 0, 4, None).unwrap();
        }
        record(&mut core, &at(para, &path, 1), 1, 3, "");
        assert_eq!(
            lines(&core, para, &path),
            ["가나다새", "롬바", "둘째문단", "끝줄"]
        );
        cut(&mut core, para, &path, (0, 4), (2, 1));
        assert_eq!(lines(&core, para, &path), ["가나다새째문단", "끝줄"]);
        paste(&mut core, para, &path, (1, 2));
        check(
            &mut core,
            para,
            &path,
            &["가나다새째문단", "끝줄", "롬바", "둘"],
            &["가나다째문단", "끝줄", "롬라마바", "둘"],
            &format!("칸 {cell}"),
        );
    }
}

/// 앱의 표 선 긋기처럼 칸 글을 새 칸에 먼저 붙이고 원래 범위를 지울 때, 옮긴다고 알리면 기록과 지운 글도 따라간다.
/// 알리지 않은 복사는 보이는 글만 붙인다.
#[test]
fn text_moved_to_another_cell_takes_its_history_along() {
    for moves in [None, Some(true)] {
        let (mut core, para, path) = document(true);
        let control = path[0].0;
        core.insert_table_row_native(0, para, control, 0, true)
            .unwrap();
        record(&mut core, &at(para, &path, 1), 1, 3, "");
        let mut doc = HwpDocument::from(core);
        let json = format!(r#"[{{"controlIndex":{control},"cellIndex":0,"cellParaIndex":0}}]"#);
        doc.copy_selection_in_cell_by_path_logical(0, para as u32, &json, 0, 2, 2, 2, moves)
            .unwrap();
        doc.paste_internal_in_cell_by_path_native(0, para, &[(control, 1, 0)], 0)
            .unwrap();
        let moved = vec![(control, 1, 0)];
        if moves.is_none() {
            assert_eq!(decide_all(&mut doc, false), 0);
            assert_eq!(lines(&doc, para, &path), LINES);
            assert_eq!(lines(&doc, para, &moved), ["다라마바", "둘단", "끝줄"]);
            continue;
        }
        doc.delete_range_in_cell_logical_by_path(0, para, &path, 0, 2, 2, 2)
            .unwrap();
        check(
            &mut doc,
            para,
            &moved,
            &["다라마바", "둘단", "끝줄"],
            &["다라마바", "둘째문단", "끝줄"],
            "다른 칸으로 옮기기",
        );
        assert_eq!(decide_all(&mut doc, false), 0);
        assert_eq!(lines(&doc, para, &path), ["가나"]);
    }
}

/// 원본을 잘라 내 기록이 조각에만 남으면 표 안의 기록도 함께 옮긴다. 다시 붙이면 보이는 글만 붙는다.
#[test]
fn a_cut_table_takes_its_only_history_along() {
    let (mut core, para, path) = document(true);
    record(&mut core, &at(para, &path, 0), 2, 4, "");
    let control = path[0].0;
    core.copy_control_native(0, para, &[], control).unwrap();
    core.delete_table_control_native(0, para, control).unwrap();
    let references = |core: &DocumentCore| {
        (core.document().sections[0].paragraphs.iter())
            .flat_map(|p| &p.controls)
            .filter_map(|control| match control {
                Control::Table(table) => Some(&table.cells[0].paragraphs[0]),
                _ => None,
            })
            .map(|p| p.tracking.as_ref().is_some_and(|t| !t.items.is_empty()))
            .collect::<Vec<_>>()
    };
    let last = core.document().sections[0].paragraphs.len() - 1;
    core.paste_control_native(0, last, 0).unwrap();
    assert_eq!(references(&core), [true]);
    let last = core.document().sections[0].paragraphs.len() - 1;
    core.paste_control_native(0, last, 0).unwrap();
    assert_eq!(references(&core), [true, false]);
}

/// 칸 안의 표에 행과 열을 바꿔 붙일 때도 보이는 글만 붙는다.
#[test]
fn cells_swapped_into_a_nested_table_leave_history_behind() {
    let (mut core, para, path) = document(true);
    record(&mut core, &at(para, &path, 0), 2, 4, "");
    let host = vec![(path[0].0, 0, 2)];
    core.create_table_in_cell_by_path_native(0, para, &host, 2, 1, 1, None, None, false)
        .unwrap();
    let cell = list(&core, para, &path);
    let (index, control) = (cell.iter().enumerate())
        .find_map(|(index, p)| {
            let control = (p.controls.iter()).position(|c| matches!(c, Control::Table(_)))?;
            Some((index, control))
        })
        .unwrap();
    let nested = [(path[0].0, 0, index), (control, 0, 0)];
    let inner = |core: &DocumentCore| -> Vec<String> {
        let Control::Table(table) = &list(core, para, &path)[index].controls[control] else {
            unreachable!()
        };
        (table.cells[0].paragraphs.iter())
            .map(|p| p.text.clone())
            .collect()
    };
    core.copy_table_cells_transposed_by_path(0, para, &path, (0, 0, 0, 0))
        .unwrap();
    core.paste_table_cells_transposed_by_path(0, para, &nested, 0, 0)
        .unwrap();
    assert_eq!(inner(&core)[..2], ["가나마바", LINES[1]]);
    assert_eq!(decide_all(&mut core, false), 0);
    assert_eq!(inner(&core)[..2], ["가나마바", LINES[1]]);
    assert_eq!(lines(&core, para, &path)[0], LINES[0]);
}

/// 칸을 칸으로 붙일 때도, 행과 열을 바꿔 붙일 때도 보이는 글만 붙는다.
#[test]
fn copied_cells_leave_history_behind() {
    for swapped in [false, true] {
        let (mut core, para, path) = document(true);
        record(&mut core, &at(para, &path, 0), 2, 4, "");
        core.create_table_ex_native(0, 0, 0, 1, 1, false, None, None)
            .unwrap();
        let tables = |core: &DocumentCore| -> Vec<(usize, usize)> {
            (core.document().sections[0].paragraphs.iter().enumerate())
                .flat_map(|(pi, p)| {
                    (p.controls.iter().enumerate())
                        .filter(|(_, c)| matches!(c, Control::Table(_)))
                        .map(move |(ci, _)| (pi, ci))
                })
                .collect()
        };
        let places = tables(&core);
        let (source, target) = (places.iter()).partition::<Vec<_>, _>(|&&(pi, ci)| {
            !lines(&core, pi, &vec![(ci, 0, 0)])[0].is_empty()
        });
        let ((from, from_control), (to, to_control)) = (source[0], target[0]);
        let source = vec![(from_control, 0, 0)];
        if swapped {
            core.copy_table_cells_transposed_by_path(0, from, &source, (0, 0, 0, 0))
                .unwrap();
            core.paste_table_cells_transposed_native(0, to, to_control, 0, 0)
                .unwrap();
        } else {
            core.copy_table_cells_by_path(0, from, &source, (0, 0, 0, 0))
                .unwrap();
            core.paste_table_cells_by_path(0, to, &[(to_control, 0, 0)], 0, 0, "overwrite")
                .unwrap();
        }
        let case = format!("바꿔 붙이기 {swapped}");
        let pasted = ["가나마바", LINES[1], LINES[2]];
        let target = vec![(to_control, 0, 0)];
        assert_eq!(lines(&core, to, &target), pasted, "{case}");
        assert_eq!(decide_all(&mut core, false), 0, "{case}");
        assert_eq!(lines(&core, to, &target), pasted, "{case}");
        assert_eq!(lines(&core, from, &source), LINES, "{case}");
    }
}

/// 다른 문서에서 들여온 글은 그 문서의 기록 번호를 지니지 않는다. 기록과 본문이 어긋난 파일은 영역 태그를 그대로
/// 지닌 채 열린다. 그 태그를 들이면 이 문서의 같은 번호 기록에 붙어 그 기록을 결정하지 못한다.
#[test]
fn text_from_another_document_does_not_answer_to_records_here() {
    let tagged = |doc: &Document| {
        (doc.sections[0].paragraphs.iter())
            .flat_map(|p| &p.range_tags)
            .any(|r| track_change::is_tracking_tag(r.tag))
    };
    // 기록 목록 없이 삽입 태그만 있는 파일
    let mut broken = document(false).0.document().clone();
    broken.sections[0].raw_stream = None;
    broken.sections[0].paragraphs[1].range_tags.push(RangeTag {
        start: 0,
        end: 2,
        tag: u32::from(track_change::INSERT) << 24 | 1,
    });
    let source = DocumentCore::from_bytes(&serialize_document(&broken).unwrap()).unwrap();
    assert!(tagged(source.document()));

    // 기록한 글을 기록 없이 지워, 이 문서에는 1번 기록만 남고 그 기록을 가리키는 글은 없다.
    let (mut core, para, path) = document(false);
    record(&mut core, &at(para, &path, 0), 0, 0, "넣");
    core.delete_text_native(0, 0, 0, 1).unwrap();
    core.import_clipboard_native(source.document()).unwrap();
    core.paste_internal_native(0, 2, 0).unwrap();
    assert!(!tagged(core.document()));
    let pasted = lines(&core, para, &path);
    assert!(
        pasted.iter().filter(|line| *line == "둘째문단").count() == 2,
        "{pasted:?}"
    );
    core.decide_text_change(1, false).unwrap();
    assert_eq!(lines(&core, para, &path), pasted);
}
