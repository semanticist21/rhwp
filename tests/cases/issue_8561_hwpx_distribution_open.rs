//! 고정형(열기·저장 계약) — 배포용 HWPX 복호화와 잠금 정보만 검사하며 조판·렌더링 출력을 검증하지 않는다.
//! 주석 갱신: 2026-12-13 21:55 KST. 새 파일이라 직전 파일 변경 커밋은 없다.
//! 시각 측정 비해당: 복호화한 패키지는 기존 평문 HWPX 해석 경로를 그대로 지나므로 이 검사는 본문 글,
//! 잠금 표식, 쓰기 암호 해시, 복사·인쇄 제한과 잠금 해제 뒤 HWPX 저장만 본다.
//! 입력 `samples/issue8561/distribution-minimal.hwpx`(7,965바이트, SHA-256
//! `12c96b53c99256ee43c7e64c059ccd508c7ae6b5ce554aeeae7664ec606a98fd`)는 한컴오피스로 배포용 저장한
//! 최소 문서다. ebandal/H2Orestart#42 에서 쓰기 암호 `1qa2ws3ed`와 함께 공개됐고 OctopusET/hwpx-decrypt
//! (0BSD) `samples/encrypted.hwpx`와 같다.
//! 근거: 한컴이 공개한 hwpx-owpml-model(Apache-2.0) `OWPMLApi/OWPMLSerialize.cpp`의 배포용 고정 암호로
//! 모든 ODF 엔트리의 sha256-1k 체크섬이 맞는다. 복호화한 settings.xml `DistributeInfo`의 해시는
//! 쓰기 암호의 SHA-1이고 `noCopy`·`noPrint`는 둘 다 `true`다. 한컴 배포용 보도자료(korea.kr
//! 156672807, 그림 23개)는 그림 21개와 미리보기 글의 체크섬이 첫 1KB와 맞지 않는다(한컴은 첫 읽기 조각으로
//! 체크섬을 만들고 열 때 header.xml만 맞춘다, `Document.cpp` `_CreateChecksum`·`__DetectPassword`).
//! 그 경우는 표본의 manifest 체크섬만 바꿔 재현한다.
//! 수정 전(hannote/main `93dcb4d28e`): 「배포용 HWPX 미지원」(`HWPX_DISTRIBUTION_UNSUPPORTED`)으로 열리지 않는다.

use rhwp::document_core::DocumentCore;
use rhwp::parser::{parse_document, parse_document_with_password, ParseError};
use std::io::{Read, Write};

const SAMPLE: &str = "samples/issue8561/distribution-minimal.hwpx";
/// 쓰기 암호 `1qa2ws3ed`의 SHA-1(대문자 16진수).
const WRITE_PASSWORD_SHA1: &str = "54764492423911565F0F97BC6A05E181EE66C2A9";

fn sample() -> Vec<u8> {
    std::fs::read(SAMPLE).expect("배포용 HWPX 표본")
}

fn body_text(document: &rhwp::model::document::Document) -> String {
    document
        .sections
        .iter()
        .flat_map(|section| section.paragraphs.iter())
        .map(|paragraph| paragraph.text.as_str())
        .collect()
}

#[test]
fn distribution_hwpx_opens_locked_with_its_restrictions() {
    let document = parse_document(&sample()).expect("배포용 HWPX 를 고정 암호로 연다");
    assert!(document.header.distribution, "한컴처럼 잠긴 문서로 연다");
    assert!(!document.header.encrypted, "사용자 비밀번호 문서가 아니다");
    assert_eq!(body_text(&document), "배포용 hwpx");
    let info = document
        .doc_info
        .distribution
        .as_ref()
        .expect("settings.xml 의 배포용 설정");
    assert_eq!(info.password_hash, WRITE_PASSWORD_SHA1);
    assert!(info.copy_restricted && info.print_restricted);
    let settings = document
        .hwpx_aux_entry("settings.xml")
        .expect("settings.xml 보존 사본");
    let settings = std::str::from_utf8(settings).expect("UTF-8");
    assert!(!settings.contains("DistributeInfo"), "{settings}");
    assert!(
        settings.contains("CaretPosition"),
        "나머지 설정은 보존: {settings}"
    );

    // 배포용 문서에는 사용자 비밀번호가 없다. 받은 비밀번호와 관계없이 같은 문서로 연다.
    for password in [&b""[..], b"1qa2ws3ed", b"wrong"] {
        let reopened = parse_document_with_password(&sample(), password)
            .expect("비밀번호 입력과 관계없이 연다");
        assert!(reopened.header.distribution && !reopened.header.encrypted);
        assert_eq!(body_text(&reopened), "배포용 hwpx");
    }
}

#[test]
fn distribution_hwpx_checks_write_password_and_saves_plain_after_unlock() {
    let mut core = DocumentCore::from_bytes(&sample()).expect("배포용 HWPX");
    assert_eq!(
        core.distribution_info_native(),
        r#"{"distribution":true,"copyRestricted":true,"printRestricted":true}"#
    );
    assert!(core.check_distribution_password_native("1qa2ws3ed"));
    assert!(!core.check_distribution_password_native("1qa2ws3ee"));

    core.clear_distribution_native();
    let saved = core
        .export_hwpx_native()
        .expect("잠금을 푼 문서를 HWPX로 저장");
    let reopened = parse_document(&saved).expect("일반 HWPX 로 다시 연다");
    assert!(!reopened.header.distribution && !reopened.header.encrypted);
    assert!(reopened.doc_info.distribution.is_none());
    assert_eq!(body_text(&reopened), "배포용 hwpx");
}

/// 표본 manifest에서 `path` 엔트리의 체크섬만 다른 값으로 바꾼다.
fn with_checksum_of(path: &str, checksum: &str) -> Vec<u8> {
    let source = sample();
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(&source)).expect("ZIP");
    let mut out = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).expect("엔트리");
        if entry.name().ok().as_deref() != Some("META-INF/manifest.xml") {
            out.raw_copy_file(entry).expect("원본 엔트리 복사");
            continue;
        }
        let mut manifest = String::new();
        entry
            .read_to_string(&mut manifest)
            .expect("manifest 는 평문");
        let entry_at = manifest
            .find(&format!(r#"full-path="{path}""#))
            .expect("manifest 엔트리");
        let value = entry_at
            + manifest[entry_at..].find(r#" checksum=""#).expect("체크섬")
            + r#" checksum=""#.len();
        let end = value + manifest[value..].find('"').expect("체크섬 끝");
        manifest.replace_range(value..end, checksum);
        let options = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        out.start_file("META-INF/manifest.xml", options)
            .expect("manifest 쓰기");
        out.write_all(manifest.as_bytes()).expect("manifest 본문");
    }
    out.finish().expect("ZIP 닫기").into_inner()
}

/// 32바이트 0의 base64. 어느 평문의 SHA-256과도 맞지 않는다.
const OTHER_CHECKSUM: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

#[test]
fn distribution_hwpx_trusts_header_checksum_like_hancom() {
    // 한컴 저장본처럼 header.xml 밖 엔트리의 체크섬이 첫 1KB와 달라도 끝까지 풀리면 연다.
    let document = parse_document(&with_checksum_of("Preview/PrvText.txt", OTHER_CHECKSUM))
        .expect("미리보기 글 체크섬이 달라도 연다");
    assert!(document.header.distribution);
    assert_eq!(body_text(&document), "배포용 hwpx");

    // 암호 확인은 header.xml 체크섬이 맡는다. 그것이 틀리면 열지 않는다.
    let error = parse_document(&with_checksum_of("Contents/header.xml", OTHER_CHECKSUM))
        .expect_err("header.xml 체크섬이 틀리면 열지 않는다");
    assert!(
        matches!(
            &error,
            ParseError::UnsupportedFormat { code, .. } if *code == "HWPX_DISTRIBUTION_UNSUPPORTED"
        ),
        "{error:?}"
    );
}
