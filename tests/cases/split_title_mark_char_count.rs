//! 제목 차례 표시가 있는 문단을 나누거나 합쳐도 HWPX 저장이 필드 자리를 지키는지 본다.
//! 나누기·합치기가 `char_count`에서 제목 차례 표시의 8유닛을 빼면, HWPX 저장이 슬롯 수를 잘못 어림해
//! 컨트롤을 문단 끝에 몰아 쓰고 필드 시작이 글 뒤로 간다(실문서 `추진일정.hwp`).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use serde_json::Value;

/// 본문 책갈피의 (문단, 시작, 끝).
fn bookmarks(core: &DocumentCore) -> Vec<(u64, u64, u64)> {
    serde_json::from_str::<Value>(&core.get_field_list_json())
        .unwrap()
        .as_array()
        .unwrap()
        .iter()
        .filter(|f| f["fieldType"] == "bookmark")
        .map(|f| {
            (
                f["location"]["paraIndex"].as_u64().unwrap(),
                f["startCharIdx"].as_u64().unwrap(),
                f["endCharIdx"].as_u64().unwrap(),
            )
        })
        .collect()
}

fn saved(core: &DocumentCore, hwpx: bool) -> Vec<(u64, u64, u64)> {
    let bytes = if hwpx {
        core.export_hwpx_native().unwrap()
    } else {
        core.export_hwp_native().unwrap()
    };
    bookmarks(&DocumentCore::from_bytes(&bytes).unwrap())
}

/// "가나다라마바사" 전체를 감싼 블록 책갈피, 문단 처음에 제목 차례 표시.
fn titled_block() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "가나다라마바사").unwrap();
    let body = rhwp::document_core::queries::BookmarkPlace {
        section: 0,
        para: 0,
        cell_path: Vec::new(),
        header_footer: None,
    };
    let r = core
        .add_block_bookmark_native(&body, 0, 0, 7, "전체")
        .unwrap();
    assert!(r.contains(r#""ok":true"#), "{r}");
    assert!(core.insert_title_mark_native(0, 0, 0, false).unwrap());
    core
}

#[test]
fn splitting_a_titled_paragraph_at_its_end_keeps_the_field_in_hwpx() {
    let mut core = titled_block();
    core.split_paragraph_native(0, 0, 7, None).unwrap();
    assert_eq!(bookmarks(&core), [(0, 0, 7)]);
    for hwpx in [false, true] {
        assert_eq!(saved(&core, hwpx), [(0, 0, 7)], "hwpx={hwpx}");
    }
}

#[test]
fn merging_back_a_titled_paragraph_keeps_the_field_in_hwpx() {
    let mut core = titled_block();
    core.split_paragraph_native(0, 0, 7, None).unwrap();
    core.insert_text_native(0, 1, 0, "아자").unwrap();
    core.merge_paragraph_native(0, 1).unwrap();
    assert_eq!(bookmarks(&core), [(0, 0, 7)]);
    for hwpx in [false, true] {
        assert_eq!(saved(&core, hwpx), [(0, 0, 7)], "hwpx={hwpx}");
    }
}
