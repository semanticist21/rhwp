//! 관계형. 누름틀이 있는 문단에 각주·누름틀이 든 조각을 붙여도 기존 누름틀 범위를 지킨다.
//! 기준: 붙인 자리 앞뒤 누름틀의 값과 범위가 그대로이고, HWP·HWPX로 저장해 다시 열어도 같다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;

/// 문단마다 (글, (이름, 값, 시작, 끝) 누름틀 목록)
type Snapshot = Vec<(String, Vec<(String, String, u64, u64)>)>;

fn snapshot(core: &DocumentCore) -> Snapshot {
    let fields: Vec<serde_json::Value> = serde_json::from_str(&core.get_field_list_json()).unwrap();
    core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .map(|(pi, p)| {
            let mut list: Vec<_> = fields
                .iter()
                .filter(|f| f["location"]["paraIndex"].as_u64() == Some(pi as u64))
                .map(|f| {
                    (
                        f["name"].as_str().unwrap().to_owned(),
                        f["value"].as_str().unwrap().to_owned(),
                        f["startCharIdx"].as_u64().unwrap(),
                        f["endCharIdx"].as_u64().unwrap(),
                    )
                })
                .collect();
            list.sort();
            (p.text.clone(), list)
        })
        .collect()
}

fn field(core: &mut DocumentCore, para: usize, at: usize, name: &str, value: &str) {
    let json = core
        .insert_click_here_field_at(0, para, at, name, "", name, true)
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    core.set_field_value_by_id(v["fieldId"].as_u64().unwrap() as u32, value)
        .unwrap();
    core.clear_active_field();
}

fn doc() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "원본각주").unwrap();
    core.split_paragraph_native(0, 0, 4, None).unwrap();
    core.insert_footnote_native(0, 0, 2).unwrap();
    core.insert_text_native(0, 1, 0, "앞뒤끝").unwrap();
    field(&mut core, 1, 1, "대상", "AB");
    core
}

fn paste_and_check(core: &mut DocumentCore, logical: usize, value: &str) {
    let before = snapshot(core);
    let result = core.paste_internal_logical_native(0, 1, logical).unwrap();
    assert!(result.contains("\"ok\":true"), "{result}");
    let after = snapshot(core);
    let target = after
        .iter()
        .flat_map(|(_, fields)| fields)
        .find(|f| f.0 == "대상")
        .expect("대상 누름틀");
    assert_eq!(
        target.1, value,
        "대상 누름틀 값: {after:?} (붙이기 전 {before:?})"
    );
    for (name, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(snapshot(&reopened), after, "{name} 다시 열기");
    }
}

#[test]
fn pasting_a_footnote_fragment_around_and_inside_a_field_keeps_it() {
    for logical in [0, 1, 2, 3, 4, 5] {
        let mut core = doc();
        core.copy_selection_native(0, 0, 0, 0, 4).unwrap();
        // 누름틀 안에 붙이면 붙인 각주 조각도 그 누름틀에 든다.
        let value = if logical == 2 { "A원본각주B" } else { "AB" };
        paste_and_check(&mut core, logical, value);
    }
}

#[test]
fn pasting_a_field_fragment_into_a_field_paragraph_keeps_both() {
    let mut core = doc();
    field(&mut core, 0, 0, "원본", "XY");
    core.copy_selection_native(0, 0, 0, 0, 3).unwrap();
    paste_and_check(&mut core, 4, "AB");
    let names: Vec<String> = snapshot(&core)
        .into_iter()
        .flat_map(|(_, f)| f.into_iter().map(|f| f.0))
        .collect();
    assert_eq!(
        names.iter().filter(|n| *n == "원본").count(),
        2,
        "{names:?}"
    );
}

/// 두 문단 조각(각주 포함)을 누름틀 바로 옆에 붙이면 누름틀은 그대로이고, 누름틀 안에 붙이면 한컴처럼
/// 누름틀이 붙인 문단 나누기를 품고 두 문단에 걸친다. HWP·HWPX로 저장해 다시 열어도 같다.
#[test]
fn pasting_a_two_paragraph_fragment_keeps_the_field_in_a_valid_range() {
    for (logical, expected) in [
        (1usize, ("값값", 3u64, 2u64, 4u64)),
        (2, ("값가나다마바값", 2, 1, 5)),
        (3, ("값값", 2, 1, 3)),
        (4, ("값값", 2, 1, 3)),
    ] {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가나다").unwrap();
        core.split_paragraph_native(0, 0, 3, None).unwrap();
        core.insert_text_native(0, 1, 0, "마바사").unwrap();
        core.split_paragraph_native(0, 1, 3, None).unwrap();
        core.insert_footnote_native(0, 0, 1).unwrap();
        core.insert_text_native(0, 2, 0, "앞뒤끝").unwrap();
        field(&mut core, 2, 1, "대상", "값값");
        // 첫 문단 전체(각주 포함)와 둘째 문단 `마바`.
        core.copy_selection_native(0, 0, 0, 1, 2).unwrap();
        let result = core.paste_internal_logical_native(0, 2, logical).unwrap();
        assert!(result.contains("\"ok\":true"), "{result}");
        let summary = |core: &DocumentCore| -> Vec<(String, u64, u64, u64)> {
            let fields: Vec<serde_json::Value> =
                serde_json::from_str(&core.get_field_list_json()).unwrap();
            fields
                .iter()
                .map(|f| {
                    (
                        f["value"].as_str().unwrap().to_owned(),
                        f["location"]["paraIndex"].as_u64().unwrap(),
                        f["startCharIdx"].as_u64().unwrap(),
                        f["endCharIdx"].as_u64().unwrap(),
                    )
                })
                .collect()
        };
        let after = summary(&core);
        let (value, para, start, end) = expected;
        assert_eq!(
            after,
            vec![(value.to_owned(), para, start, end)],
            "붙인 자리 {logical}"
        );
        for (name, bytes) in [
            ("HWP", core.export_hwp_native().unwrap()),
            ("HWPX", core.export_hwpx_native().unwrap()),
        ] {
            let reopened = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(summary(&reopened), after, "{name} 다시 열기");
        }
    }
}

/// 다른 앱의 서식 글 두 문단을 누름틀 앞·안·뒤에 붙인 모양은 한컴 2024(13.0.0.4132, 2027-01-02, HWPML
/// `insertfile`)와 같다. 안에 붙이면 누름틀이 두 문단에 걸치고, 뒤 글의 책갈피는 그 글을 따라간다.
#[test]
fn pasting_two_html_paragraphs_around_a_field_matches_hancom() {
    for (value, at, texts, expected) in [
        ("xyz", 2usize, ["AB가나", "다라xyzCD"], ("xyz", 1u64, 2u64)),
        ("xyz", 3, ["ABx가나", "다라yzCD"], ("x가나다라yz", 0, 2)),
        ("xyz", 5, ["ABxyz가나", "다라CD"], ("xyz", 0, 2)),
        ("", 2, ["AB가나", "다라CD"], ("", 1, 2)),
    ] {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "ABCD").unwrap();
        field(&mut core, 0, 2, "대상", value);
        core.add_bookmark_native(0, 0, 3 + value.chars().count(), "책")
            .unwrap();
        core.paste_html_native(0, 0, at, "<p><b>가나</b></p><p>다라</p>")
            .unwrap();
        let check = |core: &DocumentCore, name: &str| {
            let paragraphs = &core.document().sections[0].paragraphs;
            let got: Vec<&str> = paragraphs.iter().map(|p| p.text.as_str()).collect();
            assert_eq!(got, texts, "{name} {value:?} {at}");
            let fields: Vec<serde_json::Value> =
                serde_json::from_str(&core.get_field_list_json()).unwrap();
            assert_eq!(fields.len(), 1, "{name} {value:?} {at}");
            let f = &fields[0];
            assert_eq!(
                (
                    f["value"].as_str().unwrap(),
                    f["location"]["paraIndex"].as_u64().unwrap(),
                    f["startCharIdx"].as_u64().unwrap(),
                ),
                expected,
                "{name} {value:?} {at}"
            );
            assert!(
                paragraphs[1]
                    .controls
                    .iter()
                    .any(|c| matches!(c, rhwp::model::control::Control::Bookmark(_))),
                "{name} {value:?} {at}: 책갈피"
            );
        };
        check(&core, "편집");
        for (name, bytes) in [
            ("HWP", core.export_hwp_native().unwrap()),
            ("HWPX", core.export_hwpx_native().unwrap()),
        ] {
            check(&DocumentCore::from_bytes(&bytes).unwrap(), name);
        }
    }
}

/// 캐럿이 누름틀 안에 섰으면 처음·끝·빈 누름틀에서도 한컴 2024(13.0.0.4132, 2027-01-02)처럼 누름틀이 문단
/// 나누기를 품는다. 이어 친 글도 누름틀에 들고, 문단을 다시 합치면 한 문단 누름틀로 돌아온다.
#[test]
fn breaks_at_the_edge_of_the_field_holding_the_caret_stay_inside_it() {
    type Edit = fn(&mut DocumentCore, usize);
    let enter: Edit = |core, at| {
        core.split_paragraph_native(0, 0, at, None).unwrap();
    };
    let html: Edit = |core, at| {
        core.paste_html_native(0, 0, at, "<p>가나</p><p>다라</p>")
            .unwrap();
    };
    let table: Edit = |core, at| {
        core.paste_html_native(0, 0, at, "<table><tr><td>표</td></tr></table>")
            .unwrap();
    };
    let fragment: Edit = |core, at| {
        core.copy_selection_native(0, 1, 0, 2, 2).unwrap();
        core.paste_internal_logical_native(0, 0, at).unwrap();
    };
    for (name, edit, value, at, texts, typed, held) in [
        (
            "Enter 처음",
            enter,
            "xyz",
            2usize,
            vec!["AB", "xyzCD"],
            0usize,
            "Txyz",
        ),
        ("Enter 끝", enter, "xyz", 5, vec!["ABxyz", "CD"], 0, "xyzT"),
        ("Enter 빈", enter, "", 2, vec!["AB", "CD"], 0, "T"),
        (
            "HTML 처음",
            html,
            "xyz",
            2,
            vec!["AB가나", "다라xyzCD"],
            2,
            "가나다라Txyz",
        ),
        (
            "HTML 끝",
            html,
            "xyz",
            5,
            vec!["ABxyz가나", "다라CD"],
            2,
            "xyz가나다라T",
        ),
        (
            "HTML 빈",
            html,
            "",
            2,
            vec!["AB가나", "다라CD"],
            2,
            "가나다라T",
        ),
        (
            "조각 빈",
            fragment,
            "",
            2,
            vec!["AB가나", "다라CD"],
            2,
            "가나다라T",
        ),
        ("표 빈", table, "", 2, vec!["AB", "", "CD"], 0, "T"),
    ] {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "ABCD").unwrap();
        core.split_paragraph_native(0, 0, 4, None).unwrap();
        core.insert_text_native(0, 1, 0, "가나").unwrap();
        core.split_paragraph_native(0, 1, 2, None).unwrap();
        core.insert_text_native(0, 2, 0, "다라").unwrap();
        field(&mut core, 0, 2, "대상", value);
        let value_of = |core: &DocumentCore, label: &str| {
            let fields: Vec<serde_json::Value> =
                serde_json::from_str(&core.get_field_list_json()).unwrap();
            assert_eq!(fields.len(), 1, "{label}");
            (
                fields[0]["location"]["paraIndex"].as_u64().unwrap(),
                fields[0]["value"].as_str().unwrap().to_owned(),
            )
        };
        assert!(core.set_active_field(0, 0, at), "{name}");
        edit(&mut core, at);
        let got: Vec<String> = core.document().sections[0].paragraphs[..texts.len()]
            .iter()
            .map(|p| p.text.clone())
            .collect();
        assert_eq!(got, texts, "{name}");
        let last = texts.len() - 1;
        core.clear_active_field();
        core.insert_text_native(0, last, typed, "T").unwrap();
        assert_eq!(value_of(&core, name), (0, held.to_owned()), "{name}");
        for (format, bytes) in [
            ("HWP", core.export_hwp_native().unwrap()),
            ("HWPX", core.export_hwpx_native().unwrap()),
        ] {
            let reopened = DocumentCore::from_bytes(&bytes).unwrap();
            let label = format!("{name} {format}");
            assert_eq!(value_of(&reopened, &label), (0, held.to_owned()), "{label}");
        }
        for para in (1..=last).rev() {
            core.merge_paragraph_native(0, para).unwrap();
        }
        assert_eq!(value_of(&core, name), (0, held.to_owned()), "{name} 합치기");
        assert!(
            core.document().sections[0].paragraphs[0]
                .orphan_field_ends
                .is_empty(),
            "{name} 합치기"
        );
    }
}

/// 표 칸·각주·머리말의 빈 누름틀도 안에서 친 Enter를 품는다.
#[test]
fn enter_inside_an_empty_field_stays_inside_it_in_every_area() {
    let halves = |paras: &[rhwp::model::paragraph::Paragraph], name: &str| {
        assert_eq!(
            (
                paras[0].controls.len(),
                paras[0].field_ranges.len(),
                paras[0].orphan_field_ends.len(),
                paras[1].controls.len(),
                paras[1].orphan_field_ends.len(),
            ),
            (1, 0, 0, 0, 1),
            "{name}"
        );
    };
    let blank = || {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core
    };
    use rhwp::model::control::Control;

    let mut core = blank();
    let made: serde_json::Value =
        serde_json::from_str(&core.create_table_native(0, 0, 0, 1, 1).unwrap()).unwrap();
    let (host, control) = (
        made["paraIdx"].as_u64().unwrap() as usize,
        made["controlIdx"].as_u64().unwrap() as usize,
    );
    let path = [(control, 0, 0)];
    core.insert_click_here_field_at_by_path(0, host, &path, 0, "안내", "", "칸", true)
        .unwrap();
    assert!(core.set_active_field_by_path(0, host, &path, 0));
    core.split_paragraph_in_cell_by_path(0, host, &path, 0, None)
        .unwrap();
    let Control::Table(table) = &core.document().sections[0].paragraphs[host].controls[control]
    else {
        panic!("표")
    };
    halves(&table.cells[0].paragraphs, "표 칸");

    let mut core = blank();
    core.insert_footnote_native(0, 0, 0).unwrap();
    let note = core.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .position(|c| matches!(c, Control::Footnote(_)))
        .unwrap();
    let path = [(note, 0, 0)];
    core.insert_click_here_field_at_by_path(0, 0, &path, 0, "안내", "", "주석", true)
        .unwrap();
    assert!(core.set_active_field_by_path(0, 0, &path, 0));
    core.split_paragraph_in_footnote_native(0, 0, note, 0, 0, None)
        .unwrap();
    let Control::Footnote(note) = &core.document().sections[0].paragraphs[0].controls[note] else {
        unreachable!()
    };
    let paras = &note.paragraphs;
    assert_eq!(
        (
            paras[0].orphan_field_ends.len(),
            paras[1].orphan_field_ends.len()
        ),
        (0, 1),
        "각주"
    );

    let mut core = blank();
    core.create_header_footer_native(0, true, 0).unwrap();
    let info: serde_json::Value =
        serde_json::from_str(&core.get_header_footer_native(0, true, 0).unwrap()).unwrap();
    let host = info["paraIndex"].as_u64().unwrap() as usize;
    let header = info["controlIndex"].as_u64().unwrap() as usize;
    let path = [(header, 0, 0)];
    core.insert_click_here_field_at_by_path(0, host, &path, 0, "안내", "", "머리말", true)
        .unwrap();
    assert!(core.set_active_field_by_path(0, host, &path, 0));
    core.split_paragraph_in_header_footer_native(0, true, 0, 0, 0, None)
        .unwrap();
    let Control::Header(header) = &core.document().sections[0].paragraphs[host].controls[header]
    else {
        unreachable!()
    };
    halves(&header.paragraphs, "머리말");
}
