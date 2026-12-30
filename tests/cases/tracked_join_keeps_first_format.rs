//! 변경을 기록하며 문단 모양이 다른 문단들을 걸쳐 지우면, 기록하지 않을 때처럼 첫 문단의 모양으로 보인다. 저장했다 다시
//! 열어도 같고, 모두 거절하면 문단마다 제 모양이 돌아온다.
//!
//! 한컴도 같은 편집에서 뒤 문단의 정렬을 첫 문단에 맞추고 문단 모양 변경으로 기록한다.

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::track_change::change_records;

const AUTHOR: &str = "검토자";
const DATE: &str = "2026-12-29T00:00:00Z";
type Path = Vec<(usize, usize, usize)>;

struct Place {
    para: usize,
    cell: Option<usize>,
}

impl Place {
    fn at(&self, line: usize) -> (usize, Path) {
        match self.cell {
            Some(control) => (self.para, vec![(control, 0, line)]),
            None => (line, vec![]),
        }
    }

    fn lines<'a>(&self, core: &'a DocumentCore) -> &'a [Paragraph] {
        let body = &core.document().sections[0].paragraphs;
        match self.cell {
            Some(control) => match &body[self.para].controls[control] {
                Control::Table(table) => &table.cells[0].paragraphs,
                _ => panic!("표가 아니다"),
            },
            None => body,
        }
    }

    /// 문단마다의 글과 정렬.
    fn look(&self, core: &DocumentCore) -> Vec<(String, String)> {
        (self.lines(core).iter())
            .map(|p| {
                let shape = &core.document().doc_info.para_shapes[usize::from(p.para_shape_id)];
                (p.text.clone(), format!("{:?}", shape.alignment))
            })
            .collect()
    }
}

/// 양쪽, 가운데, 오른쪽 정렬한 세 문단.
fn document(in_cell: bool) -> (DocumentCore, Place) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let mut place = Place {
        para: 0,
        cell: None,
    };
    if in_cell {
        let made = core.create_table_native(0, 0, 0, 1, 1).unwrap();
        let made: serde_json::Value = serde_json::from_str(&made).unwrap();
        place.para = made["paraIdx"].as_u64().unwrap() as usize;
        place.cell = Some(made["controlIdx"].as_u64().unwrap() as usize);
    }
    let lines = [("abcdef", ""), ("둘째 글", "center"), ("셋째", "right")];
    for (line, (text, align)) in lines.into_iter().enumerate() {
        let props = format!(r#"{{"alignment":"{align}"}}"#);
        if let Some(control) = place.cell {
            if line > 0 {
                let end = lines[line - 1].0.chars().count();
                core.split_paragraph_in_cell_native(0, place.para, control, 0, line - 1, end, None)
                    .unwrap();
            }
            core.insert_text_in_cell_native(0, place.para, control, 0, line, 0, text)
                .unwrap();
            if !align.is_empty() {
                core.apply_para_format_in_cell_native(0, place.para, control, 0, line, &props)
                    .unwrap();
            }
        } else {
            if line > 0 {
                let end = lines[line - 1].0.chars().count();
                core.split_paragraph_native(0, line - 1, end, None).unwrap();
            }
            core.insert_text_native(0, line, 0, text).unwrap();
            if !align.is_empty() {
                core.apply_para_format_native(0, line, &props).unwrap();
            }
        }
    }
    (core, place)
}

/// `line`의 `from`부터 다음 문단의 `to`까지 변경을 기록하며 지운다.
fn delete_across(core: &mut DocumentCore, place: &Place, line: usize, from: usize, to: usize) {
    let (para, path) = place.at(line);
    let (next, next_path) = place.at(line + 1);
    let end = place.lines(core)[line].text.chars().count();
    if to > 0 {
        core.record_text_edit(0, next, &next_path, 0, to, "", AUTHOR, DATE, false)
            .unwrap();
    }
    if from < end {
        core.record_text_edit(0, para, &path, from, end, "", AUTHOR, DATE, false)
            .unwrap();
    }
    core.record_boundary_before_merge(0, para, &path, from, AUTHOR, DATE)
        .unwrap();
    match place.cell {
        Some(control) => core.merge_paragraph_in_cell_native(0, place.para, control, 0, line + 1),
        None => core.merge_paragraph_native(0, line + 1),
    }
    .unwrap();
}

fn look(lines: &[(&str, &str)]) -> Vec<(String, String)> {
    (lines.iter())
        .map(|&(text, align)| (text.into(), align.into()))
        .collect()
}

fn decide_all(core: &mut DocumentCore, accept: bool, last_first: bool) {
    while let count @ 1.. = change_records(&core.document().doc_info).count() as u32 {
        core.decide_text_change(if last_first { count } else { 1 }, accept)
            .unwrap();
    }
}

fn check(core: &DocumentCore, place: &Place, joined: &[(&str, &str)], what: &str) {
    let original = look(&[
        ("abcdef", "Justify"),
        ("둘째 글", "Center"),
        ("셋째", "Right"),
    ]);
    assert_eq!(place.look(core), look(joined), "{what}: 화면");
    for (kind, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        for last_first in [false, true] {
            for accept in [false, true] {
                let mut saved = DocumentCore::from_bytes(&bytes).unwrap();
                assert_eq!(place.look(&saved), look(joined), "{what} {kind}: 다시 열기");
                decide_all(&mut saved, accept, last_first);
                let want = if accept {
                    look(joined)
                } else {
                    original.clone()
                };
                assert_eq!(
                    place.look(&saved),
                    want,
                    "{what} {kind}: 수락 {accept}, 뒤부터 {last_first}"
                );
            }
        }
    }
}

#[test]
fn a_recorded_deletion_across_paragraphs_keeps_the_first_format() {
    for in_cell in [false, true] {
        let (mut core, place) = document(in_cell);
        delete_across(&mut core, &place, 0, 2, 2);
        let joined = [("ab 글", "Justify"), ("셋째", "Right")];
        check(&core, &place, &joined, &format!("칸 {in_cell}"));
        // 이은 문단의 끝에서 이어 지워도 막히지 않는다.
        let (para, path) = place.at(0);
        assert!(!core
            .reverse_own_paragraph_boundary(0, para, &path, 4, true, AUTHOR)
            .unwrap());
        delete_across(&mut core, &place, 0, 3, 1);
        check(
            &core,
            &place,
            &[("ab 째", "Justify")],
            &format!("칸 {in_cell}, 두 번"),
        );
    }
}

/// 뒤 두 문단을 먼저 이은 뒤 앞 문단과 이어도 첫 문단의 정렬로 보인다. 이으며 남긴 기록은 사람이 바꾼 모양이 아니다.
#[test]
fn joining_onto_an_already_joined_paragraph_keeps_the_first_format() {
    for in_cell in [false, true] {
        let (mut core, place) = document(in_cell);
        delete_across(&mut core, &place, 1, 4, 0);
        delete_across(&mut core, &place, 0, 6, 0);
        check(
            &core,
            &place,
            &[("abcdef둘째 글셋째", "Justify")],
            &format!("칸 {in_cell}, 뒤부터"),
        );
    }
}

#[test]
fn restoring_the_deleted_paragraph_end_restores_its_format() {
    for in_cell in [false, true] {
        let (core, place) = {
            let (mut core, place) = document(in_cell);
            delete_across(&mut core, &place, 0, 6, 0);
            (core, place)
        };
        let (para, path) = place.at(0);
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let mut saved = DocumentCore::from_bytes(&bytes).unwrap();
            assert!(saved
                .reverse_own_paragraph_boundary(0, para, &path, 6, false, AUTHOR)
                .unwrap());
            assert_eq!(
                place.look(&saved),
                look(&[
                    ("abcdef", "Justify"),
                    ("둘째 글", "Center"),
                    ("셋째", "Right"),
                ])
            );
            assert_eq!(change_records(&saved.document().doc_info).count(), 0);
        }
    }
}

fn aligns(core: &DocumentCore, place: &Place) -> Vec<String> {
    (place.look(core).into_iter().map(|(_, align)| align)).collect()
}

/// 저장했다 다시 열어 모두 거절하면 문단마다 `original` 정렬이 돌아온다.
fn check_rejected(core: &DocumentCore, place: &Place, original: &[&str], what: &str) {
    let shown = place.look(core);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        for last_first in [false, true] {
            let mut saved = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(place.look(&saved), shown, "{what}: 다시 열기");
            decide_all(&mut saved, false, last_first);
            assert_eq!(aligns(&saved, place), original, "{what}: 거절");
        }
    }
}

/// 지운 문단 끝이 있는 자리에 여러 문단을 붙이면 붙인 마지막 문단의 정렬로 보인다.
#[test]
fn paragraphs_pasted_at_a_deleted_end_keep_their_own_format() {
    for in_cell in [false, true] {
        for second in ["center", "justify"] {
            let (mut core, place) = document(in_cell);
            let props = format!(r#"{{"alignment":"{second}"}}"#);
            match place.cell {
                Some(control) => {
                    core.apply_para_format_in_cell_native(0, place.para, control, 0, 1, &props)
                }
                None => core.apply_para_format_native(0, 1, &props),
            }
            .unwrap();
            let original = aligns(&core, &place);
            delete_across(&mut core, &place, 0, 2, 2);
            let (para, path) = place.at(0);
            let html = r#"<p>앞</p><p style="text-align:right">뒤</p>"#;
            if place.cell.is_some() {
                core.paste_html_in_cell_by_path_native(0, para, &path, 2, html)
            } else {
                core.paste_html_native(0, para, 2, html)
            }
            .unwrap();
            core.record_paragraph_boundary(0, para, &path, 3, None, AUTHOR, DATE)
                .unwrap();
            let what = format!("칸 {in_cell}, 둘째 문단 {second}");
            assert_eq!(
                place.look(&core)[..2],
                look(&[("ab앞", "Justify"), ("뒤 글", "Right")]),
                "{what}"
            );
            let original: Vec<&str> = original.iter().map(String::as_str).collect();
            check_rejected(&core, &place, &original, &what);
        }
    }
}

/// 넣은 문단 끝을 도로 지워 지운 끝을 지닌 문단과 이어도 앞 문단의 정렬로 보인다.
#[test]
fn removing_an_inserted_end_before_a_joined_paragraph_keeps_the_front_format() {
    let (mut core, place) = document(false);
    core.split_paragraph_native(0, 0, 2, None).unwrap();
    core.record_paragraph_boundary(0, 0, &[], 2, None, AUTHOR, DATE)
        .unwrap();
    core.apply_para_format_native(0, 0, r#"{"alignment":"right"}"#)
        .unwrap();
    delete_across(&mut core, &place, 1, 2, 2);
    assert_eq!(aligns(&core, &place), ["Right", "Justify", "Right"]);
    assert!(core
        .reverse_own_paragraph_boundary(0, 0, &[], 2, true, AUTHOR)
        .unwrap());
    assert_eq!(
        place.look(&core),
        look(&[("abcd 글", "Right"), ("셋째", "Right")])
    );
    check_rejected(&core, &place, &["Right", "Center", "Right"], "넣은 끝");
}

/// 한컴 2024에서 잰 결과. 뒤 문단은 이을 때 앞 문단의 모양을 받는다. 그 문단의 문단 모양을 기록하며 바꾼 적이 있으면 그
/// 기록만 남아 맨 처음 모양을 가리키고, 없으면 이을 때의 모양을 지닌 기록이 새로 생긴다.
#[test]
fn deciding_a_join_and_a_format_change_apart_follows_hancom() {
    for in_cell in [false, true] {
        for recorded in [false, true] {
            let (mut core, place) = document(in_cell);
            let (para, path) = place.at(1);
            let shape = |core: &DocumentCore| place.lines(core)[1].para_shape_id;
            let before = shape(&core);
            let props = r#"{"alignment":"right"}"#;
            match place.cell {
                Some(control) => {
                    core.apply_para_format_in_cell_native(0, para, control, 0, 1, props)
                }
                None => core.apply_para_format_native(0, para, props),
            }
            .unwrap();
            if recorded {
                let mut row = serde_json::json!({"kind": "ParaShape", "sectionIndex": 0,
                    "paragraphIndex": para, "charOffset": 0, "endCharOffset": 0,
                    "previousShapeId": before, "currentShapeId": shape(&core)});
                if let Some(control) = place.cell {
                    row["cellPath"] = serde_json::json!([
                        {"controlIndex": control, "cellIndex": 0, "cellParaIndex": 1}
                    ]);
                    assert_eq!(path.len(), 1);
                }
                core.record_format_changes_json(&format!("[{row}]"), AUTHOR, DATE)
                    .unwrap();
            }
            delete_across(&mut core, &place, 0, 6, 0);
            let own = if recorded { "Center" } else { "Right" };
            // 기록 번호: 기록하며 바꾼 문단은 서식이 먼저, 아니면 삭제가 먼저다.
            let (join, format) = if recorded { (2, 1) } else { (1, 2) };
            let hwp = DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
            let hwpx = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
            for (kind, mut doc) in [("화면", core), ("HWP", hwp), ("HWPX", hwpx)] {
                let what = format!("칸 {in_cell}, 기록 {recorded}, {kind}");
                assert_eq!(
                    place.look(&doc),
                    look(&[("abcdef둘째 글", "Justify"), ("셋째", "Right")]),
                    "{what}"
                );
                assert_eq!(change_records(&doc.document().doc_info).count(), 2);
                let mut decide = |steps: &[(u32, bool)]| {
                    let id = doc.save_snapshot_native();
                    for &(change, accept) in steps {
                        // 합치기를 수락하면 사라진 문단의 서식 기록도 함께 없어진다.
                        if change as usize > change_records(&doc.document().doc_info).count() {
                            continue;
                        }
                        doc.decide_text_change(change, accept).unwrap();
                    }
                    let left = change_records(&doc.document().doc_info).count();
                    let seen = (aligns(&doc, &place), left);
                    doc.restore_snapshot_native(id).unwrap();
                    seen
                };
                let shown = |lines: &[&str]| -> Vec<String> {
                    lines.iter().map(|line| line.to_string()).collect()
                };
                // 합치기만 거절하면 뒤 문단은 앞 문단의 모양이고 서식 기록이 남는다.
                assert_eq!(
                    decide(&[(join, false)]),
                    (shown(&["Justify", "Justify", "Right"]), 1),
                    "{what}: 합치기만 거절"
                );
                assert_eq!(
                    decide(&[(2, false), (1, false)]),
                    (shown(&["Justify", own, "Right"]), 0),
                    "{what}: 모두 거절"
                );
                // 서식만 거절하면 합치기 표시가 남는다. 이은 문단은 뒤 문단의 모양으로 보인다.
                assert_eq!(
                    decide(&[(format, false)]),
                    (shown(&[own, "Right"]), 1),
                    "{what}: 서식만 거절"
                );
                assert_eq!(
                    decide(&[(1, true), (1, true)]),
                    (shown(&["Justify", "Right"]), 0),
                    "{what}: 모두 수락"
                );
            }
        }
    }
}
