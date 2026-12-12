//! 관계형: 다단 영역이 바뀌는 문서에 표를 넣은 뒤 화면 문서와 HWP·HWPX 재열기본의 쪽 수와 끝 영역 글의 쪽 소속을 견준다.
//! 주석 갱신: 2026-12-12 (Asia/Seoul). 새 파일이라 직전 파일 커밋이 없다.
//! 래스터 시각 일치율은 측정하지 않았고 절대 좌표·한컴 쪽 수를 고정하지 않는다. 세 경로가 같은
//! 문서를 같은 쪽 수로 짜는지만 본다.
//! 근거: `multicol-first-5669.hwp` 첫 문단 앞에 2x2 표를 넣으면 rhwp가 편집 뒤 문단 줄을 합성 줄(bit 31)
//! 로 다시 만든다. 한컴 저장 줄은 영역마다 vpos를 0에서 다시 세지만 합성 줄은 구역 처음부터 이어
//! 세는데, 둘째 영역을 닫을 때 그것을 영역 높이로 읽어 영역 원점에 더하는 바람에 셋째 영역이 앞 영역 높이만큼 더 내려가 `끝 한 단`이 둘째 쪽으로 밀렸다
//! (화면·HWP 2쪽). HWPX 저장은 합성 줄을 내지 않아 재열기본은 흐름 높이로 1쪽에 짰다.
//! macOS 한컴 HWP는 같은 HWPX를 2쪽으로 보이지만 1쪽에 첫 영역만 두는 다른 배치라 이 검사의
//! 기대값으로 쓰지 않는다(2026-12-12 화면 확인).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::wasm_api::HwpDocument;

fn page_of(doc: &HwpDocument, needle: &str) -> u32 {
    (0..doc.page_count())
        .find(|&page| {
            doc.get_page_text_layout_native(page)
                .is_ok_and(|layout| layout.contains(needle))
        })
        .unwrap_or_else(|| panic!("'{needle}' 글이 없다"))
}

#[test]
fn zone_after_synthetic_lines_matches_saved_reopen() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("samples/section_column_spacing/multicol-first-5669.hwp");
    let mut doc = HwpDocument::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    doc.create_table_native(0, 0, 0, 2, 2).expect("2x2 표");
    let live = (doc.page_count(), page_of(&doc, "끝 한 단"));
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let reopened = HwpDocument::from_bytes(&bytes).unwrap();
        assert_eq!(
            (reopened.page_count(), page_of(&reopened, "끝 한 단")),
            live,
            "화면 문서와 재열기본의 (쪽 수, `끝 한 단` 쪽)"
        );
    }
}
