//! 고정형: 넣은 글을 바로 지운 HWP5 문서는 편집 화면·HWP 저장본·HWPX 저장본 모두 한컴이 원본을
//! 연 쪽 수다. 주석 갱신 2026-12-11 15:07 KST.
//!
//! 측정: 2026-12-11, 한컴 오피스 HWP 12.30(Mac)에서 연 문서의 상태 표시줄 쪽 수.
//! 시각 실루엣 TSV(Native/fresh WASM)는 측정하지 않았다 — 이 검사는 쪽 수만 고정한다.
//! - `samples/issue8715/20579561_sangju_ltc_designation_criteria.hwp`: 원본 8쪽. 아래 편집의
//!   HWP·HWPX 저장본도 8쪽.
//!
//! 문서 전체의 편집 여부로 칸 안 중첩 표의 저장 프레임까지 버려, 다른 문단에 넣은 글을 지우기만
//! 해도 중첩 표 행이 자라 8쪽 문서가 9쪽이 됐다.

#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;

fn open(bytes: &[u8]) -> DocumentCore {
    DocumentCore::from_bytes(bytes).expect("문서를 연다")
}

/// 넣은 글을 바로 지운 편집은 문서를 원본 그대로 되돌리므로 원본 저장 조판을 그대로 쓴다.
/// 한컴은 원본을 8쪽으로 연다(2026-12-11, 한컴 오피스 HWP 12.30 Mac).
#[test]
fn reverted_body_edit_keeps_source_page_count() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/samples/issue8715/20579561_sangju_ltc_designation_criteria.hwp"
    );
    let mut core = open(&std::fs::read(path).expect("샘플을 읽는다"));
    assert_eq!(core.page_count(), 8, "원본 쪽 수");
    core.insert_text_native(0, 0, 0, "가").expect("글을 넣는다");
    core.delete_text_native(0, 0, 0, 1)
        .expect("넣은 글을 지운다");
    assert_eq!(core.page_count(), 8, "되돌린 편집 화면의 쪽 수");
    let hwp = core.export_hwp_native().expect("HWP로 저장한다");
    assert_eq!(open(&hwp).page_count(), 8, "HWP 저장본을 다시 연 쪽 수");
    let hwpx = core.export_hwpx_native().expect("HWPX로 저장한다");
    assert_eq!(open(&hwpx).page_count(), 8, "HWPX 저장본을 다시 연 쪽 수");
}
