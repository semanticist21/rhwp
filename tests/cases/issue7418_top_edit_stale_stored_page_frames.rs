//! 관계형 — 맨 위 편집 뒤 편집 화면의 쪽 수와 그 HWPX 저장본을 다시 연 쪽 수, 원본 쪽 수의 관계를 본다.
//! 주석 갱신: 2026-12-11T14:00:00+09:00. 시각 측정(Visual Sweep)은 하지 않았다: 쪽 좌표가 아니라 쪽 수 관계만 검사한다.
//!
//! 글자 간격 서식 문서(5쪽, 마지막 쪽은 네 줄 남짓)의 맨 앞에 빈 문단과 2×2 표를 넣고 표 문단에
//! 문단 아래 간격을 주면 내용은 몇 줄만 늘어난다. 한컴은 위에서 넣은 내용만큼 뒤 쪽을 다시
//! 흘리므로 마지막 쪽 여백이 이를 받아 쪽 수가 늘지 않는다. 옛 저장 쪽 경계를 그대로 따르면
//! 넘친 줄 몇 개만 든 쪽이 끼어 쪽 수가 늘고, 저장본을 다시 열면 또 다른 쪽 수가 된다.

#![cfg(not(target_arch = "wasm32"))]

use rhwp::DocumentCore;
use std::path::PathBuf;

#[test]
fn top_edit_does_not_insert_near_empty_pages() {
    let source = "samples/issue7418/condense_letter_spacing_m20-hancom-2024.hwpx";
    let bytes =
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(source)).expect(source);
    let mut core = DocumentCore::from_bytes(&bytes).expect("문서 로드");
    let original = core.page_count();

    core.split_paragraph_native(0, 0, 0, None)
        .expect("문단 나누기");
    core.create_table_native(0, 1, 0, 2, 2).expect("표 넣기");
    core.merge_paragraph_native(0, 2).expect("문단 합치기");
    core.apply_para_format_native(0, 1, r#"{"spacingAfter":1800}"#)
        .expect("문단 아래 간격");
    let screen = core.page_count();

    let saved = core.export_hwpx_native().expect("HWPX 저장");
    let reopened = DocumentCore::from_bytes(&saved).expect("HWPX 저장본 로드");
    assert_eq!(reopened.page_count(), screen, "HWPX 다시 열기 쪽 수");
    assert!(
        screen <= original,
        "마지막 쪽 여백보다 적게 늘린 편집이 쪽을 늘렸다: 원본 {original}쪽 → 편집 {screen}쪽"
    );
}
