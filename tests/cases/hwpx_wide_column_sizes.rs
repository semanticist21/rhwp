//! 관계형 — HWPX colSz 단 너비가 HWPX·HWP 저장과 다시 열기를 거쳐도 같은 비례값으로 남는다.
//! 주석 갱신: 2026-12-10 13:01 KST (직전 파일 변경 2026-12-09 06:51:23 +0900 b1d9cca6c3)
//! 시각 측정: 해당 없음 — 저장 모델 값의 보존만 견준다.
//!
//! 단별 너비는 HWP5처럼 부호 없는 16비트 비례값이다. 한컴 12.30은 HWPX의 35000·2268·13000을
//! HWP에도 그대로 옮기고, 32768에 대한 비율로 단을 나눈다. 종전 rhwp는 HWPX에서 32767을 넘는
//! colSz를 32767로 잘라 단 비율이 바뀌고, HWPX에 쓸 때는 음수로 적었다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::model::page::ColumnDef;
use rhwp::DocumentCore;
use std::io::{Cursor, Read, Write};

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

/// HWPX 저장본의 colSz 줄을 바꿔 다시 묶는다.
fn with_col_sizes(hwpx: &[u8], col_sizes: &str) -> Vec<u8> {
    let mut archive = zip::ZipArchive::new(Cursor::new(hwpx)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).unwrap();
        let name = entry.name().expect("name").to_string();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        if name == "Contents/section0.xml" {
            let xml = String::from_utf8(data).unwrap();
            let start = xml.find("<hp:colSz ").expect("colSz");
            let end = xml.rfind("<hp:colSz ").unwrap();
            let end = end + xml[end..].find("/>").unwrap() + 2;
            data = format!("{}{col_sizes}{}", &xml[..start], &xml[end..]).into_bytes();
        }
        let options =
            zip::write::SimpleFileOptions::default().compression_method(entry.compression());
        out.start_file(name, options).unwrap();
        out.write_all(&data).unwrap();
    }
    out.finish().unwrap().into_inner()
}

fn two_column_hwpx() -> Vec<u8> {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "두 단").unwrap();
    for control in &mut core.document_mut().sections[0].paragraphs[0].controls {
        if let Control::ColumnDef(def) = control {
            def.column_count = 2;
            def.same_width = false;
            def.widths = vec![16000, 16000];
            def.gaps = vec![768, 0];
            def.proportional_widths = true;
        }
    }
    core.export_hwpx_native().expect("HWPX 저장")
}

#[test]
fn negative_widths_from_older_rhwp_saves_keep_their_proportions() {
    // 종전 rhwp는 35000을 i16으로 읽어 -30536으로 적었다.
    let old = with_col_sizes(
        &two_column_hwpx(),
        r#"<hp:colSz width="-30536" gap="2268"/><hp:colSz width="13000" gap="0"/>"#,
    );
    let core = DocumentCore::from_bytes(&old).expect("옛 저장본 로드");
    let def = column_def(&core);
    assert_eq!(unsigned(&def.widths), [35000, 13000]);
    let resaved = DocumentCore::from_bytes(&core.export_hwp_native().expect("HWP 저장"))
        .expect("HWP 저장본 로드");
    assert_eq!(unsigned(&column_def(&resaved).widths), [35000, 13000]);
}

#[test]
fn huge_col_sizes_load_without_overflow() {
    let huge = with_col_sizes(
        &two_column_hwpx(),
        r#"<hp:colSz width="9223372036854775807" gap="0"/><hp:colSz width="9223372036854775807" gap="2"/>"#,
    );
    let core = DocumentCore::from_bytes(&huge).expect("큰 colSz 로드");
    let def = column_def(&core);
    let widths = unsigned(&def.widths);
    assert_eq!(widths.len(), 2);
    // 두 너비가 같으므로 비례 환산 뒤에도 거의 반씩 나눈다.
    assert!(widths[0].abs_diff(widths[1]) <= 1, "{widths:?}");
}
