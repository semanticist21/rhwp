//! 관계형. 메모·링크 같은 다른 필드의 경계를 가로지르는 글은 보호하지 못한다고 사용자에게 알리고
//! 문서를 바꾸지 않는다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::PrivateInfoRange;
use rhwp::error::HwpError;
use rhwp::wasm_api::HwpDocument;

const PASSWORD: &str = "secret1";

#[test]
fn protecting_text_across_another_field_boundary_is_refused_without_changes() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "010-1234-5678 a@b.co")
        .unwrap();
    doc.insert_memo_at(0, 0, 0, 8, "쓴이", "메모").unwrap();
    let range = |offset: usize, length: usize| -> Vec<PrivateInfoRange> {
        serde_json::from_value(serde_json::json!([
            {"section": 0, "para": 0, "offset": offset, "length": length}
        ]))
        .unwrap()
    };
    // 찾기 목록이 주는 필드 범위로 보호하지 못할 자리를 미리 알 수 있다.
    let listed = doc.private_info_paragraphs_native();
    assert_eq!(listed[0].fields, [[0, 8]]);
    let both: Vec<_> = range(0, 13).into_iter().chain(range(14, 6)).collect();
    let refused = doc
        .protect_private_info_native(&both, PASSWORD, '*')
        .unwrap_err();
    assert!(matches!(refused, HwpError::Refusal(_)), "{refused:?}");
    assert_eq!(doc.private_info_count_native(), 0);
    assert_eq!(
        doc.document().sections[0].paragraphs[0].text,
        "010-1234-5678 a@b.co"
    );
    assert_eq!(
        doc.protect_private_info_native(&range(14, 6), PASSWORD, '*')
            .unwrap(),
        1
    );
    // 이미 보호한 글은 메모나 링크 탓으로 돌리지 않고 그렇다고 알린다.
    for again in [range(14, 6), range(15, 2), range(12, 5)] {
        let refused = doc
            .protect_private_info_native(&again, PASSWORD, '*')
            .unwrap_err();
        assert!(
            matches!(&refused, HwpError::Refusal(message) if message.contains("이미 보호한")),
            "{refused:?}"
        );
    }
}
