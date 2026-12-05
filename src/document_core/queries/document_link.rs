use crate::{document_core::DocumentCore, error::HwpError, model::document_link};

impl DocumentCore {
    pub fn document_link_json(&self) -> String {
        match document_link::read(&self.document) {
            Ok(link) => serde_json::to_string(&link).unwrap(),
            Err(error) => serde_json::json!({"error": error}).to_string(),
        }
    }

    pub fn set_document_link_json(&mut self, json: &str) -> Result<(), HwpError> {
        let link = serde_json::from_str(json).map_err(|e| HwpError::InvalidField(e.to_string()))?;
        document_link::set(&mut self.document, link).map_err(HwpError::InvalidField)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    fn blank() -> DocumentCore {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core
    }

    fn link(path: &str, flags: u8) -> Value {
        json!({"path":path, "pageInherit":flags & 1 != 0, "footnoteInherit":flags & 2 != 0})
    }

    fn check(core: &DocumentCore, expected: &Value) {
        assert_eq!(
            serde_json::from_str::<Value>(&core.document_link_json()).unwrap(),
            *expected
        );
    }

    fn stream(core: &DocumentCore) -> &[u8] {
        &core
            .document()
            .extra_streams
            .iter()
            .find(|(p, _)| p == "/DocOptions/_LinkDoc")
            .unwrap()
            .1
    }

    #[test]
    fn document_link_blocks_lossy_hml_until_cleared() {
        let bytes = br#"<HWPML Version="2.91"><HEAD/><BODY><SECTION><P><TEXT><CHAR>ok</CHAR></TEXT></P></SECTION></BODY><TAIL/></HWPML>"#;
        let mut core = DocumentCore::from_bytes(bytes).unwrap();
        core.export_hml_native().unwrap();
        core.set_document_link_json(&link("next.hwp", 1).to_string())
            .unwrap();
        for error in [
            core.hml_export_preflight().unwrap_err(),
            core.export_hml_native().unwrap_err(),
        ] {
            assert!(error
                .blockers()
                .iter()
                .any(|b| b.code == "HML_DOCUMENT_LINK" && b.message.contains("HWPX")));
        }
        core.set_document_link_json(&link("", 0).to_string())
            .unwrap();
        core.export_hml_native().unwrap();
    }

    #[test]
    fn document_link_resolves_namespace_and_preserves_rebound_extensions() {
        let mut core = blank();
        let foreign =
            r#"<hh:docOption xmlns:hh="urn:other"><hh:linkinfo path="foreign"/></hh:docOption>"#;
        let inner = r#"<hh:linkinfo xmlns:hh="urn:other" path="inner"/>"#;
        let ns = document_link::HEAD_NS;
        for option in [
            format!(
                r#"<h:docOption xmlns:h="{ns}">{inner}<h:linkinfo path="next.hwp" pageInherit="1"/></h:docOption>"#
            ),
            format!(
                r#"<docOption xmlns="{ns}">{inner}<linkinfo path="next.hwp" pageInherit="1"/></docOption>"#
            ),
            format!(
                r#"<hh:docOption>{inner}<h:linkinfo xmlns:h="{ns}" path="next.hwp" pageInherit="1"/></hh:docOption>"#
            ),
        ] {
            core.document_mut().doc_info.hwpx_head_tail = Some(format!("{foreign}{option}"));
            let mut reopened =
                DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
            check(&reopened, &link("next.hwp", 1));
            let next = link("changed.hwp", 2);
            reopened.set_document_link_json(&next.to_string()).unwrap();
            let tail = reopened
                .document()
                .doc_info
                .hwpx_head_tail
                .as_deref()
                .unwrap();
            assert!(tail.contains(foreign) && tail.contains(inner));
            let back =
                DocumentCore::from_bytes(&reopened.export_hwp_with_adapter().unwrap()).unwrap();
            check(&back, &next);
        }
        core.document_mut().doc_info.hwpx_head_tail = Some(format!(
            r#"<h:docOption xmlns:h="{ns}" xmlns:hh="urn:other"/>"#
        ));
        core.set_document_link_json(&link("added.hwp", 3).to_string())
            .unwrap();
        check(&core, &link("added.hwp", 3));
    }

    #[test]
    fn document_link_keeps_root_bindings_across_the_whole_header() {
        use crate::parser::hwpx::header::parse_hwpx_header;
        use crate::serializer::hwpx::{context::SerializeContext, header::write_header};

        let mut core = DocumentCore::from_bytes(&blank().export_hwpx_native().unwrap()).unwrap();
        let ns = document_link::HEAD_NS;
        let xml = format!(
            r#"<h:head xmlns:h="{ns}" xmlns:hh="urn:other" xmlns:v="urn:vendor">
            <h:refList/>
            <h:compatibleDocument targetProgram="HWP201X"><h:layoutCompatibility/></h:compatibleDocument>
            <h:docOption v:extra="keep"><hh:linkinfo path="foreign"/><h:linkinfo path="real"/></h:docOption>
            <v:refList/>
            <v:head><h:refList/><h:docOption><h:linkinfo path="nested"/></h:docOption></v:head>
            <h:trackchageConfig flags="56"/>
            <v:extension xmlns:h="urn:local"><h:item/></v:extension>
        </h:head>"#
        );
        core.document_mut().doc_info.hwpx_head_tail =
            parse_hwpx_header(&xml).unwrap().0.hwpx_head_tail;
        check(&core, &link("real", 0));
        core.set_document_link_json(&link("changed", 1).to_string())
            .unwrap();

        let doc = core.document();
        let xml = write_header(doc, &SerializeContext::collect_from_document(doc)).unwrap();
        let parsed = roxmltree::Document::parse(std::str::from_utf8(&xml).unwrap()).unwrap();
        for name in ["compatibleDocument", "trackchageConfig", "docOption"] {
            assert!(parsed.descendants().any(|n| n.has_tag_name((ns, name))));
        }
        let path = |uri| {
            parsed
                .descendants()
                .find(|n| n.has_tag_name((uri, "linkinfo")))
                .unwrap()
                .attribute("path")
        };
        assert_eq!(path("urn:other"), Some("foreign"));
        assert_eq!(path(ns), Some("changed"));
        for name in ["refList", "head"] {
            assert!(parsed
                .descendants()
                .any(|n| n.has_tag_name(("urn:vendor", name))));
        }
        assert!(parsed
            .descendants()
            .any(|n| n.has_tag_name(("urn:local", "item"))));
        assert!(parsed
            .descendants()
            .any(|n| n.attribute(("urn:vendor", "extra")) == Some("keep")));
        let reopened = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
        check(&reopened, &link("changed", 1));
        let hwp = DocumentCore::from_bytes(&reopened.export_hwp_with_adapter().unwrap()).unwrap();
        check(&hwp, &link("changed", 1));
    }

    #[test]
    fn document_link_preserves_hwpers_display_defaults_until_linked() {
        let mut core = blank();
        let defaults = [
            1, 0, 0, 0, 0, 0, 0, 0, 100, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0, 0, 0, 0,
        ];
        core.document_mut()
            .extra_streams
            .iter_mut()
            .find(|(p, _)| p == "/DocOptions/_LinkDoc")
            .unwrap()
            .1 = defaults.to_vec();
        let mut reopened =
            DocumentCore::from_bytes(&core.export_hwp_with_adapter().unwrap()).unwrap();
        assert_eq!(stream(&reopened), defaults);
        check(&reopened, &link("", 0));
        let hwpx = DocumentCore::from_bytes(&reopened.export_hwpx_native().unwrap()).unwrap();
        check(&hwpx, &link("", 0));
        let expected = link("next.hwp", 3);
        reopened
            .set_document_link_json(&expected.to_string())
            .unwrap();
        let linked =
            DocumentCore::from_bytes(&reopened.export_hwp_with_adapter().unwrap()).unwrap();
        check(&linked, &expected);
    }

    #[test]
    fn document_link_explicit_clear_repairs_bad_stream_but_refuses_ambiguous_xml() {
        let mut core = blank();
        let mut invalid_utf16 = vec![0; 524];
        invalid_utf16[..2].copy_from_slice(&0xd800u16.to_le_bytes());
        invalid_utf16[520] = 0x83;
        let truncated = "document.hwp"
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        assert_eq!(truncated.len(), 24);
        for broken in [vec![1, 2], invalid_utf16, truncated] {
            core.document_mut()
                .extra_streams
                .iter_mut()
                .find(|(p, _)| p == "/DocOptions/_LinkDoc")
                .unwrap()
                .1 = broken.clone();
            assert!(core.document_link_json().contains("error"));
            assert!(core.export_hwpx_native().is_err());
            let saved = core.save_snapshot_native();
            core.set_document_link_json(&link("", 0).to_string())
                .unwrap();
            let reopened =
                DocumentCore::from_bytes(&core.export_hwp_with_adapter().unwrap()).unwrap();
            check(&reopened, &link("", 0));
            assert_eq!(
                stream(&reopened)[520],
                if broken.len() == 524 { 0x80 } else { 0 }
            );
            core.restore_snapshot_native(saved).unwrap();
            assert_eq!(stream(&core), broken.as_slice());
        }
        for ambiguous in [
            r#"<hh:docOption><hh:linkinfo path="one" path="two"/></hh:docOption>"#,
            r#"<hh:docOption><hh:linkinfo path="one"/><hh:linkinfo path="two"/></hh:docOption>"#,
            r#"<hh:docOption/><hh:docOption><hh:linkinfo path="two"/></hh:docOption>"#,
            r#"<hh:docOption><hh:linkinfo path="one"/>"#,
        ] {
            core.document_mut().doc_info.hwpx_head_tail = Some(ambiguous.into());
            assert!(core
                .set_document_link_json(&link("", 0).to_string())
                .is_err());
            assert_eq!(
                core.document().doc_info.hwpx_head_tail.as_deref(),
                Some(ambiguous)
            );
        }
    }

    #[test]
    fn document_link_hancom_bits_round_trip_and_clear_with_undo() {
        // 한컴에서 next.hwp로 연결한 세 저장본의 마지막 DWORD는 각각 1, 2, 3이다.
        let mut core = blank();
        for bits in 1..=3 {
            let expected = link("next.hwp", bits);
            core.set_document_link_json(&expected.to_string()).unwrap();
            let hwp = DocumentCore::from_bytes(&core.export_hwp_with_adapter().unwrap()).unwrap();
            let mut bytes = vec![0; 524];
            bytes[..16].copy_from_slice(b"n\0e\0x\0t\0.\0h\0w\0p\0");
            bytes[520] = bits;
            assert_eq!(stream(&hwp), bytes.as_slice());
            check(&hwp, &expected);

            let mut hwpx = DocumentCore::from_bytes(&hwp.export_hwpx_native().unwrap()).unwrap();
            check(&hwpx, &expected);
            let saved = hwpx.save_snapshot_native();
            let cleared = link("", 0);
            hwpx.set_document_link_json(&cleared.to_string()).unwrap();
            let blank = DocumentCore::from_bytes(&hwpx.export_hwp_with_adapter().unwrap()).unwrap();
            assert_eq!(stream(&blank), &[0; 524]);
            check(&blank, &cleared);
            hwpx.restore_snapshot_native(saved).unwrap();
            check(&hwpx, &expected);
            let back = DocumentCore::from_bytes(&hwpx.export_hwp_with_adapter().unwrap()).unwrap();
            assert_eq!(stream(&back), bytes.as_slice());
            check(&back, &expected);
        }
    }

    #[test]
    fn document_link_keeps_xml_extensions_and_rejects_lossy_paths() {
        let core = blank();
        let mut core = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
        let tail = r#"<hh:docOption vendor='keep'><!-- <hh:linkinfo/> --><hh:linkinfo extra='path="wrong" >' path='old' pageInherit='true'><hh:extension/></hh:linkinfo><hh:licensemark type="CCL" flag="1" lang="6"/></hh:docOption><hh:trackchageConfig flags="56"/>"#;
        core.document_mut().doc_info.hwpx_head_tail = Some(tail.into());
        check(&core, &link("old", 1));
        let path = format!("{}😀", "가".repeat(257));
        let valid = link(&path, 2);
        core.set_document_link_json(&valid.to_string()).unwrap();
        assert!(core.document().doc_info.raw_stream_dirty);
        let xml = core.document().doc_info.hwpx_head_tail.as_deref().unwrap();
        assert_eq!(
            xml,
            tail.replace(
                "path='old' pageInherit='true'",
                &format!("path='{path}' pageInherit='0' footnoteInherit=\"1\"")
            )
        );
        for invalid in [
            link(&(path.clone() + "x"), 1),
            link("bad\0path", 0),
            json!({"path":"missing flags"}),
        ] {
            assert!(core.set_document_link_json(&invalid.to_string()).is_err());
            check(&core, &valid);
        }
        let hwp = DocumentCore::from_bytes(&core.export_hwp_with_adapter().unwrap()).unwrap();
        check(&hwp, &valid);
        assert_eq!(&stream(&hwp)[518..520], &[0, 0]);

        // 외부에서 온 긴 HWPX 경로는 원문으로 저장할 수 있고 HWP 변환만 거절한다.
        let long = path + "x";
        core.document_mut().doc_info.hwpx_head_tail =
            Some(tail.replace("path='old'", &format!("path='{long}'")));
        let reopened = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
        check(&reopened, &link(&long, 1));
        assert!(reopened.export_hwp_with_adapter().is_err());
    }

    #[test]
    fn document_link_adds_missing_options_and_preserves_reserved_stream_bits() {
        let mut core = blank();
        let expected = link("..\\보고서 & '부록'.hwp", 3);
        for tail in [
            "<hh:trackchageConfig flags='0'/>",
            "<hh:docOption keep='1'/>",
            "<hh:docOption><hh:licensemark/></hh:docOption>",
        ] {
            core.document_mut().doc_info.hwpx_head_tail = Some(tail.into());
            core.set_document_link_json(&expected.to_string()).unwrap();
            let xml = core.document().doc_info.hwpx_head_tail.as_deref().unwrap();
            assert!(xml.contains("&amp;") && xml.contains("&apos;"));
            assert_eq!(xml.matches("<hh:docOption").count(), 1);
            check(&core, &expected);
        }

        let mut core = blank();
        let bytes = &mut core
            .document_mut()
            .extra_streams
            .iter_mut()
            .find(|(p, _)| p == "/DocOptions/_LinkDoc")
            .unwrap()
            .1;
        bytes[..520].fill(0);
        bytes[100] = 1;
        bytes[520..524].copy_from_slice(&[0x80, 1, 2, 3]);
        let saved = core.save_snapshot_native();
        let clean = DocumentCore::from_bytes(&core.export_hwp_with_adapter().unwrap()).unwrap();
        assert_eq!(&stream(&clean)[..520], &[0; 520]);
        assert_eq!(stream(&core)[100], 1);
        core.set_document_link_json(&expected.to_string()).unwrap();
        assert_eq!(&stream(&core)[520..], &[0x83, 1, 2, 3]);
        core.set_document_link_json(&link("", 0).to_string())
            .unwrap();
        assert_eq!(&stream(&core)[..520], &[0; 520]);
        assert_eq!(&stream(&core)[520..], &[0x80, 1, 2, 3]);
        core.restore_snapshot_native(saved).unwrap();
        assert_eq!(stream(&core)[100], 1);
    }
}
