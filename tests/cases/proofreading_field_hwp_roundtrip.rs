//! HWPX의 교정 부호(붙임표·띄움표) 필드가 HWP로 저장해 다시 연 뒤 HWPX로 저장해도 남는지 본다.
//! 종류표에 없는 교정 부호는 HWP ctrl_id 0으로 쓰여, 다시 연 HWP에서 필드가 아닌 낯선 컨트롤이
//! 되고 HWPX 저장이 그 자리를 버렸다(변경 추적 보도자료의 붙임표·띄움표).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::DocumentCore;
use std::path::PathBuf;

/// 본문 문단마다 교정 부호 필드의 (문단, command).
fn revision_fields(core: &DocumentCore) -> Vec<(usize, String)> {
    let mut out = Vec::new();
    for (p, para) in core
        .document()
        .sections
        .iter()
        .flat_map(|s| &s.paragraphs)
        .enumerate()
    {
        for ctrl in &para.controls {
            if let Control::Field(f) = ctrl {
                if f.command.starts_with("$Revision") {
                    out.push((p, f.command.clone()));
                }
            }
        }
    }
    out
}

#[test]
fn proofreading_attach_and_sign_survive_hwp_then_hwpx() {
    let source = "samples/issue9026/press_release_orphan_hidden_end.hwpx";
    let bytes =
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(source)).expect(source);
    let core = DocumentCore::from_bytes(&bytes).expect("문서 로드");
    let before = revision_fields(&core);
    assert!(
        before.iter().any(|(_, c)| c.starts_with("$RevisionAttach"))
            && before.iter().any(|(_, c)| c.starts_with("$RevisionSign")),
        "표본에 붙임표·띄움표가 있어야 한다: {before:?}"
    );
    let hwp = DocumentCore::from_bytes(&core.export_hwp_native().expect("HWP 저장"))
        .expect("HWP 저장본 로드");
    assert_eq!(revision_fields(&hwp), before, "HWP 저장본");
    let hwpx_bytes = hwp.export_hwpx_native().expect("HWPX 저장");
    let hwpx = DocumentCore::from_bytes(&hwpx_bytes).expect("HWPX 저장본 로드");
    assert_eq!(revision_fields(&hwpx), before, "HWP→HWPX 저장본");
    // 종류도 상호참조로 굳지 않고 원본 type 으로 돌아온다.
    let section =
        String::from_utf8_lossy(&zip_entry(&hwpx_bytes, "Contents/section0.xml")).into_owned();
    assert!(section.contains("type=\"PROOFREADING_MARKS_ATTACH\""));
    assert!(section.contains("type=\"PROOFREADING_MARKS_SIGN\""));
}

fn zip_entry(bytes: &[u8], name: &str) -> Vec<u8> {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).expect("zip");
    let mut out = Vec::new();
    zip.by_name(name)
        .expect(name)
        .read_to_end(&mut out)
        .expect("읽기");
    out
}
