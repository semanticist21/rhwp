//! 고정형(파서·저장 필드 계약): 한글 2024 열기 암호 HWP 의 문서 속성 필드 값과 저장 바이트 보존을 검사한다.
//! 주석 갱신 2026-12-20T08:05+09:00. 새 파일이라 직전 파일 변경 커밋은 없다.
//! 시각 측정 비해당: 문서 속성의 구역 수·시작 번호·캐럿 필드를 읽고 쓰는 자리만 검사하며
//! 조판·렌더링 좌표와 쪽수 기대값이 없다.
//!
//! 한글 2024 가 열기 암호를 걸어 저장한 HWP 는 `HWPTAG_DOCUMENT_PROPERTIES` 가 282바이트이고
//! 뒤 26바이트가 문서 속성(구역 수·시작 번호 6개·캐럿 3개)이다. 종전 파서는 앞 256바이트를
//! 문서 속성으로 읽어 이 표본에서 구역 수 48830·쪽 시작 번호 48830·각주 시작 번호 36542 를 냈고,
//! HWPX 로 내보내면 `<hh:beginNum page="48830" footnote="36542" …/>` 가 적혔다. 저장기도 구역 수와
//! 캐럿을 그 256바이트 위에 덮어썼다.
//! 기대값 근거: 표본의 실제 구역 스트림은 1개이고(`BodyText/Section0`), 뒤 26바이트의 구역 수도 1 이다.
//! 제품 저장 경로(`export_hwp_with_adapter_with_password`·`export_hwp_native`)로 편집 없이 저장할 때와
//! 편집 → 저장 → 다시 열기 → 편집·재저장 → 다시 열기 뒤에도 구역 수·시작 번호가 1 인지 본다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::document::{DocProperties, Document};
use rhwp::parser::doc_info::parse_doc_info;
use rhwp::parser::{parse_document, parse_document_with_password};
use rhwp::serializer::doc_info::{surgical_update_caret, surgical_update_section_count};
use rhwp::serializer::hwpx::serialize_hwpx;
use rhwp::DocumentCore;
use std::io::Read;

const SAMPLE: &str = "samples/hwp3-sample16-hwp5-2024-password-123456.hwp";
// 저장소에 공개된 표본의 암호이며 응용 비밀값이 아니다.
const PASSWORD: &[u8] = b"123456";
const PREFIX: usize = 256;

fn sample() -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(SAMPLE)).expect("표본")
}

/// DocInfo 스트림에서 첫 레코드(문서 속성)의 데이터 바이트.
fn first_record_data(stream: &[u8]) -> &[u8] {
    let header = u32::from_le_bytes(stream[0..4].try_into().unwrap());
    assert_eq!(header & 0x3FF, 0x10, "첫 레코드는 DOCUMENT_PROPERTIES");
    let size = (header >> 20) as usize;
    assert!(size < 0xFFF);
    &stream[4..4 + size]
}

#[test]
fn hangul2024_password_doc_properties_skip_leading_256_bytes() {
    let doc = parse_document_with_password(&sample(), PASSWORD).expect("암호 문서 열기");
    let props = &doc.doc_properties;
    // 암호를 풀어 연 문서는 앞 256바이트를 떼고 일반 HWP와 같은 26바이트 레코드를 쓴다. 한컴 12.30은
    // 암호 없는 HWP의 282바이트 문서 속성을 손상 파일로 본다.
    let raw = props.raw_data.as_deref().expect("원본 레코드");
    assert_eq!(raw.len(), 26, "암호를 푼 문서 속성 레코드 크기");

    assert_eq!(usize::from(props.section_count), doc.sections.len());
    assert_eq!(props.section_count, 1);
    assert_eq!(props.page_start_num, 1);
    assert_eq!(props.footnote_start_num, 1);
    assert_eq!(props.endnote_start_num, 1);
    assert_eq!(props.picture_start_num, 1);
    assert_eq!(props.table_start_num, 1);
    assert_eq!(props.equation_start_num, 1);
}

#[test]
fn hangul2024_password_doc_properties_export_hwpx_begin_numbers() {
    let doc = parse_document_with_password(&sample(), PASSWORD).expect("암호 문서 열기");
    let hwpx = serialize_hwpx(&doc).expect("HWPX 직렬화");
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(hwpx)).expect("zip");
    let mut header = String::new();
    zip.by_name("Contents/header.xml")
        .expect("header.xml")
        .read_to_string(&mut header)
        .expect("read");
    let begin = &header[header.find("<hh:beginNum ").expect("beginNum")..];
    let begin = &begin[..begin.find("/>").expect("beginNum 끝")];
    for attribute in [
        "page=\"1\"",
        "footnote=\"1\"",
        "endnote=\"1\"",
        "pic=\"1\"",
        "tbl=\"1\"",
        "equation=\"1\"",
    ] {
        assert!(begin.contains(attribute), "{begin}");
    }
}

#[test]
fn hangul2024_password_doc_properties_save_keeps_leading_256_bytes() {
    let doc = parse_document_with_password(&sample(), PASSWORD).expect("암호 문서 열기");
    // 연 문서의 DocInfo는 앞 256바이트를 뗀 26바이트 레코드다. 한컴이 쓰는 282바이트 레코드로 되돌려
    // 저장기의 두 자리 고침과 파서가 뒤 26바이트를 쓰는지 본다.
    let mut original = doc
        .doc_info
        .raw_stream
        .clone()
        .expect("DocInfo 원본 스트림");
    assert_eq!(first_record_data(&original).len(), 26);
    let header = u32::from_le_bytes(original[0..4].try_into().unwrap());
    original[0..4]
        .copy_from_slice(&((header & 0xF_FFFF) | (((PREFIX + 26) as u32) << 20)).to_le_bytes());
    original.splice(4..4, (0..PREFIX).map(|i| i as u8));
    let prefix = first_record_data(&original)[..PREFIX].to_vec();

    // 저장기가 구역 수와 캐럿을 고쳐 쓰는 두 자리.
    let mut stream = original.clone();
    surgical_update_section_count(&mut stream, 1).expect("구역 수");
    surgical_update_caret(&mut stream, 0, 3, 5).expect("캐럿");

    let record = first_record_data(&stream);
    assert_eq!(record.len(), PREFIX + 26);
    assert_eq!(
        &record[..PREFIX],
        prefix.as_slice(),
        "앞 256바이트는 그대로"
    );
    let (_, props) = parse_doc_info(&stream).expect("다시 읽기");
    assert_eq!(props.section_count, 1);
    assert_eq!(props.page_start_num, 1);
    assert_eq!(
        (
            props.caret_list_id,
            props.caret_para_id,
            props.caret_char_pos
        ),
        (0, 3, 5)
    );
}

/// 구역 수와 시작 번호 6개.
fn numbers(props: &DocProperties) -> [u16; 7] {
    [
        props.section_count,
        props.page_start_num,
        props.footnote_start_num,
        props.endnote_start_num,
        props.picture_start_num,
        props.table_start_num,
        props.equation_start_num,
    ]
}

/// 암호 HWP 저장본과 일반 HWP 저장본을 다시 연다.
fn save_and_reopen(core: &DocumentCore) -> [Document; 2] {
    let encrypted = core
        .export_hwp_with_adapter_with_password(PASSWORD)
        .expect("암호 HWP 저장");
    let plain = core.export_hwp_native().expect("HWP 저장");
    [
        parse_document_with_password(&encrypted, PASSWORD).expect("암호 저장본 다시 열기"),
        parse_document(&plain).expect("저장본 다시 열기"),
    ]
}

#[test]
fn hangul2024_password_doc_properties_unedited_save_keeps_record() {
    // 편집 없이 저장해도 구역 수·시작 번호가 그대로다. 한컴 12.30은 암호 없는 HWP의 282바이트 문서 속성을
    // 손상 파일로 보므로 일반 저장본은 26바이트 레코드를 쓰고, 암호 저장본은 열 때 앞 256바이트를 뗀다.
    let core = DocumentCore::from_bytes_with_password(&sample(), PASSWORD).expect("열기");
    let plain = core.export_hwp_native().expect("HWP 저장");
    let mut file = cfb::CompoundFile::open(std::io::Cursor::new(plain)).expect("CFB");
    let mut packed = Vec::new();
    file.open_stream("/DocInfo")
        .expect("DocInfo")
        .read_to_end(&mut packed)
        .expect("read");
    let stream = rhwp::parser::cfb_reader::decompress_stream(&packed).expect("압축 풀기");
    assert_eq!(first_record_data(&stream).len(), 26, "일반 저장본의 레코드");
    for reopened in save_and_reopen(&core) {
        let saved = reopened.doc_properties.raw_data.as_deref().expect("레코드");
        assert_eq!(saved.len(), 26);
        assert_eq!(numbers(&reopened.doc_properties), [1; 7]);
        assert_eq!(reopened.sections.len(), 1);
    }
}

#[test]
fn hangul2024_password_doc_properties_survive_edit_save_reopen_resave() {
    // 편집 → 저장 → 다시 열기 → 편집·재저장 → 다시 열기.
    let mut core = DocumentCore::from_bytes_with_password(&sample(), PASSWORD).expect("열기");
    for (round, text) in ["가", "나"].into_iter().enumerate() {
        core.insert_text_native(0, 0, 0, text).expect("편집");
        let [encrypted, plain] = save_and_reopen(&core);
        for reopened in [&encrypted, &plain] {
            assert_eq!(numbers(&reopened.doc_properties), [1; 7], "{round}회차");
            assert_eq!(reopened.sections.len(), 1);
            let first = &reopened.sections[0].paragraphs[0].text;
            assert!(first.starts_with(["가", "나가"][round]), "{first:?}");
        }
        let saved = core
            .export_hwp_with_adapter_with_password(PASSWORD)
            .expect("암호 HWP 저장");
        core = DocumentCore::from_bytes_with_password(&saved, PASSWORD).expect("다시 열기");
    }
}

#[test]
fn plain_26_byte_doc_properties_are_read_from_record_start() {
    // 대조군: 보통 크기의 레코드는 종전처럼 처음부터 읽는다.
    let mut data = Vec::new();
    for value in [2u16, 5, 7, 1, 1, 1, 1] {
        data.extend_from_slice(&value.to_le_bytes());
    }
    data.extend_from_slice(&[0u8; 12]);
    let header = 0x10u32 | ((data.len() as u32) << 20);
    let mut stream = header.to_le_bytes().to_vec();
    stream.extend_from_slice(&data);
    let (_, props) = parse_doc_info(&stream).expect("DocInfo");
    assert_eq!(
        (
            props.section_count,
            props.page_start_num,
            props.footnote_start_num
        ),
        (2, 5, 7)
    );
}
