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
