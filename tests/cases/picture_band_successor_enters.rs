//! 관계형 — 어울림 그림 옆 글을 지워 다음 문단이 그림 옆으로 올라와도 지우기가 실패하지 않는다.
//! 주석 갱신: 2026-12-10 12:58 KST (tests/ 에서 tests/cases/ 로 옮김)
//! 시각 측정: 해당 없음 — 같은 엔진의 편집 화면·저장본·원본 사이 관계만 견준다.
//!
//! 다음 문단에 여백이나 문단 간격이 있으면 그림 배치 영역이 그 문단을 받지 못했다.
//! 편집 전에는 그 문단이 그림 아래에 있어 영역이 성립했지만, 글을 지우면 그림 옆으로
//! 올라와 영역 전체가 실패했고 Delete·Backspace가 "그림 배치 영역(..)의 편집 결과를 완전한
//! 줄 배치로 만들 수 없습니다"로 거절되었다(앱 1.3.2 오류 보고). 이제 영역이 그 문단의 상자와
//! 문단 사이 간격으로 그림 옆 줄을 깎는다.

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

fn has_picture(core: &DocumentCore, para_idx: usize) -> bool {
    core.document().sections[0].paragraphs[para_idx]
        .controls
        .iter()
        .any(|control| matches!(control, Control::Picture(_)))
}

fn text_len(core: &DocumentCore, para_idx: usize) -> usize {
    core.document().sections[0].paragraphs[para_idx]
        .text
        .chars()
        .count()
}

/// 글 있는 문단에 어울림 그림이 놓이고, 그 문단이 그림보다 길며, 다음 문단에 `format`이 있다.
fn doc(format: &str) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().expect("blank document");
    let text = "가나다 라마바 사아자 차카타 파하 ".repeat(20);
    core.insert_text_native(0, 0, 0, &text).unwrap();
    core.split_paragraph_native(0, 0, text.chars().count(), None)
        .unwrap();
    core.insert_text_native(0, 1, 0, "다음 문단 글자입니다.")
        .unwrap();
    core.apply_para_format_native(0, 1, format).unwrap();
    // 9600 HU = 128px. 기본 배치는 어울림이다.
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
    let host = (0..core.document().sections[0].paragraphs.len())
        .find(|&index| has_picture(&core, index))
        .expect("그림 문단");
    // 앱처럼 단 왼쪽·문단 위에 떠 있는 어울림 그림으로 둔다.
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
    // 그림이 따로 빈 문단에 들어갔으면 글 문단과 합쳐 글 있는 문단을 그림의 자리로 만든다.
    while text_len(&core, host) == 0 {
        core.merge_paragraph_native(0, host + 1).unwrap();
    }
    assert!(text_len(&core, host) > 300, "그림 문단에 글이 있어야 한다");
    core
}

#[test]
fn deleting_beside_a_picture_lets_an_indented_successor_rise() {
    for format in [
        r#"{"marginLeft":1200}"#,
        r#"{"spacingBefore":750}"#,
        r#"{"spacingAfter":750}"#,
    ] {
        let mut core = doc(format);
        let host = (0..core.document().sections[0].paragraphs.len())
            .find(|&index| has_picture(&core, index))
            .unwrap();
        let successor_text = core.document().sections[0].paragraphs[host + 1]
            .text
            .clone();
        // 앞에서 지우면 다음 문단이 그림 옆으로 올라온다. 예전에는 188자째에서 거절되었다.
        while text_len(&core, host) > 22 {
            let before = text_len(&core, host);
            core.delete_text_native(0, host, 20, 1)
                .unwrap_or_else(|error| panic!("{format}: {before}자에서 지우기 실패: {error}"));
            assert_eq!(text_len(&core, host), before - 1, "{format}");
        }
        assert_eq!(
            core.document().sections[0].paragraphs[host + 1].text,
            successor_text,
            "{format}: 다음 문단은 그대로다"
        );
        assert!(core.page_count() >= 1, "{format}");
        // 지운 문단도, 올라온 다음 문단도 그림 옆에서 깎인 줄이다. 그림 위에 글이 겹치지 않는다.
        // 본문 단 너비는 42520 HU, 그림은 9600 HU다.
        for index in [host, host + 1] {
            let rows = &core.document().sections[0].paragraphs[index].line_segs;
            assert!(
                rows.first()
                    .is_some_and(|row| row.segment_width + 9000 <= 42520),
                "{format}: 문단 {index}의 첫 줄이 그림 옆에서 깎이지 않았다: {rows:?}"
            );
        }
    }
}
