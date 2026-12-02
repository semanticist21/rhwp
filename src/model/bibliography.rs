//! 한글은 출처 목록 XML을 HWPX의 전용 파트와 HWP의 길이 접두사가 붙은 스트림에 보관한다.

use super::document::Document;

pub const HWPX_ENTRY: &str = "Custom/bibliography.xml";
pub const HWP_STREAM: &str = "/Bibliography";

const SOURCE_NS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/bibliography";

use encoding_rs::{Encoding, UTF_16BE, UTF_16LE, UTF_8};
use quick_xml::{events::Event, Reader};

/// XML 선언은 ASCII 호환 원본과 디코딩한 문자열에서 읽을 수 있다.
fn declaration(bytes: &[u8]) -> Option<Option<String>> {
    if !bytes
        .strip_prefix(b"<?xml")
        .and_then(|suffix| suffix.first())
        .is_some_and(u8::is_ascii_whitespace)
    {
        return Some(None);
    }
    let mut reader = Reader::from_reader(bytes);
    let Event::Decl(decl) = reader.read_event().ok()? else {
        return None;
    };
    Some(decl.encoding().transpose().ok()?.map(|s| s.into_owned()))
}

fn declared_encoding(
    label: Option<&str>,
    detected: Option<&'static Encoding>,
) -> Option<&'static Encoding> {
    match label {
        None => Some(detected.unwrap_or(UTF_8)),
        Some(s) if s.eq_ignore_ascii_case("UTF-16") => Some(if detected == Some(UTF_16BE) {
            UTF_16BE
        } else {
            UTF_16LE
        }),
        Some(s) => Encoding::for_label_no_replacement(s.as_bytes()),
    }
}

fn encoding_of(bytes: &[u8]) -> Option<(&'static Encoding, usize)> {
    if let Some(found) = Encoding::for_bom(bytes) {
        return Some(found);
    }
    // UTF-16LE/BE를 선언한 XML은 BOM 없이도 처음 꺾쇠의 바이트 순서로 구분한다.
    if bytes.starts_with(b"<\0") {
        return Some((UTF_16LE, 0));
    }
    if bytes.starts_with(b"\0<") {
        return Some((UTF_16BE, 0));
    }
    Some((declared_encoding(declaration(bytes)?.as_deref(), None)?, 0))
}

/// 원본은 바이트 그대로 보관하고, 출처 관리에서만 XML 선언과 BOM에 맞게 읽는다.
pub(crate) fn source_text(bytes: &[u8]) -> Option<std::borrow::Cow<'_, str>> {
    let (encoding, offset) = encoding_of(bytes)?;
    let text = encoding.decode_without_bom_handling_and_without_replacement(&bytes[offset..])?;
    if declared_encoding(declaration(text.as_bytes())?.as_deref(), Some(encoding))? != encoding {
        return None;
    }
    let tree = roxmltree::Document::parse(&text).ok()?;
    let root = tree.root_element();
    if !root.has_tag_name((SOURCE_NS, "Sources")) {
        return None;
    }
    Some(text)
}

/// 출처를 편집하면 원본의 BOM과 XML 선언에 맞춰 다시 쓴다.
pub(crate) fn encode_source(xml: &str, original: Option<&[u8]>) -> Option<Vec<u8>> {
    let xml = xml.trim_start_matches('\u{feff}');
    let original_encoding = original.and_then(encoding_of);
    let label = declaration(xml.as_bytes())?;
    // 선언을 생략한 XML에서는 UTF-16의 바이트 순서만 감지할 수 있다.
    let previous = original_encoding.map(|(e, _)| e);
    let encoding =
        if label.is_none() && !matches!(previous, Some(e) if e == UTF_16LE || e == UTF_16BE) {
            UTF_8
        } else {
            declared_encoding(label.as_deref(), previous)?
        };
    let bom = original_encoding.map_or(encoding == UTF_16LE || encoding == UTF_16BE, |(e, n)| {
        (e == encoding && n != 0)
            || (e != encoding && (encoding == UTF_16LE || encoding == UTF_16BE))
    });
    let bytes = if encoding == UTF_16LE || encoding == UTF_16BE {
        let mut bytes = Vec::new();
        for word in bom.then_some(0xfeff).into_iter().chain(xml.encode_utf16()) {
            bytes.extend(if encoding == UTF_16LE {
                word.to_le_bytes()
            } else {
                word.to_be_bytes()
            });
        }
        bytes
    } else {
        let (encoded, _, _) = encoding.encode(xml);
        let mut bytes = Vec::new();
        if bom && encoding == UTF_8 {
            bytes.extend([0xef, 0xbb, 0xbf]);
        }
        bytes.extend_from_slice(&encoded);
        bytes
    };
    source_text(&bytes)?;
    Some(bytes)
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
            tags::owpml_extra_field_type_str(u32::from_be_bytes(*b"%cit")),
            Some("CITATION")
        );
        assert_eq!(
            tags::owpml_extra_field_ctrl_id("BIBLIOGRAPHY"),
            Some(u32::from_be_bytes(*b"%bib"))
        );
    }

    #[test]
    fn named_citation_and_bibliography_keep_text_identity_and_source_tag() {
        let mut core = crate::document_core::DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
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
    fn modified_source_keeps_declared_encoding_and_bom() {
        let sources = |label: &str, title: &str| {
            format!(
                r#"<?xml version="1.0" encoding="{label}"?><Sources xmlns="{SOURCE_NS}"><Source><Title>{title}</Title></Source></Sources>"#
            )
        };
        for (label, encoding) in [
            ("UTF-8", UTF_8),
            ("UTF-16", UTF_16LE),
            ("UTF-16", UTF_16BE),
            ("UTF-16LE", UTF_16LE),
            ("UTF-16BE", UTF_16BE),
            ("EUC-KR", encoding_rs::EUC_KR),
        ] {
            for bom in [false, true] {
                if bom && encoding == encoding_rs::EUC_KR {
                    continue;
                }
                let initial = sources(label, "원본");
                let bytes: Vec<u8> = if encoding == UTF_16LE || encoding == UTF_16BE {
                    bom.then_some(0xfeff)
                        .into_iter()
                        .chain(initial.encode_utf16())
                        .flat_map(|c| {
                            if encoding == UTF_16LE {
                                c.to_le_bytes()
                            } else {
                                c.to_be_bytes()
                            }
                        })
                        .collect()
                } else {
                    let mut data = if bom { vec![0xef, 0xbb, 0xbf] } else { vec![] };
                    data.extend_from_slice(&encoding.encode(&initial).0);
                    data
                };
                assert_eq!(source_text(&bytes).as_deref(), Some(initial.as_str()));
                let modified = sources(label, "수정 📖");
                let updated = encode_source(&modified, Some(&bytes)).unwrap();
                assert_eq!(encoding_of(&updated), encoding_of(&bytes));
                let decoded = source_text(&updated).unwrap();
                let parsed = roxmltree::Document::parse(&decoded).unwrap();
                let title = parsed
                    .descendants()
                    .find(|e| e.has_tag_name((SOURCE_NS, "Title")))
                    .unwrap();
                assert_eq!(title.text(), Some("수정 📖"));
            }
        }
        let kr = sources("EUC-KR", "원본");
        let kr_bytes = encoding_rs::EUC_KR.encode(&kr).0;
        let no_declaration = kr.split_once("?>").unwrap().1;
        let utf8 = encode_source(no_declaration, Some(&kr_bytes)).unwrap();
        assert_eq!(utf8, no_declaration.as_bytes());
        assert!(source_text(sources("UTF-16", "UTF8 바이트").as_bytes()).is_none());
    }

    #[test]
    fn unreadable_catalog_in_hwpx_is_not_opened_as_an_empty_source_list() {
        let mut doc = crate::document_core::DocumentCore::new_empty().document;
        let sources = format!(r#"<Sources xmlns="{SOURCE_NS}"/>"#);
        doc.hwpx_aux_entries
            .push((HWPX_ENTRY.into(), sources.into_bytes()));
        let mut bytes = serialize_hwpx(&doc).unwrap();
        // 중앙 디렉터리의 이 항목 CRC만 실제 내용과 다르게 한다.
        let header = bytes
            .windows(46 + HWPX_ENTRY.len())
            .position(|record| {
                record.starts_with(b"PK\x01\x02") && &record[46..] == HWPX_ENTRY.as_bytes()
            })
            .unwrap();
        bytes[header + 16] ^= 1;
        assert!(parse_document(&bytes).is_err());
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
