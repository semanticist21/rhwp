//! 관계형: 위에 표를 넣은 뒤에도 떠 있는 그림(위아래 배치) 다음 문단이 그 그림 아래에서 시작하고,
//! 저장해 다시 연 쪽 수가 편집 화면과 같은지 견준다.
//! 주석 갱신: 2026-12-10T21:30:00+09:00 (새 파일).
//! 측정: 시각 측정 없음 — px 고정값 없이 같은 쪽의 표 아래끝과 다음 문단 첫 줄의 앞뒤 관계만 본다.
//! 입력: `samples/issue8855/36388005-host-below-header-table.hwpx`. 첫 문단 끝을 나눠 2×2 표를 넣고
//! 표 뒤 빈 문단을 합치면(AI 표 넣기와 같은 순서) 원본 6번 문단의 위아래 배치 그림 다음 문단이 그림 위로 올라와
//! 겹쳤고, HWPX 재열기만 쪽을 하나 더 열었다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use serde_json::Value;

/// (쪽, 개체 아래끝, 다음 문단 첫 줄 위) — 개체를 가진 문단 `host` 기준.
fn wrap_relation(core: &DocumentCore, host: usize) -> Option<(u32, f64, f64)> {
    for page in 0..core.page_count() {
        let controls: Value =
            serde_json::from_str(&core.get_page_control_layout_native(page).unwrap()).unwrap();
        let Some(table) = controls["controls"]
            .as_array()
            .unwrap()
            .iter()
            .find(|c| c["paraIdx"] == host as u64 && c["secIdx"] == 0)
        else {
            continue;
        };
        let bottom = table["y"].as_f64().unwrap() + table["h"].as_f64().unwrap();
        let runs: Value =
            serde_json::from_str(&core.get_page_text_layout_native(page).unwrap()).unwrap();
        let next = runs["runs"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|r| r["paraIdx"] == (host + 1) as u64 && r["parentParaIdx"].is_null())
            .map(|r| r["y"].as_f64().unwrap())
            .fold(f64::INFINITY, f64::min);
        return Some((page, bottom, next));
    }
    None
}

fn edited(merge: bool) -> DocumentCore {
    let bytes = std::fs::read("samples/issue8855/36388005-host-below-header-table.hwpx").unwrap();
    let mut core = DocumentCore::from_bytes(&bytes).unwrap();
    let end = core.document().sections[0].paragraphs[0].char_count as usize;
    let end = end.min(
        core.document().sections[0].paragraphs[0]
            .text
            .chars()
            .count(),
    );
    core.split_paragraph_native(0, 0, end, None).unwrap();
    core.create_table_native(0, 1, 0, 2, 2).unwrap();
    if merge {
        core.merge_paragraph_native(0, 2).unwrap();
    }
    core
}

#[test]
fn table_above_keeps_text_below_wrapped_table_and_saved_pages() {
    for merge in [false, true] {
        let live = edited(merge);
        // 나누기와 표 넣기로 문단이 둘(합치면 하나) 늘었다. 원본 6번이 떠 있는 그림 문단이다.
        let host = if merge { 7 } else { 8 };
        let (page, bottom, next) = wrap_relation(&live, host).expect("떠 있는 그림");
        assert!(
            next.is_infinite() || next + 0.5 >= bottom,
            "merge={merge}: {page}쪽 그림 아래끝 {bottom} 위로 다음 문단이 {next}에서 시작했다"
        );
        for (format, saved) in [
            ("hwp", live.export_hwp_native().unwrap()),
            ("hwpx", live.export_hwpx_native().unwrap()),
        ] {
            let reopened = DocumentCore::from_bytes(&saved).unwrap();
            let (page, bottom, next) = wrap_relation(&reopened, host).expect("떠 있는 그림");
            assert!(
                next.is_infinite() || next + 0.5 >= bottom,
                "merge={merge} {format}: {page}쪽 그림 아래끝 {bottom} 위로 다음 문단이 {next}에서 시작했다"
            );
            assert_eq!(
                reopened.page_count(),
                live.page_count(),
                "merge={merge} {format}: 다시 연 쪽 수가 편집 화면과 달라졌다"
            );
        }
    }
}
