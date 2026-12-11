//! 관계형 — 편집 화면의 쪽 수와 그 HWPX 저장본을 다시 연 쪽 수가 같은지 본다.
//! 주석 갱신: 2026-12-11T13:00:00+09:00. 시각 측정(Visual Sweep)은 하지 않았다: 쪽 좌표가 아니라 두 경로의 쪽 수 관계만 검사한다.
//!
//! 맨 앞에 표를 넣은 issue2019 서식(한 구역 XML에 secPr 10개)을 HWPX로 저장해 다시 열면
//! 편집 화면과 같은 쪽 수여야 한다.
//!
//! 표를 넣은 첫 문단은 저장 줄이 없어 HWPX에 `<hp:linesegarray>`가 빠진다(#5847). 다시 열 때
//! 그 문단의 줄을 합성하면 저장 좌표를 다시 누적할 범위를 명시적 쪽 나눔에서 끊는데, 이 서식의
//! 쪽 나눔 문단은 한컴이 구역 정의만 담아 0높이 줄(vertpos 0)로 저장한다. 이 원점을 놓쳐
//! 구역 끝까지 모든 쪽의 저장 좌표를 다시 쌓았고, 쪽마다 끝 줄("- N -")이 다음 쪽으로 밀려
//! 19쪽 화면이 31쪽으로 열렸다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::DocumentCore;
use std::path::PathBuf;

#[test]
fn top_table_hwpx_reopen_keeps_page_count() {
    let source = "samples/hwpx/issue2019_floating_form_74312.hwpx";
    let bytes =
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(source)).expect(source);
    let mut core = DocumentCore::from_bytes(&bytes).expect("문서 로드");
    core.create_table_native(0, 0, 0, 2, 2).expect("표 넣기");
    let screen = core.page_count();

    let saved = core.export_hwpx_native().expect("HWPX 저장");
    let reopened = DocumentCore::from_bytes(&saved).expect("HWPX 저장본 로드");
    assert_eq!(reopened.page_count(), screen, "HWPX 다시 열기 쪽 수");
}
