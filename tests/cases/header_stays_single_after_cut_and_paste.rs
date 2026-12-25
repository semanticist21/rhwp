//! 구역 첫 문단의 글을 오려 다시 붙여도 머리말과 꼬리말은 한 벌이다. 다른 구역에 붙이면 그 구역에도 넘어간다.
//! 머리말이 바뀌는 쪽을 오리거나 복사해 붙이면 쪽마다 원래 머리말이 보인다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

fn blank(lines: &[&str]) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            let end = lines[index - 1].chars().count();
            core.split_paragraph_native(0, index - 1, end, None)
                .unwrap();
        }
        core.insert_text_native(0, index, 0, line).unwrap();
    }
    core
}

fn reopened(core: &DocumentCore) -> [(&'static str, DocumentCore); 2] {
    [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ]
    .map(|(name, bytes)| (name, DocumentCore::from_bytes(&bytes).unwrap()))
}

#[test]
fn text_cut_beside_a_header_and_pasted_back_does_not_double_it() {
    let count = |core: &DocumentCore| {
        let mut count = [0, 0];
        for control in (core.document().sections[0].paragraphs.iter()).flat_map(|p| &p.controls) {
            match control {
                Control::Header(_) => count[0] += 1,
                Control::Footer(_) => count[1] += 1,
                _ => {}
            }
        }
        count
    };
    let texts = |core: &DocumentCore| -> Vec<String> {
        (core.document().sections[0].paragraphs.iter())
            .map(|p| p.text.clone())
            .collect()
    };
    for (start, end) in [
        ((0, 0), (0, 3)),
        ((0, 0), (0, 2)),
        ((0, 1), (0, 3)),
        ((0, 0), (1, 1)),
        ((0, 1), (1, 2)),
    ] {
        let mut core = blank(&["가나다", "라마"]);
        core.create_header_footer_native(0, true, 0).unwrap();
        core.create_header_footer_native(0, false, 0).unwrap();
        core.copy_selection_logical_native(0, start.0, start.1, end.0, end.1)
            .unwrap();
        let fragment = DocumentCore::from_bytes(&core.export_clipboard_native().unwrap()).unwrap();
        core.delete_range_logical_native(0, start.0, start.1, end.0, end.1)
            .unwrap();
        core.paste_internal_native(0, start.0, start.1).unwrap();
        let case = format!("{start:?}부터 {end:?}까지");
        assert_eq!(texts(&core), ["가나다", "라마"], "{case}");
        assert_eq!(count(&core), [1, 1], "{case}, 화면");
        for (format, doc) in reopened(&core) {
            assert_eq!(texts(&doc), ["가나다", "라마"], "{case}, {format}");
            assert_eq!(count(&doc), [1, 1], "{case}, {format}");
        }
        // 다른 문서에는 조각에 든 만큼 한 벌만 넘어간다.
        let mut other = blank(&["앞뒤"]);
        other.import_clipboard_native(fragment.document()).unwrap();
        other.paste_internal_native(0, 0, 1).unwrap();
        assert!(count(&other).iter().all(|&count| count <= 1), "{case}");
    }
}

#[test]
fn a_header_arrives_in_a_section_that_lacks_it() {
    // 구역마다 머리말의 (적용 쪽, 글)
    let headers = |core: &DocumentCore| -> Vec<Vec<(u8, String)>> {
        (core.document().sections.iter())
            .map(|section| {
                (section.paragraphs.iter())
                    .flat_map(|p| &p.controls)
                    .filter_map(|control| match control {
                        Control::Header(header) => {
                            Some((header.apply_to as u8, header.paragraphs[0].text.clone()))
                        }
                        _ => None,
                    })
                    .collect()
            })
            .collect()
    };
    let header = |apply_to: u8, text: &str| (apply_to, text.to_string());
    // 둘째 구역의 머리말이 없거나, 글이 다르거나, 적용 쪽이 다르다.
    for own in [None, Some((0, "둘째")), Some((1, "첫째"))] {
        let mut core = blank(&["가나다", "라마", "바사"]);
        core.split_section_native(0, 1, 2).unwrap();
        core.create_header_footer_native(0, true, 0).unwrap();
        core.insert_text_in_header_footer_native(0, true, 0, 0, 0, "첫째")
            .unwrap();
        let mut second = Vec::new();
        if let Some((apply_to, text)) = own {
            core.create_header_footer_native(1, true, apply_to).unwrap();
            core.insert_text_in_header_footer_native(1, true, apply_to, 0, 0, text)
                .unwrap();
            second.push(header(apply_to, text));
        }
        assert_eq!(headers(&core), [vec![header(0, "첫째")], second.clone()]);
        core.copy_selection_logical_native(0, 0, 0, 0, 3).unwrap();
        let last = core.document().sections[1].paragraphs.len() - 1;
        core.paste_internal_native(1, last, 1).unwrap();
        second.push(header(0, "첫째"));
        second.sort();
        let check = |doc: &DocumentCore, name: &str| {
            let mut got = headers(doc);
            got[1].sort();
            assert_eq!(got[0], [header(0, "첫째")], "{own:?}, {name}");
            assert_eq!(got[1], second, "{own:?}, {name}");
        };
        check(&core, "화면");
        for (format, doc) in reopened(&core) {
            check(&doc, format);
        }
        // 이제 둘째 구역에도 있으므로 다시 붙이면 늘지 않는다.
        core.paste_internal_native(1, last, 1).unwrap();
        check(&core, "다시 붙이기");
    }
}

fn is_header(control: &Control) -> bool {
    matches!(control, Control::Header(_))
}

/// 글이 `text`인 머리말. `table`이면 표도 든다.
fn header(text: &str, apply_to: u8, table: bool) -> Control {
    let mut core = blank(&["가"]);
    core.create_header_footer_native(0, true, apply_to).unwrap();
    core.insert_text_in_header_footer_native(0, true, apply_to, 0, 0, text)
        .unwrap();
    core.create_table_ex_native(0, 0, 1, 1, 1, true, None, None)
        .unwrap();
    let controls = &core.document().sections[0].paragraphs[0].controls;
    let mut header = controls.iter().find(|c| is_header(c)).unwrap().clone();
    if let (true, Control::Header(header)) = (table, &mut header) {
        let inner = controls.iter().find(|c| matches!(c, Control::Table(_)));
        let para = &mut header.paragraphs[0];
        para.controls.push(inner.unwrap().clone());
        para.ctrl_data_records.push(None);
        para.char_count += 8;
    }
    header
}

/// 문단마다 새 쪽이고, `marks`에 적은 머리말이 그 문단부터 적용되는 문서. `짝`은 짝수 쪽 머리말이다.
fn paged(marks: &[&str]) -> DocumentCore {
    let lines: Vec<String> = (0..marks.len()).map(|i| format!("글{i}")).collect();
    let mut core = blank(&lines.iter().map(String::as_str).collect::<Vec<_>>());
    let mut document = core.document().clone();
    document.sections[0].raw_stream = None;
    for (index, (para, mark)) in (document.sections[0].paragraphs.iter_mut().zip(marks)).enumerate()
    {
        if !mark.is_empty() {
            let text = mark.trim_end_matches('짝');
            let apply_to = u8::from(text != *mark);
            para.controls.push(header(text, apply_to, false));
            para.ctrl_data_records.resize(para.controls.len(), None);
            para.char_count += 8;
        }
        if index > 0 {
            para.column_type = rhwp::model::paragraph::ColumnBreakType::Page;
            para.raw_break_type = 4;
        }
    }
    core.set_document(document);
    core
}

/// 쪽마다 보이는 머리말
fn shown(core: &DocumentCore) -> String {
    (0..core.page_count())
        .map(|page| {
            let svg = core.render_page_svg_native(page).unwrap();
            let marks = ["甲", "乙"].into_iter().filter(|mark| svg.contains(mark));
            marks.collect::<String>()
        })
        .collect::<Vec<_>>()
        .join("/")
}

#[test]
fn pages_cut_or_copied_keep_the_headers_they_showed() {
    for (marks, before, start, end, at, after) in [
        // 오려 제자리에 붙인다.
        (
            &["甲", "", "乙", "", "甲", "", ""][..],
            "甲/甲/乙/乙/甲/甲/甲",
            1,
            5,
            None,
            "甲/甲/乙/乙/甲/甲/甲",
        ),
        (
            &["甲", "", "乙", "甲", ""],
            "甲/甲/乙/甲/甲",
            1,
            4,
            None,
            "甲/甲/乙/甲/甲",
        ),
        // 양쪽 머리말은 앞의 짝수 쪽 머리말을 닫는다.
        (
            &["甲", "乙짝", "", "甲", "", ""],
            "甲/乙/甲/甲/甲/甲",
            1,
            4,
            None,
            "甲/乙/甲/甲/甲/甲",
        ),
        // 복사해 뒤에 붙인다.
        (
            &["甲", "", "乙", "", ""],
            "甲/甲/乙/乙/乙",
            0,
            3,
            Some(4),
            "甲/甲/乙/乙/甲/甲/乙/乙",
        ),
    ] {
        let mut core = paged(marks);
        assert_eq!(shown(&core), before);
        core.copy_selection_logical_native(0, start, 0, end, 1)
            .unwrap();
        if at.is_none() {
            core.delete_range_logical_native(0, start, 0, end, 1)
                .unwrap();
        }
        core.paste_internal_logical_native(0, at.unwrap_or(start), 0)
            .unwrap();
        assert_eq!(shown(&core), after, "{marks:?}, 화면");
        for (format, doc) in reopened(&core) {
            assert_eq!(shown(&doc), after, "{marks:?}, {format}");
        }
    }
}

/// 붙인 머리말의 개체는 번호를 새로 받는다. 번호만 다른 머리말은 같은 머리말이다.
#[test]
fn a_header_with_a_table_arrives_once() {
    let mut core = blank(&["가나다", "라마", "바사"]);
    core.split_section_native(0, 1, 2).unwrap();
    let mut document = core.document().clone();
    let para = &mut document.sections[0].paragraphs[0];
    para.controls.push(header("甲", 0, true));
    para.ctrl_data_records.resize(para.controls.len(), None);
    para.char_count += 8;
    document.sections[0].raw_stream = None;
    core.set_document(document);
    let last = core.document().sections[1].paragraphs.len() - 1;
    for _ in 0..2 {
        core.copy_selection_logical_native(0, 0, 0, 0, 3).unwrap();
        core.paste_internal_native(1, last, 1).unwrap();
    }
    let count = |core: &DocumentCore| {
        (core.document().sections[1].paragraphs.iter())
            .flat_map(|p| &p.controls)
            .filter(|c| is_header(c))
            .count()
    };
    assert_eq!(count(&core), 1);
    for (format, doc) in reopened(&core) {
        assert_eq!(count(&doc), 1, "{format}");
    }
}

/// 변경 기록이 든 머리말도 한 벌이다.
#[test]
fn a_header_with_a_change_record_stays_single() {
    let mut core = blank(&["가나다", "라마"]);
    core.create_header_footer_native(0, true, 0).unwrap();
    core.insert_text_in_header_footer_native(0, true, 0, 0, 0, "머리글")
        .unwrap();
    let controls = &core.document().sections[0].paragraphs[0].controls;
    let path = [(controls.iter().position(is_header).unwrap(), 0, 0)];
    core.record_text_edit(0, 0, &path, 1, 1, "새", "김", "2026-12-24T00:00:00Z", true)
        .unwrap();
    let docs = reopened(&core);
    for (name, mut doc) in std::iter::once(("화면", core)).chain(docs) {
        doc.copy_selection_logical_native(0, 0, 0, 0, 3).unwrap();
        doc.delete_range_logical_native(0, 0, 0, 0, 3).unwrap();
        doc.paste_internal_logical_native(0, 0, 0).unwrap();
        let headers = (doc.document().sections[0].paragraphs.iter())
            .flat_map(|p| &p.controls)
            .filter(|c| is_header(c));
        assert_eq!(headers.count(), 1, "{name}");
    }
}

/// 조각에서 머리말이 빠져 글만 남아도 개체 뒤 캐럿 자리에 붙고, 캐럿은 붙인 글 뒤에 선다.
#[test]
fn a_piece_that_loses_its_header_lands_at_the_caret() {
    for note in [false, true] {
        for header in [false, true] {
            let mut core = blank(&["가나다", "라마바사"]);
            if header {
                core.create_header_footer_native(0, true, 0).unwrap();
            }
            if note {
                core.insert_footnote_native(0, 1, 1).unwrap();
            } else {
                core.insert_equation_native(0, 1, 1, "x", 1000, 0).unwrap();
            }
            core.copy_selection_logical_native(0, 0, 0, 0, 3).unwrap();
            let pasted: serde_json::Value =
                serde_json::from_str(&core.paste_internal_logical_native(0, 1, 2).unwrap())
                    .unwrap();
            let case = format!("각주 {note}, 머리말 {header}");
            assert_eq!(pasted["charOffset"], 4, "{case}");
            for (name, doc) in [("화면", core.document().clone())]
                .into_iter()
                .chain(reopened(&core).map(|(name, doc)| (name, doc.document().clone())))
            {
                let para = &doc.sections[0].paragraphs[1];
                assert_eq!(para.text, "라가나다마바사", "{case}, {name}");
                assert_eq!(para.control_text_positions(), [1], "{case}, {name}");
            }
        }
    }
}
