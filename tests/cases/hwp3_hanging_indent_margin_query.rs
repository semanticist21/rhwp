//! HWP3 내어쓰기 문단의 왼쪽 여백 조회가 HWP로 저장해 다시 연 문서와 같은지 본다.
//! HWP3 파서는 여백을 HWP5처럼 첫 줄 기준으로 옮겨 두는데(#7172), 조회가 내어쓰기를 한 번 더
//! 빼서 음수 여백까지 보였고 HWP 저장본과 값이 달랐다(hwp3-sample16 문단 5·23).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use serde_json::Value;
use std::path::PathBuf;

fn left_and_indent(core: &DocumentCore, paragraph: usize) -> (f64, f64) {
    let props: Value =
        serde_json::from_str(&core.get_para_properties_at_native(0, paragraph).unwrap()).unwrap();
    (
        props["marginLeft"].as_f64().unwrap(),
        props["indent"].as_f64().unwrap(),
    )
}

#[test]
fn hwp3_hanging_indent_margin_matches_hwp_save() {
    let source = "samples/hwp3-sample16.hwp";
    let bytes =
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(source)).expect(source);
    let core = DocumentCore::from_bytes(&bytes).expect("문서 로드");
    let hwp = DocumentCore::from_bytes(&core.export_hwp_native().expect("HWP 저장"))
        .expect("HWP 저장본 로드");
    for paragraph in [5, 23] {
        let (left, indent) = left_and_indent(&core, paragraph);
        assert!(indent < 0.0, "문단 {paragraph}는 내어쓰기 문단이다");
        assert!(
            left >= 0.0,
            "문단 {paragraph} 왼쪽 여백은 음수가 아니다: {left}"
        );
        assert_eq!(
            (left, indent),
            left_and_indent(&hwp, paragraph),
            "문단 {paragraph}: HWP3와 HWP 저장본의 여백 조회"
        );
    }
}
