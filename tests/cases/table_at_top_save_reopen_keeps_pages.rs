//! 관계형: 문서 첫머리에 표를 넣은 편집 화면과 그 HWP·HWPX 저장본을 다시 연 쪽 배치의 일치.
//! 주석 갱신: 2026-12-10T16:40:00+09:00 (새 파일).
//! 측정: 시각 측정 없음 — px 좌표·쪽수 고정값을 쓰지 않는다. 같은 편집 문서의 live 조판을 기준으로
//! 재열기 쪽수와 문단별 첫 쪽 소속을 비교하는 관계 검사다. 원본 task2093·para-unit-01 의 독립
//! 한컴 PDF 대조는 기존 기록(pdf/task2093) 범위이며 이 편집 저장본의 한컴 PDF는 없다(미측정).
//! 열 때 줄 없는 첫머리 문단(새 표와 나뉜 문단) 뒤의 저장 줄은 표 높이만큼 옮겨진다. 옮기지 않은
//! 다음 문단의 원래 vpos 를 옮긴 좌표와 견주면 없던 되감김이 생겨, HWPX 재열기만 쪽을 하나 더 열었다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;

fn first_pages(core: &mut DocumentCore) -> Vec<u32> {
    let count = core.document().sections[0].paragraphs.len();
    (0..count)
        .map(|pi| {
            core.pages_covering_paragraphs(&[(0, pi)])
                .and_then(|pages| pages.first().copied())
                .unwrap_or(u32::MAX)
        })
        .collect()
}

fn table_at_top(path: &str) -> DocumentCore {
    let bytes = std::fs::read(path).unwrap();
    let mut core = DocumentCore::from_bytes(&bytes).unwrap();
    core.split_paragraph_native(0, 0, 0, None).unwrap();
    core.create_table_native(0, 0, 0, 2, 2).unwrap();
    core
}

#[test]
fn table_at_top_save_reopen_keeps_page_ownership() {
    for path in [
        "samples/task2093/saved_single_line_spacing_after.hwpx",
        "samples/para-unit-01.hwp",
    ] {
        let mut live = table_at_top(path);
        let live_pages = live.page_count();
        let live_first = first_pages(&mut live);
        for (format, saved) in [
            ("hwp", live.export_hwp_native().unwrap()),
            ("hwpx", live.export_hwpx_native().unwrap()),
        ] {
            let mut reopened = DocumentCore::from_bytes(&saved).unwrap();
            assert_eq!(
                reopened.page_count(),
                live_pages,
                "{path} {format}: 다시 연 쪽수가 편집 화면과 달라졌다"
            );
            assert_eq!(
                first_pages(&mut reopened),
                live_first,
                "{path} {format}: 다시 연 문단의 첫 쪽이 편집 화면과 달라졌다"
            );
        }
    }
}

/// 반례: 편집하지 않은 원본을 HWPX 로 저장해 다시 열면 원본의 저장 쪽 경계가 그대로 유지된다.
#[test]
fn unedited_hwpx_save_keeps_stored_page_boundaries() {
    for path in [
        "samples/task2093/saved_single_line_spacing_after.hwpx",
        "samples/para-unit-01.hwp",
    ] {
        let bytes = std::fs::read(path).unwrap();
        let mut original = DocumentCore::from_bytes(&bytes).unwrap();
        let mut reopened =
            DocumentCore::from_bytes(&original.export_hwpx_native().unwrap()).unwrap();
        assert_eq!(reopened.page_count(), original.page_count(), "{path}");
        assert_eq!(
            first_pages(&mut reopened),
            first_pages(&mut original),
            "{path}"
        );
    }
}
