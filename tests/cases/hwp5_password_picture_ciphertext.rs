//! 관계형: 같은 비밀번호로 다시 저장한 HWP5 암호 문서의 그림 스트림과 저장 결과의 관계.
//! 주석 갱신: 2026-11-28T06:10:00+09:00. 시각 측정 대상이 아니다(저장 바이트·그림 보존만 본다).
//!
//! HWP5 EncryptVersion 4(영 IV 1비트 CFB)의 암호문은 같은 키·평문이면 늘 같다. 같은 비밀번호로
//! 연 문서를 다시 저장할 때 바뀌지 않은 그림은 원본 암호문을 그대로 옮기고, 다른 비밀번호로
//! 저장하면 새 키로 다시 암호화해야 한다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;

const PICTURE: &[u8] = include_bytes!("../../assets/logo/logo-512.png");

fn picture_bytes(core: &DocumentCore) -> Vec<Vec<u8>> {
    core.document()
        .bin_data_content
        .iter()
        .map(|content| content.data.load())
        .collect()
}

#[test]
fn resaving_with_the_same_password_keeps_bytes_and_a_new_password_reencrypts_pictures() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_picture_native(
        0,
        0,
        0,
        &[],
        PICTURE,
        9600,
        9600,
        512,
        512,
        "png",
        "그림",
        None,
        None,
    )
    .unwrap();
    let first = core
        .export_hwp_with_adapter_with_password(b"first")
        .unwrap();

    let opened = DocumentCore::from_bytes_with_password(&first, b"first").unwrap();
    assert_eq!(picture_bytes(&opened), [PICTURE.to_vec()]);
    // 같은 비밀번호: 그림 암호문을 그대로 옮겨도 다시 암호화한 결과와 같은 바이트다.
    let again = opened
        .export_hwp_with_adapter_with_password(b"first")
        .unwrap();
    assert_eq!(again, first);

    // 다른 비밀번호: 그림을 새 키로 암호화해 새 비밀번호로만 읽힌다.
    let renamed = opened
        .export_hwp_with_adapter_with_password(b"second")
        .unwrap();
    assert!(DocumentCore::from_bytes_with_password(&renamed, b"first").is_err());
    let reopened = DocumentCore::from_bytes_with_password(&renamed, b"second").unwrap();
    assert_eq!(picture_bytes(&reopened), [PICTURE.to_vec()]);
}

#[test]
fn changed_pictures_on_both_sides_of_a_reused_ciphertext_stay_in_order() {
    const SMALL: &[u8] = include_bytes!("../../assets/logo/logo-128.png");
    const MEDIUM: &[u8] = include_bytes!("../../assets/logo/logo-256.png");
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    for _ in 0..3 {
        core.insert_picture_native(
            0,
            0,
            0,
            &[],
            PICTURE,
            9600,
            9600,
            512,
            512,
            "png",
            "그림",
            None,
            None,
        )
        .unwrap();
    }
    let first = core
        .export_hwp_with_adapter_with_password(b"first")
        .unwrap();
    let mut edited = DocumentCore::from_bytes_with_password(&first, b"first").unwrap();
    let middle = |doc: &DocumentCore| {
        doc.document().bin_data_content[1]
            .data
            .load_password_ciphertext(b"first")
            .unwrap()
            .bytes
    };
    let original = middle(&edited);
    let pictures = &mut edited.document_mut().bin_data_content;
    pictures[0].data = SMALL.to_vec().into();
    pictures[2].data = MEDIUM.to_vec().into();
    let expected = [SMALL.to_vec(), PICTURE.to_vec(), MEDIUM.to_vec()];

    let saved = edited
        .export_hwp_with_adapter_with_password(b"first")
        .unwrap();
    let same = DocumentCore::from_bytes_with_password(&saved, b"first").unwrap();
    assert_eq!(middle(&same), original);
    assert_eq!(picture_bytes(&same), expected);
    let changed = same
        .export_hwp_with_adapter_with_password(b"second")
        .unwrap();
    assert!(DocumentCore::from_bytes_with_password(&changed, b"first").is_err());
    let reopened = DocumentCore::from_bytes_with_password(&changed, b"second").unwrap();
    assert_eq!(picture_bytes(&reopened), expected);
    let plain = reopened.export_hwp_with_adapter().unwrap();
    assert_eq!(
        picture_bytes(&DocumentCore::from_bytes(&plain).unwrap()),
        expected
    );
}

#[test]
fn hwp5_password_matches_hancom_for_korean_and_mixed_unicode() {
    // Mac 한글 12.30에서 같은 문서에 암호를 새로 설정하거나 변경하고 저장한
    // DefaultJScript의 첫 8바이트. '가'·'글'과 😀의 끝 코드 단위는 하위 바이트가 0이다.
    let plain = [0x63, 0x60, 0x40, 0x05, 0xff, 0x81, 0, 0];
    for (password, expected) in [
        ("Parity 42!1", 0x5bb5b0222cd79462_u64),
        ("문서42!1", 0x5a4b10542ef453ea),
        ("테스트1234", 0xbd86872b28d58c20),
        ("가을A목1", 0x6c5721b359494ce0),
        ("가을B다1", 0x46640ad163079af8),
        ("괄용한글1", 0xf310e90f6b5e5d65),
        ("가을Aé목😀1", 0xa517bff26e0d2102),
    ] {
        let cipher = rhwp::password_crypto::encrypt_hwp5_stream(&plain, password.as_bytes());
        assert_eq!(cipher, expected.to_be_bytes());
        assert_eq!(
            rhwp::password_crypto::decrypt_hwp5_stream(&cipher, password.as_bytes()),
            plain
        );
    }
}

#[test]
fn old_korean_password_reopens_and_resaving_migrates_the_picture_too() {
    use rhwp::password_crypto::Hwp5Key;
    use std::io::{Cursor, Read, Write};

    const IMAGE: &[u8] = include_bytes!("../../assets/logo/logo-128.png");
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_picture_native(
        0,
        0,
        0,
        &[],
        IMAGE,
        2400,
        2400,
        128,
        128,
        "png",
        "이전 그림",
        None,
        None,
    )
    .unwrap();

    let password = "테스트1234".as_bytes();
    let current = Hwp5Key::new(password);
    let legacy = Hwp5Key::legacy(password);
    // 예전 WASM이 이 암호로 저장한 DefaultJScript의 앞부분.
    assert_eq!(
        legacy.encrypt(&[0x63, 0x60, 0x40, 5, 0xff, 0x81, 0, 0]),
        0x7c13886efc99b951_u64.to_be_bytes()
    );
    let fresh = core
        .export_hwp_with_adapter_with_password(password)
        .unwrap();
    let mut cfb = cfb::CompoundFile::open(Cursor::new(fresh)).unwrap();
    let paths: Vec<_> = cfb
        .walk()
        .filter(|e| e.is_stream())
        .map(|e| e.path().to_string_lossy().replace('\\', "/"))
        .filter(|p| {
            p == "/DocInfo"
                || ["/BodyText/", "/Scripts/", "/BinData/"]
                    .iter()
                    .any(|prefix| p.starts_with(prefix))
        })
        .collect();
    for path in paths {
        let mut bytes = Vec::new();
        cfb.open_stream(&path)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        cfb.create_stream(&path)
            .unwrap()
            .write_all(&legacy.encrypt(&current.decrypt(&bytes)))
            .unwrap();
    }
    let old = cfb.into_inner().into_inner();
    let wrong = "테스트1235".as_bytes();
    assert!(DocumentCore::from_bytes_with_password(&old, wrong).is_err());
    let opened = DocumentCore::from_bytes_with_password(&old, password).unwrap();
    // 아직 풀지 않은 그림도 새 저장 때 이전 방식의 암호문을 복사하면 안 된다.
    let reusable = |doc: &DocumentCore| {
        doc.document().bin_data_content[0]
            .data
            .load_password_ciphertext(password)
            .is_some()
    };
    assert!(!reusable(&opened));
    let saved = opened
        .export_hwp_with_adapter_with_password(password)
        .unwrap();
    let migrated = DocumentCore::from_bytes_with_password(&saved, password).unwrap();
    assert!(reusable(&migrated));
    assert_eq!(picture_bytes(&migrated), [IMAGE.to_vec()]);
    assert_eq!(picture_bytes(&opened), picture_bytes(&migrated));
    let changed = migrated
        .export_hwp_with_adapter_with_password(wrong)
        .unwrap();
    assert!(DocumentCore::from_bytes_with_password(&changed, password).is_err());
    let changed = DocumentCore::from_bytes_with_password(&changed, wrong).unwrap();
    assert_eq!(picture_bytes(&changed), [IMAGE.to_vec()]);
    let plain = changed.export_hwp_with_adapter().unwrap();
    assert_eq!(
        picture_bytes(&DocumentCore::from_bytes(&plain).unwrap()),
        [IMAGE.to_vec()]
    );
}

#[test]
fn old_uncompressed_korean_password_checks_the_doc_info_and_raw_section() {
    use rhwp::parser::{decrypt_body_text_section_limited, parse_document_with_password};
    use rhwp::password_crypto::Hwp5Key;
    use std::io::{Cursor, Read, Write};

    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "비압축 한글").unwrap();
    let header = &mut core.document_mut().header;
    header.raw_data = None;
    header.flags &= !1;
    header.compressed = false;
    let mut cfb = cfb::CompoundFile::open(Cursor::new(
        rhwp::serializer::serialize_hwp(core.document()).unwrap(),
    ))
    .unwrap();
    let password = "한글AB1".as_bytes();
    for path in ["/FileHeader", "/DocInfo", "/BodyText/Section0"] {
        let mut bytes = Vec::new();
        cfb.open_stream(path)
            .unwrap()
            .read_to_end(&mut bytes)
            .unwrap();
        if path == "/FileHeader" {
            assert_eq!(bytes[36] & 1, 0);
            bytes[36] |= 2;
            bytes[44..48].copy_from_slice(&4_u32.to_le_bytes());
        } else {
            let plain = bytes;
            bytes = Hwp5Key::legacy(password).encrypt(&plain);
            if path == "/BodyText/Section0" {
                assert_eq!(
                    decrypt_body_text_section_limited(&bytes, password, false, plain.len())
                        .unwrap(),
                    plain
                );
                assert!(decrypt_body_text_section_limited(
                    &bytes,
                    password,
                    false,
                    plain.len() - 1
                )
                .is_err());
            }
        }
        cfb.create_stream(path).unwrap().write_all(&bytes).unwrap();
    }
    let old = cfb.into_inner().into_inner();
    assert!(parse_document_with_password(&old, "한글AB2".as_bytes()).is_err());
    let opened = parse_document_with_password(&old, password).unwrap();
    assert_eq!(opened.sections[0].paragraphs[0].text, "비압축 한글");
    let saved = rhwp::serializer::serialize_hwp_with_password(&opened, password).unwrap();
    let saved = parse_document_with_password(&saved, password).unwrap();
    assert_eq!(saved.sections[0].paragraphs[0].text, "비압축 한글");
}
