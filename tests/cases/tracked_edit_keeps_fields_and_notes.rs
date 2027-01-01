//! 변경 내용 추적 중 각주·누름틀·책갈피·메모·다른 검토자의 변경이 닿은 글을 고친다.
//!
//! 한컴 2020이 저장한 변경 추적 문서(`samples/issue5169_viewtext_changetracking.hwp`)는 삭제한 글의
//! 원문 조각에 그림·표와 다른 검토자의 삽입 표지를 그대로 담는다(삭제 17번이 삽입 2·3번을 감쌈).
//! 같은 꼴로 기록하고, 거절하면 원문이 되살아나며 HWP·HWPX로 저장해 다시 열어도 같아야 한다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::hyperlink::HyperlinkTarget;
use rhwp::document_core::queries::BookmarkPlace;
use rhwp::model::control::Control;
use rhwp::model::track_change::change_records;
use rhwp::wasm_api::HwpDocument;
use serde_json::{json, Value};

const DATE: &str = "2026-12-23T00:00:00Z";

/// 문단 0 각주, 1 빈 누름틀, 2 블록 책갈피(cde), 3 메모(cde), 4 다른 검토자가 넣은 "ZZ", 5 하이퍼링크(def).
fn sample() -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let lines = [
        "ONE abcdefgh",
        "TWO abcdefgh",
        "THREE abcdefgh",
        "FOUR abcdefgh",
        "FIVE abcdefgh",
        "SIX abcdefgh",
    ];
    for (i, line) in lines.iter().enumerate() {
        doc.insert_text_native(0, i, 0, line).unwrap();
        if i + 1 < lines.len() {
            doc.split_paragraph_native(0, i, line.chars().count(), None)
                .unwrap();
        }
    }
    doc.insert_footnote_native(0, 0, 8).unwrap();
    doc.insert_click_here_field_at(0, 1, 8, "guide", "", "name", true)
        .unwrap();
    let place = BookmarkPlace {
        section: 0,
        para: 2,
        cell_path: vec![],
        header_footer: None,
    };
    doc.add_block_bookmark_native(&place, 8, 2, 11, "bm")
        .unwrap();
    doc.insert_memo_json_native(0, 3, 7, 10, r#"{"author":"Other","text":"memo"}"#)
        .unwrap();
    doc.propose_text_change(0, 4, &[], 9, 9, "ZZ", "Other", DATE)
        .unwrap();
    doc.insert_hyperlink_native(&HyperlinkTarget::body(0, 5), 7, 10, "https://example.com")
        .unwrap();
    doc
}

/// 문단의 글, 개체 수, 필드 범위.
fn shape(doc: &HwpDocument, para: usize) -> (String, usize, Vec<(usize, usize)>) {
    let p = &doc.document().sections[0].paragraphs[para];
    (
        p.text.clone(),
        p.controls.len(),
        p.field_ranges
            .iter()
            .map(|f| (f.start_char_idx, f.end_char_idx))
            .collect(),
    )
}

fn records(doc: &HwpDocument) -> u32 {
    change_records(&doc.document().doc_info).count() as u32
}

fn reopened(doc: &HwpDocument) -> [(&'static str, HwpDocument); 2] {
    [
        ("hwp", doc.export_hwp_native().expect("HWP 저장")),
        ("hwpx", doc.export_hwpx_native().expect("HWPX 저장")),
    ]
    .map(|(kind, bytes)| (kind, HwpDocument::new(&bytes).expect("다시 열기")))
}

/// 문단의 모든 글자·개체 사이 자리를 맡긴다.
fn capture(doc: &mut HwpDocument, para: usize) -> (u32, usize) {
    let p = &doc.document().sections[0].paragraphs[para];
    let notes = p.controls.iter();
    let notes = notes.filter(|c| matches!(c, Control::Footnote(_))).count();
    let last = p.text.chars().count() + notes;
    let at: Vec<Value> = (0..=last)
        .map(|offset| json!({"section": 0, "para": para, "offset": offset}))
        .collect();
    let id = doc.capture_positions_native(&Value::from(at).to_string());
    (id.unwrap(), last)
}

struct Case {
    name: &'static str,
    para: usize,
    range: (usize, usize),
    text: &'static str,
    sides: [Option<bool>; 2],
    /// 기록한 뒤 보이는 글과 개체 수
    shown: (&'static str, usize),
}

const CASES: &[Case] = &[
    // 각주: 글자 사이에 든 각주는 지운 글과 함께 원문 조각으로 간다.
    Case {
        name: "각주를 걸쳐 지움",
        para: 0,
        range: (6, 10),
        text: "",
        sides: [None; 2],
        shown: ("ONE abgh", 2),
    },
    Case {
        name: "각주를 걸쳐 바꿈",
        para: 0,
        range: (6, 10),
        text: "XY",
        sides: [None; 2],
        shown: ("ONE abXYgh", 2),
    },
    // 각주 번호 바로 앞까지 지우면 각주는 남는다.
    Case {
        name: "각주 앞 글",
        para: 0,
        range: (5, 8),
        text: "",
        sides: [None; 2],
        shown: ("ONE aefgh", 3),
    },
    Case {
        name: "각주 뒤 글",
        para: 0,
        range: (8, 10),
        text: "",
        sides: [None; 2],
        shown: ("ONE abcdgh", 3),
    },
    // 캐럿이 각주 번호 바깥쪽에 있으면 각주도 범위에 든다.
    Case {
        name: "각주까지 지움",
        para: 0,
        range: (6, 8),
        text: "",
        sides: [None, Some(true)],
        shown: ("ONE abefgh", 2),
    },
    Case {
        name: "각주부터 지움",
        para: 0,
        range: (8, 10),
        text: "",
        sides: [Some(false), None],
        shown: ("ONE abcdgh", 2),
    },
    Case {
        name: "각주만 지움",
        para: 0,
        range: (8, 8),
        text: "",
        sides: [Some(false), Some(true)],
        shown: ("ONE abcdefgh", 2),
    },
    Case {
        name: "각주 앞에 넣음",
        para: 0,
        range: (8, 8),
        text: "XY",
        sides: [Some(false); 2],
        shown: ("ONE abcdXYefgh", 3),
    },
    Case {
        name: "각주 뒤에 넣음",
        para: 0,
        range: (8, 8),
        text: "XY",
        sides: [Some(true); 2],
        shown: ("ONE abcdXYefgh", 3),
    },
    // 누름틀
    Case {
        name: "빈 누름틀에 넣음",
        para: 1,
        range: (8, 8),
        text: "XY",
        sides: [None; 2],
        shown: ("TWO abcdXYefgh", 1),
    },
    Case {
        name: "누름틀을 걸쳐 지움",
        para: 1,
        range: (6, 10),
        text: "",
        sides: [None; 2],
        shown: ("TWO abgh", 0),
    },
    Case {
        name: "누름틀 앞 글",
        para: 1,
        range: (6, 8),
        text: "",
        sides: [None; 2],
        shown: ("TWO abefgh", 1),
    },
    Case {
        name: "누름틀 뒤 글",
        para: 1,
        range: (8, 10),
        text: "",
        sides: [None; 2],
        shown: ("TWO abcdgh", 1),
    },
    // 블록 책갈피
    Case {
        name: "책갈피 안 글",
        para: 2,
        range: (9, 10),
        text: "",
        sides: [None; 2],
        shown: ("THREE abcefgh", 1),
    },
    Case {
        name: "책갈피 안 글 바꿈",
        para: 2,
        range: (9, 10),
        text: "XY",
        sides: [None; 2],
        shown: ("THREE abcXYefgh", 1),
    },
    Case {
        name: "책갈피 글 전체",
        para: 2,
        range: (8, 11),
        text: "",
        sides: [None; 2],
        shown: ("THREE abfgh", 1),
    },
    Case {
        name: "책갈피 글 앞쪽",
        para: 2,
        range: (8, 10),
        text: "",
        sides: [None; 2],
        shown: ("THREE abefgh", 1),
    },
    Case {
        name: "책갈피 글 뒤쪽",
        para: 2,
        range: (9, 11),
        text: "",
        sides: [None; 2],
        shown: ("THREE abcfgh", 1),
    },
    Case {
        name: "책갈피 글 뒤쪽 바꿈",
        para: 2,
        range: (9, 11),
        text: "XY",
        sides: [None; 2],
        shown: ("THREE abcXYfgh", 1),
    },
    Case {
        name: "책갈피를 통째로 걸침",
        para: 2,
        range: (7, 12),
        text: "",
        sides: [None; 2],
        shown: ("THREE agh", 0),
    },
    // 메모
    Case {
        name: "메모 안 글",
        para: 3,
        range: (8, 9),
        text: "",
        sides: [None; 2],
        shown: ("FOUR abcefgh", 1),
    },
    Case {
        name: "메모 안에 넣음",
        para: 3,
        range: (8, 8),
        text: "XY",
        sides: [None; 2],
        shown: ("FOUR abcXYdefgh", 1),
    },
    Case {
        name: "메모 글 전체",
        para: 3,
        range: (7, 10),
        text: "",
        sides: [None; 2],
        shown: ("FOUR abfgh", 1),
    },
    Case {
        name: "메모 글 전체 바꿈",
        para: 3,
        range: (7, 10),
        text: "XY",
        sides: [None; 2],
        shown: ("FOUR abXYfgh", 1),
    },
    Case {
        name: "메모 글 뒤쪽",
        para: 3,
        range: (8, 10),
        text: "",
        sides: [None; 2],
        shown: ("FOUR abcfgh", 1),
    },
    Case {
        name: "메모를 통째로 걸침",
        para: 3,
        range: (6, 11),
        text: "",
        sides: [None; 2],
        shown: ("FOUR agh", 0),
    },
    // 하이퍼링크
    Case {
        name: "링크를 통째로 걸침",
        para: 5,
        range: (6, 11),
        text: "",
        sides: [None; 2],
        shown: ("SIX abh", 0),
    },
    Case {
        name: "링크 앞에 넣음",
        para: 5,
        range: (6, 6),
        text: "Q",
        sides: [None; 2],
        shown: ("SIX abQcdefgh", 1),
    },
    // 다른 검토자가 넣은 글
    Case {
        name: "남의 삽입을 걸쳐 지움",
        para: 4,
        range: (8, 12),
        text: "",
        sides: [None; 2],
        shown: ("FIVE abcfgh", 0),
    },
    Case {
        name: "남의 삽입 안 글",
        para: 4,
        range: (9, 10),
        text: "",
        sides: [None; 2],
        shown: ("FIVE abcdZefgh", 0),
    },
    Case {
        name: "남의 삽입 전체",
        para: 4,
        range: (9, 11),
        text: "",
        sides: [None; 2],
        shown: ("FIVE abcdefgh", 0),
    },
    Case {
        name: "남의 삽입 앞쪽을 걸침",
        para: 4,
        range: (8, 10),
        text: "",
        sides: [None; 2],
        shown: ("FIVE abcZefgh", 0),
    },
    Case {
        name: "남의 삽입 뒤쪽을 걸침",
        para: 4,
        range: (10, 12),
        text: "Q",
        sides: [None; 2],
        shown: ("FIVE abcdZQfgh", 0),
    },
    Case {
        name: "남의 삽입 안에 넣음",
        para: 4,
        range: (10, 10),
        text: "Q",
        sides: [None; 2],
        shown: ("FIVE abcdZQZefgh", 0),
    },
    // 링크 안의 글을 지워도 링크는 남은 글에, 거절하면 되살린 글까지 이어진다.
    Case {
        name: "링크 가운데 글",
        para: 5,
        range: (8, 9),
        text: "",
        sides: [None; 2],
        shown: ("SIX abcdfgh", 1),
    },
    Case {
        name: "링크 끝쪽 글",
        para: 5,
        range: (8, 10),
        text: "",
        sides: [None; 2],
        shown: ("SIX abcdgh", 1),
    },
    Case {
        name: "링크 글 모두",
        para: 5,
        range: (7, 10),
        text: "",
        sides: [None; 2],
        shown: ("SIX abcgh", 1),
    },
];

#[test]
fn tracked_edits_touching_notes_fields_and_other_reviewers_are_recorded_and_undone() {
    let base = sample();
    let mut failures = Vec::new();
    for case in CASES {
        for typing in [false, true] {
            let name = format!("{} (입력 중 {typing})", case.name);
            let mut doc = HwpDocument::new(&base.export_hwp_native().unwrap()).unwrap();
            let original = shape(&doc, case.para);
            let first = records(&doc) + 1;
            let (kept, end) = capture(&mut doc, case.para);
            if let Err(error) = doc.record_text_edit_at(
                0,
                case.para,
                &[],
                case.range.0,
                case.range.1,
                case.text,
                "Me",
                DATE,
                typing,
                case.sides,
            ) {
                failures.push(format!("{name}: 기록 거절 {error}"));
                continue;
            }
            if let Err(error) = doc.check_position_marks_native() {
                failures.push(format!("{name}: 기록 뒤 자리 표지 {error}"));
            }
            let shown = shape(&doc, case.para);
            if (shown.0.as_str(), shown.1) != case.shown {
                failures.push(format!("{name}: 기록 뒤 {shown:?}, 기대 {:?}", case.shown));
                continue;
            }
            let last = records(&doc);
            // 저장해 다시 연 문서와 편집 중 문서 모두 거절하면 원문으로 돌아간다.
            let mut targets = vec![(
                "편집 중",
                HwpDocument::new(&doc.export_hwp_native().unwrap()).unwrap(),
            )];
            targets[0].1 = doc;
            let saved = reopened(&targets[0].1);
            targets.extend(saved);
            for (kind, mut doc) in targets {
                let now = shape(&doc, case.para);
                if now != shown {
                    failures.push(format!("{name} {kind}: 다시 연 글 {now:?}, 기대 {shown:?}"));
                    continue;
                }
                let undone = (first..=last)
                    .rev()
                    .try_for_each(|id| doc.decide_text_change(id, false));
                if let Err(error) = undone {
                    failures.push(format!("{name} {kind}: 거절 실패 {error}"));
                    continue;
                }
                let back = shape(&doc, case.para);
                if back != original {
                    failures.push(format!(
                        "{name} {kind}: 거절 뒤 {back:?}, 원문 {original:?}"
                    ));
                }
                if kind != "편집 중" {
                    continue;
                }
                if let Err(error) = doc.check_position_marks_native() {
                    failures.push(format!("{name}: 거절 뒤 자리 표지 {error}"));
                }
                // 지우기나 넣기를 거절하면 맡긴 자리가 모두 원래 글자·각주 사이로 돌아온다.
                // 바꾼 글은 보이는 새 글이 표지를 지녔으므로 원문의 표지는 새것이다.
                let places = doc.resolve_positions_native(kept).unwrap();
                let places: Value = serde_json::from_str(&places).unwrap();
                let places: Vec<_> = (places.as_array().unwrap().iter())
                    .map(|at| (at["para"].as_u64(), at["offset"].as_u64(), &at["state"]))
                    .collect();
                let state = json!("kept");
                let same: Vec<_> = (0..=end as u64)
                    .map(|offset| (Some(case.para as u64), Some(offset), &state))
                    .collect();
                let replaced = case.range.0 < case.range.1 && !case.text.is_empty();
                if !replaced && places != same {
                    failures.push(format!("{name}: 거절 뒤 맡긴 자리 {places:?}"));
                }
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{}건\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn accepting_a_deletion_that_holds_a_footnote_drops_the_note() {
    let mut doc = sample();
    let first = records(&doc) + 1;
    doc.propose_text_change(0, 0, &[], 6, 10, "", "Me", DATE)
        .expect("각주를 걸친 삭제");
    for id in (first..=records(&doc)).rev() {
        doc.decide_text_change(id, true).expect("수락");
    }
    let p = &doc.document().sections[0].paragraphs[0];
    assert_eq!(p.text, "ONE abgh");
    assert!(!p.controls.iter().any(|c| matches!(c, Control::Footnote(_))));
    for (kind, doc) in reopened(&doc) {
        assert_eq!(shape(&doc, 0).0, "ONE abgh", "{kind}");
    }
}

#[test]
fn deleting_my_typed_text_with_the_footnote_before_it_hides_the_note() {
    // "ONE abcd[각주]efgh"의 각주 바로 뒤에 친 내 글 "x"를 각주와 그 앞 글자 "d"까지 골라 지운다.
    // 내 글의 경계에서 범위를 나누면서 경계 앞 각주를 어느 조각에도 넣지 않아 각주가 남았다.
    let notes = |doc: &HwpDocument| {
        doc.document().sections[0].paragraphs[0]
            .controls
            .iter()
            .filter(|c| matches!(c, Control::Footnote(_)))
            .count()
    };
    let mut doc = sample();
    let first = records(&doc) + 1;
    doc.record_text_edit_at(0, 0, &[], 8, 8, "x", "Me", DATE, true, [Some(true); 2])
        .expect("각주 뒤 입력");
    assert_eq!(shape(&doc, 0).0, "ONE abcdxefgh");
    // 각주에 닿아 있어도 내 글만 지우면 삽입 기록을 거둔다.
    let mut typed = HwpDocument::new(&doc.export_hwp_native().unwrap()).unwrap();
    typed
        .record_text_edit_at(0, 0, &[], 8, 9, "", "Me", DATE, true, [None; 2])
        .expect("내 글 지우기");
    assert_eq!(
        (shape(&typed, 0).0.as_str(), notes(&typed), records(&typed)),
        ("ONE abcdefgh", 1, first - 1)
    );
    // 앱은 범위 양 끝 캐럿이 개체 앞인지 뒤인지 함께 넘긴다.
    for sides in [[None; 2], [Some(false); 2]] {
        let mut doc = HwpDocument::new(&doc.export_hwp_native().unwrap()).unwrap();
        doc.record_text_edit_at(0, 0, &[], 7, 9, "", "Me", DATE, true, sides)
            .expect("내 글과 각주를 걸친 삭제");
        // 내 삽입 기록은 사라지고 원문 "d"와 각주의 삭제 하나만 남는다.
        assert_eq!(
            (shape(&doc, 0).0.as_str(), notes(&doc), records(&doc)),
            ("ONE abcefgh", 0, first),
            "{sides:?}"
        );
    }
    doc.record_text_edit_at(0, 0, &[], 7, 9, "", "Me", DATE, true, [None; 2])
        .expect("내 글과 각주를 걸친 삭제");
    assert_eq!(shape(&doc, 0).0, "ONE abcefgh");
    assert_eq!(notes(&doc), 0, "지운 각주가 보이는 글에 남았다");
    for (kind, doc) in reopened(&doc) {
        assert_eq!(
            (shape(&doc, 0).0.as_str(), notes(&doc)),
            ("ONE abcefgh", 0),
            "{kind}"
        );
    }
    for id in (first..=records(&doc)).rev() {
        doc.decide_text_change(id, false).expect("거절");
    }
    assert_eq!(
        (shape(&doc, 0).0.as_str(), notes(&doc)),
        ("ONE abcdefgh", 1)
    );
}

#[test]
fn a_range_that_takes_only_one_end_of_a_field_is_refused() {
    // 책갈피·메모의 끝만 지우면 남은 글과 원문 조각 어느 쪽도 그 필드를 닫지 못한다.
    // 링크 안에 넣은 글은 거절할 때 링크에서 떼어 낼 수 없으므로 기록하지 않는다.
    for (para, range, text) in [
        (2, (10, 12), ""),
        (2, (7, 9), ""),
        (3, (9, 11), ""),
        (3, (6, 8), ""),
        (5, (6, 8), ""),
        (5, (8, 8), "Q"),
        (5, (8, 9), "Q"),
    ] {
        let mut doc = sample();
        let before = shape(&doc, para);
        let records = records(&doc);
        assert!(
            doc.propose_text_change(0, para, &[], range.0, range.1, text, "Me", DATE)
                .is_err(),
            "{para} {range:?} {text:?}"
        );
        assert_eq!(shape(&doc, para), before);
        assert_eq!(self::records(&doc), records);
    }
}
