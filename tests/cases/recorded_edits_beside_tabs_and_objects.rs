//! 관계형. 변경 내용 기록 중 탭을 치고 붙여 넣는 글 편집과, 각주·표·누름틀이 든 문단의 글자 모양 변경 기록.
//!
//! 탭은 HWP5 글자 자리 8유닛을 차지한다. 삽입 표지를 글자 하나로 세면 표지가 탭 안에서 끝나므로 종전에는
//! 탭이 든 글을 모두 거절했다. 글자 모양 변경은 글자 자리와 개체를 옮기지 않으므로 범위 안팎의 개체와
//! 닫힌 필드는 그대로 두고 기록한다. 기록은 HWP·HWPX로 저장해 다시 열어 적용·거절해도 원래 글과 개체 자리로 돌아온다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::track_change;

const DATE: &str = "2026-12-22T00:00:00Z";
const AUTHOR: &str = "검토자";

fn blank(text: &str) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, text).unwrap();
    core
}

fn saved(core: &DocumentCore) -> [(&'static str, DocumentCore); 2] {
    [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ]
    .map(|(name, bytes)| (name, DocumentCore::from_bytes(&bytes).unwrap()))
}

fn changes(core: &DocumentCore) -> usize {
    track_change::change_records(&core.document().doc_info).count()
}

/// 본문이면 첫 문단, 아니면 첫 표의 첫 칸 문단.
fn target(core: &DocumentCore, cell: bool) -> &Paragraph {
    let paragraphs = &core.document().sections[0].paragraphs;
    if !cell {
        return &paragraphs[0];
    }
    paragraphs
        .iter()
        .flat_map(|p| &p.controls)
        .find_map(|c| match c {
            Control::Table(t) => Some(&t.cells[0].paragraphs[0]),
            _ => None,
        })
        .unwrap()
}

/// 본문이나 칸의 "가나"와 그 문단 주소.
fn typed(cell: bool) -> (DocumentCore, usize, Vec<(usize, usize, usize)>) {
    if !cell {
        return (blank("가나"), 0, vec![]);
    }
    let mut core = blank("");
    core.create_table_native(0, 0, 0, 1, 1).unwrap();
    let (para, control) = core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(p, para)| {
            para.controls
                .iter()
                .position(|c| matches!(c, Control::Table(_)))
                .map(|c| (p, c))
        })
        .unwrap();
    core.insert_text_in_cell_native(0, para, control, 0, 0, 0, "가나")
        .unwrap();
    (core, para, vec![(control, 0, 0)])
}

#[test]
fn recorded_tabs_survive_saving_and_both_decisions() {
    // (이어서 한 편집들, 편집 뒤 글)
    type Edits = &'static [(usize, usize, &'static str)];
    let cases: [(Edits, &str); 5] = [
        (&[(1, 1, "\t")], "가\t나"),
        // 자기가 넣은 글 안팎에 이어 친 탭과 글자.
        (
            &[(1, 1, "다"), (2, 2, "\t"), (3, 3, "라"), (2, 2, "마")],
            "가다마\t라나",
        ),
        // 붙여 넣은 표 형태의 글과 골라 바꾼 글.
        (&[(1, 1, "이름\t값\t")], "가이름\t값\t나"),
        (&[(0, 2, "이름\t값")], "이름\t값"),
        // 방금 넣은 탭을 지우고 다시 친다.
        (&[(1, 1, "\t\t다"), (1, 2, ""), (1, 1, "라")], "가라\t다나"),
    ];
    for cell in [false, true] {
        for (edits, expected) in cases {
            let case = format!("셀={cell} {edits:?}");
            let (mut core, para, path) = typed(cell);
            for &(from, to, text) in edits {
                core.record_text_edit(0, para, &path, from, to, text, AUTHOR, DATE, true)
                    .unwrap_or_else(|e| panic!("{case}: {e}"));
            }
            assert_eq!(target(&core, cell).text, expected, "{case}");
            let count = changes(&core);
            for (format, reopened) in saved(&core) {
                assert_eq!(target(&reopened, cell).text, expected, "{case} {format}");
                assert_eq!(changes(&reopened), count, "{case} {format}");
                for (accept, text) in [(true, expected), (false, "가나")] {
                    let mut decided = saved(&reopened)
                        .into_iter()
                        .find(|(name, _)| *name == format)
                        .unwrap()
                        .1;
                    for id in (1..=count).rev() {
                        decided
                            .decide_text_change(id as u32, accept)
                            .unwrap_or_else(|e| panic!("{case} {format} {accept}: {e}"));
                    }
                    assert_eq!(
                        target(&decided, cell).text,
                        text,
                        "{case} {format} {accept}"
                    );
                    assert_eq!(changes(&decided), 0);
                    let p = target(&decided, cell);
                    let end = p.text.chars().zip(&p.char_offsets).last().unwrap();
                    let width = if end.0 == '\t' { 8 } else { 1 };
                    assert_eq!(p.char_count, end.1 + width + 1, "{case} {format} {accept}");
                }
            }
        }
    }
}

/// 원래 글의 탭을 지운 기록도 되돌아온다.
#[test]
fn recorded_tab_deletion_can_be_rejected() {
    let mut core = blank("가\t나\t다");
    core.record_text_edit(0, 0, &[], 1, 3, "", AUTHOR, DATE, true)
        .unwrap();
    assert_eq!(target(&core, false).text, "가\t다");
    for (format, mut reopened) in saved(&core) {
        reopened.decide_text_change(1, false).unwrap();
        assert_eq!(target(&reopened, false).text, "가\t나\t다", "{format}");
    }
}

/// 줄바꿈 같은 다른 제어 문자는 여전히 받지 않는다.
#[test]
fn other_control_characters_are_still_refused() {
    let mut core = blank("가나");
    for text in ["\n", "다\r", "\u{1}"] {
        assert!(core
            .record_text_edit(0, 0, &[], 1, 1, text, AUTHOR, DATE, true)
            .is_err());
    }
    assert_eq!(target(&core, false).text, "가나");
    assert_eq!(changes(&core), 0);
}

/// 글자마다의 글자 모양과 (컨트롤 종류, 글자 자리), 필드 범위.
type Look = (Vec<u32>, Vec<(&'static str, usize)>, Vec<(usize, usize)>);

fn look(p: &Paragraph) -> Look {
    let shapes = (0..p.text.chars().count())
        .map(|i| p.char_shape_id_at(i).unwrap())
        .collect();
    let positions = p.control_text_positions();
    let controls = p
        .controls
        .iter()
        .zip(positions)
        .filter_map(|(c, at)| {
            let name = match c {
                Control::Footnote(_) => "각주",
                Control::Table(_) => "표",
                Control::Field(_) => "필드",
                _ => return None,
            };
            Some((name, at))
        })
        .collect();
    let fields = p
        .field_ranges
        .iter()
        .map(|r| (r.start_char_idx, r.end_char_idx))
        .collect();
    (shapes, controls, fields)
}

/// 글자 `from..to`를 굵게 하고 논리 자리로 기록한다.
fn record_bold(core: &mut DocumentCore, from: usize, to: usize, logical: (usize, usize)) {
    let p = target(core, false);
    let before = p.char_shape_id_at(from).unwrap();
    core.apply_char_format_native(0, 0, from, to, r#"{"bold":true}"#)
        .unwrap();
    let after = target(core, false).char_shape_id_at(from).unwrap();
    assert_ne!(before, after);
    let row = serde_json::json!([{
        "kind": "CharShape", "sectionIndex": 0, "paragraphIndex": 0,
        "charOffset": logical.0, "endCharOffset": logical.1,
        "previousShapeId": before, "currentShapeId": after,
    }]);
    core.record_format_changes_json(&row.to_string(), AUTHOR, DATE)
        .unwrap_or_else(|e| panic!("{from}..{to} {logical:?}: {e}"));
}

fn assert_format_decisions(original: &Look, recorded: &DocumentCore, case: &str) {
    let changed = look(target(recorded, false));
    assert_ne!(&changed, original, "{case}");
    assert_eq!(
        (&changed.1, &changed.2),
        (&original.1, &original.2),
        "{case}"
    );
    for (format, reopened) in saved(recorded) {
        assert_eq!(look(target(&reopened, false)), changed, "{case} {format}");
        for accept in [false, true] {
            let mut decided = saved(&reopened)
                .into_iter()
                .find(|(name, _)| *name == format)
                .unwrap()
                .1;
            decided
                .decide_text_change(1, accept)
                .unwrap_or_else(|e| panic!("{case} {format} {accept}: {e}"));
            let want = if accept { &changed } else { original };
            assert_eq!(
                &look(target(&decided, false)),
                want,
                "{case} {format} {accept}"
            );
            assert_eq!(changes(&decided), 0);
        }
    }
}

#[test]
fn char_shape_changes_are_recorded_around_a_footnote() {
    // "가나다[각주]라마바": 논리 자리 3이 각주다.
    for (from, to, logical) in [
        (0, 6, (0, 7)),
        (0, 3, (0, 3)),
        (0, 3, (0, 4)),
        (3, 6, (4, 7)),
        (3, 6, (3, 7)),
        (1, 5, (1, 6)),
        (0, 2, (0, 2)),
    ] {
        let mut core = blank("가나다라마바");
        core.insert_footnote_native(0, 0, 3).unwrap();
        let original = look(target(&core, false));
        assert_eq!(original.1, [("각주", 3)]);
        record_bold(&mut core, from, to, logical);
        assert_format_decisions(&original, &core, &format!("{from}..{to} {logical:?}"));
    }
}

/// 덧말도 논리 자리 하나다. 문단 전체를 굵게 한 기록은 덧말이 어디에 있든 끝 글자까지 되돌린다.
#[test]
fn char_shape_changes_are_recorded_around_a_ruby() {
    for at in [0, 3, 6] {
        let mut core = blank("가나다라마바");
        core.insert_ruby_native(
            0,
            0,
            at,
            r#"{"mainText":"본말","rubyText":"덧말","below":false}"#,
        )
        .unwrap();
        let original = look(target(&core, false));
        record_bold(&mut core, 0, 6, (0, 7));
        assert_format_decisions(&original, &core, &format!("덧말 {at}"));
    }
}

#[test]
fn char_shape_changes_are_recorded_beside_a_table_and_a_click_here_field() {
    let mut core = blank("가나다라마바");
    core.create_table_native(0, 0, 3, 1, 1).unwrap();
    if target(&core, false)
        .controls
        .iter()
        .any(|c| matches!(c, Control::Table(_)))
    {
        let original = look(target(&core, false));
        let len = target(&core, false).text.chars().count();
        let end = original.1.iter().filter(|(_, at)| *at < len).count() + len;
        record_bold(&mut core, 0, len, (0, end));
        assert_format_decisions(&original, &core, "표");
    }

    for (from, to) in [(0, 8), (0, 3), (2, 4), (3, 5), (5, 8)] {
        let mut core = blank("가나다라마바");
        core.insert_click_here_field_at(0, 0, 3, "안내", "", "틀", true)
            .unwrap();
        core.set_field_value_by_name("틀", "값값").unwrap();
        let original = look(target(&core, false));
        assert_eq!(original.2, [(3, 5)]);
        record_bold(&mut core, from, to, (from, to));
        assert_format_decisions(&original, &core, &format!("누름틀 {from}..{to}"));
    }
}

/// 표만 든 문단이 낀 채 모두 선택해 굵게 한 변경. 표 문단은 글자처럼 놓인 표를 한 칸으로 세든 세지 않든
/// 기록되고, 거절하면 표 자리와 끝 표지의 글자 모양이 모두 돌아온다.
#[test]
fn char_shape_changes_are_recorded_on_a_paragraph_holding_only_a_table() {
    let shapes = |core: &DocumentCore| -> Vec<Vec<u32>> {
        let body = &core.document().sections[0].paragraphs;
        body.iter()
            .map(|p| {
                // 글이 없으면 저장된 모양 구간을, 있으면 글자마다의 모양을 본다.
                if !p.text.is_empty() {
                    return look(p).0;
                }
                let mut ids: Vec<u32> = p.char_shapes.iter().map(|s| s.char_shape_id).collect();
                ids.dedup();
                ids
            })
            .collect()
    };
    for inline in [true, false] {
        let mut core = blank("앞 글");
        core.split_paragraph_native(0, 0, 3, None).unwrap();
        core.create_table_native(0, 1, 0, 1, 1).unwrap();
        let body = &core.document().sections[0].paragraphs;
        let para = body
            .iter()
            .position(|p| p.controls.iter().any(|c| matches!(c, Control::Table(_))))
            .unwrap();
        let control = body[para]
            .controls
            .iter()
            .position(|c| matches!(c, Control::Table(_)))
            .unwrap();
        assert!(body[para].text.is_empty());
        let last = body.len() - 1;
        let props = format!(r#"{{"treatAsChar":{inline}}}"#);
        core.set_table_properties_native(0, para, control, &props)
            .unwrap();
        if core.document().sections[0].paragraphs[last].text.is_empty() && last > para {
            core.insert_text_native(0, last, 0, "뒤 글").unwrap();
        }
        let original = shapes(&core);
        let before = core.save_snapshot_native();

        let rows: Vec<_> = (0..=last)
            .map(|index| {
                let p = &core.document().sections[0].paragraphs[index];
                let chars = p.text.chars().count();
                let end = if index == para {
                    usize::from(inline)
                } else {
                    chars
                };
                (index, chars, end, p.char_shape_id_at(0).unwrap())
            })
            .collect();
        let mut changed = vec![];
        for &(index, chars, end, previous) in &rows {
            core.apply_char_format_native(0, index, 0, chars, r#"{"bold":true}"#)
                .unwrap();
            let current = core.document().sections[0].paragraphs[index]
                .char_shape_id_at(0)
                .unwrap();
            assert_ne!(current, previous, "표={inline} {index}");
            changed.push(serde_json::json!({
                "kind": "CharShape", "sectionIndex": 0, "paragraphIndex": index,
                "charOffset": 0, "endCharOffset": end,
                "previousShapeId": previous, "currentShapeId": current,
            }));
        }
        let bold = shapes(&core);
        core.record_format_changes_json(&serde_json::json!(changed).to_string(), AUTHOR, DATE)
            .unwrap_or_else(|e| panic!("표={inline}: {e}"));
        let count = changes(&core);
        assert!(count > 0);
        for (format, reopened) in saved(&core) {
            assert_eq!(shapes(&reopened), bold, "표={inline} {format}");
            assert_eq!(changes(&reopened), count, "표={inline} {format}");
        }
        for accept in [true, false] {
            let want = if accept { &bold } else { &original };
            for (format, mut decided) in saved(&core) {
                for id in (1..=count).rev() {
                    decided
                        .decide_text_change(id as u32, accept)
                        .unwrap_or_else(|e| panic!("표={inline} {format} {accept}: {e}"));
                }
                assert_eq!(&shapes(&decided), want, "표={inline} {format} {accept}");
                assert_eq!(changes(&decided), 0);
                for (_, again) in saved(&decided) {
                    assert_eq!(&shapes(&again), want, "표={inline} {format} {accept} 다시");
                }
            }
        }
        core.restore_snapshot_native(before).unwrap();
        assert_eq!(shapes(&core), original, "표={inline} 되돌리기");
        assert_eq!(changes(&core), 0);
    }
}
