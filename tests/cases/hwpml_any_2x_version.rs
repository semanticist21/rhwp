//! 한컴처럼 2.x HWPML은 판 번호와 상관없이 연다. 확인한 판(2.1·2.7·2.9·2.91)이 아니면
//! 여는 경고를 남기고, 2.x가 아닌 판은 그대로 거절한다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::parser::hml::{parse_hml, HmlError, HmlWarningCode};

fn hml(version: &str) -> String {
    format!(
        r#"<HWPML Version="{version}"><HEAD/><BODY><SECTION><P><TEXT><CHAR>본문</CHAR></TEXT></P></SECTION></BODY><TAIL/></HWPML>"#
    )
}

#[test]
fn untested_2x_versions_open_with_a_warning() {
    for version in ["2.0", "2.5", "2.8", "2.92"] {
        let parsed = parse_hml(hml(version).as_bytes())
            .unwrap_or_else(|error| panic!("HWPML {version}은 열려야 한다: {error}"));
        assert_eq!(parsed.metadata.hwpml_version.as_deref(), Some(version));
        assert_eq!(parsed.document.sections[0].paragraphs[0].text, "본문");
        let warning = parsed
            .warnings
            .iter()
            .find(|warning| warning.xml_path == "/HWPML/@Version")
            .unwrap_or_else(|| panic!("HWPML {version}은 판 경고를 남겨야 한다"));
        assert_eq!(warning.code, HmlWarningCode::UnsupportedAttribute);
        assert!(warning.message.contains(version), "{}", warning.message);
    }
}

#[test]
fn tested_versions_open_without_a_version_warning() {
    for version in ["2.1", "2.7", "2.9", "2.91"] {
        let parsed = parse_hml(hml(version).as_bytes()).unwrap();
        assert!(parsed
            .warnings
            .iter()
            .all(|warning| warning.xml_path != "/HWPML/@Version"));
    }
}

#[test]
fn non_2x_versions_are_still_refused() {
    for version in ["", "2", "2.", "2.x", "2.9a", "3.0", "1.9", "9.9"] {
        assert!(
            matches!(
                parse_hml(hml(version).as_bytes()),
                Err(HmlError::UnsupportedVersion(found)) if found == version
            ),
            "HWPML {version:?}은 거절해야 한다"
        );
    }
}
