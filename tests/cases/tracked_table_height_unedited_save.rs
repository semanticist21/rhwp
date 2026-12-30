//! 편집하지 않은 변경 추적 문서를 저장해도 여러 쪽에 걸친 표 높이와 쪽 수가 그대로인지 본다.
//! 문서를 열 때 변경 추적 칸의 보이는 글을 다시 짠 줄을 저장이 편집으로 보고, 표 높이(sz)를
//! 행 높이 합(60337 → 126823)으로 키웠다. 다시 열면 표가 길어져 쪽이 8 → 9로 늘었다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::DocumentCore;
use std::path::PathBuf;

fn table_heights(core: &DocumentCore) -> Vec<u32> {
    core.document()
        .sections
        .iter()
        .flat_map(|s| &s.paragraphs)
        .flat_map(|p| &p.controls)
        .filter_map(|c| match c {
            Control::Table(t) => Some(t.written_height.unwrap_or(t.common.height)),
            _ => None,
        })
        .collect()
}

#[test]
fn unedited_tracked_document_keeps_table_heights_and_pages() {
    let source = "samples/issue9026/press_release_orphan_hidden_end.hwpx";
    let bytes =
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(source)).expect(source);
    let core = DocumentCore::from_bytes(&bytes).expect("문서 로드");
    let heights = table_heights(&core);
    assert!(heights.contains(&60337), "표본의 여러 쪽 표: {heights:?}");
    for (format, saved) in [
        ("hwpx", core.export_hwpx_native().expect("HWPX 저장")),
        ("hwp", core.export_hwp_native().expect("HWP 저장")),
    ] {
        let reopened = DocumentCore::from_bytes(&saved).expect("저장본 로드");
        assert_eq!(table_heights(&reopened), heights, "{format} 표 높이");
        assert_eq!(reopened.page_count(), core.page_count(), "{format} 쪽 수");
    }
}
