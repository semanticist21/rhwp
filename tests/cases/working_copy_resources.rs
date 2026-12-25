//! 인쇄와 블록 저장에 쓰는 사본은 원본이 저장할 자료만 저장한다. 연 뒤에 지운 그림이나 차트가 사본의 파일에 남으면
//! 지운 내용이 밖으로 나간다.
#![cfg(not(target_arch = "wasm32"))]

use std::path::Path;

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

const PNG: &[u8] = include_bytes!("../../assets/logo/logo-16.png");

/// 그림 2개 중 하나만 본문이 참조하는 파일
const LOADED_UNREFERENCED_HWPX: &str = "samples/issue7816/odd_spacing_prev.hwpx";

/// 저장한 파일에 든 그림·차트·OLE 자료.
fn resources(bytes: &[u8]) -> Vec<Vec<u8>> {
    let core = DocumentCore::from_bytes(bytes).unwrap();
    let contents = core.document().bin_data_content.iter();
    let mut out: Vec<_> = contents
        .map(|content| content.data.load().to_vec())
        .collect();
    out.sort();
    out
}

/// 그림·OLE·차트 자료의 이름이 든 파일인가. HWPX는 ZIP 항목, HWP는 UTF-16 스트림 이름이다.
fn holds_resource_names(bytes: &[u8]) -> bool {
    let utf16: Vec<u8> = "BIN0".encode_utf16().flat_map(u16::to_le_bytes).collect();
    [b"BinData/".as_slice(), b"Chart/", &utf16]
        .iter()
        .any(|name| bytes.windows(name.len()).any(|at| at == *name))
}

fn saved(core: &DocumentCore) -> [(&'static str, Vec<u8>); 3] {
    [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWP 변환", core.export_hwp_with_adapter().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ]
}

#[test]
fn a_copy_does_not_save_what_was_deleted_after_opening() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "보낼 글").unwrap();
    core.insert_picture_native(0, 0, 4, &[], PNG, 1000, 1000, 16, 16, "png", "", None, None)
        .unwrap();
    core.insert_chart_native(0, 0, 0, "column", "", "").unwrap();
    for (opened_as, bytes) in saved(&core) {
        assert!(!resources(&bytes).is_empty(), "{opened_as}");
        assert!(holds_resource_names(&bytes), "{opened_as}");
        let mut core = DocumentCore::from_bytes(&bytes).unwrap();
        for wanted in [
            |control: &Control| matches!(control, Control::Picture(_)),
            |control: &Control| matches!(control, Control::Shape(_)),
        ] {
            let controls = &core.document().sections[0].paragraphs[0].controls;
            let at = controls.iter().position(wanted).unwrap();
            if matches!(controls[at], Control::Picture(_)) {
                core.delete_picture_control_native(0, 0, at).unwrap();
            } else {
                core.delete_shape_control_native(0, 0, at).unwrap();
            }
        }
        let copy = core.working_copy_native();
        for (name, core) in [("원본", &core), ("사본", &copy)] {
            for (format, bytes) in saved(core) {
                let label = format!("{opened_as}에서 연 {name}의 {format}");
                assert_eq!(resources(&bytes).len(), 0, "{label}");
                assert!(!holds_resource_names(&bytes), "{label}");
            }
        }
    }
}

/// 열 때부터 본문이 쓰지 않던 자료는 원본처럼 사본도 지킨다. 그 뒤에 지운 그림은 둘 다 저장하지 않는다.
#[test]
fn a_copy_keeps_resources_that_were_unused_when_opened() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(LOADED_UNREFERENCED_HWPX);
    let mut core = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    let opened = core.document().bin_data_content.len();
    for deleted in [false, true] {
        if deleted {
            core.insert_picture_native(
                0,
                0,
                0,
                &[],
                PNG,
                1000,
                1000,
                16,
                16,
                "png",
                "",
                None,
                None,
            )
            .unwrap();
            let controls = &core.document().sections[0].paragraphs[0].controls;
            let at = (controls.iter())
                .position(|control| matches!(control, Control::Picture(_)))
                .unwrap();
            core.delete_picture_control_native(0, 0, at).unwrap();
        }
        let copy = core.working_copy_native();
        for ((format, original), (_, copy)) in saved(&core).into_iter().zip(saved(&copy)) {
            let original = resources(&original);
            assert_eq!(original.len(), opened, "{format} {deleted}");
            assert!(resources(&copy) == original, "{format} {deleted}");
        }
    }
}
