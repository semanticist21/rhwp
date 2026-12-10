//! 관계형 — 새 번호(`nwno`)를 0x12로 실은 HWP5 문단도 HWPX로 그대로 저장된다.
//! 주석 갱신: 2026-12-10 12:58 KST (tests/ 에서 tests/cases/ 로 옮김)
//! 시각 측정: 해당 없음 — 같은 엔진의 편집 화면·저장본·원본 사이 관계만 견준다.
//!
//! multi-table-001 17번 문단은 `[표][새 번호]`만 있다. 파서가 0x12마다 자동 번호 자리표 공백을
//! 만들자 HWPX 저장이 그 공백을 표 앞에 써서, 다시 연 개체 자리가 [0,1]에서 [1,1]로 바뀌고
//! 앱 저장 자기 검증이 저장을 막았다.

use rhwp::document_core::DocumentCore;

#[test]
fn new_number_stored_as_auto_number_code_keeps_its_place_in_hwpx() {
    let bytes = std::fs::read("samples/multi-table-001.hwp").expect("샘플");
    let core = DocumentCore::from_bytes(&bytes).expect("열기");
    let para = &core.document().sections[0].paragraphs[17];
    assert_eq!(para.text, "", "새 번호는 보이는 글자가 없다");
    for saved in [
        core.export_hwpx_native().expect("HWPX 저장"),
        core.export_hwp_native().expect("HWP 저장"),
    ] {
        let reopened = DocumentCore::from_bytes(&saved).expect("다시 열기");
        let again = &reopened.document().sections[0].paragraphs[17];
        assert_eq!(again.text, para.text);
        assert_eq!(
            again.control_text_positions(),
            para.control_text_positions()
        );
    }
}
