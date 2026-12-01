//! 관계형. 글 없이 머리말·쪽 번호 위치 같은 조판 부호만 든 빈 줄에 표를 만들면 한컴처럼 그 부호와 같은
//! 문단에 표를 둔다(구역·단 정의만 든 첫 줄과 같다). 표 위에 빈 줄이 생기지 않고 HWP·HWPX 저장 뒤에도 같다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use serde_json::Value;

fn kinds(core: &DocumentCore, para: usize) -> Vec<&'static str> {
    core.document().sections[0].paragraphs[para]
        .controls
        .iter()
        .map(|c| match c {
            Control::Header(_) => "header",
            Control::Table(_) => "table",
            _ => "other",
        })
        .collect()
}

#[test]
fn table_joins_a_paragraph_holding_only_markers() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.create_header_footer_native(0, true, 0).unwrap();
    assert!(kinds(&core, 0).contains(&"header"));
    let count = core.document().sections[0].paragraphs.len();
    let made: Value =
        serde_json::from_str(&core.create_table_native(0, 0, 0, 2, 2).unwrap()).unwrap();
    assert_eq!(made["paraIdx"].as_u64(), Some(0), "부호와 같은 문단");
    assert_eq!(kinds(&core, 0).last(), Some(&"table"));
    assert!(kinds(&core, 0).contains(&"header"));
    // 표 문단 뒤 빈 문단 하나만 는다.
    assert_eq!(core.document().sections[0].paragraphs.len(), count + 1);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let doc = DocumentCore::from_bytes(&bytes).unwrap();
        let k = kinds(&doc, 0);
        assert!(k.contains(&"header") && k.contains(&"table"), "{k:?}");
    }
}
