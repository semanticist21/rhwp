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
