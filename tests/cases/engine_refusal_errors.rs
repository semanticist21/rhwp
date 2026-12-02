//! 엔진이 사용자 조건으로 거절한 편집은 내부 오류(RenderError)와 다른 `HwpError::Refusal`이다.
//! 기준: 거절 문구는 "렌더링 오류:" 접두사 없이 그대로 보이고, 문서는 바뀌지 않으며, 범위 밖 인자 같은
//! 내부 오류는 그대로 RenderError로 남는다(앱은 Refusal만 안내로 바꾸고 나머지는 오류로 보고한다).
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::error::HwpError;
use rhwp::model::control::Control;

fn body_table(rows: u16) -> (DocumentCore, usize, usize) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.create_table_native(0, 0, 0, rows, 2).unwrap();
    let (para, ctrl) = core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(pi, p)| {
            p.controls
                .iter()
                .position(|c| matches!(c, Control::Table(_)))
                .map(|ci| (pi, ci))
        })
        .unwrap();
    (core, para, ctrl)
}

fn refusal(result: Result<String, HwpError>) -> String {
    match result {
        Err(HwpError::Refusal(message)) => {
            let error = HwpError::Refusal(message.clone());
            assert_eq!(
                error.to_string(),
                message,
                "거절 문구에 접두사가 붙지 않는다"
            );
            message
        }
        other => panic!("사용자 거절이어야 한다: {other:?}"),
    }
}

#[test]
fn table_split_and_attach_refusals_are_refusal_variant() {
    let (mut core, para, ctrl) = body_table(3);
    let before = core.export_hwp_native().unwrap();
    assert_eq!(
        refusal(core.split_table_native(0, para, ctrl, 0)),
        "첫 번째 줄에서는 표 나누기를 할 수 없습니다"
    );
    assert_eq!(
        refusal(core.merge_table_with_next_native(0, para, ctrl)),
        "붙일 다음 표가 없습니다"
    );
    assert_eq!(core.export_hwp_native().unwrap(), before);
}

#[test]
fn out_of_range_split_stays_internal_error() {
    let (mut core, para, ctrl) = body_table(3);
    match core.split_table_native(0, para, ctrl, 9) {
        Err(error @ HwpError::RenderError(_)) => {
            assert!(error.to_string().starts_with("렌더링 오류: "))
        }
        other => panic!("범위 밖 행은 내부 오류여야 한다: {other:?}"),
    }
}

#[test]
fn transposed_paste_overflow_is_refusal_and_bad_section_is_internal() {
    let (mut core, para, ctrl) = body_table(3);
    core.copy_table_cells_transposed_native(0, para, ctrl, 0, 0, 1, 1)
        .unwrap();
    let before = core.export_hwp_native().unwrap();
    // 3×2 표의 셋째 줄에 2×2를 붙이면 표 밖으로 넘친다. 위·왼쪽에서 붙이면 되는 사용자 조건이다.
    refusal(core.paste_table_cells_transposed_native(0, para, ctrl, 2, 0));
    assert_eq!(core.export_hwp_native().unwrap(), before);
    match core.paste_table_cells_transposed_native(9, para, ctrl, 0, 0) {
        Err(HwpError::Refusal(message)) => panic!("없는 구역은 내부 오류여야 한다: {message}"),
        Err(_) => {}
        Ok(json) => panic!("없는 구역에 붙었다: {json}"),
    }
}

#[test]
fn hyperlink_target_kind_mismatch_is_internal() {
    use rhwp::document_core::hyperlink::{HyperlinkTarget, LinkObjectAddress};
    use rhwp::model::hyperlink::HwpLink;
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "가나다라").unwrap();
    let target = HyperlinkTarget::body(0, 0);
    // 앱은 표 대상에 표 컨트롤 주소를 보낸다. 컨트롤 없는 주소는 앱 결함이라 거절이 아니다.
    let table_link = HwpLink {
        target_type: 2,
        ..Default::default()
    };
    let at = LinkObjectAddress {
        section: 0,
        para: 0,
        ..Default::default()
    };
    assert!(matches!(
        core.insert_hwp_hyperlink_native(&target, 0, 1, &table_link, Some(&at)),
        Err(HwpError::InvalidField(_))
    ));
    // 웹 링크를 책갈피 주소로 고치는 것도 앱이 종류를 어긴 것이다.
    let result = core.add_bookmark_native(0, 0, 3, "끝").unwrap();
    assert!(result.contains("\"ok\":true"), "{result}");
    let id = core
        .insert_hyperlink_native(&target, 0, 2, "https://example.com/")
        .unwrap();
    assert!(matches!(
        core.update_bookmark_hyperlink_native(&target, id, "끝"),
        Err(HwpError::InvalidField(_))
    ));
}
