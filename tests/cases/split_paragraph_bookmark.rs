//! 한컴 Enter는 나누는 자리 뒤의 책갈피를 그 글과 함께 새 문단으로 보내고, 나누는 자리의 책갈피는
//! 앞 문단 끝에 둔다(한글 Mac 12.30, 2026-12-16 실측). 여러 문단을 붙일 때 캐럿에서 나누는 것도 같다.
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

#[test]
fn enter_keeps_point_bookmarks_on_their_side_of_adjacent_equations() {
    use rhwp::model::control::Control;

    for split in 1..=3 {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가나").unwrap();
        for script in ["x", "y"] {
            core.insert_equation_native(0, 0, 1, script, 1000, 0)
                .unwrap();
        }
        let body = serde_json::from_value(serde_json::json!({"section": 0, "para": 0})).unwrap();
        for (offset, name) in [(1, "앞"), (2, "사이"), (3, "뒤")] {
            core.add_bookmark_at_logical_native(&body, offset, name)
                .unwrap();
        }
        core.split_paragraph_native(0, 0, split, None).unwrap();

        // 세 책갈피의 글자 오프셋은 모두 1이지만, 캐럿은 수식마다 한 칸씩 지난다.
        let check = |doc: &DocumentCore| {
            let order = ["앞", "식", "사이", "식", "뒤"];
            let (left, right) = order.split_at(2 * split - 1);
            let paragraphs = &doc.document().sections[0].paragraphs;
            assert_eq!(paragraphs.len(), 2);
            for (para, expected) in paragraphs.iter().zip([left, right]) {
                let got: Vec<_> = para
                    .controls
                    .iter()
                    .filter_map(|ctrl| match ctrl {
                        Control::Bookmark(mark) => Some(mark.name.as_str()),
                        Control::Equation(_) => Some("식"),
                        _ => None,
                    })
                    .collect();
                assert_eq!(got, expected, "나누는 자리 {split}");
            }
        };
        check(&core);
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            check(&DocumentCore::from_bytes(&bytes).unwrap());
        }
    }
}

#[test]
fn pasting_paragraphs_moves_bookmarks_after_the_caret_with_the_text() {
    // 한컴 12.30 문서 끼워 넣기(붙이기와 같다)는 캐럿 뒤 책갈피를 끝 문단에 붙는 캐럿 뒤 글과 함께 옮긴다
    // (2026-12-16 맥미니).
    let mut core = marked(&[1, 3]);
    core.insert_text_native(0, 0, 4, "가나").unwrap();
    core.split_paragraph_native(0, 0, 5, None).unwrap();
    core.copy_selection_native(0, 0, 4, 1, 1).unwrap();
    core.delete_range_native(0, 0, 4, 1, 1, None).unwrap();
    core.paste_internal_native(0, 0, 2).unwrap();
    assert_eq!(
        places(&core),
        vec![("표시0".to_string(), 0, 1), ("표시1".to_string(), 1, 2)]
    );
}
