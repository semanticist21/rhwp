//! 관계형 — 쪽 끝까지 찬 문서의 앞쪽 편집이 내용을 밀어도, 다음 쪽 맨 위였던 문단의 낡은 vpos 0 으로 거의 빈 쪽을 만들지 않고 편집 화면과 저장본의 쪽 수가 같다.
//! 주석 갱신: 2026-12-10 12:58 KST (tests/ 에서 tests/cases/ 로 옮김)
//! 시각 측정: 해당 없음 — 같은 엔진의 편집 화면·저장본·원본 사이 관계만 견준다.
//!
//! para-unit-01은 2쪽이고 둘째 쪽에 여유가 크다. 맨 위에서 Enter를 두 번 치면 3쪽이 되며
//! 둘째 쪽에 앞 문단 꼬리 몇 줄만 남았고, 첫 빈 문단에 240자를 치면 화면은 3쪽인데 저장본을
//! 다시 열면 2쪽이었다(편집 세션만 낡은 저장 경계 판정을 껐다). 첫 문단 끝에서 Enter를
//! 치면 쪽 수는 같아도 화면만 14번 문단 끝 줄을 첫 쪽 본문 아래 여백에 두었다(다시 열면
//! 그 줄은 둘째 쪽으로 간다). 그래서 쪽 수와 함께 쪽마다 놓인 문단·줄 조각도 견준다.

use rhwp::document_core::DocumentCore;

/// 쪽마다 놓인 문단 조각(문단 번호와 줄 범위). 좌표는 보지 않는다.
fn placement(core: &DocumentCore) -> Vec<String> {
    core.dump_page_items(None)
        .lines()
        .filter_map(|line| {
            let line = line.trim();
            if line.starts_with("=== ") {
                return Some("쪽".to_string());
            }
            let kind = line.split_whitespace().next()?;
            if !kind.ends_with("Paragraph") {
                return None;
            }
            let pi = line.split_whitespace().find(|w| w.starts_with("pi="))?;
            let lines = line.split_whitespace().find(|w| w.starts_with("lines="));
            Some(format!("{pi} {}", lines.unwrap_or("")))
        })
        .collect()
}

fn assert_pages_kept(core: &mut DocumentCore, original: u32, case: &str) {
    let live = core.page_count();
    assert_eq!(
        live, original,
        "{case}: 둘째 쪽 여유 안의 편집은 쪽을 늘리지 않는다"
    );
    for (format, saved) in [
        ("hwpx", core.export_hwpx_native().expect("HWPX 저장")),
        ("hwp", core.export_hwp_native().expect("HWP 저장")),
    ] {
        let reopened = DocumentCore::from_bytes(&saved).expect("다시 열기");
        assert_eq!(reopened.page_count(), live, "{case} {format}");
        assert_eq!(
            placement(&reopened),
            placement(core),
            "{case} {format}: 쪽별 문단 조각"
        );
    }
}

#[test]
fn edits_that_push_content_keep_live_and_saved_pages() {
    let bytes = std::fs::read("samples/para-unit-01.hwp").expect("샘플");
    let original = DocumentCore::from_bytes(&bytes).expect("열기").page_count();

    let mut core = DocumentCore::from_bytes(&bytes).expect("열기");
    core.split_paragraph_native(0, 2, 0, None).expect("Enter");
    core.split_paragraph_native(0, 2, 0, None).expect("Enter");
    assert_pages_kept(&mut core, original, "Enter 두 번");

    let mut core = DocumentCore::from_bytes(&bytes).expect("열기");
    core.insert_text_native(0, 1, 0, &"가나다라마바사아".repeat(30))
        .expect("글자 넣기");
    assert_pages_kept(&mut core, original, "240자 입력");

    let mut core = DocumentCore::from_bytes(&bytes).expect("열기");
    let end = core.document().sections[0].paragraphs[0]
        .text
        .chars()
        .count();
    core.split_paragraph_native(0, 0, end, None).expect("Enter");
    assert_pages_kept(&mut core, original, "첫 문단 끝 Enter");
}
