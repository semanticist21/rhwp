//! 관계형 — 그림 배치 영역을 다시 짤 수 없는 편집도 거절하지 않고 평범한 문단 편집으로 넣는다.
//! 시각 측정: 해당 없음 — 같은 엔진의 편집 결과와 진단만 견준다.
//!
//! 쪽 나눔이 있는 다음 문단이 글을 지운 어울림 그림 옆으로 올라오면 그림 배치 영역이 그
//! 문단을 받지 못한다. 예전에는 Delete·Backspace·입력이 "그림 배치 영역(..)의 편집 결과를
//! 완전한 줄 배치로 만들 수 없습니다"로 거절되었다(앱 오류 보고). 이제 편집은 들어가고
//! 엔진은 진단 한 줄만 남긴다.

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

/// 1x1 투명 PNG.
const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x62, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

fn picture_host(core: &DocumentCore) -> usize {
    (0..core.document().sections[0].paragraphs.len())
        .find(|&index| {
            core.document().sections[0].paragraphs[index]
                .controls
                .iter()
                .any(|control| matches!(control, Control::Picture(_)))
        })
        .expect("그림 문단")
}

fn text_len(core: &DocumentCore, para_idx: usize) -> usize {
    core.document().sections[0].paragraphs[para_idx]
        .text
        .chars()
        .count()
}

/// 긴 글 문단에 어울림 그림이 놓이고, 다음 문단은 쪽 나눔으로 시작한다.
fn doc() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().expect("blank document");
    let text = "가나다 라마바 사아자 차카타 파하 ".repeat(20);
    core.insert_text_native(0, 0, 0, &text).unwrap();
    core.split_paragraph_native(0, 0, text.chars().count(), None)
        .unwrap();
    core.insert_text_native(0, 1, 0, "다음 문단 글자입니다.")
        .unwrap();
    core.apply_para_format_native(0, 1, r#"{"pageBreakBefore":true}"#)
        .unwrap();
    core.insert_picture_native(
        0,
        0,
        0,
        &[],
        TINY_PNG,
        9600,
        9600,
        1,
        1,
        "png",
        "",
        None,
        None,
    )
    .unwrap();
    let host = picture_host(&core);
    let control = core.document().sections[0].paragraphs[host]
        .controls
        .iter()
        .position(|control| matches!(control, Control::Picture(_)))
        .unwrap();
    core.set_picture_properties_native(
        0,
        host,
        control,
        r#"{"treatAsChar":false,"textWrap":"Square","horzRelTo":"Column","vertRelTo":"Para","horzOffset":0,"vertOffset":0}"#,
    )
    .unwrap();
    while text_len(&core, host) == 0 {
        core.merge_paragraph_native(0, host + 1).unwrap();
    }
    assert!(text_len(&core, host) > 300, "그림 문단에 글이 있어야 한다");
    core
}

#[test]
fn editing_beside_a_picture_is_not_refused_when_its_band_cannot_be_laid_out() {
    let mut core = doc();
    let host = picture_host(&core);
    let successor_text = core.document().sections[0].paragraphs[host + 1]
        .text
        .clone();
    core.take_diagnostics();
    // 앞에서 지우면 쪽 나눔 문단이 그림 옆으로 올라온다. 지울 때마다 정확히 한 글자만 줄어든다.
    while text_len(&core, host) > 22 {
        let before = text_len(&core, host);
        core.delete_text_native(0, host, 20, 1)
            .unwrap_or_else(|error| panic!("{before}자에서 지우기 실패: {error}"));
        assert_eq!(text_len(&core, host), before - 1);
    }
    let before = text_len(&core, host);
    core.insert_text_native(0, host, 3, "글")
        .unwrap_or_else(|error| panic!("그림 옆 입력 실패: {error}"));
    assert_eq!(text_len(&core, host), before + 1);
    assert_eq!(
        core.document().sections[0].paragraphs[host + 1].text,
        successor_text,
        "다음 문단은 그대로다"
    );
    assert!(core.page_count() >= 2, "쪽 나눔 문단은 다음 쪽에 있다");
    assert!(
        core.take_diagnostics().contains(&format!(
            "picture-band-fallback section=0 para={host} reason=layout"
        )),
        "그림 배치 영역을 다시 짜지 못한 편집은 진단을 남긴다"
    );
}
