//! 연결 문서는 HWP의 독립 스트림 또는 HWPX 머리의 문서 옵션에 있다.
//! 원본 형식 한 곳만 고치고 다른 형식으로 저장할 때 변환한다.

use super::document::Document;
use crate::parser::hwpx::utils::{attr_str, parse_bool, raw_attribute_value_range};
use quick_xml::{
    events::{BytesStart, Event},
    name::{Namespace, ResolveResult},
    NsReader,
};
use serde::{Deserialize, Serialize};
use std::ops::Range;

pub(crate) const HEAD_NS: &str = "http://www.hancom.co.kr/hwpml/2011/head";
pub(crate) const STREAM: &str = "/DocOptions/_LinkDoc";
const PATH_BYTES: usize = 520;
const STREAM_BYTES: usize = PATH_BYTES + 4;

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct DocumentLink {
    path: String,
    page_inherit: bool,
    footnote_inherit: bool,
}

fn is_stream(path: &str) -> bool {
    path.trim_start_matches('/')
        .eq_ignore_ascii_case(&STREAM[1..])
}

/// 한컴 서식에는 종료 문자 뒤에도 이전 경로가 남는다. 저장용 복사본에서만 지운다.
pub(crate) fn clear_path_padding(path: &str, bytes: &mut [u8]) {
    if !is_stream(path) || bytes.len() < STREAM_BYTES {
        return;
    }
    let field = &mut bytes[..PATH_BYTES];
    if let Some(end) = field.chunks_exact(2).position(|u| u == [0, 0]) {
        field[end * 2..].fill(0);
    }
}

/// 연결 경로 없이 쪽(bit 0)·각주(bit 1) 번호 이어받기만 담은 스트림.
pub(crate) fn inheritance_stream(page: bool, footnote: bool) -> Vec<u8> {
    let mut data = vec![0; STREAM_BYTES];
    data[PATH_BYTES] = u8::from(page) | (u8::from(footnote) << 1);
    data
}

impl DocumentLink {
    pub(crate) fn attributes(&self) -> [(&'static str, &str); 3] {
        [
            ("path", &self.path),
            ("pageInherit", if self.page_inherit { "1" } else { "0" }),
            (
                "footnoteInherit",
                if self.footnote_inherit { "1" } else { "0" },
            ),
        ]
    }

    fn validate(&self) -> Result<(), String> {
        if self.path.encode_utf16().count() >= PATH_BYTES / 2 {
            return Err("연결 문서 경로가 너무 깁니다. 경로를 줄여 주세요.".into());
        }
        if self
            .path
            .chars()
            .any(|c| c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}'))
        {
            return Err("연결 문서 경로에 사용할 수 없는 문자가 있습니다.".into());
        }
        Ok(())
    }

    fn from_stream(bytes: &[u8]) -> Result<Self, String> {
        // hwpers의 create_doc_options는 이 자리에 버전과 보기·편집 기본값만 쓴다.
        // 잘린 연결 경로와 구별하려고 길이와 여섯 DWORD가 모두 일치할 때만 인정한다.
        if bytes == [1, 0, 100, 0, 1, 0].map(u32::to_le_bytes).as_flattened() {
            return Ok(Self::default());
        }
        let raw = bytes
            .get(..STREAM_BYTES)
            .ok_or("연결 문서 정보가 불완전합니다.")?;
        let units: Vec<_> = raw[..PATH_BYTES]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|u| *u != 0)
            .collect();
        Ok(Self {
            path: String::from_utf16(&units).map_err(|_| "연결 문서 경로를 읽을 수 없습니다.")?,
            page_inherit: raw[PATH_BYTES] & 1 != 0,
            footnote_inherit: raw[PATH_BYTES] & 2 != 0,
        })
    }

    fn write_stream(&self, bytes: &mut Vec<u8>) -> Result<(), String> {
        self.validate()?;
        if bytes.len() < STREAM_BYTES {
            bytes.resize(STREAM_BYTES, 0);
        }
        // 짧은 경로로 바꾸거나 해제할 때 옛 경로가 종료 문자 뒤에 남지 않게 한다.
        bytes[..PATH_BYTES].fill(0);
        for (slot, unit) in bytes.chunks_exact_mut(2).zip(self.path.encode_utf16()) {
            slot.copy_from_slice(&unit.to_le_bytes());
        }
        bytes[PATH_BYTES] = (bytes[PATH_BYTES] & !3)
            | u8::from(self.page_inherit)
            | (u8::from(self.footnote_inherit) << 1);
        Ok(())
    }

    fn patch_tag(&self, tag: &str) -> String {
        let mut tag = tag.to_owned();
        for (name, value) in self.attributes() {
            let escaped = quick_xml::escape::escape(value);
            if let Some(range) = raw_attribute_value_range(&tag, name) {
                tag.replace_range(range, &escaped);
            } else {
                let end = tag.len() - if tag.ends_with("/>") { 2 } else { 1 };
                tag.insert_str(end, &format!(" {name}=\"{escaped}\""));
            }
        }
        tag
    }
}

enum Location {
    Tag(Range<usize>),
    InsideOption {
        at: usize,
        prefix: String,
        empty: bool,
    },
    MissingOption(usize),
}

/// 머리 원문에서 떼어 낸 조각도 읽도록 바깥 hh 선언을 복원한다. 실제 선언이 우선한다.
pub(crate) fn head_reader(xml: &str) -> Result<NsReader<&[u8]>, String> {
    let mut reader = NsReader::from_str(xml);
    let head = BytesStart::new("hh:head").with_attributes([("xmlns:hh", HEAD_NS)]);
    reader
        .resolver_mut()
        .push(&head)
        .map_err(|e| e.to_string())?;
    Ok(reader)
}

/// 머리의 직접 자식 docOption 아래에서만 찾는다. 주석이나 확장 요소의 동명 태그는 건드리지 않는다.
fn locate(tail: &str) -> Result<(DocumentLink, Location), String> {
    let mut reader = head_reader(tail)?;
    let mut option = None;
    let mut inside_option = false;
    let mut insert = tail.len();
    let mut link = DocumentLink::default();
    loop {
        let start = reader.buffer_position() as usize;
        let event = reader.read_event().map_err(|e| e.to_string())?;
        let end = reader.buffer_position() as usize;
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(tag) | Event::Empty(tag) => {
                let (ns, local) = reader.resolver().resolve_element(tag.name());
                if ns == ResolveResult::Bound(Namespace(HEAD_NS)) {
                    match (inside_option, local.as_ref()) {
                        (false, "docOption") => {
                            if option.is_some() {
                                return Err(
                                    "문서 옵션이 여러 개라 연결 문서를 확인할 수 없습니다.".into(),
                                );
                            }
                            let prefix = tag
                                .name()
                                .prefix()
                                .map(|p| format!("{}:", p.into_inner()))
                                .unwrap_or_default();
                            let target = Location::InsideOption {
                                at: if empty { end - 2 } else { end },
                                prefix,
                                empty,
                            };
                            inside_option = !empty;
                            option = Some(target);
                            continue;
                        }
                        (false, "trackchageConfig" | "trackChangeConfig") => {
                            insert = insert.min(start)
                        }
                        (true, "linkinfo") => {
                            if matches!(option, Some(Location::Tag(_))) {
                                return Err(
                                    "연결 문서 설정이 여러 개라 대상을 확인할 수 없습니다.".into(),
                                );
                            }
                            for attr in tag.attributes() {
                                let attr = attr.map_err(|e| e.to_string())?;
                                match attr.key.as_ref() {
                                    "path" => link.path = attr_str(&attr),
                                    "pageInherit" => link.page_inherit = parse_bool(&attr),
                                    "footnoteInherit" => link.footnote_inherit = parse_bool(&attr),
                                    _ => {}
                                }
                            }
                            option = Some(Location::Tag(start..end));
                        }
                        _ => {}
                    }
                }
                if !empty {
                    reader.read_to_end(tag.name()).map_err(|e| e.to_string())?;
                }
            }
            Event::End(_) => inside_option = false,
            Event::Eof if inside_option => return Err("문서 옵션의 끝을 찾을 수 없습니다.".into()),
            Event::Eof => return Ok((link, option.unwrap_or(Location::MissingOption(insert)))),
            _ => {}
        }
    }
}

pub(crate) fn has_xml_link(tail: &str) -> bool {
    matches!(locate(tail), Ok((_, Location::Tag(_))))
}

pub(crate) fn read(doc: &Document) -> Result<DocumentLink, String> {
    if let Some(tail) = &doc.doc_info.hwpx_head_tail {
        return locate(tail).map(|(link, _)| link);
    }
    match doc.extra_streams.iter().find(|(p, _)| is_stream(p)) {
        Some((_, bytes)) => DocumentLink::from_stream(bytes),
        None => Ok(DocumentLink::default()),
    }
}

pub(crate) fn set(doc: &mut Document, link: DocumentLink) -> Result<(), String> {
    link.validate()?;
    if let Some(tail) = &mut doc.doc_info.hwpx_head_tail {
        let (_, location) = locate(tail)?;
        match location {
            Location::Tag(range) => {
                let patched = link.patch_tag(&tail[range.clone()]);
                tail.replace_range(range, &patched);
            }
            Location::InsideOption { at, prefix, empty } => {
                let element = link.patch_tag(&format!("<{prefix}linkinfo/>"));
                if empty {
                    tail.replace_range(at..at + 2, &format!(">{element}</{prefix}docOption>"));
                } else {
                    tail.insert_str(at, &element);
                }
            }
            Location::MissingOption(at) => {
                let element = link.patch_tag("<hh:linkinfo/>");
                tail.insert_str(at, &format!("<hh:docOption>{element}</hh:docOption>"))
            }
        }
        doc.doc_info.raw_stream_dirty = true;
    } else if let Some((_, bytes)) = doc.extra_streams.iter_mut().find(|(p, _)| is_stream(p)) {
        link.write_stream(bytes)?;
    } else {
        let mut bytes = Vec::new();
        link.write_stream(&mut bytes)?;
        doc.extra_streams.push((STREAM.into(), bytes));
    }
    Ok(())
}

pub(crate) fn converted_stream(doc: &Document) -> Result<Option<(String, Vec<u8>)>, String> {
    if doc.extra_streams.iter().any(|(p, _)| is_stream(p))
        || (doc.doc_info.hwpx_head_tail.is_none()
            && doc.hwpx_aux_entry("Contents/content.hpf").is_none())
    {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    read(doc)?.write_stream(&mut bytes)?;
    Ok(Some((STREAM.into(), bytes)))
}
