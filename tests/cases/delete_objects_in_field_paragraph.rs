//! 관계형. 누름틀이 있는 문단에서 각주·개체가 든 범위를 한 번에 지운다.
//! 기준: 고른 개체와 글만 사라지고 누름틀 값·범위가 남으며, HWP·HWPX로 저장해 다시 열어도 같다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

/// (첫 문단 글, 각주·도형 수, (값, 시작, 끝) 누름틀 목록)
fn snapshot(core: &DocumentCore) -> (String, usize, Vec<(String, u64, u64)>) {
    let p = &core.document().sections[0].paragraphs[0];
    let objects = p
        .controls
        .iter()
        .filter(|c| matches!(c, Control::Footnote(_) | Control::Shape(_)))
        .count();
    let fields: Vec<serde_json::Value> = serde_json::from_str(&core.get_field_list_json()).unwrap();
    let fields = fields
        .iter()
        .map(|f| {
            (
                f["value"].as_str().unwrap().to_owned(),
                f["startCharIdx"].as_u64().unwrap(),
                f["endCharIdx"].as_u64().unwrap(),
            )
        })
        .collect();
    (p.text.clone(), objects, fields)
}

fn doc() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "앞쪽 중간 뒤쪽").unwrap();
    let json = core
        .insert_click_here_field_at(0, 0, 3, "안내", "", "", true)
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    core.set_field_value_by_id(v["fieldId"].as_u64().unwrap() as u32, "값값")
        .unwrap();
    core.clear_active_field();
    // 앞쪽 값값중간 뒤쪽: 각주는 `뒤` 앞(8), 글자처럼 취급한 도형은 `쪽` 앞(9).
    core.insert_footnote_native(0, 0, 8).unwrap();
    core.create_shape_control_native(
        0,
        0,
        9,
        2400,
        1200,
        0,
        0,
        true,
        "Square",
        "rectangle",
        false,
        false,
        &[],
    )
    .unwrap();
    core
}

fn check(core: &DocumentCore, expected: &(String, usize, Vec<(String, u64, u64)>)) {
    assert_eq!(&snapshot(core), expected, "지운 직후");
    for (name, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(&snapshot(&reopened), expected, "{name} 다시 열기");
    }
}

#[test]
fn deleting_a_range_with_a_footnote_and_a_shape_keeps_the_field() {
    let mut core = doc();
    assert_eq!(
        snapshot(&core),
        ("앞쪽 값값중간 뒤쪽".into(), 2, vec![("값값".into(), 3, 5)])
    );
    // 논리 자리: 각주 8, `뒤` 9, 도형 10, `쪽` 11.
    core.delete_range_logical_native(0, 0, 8, 0, 11).unwrap();
    check(
        &core,
        &("앞쪽 값값중간 쪽".into(), 0, vec![("값값".into(), 3, 5)]),
    );
}

#[test]
fn deleting_across_paragraphs_from_a_field_paragraph_keeps_the_field() {
    let mut core = doc();
    core.split_paragraph_native(0, 0, 12, None).unwrap();
    core.insert_text_native(0, 1, 0, "다음").unwrap();
    // 첫 문단의 각주부터 다음 문단 `다` 까지 지운다.
    core.delete_range_logical_native(0, 0, 8, 1, 1).unwrap();
    check(
        &core,
        &("앞쪽 값값중간 음".into(), 0, vec![("값값".into(), 3, 5)]),
    );
}
