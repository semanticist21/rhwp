//! 관계형. 각주·도형이 든 문단에서도 하이퍼링크를 넣고 고치고 표시 글을 바꾸고 풀 수 있다.
//! 기준: 각주·도형의 글자 자리와 내용은 링크 편집 앞뒤로 그대로이고, HWP·HWPX로 저장해 다시 열어도 같다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::hyperlink::HyperlinkTarget;
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

/// (글, 각주·도형의 글자 자리, 링크 (시작, 끝) 목록)
fn snapshot(core: &DocumentCore) -> (String, Vec<usize>, Vec<(usize, usize)>) {
    let p = &core.document().sections[0].paragraphs[0];
    let positions = p.control_text_positions();
    let objects = p
        .controls
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(c, Control::Footnote(_) | Control::Shape(_)))
        .map(|(ci, _)| positions[ci])
        .collect();
    let links = core
        .hyperlinks_native(&target())
        .unwrap()
        .iter()
        .map(|link| (link.start, link.end))
        .collect();
    (p.text.clone(), objects, links)
}

fn target() -> HyperlinkTarget {
    HyperlinkTarget {
        section: 0,
        para: 0,
        cell_path: Vec::new(),
    }
}

fn check(core: &DocumentCore, expected: &(String, Vec<usize>, Vec<(usize, usize)>)) {
    assert_eq!(&snapshot(core), expected, "편집 직후");
    for (name, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(&snapshot(&reopened), expected, "{name} 다시 열기");
    }
}

#[test]
fn links_are_editable_in_a_paragraph_with_a_footnote_and_a_shape() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "앞 링크 뒤").unwrap();
    core.insert_footnote_native(0, 0, 1).unwrap();
    core.create_shape_control_native(
        0,
        0,
        5,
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
    let objects = snapshot(&core).1;
    assert_eq!(objects, vec![1, 5]);

    let id = core
        .insert_hyperlink_native(&target(), 2, 4, "https://example.com")
        .unwrap();
    check(&core, &("앞 링크 뒤".into(), vec![1, 5], vec![(2, 4)]));
    assert!(core
        .update_hyperlink_native(&target(), id, "https://example.org")
        .unwrap());
    check(&core, &("앞 링크 뒤".into(), vec![1, 5], vec![(2, 4)]));
    assert!(core
        .replace_hyperlink_text_native(&target(), id, "새 링크")
        .unwrap());
    check(&core, &("앞 새 링크 뒤".into(), vec![1, 7], vec![(2, 6)]));
    core.remove_hyperlink_native(&target(), id).unwrap();
    check(&core, &("앞 새 링크 뒤".into(), vec![1, 7], vec![]));
}
