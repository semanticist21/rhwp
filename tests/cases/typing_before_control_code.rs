//! 한컴 12.30은 ⌃F11로 새 번호·머리말 같은 조판 부호 앞에 멈춘 캐럿에서 친 글을 부호 앞에 둔다(HWP·HWPX).
//! 화살표로 온 캐럿에서 친 글은 부호 뒤에 든다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

fn position(core: &DocumentCore, para: usize, find: fn(&Control) -> bool) -> (String, usize) {
    let para = &core.document().sections[0].paragraphs[para];
    let index = para.controls.iter().position(find).unwrap();
    (para.text.clone(), para.control_text_positions()[index])
}

#[test]
fn text_typed_before_a_control_code_pushes_the_code_back() {
    let is_number = |c: &Control| matches!(c, Control::NewNumber(_));
    let is_header = |c: &Control| matches!(c, Control::Header(_));
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "가나다라").unwrap();
    core.insert_new_number_native(0, 0, 2, 5).unwrap();
    core.create_header_footer_native(0, true, 0).unwrap();
    let index = |core: &DocumentCore, find: fn(&Control) -> bool| {
        core.document().sections[0].paragraphs[0]
            .controls
            .iter()
            .position(find)
            .unwrap()
    };
    for text in ["1", "2"] {
        let control = index(&core, is_number);
        core.insert_text_before_control_native(0, 0, control, text)
            .unwrap();
    }
    assert_eq!(position(&core, 0, is_number), ("가나12다라".into(), 4));
    // 일반 입력은 같은 자리의 부호 뒤에 든다.
    core.insert_text_native(0, 0, 4, "3").unwrap();
    assert_eq!(position(&core, 0, is_number), ("가나123다라".into(), 4));
    // 문단 첫 자리의 머리말도 글 뒤로 밀린다. 구역·단 정의는 맨 앞에 남는다.
    let control = index(&core, is_header);
    let (_, at) = position(&core, 0, is_header);
    core.insert_text_before_control_native(0, 0, control, "머")
        .unwrap();
    assert_eq!(position(&core, 0, is_header).1, at + 1);
    assert_eq!(
        position(&core, 0, |c| matches!(c, Control::SectionDef(_))).1,
        0
    );
    assert!(core
        .insert_text_before_control_native(0, 0, 99, "x")
        .is_err());
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let saved = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(
            position(&saved, 0, is_number),
            position(&core, 0, is_number)
        );
        assert_eq!(
            position(&saved, 0, is_header),
            position(&core, 0, is_header)
        );
    }
}

#[test]
fn enter_before_a_page_code_moves_the_code_with_the_following_text() {
    let is_number = |c: &Control| matches!(c, Control::NewNumber(_));
    let split = |at: usize| {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가나다라").unwrap();
        core.insert_new_number_native(0, 0, 2, 5).unwrap();
        core.split_paragraph_native(0, 0, at, None).unwrap();
        core
    };
    let core = split(1);
    assert_eq!(position(&core, 1, is_number), ("나다라".into(), 1));
    assert!(!core.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .any(is_number));
    // 나누는 자리에 걸린 부호는 캐럿 앞이라 앞 문단에 남는다.
    assert_eq!(position(&split(2), 0, is_number), ("가나".into(), 2));
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let saved = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(position(&saved, 1, is_number), ("나다라".into(), 1));
    }
}

#[test]
fn enter_keeps_the_header_with_the_section_definition() {
    let is_header = |c: &Control| matches!(c, Control::Header(_));
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "가나").unwrap();
    core.create_header_footer_native(0, true, 0).unwrap();
    core.split_paragraph_native(0, 0, 1, None).unwrap();
    let header = |para: usize| {
        core.document().sections[0].paragraphs[para]
            .controls
            .iter()
            .any(is_header)
    };
    assert!(header(0) && !header(1));
}
