//! 단별 너비는 HWP5처럼 부호 없는 16비트 비례값이다. 한컴 12.30은 HWPX의 35000·2268·13000을
//! HWP에도 그대로 옮기고, 32768에 대한 비율로 단을 나눈다. 종전 rhwp는 HWPX에서 32767을 넘는
//! colSz를 32767로 잘라 단 비율이 바뀌고, HWPX에 쓸 때는 음수로 적었다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::model::page::ColumnDef;
use rhwp::DocumentCore;
use std::io::Read;

fn column_def(core: &DocumentCore) -> ColumnDef {
    core.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .find_map(|control| match control {
            Control::ColumnDef(def) => Some(def.clone()),
            _ => None,
        })
        .expect("단 정의")
}

fn unsigned(values: &[i16]) -> Vec<u16> {
    values.iter().map(|&v| v as u16).collect()
}

#[test]
fn wide_column_sizes_survive_hwpx_and_hwp_saves() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "넓은 단").unwrap();
    for control in &mut core.document_mut().sections[0].paragraphs[0].controls {
        if let Control::ColumnDef(def) = control {
            def.column_count = 2;
            def.same_width = false;
            def.widths = vec![35000u16 as i16, 13000];
            def.gaps = vec![2268, 0];
            def.proportional_widths = true;
        }
    }

    let hwpx = core.export_hwpx_native().expect("HWPX 저장");
    let mut xml = String::new();
    zip::ZipArchive::new(std::io::Cursor::new(&hwpx))
        .unwrap()
        .by_name("Contents/section0.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    assert!(
        xml.contains(r#"<hp:colSz width="35000" gap="2268"/><hp:colSz width="13000" gap="0"/>"#),
        "한컴처럼 부호 없는 값으로 쓴다"
    );

    let from_hwpx = DocumentCore::from_bytes(&hwpx).expect("HWPX 저장본 로드");
    let from_hwp = DocumentCore::from_bytes(&from_hwpx.export_hwp_native().expect("HWP 저장"))
        .expect("HWP 저장본 로드");
    for reopened in [&from_hwpx, &from_hwp] {
        let def = column_def(reopened);
        assert_eq!(unsigned(&def.widths), [35000, 13000]);
        assert_eq!(unsigned(&def.gaps), [2268, 0]);
        assert!(def.proportional_widths);
    }
}
