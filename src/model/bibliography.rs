//! 한글은 출처 목록 XML을 HWPX의 전용 파트와 HWP의 길이 접두사가 붙은 스트림에 보관한다.

use super::document::Document;

pub const HWPX_ENTRY: &str = "Custom/bibliography.xml";
pub const HWP_STREAM: &str = "/Bibliography";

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
    if u32::from_le_bytes(prefix.try_into().unwrap()) as usize != xml.len() {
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
    fn damaged_bibliography_is_kept_in_binary_and_blocks_lossy_conversion() {
        let mut doc = crate::document_core::DocumentCore::new_empty().document;
        doc.extra_streams
            .push((HWP_STREAM.to_owned(), vec![9, 0, 0, 0, 1]));
        let binary = serialize_hwp(&doc).unwrap();
        let reopened = parse_document(&binary).unwrap();
        assert!(reopened
            .extra_streams
            .iter()
            .any(|(name, bytes)| name == HWP_STREAM && bytes == &[9, 0, 0, 0, 1]));
        assert!(serialize_hwpx(&reopened).is_err());
    }
}
