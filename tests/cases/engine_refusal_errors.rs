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
