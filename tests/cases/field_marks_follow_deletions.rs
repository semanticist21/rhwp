//! 링크·누름틀·블록 책갈피·메모의 시작·끝 표지에 걸친 지우기, 표지 옆 백스페이스·Delete, 추적 중의 입력·걸기·걷기.
//!
//! 기대값은 한컴 2024에서 "abCDef"의 CD에 필드를 걸고 잰 결과다. `[`와 `]`는 필드의 시작과 끝이다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::hyperlink::HyperlinkTarget;
use rhwp::document_core::queries::BookmarkPlace;
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::track_change::change_records;
use rhwp::wasm_api::HwpDocument;
use serde_json::json;

const DATE: &str = "2026-12-31T00:00:00Z";
type Path<'a> = &'a [(usize, usize, usize)];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Link,
    ClickHere,
    Bookmark,
    Memo,
}
const KINDS: [Kind; 4] = [Kind::Link, Kind::ClickHere, Kind::Bookmark, Kind::Memo];

fn place(path: Path) -> BookmarkPlace {
    BookmarkPlace {
        section: 0,
        para: 0,
        cell_path: path.to_vec(),
        header_footer: None,
    }
}

fn paragraph<'a>(doc: &'a HwpDocument, path: Path) -> &'a Paragraph {
    let p = &doc.document().sections[0].paragraphs[0];
    match path {
        [] => p,
        [(control, cell, para)] => match &p.controls[*control] {
            Control::Table(table) => &table.cells[*cell].paragraphs[*para],
            _ => panic!("표가 아니다"),
        },
        _ => panic!("깊은 경로"),
    }
}

fn blank() -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc
}

/// 본문이나 표 칸에 만든 "ab[CD]ef"와 그 문단의 경로.
fn sample_in(kind: Kind, cell: bool) -> (HwpDocument, Vec<(usize, usize, usize)>) {
    let mut doc = blank();
    let mut path = Vec::new();
    if cell {
        doc.create_table_native(0, 0, 0, 1, 1).unwrap();
        let controls = &doc.document().sections[0].paragraphs[0].controls;
        let table = |c: &Control| matches!(c, Control::Table(_));
        path.push((controls.iter().position(table).unwrap(), 0, 0));
    }
    fill(&mut doc, kind, &path);
    (doc, path)
}

fn type_text(doc: &mut HwpDocument, path: Path, at: usize, text: &str) {
    if path.is_empty() {
        doc.insert_text_native(0, 0, at, text).unwrap();
    } else {
        doc.insert_text_in_cell_by_path(0, 0, path, at, text)
            .unwrap();
    }
}

fn sample(kind: Kind) -> HwpDocument {
    sample_in(kind, false).0
}

fn fill(doc: &mut HwpDocument, kind: Kind, path: Path) {
    match kind {
        Kind::ClickHere => {
            type_text(doc, path, 0, "abef");
            if path.is_empty() {
                doc.insert_click_here_field_at(0, 0, 2, "guide", "", "name", true)
                    .unwrap();
            } else {
                doc.insert_click_here_field_at_by_path(0, 0, path, 2, "guide", "", "name", true)
                    .unwrap();
            }
            let control = paragraph(doc, path).field_ranges[0].control_idx;
            activate(doc, path, control);
            type_text(doc, path, 2, "CD");
            doc.clear_active_field();
        }
        Kind::Link => {
            type_text(doc, path, 0, "abCDef");
            link(doc, path);
        }
        Kind::Bookmark => {
            type_text(doc, path, 0, "abCDef");
            doc.add_block_bookmark_native(&place(path), 2, 0, 4, "bm")
                .unwrap();
        }
        Kind::Memo => {
            type_text(doc, path, 0, "abCDef");
            if path.is_empty() {
                doc.insert_memo_at(0, 0, 2, 4, "Me", "memo").unwrap();
            } else {
                DocumentCore::insert_memo_by_path(doc, 0, 0, path, 2, 4, "Me", "memo").unwrap();
            }
        }
    }
    assert_eq!(show(paragraph(doc, path)), "ab[CD]ef", "{kind:?}");
}

const LINK_LOOK: &str =
    r##"{"textColor":"#0000ff","underlineType":"Bottom","underlineColor":"#0000ff"}"##;

/// 글자 2..4에 링크를 걸고 앱처럼 링크 글자 모양을 입힌다.
fn link(doc: &mut HwpDocument, path: Path) {
    doc.insert_hyperlink_native(&target(path), 2, 4, "https://example.com")
        .unwrap();
    if path.is_empty() {
        doc.apply_char_format_native(0, 0, 2, 4, LINK_LOOK).unwrap();
    } else {
        doc.apply_char_format_in_cell_by_path(0, 0, path, 2, 4, LINK_LOOK)
            .unwrap();
    }
}

fn activate(doc: &mut HwpDocument, path: Path, control: usize) {
    DocumentCore::set_active_field_at(doc, &place(path), control).unwrap();
}

fn target(path: Path) -> HyperlinkTarget {
    HyperlinkTarget {
        section: 0,
        para: 0,
        cell_path: path.to_vec(),
    }
}

fn show(p: &Paragraph) -> String {
    let mut out = String::new();
    let chars: Vec<char> = p.text.chars().collect();
    for at in 0..=chars.len() {
        for r in &p.field_ranges {
            if r.end_char_idx == at && r.start_char_idx < at {
                out.push(']');
            }
        }
        for r in &p.field_ranges {
            if r.start_char_idx == at {
                out.push('[');
                if r.end_char_idx == at {
                    out.push(']');
                }
            }
        }
        out.extend(chars.get(at));
    }
    assert!(p.orphan_field_ends.is_empty(), "짝 잃은 끝 표지: {out}");
    out
}

/// 링크 안의 글만 첫 글자와 모양이 다르다. 새로 친 X는 보지 않는다.
fn wrong_colors(p: &Paragraph) -> Vec<char> {
    let plain = p.char_shape_id_at(0);
    let linked =
        |at: usize| (p.field_ranges.iter()).any(|r| r.start_char_idx <= at && at < r.end_char_idx);
    (p.text.chars().enumerate())
        .filter(|&(at, c)| c != 'X' && (p.char_shape_id_at(at) != plain) != linked(at))
        .map(|(_, c)| c)
        .collect()
}

fn reopened(doc: &HwpDocument) -> [(&'static str, HwpDocument); 3] {
    let hwp = doc.export_hwp_native().expect("HWP 저장");
    let hwpx = doc.export_hwpx_native().expect("HWPX 저장");
    // 상태가 같은 문서를 하나 더 얻으려고 HWPX를 다시 연 것을 HWP로 한 번 더 저장한다.
    let twice = HwpDocument::new(&hwpx)
        .unwrap()
        .export_hwp_native()
        .unwrap();
    [("hwp", hwp), ("hwpx", hwpx), ("hwpx-hwp", twice)]
        .map(|(kind, bytes)| (kind, HwpDocument::new(&bytes).expect("다시 열기")))
}

fn records(doc: &HwpDocument) -> u32 {
    change_records(&doc.document().doc_info).count() as u32
}

/// 남은 변경을 앞이나 뒤부터 하나씩 모두 처리한다.
fn decide_all(doc: &mut HwpDocument, accept: bool, forward: bool) -> Result<(), String> {
    while records(doc) > 0 {
        let id = if forward { 1 } else { records(doc) };
        let before = records(doc);
        doc.decide_text_change(id, accept)
            .map_err(|e| format!("{id}/{before}: {e}"))?;
        if records(doc) >= before {
            return Err(format!("{id}번 기록이 줄지 않는다"));
        }
    }
    Ok(())
}

/// `make`로 기록한 문서를 편집 중·HWP·HWPX에서 앞뒤 순서로 수락하고 거절한다.
fn decide_everywhere(
    name: &str,
    link: bool,
    make: &dyn Fn() -> HwpDocument,
    [shown, accepted, rejected]: [&str; 3],
    failures: &mut Vec<String>,
) {
    let mut check = |what: String, doc: &HwpDocument, want: &str| {
        let p = paragraph(doc, &[]);
        let got = show(p);
        if got != want {
            failures.push(format!("{name} {what}: {got}, 한글 {want}"));
        } else if link && !wrong_colors(p).is_empty() {
            failures.push(format!(
                "{name} {what}: {want}의 글자 모양 {:?}",
                wrong_colors(p)
            ));
        }
    };
    let live = make();
    check("기록 뒤".into(), &live, shown);
    for (kind, doc) in reopened(&live) {
        check(format!("{kind} 다시 열기"), &doc, shown);
    }
    let mut errors = Vec::new();
    for accept in [true, false] {
        let want = if accept { accepted } else { rejected };
        for forward in [false, true] {
            let mut targets = vec![("편집 중", make())];
            targets.extend(reopened(&live));
            for (kind, mut doc) in targets {
                let what = format!("{kind} accept={accept} forward={forward}");
                match decide_all(&mut doc, accept, forward) {
                    Ok(()) => {
                        check(what.clone(), &doc, want);
                        for (again, doc) in reopened(&doc) {
                            check(format!("{what} 뒤 {again}"), &doc, want);
                        }
                    }
                    Err(e) => errors.push(format!("{name} {what}: {e}")),
                }
            }
        }
    }
    failures.append(&mut errors);
}

/// 숨은 글에 한쪽 끝만 든 모양 변경은 지우기보다 먼저 거절하지 못한다. `a_format_half_in_a_deletion_waits_for_it`이 이름을
/// 붙인 제한이라 뺀다.
fn without_format_first(mut failures: Vec<String>) -> Vec<String> {
    failures.retain(|f| !f.contains("accept=false forward=true: 1/"));
    failures
}

fn assert_none(failures: Vec<String>) {
    assert!(
        failures.is_empty(),
        "{}건\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// 고른 글자 범위와 지운 뒤의 문단. 한컴 2024의 n-·f-·k-·m- 단계가 네 필드에서 같다.
const DELETIONS: &[(&str, (usize, usize), &str)] = &[
    ("b..C", (1, 3), "aDef"),
    ("D..e", (3, 5), "abCf"),
    ("CD", (2, 4), "ab[]ef"),
    ("C", (2, 3), "ab[D]ef"),
    ("D", (3, 4), "ab[C]ef"),
    ("b..D", (1, 4), "aef"),
    ("C..e", (2, 5), "abf"),
    ("b..e", (1, 5), "af"),
    ("ab", (0, 2), "[CD]ef"),
    ("ef", (4, 6), "ab[CD]"),
];

#[test]
fn a_deletion_across_one_mark_drops_the_field_and_keeps_the_rest() {
    let mut failures = Vec::new();
    for kind in KINDS {
        for cell in [false, true] {
            for &(name, (from, to), want) in DELETIONS {
                for way in ["글자", "범위", "논리 범위"] {
                    let (mut doc, path) = sample_in(kind, cell);
                    let path = &path[..];
                    match (way, path.is_empty()) {
                        ("글자", true) => doc.delete_text_native(0, 0, from, to - from),
                        ("글자", false) => {
                            doc.delete_text_in_cell_by_path(0, 0, path, from, to - from)
                        }
                        ("범위", true) => doc.delete_range_native(0, 0, from, 0, to, None),
                        ("범위", false) => {
                            doc.delete_range_in_cell_by_path(0, 0, path, 0, from, 0, to)
                        }
                        (_, true) => doc.delete_range_logical_native(0, 0, from, 0, to),
                        (_, false) => {
                            doc.delete_range_in_cell_logical_by_path(0, 0, path, 0, from, 0, to)
                        }
                    }
                    .unwrap();
                    let p = paragraph(&doc, path);
                    let got = show(p);
                    // 한컴은 표지 바깥에서 고르면(m-del-wrap) 메모도 지우고 안에서 고르면(m-del-exact) 빈 메모를 남긴다.
                    // 글자 자리만으로는 둘을 가릴 수 없어 표지 바깥으로 본다.
                    let want = match (kind, name) {
                        (Kind::Memo, "CD") => "abef",
                        _ => want,
                    };
                    if got != want {
                        failures.push(format!(
                            "{kind:?} {path:?} {name} {way}: {got}, 한글 {want}"
                        ));
                    } else if kind == Kind::Link && from > 0 && !wrong_colors(p).is_empty() {
                        failures.push(format!(
                            "{path:?} {name} {way}: 링크 모양이 남은 글 {:?}",
                            wrong_colors(p)
                        ));
                    }
                }
            }
        }
    }
    assert_none(failures);
}

/// 고른 글에 치면 링크 끝을 걸친 때만 링크가 사라지고, 링크 글을 모두 바꾸면 새 글이 링크에 든다.
/// 앱은 짧은 입력과 지우기를 문단 하나의 글을 바꾸는 길로 보낸다.
#[test]
fn replacing_across_a_link_end_drops_the_link() {
    let cases = [
        (1, 2, "a새Def", "aDef"),
        (3, 2, "abC새f", "abCf"),
        (1, 4, "a새f", "af"),
        (2, 1, "ab[새D]ef", "ab[D]ef"),
        (3, 1, "ab[C새]ef", "ab[C]ef"),
        (2, 2, "ab[새]ef", "ab[]ef"),
    ];
    let mut failures = Vec::new();
    for (at, count, typed, erased) in cases {
        for (text, want) in [("새", typed), ("", erased)] {
            for way in ["local", "flat", "path"] {
                let (mut doc, path) = sample_in(Kind::Link, way != "local");
                let done = match way {
                    "local" => doc.replace_body_text_local_native(0, 0, at, count, text),
                    "flat" if text.is_empty() => continue,
                    "flat" => doc.replace_text_in_cell_native_deferred_pagination(
                        0, 0, path[0].0, 0, 0, at, count, text,
                    ),
                    _ => {
                        let path = json!([{"controlIndex": path[0].0, "cellIndex": 0, "cellParaIndex": 0}]);
                        doc.replace_text_in_cell_by_path_js(
                            0,
                            0,
                            &path.to_string(),
                            at as u32,
                            count as u32,
                            text,
                        )
                        .map_err(|_| rhwp::error::HwpError::refusal("교체 실패"))
                    }
                };
                done.unwrap();
                let got = show(paragraph(&doc, &path));
                if got != want {
                    failures.push(format!("{way} {at}+{count} {text:?}: {got} != {want}"));
                }
            }
        }
    }
    assert_none(failures);
}

/// 모두 바꾸기도 링크 글 안에서 찾은 낱말의 새 글을 링크에 담는다. 링크 끝을 가로지르는 낱말은 찾지 않는다(한컴 2024
/// find-cross1, l-find-L·R·all).
#[test]
fn find_and_replace_inside_a_link_keeps_the_new_text_in_it() {
    let mut failures = Vec::new();
    for (query, want) in [
        ("CD", "ab[새]ef"),
        ("C", "ab[새D]ef"),
        ("D", "ab[C새]ef"),
        ("ef", "ab[CD]새"),
        ("bC", "ab[CD]ef"),
        ("De", "ab[CD]ef"),
        ("bCDe", "ab[CD]ef"),
    ] {
        for cell in [false, true] {
            let (mut doc, path) = sample_in(Kind::Link, cell);
            doc.replace_all_native(query, "새", true).unwrap();
            let got = show(paragraph(&doc, &path));
            if got != want {
                failures.push(format!("{query} cell={cell}: {got}, 한글 {want}"));
            }
        }
    }
    assert_none(failures);
}

#[test]
fn a_bookmark_over_two_paragraphs_goes_with_either_mark() {
    let sample = || {
        let mut doc = blank();
        type_text(&mut doc, &[], 0, "abCDef");
        doc.add_block_bookmark_native(&place(&[]), 2, 0, 4, "bm")
            .unwrap();
        doc.split_paragraph_native(0, 0, 3, None).unwrap();
        doc
    };
    let marks = |doc: &HwpDocument| {
        (doc.document().sections[0].paragraphs.iter())
            .map(|p| {
                p.orphan_field_ends.len()
                    + p.controls
                        .iter()
                        .filter(|c| matches!(c, Control::Field(_)))
                        .count()
            })
            .sum::<usize>()
    };
    let text = |doc: &HwpDocument| {
        (doc.document().sections[0].paragraphs.iter())
            .map(|p| p.text.clone())
            .collect::<Vec<_>>()
            .join("|")
    };
    assert_eq!((text(&sample()).as_str(), marks(&sample())), ("abC|Def", 2));
    for (range, want) in [
        ((0, 1, 0, 3), "a|Def"),
        ((1, 0, 1, 2), "abC|f"),
        ((0, 1, 1, 1), "aef"),
    ] {
        let mut doc = sample();
        doc.delete_range_native(0, range.0, range.1, range.2, range.3, None)
            .unwrap();
        assert_eq!((text(&doc).as_str(), marks(&doc)), (want, 0), "{range:?}");
    }
    // 두 표지가 모두 남으면 책갈피도 남는다.
    let mut doc = sample();
    doc.delete_text_native(0, 0, 2, 1).unwrap();
    assert_eq!((text(&doc).as_str(), marks(&doc)), ("ab|Def", 2));
}

/// 추적하며 링크 안에서 Enter를 치면 링크가 두 문단에 걸치고 문단 끝이 삽입으로 남는다(한컴 2024 l-enter-mid-t1:
/// `ab«C|D»ef`). 수락하면 그대로 두 문단이고, 거절하면 한 문단의 링크로 돌아온다.
#[test]
fn a_tracked_enter_in_a_link_splits_it_and_can_be_rejected() {
    let mut doc = sample(Kind::Link);
    doc.split_paragraph_native(0, 0, 3, None).unwrap();
    doc.record_paragraph_boundary(0, 0, &[], 3, None, "Me", DATE)
        .unwrap();
    assert_eq!(records(&doc), 1);
    // 문단마다 글, 여는 표지 수, 닫는 표지 수.
    let halves = |doc: &HwpDocument| {
        (doc.document().sections[0].paragraphs.iter())
            .map(|p| {
                let open = (p.controls.iter())
                    .filter(|c| matches!(c, Control::Field(_)))
                    .count();
                (p.text.clone(), open, p.orphan_field_ends.len())
            })
            .collect::<Vec<_>>()
    };
    let split = vec![("abC".to_string(), 1, 0), ("Def".to_string(), 0, 1)];
    assert_eq!(halves(&doc), split);
    for (kind, mut saved) in reopened(&doc) {
        assert_eq!(halves(&saved), split, "{kind}");
        decide_all(&mut saved, true, false).unwrap();
        assert_eq!(halves(&saved), split, "{kind} 수락");
    }
    for (kind, mut saved) in reopened(&doc) {
        decide_all(&mut saved, false, false).unwrap();
        assert_eq!(saved.document().sections[0].paragraphs.len(), 1, "{kind}");
        assert_eq!(show(paragraph(&saved, &[])), "ab[CD]ef", "{kind} 거절");
    }
    decide_all(&mut doc, false, false).unwrap();
    assert_eq!(show(paragraph(&doc, &[])), "ab[CD]ef");
}

#[test]
fn backspace_and_delete_beside_a_mark_remove_only_the_field() {
    let kind_name = |kind| match kind {
        Kind::Link => "hyperlink",
        Kind::ClickHere => "clickHere",
        Kind::Bookmark => "bookmark",
        Kind::Memo => unreachable!(),
    };
    for kind in KINDS.into_iter().filter(|&kind| kind != Kind::Memo) {
        for cell in [false, true] {
            let (doc, path) = sample_in(kind, cell);
            let path = &path[..];
            let control = paragraph(&doc, path).field_ranges[0].control_idx;
            // (글자 자리, 필드 안쪽인가, Delete인가, 만나는 표지가 시작인가)
            for (offset, inside, forward, begin) in [
                (4, false, false, Some(false)),
                (2, false, true, Some(true)),
                (2, true, false, Some(true)),
                (4, true, true, Some(false)),
                (4, true, false, None),
                (2, true, true, None),
                (2, false, false, None),
                (4, false, true, None),
                (3, true, false, None),
                (3, true, true, None),
            ] {
                let edge = doc
                    .field_edge_at_caret_native(
                        0,
                        0,
                        path,
                        offset,
                        false,
                        inside.then_some(control),
                        forward,
                    )
                    .unwrap();
                let found = edge
                    .as_ref()
                    .map(|edge| (edge.control_index, edge.kind, edge.begin));
                assert_eq!(
                    found,
                    begin.map(|begin| (control, kind_name(kind), begin)),
                    "{kind:?} {path:?} {offset} {inside} {forward}"
                );
            }
            let mut doc = doc;
            doc.remove_field_marks_native(0, 0, path, control, None)
                .unwrap();
            assert_eq!(show(paragraph(&doc, path)), "abCDef");
            assert_eq!(wrong_colors(paragraph(&doc, path)), [], "{kind:?}");
            // 글을 모두 지운 필드 안에서는 백스페이스와 Delete가 아무것도 하지 않는다.
            let mut doc = sample_in(kind, cell).0;
            if path.is_empty() {
                doc.delete_text_native(0, 0, 2, 2).unwrap();
            } else {
                doc.delete_text_in_cell_by_path(0, 0, path, 2, 2).unwrap();
            }
            let control = paragraph(&doc, path).field_ranges[0].control_idx;
            for forward in [false, true] {
                let edge =
                    doc.field_edge_at_caret_native(0, 0, path, 2, false, Some(control), forward);
                assert_eq!(edge.unwrap(), None, "{kind:?} 빈 필드");
            }
        }
    }
}

fn tracked(doc: &mut HwpDocument, (from, to): (usize, usize), text: &str) {
    doc.record_text_edit_at(0, 0, &[], from, to, text, "Me", DATE, true, [None; 2])
        .unwrap_or_else(|e| panic!("{from}..{to} {text:?}: {e}"));
}

#[test]
fn typing_in_a_link_records_only_the_letter() {
    let mut failures = Vec::new();
    // 한컴 t-in·t-b1·t-b0·t-e0·t-e1: 친 글은 캐럿이 선 쪽에 놓이고 링크는 그대로다.
    for (name, at, inside, want) in [
        ("가운데", 3, true, "ab[CXD]ef"),
        ("안쪽 시작", 2, true, "ab[XCD]ef"),
        ("바깥 시작", 2, false, "abX[CD]ef"),
        ("안쪽 끝", 4, true, "ab[CDX]ef"),
        ("바깥 끝", 4, false, "ab[CD]Xef"),
    ] {
        let make = || {
            let mut doc = sample(Kind::Link);
            if inside {
                let control = paragraph(&doc, &[]).field_ranges[0].control_idx;
                activate(&mut doc, &[], control);
            }
            tracked(&mut doc, (at, at), "X");
            assert_eq!(records(&doc), 1, "{name}");
            doc
        };
        decide_everywhere(name, true, &make, [want, want, "ab[CD]ef"], &mut failures);
    }
    assert_none(failures);
}

#[test]
fn a_tracked_deletion_across_one_mark_hides_both_marks() {
    let mut failures = Vec::new();
    for kind in KINDS {
        for &(name, range, want) in DELETIONS {
            if range.0 == 0 {
                continue;
            }
            let make = || {
                let mut doc = sample(kind);
                tracked(&mut doc, range, "");
                doc
            };
            // 한글은 b..C를 거절할 때 두 번 처리해야 원문이 돌아온다. 여기서는 한 번에 모두 돌아온다.
            decide_everywhere(
                &format!("{kind:?} {name}"),
                kind == Kind::Link,
                &make,
                [want, want, "ab[CD]ef"],
                &mut failures,
            );
        }
    }
    assert_none(failures);
}

/// 링크를 걸고 앱처럼 글자 모양 변경까지 적는다.
fn add_tracked_link(doc: &mut HwpDocument) {
    let before = paragraph(doc, &[]).char_shape_id_at(2).unwrap();
    link(doc, &[]);
    let control = paragraph(doc, &[]).field_ranges[0].control_idx;
    doc.record_new_field_native(0, 0, &[], control, "Me", DATE)
        .unwrap();
    record_look(doc, before);
}

/// 글자 2..4의 모양이 `before`에서 바뀌었다고 적는다.
fn record_look(doc: &mut HwpDocument, before: u32) {
    let after = paragraph(doc, &[]).char_shape_id_at(2).unwrap();
    let row = json!([{
        "kind": "CharShape", "sectionIndex": 0, "paragraphIndex": 0, "cellPath": [],
        "charOffset": 2, "endCharOffset": 4,
        "previousShapeId": before, "currentShapeId": after,
    }]);
    doc.record_format_changes_json(&row.to_string(), "Me", DATE)
        .unwrap();
}

fn plain() -> HwpDocument {
    let mut doc = blank();
    type_text(&mut doc, &[], 0, "abCDef");
    doc
}

#[test]
fn adding_and_removing_a_link_are_recorded() {
    let mut failures = Vec::new();
    // 한컴 t-mk: 두 표지의 삽입 한 기록과 글자 모양 변경 한 기록
    let add = || {
        let mut doc = plain();
        add_tracked_link(&mut doc);
        assert_eq!(records(&doc), 2);
        doc
    };
    decide_everywhere(
        "걸기",
        true,
        &add,
        ["ab[CD]ef", "ab[CD]ef", "abCDef"],
        &mut failures,
    );
    // 한컴 t-unlink: 두 표지의 삭제 한 기록과 글자 모양 변경 한 기록
    for kind in KINDS {
        let remove = || {
            let mut doc = sample(kind);
            let control = paragraph(&doc, &[]).field_ranges[0].control_idx;
            doc.remove_field_marks_native(0, 0, &[], control, Some(("Me", DATE)))
                .unwrap();
            assert_eq!(records(&doc), 1 + u32::from(kind == Kind::Link));
            doc
        };
        let name = format!("{kind:?} 걷기");
        decide_everywhere(
            &name,
            kind == Kind::Link,
            &remove,
            ["abCDef", "abCDef", "ab[CD]ef"],
            &mut failures,
        );
    }
    // 필드를 걷고 그 글까지 지우면 한글에서 두 표지까지 고른 삭제와 같다. 한글은 HWPX로 다시 열면 이 기록을 잃는다.
    let both = || {
        let mut doc = sample(Kind::Link);
        let control = paragraph(&doc, &[]).field_ranges[0].control_idx;
        doc.remove_field_marks_native(0, 0, &[], control, Some(("Me", DATE)))
            .unwrap();
        tracked(&mut doc, (2, 4), "");
        doc
    };
    decide_everywhere(
        "표지까지 지움",
        true,
        &both,
        ["abef", "abef", "ab[CD]ef"],
        &mut failures,
    );
    assert_none(without_format_first(failures));
}

#[test]
fn undoing_my_own_link_leaves_no_record() {
    let mut doc = plain();
    add_tracked_link(&mut doc);
    let control = paragraph(&doc, &[]).field_ranges[0].control_idx;
    doc.remove_field_marks_native(0, 0, &[], control, Some(("Me", DATE)))
        .unwrap();
    assert_eq!(
        (show(paragraph(&doc, &[])).as_str(), records(&doc)),
        ("abCDef", 0)
    );
    assert_eq!(wrong_colors(paragraph(&doc, &[])), []);

    let mut failures = Vec::new();
    let crossed = || {
        let mut doc = plain();
        add_tracked_link(&mut doc);
        tracked(&mut doc, (1, 3), "");
        doc
    };
    decide_everywhere(
        "내 링크에 걸친 지우기",
        true,
        &crossed,
        ["aDef", "aDef", "abCDef"],
        &mut failures,
    );
    assert_none(without_format_first(failures));
}

/// 모양을 바꾼 글의 일부를 지우면 지우기를 먼저 거절해야 모양을 거절할 수 있다. 링크가 없는 글도 그렇다.
#[test]
fn a_format_half_in_a_deletion_waits_for_it() {
    let mut doc = plain();
    let before = paragraph(&doc, &[]).char_shape_id_at(2).unwrap();
    doc.apply_char_format_native(0, 0, 2, 4, LINK_LOOK).unwrap();
    record_look(&mut doc, before);
    tracked(&mut doc, (1, 3), "");
    assert_eq!(records(&doc), 2);
    assert!(doc.decide_text_change(1, false).is_err());
    assert_eq!(
        (show(paragraph(&doc, &[])).as_str(), records(&doc)),
        ("aDef", 2)
    );
    decide_all(&mut doc, false, false).unwrap();
    assert_eq!(show(paragraph(&doc, &[])), "abCDef");
    assert_eq!(wrong_colors(paragraph(&doc, &[])), []);
}

/// 메모의 두 표지만 걷으면 글이 남는다(한컴 2024 m-bs-end·m-del-start).
#[test]
fn removing_the_marks_of_a_memo_keeps_its_text() {
    let mut failures = Vec::new();
    let removed = |record| {
        let mut doc = sample(Kind::Memo);
        let control = paragraph(&doc, &[]).field_ranges[0].control_idx;
        doc.remove_field_marks_native(0, 0, &[], control, record)
            .unwrap();
        doc
    };
    assert_eq!(show(paragraph(&removed(None), &[])), "abCDef");
    decide_everywhere(
        "메모",
        false,
        &|| removed(Some(("Me", DATE))),
        ["abCDef", "abCDef", "ab[CD]ef"],
        &mut failures,
    );
    assert_none(failures);
}

/// 이미 지워 숨은 글을 걸쳐 지우면 남은 글만 새로 지우고, 먼저 지운 글은 제 기록에 남는다.
#[test]
fn deleting_around_hidden_text_keeps_its_own_record() {
    let mut failures = Vec::new();
    let make = || {
        let mut doc = sample(Kind::Link);
        tracked(&mut doc, (1, 3), "");
        tracked(&mut doc, (0, 2), "");
        doc
    };
    decide_everywhere("aD", false, &make, ["ef", "ef", "ab[CD]ef"], &mut failures);
    assert_none(without_format_first(failures));
}

/// 모양이 남는 일. 한글의 결과는 재지 않았다.
#[test]
fn what_an_edit_over_hidden_text_still_leaves() {
    // 링크의 남는 글 사이에 숨은 글이 있으면 글자 모양 변경을 적지 못해 링크 모양이 남는다. 링크와 글은 바르게 된다.
    let mut doc = plain();
    doc.insert_hyperlink_native(&target(&[]), 1, 5, "https://example.com")
        .unwrap();
    doc.apply_char_format_native(0, 0, 1, 5, LINK_LOOK).unwrap();
    tracked(&mut doc, (3, 4), "");
    tracked(&mut doc, (0, 2), "");
    let p = paragraph(&doc, &[]);
    assert_eq!(show(p), "Cef");
    assert_ne!(p.char_shape_id_at(0), p.char_shape_id_at(2));
    decide_all(&mut doc, false, false).unwrap();
    assert_eq!(show(paragraph(&doc, &[])), "a[bCDe]f");
}
