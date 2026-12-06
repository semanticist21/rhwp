//! 관계형. 한컴 [표 붙이기](table(attach).htm): 표 사이에 빈칸·빈 줄만 있으면 붙이고, 글자·그림·
//! 글상자가 있으면 붙이지 않는다. 기준: 숨은 컨트롤(책갈피)은 막지 않고 남으며, 뒤 표 캡션은 잃지
//! 않고, 뒤 표 문단의 부동 그림은 그 문단째 제자리에 남는다. HWP·HWPX 저장 뒤에도 같다.
#![cfg(not(target_arch = "wasm32"))]
use std::path::Path;

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

const BETWEEN: &str = "표 사이의 글자나 개체를 지우거나 옮긴 뒤 다시 붙여 주세요";

fn json_usize(json: &str, key: &str) -> usize {
    let v: serde_json::Value = serde_json::from_str(json).unwrap();
    v[key].as_u64().unwrap_or_else(|| panic!("{key}: {json}")) as usize
}

/// 본문 표마다 (문단, 컨트롤, 줄 수).
fn tables(core: &DocumentCore) -> Vec<(usize, usize, u16)> {
    let mut out = Vec::new();
    for (pi, p) in core.document().sections[0].paragraphs.iter().enumerate() {
        for (ci, c) in p.controls.iter().enumerate() {
            if let Control::Table(t) = c {
                out.push((pi, ci, t.row_count));
            }
        }
    }
    out
}

fn rows(core: &DocumentCore) -> Vec<u16> {
    tables(core).into_iter().map(|t| t.2).collect()
}

fn count(core: &DocumentCore, pred: fn(&Control) -> bool) -> usize {
    core.document().sections[0]
        .paragraphs
        .iter()
        .flat_map(|p| &p.controls)
        .filter(|c| pred(c))
        .count()
}

fn paragraphs(core: &DocumentCore) -> usize {
    core.document().sections[0].paragraphs.len()
}

/// 4×2 표를 셋째 줄에서 나눈 문서(한컴처럼 사이에 빈 문단 하나). (문서, 앞 표 문단, 뒤 표 문단)
fn two_tables() -> (DocumentCore, usize, usize) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.create_table_native(0, 0, 0, 4, 2).unwrap();
    let (para, ctrl, _) = tables(&core)[0];
    let split = core.split_table_native(0, para, ctrl, 2).unwrap();
    let back = json_usize(&split, "backParaIdx");
    assert_eq!(rows(&core), [2, 2]);
    (core, para, back)
}

fn attach(core: &mut DocumentCore) -> Result<String, String> {
    let (para, ctrl, _) = tables(core)[0];
    core.merge_table_with_next_native(0, para, ctrl)
        .map_err(|e| e.to_string())
}

fn floating_picture(core: &mut DocumentCore, para: usize) {
    let jpg = std::fs::read(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("rhwp-studio/public/samples/images/moogung.jpg"),
    )
    .unwrap();
    core.insert_picture_native(
        0,
        para,
        0,
        &[],
        &jpg,
        8504,
        4447,
        1000,
        523,
        "jpg",
        "그림",
        None,
        None,
    )
    .unwrap();
    let pic = core.document().sections[0].paragraphs[para]
        .controls
        .iter()
        .find_map(|c| match c {
            Control::Picture(p) => Some(p),
            _ => None,
        })
        .unwrap();
    assert!(!pic.common.treat_as_char, "부동 그림이어야 한다");
}

fn reopened(core: &DocumentCore) -> Vec<(&'static str, DocumentCore)> {
    [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ]
    .into_iter()
    .map(|(name, bytes)| (name, DocumentCore::from_bytes(&bytes).unwrap()))
    .collect()
}

#[test]
fn picture_or_text_between_tables_is_refused() {
    let (mut core, para, _) = two_tables();
    floating_picture(&mut core, para + 1);
    let before = paragraphs(&core);
    let error = attach(&mut core).unwrap_err();
    assert!(error.ends_with(BETWEEN), "{error}");
    assert_eq!(rows(&core), [2, 2]);
    assert_eq!(paragraphs(&core), before);
    assert_eq!(count(&core, |c| matches!(c, Control::Picture(_))), 1);

    let (mut core, para, _) = two_tables();
    core.insert_text_native(0, para + 1, 0, "사이 글").unwrap();
    assert!(attach(&mut core).unwrap_err().ends_with(BETWEEN));
    assert_eq!(rows(&core), [2, 2]);
}

#[test]
fn blank_spaces_between_tables_attach() {
    let (mut core, para, _) = two_tables();
    core.insert_text_native(0, para + 1, 0, "   ").unwrap();
    let before = paragraphs(&core);
    attach(&mut core).unwrap();
    assert_eq!(rows(&core), [4]);
    assert_eq!(paragraphs(&core), before - 2);
}

#[test]
fn bookmark_between_tables_moves_to_front_table_paragraph() {
    let (mut core, para, _) = two_tables();
    let added = core
        .add_bookmark_native(0, para + 1, 0, "사이표지")
        .unwrap();
    assert!(added.contains("\"ok\":true"), "{added}");
    let before = paragraphs(&core);
    attach(&mut core).unwrap();
    assert_eq!(rows(&core), [4]);
    assert_eq!(paragraphs(&core), before - 2);
    assert!(core.document().sections[0].paragraphs[para]
        .controls
        .iter()
        .any(|c| matches!(c, Control::Bookmark(_))));
    for (name, r) in reopened(&core) {
        assert_eq!(rows(&r), [4], "{name}");
        assert!(
            r.get_bookmarks_native().unwrap().contains("사이표지"),
            "{name}"
        );
    }
}

#[test]
fn back_table_caption_is_kept() {
    let (mut core, _, back) = two_tables();
    core.set_table_properties_native(0, back, 0, r#"{"hasCaption":true}"#)
        .unwrap();
    attach(&mut core).unwrap();
    assert_eq!(rows(&core), [4]);
    let caption_paragraphs = |core: &DocumentCore| {
        let (para, ctrl, _) = tables(core)[0];
        match &core.document().sections[0].paragraphs[para].controls[ctrl] {
            Control::Table(t) => t.caption.as_ref().map(|c| c.paragraphs.len()),
            _ => unreachable!(),
        }
    };
    assert_eq!(caption_paragraphs(&core), Some(1));
    for (name, r) in reopened(&core) {
        assert_eq!(rows(&r), [4], "{name}");
        assert_eq!(caption_paragraphs(&r), Some(1), "{name}");
    }

    // 두 표 모두 캡션이 있으면 뒤 캡션 글을 앞 캡션 뒤에 잇는다.
    let (mut core, _, _) = two_tables();
    for (p, c, _) in tables(&core) {
        core.set_table_properties_native(0, p, c, r#"{"hasCaption":true}"#)
            .unwrap();
    }
    attach(&mut core).unwrap();
    assert_eq!(caption_paragraphs(&core), Some(2));
    for (name, r) in reopened(&core) {
        assert_eq!(caption_paragraphs(&r), Some(2), "{name}");
    }
}

#[test]
fn floating_picture_in_back_table_paragraph_stays() {
    let (mut core, para, back) = two_tables();
    floating_picture(&mut core, back);
    let before = paragraphs(&core);
    attach(&mut core).unwrap();
    assert_eq!(rows(&core), [4]);
    // 사이 빈 문단만 걷고 그림을 든 뒤 표 문단은 앞 표 바로 뒤에 남는다.
    assert_eq!(paragraphs(&core), before - 1);
    assert!(core.document().sections[0].paragraphs[para + 1]
        .controls
        .iter()
        .any(|c| matches!(c, Control::Picture(_))));
    for (name, r) in reopened(&core) {
        assert_eq!(rows(&r), [4], "{name}");
        assert_eq!(count(&r, |c| matches!(c, Control::Picture(_))), 1, "{name}");
    }
}

/// 표 앞에 그 표를 붙여 넣으면 두 표가 한 문단에 놓인다. 한컴 12.30은 앞 표에서 표 붙이기로 뒤 표를
/// 붙인다(앞 2줄 + 뒤 2줄 = 4줄 한 표).
#[test]
fn table_pasted_before_a_table_in_its_paragraph_attaches() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "앞").unwrap();
    core.split_paragraph_native(0, 0, 1, None).unwrap();
    core.create_table_native(0, 1, 0, 2, 2).unwrap();
    let (para, ctrl, _) = tables(&core)[0];
    core.copy_control_native(0, para, &[], ctrl).unwrap();
    core.paste_internal_native(0, para, 0).unwrap();
    let pasted = tables(&core);
    assert_eq!(pasted.len(), 2);
    assert_eq!(pasted[0].0, pasted[1].0, "{pasted:?}");
    let before = paragraphs(&core);
    attach(&mut core).unwrap();
    assert_eq!(rows(&core), [4]);
    assert_eq!(paragraphs(&core), before);
    for (name, r) in reopened(&core) {
        assert_eq!(rows(&r), [4], "{name}");
    }
}
