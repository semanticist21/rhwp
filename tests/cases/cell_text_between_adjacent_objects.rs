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
