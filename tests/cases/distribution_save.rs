//! 배포용 문서 저장·암호 확인·변경·해제 계약.
//!
//! 해시는 한컴 12.30 Mac의 `HENLVZMakePassword`가 같은 암호로 낸 값과 같다
//! (SHA-1 대문자 16진수). 한컴은 이 해시를 Scripts·ViewText의 DISTRIBUTE_DOC_DATA에서 읽는다.

use rhwp::document_core::DocumentCore;
use rhwp::parser::crypto::distribution_password_hash;

const HANCOM_DISTRIBUTION: &[u8] =
    include_bytes!("../../samples/한글문서파일형식_5.0_revision1.3.hwp");
const BLANK: &[u8] = include_bytes!("../../saved/blank2010.hwp");

fn info(core: &DocumentCore) -> serde_json::Value {
    serde_json::from_str(&core.distribution_info_native()).unwrap()
}

#[test]
fn distribution_password_hash_matches_hancom() {
    assert_eq!(
        distribution_password_hash("135792").unwrap(),
        "9711BEE862857676306A0D08C851F1A133EA11A9"
    );
    assert_eq!(
        distribution_password_hash("12345").unwrap(),
        "8CB2237D0679CA88DB6464EAC60DA96345513964"
    );
    assert!(distribution_password_hash("").is_err());
    assert!(distribution_password_hash("한글암호입니다").is_err());
    assert!(distribution_password_hash(&"a".repeat(45)).is_err());
}

#[test]
fn hancom_distribution_document_reports_its_restrictions() {
    let core = DocumentCore::from_bytes(HANCOM_DISTRIBUTION).unwrap();
    assert!(core.document().header.distribution);
    let stored = core.document().doc_info.distribution.clone().unwrap();
    assert_eq!(stored.password_hash.len(), 40);
    assert!(stored.password_hash.bytes().all(|b| b.is_ascii_hexdigit()));
    assert_eq!(info(&core)["distribution"], true);
    assert!(!core.check_distribution_password_native("12345"));
}

#[test]
fn saved_distribution_document_reopens_locked_with_its_settings() {
    let mut core = DocumentCore::from_bytes(BLANK).unwrap();
    assert_eq!(info(&core)["distribution"], false);
    core.set_distribution_native("135792", true, false).unwrap();
    let paragraphs = core.document().sections[0].paragraphs.len();
    let bytes = core.export_hwp_native().unwrap();

    let reopened = DocumentCore::from_bytes(&bytes).unwrap();
    assert!(reopened.document().header.distribution);
    assert_eq!(reopened.document().sections[0].paragraphs.len(), paragraphs);
    assert_eq!(
        info(&reopened),
        serde_json::json!({"distribution": true, "copyRestricted": true, "printRestricted": false})
    );
    assert!(reopened.check_distribution_password_native("135792"));
    assert!(!reopened.check_distribution_password_native("135793"));

    // 그대로 다시 저장하면 #1768처럼 일반 문서로 낮춘다. 배포용은 고른 저장에서만 쓴다.
    let plain = DocumentCore::from_bytes(&reopened.export_hwp_native().unwrap()).unwrap();
    assert!(!plain.document().header.distribution);
}

#[test]
fn changing_hancom_distribution_password_rewraps_scripts_and_sections() {
    let mut core = DocumentCore::from_bytes(HANCOM_DISTRIBUTION).unwrap();
    let paragraphs = core.document().sections[0].paragraphs.len();
    core.set_distribution_native("246810", false, true).unwrap();
    let reopened = DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
    // Scripts의 레코드가 먼저 읽히므로 옛 해시가 남아 있으면 새 암호가 맞지 않는다.
    assert!(reopened.check_distribution_password_native("246810"));
    assert_eq!(
        info(&reopened),
        serde_json::json!({"distribution": true, "copyRestricted": false, "printRestricted": true})
    );
    assert_eq!(reopened.document().sections[0].paragraphs.len(), paragraphs);
}

#[test]
fn clearing_distribution_saves_an_ordinary_document() {
    let mut core = DocumentCore::from_bytes(HANCOM_DISTRIBUTION).unwrap();
    assert_eq!(info(&core)["distribution"], true);
    core.clear_distribution_native();
    assert_eq!(info(&core)["distribution"], false);
    let mut core = DocumentCore::from_bytes(BLANK).unwrap();
    core.set_distribution_native("135792", false, false)
        .unwrap();
    core.clear_distribution_native();
    let reopened = DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
    assert!(!reopened.document().header.distribution);
    assert_eq!(info(&reopened)["distribution"], false);
}
