//! 관계형. 떠 있는 개체가 있는 문단에 떠 있는 개체를 붙이면 문단을 나누지 않고 캐럿 자리에 둔다.
//! 기준: 문단 수·기존 개체의 자리·위치가 그대로이고 새 개체가 캐럿 글자 자리에 붙으며,
//! HWP·HWPX로 저장해 다시 열어도 같다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

/// (문단 수, 첫 문단 글, 도형의 (글자 자리, 가로 위치) 목록)
fn snapshot(core: &DocumentCore) -> (usize, String, Vec<(usize, i32)>) {
    let section = &core.document().sections[0];
    let p = &section.paragraphs[0];
    let positions = p.control_text_positions();
    let shapes = p
        .controls
        .iter()
        .enumerate()
        .filter_map(|(ci, c)| match c {
            Control::Shape(s) => Some((positions[ci], s.common().horizontal_offset as i32)),
            _ => None,
        })
        .collect();
    (section.paragraphs.len(), p.text.clone(), shapes)
}

#[test]
fn floating_object_pastes_into_its_caret_paragraph_without_splitting() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "앞쪽 뒤쪽").unwrap();
    core.create_shape_control_native(
        0,
        0,
        1,
        6000,
        3000,
        0,
        0,
        false,
        "Square",
        "rectangle",
        false,
        false,
        &[],
    )
    .unwrap();
    let before = snapshot(&core);
    assert_eq!(before.0, 1, "도형이 같은 문단에 든다: {before:?}");
    assert_eq!(before.2.len(), 1);
    let ci = core.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .position(|c| matches!(c, Control::Shape(_)))
        .unwrap();
    core.copy_control_native(0, 0, &[], ci).unwrap();
    let result = core.paste_control_in_place_native(0, 0, 3).unwrap();
    assert!(result.contains("\"ok\":true"), "{result}");
    let after = snapshot(&core);
    assert_eq!(after.0, 1, "문단을 나누지 않는다");
    assert_eq!(after.1, "앞쪽 뒤쪽");
    assert_eq!(after.2.len(), 2);
    assert_eq!(after.2[0], before.2[0], "기존 도형 자리");
    assert_eq!(after.2[1].0, 3, "새 도형은 캐럿 글자 자리에 붙는다");
    assert!(after.2[1].1 > before.2[0].1, "겹치지 않게 비켜 둔다");
    for (name, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(snapshot(&reopened), after, "{name} 다시 열기");
    }
}

#[test]
fn inline_object_pastes_in_place_as_a_character_slot() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "앞뒤").unwrap();
    core.create_shape_control_native(
        0,
        0,
        1,
        3000,
        3000,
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
    let ci = core.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .position(|c| matches!(c, Control::Shape(_)))
        .unwrap();
    core.copy_control_native(0, 0, &[], ci).unwrap();
    let result = core.paste_control_in_place_native(0, 0, 0).unwrap();
    assert!(result.contains("\"inline\":true"), "{result}");
    let after = snapshot(&core);
    assert_eq!(after.0, 1);
    assert_eq!(
        after.2.iter().map(|s| s.0).collect::<Vec<_>>(),
        vec![0, 1],
        "새 글자처럼 취급한 도형은 문단 처음 칸에 든다"
    );
    for (name, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(snapshot(&reopened), after, "{name} 다시 열기");
    }
}
