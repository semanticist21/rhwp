//! 끝이 잘렸거나 뒤에 다른 바이트가 붙은 HWPX ZIP 되살리기
//!
//! ZIP은 엔트리 목록(중앙 디렉터리)을 파일 끝에 둔다. 내려받기나 복사가 도중에 끊기면 앞쪽 내용이
//! 온전해도 목록이 없어 ZIP으로 열리지 않는다. 엔트리마다 앞에 붙은 로컬 헤더를 차례로 읽어 목록을 다시
//! 쓰고, 그 뒤는 정상 파일과 같은 경로(압축 해제 상한·CRC 검사·부분 읽기)로 연다.

use std::collections::HashSet;
use std::io::Cursor;

use flate2::{Decompress, FlushDecompress, Status};
use zip::ZipArchive;

use super::reader::{
    has_required_package_entries, same_entry_path, CONTENT_MANIFEST_PATH, DOCUMENT_HEADER_PATH,
    MAX_TOTAL_XML_BYTES, MAX_XML_SIZE,
};
use crate::parser::partial_read;

const LOCAL_HEADER: &[u8] = b"PK\x03\x04";
const CENTRAL_HEADER: &[u8] = b"PK\x01\x02";
const END_RECORD: &[u8] = b"PK\x05\x06";
const DESCRIPTOR: &[u8] = b"PK\x07\x08";

pub(crate) struct Repaired {
    pub(super) bytes: Vec<u8>,
    /// 엔트리를 하나도 잃지 않았는가.
    pub(super) complete: bool,
    pub(super) has_body: bool,
}

/// 로컬 헤더에서 읽은 엔트리.
struct Entry {
    name: Vec<u8>,
    /// 로컬 헤더의 필요 버전·플래그·압축 방식·시각(10바이트). 중앙 디렉터리도 같은 차례로 적는다.
    head: [u8; 10],
    crc: u32,
    compressed: u32,
    size: u32,
    offset: u32,
}

/// 목록을 읽을 수 없는 HWPX의 고친 사본. 정상 ZIP이거나 HWPX 헤더 엔트리가 온전하지 않으면 `None`이다.
pub(crate) fn repair(data: &[u8]) -> Option<Repaired> {
    if !data.starts_with(LOCAL_HEADER) || has_required_package_entries(data) {
        return None;
    }
    // 앞에서부터 읽히는 ZIP은 다른 형식이다. 시작 자리가 어긋난 목록은 잘린 HWPX 안에 그대로 든 다른
    // ZIP(개체)의 것이다.
    if ZipArchive::new(Cursor::new(data)).is_ok_and(|archive| archive.offset() == 0) {
        return None;
    }
    without_trailing_bytes(data).or_else(|| from_local_headers(data))
}

/// 목록이 온전하고 뒤에 바이트만 더 붙은 파일.
fn without_trailing_bytes(data: &[u8]) -> Option<Repaired> {
    let end = data.windows(4).rposition(|bytes| bytes == END_RECORD)?;
    let comment = usize::from(u16_at(data, end + 20)?);
    let package = data.get(..end + 22 + comment)?;
    let archive = ZipArchive::new(Cursor::new(package)).ok()?;
    let has = |path: &str| {
        archive
            .file_names()
            .flatten()
            .any(|name| same_entry_path(&name, path))
    };
    (has(DOCUMENT_HEADER_PATH) && has(CONTENT_MANIFEST_PATH)).then(|| Repaired {
        bytes: package.to_vec(),
        complete: true,
        has_body: true,
    })
}

fn from_local_headers(data: &[u8]) -> Option<Repaired> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut names = HashSet::new();
    // 끝이 잘렸거나 속이 깨진 구역의 앞부분. 구역 파서는 도중에 끝난 XML도 읽은 데까지 연다.
    let mut cut: Vec<(String, Vec<u8>)> = Vec::new();
    let mut lost = false;
    let mut budget = MAX_TOTAL_XML_BYTES;
    let mut at = 0;
    while let Some(head) = data
        .get(at..at + 30)
        .filter(|h| h.starts_with(LOCAL_HEADER))
    {
        let name_end = at + 30 + usize::from(u16_at(head, 26)?);
        let body = name_end + usize::from(u16_at(head, 28)?);
        let (Some(name), Some(rest)) = (data.get(at + 30..name_end), data.get(body..)) else {
            break;
        };
        let text = String::from_utf8_lossy(name).into_owned();
        let (streamed, deflated) = (head[6] & 8 != 0, u16_at(head, 8)? == 8);
        let section = section_number(&text).is_some();
        // 크기를 데이터 뒤에 적은 엔트리는 풀어 봐야 끝을 안다. 구역은 속이 온전한지도 본다.
        let inflated = if deflated && (streamed || section) {
            let input = if streamed {
                rest
            } else {
                rest.get(..u32_at(head, 18)? as usize).unwrap_or(rest)
            };
            inflate(input, &mut budget)
        } else {
            None
        };
        let measured = if streamed {
            inflated
        } else {
            Some((u32_at(head, 14)?, u32_at(head, 18)?, u32_at(head, 22)?))
        };
        let stored = measured.and_then(|(crc, compressed, size)| {
            let bytes = rest.get(..compressed as usize)?;
            let intact = !section
                || if deflated {
                    inflated == Some((crc, compressed, size))
                } else {
                    crc32fast::hash(bytes) == crc
                };
            Some((crc, compressed, size, intact))
        });
        if !stored.is_some_and(|(.., intact)| intact) && section {
            lost = true;
            let limit = stored.map_or(rest.len(), |(_, compressed, ..)| compressed as usize);
            let bytes = &rest[..limit];
            let readable = if deflated {
                partial_read::inflate_prefix(bytes, MAX_XML_SIZE)
            } else {
                Some(bytes.to_vec())
            };
            if names.insert(text.to_ascii_lowercase()) {
                cut.extend(readable.map(|xml| (text.clone(), xml)));
            }
        }
        let Some((crc, compressed, size, intact)) = stored else {
            break;
        };
        if intact && names.insert(text.to_ascii_lowercase()) {
            entries.push(Entry {
                name: name.to_vec(),
                head: head[4..14].try_into().ok()?,
                crc,
                compressed,
                size,
                offset: u32::try_from(at).ok()?,
            });
        }
        at = body + compressed as usize;
        if streamed {
            let signature = data.get(at..).is_some_and(|d| d.starts_with(DESCRIPTOR));
            at += if signature { 16 } else { 12 };
        }
    }

    let find = |path: &str| {
        entries
            .iter()
            .any(|e| same_entry_path(&String::from_utf8_lossy(&e.name), path))
    };
    if !find(DOCUMENT_HEADER_PATH) {
        return None;
    }
    let listed = find(CONTENT_MANIFEST_PATH);
    // 목록 바로 앞까지 읽었으면 잃은 엔트리가 없다.
    let complete = listed
        && !lost
        && data
            .get(at..)
            .is_some_and(|rest| rest.starts_with(CENTRAL_HEADER));
    let mut bytes = data[..at.min(data.len())].to_vec();
    if !listed {
        let names = entries
            .iter()
            .map(|e| String::from_utf8_lossy(&e.name).into_owned())
            .chain(cut.iter().map(|(name, _)| name.clone()));
        cut.push((
            CONTENT_MANIFEST_PATH.to_owned(),
            content_manifest(names).into_bytes(),
        ));
    }
    for (name, content) in cut {
        entries.push(append_stored(&mut bytes, name, &content)?);
    }
    let has_body = entries
        .iter()
        .any(|e| section_number(&String::from_utf8_lossy(&e.name)).is_some());
    append_directory(&mut bytes, &entries)?;
    Some(Repaired {
        bytes,
        complete,
        has_body,
    })
}

/// `Contents/section<번호>.xml`의 번호.
fn section_number(name: &str) -> Option<u32> {
    name.to_ascii_lowercase()
        .replace('\\', "/")
        .strip_prefix("contents/section")?
        .strip_suffix(".xml")?
        .parse()
        .ok()
}

/// raw deflate를 끝까지 풀어 (CRC-32, 압축 크기, 푼 크기)를 잰다. 끝나지 않거나 `budget`을 넘으면 `None`이다.
fn inflate(data: &[u8], budget: &mut usize) -> Option<(u32, u32, u32)> {
    let mut decoder = Decompress::new(false);
    let mut crc = crc32fast::Hasher::new();
    let mut chunk = vec![0u8; 32 * 1024];
    loop {
        let (read, written) = (decoder.total_in(), decoder.total_out());
        let input = data.get(usize::try_from(read).ok()?..)?;
        let status = decoder
            .decompress(input, &mut chunk, FlushDecompress::None)
            .ok()?;
        let count = usize::try_from(decoder.total_out() - written).ok()?;
        crc.update(&chunk[..count]);
        *budget = budget.checked_sub(count)?;
        if status == Status::StreamEnd {
            return Some((
                crc.finalize(),
                u32::try_from(decoder.total_in()).ok()?,
                u32::try_from(decoder.total_out()).ok()?,
            ));
        }
        if count == 0 && decoder.total_in() == read {
            return None;
        }
    }
}

/// 잃어버린 `content.hpf` 대신 남은 엔트리로 만든 선언. 본문은 그림을 확장자를 뺀 파일 이름으로 가리킨다.
fn content_manifest(names: impl Iterator<Item = String>) -> String {
    let mut sections = Vec::new();
    let mut items = String::new();
    for name in names {
        let path = name.replace('\\', "/");
        let (folder, file) = path.rsplit_once('/').unwrap_or(("", &path));
        let (stem, extension) = file.rsplit_once('.').unwrap_or((file, ""));
        if stem.is_empty() {
            continue; // 폴더 엔트리
        }
        let media = match (folder, extension.to_ascii_lowercase().as_str()) {
            ("Contents", "xml") => "application/xml".to_owned(),
            ("BinData", "ole") => "application/ole".to_owned(),
            ("BinData", extension) => format!("image/{extension}"),
            _ => continue,
        };
        let escape = |text: &str| quick_xml::escape::escape(text).into_owned();
        items.push_str(&format!(
            r#"<opf:item id="{}" href="{}" media-type="{}" isEmbeded="1"/>"#,
            escape(stem),
            escape(&name),
            escape(&media)
        ));
        if let Some(number) = section_number(&name) {
            sections.push((number, stem.to_owned()));
        }
    }
    sections.sort();
    let spine: String = sections
        .iter()
        .map(|(_, id)| format!(r#"<opf:itemref idref="{id}" linear="yes"/>"#))
        .collect();
    format!(
        r#"<?xml version="1.0" encoding="UTF-8" standalone="yes" ?><opf:package xmlns:opf="http://www.idpf.org/2007/opf/"><opf:metadata><opf:title/><opf:language>ko</opf:language></opf:metadata><opf:manifest>{items}</opf:manifest><opf:spine>{spine}</opf:spine></opf:package>"#
    )
}

/// 압축하지 않은 엔트리를 덧붙인다.
fn append_stored(out: &mut Vec<u8>, name: String, content: &[u8]) -> Option<Entry> {
    let size = u32::try_from(content.len()).ok()?;
    let entry = Entry {
        name: name.into_bytes(),
        // 버전 2.0, UTF-8 이름, 압축 없음, 1980-01-01
        head: [20, 0, 0, 8, 0, 0, 0, 0, 0x21, 0],
        crc: crc32fast::hash(content),
        compressed: size,
        size,
        offset: u32::try_from(out.len()).ok()?,
    };
    out.extend_from_slice(LOCAL_HEADER);
    append_common(out, &entry)?;
    out.extend_from_slice(&entry.name);
    out.extend_from_slice(content);
    Some(entry)
}

/// 로컬·중앙 헤더가 함께 쓰는 칸. 추가 영역은 두지 않는다.
fn append_common(out: &mut Vec<u8>, entry: &Entry) -> Option<()> {
    out.extend_from_slice(&entry.head);
    for value in [entry.crc, entry.compressed, entry.size] {
        out.extend_from_slice(&value.to_le_bytes());
    }
    out.extend_from_slice(&u16::try_from(entry.name.len()).ok()?.to_le_bytes());
    out.extend_from_slice(&[0; 2]);
    Some(())
}

fn append_directory(out: &mut Vec<u8>, entries: &[Entry]) -> Option<()> {
    let start = out.len();
    for entry in entries {
        out.extend_from_slice(CENTRAL_HEADER);
        out.extend_from_slice(&[20, 0]);
        append_common(out, entry)?;
        // 설명 길이·디스크 번호·내부 속성·외부 속성
        out.extend_from_slice(&[0; 10]);
        out.extend_from_slice(&entry.offset.to_le_bytes());
        out.extend_from_slice(&entry.name);
    }
    let size = u32::try_from(out.len() - start).ok()?;
    let count = u16::try_from(entries.len()).ok()?.to_le_bytes();
    out.extend_from_slice(END_RECORD);
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&count);
    out.extend_from_slice(&count);
    out.extend_from_slice(&size.to_le_bytes());
    out.extend_from_slice(&u32::try_from(start).ok()?.to_le_bytes());
    out.extend_from_slice(&[0; 2]);
    Some(())
}

fn u16_at(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}
