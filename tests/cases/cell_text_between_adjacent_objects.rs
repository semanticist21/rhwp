//! 관계형. 셀 문단에서 한 글자 자리에 맞붙은 덧말 사이에 친 글은 본문처럼 그 사이에 남는다.
//! `replaceTextAtCellCaretByPath`의 논리 자리 `앞(0) [덧말](1) [덧말](2) 뒤(3)`에서 2는 두 덧말 사이다.
//! 종전에는 같은 글자 자리로 바꿔 글을 두 덧말 뒤에 넣었다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::wasm_api::HwpDocument;

const RUBY: &str =
    r#"{"kind":"ruby","mainText":"漢字","rubyText":"한자","below":false,"styleId":null}"#;

fn table(doc: &HwpDocument) -> (usize, usize, &Paragraph) {
    doc.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(pi, para)| {
            para.controls
                .iter()
                .enumerate()
                .find_map(|(ci, ctrl)| match ctrl {
                    Control::Table(table) => Some((pi, ci, &table.cells[0].paragraphs[0])),
                    _ => None,
                })
        })
        .unwrap()
}

fn path(doc: &HwpDocument) -> (u32, String) {
    let (pi, ci, _) = table(doc);
    (
        pi as u32,
        format!(r#"[{{"controlIndex":{ci},"cellIndex":0,"cellParaIndex":0}}]"#),
    )
}

/// 셀 글과 덧말의 글자 자리.
fn state(doc: &HwpDocument) -> (String, Vec<usize>) {
    let para = table(doc).2;
    let positions = para
        .controls
        .iter()
        .zip(para.control_text_positions())
        .filter(|(ctrl, _)| matches!(ctrl, Control::Ruby(_)))
        .map(|(_, pos)| pos)
        .collect();
    (para.text.clone(), positions)
}

fn two_rubies() -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.create_table_native(0, 0, 0, 1, 1).unwrap();
    let (pi, at) = path(&doc);
    doc.replace_text_at_cell_caret_by_path(0, pi, &at, 0, 0, "앞뒤")
        .unwrap();
    for _ in 0..2 {
        doc.insert_ruby_by_path(0, pi, &at, 1, RUBY).unwrap();
    }
    assert_eq!(state(&doc), ("앞뒤".into(), vec![1, 1]));
    doc
}

#[test]
fn typing_between_adjacent_rubies_in_a_cell_stays_between() {
    let mut doc = two_rubies();
    let (pi, at) = path(&doc);
    let result = doc
        .replace_text_at_cell_caret_by_path(0, pi, &at, 2, 0, "사이")
        .unwrap();
    assert!(result.contains(r#""charOffset":4"#), "{result}");
    assert_eq!(state(&doc), ("앞사이뒤".into(), vec![1, 3]));
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let reopened = HwpDocument::from_bytes(&bytes).unwrap();
        assert_eq!(state(&reopened), ("앞사이뒤".into(), vec![1, 3]));
    }
}

#[test]
fn typing_beside_adjacent_rubies_in_a_cell_keeps_sides() {
    for (offset, text, positions) in [(1, "앞글뒤", vec![2, 2]), (3, "앞글뒤", vec![1, 1])] {
        let mut doc = two_rubies();
        let (pi, at) = path(&doc);
        doc.replace_text_at_cell_caret_by_path(0, pi, &at, offset, 0, "글")
            .unwrap();
        assert_eq!(state(&doc), (text.into(), positions), "{offset}");
    }
}

#[test]
fn composing_between_rubies_keeps_the_following_ruby_after_each_edit() {
    for with_field in [false, true] {
        let mut doc = two_rubies();
        let (pi, at) = path(&doc);
        if with_field {
            doc.insert_click_here_field_by_path_api(0, pi, &at, 2, "입력", "", "끝", true)
                .unwrap();
        }
        for (old_len, text) in [
            (0, "ㄱ"),
            (1, "글"),
            (1, "글🦦"),
            (2, "한"),
            (1, ""),
            (0, "다"),
        ] {
            let result = doc
                .replace_text_at_cell_caret_by_path(0, pi, &at, 2, old_len, text)
                .unwrap();
            let len = text.chars().count();
            assert!(
                result.contains(&format!(r#""charOffset":{}"#, 2 + len)),
                "{result}"
            );
            let check = |d: &HwpDocument| {
                let expected = (format!("앞{text}뒤"), vec![1, 1 + len]);
                assert_eq!(state(d), expected, "누름틀={with_field}");
                if with_field {
                    let fields = &table(d).2.field_ranges;
                    assert_eq!(fields.len(), 1);
                    assert_eq!(fields[0].start_char_idx, 2 + len);
                    assert_eq!(fields[0].end_char_idx, 2 + len);
                }
            };
            check(&doc);
            for bytes in [
                doc.export_hwp_native().unwrap(),
                doc.export_hwpx_native().unwrap(),
            ] {
                check(&HwpDocument::from_bytes(&bytes).unwrap());
            }
        }
    }
}

#[test]
fn typing_beside_an_empty_click_here_keeps_every_object_when_undone() {
    // 글자 없이 `수식(0) 수식(1) [누름틀](2)`만 든 문단. 종전에는 두 수식 사이에 친 글이 둘 뒤에 들어가,
    // 앱이 캐럿 자리의 한 칸을 지워 되돌리면 둘째 수식이 사라졌다.
    fn read(doc: &HwpDocument, (host, control): (usize, usize)) -> (String, Vec<String>) {
        let para = match &doc.document().sections[0].paragraphs[host].controls[control] {
            Control::Header(header) => &header.paragraphs[0],
            Control::Table(table) => &table.cells[0].paragraphs[0],
            _ => panic!("머리말·표가 아니다"),
        };
        let empty = para.text.is_empty();
        let controls = (para.controls.iter().enumerate())
            .zip(para.control_text_positions())
            .filter_map(|((index, control), at)| match control {
                Control::Equation(eq) => {
                    Some(format!("{}@{}", eq.script, if empty { 0 } else { at }))
                }
                Control::Field(_) => {
                    let range = para.field_ranges.iter().find(|r| r.control_idx == index)?;
                    Some(format!(
                        "[{}..{}]",
                        range.start_char_idx, range.end_char_idx
                    ))
                }
                _ => None,
            })
            .collect();
        (para.text.clone(), controls)
    }
    let number = |json: &str, key: &str| {
        serde_json::from_str::<serde_json::Value>(json).unwrap()[key]
            .as_u64()
            .unwrap() as usize
    };
    let state =
        |text: &str, controls: [&str; 3]| (text.to_string(), controls.map(String::from).to_vec());
    for header in [true, false] {
        let made = || {
            let mut doc = HwpDocument::create_empty();
            doc.create_blank_document_native().unwrap();
            let at = if header {
                let made = doc.create_header_footer_native(0, true, 0).unwrap();
                (number(&made, "paraIndex"), number(&made, "controlIndex"))
            } else {
                let made = doc.create_table_native(0, 0, 0, 1, 1).unwrap();
                (number(&made, "paraIdx"), number(&made, "controlIdx"))
            };
            let path = [(at.1, 0, 0)];
            for script in ["a", "b"] {
                doc.insert_equation_by_path_native(0, at.0, &path, 0, script, 1000, 0)
                    .unwrap();
            }
            doc.insert_click_here_field_at_by_path(0, at.0, &path, 0, "안내", "", "", true)
                .unwrap();
            (doc, at)
        };
        let (doc, at) = made();
        let before = read(&doc, at);
        assert_eq!(before, state("", ["a@0", "b@0", "[0..0]"]));
        for (caret, typed) in [
            (1, state("Z", ["a@0", "b@1", "[1..1]"])),
            (2, state("Z", ["a@0", "b@0", "[0..1]"])),
        ] {
            let (mut doc, at) = made();
            let path = format!(
                r#"[{{"controlIndex":{},"cellIndex":0,"cellParaIndex":0}}]"#,
                at.1
            );
            doc.replace_text_at_cell_caret_by_path(0, at.0 as u32, &path, caret, 0, "Z")
                .unwrap();
            assert_eq!(read(&doc, at), typed, "머리말 {header} 캐럿 {caret}");
            for bytes in [
                doc.export_hwp_native().unwrap(),
                doc.export_hwpx_native().unwrap(),
            ] {
                let reopened = HwpDocument::from_bytes(&bytes).unwrap();
                assert_eq!(
                    read(&reopened, at),
                    typed,
                    "머리말 {header} 캐럿 {caret} 저장본"
                );
            }
            if caret == 1 {
                if header {
                    doc.replace_range_in_header_footer_native(0, true, 0, 0, 1, 0, 2, "")
                        .unwrap();
                } else {
                    doc.delete_range_in_cell_logical_by_path(0, at.0, &[(at.1, 0, 0)], 0, 1, 0, 2)
                        .unwrap();
                }
                assert_eq!(read(&doc, at), before, "머리말 {header} 되돌림");
            }
        }
    }
}
