//! 관계형 — 쪽 끝까지 찬 문서 맨 위에 표를 넣고 HWPX로 저장해도 다시 연 쪽 수가 편집 화면과 같다.
//! 주석 갱신: 2026-12-10 12:58 KST (tests/ 에서 tests/cases/ 로 옮김)
//! 시각 측정: 해당 없음 — 같은 엔진의 편집 화면·저장본·원본 사이 관계만 견준다.
//!
//! para-unit-01 맨 위에 표를 넣으면 화면은 2쪽인데 HWPX 저장본을 다시 열면 3쪽이 됐다.
//! 표 문단의 합성 줄을 HWPX가 빼서(#5847) 다시 연 문서는 둘째 쪽 맨 위였던 문단의 낡은
//! vpos 0 을 쪽 경계로 믿고, 둘째 쪽에 앞 문단 꼬리만 남긴 채 쪽을 넘겼다.

use rhwp::document_core::DocumentCore;

#[test]
fn table_at_top_reopens_from_hwpx_with_live_pages() {
    let bytes = std::fs::read("samples/para-unit-01.hwp").expect("샘플");
    for treat_as_char in [false, true] {
        let mut core = DocumentCore::from_bytes(&bytes).expect("열기");
        core.create_table_ex_native(0, 0, 0, 2, 2, treat_as_char, None, None)
            .expect("표 넣기");
        let live = core.page_count();
        let paragraphs = core.document().sections[0].paragraphs.len();
        for (format, saved) in [
            ("hwpx", core.export_hwpx_native().expect("HWPX 저장")),
            ("hwp", core.export_hwp_native().expect("HWP 저장")),
        ] {
            let reopened = DocumentCore::from_bytes(&saved).expect("다시 열기");
            assert_eq!(
                reopened.page_count(),
                live,
                "{format} treat_as_char={treat_as_char}"
            );
            assert_eq!(
                reopened.document().sections[0].paragraphs.len(),
                paragraphs,
                "{format} treat_as_char={treat_as_char}"
            );
        }
    }
}
