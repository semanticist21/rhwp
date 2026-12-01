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
