//! 관계형·고정형: 검사 대상 — 암호 저장·복호화와 원본 대비 재열기.
//! 주석 갱신: 2026-11-01T05:59:30+09:00; 직전 파일 커밋: 2026-08-01T15:42:15+09:00 (`9dd0965dc037987cbac32af8dbd33b60f7e1b6eb`).
//! 입력·기준: `samples/143E433F503322BD33.hwp`와 HWP5 암호 저장 API.
//! 모델·API·직렬화 계약을 검사하며 화면 시각 일치율은 측정하지 않는다.
use rhwp::parser::{self, cfb_reader, header, ParseError};
use rhwp::serializer::serialize_hwp_with_password;

const PASSWORD: &[u8] = b"stage4-password";

fn sample_document() -> rhwp::model::document::Document {
    let bytes = std::fs::read("samples/143E433F503322BD33.hwp").expect("HWP5 sample");
    parser::parse_document(&bytes).expect("sample parse")
}

#[test]
fn hwp5_password_save_requires_the_new_password_and_roundtrips() {
    let source = sample_document();
    let encrypted = serialize_hwp_with_password(&source, PASSWORD).expect("password save");

    let mut cfb = cfb_reader::CfbReader::open(&encrypted).expect("encrypted CFB");
    let file_header = header::parse_file_header(&cfb.read_file_header().expect("FileHeader"))
        .expect("header parse");
    assert!(file_header.flags.encrypted);
    assert_eq!(
        file_header.encrypt_version,
        rhwp::password_crypto::HWP5_ENCRYPT_VERSION
    );
    assert!(matches!(
        parser::parse_document(&encrypted),
        Err(ParseError::EncryptedDocument)
    ));
    assert!(matches!(
        parser::parse_document_with_password(&encrypted, b"wrong-password"),
        Err(ParseError::CryptoError(
            rhwp::parser::crypto::CryptoError::WrongPassword
        ))
    ));

    let reopened =
        parser::parse_document_with_password(&encrypted, PASSWORD).expect("password open");
    assert_eq!(reopened.sections.len(), source.sections.len());
    assert_eq!(
        reopened
            .sections
            .iter()
            .map(|section| section.paragraphs.len())
            .sum::<usize>(),
        source
            .sections
            .iter()
            .map(|section| section.paragraphs.len())
            .sum::<usize>()
    );
}

#[test]
fn password_streams_match_hancom_layout_without_plaintext_previews() {
    use rhwp::model::document::{Preview, PreviewImage, PreviewImageFormat};
    let mut source = sample_document();
    source.preview = Some(Preview {
        text: Some("본문 미리보기".into()),
        image: Some(PreviewImage {
            format: PreviewImageFormat::Png,
            data: vec![1, 2, 3],
        }),
    });
    let plain = rhwp::serializer::serialize_hwp(&source).unwrap();
    let cfb = cfb_reader::CfbReader::open(&plain).unwrap();
    assert!(cfb.has_stream("/PrvText") && cfb.has_stream("/PrvImage"));
    source
        .extra_streams
        .push(("PrvText".into(), b"private".to_vec()));
    source
        .extra_streams
        .push(("\\PrvImage/".into(), b"private".to_vec()));
    source
        .extra_streams
        .push(("/Section0".into(), b"body".to_vec()));
    source
        .extra_streams
        .push(("bodytext//section0".into(), b"body".to_vec()));
    source
        .extra_streams
        .push(("/SectionName".into(), b"not a section".to_vec()));
    source
        .extra_streams
        .push(("/BinData/orphan".into(), Vec::new()));
    let encrypted = serialize_hwp_with_password(&source, PASSWORD).unwrap();
    let mut cfb = cfb_reader::CfbReader::open(&encrypted).unwrap();
    assert!(!cfb.has_stream("/PrvText") && !cfb.has_stream("/PrvImage"));
    assert!(!cfb.has_stream("/Section0"));
    assert!(cfb.has_stream("/SectionName"));
    assert!(cfb.read_stream_raw("/BinData/orphan").unwrap().is_empty());
    for path in ["/DocInfo", "/BodyText/Section0"] {
        let bytes = cfb.read_stream_raw(path).unwrap();
        assert_eq!(bytes.len() % 16, 8);
        let decoded = parser::crypto::decrypt_password_stream(&bytes, PASSWORD);
        let (data, tail) = decoded.split_at(decoded.len() - 40);
        let raw = cfb_reader::decompress_stream(data).unwrap();
        assert_eq!(tail[..4], crc32fast::hash(&raw).to_le_bytes());
        assert_eq!(tail[16..20], (raw.len() as u32).to_le_bytes());
        if path == "/DocInfo" {
            assert_eq!(raw[..4], [16, 0, 0xa0, 0x11]);
            assert_eq!(raw[260..262], (source.sections.len() as u16).to_le_bytes());
        }
    }
    let reopened = parser::parse_document_with_password(&encrypted, PASSWORD).unwrap();
    assert_eq!(
        reopened.doc_properties.section_count,
        source.sections.len() as u16
    );
    assert_eq!(
        reopened.doc_properties.page_start_num,
        source.doc_properties.page_start_num
    );
    let removed = rhwp::serializer::serialize_hwp(&reopened).unwrap();
    let plain = parser::parse_document(&removed).unwrap();
    assert_eq!(plain.doc_properties.raw_data.unwrap().len(), 26);
}

#[test]
fn hancom_password_document_properties_start_after_the_reserved_area() {
    let data = std::fs::read("samples/hwp3-sample16-hwp5-2024-password-123456.hwp").unwrap();
    let doc = parser::parse_document_with_password(&data, b"123456").unwrap();
    assert_eq!(doc.doc_properties.section_count, 1);
    assert_eq!(doc.doc_properties.page_start_num, 1);
    assert_eq!(doc.doc_properties.caret_para_id, 444);
    assert_eq!(doc.doc_properties.caret_char_pos, 11);
    assert_eq!(doc.doc_properties.raw_data.unwrap().len(), 26);
}
