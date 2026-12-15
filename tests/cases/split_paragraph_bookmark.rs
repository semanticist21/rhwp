//! 한컴 Enter는 나누는 자리 뒤의 책갈피를 그 글과 함께 새 문단으로 보내고, 나누는 자리의 책갈피는
//! 앞 문단 끝에 둔다(한글 Mac 12.30, 2026-12-16 실측).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use serde_json::Value;

/// "앞글뒤글"의 at 자리마다 책갈피를 단 문서
fn marked(at: &[usize]) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "앞글뒤글").unwrap();
    for (index, &offset) in at.iter().enumerate() {
        let added = core
            .add_bookmark_native(0, 0, offset, &format!("표시{index}"))
            .unwrap();
        assert!(added.contains(r#""ok":true"#), "{added}");
    }
    core
}

/// 이름 차례로 (문단, 글자 자리)
fn places(core: &DocumentCore) -> Vec<(String, u64, u64)> {
    let marks: Vec<Value> = serde_json::from_str(&core.get_bookmarks_native().unwrap()).unwrap();
    let mut places: Vec<_> = marks
        .iter()
        .map(|mark| {
            (
                mark["name"].as_str().unwrap().to_string(),
                mark["para"].as_u64().unwrap(),
                mark["charPos"].as_u64().unwrap(),
            )
        })
        .collect();
    places.sort();
    places
}

#[test]
fn enter_moves_bookmarks_after_the_caret_into_the_new_paragraph() {
    let mut core = marked(&[1, 2, 3, 4]);
    core.split_paragraph_native(0, 0, 2, None).unwrap();
    let expected = vec![
        ("표시0".to_string(), 0, 1),
        ("표시1".to_string(), 0, 2),
        ("표시2".to_string(), 1, 1),
        ("표시3".to_string(), 1, 2),
    ];
    assert_eq!(places(&core), expected);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        assert_eq!(places(&DocumentCore::from_bytes(&bytes).unwrap()), expected);
    }
    // 다시 합치면 책갈피가 원래 자리로 돌아온다.
    core.merge_paragraph_native(0, 1).unwrap();
    assert_eq!(
        places(&core),
        (0..4)
            .map(|index| (format!("표시{index}"), 0, index as u64 + 1))
            .collect::<Vec<_>>()
    );
}
