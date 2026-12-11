//! [#8715] 관계형·고정형 회귀 — 편집한 HWP5 문서를 저장해 다시 열면 편집 화면과 같은 쪽 나눔이다.
//!
//! 주석 갱신: 2026-12-12 03:40 KST, 새 파일. 시각 측정 없음(쪽 수만 한/글 12.30 상태 표시줄로 확인).
//!
//! 입력: `samples/issue8715/20579561_sangju_ltc_designation_criteria.hwp`(원본 8쪽, 한/글 2020 PDF
//! `pdf/issue8715/20579561_sangju_ltc_designation_criteria-2020.pdf` 8쪽). 첫 문단 끝에서 문단을
//! 나누면 편집 화면은 9쪽이고, 한/글 12.30(macOS)도 그 저장본을 9쪽으로 연다(2026-12-12 확인).
//! 저장본은 16×3 표 칸의 옛 저장 되감김(한/글 원본의 7·8쪽 경계)을 지닌다. 다시 연 문서가 그
//! 되감김을 쪽 경계로 믿으면 7쪽의 행 9~12 조각이 592.3px 로 남은 471.3px 를 넘어 8쪽이 됐다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;

const SAMPLE: &str = "samples/issue8715/20579561_sangju_ltc_designation_criteria.hwp";

#[test]
fn saved_paragraph_split_reopens_with_the_edited_pages() {
    let bytes = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(SAMPLE))
        .expect("sample");
    let original = DocumentCore::from_bytes(&bytes).unwrap();
    assert_eq!(original.page_count(), 8, "한/글 2020 PDF 쪽 수");
    // 편집하지 않은 저장본은 원본과 같은 쪽 수다.
    let untouched = DocumentCore::from_bytes(&original.export_hwp_native().unwrap()).unwrap();
    assert_eq!(untouched.page_count(), original.page_count());

    let mut core = original;
    let end = core.get_paragraph_length_native(0, 0).unwrap();
    core.split_paragraph_native(0, 0, end, None).unwrap();
    let edited = core.page_count();
    assert_eq!(edited, 9, "한/글 12.30 이 같은 저장본을 연 쪽 수");
    for (format, saved) in [
        ("hwp", core.export_hwp_native().unwrap()),
        ("hwpx", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&saved).unwrap();
        assert_eq!(
            reopened.page_count(),
            edited,
            "{format}: 편집 화면과 같은 쪽 수"
        );
    }
}
