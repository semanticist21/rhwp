//! 관계형. 누름틀 문단의 찾아 바꾸기는 바꾼 글 앞뒤의 누름틀 경계·개체 자리를 지킨다.
//! 기준: 지운 글자 앞 슬롯은 새 글 앞에, 지운 글자 뒤 슬롯은 새 글 뒤에 남고, 새 글은 첫 지운
//! 글자의 누름틀 소속을 잇는다. HWP·HWPX로 저장해 다시 열어도 그대로다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;

/// (글, 논리 컨트롤 자리(구역·단 정의 0, 0 포함), (시작, 끝, 값) 누름틀 목록)
type Snapshot = (String, Vec<usize>, Vec<(u64, u64, String)>);

fn snapshot(core: &DocumentCore) -> Snapshot {
    let p = &core.document().sections[0].paragraphs[0];
    let fields: Vec<serde_json::Value> = serde_json::from_str(&core.get_field_list_json()).unwrap();
    let fields = fields
        .iter()
        .map(|f| {
            (
                f["startCharIdx"].as_u64().unwrap(),
                f["endCharIdx"].as_u64().unwrap(),
                f["value"].as_str().unwrap().to_owned(),
            )
        })
        .collect();
    (p.text.clone(), p.logical_control_positions(), fields)
}

fn assert_roundtrip(core: &DocumentCore, expected: &Snapshot) {
    assert_eq!(&snapshot(core), expected, "바꾼 직후");
    for (name, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(&snapshot(&reopened), expected, "{name} 다시 열기");
    }
}

fn doc(text: &str) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, text).unwrap();
    core
}

fn field(core: &mut DocumentCore, at: usize, value: &str) {
    let json = core
        .insert_click_here_field_at(0, 0, at, "안내", "", "", true)
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    if !value.is_empty() {
        core.set_field_value_by_id(v["fieldId"].as_u64().unwrap() as u32, value)
            .unwrap();
    }
    core.clear_active_field();
}

/// `앞[]AB 뒤`의 `AB`(빈 누름틀 바로 뒤)를 바꿔도 빈 누름틀은 새 글 앞에 비어 남는다.
#[test]
fn replace_right_after_empty_field_keeps_it_empty_before() {
    let mut core = doc("앞AB 뒤");
    field(&mut core, 1, "");
    core.replace_text_native(0, 0, 1, 2, "XYZ").unwrap();
    assert_roundtrip(
        &core,
        &(
            "앞XYZ 뒤".into(),
            vec![0, 0, 1],
            vec![(1, 1, String::new())],
        ),
    );
}

/// `앞AB[] 뒤`의 `AB`(빈 누름틀 바로 앞)를 바꾸면 빈 누름틀은 새 글 뒤에 남는다.
#[test]
fn replace_right_before_empty_field_keeps_it_after() {
    let mut core = doc("앞AB 뒤");
    field(&mut core, 3, "");
    core.replace_text_native(0, 0, 1, 2, "XYZ").unwrap();
    assert_roundtrip(
        &core,
        &(
            "앞XYZ 뒤".into(),
            vec![0, 0, 4],
            vec![(4, 4, String::new())],
        ),
    );
}

/// 누름틀 시작을 걸친 결과 `a[bc]d`의 `ab`는 누름틀 밖 새 글이 되고 누름틀은 `c`만 남는다.
#[test]
fn replace_across_field_start_keeps_new_text_outside() {
    let mut core = doc("ad");
    field(&mut core, 1, "bc");
    assert_eq!(snapshot(&core).2, vec![(1, 3, "bc".into())]);
    core.replace_text_native(0, 0, 0, 2, "XYZ").unwrap();
    assert_roundtrip(
        &core,
        &("XYZcd".into(), vec![0, 0, 3], vec![(3, 4, "c".into())]),
    );
}

/// 누름틀 끝을 걸친 결과 `a[bc]d`의 `cd`는 첫 글자 `c`의 누름틀에 든다.
#[test]
fn replace_across_field_end_keeps_new_text_inside() {
    let mut core = doc("ad");
    field(&mut core, 1, "bc");
    core.replace_text_native(0, 0, 2, 2, "XYZ").unwrap();
    assert_roundtrip(
        &core,
        &("abXYZ".into(), vec![0, 0, 1], vec![(1, 5, "bXYZ".into())]),
    );
}

/// 떠 있는 도형과 빈 누름틀이 결과 앞에 맞붙어도 도형·누름틀 자리를 지킨다.
#[test]
fn replace_after_floating_shape_and_empty_field_keeps_both_before() {
    let mut core = doc("앞 A tail");
    core.create_shape_control_native(
        0,
        0,
        2,
        6000,
        3000,
        0,
        0,
        false,
        "InFrontOfText",
        "rectangle",
        false,
        false,
        &[],
    )
    .unwrap();
    field(&mut core, 2, "");
    let before = snapshot(&core);
    core.replace_text_native(0, 0, 2, 1, "YZ").unwrap();
    assert_roundtrip(&core, &("앞 YZ tail".into(), before.1, before.2));
}

/// 앞 슬롯(각주 둘·빈 누름틀)이 모인 문단 첫 글자를 서로 다른 UTF-16 길이의 글로 바꿔도 뒤 글자 모양이 그대로다.
#[test]
fn replace_with_different_utf16_length_keeps_tail_char_shapes() {
    let mut core = doc("🦦B tail");
    core.apply_char_format_native(0, 0, 0, 8, r#"{"fontSize":2400}"#)
        .unwrap();
    core.apply_char_format_native(0, 0, 0, 1, r#"{"fontSize":1800,"bold":true}"#)
        .unwrap();
    core.insert_footnote_native(0, 0, 0).unwrap();
    core.insert_footnote_native(0, 0, 0).unwrap();
    field(&mut core, 0, "");
    field(&mut core, 2, "");
    let ids = |core: &DocumentCore| {
        let p = &core.document().sections[0].paragraphs[0];
        (0..p.text.chars().count())
            .map(|i| p.char_shape_id_at(i).unwrap())
            .collect::<Vec<_>>()
    };
    let before = ids(&core);
    core.replace_text_native(0, 0, 0, 2, "전🦦").unwrap();
    let after = ids(&core);
    assert_eq!(after[2..], before[2..], "뒤 글자 모양");
    assert_eq!(after[0], before[0]);
}
