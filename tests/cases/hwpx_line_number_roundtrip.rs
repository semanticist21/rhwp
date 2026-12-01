//! 줄 번호가 켜진 원고의 표시·간격·시작 번호는 HWPX 저장 뒤에도 그대로다.
//!
//! 저장기가 `showLineNumber`와 `<hp:lineNumberShape>`를 늘 0으로 써서 원고의 줄 번호가
//! 저장할 때마다 꺼졌다.

use std::io::{Cursor, Read, Write};

use rhwp::document_core::DocumentCore;

const BASE: &[u8] = include_bytes!("../../samples/hwpx/tb-img-03.hwpx");

fn entry(bytes: &[u8], path: &str) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = String::new();
    zip.by_name(path).unwrap().read_to_string(&mut out).unwrap();
    out
}

/// 표본 HWPX의 구역 정의를 줄 번호가 켜진 원고로 바꾼다.
fn with_line_numbers(bytes: &[u8]) -> Vec<u8> {
    let mut src = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..src.len() {
        let mut file = src.by_index(i).unwrap();
        let name = file.name().unwrap().to_string();
        let mut data = Vec::new();
        file.read_to_end(&mut data).unwrap();
        if name == "Contents/section0.xml" {
            let xml = String::from_utf8(data).unwrap();
            let xml = xml.replacen(r#"showLineNumber="0""#, r#"showLineNumber="1""#, 1);
            let start = xml.find("<hp:lineNumberShape").unwrap();
            let end = start + xml[start..].find("/>").unwrap() + 2;
            let xml = format!(
                r#"{}<hp:lineNumberShape restartType="1" countBy="5" distance="850" startNumber="3"/>{}"#,
                &xml[..start],
                &xml[end..]
            );
            data = xml.into_bytes();
        }
        let options =
            zip::write::SimpleFileOptions::default().compression_method(file.compression());
        out.start_file(name, options).unwrap();
        out.write_all(&data).unwrap();
    }
    out.finish().unwrap().into_inner()
}

#[test]
fn line_number_settings_survive_hwpx_save() {
    let source = with_line_numbers(BASE);
    let core = DocumentCore::from_bytes(&source).unwrap();
    let ln = core.document().sections[0].section_def.line_number;
    assert!(ln.show);
    assert_eq!(
        (ln.restart_type, ln.count_by, ln.distance, ln.start_number),
        (1, 5, 850, 3)
    );

    let saved = core.export_hwpx_native().unwrap();
    let xml = entry(&saved, "Contents/section0.xml");
    assert!(
        xml.contains(r#"showLineNumber="1""#),
        "줄 번호 표시가 남는다"
    );
    assert!(
        xml.contains(
            r#"<hp:lineNumberShape restartType="1" countBy="5" distance="850" startNumber="3"/>"#
        ),
        "줄 번호 모양이 남는다"
    );
    let again = DocumentCore::from_bytes(&saved).unwrap();
    assert_eq!(again.document().sections[0].section_def.line_number, ln);
}
