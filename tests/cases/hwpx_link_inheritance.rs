//! 고정형·관계형 회귀. 문서 #1299의 HWPX 문서 연결 두 속성과 HWP의 _LinkDoc을 대조한다.
//! 주석 갱신 2026-12-22T01:55:46+09:00 (새 파일).
//! 2026-12-22 국세청 1343047과 두 속성만 바꾼 세 사본을 한글 2024로 HWP 저장했다.
//! 경로가 빈 524바이트 스트림에서 마지막 DWORD는 (쪽, 각주) 00, 10, 01, 11 순서로 0, 1, 2, 3이다.
//! 저장 필드와 반복 변환을 검사하며 화면 배치나 인쇄 번호를 판정하지 않는다.

use rhwp::DocumentCore;
use std::io::{Read, Write};

const LINK: &str = "/DocOptions/_LinkDoc";
const LEGACY_LINK_DOC: &[u8] =
    include_bytes!("../../src/parser/hwpx/blank2010_assets/doc_options_link_doc.bin");

fn header(bytes: &[u8]) -> String {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name("Contents/header.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

fn link(page: u8, note: u8) -> String {
    format!(r#"<hh:linkinfo path="" pageInherit="{page}" footnoteInherit="{note}"/>"#)
}

#[test]
fn link_options_survive_hwp_and_repeated_hwpx_exports() {
    for (page, note, flags) in [(0, 0, 0u32), (1, 0, 1), (0, 1, 2), (1, 1, 3)] {
        let mut blank = DocumentCore::new_empty();
        blank.create_blank_document_native().unwrap();
        let input = link(page, note);
        blank.document_mut().doc_info.hwpx_head_tail =
            Some(format!("<hh:docOption>{input}</hh:docOption>"));
        let hwpx = blank.export_hwpx_native().unwrap();
        assert!(header(&hwpx).contains(&input));
        let source = DocumentCore::from_bytes(&hwpx).unwrap();
        let hwp = source.export_hwp_native().unwrap();
        let mut via = DocumentCore::from_bytes(&hwp).unwrap();
        let data = &via
            .document()
            .extra_streams
            .iter()
            .find(|(name, _)| name == LINK)
            .unwrap()
            .1;
        assert_eq!(data.len(), 524);
        assert_eq!(data[520..], flags.to_le_bytes());
        assert_eq!(via.document().doc_info.print_method, Some(0));
        via.insert_text_native(0, 0, 0, "수정").unwrap();
        let edited = via.export_hwp_native().unwrap();
        let reopened = DocumentCore::from_bytes(&edited).unwrap();
        let first = reopened.export_hwpx_native().unwrap();
        assert!(header(&first).contains(&input));
        let second = DocumentCore::from_bytes(&first)
            .unwrap()
            .export_hwpx_native()
            .unwrap();
        assert!(header(&second).contains(&input));
    }
}

#[test]
fn print_method_does_not_enable_link_inheritance() {
    let mut doc =
        DocumentCore::from_bytes(include_bytes!("../fixtures/issue_10423/print_info.hwp")).unwrap();
    assert_eq!(doc.document().doc_info.print_method, Some(4));
    doc.document_mut()
        .extra_streams
        .retain(|(name, _)| name != LINK);
    doc.document_mut()
        .extra_streams
        .push((LINK.to_string(), vec![0; 524]));
    assert!(header(&doc.export_hwpx_native().unwrap()).contains(&link(0, 0)));
    doc.document_mut().extra_streams.pop();
    // 원본 엔진은 잘린 스트림을 이어받기 없음으로 읽어 내보낸다. 이 포크는 연결 문서 경로를 말없이 잃지 않게 거절한다.
    doc.document_mut()
        .extra_streams
        .push((LINK.to_string(), vec![1; 521]));
    assert!(doc.export_hwpx_native().is_err());
}

#[test]
fn only_legacy_conversions_recover_the_misplaced_values() {
    use rhwp::model::document::HWPX_ORIGIN_STREAM_PATH;
    use rhwp::parser::tags::HWPTAG_DOC_DATA;
    use rhwp::serializer::serialize_document;
    let mut blank = DocumentCore::new_empty();
    blank.create_blank_document_native().unwrap();
    let hwpx = blank.export_hwpx_native().unwrap();
    let source = DocumentCore::from_bytes(&hwpx).unwrap();
    let hwp = source.export_hwp_native().unwrap();
    let original = DocumentCore::from_bytes(&hwp).unwrap();
    for (marked, changed, expected) in [(true, false, 1), (false, false, 0), (true, true, 0)] {
        let mut doc = original.document().clone();
        doc.extra_streams
            .retain(|(p, _)| p != LINK && p != HWPX_ORIGIN_STREAM_PATH);
        if marked {
            doc.extra_streams
                .push((HWPX_ORIGIN_STREAM_PATH.into(), b"2".to_vec()));
        }
        doc.extra_streams
            .push((LINK.into(), LEGACY_LINK_DOC.to_vec()));
        doc.doc_info.raw_stream = None;
        let print = doc
            .doc_info
            .extra_records
            .iter_mut()
            .find(|r| r.tag_id == HWPTAG_DOC_DATA)
            .unwrap();
        // v0.9.3의 80바이트 DOC_DATA에서 세 번째와 네 번째 값은 36, 44에 있다.
        assert_eq!(print.data.len(), 80);
        print.data[36] = 1;
        print.data[44] = 1;
        if changed {
            print.data[20] = 1;
        }
        let bytes = serialize_document(&doc).unwrap();
        // 이 포크의 저장은 종료 문자 뒤에 남은 옛 경로를 지운다. 옛 변환본이 지닌 고정 스트림을 그대로 다시 넣는다.
        let mut cfb = cfb::CompoundFile::open(std::io::Cursor::new(bytes)).unwrap();
        cfb.create_stream(LINK)
            .unwrap()
            .write_all(LEGACY_LINK_DOC)
            .unwrap();
        let bytes = cfb.into_inner().into_inner();
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(reopened.document().doc_info.print_method, Some(1));
        assert!(header(&reopened.export_hwpx_native().unwrap()).contains(&link(expected, expected)));
    }
}

/// 마커 없는 새 HWPX가 인쇄 방식을 지녀도, HWP로 바꿔 다시 열면 꺼 둔 이어받기가 켜지지 않는다.
#[test]
fn print_method_of_an_unmarked_hwpx_does_not_enable_inheritance() {
    let mut blank = DocumentCore::new_empty();
    blank.create_blank_document_native().unwrap();
    blank.document_mut().doc_info.hwpx_head_tail =
        Some(format!("<hh:docOption>{}</hh:docOption>", link(0, 0)));
    let mut input =
        zip::ZipArchive::new(std::io::Cursor::new(blank.export_hwpx_native().unwrap())).unwrap();
    let mut output = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for index in 0..input.len() {
        let mut entry = input.by_index(index).unwrap();
        let name = entry.name().unwrap().to_string();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        if name == "META-INF/rhwp-hwp5-origin" {
            continue;
        }
        if name == "settings.xml" {
            data = concat!(
                r#"<?xml version="1.0" encoding="UTF-8" standalone="yes" ?>"#,
                r#"<ha:HWPApplicationSetting xmlns:ha="http://www.hancom.co.kr/hwpml/2011/app" "#,
                r#"xmlns:config="urn:oasis:names:tc:opendocument:xmlns:config:1.0">"#,
                r#"<ha:CaretPosition listIDRef="0" paraIDRef="0" pos="0"/>"#,
                r#"<config:config-item-set name="PrintInfo">"#,
                r#"<config:config-item name="PrintMethod" type="short">1</config:config-item>"#,
                r#"</config:config-item-set></ha:HWPApplicationSetting>"#,
            )
            .into();
        }
        output
            .start_file(name, zip::write::SimpleFileOptions::default())
            .unwrap();
        output.write_all(&data).unwrap();
    }
    let hwpx = output.finish().unwrap().into_inner();
    let source = DocumentCore::from_bytes(&hwpx).unwrap();
    assert_eq!(source.document().doc_info.print_method, Some(1));
    let hwp = source.export_hwp_native().unwrap();
    let reopened = DocumentCore::from_bytes(&hwp).unwrap();
    assert_eq!(reopened.document().doc_info.print_method, Some(1));
    assert!(header(&reopened.export_hwpx_native().unwrap()).contains(&link(0, 0)));
}
