//! 글맵시와 인용·참고문헌은 한컴의 조판 부호 목록에서 각각 찾고 해제한다.
use rhwp::{document_core::DocumentCore, model::control::Field, parser::tags};

#[test]
fn text_art_control_code_is_distinct_from_ordinary_rectangles() {
    for ext in ["hwp", "hwpx"] {
        let bytes = std::fs::read(format!("tests/fixtures/text_art/inflate_shadow.{ext}")).unwrap();
        let mut core = DocumentCore::from_bytes(&bytes).unwrap();
        let other = core.control_codes_native(&["그리기".into()]).len();
        let art = ["글맵시".into()];
        assert_eq!(core.control_codes_native(&art).len(), 1);
        assert_eq!(core.erase_control_codes_native(&art, None).unwrap(), 1);
        assert!(core.control_codes_native(&art).is_empty());
        assert_eq!(core.control_codes_native(&["그리기".into()]).len(), other);
    }
}

#[test]
fn citation_and_bibliography_control_codes_preserve_display_text() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    for (i, kind, name, value) in [
        (1, "CITATION", "KIM", "Kim (2026)"),
        (2, "BIBLIOGRAPHY", "쓱싹 참고 문헌", "출처 목록"),
    ] {
        let field = Field {
            field_id: i,
            instance_id: Some(i),
            ctrl_id: tags::owpml_extra_field_ctrl_id(kind).unwrap(),
            ctrl_data_name: Some(name.to_owned()),
            raw_type: Some(kind.to_owned()),
            ..Default::default()
        };
        let offset = core.document().sections[0].paragraphs[0]
            .text
            .chars()
            .count();
        core.insert_field_by_path(0, 0, &[], offset, field, value)
            .unwrap();
    }
    for bytes in [
        core.export_hwp_with_adapter_snapshot().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
        for label in ["인용", "참고문헌"] {
            let kinds = [label.to_string()];
            assert_eq!(reopened.control_codes_native(&kinds).len(), 1);
            assert_eq!(
                reopened.erase_control_codes_native(&kinds, None).unwrap(),
                1
            );
            assert!(reopened.control_codes_native(&kinds).is_empty());
            assert_eq!(
                reopened.document().sections[0].paragraphs[0].text,
                "Kim (2026)출처 목록"
            );
        }
    }
}
