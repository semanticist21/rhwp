//! 한글 XML 서식의 OLE 스트림과 HWPX 표준 항목. 두 형식의 본문은 같은 UTF-16LE다.

use super::document::Document;
use super::provenance::SourceFormat;
use crate::parser::hwpx::reader::MAX_XML_SIZE;
use std::io::Write;

pub(crate) const HEADER_FLAG: u32 = 1 << 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Part {
    Name,
    Schema,
    Instance,
}

impl Part {
    pub(crate) const ALL: [Self; 3] = [Self::Name, Self::Schema, Self::Instance];

    pub(crate) fn stream(self) -> &'static str {
        match self {
            Self::Name => "/XMLTemplate/_SchemaName",
            Self::Schema => "/XMLTemplate/Schema",
            Self::Instance => "/XMLTemplate/Instance",
        }
    }

    pub(crate) fn path(self) -> &'static str {
        match self {
            Self::Name => "XMLTemplate/TemplateSchemaName.txt",
            Self::Schema => "XMLTemplate/TemplateSchema.xsd",
            Self::Instance => "XMLTemplate/TemplateInstance.xml",
        }
    }

    pub(crate) fn id(self) -> &'static str {
        match self {
            Self::Name => "xmltemplateschemaname",
            Self::Schema => "xmltemplateschema",
            Self::Instance => "xmltemplateinstance",
        }
    }

    pub(crate) fn mime(self) -> &'static str {
        match self {
            Self::Name => "text/plain ;charset=utf-16",
            _ => "application/xml ;charset=utf-16",
        }
    }

    pub(crate) fn matches_stream(self, path: &str) -> bool {
        self.stream()
            .trim_start_matches('/')
            .eq_ignore_ascii_case(path.trim_start_matches('/'))
    }

    fn compressed(self, doc: &Document) -> bool {
        self != Self::Name && (doc.header.compressed || doc.provenance.format == SourceFormat::Hwpx)
    }

    pub(crate) fn read(self, doc: &Document) -> Result<Option<Vec<u8>>, String> {
        let Some((_, stream)) = doc
            .extra_streams
            .iter()
            .find(|(p, _)| self.matches_stream(p))
        else {
            return Ok(None);
        };
        let expanded;
        let bytes = if self.compressed(doc) {
            expanded =
                crate::parser::cfb_reader::decompress_stream_limited(stream, MAX_XML_SIZE + 4)
                    .map_err(|err| format!("{}: {err}", self.stream()))?;
            expanded.as_slice()
        } else {
            stream.as_slice()
        };
        let count = bytes
            .get(..4)
            .and_then(|b| b.try_into().ok())
            .map(u32::from_le_bytes);
        let payload = bytes
            .get(4..)
            .ok_or_else(|| format!("{}: XML 서식 길이가 없습니다", self.stream()))?;
        if count.map(|n| n as usize) != Some(payload.len()) {
            return Err(format!(
                "{}: XML 서식 길이가 일치하지 않습니다",
                self.stream()
            ));
        }
        self.validate(payload)?;
        Ok(Some(payload.to_vec()))
    }

    fn validate(self, bytes: &[u8]) -> Result<(), String> {
        let invalid = || {
            format!(
                "{}: XML 서식의 UTF-16 데이터가 올바르지 않습니다",
                self.path()
            )
        };
        if bytes.len() > MAX_XML_SIZE || !bytes.len().is_multiple_of(2) {
            return Err(invalid());
        }
        let text = char::decode_utf16(
            bytes
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]])),
        )
        .collect::<Result<String, _>>()
        .map_err(|_| invalid())?;
        if self != Self::Name {
            let xml = roxmltree::Document::parse(text.trim_start_matches('\u{feff}'))
                .map_err(|err| format!("{}: {err}", self.path()))?;
            if self == Self::Schema
                && !xml
                    .root_element()
                    .has_tag_name(("http://www.w3.org/2001/XMLSchema", "schema"))
            {
                return Err(format!(
                    "{}: XML 스키마의 루트 요소가 올바르지 않습니다",
                    self.path()
                ));
            }
        }
        Ok(())
    }

    fn counted(self, payload: &[u8], compressed: bool) -> Result<Vec<u8>, String> {
        self.validate(payload)?;
        let length = (payload.len() as u32).to_le_bytes();
        if compressed {
            let mut writer =
                flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
            writer
                .write_all(&length)
                .and_then(|()| writer.write_all(payload))
                .map_err(|err| err.to_string())?;
            writer.finish().map_err(|err| err.to_string())
        } else {
            let mut stream = Vec::with_capacity(4 + payload.len());
            stream.extend_from_slice(&length);
            stream.extend_from_slice(payload);
            Ok(stream)
        }
    }

    pub(crate) fn write(self, doc: &mut Document, payload: &[u8]) -> Result<(), String> {
        let stream = self.counted(payload, self.compressed(doc))?;
        if let Some((_, target)) = doc
            .extra_streams
            .iter_mut()
            .find(|(p, _)| self.matches_stream(p))
        {
            *target = stream;
        } else {
            doc.extra_streams.push((self.stream().into(), stream));
        }
        doc.header.flags |= HEADER_FLAG;
        if let Some(flags) = doc
            .header
            .raw_data
            .as_mut()
            .and_then(|raw| raw.get_mut(36..40))
        {
            flags[0] |= HEADER_FLAG as u8;
        }
        Ok(())
    }

    pub(crate) fn for_hwp(
        self,
        doc: &Document,
        compressed: bool,
    ) -> Result<Option<Vec<u8>>, String> {
        let target = self != Self::Name && compressed;
        if self.compressed(doc) == target {
            return Ok(None);
        }
        self.read(doc)?
            .map(|p| self.counted(&p, target))
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{parser, serializer};

    fn utf16(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(u16::to_le_bytes).collect()
    }

    fn template() -> [(Part, Vec<u8>); 3] {
        [
            (Part::Name, utf16("기록 📚")),
            (
                Part::Schema,
                utf16(r#"<xs:schema xmlns:xs="http://www.w3.org/2001/XMLSchema"/>"#),
            ),
            (Part::Instance, utf16("<기록><값>하나</값></기록>")),
        ]
    }

    #[test]
    fn xml_template_flag_without_parts_still_allows_ordinary_hwp_documents_to_export() {
        // 한글 법원 보고서 원본은 XML 서식 비트가 있지만 OLE의 XMLTemplate 저장소는 없다.
        let source = include_bytes!("../../samples/issue6034/2912735_court_report_form.hwp");
        let doc = parser::parse_hwp(source).unwrap();
        assert_ne!(doc.header.flags & HEADER_FLAG, 0);
        assert!(Part::ALL
            .into_iter()
            .all(|part| part.read(&doc).unwrap().is_none()));
        let bytes = serializer::hwpx::serialize_hwpx(&doc).unwrap();
        let reopened = parser::hwpx::parse_hwpx(&bytes).unwrap();
        assert_eq!(reopened.sections.len(), doc.sections.len());
        assert!(Part::ALL
            .into_iter()
            .all(|part| part.read(&reopened).unwrap().is_none()));
    }

    #[test]
    fn xml_template_survives_both_containers_and_instance_edits() {
        let blank = include_bytes!("../../saved/blank2010.hwp");
        let mut doc = parser::parse_hwp(blank).unwrap();
        for (part, bytes) in template() {
            part.write(&mut doc, &bytes).unwrap();
        }
        let hwp = serializer::cfb_writer::serialize_hwp(&doc).unwrap();
        let source = parser::parse_hwp(&hwp).unwrap();
        let name = &source
            .extra_streams
            .iter()
            .find(|(p, _)| Part::Name.matches_stream(p))
            .unwrap()
            .1;
        assert_eq!(name[..4], (utf16("기록 📚").len() as u32).to_le_bytes());
        let hwpx = serializer::hwpx::serialize_hwpx(&source).unwrap();
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&hwpx)).unwrap();
        let mut manifest = String::new();
        use std::io::Read;
        zip.by_name("Contents/content.hpf")
            .unwrap()
            .read_to_string(&mut manifest)
            .unwrap();
        for (part, bytes) in template() {
            let mut actual = Vec::new();
            zip.by_name(part.path())
                .unwrap()
                .read_to_end(&mut actual)
                .unwrap();
            assert_eq!(actual, bytes);
            assert!(manifest.contains(&format!(
                "id=\"{}\" href=\"{}\" media-type=\"{}\"",
                part.id(),
                part.path(),
                part.mime()
            )));
            assert!(manifest.contains(&format!("idref=\"{}\" linear=\"yes\"", part.id())));
        }
        let mut imported = parser::hwpx::parse_hwpx(&hwpx).unwrap();
        assert_ne!(imported.header.flags & HEADER_FLAG, 0);
        let replacement = utf16("<기록><값>둘</값></기록>");
        Part::Instance.write(&mut imported, &replacement).unwrap();
        // HWPX 파서 모델은 비압축, 일반 변환기는 HWP를 압축으로 저장한다.
        for compressed in [false, true] {
            imported.header.compressed = compressed;
            imported.header.flags = (imported.header.flags & !1) | u32::from(compressed);
            let output = serializer::cfb_writer::serialize_hwp(&imported).unwrap();
            let reopened = parser::parse_hwp(&output).unwrap();
            for (part, original) in template() {
                let expected = if part == Part::Instance {
                    &replacement
                } else {
                    &original
                };
                assert_eq!(part.read(&reopened).unwrap().as_ref(), Some(expected));
            }
        }
    }

    #[test]
    fn xml_form_and_bibliography_keep_their_parts_in_the_same_document() {
        use crate::model::bibliography::HWPX_ENTRY;
        use std::io::{Cursor, Read};

        let mut doc = parser::parse_hwp(include_bytes!("../../saved/blank2010.hwp")).unwrap();
        let catalog = br#"<b:Sources xmlns:b="http://schemas.openxmlformats.org/officeDocument/2006/bibliography"/>"#;
        doc.hwpx_aux_entries
            .push((HWPX_ENTRY.into(), catalog.to_vec()));
        for (part, payload) in template() {
            part.write(&mut doc, &payload).unwrap();
        }
        let hwp = serializer::cfb_writer::serialize_hwp(&doc).unwrap();
        let hwpx = serializer::hwpx::serialize_hwpx(&parser::parse_hwp(&hwp).unwrap()).unwrap();
        let mut zip = zip::ZipArchive::new(Cursor::new(&hwpx)).unwrap();
        let mut manifest = String::new();
        zip.by_name("Contents/content.hpf")
            .unwrap()
            .read_to_string(&mut manifest)
            .unwrap();
        let tree = roxmltree::Document::parse(&manifest).unwrap();
        for (id, path) in Part::ALL
            .into_iter()
            .map(|part| (part.id(), part.path()))
            .chain(std::iter::once(("bibliography", HWPX_ENTRY)))
        {
            assert_eq!(
                tree.descendants()
                    .filter(|n| n.attribute("id") == Some(id) && n.attribute("href") == Some(path))
                    .count(),
                1
            );
            assert_eq!(
                tree.descendants()
                    .filter(|n| n.attribute("idref") == Some(id))
                    .count(),
                1
            );
        }
        let reopened = parser::hwpx::parse_hwpx(&hwpx).unwrap();
        assert_eq!(
            reopened.hwpx_aux_entry(HWPX_ENTRY),
            Some(catalog.as_slice())
        );
        for (part, payload) in template() {
            assert_eq!(part.read(&reopened).unwrap(), Some(payload));
        }
    }

    #[test]
    fn xml_template_rejects_truncated_xml_and_preserves_valid_bom() {
        let mut doc = parser::parse_hwp(include_bytes!("../../saved/blank2010.hwp")).unwrap();
        for part in [Part::Schema, Part::Instance] {
            assert!(part.write(&mut doc, &utf16("<foo")).is_err());
            assert!(part.read(&doc).unwrap().is_none());
        }
        assert!(Part::Schema.write(&mut doc, &utf16("<schema/>")).is_err());
        let bom = utf16("\u{feff}<?xml version='1.0' encoding='UTF-16'?><데이터/>");
        Part::Instance.write(&mut doc, &bom).unwrap();
        assert_eq!(Part::Instance.read(&doc).unwrap(), Some(bom));
    }

    #[test]
    fn xml_template_invalid_count_aborts_conversion_without_rewriting_source() {
        let mut doc = parser::parse_hwp(include_bytes!("../../saved/blank2010.hwp")).unwrap();
        let invalid = vec![1, 0, 0, 0, 65, 0];
        doc.extra_streams
            .push((Part::Name.stream().into(), invalid.clone()));
        assert!(serializer::hwpx::serialize_hwpx(&doc).is_err());
        let hwp = serializer::cfb_writer::serialize_hwp(&doc).unwrap();
        let reopened = parser::parse_hwp(&hwp).unwrap();
        assert!(reopened
            .extra_streams
            .iter()
            .any(|(p, data)| Part::Name.matches_stream(p) && *data == invalid));
    }
}
