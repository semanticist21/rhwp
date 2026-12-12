//! 관계형: 거대 셀 안 중첩 표가 쪽에서 나뉘는 문서의 바깥 표에 줄을 넣은 뒤 화면 문서와 HWP·HWPX 재열기본의 쪽 수와 뒤 제목의 쪽 소속을 견준다.
//! 주석 갱신: 2026-12-12 (Asia/Seoul). 새 파일이라 직전 파일 커밋이 없다.
//! 래스터 시각 일치율은 측정하지 않았고 절대 좌표는 고정하지 않는다. 세 경로가 같은 문서를 같은
//! 쪽으로 짜는지만 보며 한컴 쪽 수는 고정하지 않는다.
//! 근거: `issue1949` 첫 표 첫째 줄 아래에 줄을 넣으면 거대 셀 안 컷이 옮겨 가 102쪽이 중첩 표
//! "공기역학 조종장치"의 여섯째 행 앞에서 끊긴다. 그 컷은 host 사다리로 적을 수 없는데 저장본은
//! 한컴이 옛 컷에 남긴 자식 표 개체 높이(첫 행만 담은 첫 조각)를 그대로 내보내, 다시 연 문서가
//! 둘째 행 앞에서 쪽을 넘기고 뒤 쪽이 모두 밀렸다(화면 115쪽, 재열기 116쪽).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::wasm_api::HwpDocument;

const NEEDLE: &str = "11.2.8.2 동력장치 조작 손잡이";

/// 목차에도 같은 제목이 있어 본문이 놓이는 100~110쪽만 찾는다.
fn page_of(doc: &HwpDocument) -> u32 {
    (99..110.min(doc.page_count()))
        .find(|&page| {
            doc.get_page_text_layout_native(page)
                .is_ok_and(|layout| layout.contains(NEEDLE))
        })
        .unwrap_or_else(|| panic!("'{NEEDLE}' 글이 없다"))
}

#[test]
fn nested_row_cut_moved_by_outer_row_insert_matches_saved_reopen() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("samples/issue1949_giant_cell_nested_tables_perf.hwpx");
    let source = std::fs::read(path).unwrap();
    for row in [0, 2] {
        let mut doc = HwpDocument::from_bytes(&source).unwrap();
        doc.insert_table_row_native(0, 0, 2, row, true)
            .expect("첫 표 줄 넣기");
        let live = (doc.page_count(), page_of(&doc));
        assert_eq!(live.0, 115, "행 {row} 아래에 줄을 넣은 뒤 화면 쪽 수");
        for bytes in [
            doc.export_hwp_native().unwrap(),
            doc.export_hwpx_native().unwrap(),
        ] {
            let reopened = HwpDocument::from_bytes(&bytes).unwrap();
            assert_eq!(
                (reopened.page_count(), page_of(&reopened)),
                live,
                "화면 문서와 재열기본의 (쪽 수, 뒤 제목 쪽)"
            );
        }
    }
}
