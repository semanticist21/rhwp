//! 한/글 7.0 전 방식(EncryptVersion 0~2)으로 암호를 건 HWP를 연다.
//!
//! `toc.hwp`는 5.0.0.6 문서를 HWP3과 같은 DES로 암호화하고 방식 번호를 0으로 적은 파일이다. 옛 한/글이
//! 저장한 파일은 아니지만 한/글 12.30이 암호 `가나1`로 열고 다른 암호는 거절한다.

use rhwp::document_core::DocumentCore;
use rhwp::model::document::Document;
use rhwp::parser::crypto::CryptoError;
use rhwp::parser::{parse_document, parse_document_with_password, ParseError};

const PROTECTED: &[u8] = include_bytes!("../fixtures/hwp5-password-before-hwp70/toc.hwp");
const PLAIN: &[u8] = include_bytes!("../fixtures/issue6802/1400000-200600006_toc_leader_fill.hwp");
const PASSWORD: &[u8] = "가나1".as_bytes();

/// FileHeader의 방식 번호를 바꾼다.
fn versioned(bytes: &[u8], version: u32) -> Vec<u8> {
    let mut bytes = bytes.to_vec();
    let signature = b"HWP Document File";
    let starts: Vec<usize> = (0..bytes.len() - 48)
        .filter(|&at| bytes[at..].starts_with(signature))
        .collect();
    assert!(!starts.is_empty());
    for at in starts {
        bytes[at + 44..at + 48].copy_from_slice(&version.to_le_bytes());
    }
    bytes
}

fn texts(document: &Document) -> Vec<&str> {
    document
        .sections
        .iter()
        .flat_map(|section| &section.paragraphs)
        .map(|paragraph| paragraph.text.as_str())
        .collect()
}

fn error(bytes: &[u8], password: &[u8]) -> ParseError {
    parse_document_with_password(bytes, password)
        .err()
        .expect("열리면 안 된다")
}

#[test]
fn passwords_set_before_hwp70_open_the_document() {
    let plain = parse_document(PLAIN).unwrap();
    assert!(texts(&plain).iter().any(|text| !text.is_empty()));
    for version in 0..=2 {
        let bytes = versioned(PROTECTED, version);
        assert!(matches!(
            parse_document(&bytes),
            Err(ParseError::EncryptedDocument)
        ));
        let opened = parse_document_with_password(&bytes, PASSWORD).unwrap();
        assert!(opened.header.encrypted);
        assert_eq!(texts(&opened), texts(&plain), "방식 {version}");
        assert!(matches!(
            error(&bytes, "가나2".as_bytes()),
            ParseError::CryptoError(CryptoError::WrongPassword)
        ));
    }
    // 방식 3은 다른 암호이다. 한/글도 이 파일을 열지 않는다.
    assert!(matches!(
        error(&versioned(PROTECTED, 3), PASSWORD),
        ParseError::CryptoError(CryptoError::UnsupportedScheme { encrypt_version: 3 })
    ));
}

#[test]
fn saving_moves_an_old_password_to_the_current_scheme() {
    let core = DocumentCore::from_bytes_with_password(PROTECTED, PASSWORD).unwrap();
    let expected = texts(core.document()).join("\n");
    let saved = core
        .export_hwp_with_adapter_with_password(PASSWORD)
        .unwrap();
    let reopened = parse_document_with_password(&saved, PASSWORD).unwrap();
    assert_eq!(texts(&reopened).join("\n"), expected);
    // 한/글은 방식 번호대로만 푼다. 새 암호문에 옛 번호를 적은 파일은 맞는 암호로도 열리지 않는다.
    assert!(matches!(
        error(&versioned(&saved, 0), PASSWORD),
        ParseError::CryptoError(CryptoError::WrongPassword | CryptoError::UnsupportedScheme { .. })
    ));
}
