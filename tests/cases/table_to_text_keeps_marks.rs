//! 관계형. 표를 문자열로 바꿀 때 표와 같은 문단에 남아 있던 글의 책갈피 자리를 지킨다.
//! 기준: 표 글이 앞에 들어온 칸 수만큼 책갈피의 글자 자리가 뒤로 밀리고, HWP·HWPX로 저장해 다시 열어도 같다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use serde_json::Value;

fn number(json: &str, key: &str) -> usize {
    serde_json::from_str::<Value>(json).unwrap()[key]
        .as_u64()
        .unwrap() as usize
}

/// 첫 구역 문단마다 (글, 책갈피의 (이름, 글자 자리)).
fn marks(core: &DocumentCore) -> Vec<(String, Vec<(String, usize)>)> {
    core.document().sections[0]
        .paragraphs
        .iter()
        .map(|para| {
            let found = para
                .controls
                .iter()
                .zip(para.control_text_positions())
                .filter_map(|(control, at)| match control {
                    Control::Bookmark(mark) => Some((mark.name.clone(), at)),
                    _ => None,
                })
                .collect();
            (para.text.clone(), found)
        })
        .collect()
}

#[test]
fn text_left_beside_the_table_keeps_its_bookmarks() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    // 문단 일부만 표로 바꾼 뒤의 모양: 표가 문단 처음에 있고 남은 글과 책갈피가 그 뒤에 온다.
    let made = core.create_table_native(0, 0, 0, 1, 2).unwrap();
    let (para, ctrl) = (number(&made, "paraIdx"), number(&made, "controlIdx"));
    core.insert_text_native(0, para + 1, 0, "앞글 뒤끝")
        .unwrap();
    core.add_bookmark_native(0, para + 1, 4, "뒤").unwrap();
    core.add_bookmark_native(0, para + 1, 1, "앞").unwrap();
    core.merge_paragraph_native(0, para + 1).unwrap();
    for (cell, text) in ["가", "나"].into_iter().enumerate() {
        core.insert_text_in_cell_by_path(0, para, &[(ctrl, cell, 0)], 0, text)
            .unwrap();
    }
    core.table_to_text_by_path(0, para, &[(ctrl, 0, 0)], "\t")
        .unwrap();
    let expected = vec![(
        "가\t나앞글 뒤끝".to_string(),
        vec![("앞".to_string(), 4), ("뒤".to_string(), 7)],
    )];
    assert_eq!(marks(&core), expected, "편집 직후");
    for (name, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(marks(&reopened), expected, "{name} 다시 열기");
    }
}
