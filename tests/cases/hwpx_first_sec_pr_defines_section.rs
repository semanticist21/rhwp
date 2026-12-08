//! 한 구역 XML에 secPr 이 여럿이면 첫 secPr 이 구역 정의가 되는지 본다. 한컴은 그 자리마다
//! 구역을 나누고 첫 구역에 첫 secPr 을 쓴다. 마지막 secPr 로 덮어 HWP 저장본의 첫 구역
//! 여백이 바뀌었다(issue2019 서식, 한컴 12.30에서 왼쪽 23.8mm → 26.8mm).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::DocumentCore;
use std::path::PathBuf;

fn margins(core: &DocumentCore, section: usize) -> (u32, u32, u32, u32) {
    let page = &core.document().sections[section].section_def.page_def;
    (
        page.margin_left,
        page.margin_right,
        page.margin_top,
        page.margin_bottom,
    )
}

#[test]
fn first_sec_pr_defines_the_section() {
    let source = "samples/hwpx/issue2019_floating_form_74312.hwpx";
    let bytes =
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(source)).expect(source);
    let core = DocumentCore::from_bytes(&bytes).expect("문서 로드");
    // 원본 첫 secPr: left 6750 right 4950 top 4225 bottom 3025 (마지막은 7600·5800·4135·2935)
    assert_eq!(margins(&core, 0), (6750, 4950, 4225, 3025), "HWPX 첫 구역");
    let pages = core.page_count();

    let hwp = DocumentCore::from_bytes(&core.export_hwp_native().expect("HWP 저장"))
        .expect("HWP 저장본 로드");
    assert_eq!(hwp.document().sections.len(), 10, "secPr 마다 구역");
    assert_eq!(
        margins(&hwp, 0),
        (6750, 4950, 4225, 3025),
        "HWP 저장본 첫 구역"
    );
    assert_eq!(
        margins(&hwp, 9),
        (7600, 5800, 4135, 2935),
        "HWP 저장본 끝 구역"
    );
    // 한컴 12.30은 원본과 우리 HWP 저장본 모두 18쪽으로 연다.
    assert_eq!(pages, 18, "HWPX 쪽 수");
}
