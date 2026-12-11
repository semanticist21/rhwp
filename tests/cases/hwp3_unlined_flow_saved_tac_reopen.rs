//! 고정형: HWP3 원본에 문단을 하나 더해 HWP로 저장하면 다시 열어도 편집 화면·HWPX 저장본과 같은
//! 2쪽이다. 주석 갱신 2026-12-11 KST.
//!
//! 측정: 2026-12-11, 무결성 검사기 편집(첫 표 칸 글·첫 문단 글·굵게·문단 나누기)의 HWP 저장본을
//! 한컴 오피스 HWP 12.30(Mac)에서 연 상태 표시줄 쪽 수 2. 이 검사는 그중 쪽 수를 바꾸는 문단
//! 나누기만 재현한다. 원본 독립 Print `pdf/hwp3-empty-cell-2020.pdf`는 1쪽이다. 시각 실루엣
//! TSV(Native/fresh WASM)는 측정하지 않았다 — 이 검사는 쪽 수만 고정한다.
//!
//! HWP3 파서는 글줄 정보가 빈 글 문단의 줄은 버리고 글자 없는 TAC 표 문단의 줄은 남긴다. 남은 표
//! 줄의 vpos 는 버린 줄을 한 줄 높이로 센 값이라 실제 흐름보다 위다. HWP로 저장한 뒤 다시 열면 이
//! vpos 를 한컴이 기록한 표 자리로 믿어, 문단을 더해 본문 바닥을 넘긴 끝 표를 1쪽에 남겼다.

#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;

fn open(bytes: &[u8]) -> DocumentCore {
    DocumentCore::from_bytes(bytes).expect("문서를 연다")
}

#[test]
fn split_hwp3_paragraph_keeps_overflowing_tac_table_on_next_page_after_reopen() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/samples/hwp3-empty-cell.hwp");
    let mut core = open(&std::fs::read(path).expect("샘플을 읽는다"));
    assert_eq!(core.page_count(), 1, "원본 쪽 수");
    // 첫 문단 '[별표 1]' 끝에서 나눠 빈 문단 한 줄을 더한다.
    core.split_paragraph_native(0, 0, 6, None)
        .expect("문단을 나눈다");
    assert_eq!(core.page_count(), 2, "편집 화면의 쪽 수");
    for (name, bytes) in [
        ("HWP", core.export_hwp_native().expect("HWP로 저장한다")),
        ("HWPX", core.export_hwpx_native().expect("HWPX로 저장한다")),
    ] {
        assert_eq!(
            open(&bytes).page_count(),
            2,
            "{name} 저장본을 다시 연 쪽 수"
        );
    }
}
