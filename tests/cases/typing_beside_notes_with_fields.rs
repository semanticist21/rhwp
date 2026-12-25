//! 관계형. 누름틀이 있는 문단에서도 각주·미주·수식 앞뒤와 맞붙은 두 개체 사이에 친 글은 캐럿 자리에 남는다.
//! 논리 자리 `가(0) 나(1) [각주](2) 다(3)`에서 2에 친 글은 각주 앞, 3에 친 글은 각주 뒤다.
//! 종전에는 각주 바로 뒤에서 시작하는 메모나 빈 누름틀이 각주 앞에 친 글을 각주 뒤로 끌어갔고,
//! 맞붙은 두 개체 사이에는 문단에 누름틀이 하나만 있어도 글을 넣지 못했다.
//! 메모·누름틀의 범위와 개체 차례는 HWP·HWPX로 저장해 다시 열어도 같다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::hyperlink::HyperlinkTarget;
use rhwp::document_core::queries::BookmarkPlace;
use rhwp::document_core::DocumentCore;
use rhwp::model::control::{Control, FieldType};
use rhwp::wasm_api::HwpDocument;

const NOTES: [&str; 3] = ["각주", "미주", "수식"];

fn blank(text: &str) -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, text).unwrap();
    doc
}

fn insert(doc: &mut HwpDocument, kind: &str, at: usize) {
    match kind {
        "각주" => doc.insert_footnote_native(0, 0, at),
        "미주" => doc.insert_endnote_native(0, 0, at),
        _ => doc.insert_equation_native(0, 0, at, "x+1", 1000, 0),
    }
    .unwrap();
}

fn click_here(doc: &mut HwpDocument, at: usize) {
    doc.insert_click_here_field_at(0, 0, at, "안내", "", "틀", true)
        .unwrap();
}

/// 문단 글에 개체와 필드 경계를 그 글자 자리의 저장 순서대로 끼운 모양. 각주 `*`, 미주 `^`, 수식 `=`,
/// 누름틀 `[…]`, 메모 `<…>`.
fn picture(doc: &HwpDocument) -> String {
    let para = &doc.document().sections[0].paragraphs[0];
    let mut raw: Vec<(u32, String)> = para
        .text
        .chars()
        .zip(&para.char_offsets)
        .map(|(c, &at)| (at * 2 + 1, c.to_string()))
        .collect();
    let positions = para.control_text_positions();
    let len = para.text.chars().count();
    // 같은 자리에서는 닫는 표지, 개체와 여는 표지(컨트롤 차례) 순으로 읽는다.
    let mut out = String::new();
    raw.sort();
    for at in 0..=len {
        for range in &para.field_ranges {
            if range.end_char_idx == at && range.start_char_idx < at {
                out.push(close(&para.controls[range.control_idx]));
            }
        }
        for (ci, control) in para.controls.iter().enumerate() {
            if positions[ci] != at {
                continue;
            }
            match control {
                Control::Footnote(_) => out.push('*'),
                Control::Endnote(_) => out.push('^'),
                Control::Equation(_) => out.push('='),
                Control::Field(field) => {
                    out.push(if field.field_type == FieldType::Memo {
                        '<'
                    } else {
                        '['
                    });
                    if para.field_ranges.iter().any(|r| {
                        r.control_idx == ci && r.start_char_idx == at && r.end_char_idx == at
                    }) {
                        out.push(close(control));
                    }
                }
                _ => {}
            }
        }
        if at < len {
            out.push_str(&raw[at].1);
        }
    }
    out
}

fn close(control: &Control) -> char {
    match control {
        Control::Field(field) if field.field_type == FieldType::Memo => '>',
        _ => ']',
    }
}

fn assert_saved(doc: &HwpDocument, expected: &str, case: &str) {
    assert_eq!(picture(doc), expected, "{case}");
    for (format, bytes) in [
        ("HWP", doc.export_hwp_native().unwrap()),
        ("HWPX", doc.export_hwpx_native().unwrap()),
    ] {
        let reopened = HwpDocument::from_bytes(&bytes).unwrap();
        assert_eq!(picture(&reopened), expected, "{case} {format}");
    }
}

fn mark(kind: &str) -> char {
    match kind {
        "각주" => '*',
        "미주" => '^',
        _ => '=',
    }
}

/// 메모 첫 글자 앞에 친 글은 앞에 개체가 있든 없든 메모에 든다.
#[test]
fn typing_before_a_note_followed_by_a_memo_stays_before_the_note() {
    let mut doc = blank("가나다라마바");
    doc.insert_memo_at(0, 0, 2, 4, "쓴이", "메모").unwrap();
    doc.insert_text_logical(0, 0, 2, "새").unwrap();
    assert_saved(&doc, "가나<새다라>마바", "개체 없음");
    for kind in NOTES {
        let m = mark(kind);
        for (at, expected) in [
            (2, format!("가나새{m}<다라>마바[]")),
            (3, format!("가나{m}<새다라>마바[]")),
        ] {
            let mut doc = blank("가나다라마바");
            click_here(&mut doc, 6);
            insert(&mut doc, kind, 2);
            doc.insert_memo_at(0, 0, 2, 4, "쓴이", "메모").unwrap();
            assert_eq!(picture(&doc), format!("가나{m}<다라>마바[]"), "{kind}");
            doc.insert_text_logical(0, 0, at, "새").unwrap();
            assert_saved(&doc, &expected, &format!("{kind} {at}"));
        }
    }
}

#[test]
fn typing_before_a_note_followed_by_an_empty_field_does_not_fill_the_field() {
    for kind in NOTES {
        let m = mark(kind);
        let mut doc = blank("가나다라마바");
        click_here(&mut doc, 2);
        insert(&mut doc, kind, 2);
        // 개체를 넣은 자리가 누름틀 뒤이면 누름틀 앞에 개체가 오도록 다시 넣는다.
        if picture(&doc) != format!("가나{m}[]다라마바") {
            doc = blank("가나다라마바");
            insert(&mut doc, kind, 2);
            click_here(&mut doc, 2);
        }
        assert_eq!(picture(&doc), format!("가나{m}[]다라마바"), "{kind}");
        doc.insert_text_logical(0, 0, 2, "새").unwrap();
        assert_saved(&doc, &format!("가나새{m}[]다라마바"), kind);
    }
}

/// 누름틀이 앞이나 뒤에 있어도 맞붙은 두 개체 사이의 글은 그 사이에 남고, 이어 쳐도 갈라지지 않는다.
#[test]
fn typing_between_adjacent_notes_works_beside_a_field() {
    for second in NOTES {
        for (field_at, before, after) in [(0, "[]", ""), (4, "", "[]")] {
            let mut doc = blank("가나다라");
            click_here(&mut doc, field_at);
            insert(&mut doc, second, 2);
            insert(&mut doc, "각주", 2);
            let start = picture(&doc);
            let m = mark(second);
            // 둘째로 넣은 각주가 앞에 올 수도, 뒤에 올 수도 있다. 차례는 그대로여야 한다.
            let (left, right) = if start == format!("{before}가나*{m}다라{after}") {
                ('*', m)
            } else {
                (m, '*')
            };
            assert_eq!(start, format!("{before}가나{left}{right}다라{after}"));
            doc.insert_text_logical(0, 0, 3, "사").unwrap();
            doc.insert_text_logical(0, 0, 4, "이").unwrap();
            assert_saved(
                &doc,
                &format!("{before}가나{left}사이{right}다라{after}"),
                &format!("{second} 누름틀 {field_at}"),
            );
        }
    }
}

/// 문단 가운데에서 끝나는 메모의 끝에 친 글은 메모에 들고, 그 자리에 메모를 이어서 달 수 있다.
/// 종전에는 끝 표지가 새 글 앞에 남아 범위와 어긋나 다음 메모를 넣지 못했다.
#[test]
fn typing_at_the_end_of_a_memo_leaves_room_for_the_next_one() {
    for text in ["새", "\t새😀"] {
        let count = text.chars().count();
        let mut doc = blank("가나다라마바");
        doc.insert_memo_at(0, 0, 1, 3, "쓴이", "메모").unwrap();
        doc.insert_text_native(0, 0, 3, text).unwrap();
        assert_saved(&doc, &format!("가<나다{text}>라마바"), text);
        doc.insert_memo_at(0, 0, 3 + count, 4 + count, "쓴이", "다음")
            .unwrap();
        assert_saved(&doc, &format!("가<나다{text}><라>마바"), text);
        doc.insert_text_native(0, 0, 4 + count, "더").unwrap();
        doc.insert_memo_at(0, 0, 0, 1, "쓴이", "앞").unwrap();
        assert_saved(&doc, &format!("<가><나다{text}><라더>마바"), text);
    }

    // 메모 끝에서 함께 끝나는 안쪽 링크는 새 글을 품지 않는다.
    let mut doc = blank("가나다라마바");
    doc.insert_memo_at(0, 0, 1, 4, "쓴이", "메모").unwrap();
    doc.insert_hyperlink_native(&HyperlinkTarget::body(0, 0), 2, 4, "https://example.com")
        .unwrap();
    doc.insert_text_native(0, 0, 4, "새").unwrap();
    assert_saved(&doc, "가<나[다라]새>마바", "안쪽 링크");
    doc.insert_memo_at(0, 0, 5, 6, "쓴이", "다음").unwrap();
    assert_saved(&doc, "가<나[다라]새><마>바", "안쪽 링크 뒤 메모");
}

/// 링크 처음에 놓인 개체 뒤에 친 글은 그 개체 뒤, 링크 안에 남는다. 종전에는 링크 밖에 두려고 개체 앞으로 넘어갔다.
#[test]
fn typing_after_a_note_that_opens_a_link_stays_after_the_note() {
    for kind in NOTES {
        let m = mark(kind);
        let link = |notes: usize| {
            let mut doc = blank("가나다라마바");
            doc.insert_hyperlink_native(&HyperlinkTarget::body(0, 0), 2, 4, "https://example.com")
                .unwrap();
            for _ in 0..notes {
                insert(&mut doc, kind, 3);
            }
            doc.delete_text_native(0, 0, 2, 1).unwrap();
            doc
        };
        assert_eq!(picture(&link(1)), format!("가나[{m}라]마바"), "{kind}");
        assert_eq!(picture(&link(2)), format!("가나[{m}{m}라]마바"), "{kind}");
        for (notes, at, expected) in [
            (1, 2, format!("가나새[{m}라]마바")),
            (1, 3, format!("가나[{m}새라]마바")),
            (2, 3, format!("가나[{m}새{m}라]마바")),
            (2, 4, format!("가나[{m}{m}새라]마바")),
        ] {
            let mut doc = link(notes);
            doc.insert_text_logical(0, 0, at, "새").unwrap();
            assert_saved(&doc, &expected, &format!("{kind} {notes} {at}"));
            doc.check_position_marks_native().unwrap();
            let para = &doc.document().sections[0].paragraphs[0];
            let range = &para.field_ranges[0];
            let Control::Field(field) = &para.controls[range.control_idx] else {
                panic!("{:?}", para.controls)
            };
            let len = range.end_char_idx - range.start_char_idx;
            assert!(field.hyperlink_format.as_ref().unwrap().valid_for(len));
        }
    }
}

/// 문단을 여는 링크 앞에 친 글은 링크를 걸기 전 글자 모양을 잇는다. 구역 첫 문단은 구역·단 정의 뒤에서 시작한다.
#[test]
fn text_typed_before_a_link_that_opens_a_paragraph_keeps_the_original_shape() {
    for at in [0, 1] {
        let mut doc = blank("가나다라");
        doc.split_paragraph_native(0, 0, 2, None).unwrap();
        doc.apply_char_format_native(0, at, 0, 2, r#"{"bold":true,"fontSize":2000}"#)
            .unwrap();
        let shape = |core: &DocumentCore, i: usize| {
            let id = core.document().sections[0].paragraphs[at]
                .char_shape_id_at(i)
                .unwrap();
            let shape = &core.document().doc_info.char_shapes[id as usize];
            (shape.bold, shape.base_size, shape.text_color)
        };
        let own = shape(&doc, 0);
        assert_eq!((own.0, own.1), (true, 2000));
        doc.insert_hyperlink_native(&HyperlinkTarget::body(0, at), 0, 2, "https://example.com")
            .unwrap();
        // 앱은 링크를 건 글에 링크 색을 입힌다.
        doc.apply_char_format_native(0, at, 0, 2, r##"{"textColor":"#0000ff"}"##)
            .unwrap();
        let link = shape(&doc, 0);
        assert_ne!(link, own);
        doc.insert_text_native(0, at, 0, "새").unwrap();
        doc.insert_text_native(0, at, 1, "글").unwrap();
        let check = |core: &DocumentCore, case: &str| {
            let shapes: Vec<_> = (0..4).map(|i| shape(core, i)).collect();
            assert_eq!(shapes, [own, own, link, link], "{at} {case}");
        };
        check(&doc, "편집");
        for (case, bytes) in [
            ("HWP", doc.export_hwp_native().unwrap()),
            ("HWPX", doc.export_hwpx_native().unwrap()),
        ] {
            check(&DocumentCore::from_bytes(&bytes).unwrap(), case);
        }
    }
}

/// 각주에만 단 메모는 그 각주와 함께 사라진다. 그 사이의 책갈피도 함께 지울 때 번호가 밀려 다른 개체를 지우거나
/// 멈추지 않는다.
#[test]
fn a_memo_that_goes_with_its_note_does_not_shift_the_rest_of_the_selection() {
    let memo = r#"{"author":"저자","text":"메모","logical":true}"#;
    for in_cell in [false, true] {
        let mut doc = blank("앞");
        doc.split_paragraph_native(0, 0, 1, None).unwrap();
        doc.split_paragraph_native(0, 1, 0, None).unwrap();
        doc.insert_text_native(0, 2, 0, "뒤").unwrap();
        let mut para = 1;
        let mut path = Vec::new();
        if in_cell {
            let table = doc.create_table_native(0, 1, 0, 1, 2).unwrap();
            let table: serde_json::Value = serde_json::from_str(&table).unwrap();
            para = table["paraIdx"].as_u64().unwrap() as usize;
            path.push((table["controlIdx"].as_u64().unwrap() as usize, 0, 0));
        }
        // 가 [수식] <[책갈피][각주]> 나다라
        if let [(control, ..)] = path[..] {
            let json = format!(r#"[{{"controlIndex":{control},"cellIndex":0,"cellParaIndex":0}}]"#);
            doc.insert_text_in_cell_by_path(0, para, &path, 0, "가나다라")
                .unwrap();
            doc.insert_equation_by_path_native(0, para, &path, 1, "x", 1000, 0)
                .unwrap();
            doc.insert_footnote_by_path_native(0, para, &path, 1)
                .unwrap();
            doc.insert_memo_by_path_json_native(0, para, &json, 2, 3, memo)
                .unwrap();
        } else {
            doc.insert_text_native(0, para, 0, "가나다라").unwrap();
            doc.insert_equation_native(0, para, 1, "x", 1000, 0)
                .unwrap();
            doc.insert_footnote_native(0, para, 1).unwrap();
            doc.insert_memo_json_native(0, para, 2, 3, memo).unwrap();
        }
        let place = BookmarkPlace {
            section: 0,
            para,
            cell_path: path.clone(),
            header_footer: None,
        };
        doc.add_bookmark_at_logical_native(&place, 2, "점").unwrap();
        let here = |doc: &HwpDocument| {
            let host = &doc.document().sections[0].paragraphs[para];
            let own = match path[..] {
                [(control, ..)] => match &host.controls[control] {
                    Control::Table(table) => &table.cells[0].paragraphs[0],
                    _ => panic!("표가 아닙니다"),
                },
                _ => host,
            };
            let kinds: Vec<_> = (own.controls.iter())
                .map(|control| match control {
                    Control::Equation(_) => "수식",
                    Control::Field(_) => "메모",
                    Control::Bookmark(_) => "책갈피",
                    Control::Footnote(_) => "각주",
                    _ => "다른 개체",
                })
                .collect();
            (own.text.clone(), kinds)
        };
        let start = (
            "가나다라".to_string(),
            vec!["수식", "메모", "책갈피", "각주"],
        );
        assert_eq!(here(&doc), start, "칸 {in_cell}");
        let saved = doc.save_snapshot_native();
        for keep_floats in [false, true] {
            doc.restore_snapshot_native(saved).unwrap();
            match (in_cell, keep_floats) {
                (false, false) => doc.delete_range_logical_native(0, para, 2, para, 4),
                (false, true) => {
                    doc.delete_range_logical_keeping_floats_native(0, para, 2, para, 4)
                }
                (true, false) => {
                    doc.delete_range_in_cell_logical_by_path(0, para, &path, 0, 2, 0, 4)
                }
                (true, true) => doc.delete_range_in_cell_logical_keeping_floats_by_path(
                    0, para, &path, 0, 2, 0, 4,
                ),
            }
            .unwrap();
            assert_eq!(
                here(&doc),
                ("가다라".to_string(), vec!["수식"]),
                "칸 {in_cell} 떠 있는 개체 남김 {keep_floats}"
            );
        }
        // 조판 부호 지우기도 책갈피와 각주를 뒤에서부터 지운다.
        doc.restore_snapshot_native(saved).unwrap();
        let kinds = ["책갈피", "각주", "메모"].map(String::from);
        for count in [2, 3] {
            doc.restore_snapshot_native(saved).unwrap();
            doc.erase_control_codes_native(&kinds[..count], None)
                .unwrap();
            assert_eq!(
                here(&doc),
                ("가나다라".to_string(), vec!["수식"]),
                "칸 {in_cell} 조판 부호 {count}"
            );
        }
        if !in_cell {
            // 통째로 고른 가운데 문단에서는 떠 있는 개체만 남는다.
            doc.restore_snapshot_native(saved).unwrap();
            doc.delete_range_logical_keeping_floats_native(0, 0, 1, 2, 0)
                .unwrap();
            assert_eq!(doc.document().sections[0].paragraphs[0].text, "앞뒤");
        }
    }
}
