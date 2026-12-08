//! 변경 추적 범위의 끝 표지가 겹치거나 짝 없이 남은 실문서를 HWP로 저장해도 보이는 글이 그대로인지 본다.
//! HWP 쓰기는 짝 없는 끝 표지를 앞 문단에서 시작한 범위로 보고 문단 처음부터 덮었다. 이미 닫은 범위의
//! 겹친 끝까지 그렇게 쓰면, 다시 열 때 문단 글 대부분이 지운 글이 되어 사라졌다(보도자료 137자 → 6자).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::DocumentCore;
use std::path::PathBuf;

fn visible(core: &DocumentCore) -> Vec<Vec<String>> {
    core.document()
        .sections
        .iter()
        .map(|s| s.paragraphs.iter().map(|p| p.text.clone()).collect())
        .collect()
}

fn keeps_visible_text_through_hwp(source: &str) {
    let bytes =
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(source)).expect(source);
    let core = DocumentCore::from_bytes(&bytes).expect("문서 로드");
    let saved = DocumentCore::from_bytes(&core.export_hwp_native().expect("HWP 저장"))
        .expect("HWP 저장본 로드");
    let (before, after) = (visible(&core), visible(&saved));
    assert_eq!(before.len(), after.len(), "{source} 구역 수");
    for (s, (a, b)) in before.iter().zip(&after).enumerate() {
        assert_eq!(a.len(), b.len(), "{source} 구역 {s} 문단 수");
        for (p, (x, y)) in a.iter().zip(b).enumerate() {
            assert_eq!(x, y, "{source} 구역 {s} 문단 {p} 글");
        }
    }
}

#[test]
fn repeated_end_of_a_closed_range_keeps_text_through_hwp() {
    keeps_visible_text_through_hwp("samples/issue9026/press_release_repeated_hidden_end.hwpx");
}

#[test]
fn orphan_and_repeated_ends_keep_text_through_hwp() {
    keeps_visible_text_through_hwp("samples/issue9026/press_release_orphan_hidden_end.hwpx");
}

#[test]
fn tracked_press_release_keeps_text_through_hwp() {
    keeps_visible_text_through_hwp("samples/issue9079/black_stork_restoration_press_release.hwpx");
}
