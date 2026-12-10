//! 관계형 — 종이 기준 도형이 든 긴 문단에 각주를 넣고 HWPX로 저장해도 다시 연 쪽 수가 편집 화면과 같다.
//! 주석 갱신: 2026-12-10 12:58 KST (tests/ 에서 tests/cases/ 로 옮김)
//! 시각 측정: 해당 없음 — 같은 엔진의 편집 화면·저장본·원본 사이 관계만 견준다.
//!
//! issue9807 narrow-portrait 첫 문단에 각주를 넣으면 화면은 6쪽인데, HWPX 저장본을 다시 열면
//! 첫 쪽이 비고 2,100자가 둘째 쪽 한 장에 몰려 종이 밖으로 넘쳤다.

use rhwp::document_core::DocumentCore;

#[test]
fn footnote_in_paper_shape_paragraph_reopens_with_live_pages() {
    for sample in [
        "samples/issue9807/narrow-portrait.hwp",
        "samples/issue9807/paper-shapes-before-conversion.hwp",
    ] {
        let bytes = std::fs::read(sample).expect("샘플");
        let mut core = DocumentCore::from_bytes(&bytes).expect("열기");
        core.insert_footnote_native(0, 0, 1).expect("각주 넣기");
        let live = core.page_count();
        let saved = core.export_hwpx_native().expect("HWPX 저장");
        let reopened = DocumentCore::from_bytes(&saved).expect("다시 열기");
        assert_eq!(reopened.page_count(), live, "{sample}");
    }
}

#[test]
fn footnote_beside_a_new_header_reopens_with_live_pages() {
    let bytes = std::fs::read("samples/issue9807/narrow-portrait.hwp").expect("샘플");
    let mut core = DocumentCore::from_bytes(&bytes).expect("열기");
    core.create_header_footer_native(0, true, 0)
        .expect("머리말 만들기");
    core.insert_footnote_native(0, 0, 1).expect("각주 넣기");
    let live = core.page_count();
    let saved = core.export_hwpx_native().expect("HWPX 저장");
    let reopened = DocumentCore::from_bytes(&saved).expect("다시 열기");
    assert_eq!(reopened.page_count(), live, "머리말과 각주");
}
