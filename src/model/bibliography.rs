//! 한글은 출처 목록 XML을 HWPX의 전용 파트와 HWP의 길이 접두사가 붙은 스트림에 보관한다.

use super::document::Document;

pub const HWPX_ENTRY: &str = "Custom/bibliography.xml";
pub const HWP_STREAM: &str = "/Bibliography";

const SOURCE_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/bibliography";

/// 저장할 때는 원본 바이트를 보관하고, 구조를 읽을 때만 BOM에 맞게 해석한다.
pub(crate) fn source_text(bytes: &[u8]) -> Option<std::borrow::Cow<'_, str>> {
    let (encoding, offset) =
        encoding_rs::Encoding::for_bom(bytes).unwrap_or((encoding_rs::UTF_8, 0));
    let text = encoding.decode_without_bom_handling_and_without_replacement(&bytes[offset..])?;
    let tree = roxmltree::Document::parse(&text).ok()?;
    let root = tree.root_element();
    if !root.has_tag_name((SOURCE_NS, "Sources")) {
        return None;
    }
    Some(text)
}

pub(crate) fn read_hwp_part(doc: &mut Document) {
    let Some(index) = doc
        .extra_streams
        .iter()
        .position(|(name, _)| name == HWP_STREAM)
    else {
        return;
    };
    let raw = &doc.extra_streams[index].1;
    let data = if doc.header.compressed {
        let Ok(bytes) = crate::parser::cfb_reader::decompress_stream_limited(
            raw,
            crate::parser::hwpx::reader::MAX_XML_SIZE + 4,
        ) else {
            return;
        };
        std::borrow::Cow::Owned(bytes)
    } else {
        std::borrow::Cow::Borrowed(raw.as_slice())
    };
    let Some((prefix, xml)) = data.split_at_checked(4) else {
        return;
    };
    if u32::from_le_bytes(prefix.try_into().unwrap()) as usize != xml.len()
        || source_text(xml).is_none()
    {
        return;
    }
    doc.hwpx_aux_entries
        .push((HWPX_ENTRY.to_owned(), xml.to_vec()));
    doc.extra_streams.remove(index);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::parser::{parse_document, tags};
    use crate::serializer::{serialize_hwp, serialize_hwpx};
    use std::io::{Cursor, Read};

    #[test]
    fn native_bibliography_survives_both_formats_and_compression() {
        let source = br#"<b:Sources xmlns:b="http://schemas.openxmlformats.org/officeDocument/2006/bibliography"><b:Source><b:Tag>Paper1</b:Tag><b:Title>A &amp; B</b:Title></b:Source></b:Sources>"#;
        for compressed in [false, true] {
            let mut doc = crate::document_core::DocumentCore::new_empty().document;
            doc.header.compressed = compressed;
            doc.header.raw_data = None;
            doc.header.flags = (doc.header.flags & !1) | u32::from(compressed);
            doc.hwpx_aux_entries
                .push((HWPX_ENTRY.to_owned(), source.to_vec()));
            let binary = serialize_hwp(&doc).unwrap();
            let reopened = parse_document(&binary).unwrap();
            assert_eq!(reopened.hwpx_aux_entry(HWPX_ENTRY), Some(source.as_slice()));
            let bytes = serialize_hwpx(&reopened).unwrap();
            let mut zip = zip::ZipArchive::new(Cursor::new(&bytes)).unwrap();
            let mut manifest = String::new();
            zip.by_name("Contents/content.hpf")
                .unwrap()
                .read_to_string(&mut manifest)
                .unwrap();
            assert_eq!(
                manifest
                    .matches(r#"href="Custom/bibliography.xml""#)
                    .count(),
                1
            );
            assert_eq!(manifest.matches(r#"idref="bibliography""#).count(), 1);
            let from_xml = parse_document(&bytes).unwrap();
            assert_eq!(from_xml.hwpx_aux_entry(HWPX_ENTRY), Some(source.as_slice()));
            assert_eq!(
                parse_document(&serialize_hwp(&from_xml).unwrap())
                    .unwrap()
                    .hwpx_aux_entry(HWPX_ENTRY),
                Some(source.as_slice())
            );
        }
        assert_eq!(
            tags::owpml_extra_field_type_str(tags::ctrl_id(b"%cit")),
            Some("CITATION")
        );
        assert_eq!(
            tags::owpml_extra_field_ctrl_id("BIBLIOGRAPHY"),
            Some(tags::ctrl_id(b"%bib"))
        );
    }

    #[test]
    fn named_citation_and_bibliography_keep_text_identity_and_source_tag() {
        let mut core = crate::document_core::DocumentCore::new_empty();
        for (i, kind, name, value) in [
            (1, "CITATION", "KIM", "Kim (2026)"),
            (2, "BIBLIOGRAPHY", "쓱싹 참고 문헌", "인용 문헌"),
        ] {
            let field = crate::model::control::Field {
                field_id: i,
                instance_id: Some(i),
                ctrl_id: tags::owpml_extra_field_ctrl_id(kind).unwrap(),
                ctrl_data_name: Some(name.to_owned()),
                raw_type: Some(kind.to_owned()),
                ..Default::default()
            };
            let offset = core.document.sections[0].paragraphs[0].text.chars().count();
            core.insert_field_by_path(0, 0, &[], offset, field, value)
                .unwrap();
        }
        for data in [
            serialize_hwp(&core.document).unwrap(),
            serialize_hwpx(&core.document).unwrap(),
        ] {
            let doc = parse_document(&data).unwrap();
            let para = &doc.sections[0].paragraphs[0];
            let names = para
                .controls
                .iter()
                .filter_map(|control| match control {
                    crate::model::control::Control::Field(f) => {
                        Some((f.field_type_str(), f.ctrl_data_name.as_deref()))
                    }
                    _ => None,
                })
                .collect::<Vec<_>>();
            assert_eq!(
                names,
                vec![
                    ("citation", Some("KIM")),
                    ("bibliography", Some("쓱싹 참고 문헌"))
                ]
            );
            assert!(para.text.contains("Kim (2026)"));
            assert!(para.text.contains("인용 문헌"));
        }
    }

    #[test]
    fn source_text_accepts_bom_and_unicode_and_rejects_invalid_xml() {
        let xml = format!(
            r#"<Sources xmlns="{SOURCE_NS}"><Source><Title>한국의 기록 📖</Title></Source></Sources>"#
        );
        let mut utf8 = vec![0xef, 0xbb, 0xbf];
        utf8.extend_from_slice(xml.as_bytes());
        let mut utf16 = vec![0xff, 0xfe];
        for unit in xml.encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        assert_eq!(source_text(&utf8).as_deref(), Some(xml.as_str()));
        assert_eq!(source_text(&utf16).as_deref(), Some(xml.as_str()));
        for bad in [
            "garbage",
            "<Sources>",
            "<Arbitrary/>",
            "<Sources/>",
            "<Sources/><Other/>",
        ] {
            assert!(source_text(bad.as_bytes()).is_none());
        }
    }

    #[test]
    fn damaged_bibliography_is_kept_in_binary_and_blocks_lossy_conversion() {
        for record in [
            vec![9, 0, 0, 0, 1],
            [4_u32.to_le_bytes().as_slice(), b"<bad"].concat(),
        ] {
            let mut doc = crate::document_core::DocumentCore::new_empty().document;
            doc.header.compressed = false;
            doc.header.raw_data = None;
            doc.header.flags &= !1;
            doc.extra_streams
                .push((HWP_STREAM.to_owned(), record.clone()));
            let binary = serialize_hwp(&doc).unwrap();
            let reopened = parse_document(&binary).unwrap();
            assert!(reopened
                .extra_streams
                .iter()
                .any(|(name, bytes)| name == HWP_STREAM && bytes == &record));
            assert!(serialize_hwpx(&reopened).is_err());
        }
    }
}
