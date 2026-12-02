//! 한컴 상호 참조(`%xrf`, HWPX `CROSSREF`)가 가리킬 대상의 인스턴스 ID 계약.
//! 표·그림·수식·각주·미주는 개체 인스턴스 ID, 개요는 문단 인스턴스 ID(HWPX `hp:p id`)로 잇는다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::hyperlink::LinkObjectAddress;
use rhwp::document_core::DocumentCore;
use rhwp::model::control::{Field, FieldType};
use rhwp::parser::tags;

fn address(item: &serde_json::Value) -> LinkObjectAddress {
    serde_json::from_value(serde_json::json!({
        "section": item["section"],
        "para": item["para"],
        "cellPath": item["cellPath"],
        "control": item.get("control"),
    }))
    .unwrap()
}

fn roundtrips(core: &DocumentCore) -> Vec<DocumentCore> {
    [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ]
    .iter()
    .map(|bytes| DocumentCore::from_bytes(bytes).unwrap())
    .collect()
}

/// 개요 1 문단, 표, 각주·미주를 든 문단, 수식을 든 문서와 상호 참조를 넣을 빈 끝 문단.
fn document() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "개요가나다").unwrap();
    core.split_paragraph_native(0, 0, 2, None).unwrap();
    core.split_paragraph_native(0, 1, 0, None).unwrap();
    // 2번은 한컴 기본 스타일의 개요 1이다.
    core.apply_style_native(0, 0, 2).unwrap();
    core.create_table_native(0, 1, 0, 2, 2).unwrap();
    let last = core.document().sections[0].paragraphs.len() - 1;
    core.insert_footnote_native(0, last, 1).unwrap();
    core.insert_endnote_native(0, last, 2).unwrap();
    core.insert_equation_native(0, last, 0, "a+b", 1000, 0)
        .unwrap();
    let end = core.document().sections[0].paragraphs.len() - 1;
    let len = core.document().sections[0].paragraphs[end]
        .text
        .chars()
        .count();
    core.split_paragraph_native(0, end, len, None).unwrap();
    core
}

#[test]
fn cross_reference_targets_get_stable_ids_that_survive_both_formats() {
    let mut core = document();
    let dest = core.link_destinations_native();
    let mut ids = Vec::new();
    for (key, kind) in [
        ("outlines", "outline"),
        ("tables", "table"),
        ("equations", "equation"),
        ("footnotes", "footnote"),
        ("endnotes", "endnote"),
    ] {
        let items = dest[key].as_array().unwrap();
        assert_eq!(items.len(), 1, "{key}: {dest}");
        let at = address(&items[0]);
        // 종류와 자리가 맞지 않으면 거절한다.
        assert!(core
            .cross_reference_target_id_native("figure", &at)
            .is_err());
        let id = core.cross_reference_target_id_native(kind, &at).unwrap();
        assert!(id > 0, "{key}");
        assert_eq!(
            core.cross_reference_target_id_native(kind, &at).unwrap(),
            id
        );
        ids.push((key, id));
    }
    assert!(core
        .cross_reference_target_id_native("bookmark", &address(&dest["tables"][0]))
        .is_err());
    // 개요를 가리키는 상호 참조는 HWPX 저장이 그 문단의 `hp:p id`를 지켜야 산다.
    let outline = ids[0].1;
    let end = core.document().sections[0].paragraphs.len() - 1;
    let field = Field {
        field_type: FieldType::CrossRef,
        command: format!("?#{outline};5;1;0;0;"),
        ctrl_id: tags::FIELD_CROSSREF,
        field_id: 9000,
        ..Default::default()
    };
    core.insert_field_by_path(0, end, &[], 0, field, "1")
        .unwrap();
    for reopened in roundtrips(&core) {
        let dest = reopened.link_destinations_native();
        for (key, id) in &ids {
            assert_eq!(dest[key][0]["id"].as_u64(), Some(u64::from(*id)), "{key}");
        }
        let p = &reopened.document().sections[0].paragraphs[end];
        assert!(p.controls.iter().any(|c| matches!(
            c,
            rhwp::model::control::Control::Field(f)
                if f.field_type == FieldType::CrossRef && f.command == format!("?#{outline};5;1;0;0;")
        )));
    }
}

/// 상호 참조 글은 열 때·업데이트할 때 다시 쓰므로 그 앞뒤 경계에서 친 글은 참조 밖에 둔다.
#[test]
fn text_typed_at_cross_reference_boundaries_stays_outside() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "표 참조").unwrap();
    let field = Field {
        field_type: FieldType::CrossRef,
        command: "?#7;0;1;0;0;".into(),
        ctrl_id: tags::FIELD_CROSSREF,
        field_id: 77,
        ..Default::default()
    };
    let (start, end) = core.insert_field_by_path(0, 0, &[], 2, field, "3").unwrap();
    core.insert_text_native(0, 0, end, "번").unwrap();
    core.insert_text_native(0, 0, start, " ").unwrap();
    let value = |core: &DocumentCore| {
        core.collect_all_fields()
            .into_iter()
            .find(|info| info.field.field_id == 77)
            .map(|info| info.value)
    };
    assert_eq!(value(&core).as_deref(), Some("3"));
    assert_eq!(
        core.document().sections[0].paragraphs[0].text,
        "표  3번참조"
    );
}
