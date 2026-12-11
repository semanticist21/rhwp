//! 고정형: 쪽 나눔 문단 앞에서 문단을 나눈 HWP는 편집 화면·HWP 저장본·HWPX 저장본 모두 한컴과
//! 같은 쪽 수다. 주석 갱신 2026-12-11 KST.
//!
//! 측정: 2026-12-11, 한컴 오피스 HWP 12.30(Mac)에서 연 무결성 검사기 편집(맨 앞 표 칸 글·둘째 쪽
//! 문단에 글·굵게·문단 나누기)의 HWP 저장본 상태 표시줄 쪽 수 12. 이 검사는 그중 쪽 수를 바꾸는
//! 문단 나누기만 재현한다. 원본 독립 Print `pdf/issue8478/span_page_bottom-2020.pdf`도 12쪽.
//! 시각 실루엣 TSV(Native/fresh WASM)는 측정하지 않았다 — 이 검사는 쪽 수만 고정한다.
//!
//! 문단 나누기로 생긴 새 문단은 저장 좌표가 없는 placeholder 라, 그 뒤 쪽 나눔 문단의 되감김을
//! placeholder 첫 vpos(0)와 견줘 리셋으로 보지 못하고 저장 원점(0)을 흐름에 이었다. 저장본의 3쪽
//! 간격 표가 3200HU 아래에서 시작해 다시 열면 Q 표가 통째로 다음 쪽으로 밀려 12쪽 문서가 13쪽이
//! 됐다.

#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;

fn open(bytes: &[u8]) -> DocumentCore {
    DocumentCore::from_bytes(bytes).expect("문서를 연다")
}

#[test]
fn split_before_page_break_paragraph_keeps_page_count_after_reopen() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/samples/issue8478/span_page_bottom-2020.hwp"
    );
    let mut core = open(&std::fs::read(path).expect("샘플을 읽는다"));
    assert_eq!(core.page_count(), 12, "원본 쪽 수");
    // 2쪽 'P 뒤' 문단 끝에서 나눈다. 다음 문단(3쪽 간격 표)은 쪽 나눔 문단이다.
    core.split_paragraph_native(0, 2, 3, None)
        .expect("문단을 나눈다");
    assert_eq!(core.page_count(), 12, "편집 화면의 쪽 수");
    for (name, bytes) in [
        ("HWP", core.export_hwp_native().expect("HWP로 저장한다")),
        ("HWPX", core.export_hwpx_native().expect("HWPX로 저장한다")),
    ] {
        assert_eq!(
            open(&bytes).page_count(),
            12,
            "{name} 저장본을 다시 연 쪽 수"
        );
    }
}
