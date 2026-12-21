//! 한컴 파일 > 문서 정보 창이 읽고 쓰는 값 — 문서 요약, 그림 정보, 저작권, 개체 수.
//!
//! 같은 형식으로 저장할 때는 요약 원문을 보존한다. 다른 형식의 요약이 없으면
//! 저장할 때 현재 값을 변환한다. 요약을 직접 편집할 때는 양쪽을 함께 고친다.

use quick_xml::events::Event;
use quick_xml::Reader;
use serde::{Deserialize, Serialize};

use crate::document_core::queries::field_query::shape_lists;
use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::bin_data::BinDataType;
use crate::model::control::Control;
use crate::model::document::{Document, LICENSE_CCL_BIT, LICENSE_KOGL_BIT};
use crate::model::document_compatibility::{CompatibilityTarget, DocumentCompatibility};
use crate::model::paragraph::Paragraph;
use crate::model::shape::ShapeObject;

/// 문서 요약 값. 읽을 때는 모든 칸을 채우고(날짜는 없으면 `None`), 쓸 때는 `Some` 인
/// 칸만 바꾼다. 날짜는 `YYYY-MM-DDTHH:MM:SSZ`(UTC)이고, 쓸 때 빈 문자열은 날짜를 지운다.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DocumentSummary {
    pub title: Option<String>,
    pub subject: Option<String>,
    pub author: Option<String>,
    /// 문서 요약 탭의 '날짜' — 한컴이 사람이 읽는 글로 적는 값(`2010년 2월 6일 토요일 오후 7:09:42`).
    pub date: Option<String>,
    pub keywords: Option<String>,
    /// 문서 요약 탭의 '기타'.
    pub comments: Option<String>,
    pub last_saved_by: Option<String>,
    pub created_at: Option<String>,
    pub last_saved_at: Option<String>,
}

impl DocumentSummary {
    fn merge(&mut self, patch: DocumentSummary) {
        macro_rules! take {
            ($($f:ident),*) => {$(if patch.$f.is_some() { self.$f = patch.$f; })*};
        }
        take!(
            title,
            subject,
            author,
            date,
            keywords,
            comments,
            last_saved_by,
            created_at,
            last_saved_at
        );
    }
}

// HWP5 `HWPPIDSI_*` 속성 번호.
const PID_CODEPAGE: u32 = 1;
const PID_TITLE: u32 = 0x02;
const PID_SUBJECT: u32 = 0x03;
const PID_AUTHOR: u32 = 0x04;
const PID_KEYWORDS: u32 = 0x05;
const PID_COMMENTS: u32 = 0x06;
const PID_LAST_SAVED_BY: u32 = 0x08;
const PID_CREATED: u32 = 0x0C;
const PID_LAST_SAVED: u32 = 0x0D;
const PID_DATE: u32 = 0x14;
const VT_LPSTR: u32 = 0x1E;
const VT_LPWSTR: u32 = 0x1F;
const VT_FILETIME: u32 = 0x40;

/// 한컴 저장본의 속성 집합 머리(바이트 순서·버전·CLSID·집합 1개·FMTID·구역 위치 48).
/// 요약 스트림이 아예 없는 문서에 새로 만들 때 쓴다.
const SUMMARY_HEADER: [u8; 48] = [
    0xFE, 0xFF, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x60, 0xB6, 0xA2, 0x9F, 0x61, 0x10, 0xD4, 0x11,
    0xB4, 0xC6, 0x00, 0x60, 0x97, 0xC0, 0x9D, 0x8C, 0x01, 0x00, 0x00, 0x00, 0x60, 0xB6, 0xA2, 0x9F,
    0x61, 0x10, 0xD4, 0x11, 0xB4, 0xC6, 0x00, 0x60, 0x97, 0xC0, 0x9D, 0x8C, 0x30, 0x00, 0x00, 0x00,
];

const SUMMARY_PATH: &str = "/\u{5}HwpSummaryInformation";

fn is_summary_stream(path: &str) -> bool {
    path.trim_start_matches(['/', '\u{5}'])
        .eq_ignore_ascii_case("HwpSummaryInformation")
}

fn u32_at(d: &[u8], off: usize) -> Option<u32> {
    d.get(off..off.checked_add(4)?)
        .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

/// 속성 집합 하나(구역 하나)를 속성별 원문 값으로 푼 것. 모르는 속성은 바이트 그대로 둔다.
struct PropertySet {
    /// 구역 앞 바이트(머리와 FMTID 표).
    head: Vec<u8>,
    props: Vec<(u32, Vec<u8>)>,
}

impl PropertySet {
    fn parse(data: &[u8]) -> Option<Self> {
        // 집합이 하나일 때만 다룬다 — 둘째 집합의 위치까지 고쳐 쓰지 않는다.
        if data.len() < 48 || data[0..2] != [0xFE, 0xFF] || u32_at(data, 24)? != 1 {
            return None;
        }
        let at = u32_at(data, 44)? as usize;
        let size = u32_at(data, at)? as usize;
        let count = u32_at(data, at.checked_add(4)?)? as usize;
        let table_end = 8usize.checked_add(count.checked_mul(8)?)?;
        if count > 4096 || at.checked_add(size)? > data.len() || table_end > size {
            return None;
        }
        let entries: Vec<(u32, usize)> = (0..count)
            .map(|i| {
                Some((
                    u32_at(data, at + 8 + i * 8)?,
                    u32_at(data, at + 12 + i * 8)? as usize,
                ))
            })
            .collect::<Option<_>>()?;
        let mut starts: Vec<usize> = entries.iter().map(|(_, off)| *off).collect();
        starts.sort_unstable();
        let mut props = Vec::with_capacity(count);
        for (pid, off) in entries {
            // 값의 끝은 다음 값의 시작이다(마지막은 구역 끝).
            let end = starts.iter().copied().find(|s| *s > off).unwrap_or(size);
            if off < table_end || end > size {
                return None;
            }
            props.push((pid, data[at + off..at + end].to_vec()));
        }
        Some(Self {
            head: data[..at].to_vec(),
            props,
        })
    }

    fn get(&self, pid: u32) -> Option<&[u8]> {
        self.props
            .iter()
            .find(|(p, _)| *p == pid)
            .map(|(_, v)| v.as_slice())
    }

    fn set(&mut self, pid: u32, value: Vec<u8>) {
        if let Some(index) = self.props.iter().position(|(p, _)| *p == pid) {
            // 중복된 속성에 편집 전 값이 남지 않게 한다.
            self.props[index].1 = value;
            for i in (index + 1..self.props.len()).rev() {
                if self.props[i].0 == pid {
                    self.props.remove(i);
                }
            }
        } else {
            self.props.push((pid, value));
        }
    }

    fn to_bytes(&self) -> Vec<u8> {
        let table_end = 8 + 8 * self.props.len();
        let mut table = Vec::with_capacity(table_end);
        let mut values = Vec::new();
        for (pid, value) in &self.props {
            table.extend_from_slice(&pid.to_le_bytes());
            table.extend_from_slice(&((table_end + values.len()) as u32).to_le_bytes());
            values.extend_from_slice(value);
            values.resize(values.len().next_multiple_of(4), 0);
        }
        let mut out = self.head.clone();
        out.extend_from_slice(&((table_end + values.len()) as u32).to_le_bytes());
        out.extend_from_slice(&(self.props.len() as u32).to_le_bytes());
        out.extend_from_slice(&table);
        out.extend_from_slice(&values);
        out
    }
}

fn prop_string(value: &[u8], encoding: &'static encoding_rs::Encoding) -> Option<String> {
    let cch = u32_at(value, 4)? as usize;
    match u32_at(value, 0)? {
        VT_LPWSTR => {
            let units: Vec<u16> = value
                .get(8..8usize.checked_add(cch.checked_mul(2)?)?)?
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .take_while(|u| *u != 0)
                .collect();
            Some(String::from_utf16_lossy(&units))
        }
        VT_LPSTR => {
            let bytes = value.get(8..8usize.checked_add(cch)?)?;
            // 코드 페이지 1200에서는 문자 중간에도 0 바이트가 있으므로 디코딩 후 끊는다.
            let (decoded, _) = encoding.decode_without_bom_handling(bytes);
            Some(decoded.split('\0').next().unwrap_or_default().to_owned())
        }
        _ => None,
    }
}

fn prop_filetime(value: &[u8]) -> Option<u64> {
    if u32_at(value, 0)? != VT_FILETIME {
        return None;
    }
    let raw = value.get(4..12)?;
    let ft = u64::from_le_bytes(raw.try_into().ok()?);
    (ft != 0).then_some(ft)
}

fn lpwstr(text: &str) -> Vec<u8> {
    let units: Vec<u16> = text.encode_utf16().chain([0]).collect();
    let mut out = Vec::with_capacity(8 + units.len() * 2);
    out.extend_from_slice(&VT_LPWSTR.to_le_bytes());
    out.extend_from_slice(&(units.len() as u32).to_le_bytes());
    for u in units {
        out.extend_from_slice(&u.to_le_bytes());
    }
    out
}

fn filetime(ft: u64) -> Vec<u8> {
    let mut out = VT_FILETIME.to_le_bytes().to_vec();
    out.extend_from_slice(&ft.to_le_bytes());
    out
}

const SECS_1601_TO_1970: i64 = 11_644_473_600;

/// FILETIME(1601-01-01 UTC 기준 100ns) → `YYYY-MM-DDTHH:MM:SSZ`.
fn filetime_to_iso(ft: u64) -> String {
    let secs = (ft / 10_000_000) as i64 - SECS_1601_TO_1970;
    let days = secs.div_euclid(86_400);
    let rem = secs.rem_euclid(86_400);
    // Howard Hinnant, civil_from_days.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

/// `YYYY-MM-DDTHH:MM:SSZ` → FILETIME. 꼴이 다르면 `None`.
pub(crate) fn iso_to_filetime(iso: &str) -> Option<u64> {
    let b = iso.as_bytes();
    if b.len() != 20
        || b[4] != b'-'
        || b[7] != b'-'
        || b[10] != b'T'
        || b[13] != b':'
        || b[16] != b':'
        || b[19] != b'Z'
    {
        return None;
    }
    let num = |r: std::ops::Range<usize>| {
        let digits = iso.get(r)?;
        digits
            .bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| digits.parse::<i64>().ok())
            .flatten()
    };
    let (y, m, d) = (num(0..4)?, num(5..7)?, num(8..10)?);
    let (hh, mm, ss) = (num(11..13)?, num(14..16)?, num(17..19)?);
    let days_in_month = match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        _ => return None,
    };
    if !(1..=days_in_month).contains(&d) || hh > 23 || mm > 59 || ss > 59 {
        return None;
    }
    // Howard Hinnant, days_from_civil.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    let secs = days * 86_400 + hh * 3600 + mm * 60 + ss + SECS_1601_TO_1970;
    u64::try_from(secs).ok().map(|s| s * 10_000_000)
}

fn summary_from_stream(data: &[u8]) -> Option<DocumentSummary> {
    let set = PropertySet::parse(data)?;
    // PID_CODEPAGE는 VT_I2이며 65001 같은 번호도 부호 없는 16비트로 읽는다.
    let encoding = set
        .get(PID_CODEPAGE)
        .filter(|value| u32_at(value, 0) == Some(2))
        .and_then(|value| value.get(4..6))
        .and_then(|bytes| {
            codepage::to_encoding_no_replacement(u16::from_le_bytes([bytes[0], bytes[1]]))
        })
        .unwrap_or(encoding_rs::UTF_8);
    let text = |pid| {
        Some(
            set.get(pid)
                .and_then(|v| prop_string(v, encoding))
                .unwrap_or_default(),
        )
    };
    let time = |pid| set.get(pid).and_then(prop_filetime).map(filetime_to_iso);
    Some(DocumentSummary {
        title: text(PID_TITLE),
        subject: text(PID_SUBJECT),
        author: text(PID_AUTHOR),
        date: text(PID_DATE),
        keywords: text(PID_KEYWORDS),
        comments: text(PID_COMMENTS),
        last_saved_by: text(PID_LAST_SAVED_BY),
        created_at: time(PID_CREATED),
        last_saved_at: time(PID_LAST_SAVED),
    })
}

fn write_summary_stream(original: Option<PropertySet>, summary: &DocumentSummary) -> Vec<u8> {
    let mut set = original.unwrap_or_else(|| PropertySet {
        head: SUMMARY_HEADER.to_vec(),
        props: Vec::new(),
    });
    for (pid, value) in [
        (PID_TITLE, &summary.title),
        (PID_SUBJECT, &summary.subject),
        (PID_AUTHOR, &summary.author),
        (PID_KEYWORDS, &summary.keywords),
        (PID_COMMENTS, &summary.comments),
        (PID_LAST_SAVED_BY, &summary.last_saved_by),
        (PID_DATE, &summary.date),
    ] {
        if let Some(value) = value {
            set.set(pid, lpwstr(value));
        }
    }
    for (pid, value) in [
        (PID_CREATED, &summary.created_at),
        (PID_LAST_SAVED, &summary.last_saved_at),
    ] {
        match value.as_deref() {
            Some("") => set.set(pid, filetime(0)),
            Some(iso) => {
                if let Some(ft) = iso_to_filetime(iso) {
                    set.set(pid, filetime(ft));
                }
            }
            None => {}
        }
    }
    set.to_bytes()
}

/// 한컴 12.30이 CCL 표시에 적는 언어(문서 정보 > 저작권의 재판 관할 '국제').
const CCL_LANG: u32 = 6;
/// HWP FileHeader의 공공누리(KOGL) 라이선스 지원 국가(한글문서파일형식 5.0 FileHeader): 6 한국, 15 미국.
const KOGL_LANG_KOR: u32 = 6;
const KOGL_LANG_US: u32 = 15;

/// HWPX 머리 꼬리(`compatibleDocument`·`docOption`·`trackchageConfig`)의 `hh:licensemark`를
/// `kind`(CCL·KOGL) 표시로 바꾼다. 없으면 한컴 저장본처럼 `hh:docOption` 끝(`hh:linkinfo` 뒤)에 넣는다.
fn splice_license_mark(tail: &str, kind: &str, flag: u32, lang: u32) -> String {
    let mark = format!(r#"<hh:licensemark type="{kind}" flag="{flag}" lang="{lang}"/>"#);
    if let Some(start) = tail.find("<hh:licensemark") {
        let rest = &tail[start..];
        let len = match (rest.find("/>"), rest.find('>')) {
            (Some(empty), Some(open)) if empty + 1 == open => empty + 2,
            _ => rest
                .find("</hh:licensemark>")
                .map_or(rest.len(), |end| end + "</hh:licensemark>".len()),
        };
        return format!("{}{mark}{}", &tail[..start], &rest[len..]);
    }
    if let Some(end) = tail.find("</hh:docOption>") {
        return format!("{}{mark}{}", &tail[..end], &tail[end..]);
    }
    let option = format!("<hh:docOption>{mark}</hh:docOption>");
    if let Some(at) = tail.find("<hh:docOption/>") {
        return format!(
            "{}{option}{}",
            &tail[..at],
            &tail[at + "<hh:docOption/>".len()..]
        );
    }
    match tail.find("<hh:trackchageConfig") {
        Some(at) => format!("{}{option}{}", &tail[..at], &tail[at..]),
        None => format!("{tail}{option}"),
    }
}

fn attr_value(e: &quick_xml::events::BytesStart<'_>, key: &str) -> Option<String> {
    let attr = e.attributes().flatten().find(|a| a.key.as_ref() == key)?;
    let raw = attr.value.as_ref().to_string();
    Some(
        quick_xml::escape::unescape(&raw)
            .map(|v| v.into_owned())
            .unwrap_or(raw),
    )
}

use crate::parser::hwpx::content::metadata_range;

/// OPF metadata reads only direct child fields. An extension can contain names
/// that also occur at the package level.
fn metadata_entries(block: &str) -> Vec<(String, String)> {
    let mut reader = Reader::from_str(block);
    let mut out = Vec::new();
    loop {
        let Ok(event) = reader.read_event() else {
            break;
        };
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(e) if e.name().as_ref() == "opf:metadata" => continue,
            Event::Start(e) | Event::Empty(e) => {
                let name = match e.name().as_ref() {
                    "opf:title" => Some(String::from("title")),
                    "opf:language" => Some(String::from("language")),
                    "opf:meta" => attr_value(&e, "name"),
                    _ => None,
                };
                let mut value = String::new();
                if !empty {
                    loop {
                        match reader.read_event() {
                            Ok(Event::Text(t)) => value.push_str(t.as_ref()),
                            Ok(Event::CData(t)) => value.push_str(t.as_ref()),
                            Ok(Event::GeneralRef(r)) => value.push_str(
                                &crate::parser::hwpx::section::decode_xml_general_ref(&r),
                            ),
                            Ok(Event::Start(child)) => {
                                if reader.read_to_end(child.name()).is_err() {
                                    return out;
                                }
                            }
                            Ok(Event::End(_)) => break,
                            Err(_) | Ok(Event::Eof) => return out,
                            _ => {}
                        }
                    }
                }
                if let Some(name) = name {
                    out.push((name, value));
                }
            }
            Event::End(_) | Event::Eof => break,
            _ => {}
        }
    }
    out
}

fn summary_from_metadata(block: &str) -> DocumentSummary {
    let entries = metadata_entries(block);
    let get = |name: &str| {
        entries
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
    };
    let text = |name: &str| Some(get(name).unwrap_or_default());
    // 한컴은 초 소수부와 시간대 오프셋도 쓴다. 문서 정보의 UTC 초 단위로 맞춘다.
    let time = |name: &str| {
        let date = chrono::DateTime::parse_from_rfc3339(&get(name)?).ok()?;
        let utc = date
            .to_utc()
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true);
        iso_to_filetime(&utc).map(|_| utc)
    };
    DocumentSummary {
        title: text("title"),
        subject: text("subject"),
        author: text("creator"),
        date: text("date"),
        keywords: text("keyword"),
        comments: text("description"),
        last_saved_by: text("lastsaveby"),
        created_at: time("CreatedDate"),
        last_saved_at: time("ModifiedDate"),
    }
}

/// 새 블록에서는 한컴이 쓰는 순서를 따르고, 기존 블록에서는 수정한 직계 자식만 교체한다.
fn write_metadata(original: Option<&str>, summary: &DocumentSummary) -> String {
    let fields = [
        ("title", summary.title.as_deref()),
        ("creator", summary.author.as_deref()),
        ("subject", summary.subject.as_deref()),
        ("description", summary.comments.as_deref()),
        ("lastsaveby", summary.last_saved_by.as_deref()),
        ("CreatedDate", summary.created_at.as_deref()),
        ("ModifiedDate", summary.last_saved_at.as_deref()),
        ("date", summary.date.as_deref()),
        ("keyword", summary.keywords.as_deref()),
    ];
    fn element(name: &str, value: &str) -> String {
        let escaped = crate::serializer::hwpx::utils::xml_escape(value);
        match (name, value.is_empty()) {
            ("title", true) => "<opf:title/>".into(),
            ("title", false) => {
                let space = if value.trim() == value {
                    ""
                } else {
                    r#" xml:space="preserve""#
                };
                format!("<opf:title{space}>{escaped}</opf:title>")
            }
            (_, true) => format!(r#"<opf:meta name="{name}" content="text"/>"#),
            (_, false) => format!(r#"<opf:meta name="{name}" content="text">{escaped}</opf:meta>"#),
        }
    }
    let Some(block) = original else {
        let mut out = String::from("<opf:metadata>");
        for (name, value) in fields {
            out.push_str(&element(name, value.unwrap_or_default()));
            if name == "title" {
                out.push_str("<opf:language>ko</opf:language>");
            }
        }
        out.push_str("</opf:metadata>");
        return out;
    };

    let mut reader = Reader::from_str(block);
    let mut pending = fields;
    let mut copied = 0;
    let mut out = String::new();
    loop {
        let start = reader.buffer_position() as usize;
        let Ok(event) = reader.read_event() else {
            return block.to_owned();
        };
        let empty = matches!(event, Event::Empty(_));
        match event {
            Event::Start(e) if start == 0 && e.name().as_ref() == "opf:metadata" => continue,
            Event::Empty(e) if start == 0 && e.name().as_ref() == "opf:metadata" => {
                // 보존할 자식이 없는 블록도 루트 속성과 선언은 유지한다.
                out.push_str(block[..reader.buffer_position() as usize].trim_end_matches("/>"));
                out.push('>');
                copied = reader.buffer_position() as usize;
                break;
            }
            Event::Start(e) | Event::Empty(e) => {
                let key = match e.name().as_ref() {
                    "opf:title" => Some(String::from("title")),
                    "opf:meta" => attr_value(&e, "name"),
                    _ => None,
                };
                if !empty && reader.read_to_end(e.name()).is_err() {
                    return block.to_owned();
                }
                if let Some(index) = fields
                    .iter()
                    .position(|(name, value)| value.is_some() && Some(*name) == key.as_deref())
                {
                    // 수정한 항목은 첫 자리에 한 번만 쓰고 중복된 옛 값은 모두 걷어 낸다.
                    out.push_str(&block[copied..start]);
                    let (name, field) = &mut pending[index];
                    if let Some(value) = field.take() {
                        out.push_str(&element(name, value));
                    }
                    copied = reader.buffer_position() as usize;
                }
            }
            Event::End(e) if e.name().as_ref() == "opf:metadata" => {
                out.push_str(&block[copied..start]);
                copied = reader.buffer_position() as usize;
                break;
            }
            Event::Eof => return block.to_owned(),
            _ => {}
        }
    }
    for (name, value) in pending {
        if let Some(value) = value {
            out.push_str(&element(name, value));
        }
    }
    out.push_str("</opf:metadata>");
    out.push_str(&block[copied..]);
    out
}

fn metadata_summary(doc: &Document) -> Option<DocumentSummary> {
    let hpf = std::str::from_utf8(doc.hwpx_aux_entry(CONTENT_HPF)?).ok()?;
    let (s, e) = metadata_range(hpf)?;
    Some(summary_from_metadata(&hpf[s..e]))
}

fn stream_summary(streams: &[(String, Vec<u8>)]) -> Option<DocumentSummary> {
    streams
        .iter()
        .find(|(path, _)| is_summary_stream(path))
        .and_then(|(_, data)| summary_from_stream(data))
}

/// 새 문서는 내장 서식의 작성자·저장 이력·날짜를 물려받지 않는다.
/// 사용자가 직접 연 문서의 요약은 그대로 둔다.
pub(crate) fn clear_template_summary(doc: &mut Document) {
    for (path, bytes) in &mut doc.extra_streams {
        if is_summary_stream(path) {
            *bytes = write_summary_stream(None, &summary_from_metadata(""));
        }
    }
}

/// HWP 원본 스트림은 알 수 없는 속성까지 그대로 둔다. HWPX에서 넘어올 때만
/// 현재 요약을 옮긴다. 작성자가 없는 문서에도 한컴이 읽는 빈 요약을 넣는다.
pub(crate) fn missing_summary_stream(doc: &Document) -> Option<(String, Vec<u8>)> {
    if doc
        .extra_streams
        .iter()
        .any(|(path, _)| is_summary_stream(path))
    {
        return None;
    }
    doc.hwpx_aux_entry(CONTENT_HPF)?;
    let summary = metadata_summary(doc).unwrap_or_else(|| summary_from_metadata(""));
    Some((SUMMARY_PATH.into(), write_summary_stream(None, &summary)))
}

pub(crate) fn metadata_from_streams(streams: &[(String, Vec<u8>)]) -> String {
    write_metadata(None, &stream_summary(streams).unwrap_or_default())
}

const CONTENT_HPF: &str = "Contents/content.hpf";

/// 그림 정보 탭의 한 줄 — 문서에 든 그림 파일(BinData) 하나.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BinDataInfo {
    /// BinData 순번(1부터). 그림 개체의 `binDataId` 와 같다.
    pub id: usize,
    /// `embed`(삽입) 또는 `link`(연결).
    pub kind: &'static str,
    /// 연결 그림의 경로. 삽입 그림은 빈 문자열이다.
    pub path: String,
    pub extension: String,
    /// 그 그림을 처음 그리는 쪽(1부터). 어느 쪽에도 그리지 않으면 `None`.
    pub first_page: Option<u32>,
}

/// 문서 통계의 개체 수 — 본문·표 셀·글상자·머리말·꼬리말·바탕쪽에 든 것.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ObjectCount {
    pub tables: u32,
    pub pictures: u32,
    pub text_boxes: u32,
}

fn count_objects(paragraphs: &[Paragraph], n: &mut ObjectCount) {
    for para in paragraphs {
        for ctrl in &para.controls {
            match ctrl {
                Control::Table(table) => {
                    n.tables += 1;
                    for cell in &table.cells {
                        count_objects(&cell.paragraphs, n);
                    }
                }
                Control::Picture(_) => n.pictures += 1,
                Control::Equation(eq) => {
                    if let Some(caption) = &eq.caption {
                        count_objects(&caption.paragraphs, n);
                    }
                }
                Control::Shape(shape) => {
                    if matches!(shape.as_ref(), ShapeObject::Picture(_)) {
                        n.pictures += 1;
                    } else if shape.drawing().and_then(|d| d.text_box.as_ref()).is_some() {
                        n.text_boxes += 1;
                    }
                    for (_, list) in shape_lists(shape) {
                        count_objects(list, n);
                    }
                }
                Control::Header(_) | Control::Footer(_) => {
                    if let Some(list) = ctrl.header_footer_paragraphs() {
                        count_objects(list, n);
                    }
                }
                _ => {}
            }
        }
    }
}

/// 내보낼 동안에만 저장 정보를 바꾸고 되돌릴 원문. 본문과 실행 취소 이력은 복사하지 않는다.
pub struct OriginalDocumentSummary {
    streams: Vec<Vec<u8>>,
    manifest: Option<Vec<u8>>,
}

impl DocumentCore {
    pub fn capture_document_summary(&self) -> OriginalDocumentSummary {
        OriginalDocumentSummary {
            streams: self
                .document
                .extra_streams
                .iter()
                .filter(|(path, _)| is_summary_stream(path))
                .map(|(_, bytes)| bytes.clone())
                .collect(),
            manifest: self
                .document
                .hwpx_aux_entry(CONTENT_HPF)
                .map(<[u8]>::to_vec),
        }
    }

    pub fn restore_document_summary(&mut self, original: OriginalDocumentSummary) {
        // update_document_summary는 기존 항목을 제자리에서 고치고, 없는 항목만 끝에 붙인다.
        let mut streams = original.streams.into_iter();
        self.document.extra_streams.retain_mut(|(path, value)| {
            if !is_summary_stream(path) {
                return true;
            }
            if let Some(bytes) = streams.next() {
                *value = bytes;
                true
            } else {
                false
            }
        });
        let entries = &mut self.document.hwpx_aux_entries;
        if let Some(i) = entries.iter().position(|(path, _)| path == CONTENT_HPF) {
            if let Some(bytes) = original.manifest {
                entries[i].1 = bytes;
            } else {
                entries.remove(i);
            }
        }
    }

    /// 문서 요약을 읽는다. HWPX 의 metadata 가 있으면 그것을, 없으면 HWP 요약 스트림을 읽는다.
    pub fn document_summary(&self) -> DocumentSummary {
        metadata_summary(&self.document)
            .or_else(|| stream_summary(&self.document.extra_streams))
            .unwrap_or_else(|| summary_from_metadata(""))
    }

    /// 문서 요약을 고친다. `patch` 에서 `Some` 인 칸만 바꾸고 HWP 스트림과 HWPX metadata 를 함께 쓴다.
    pub fn update_document_summary(&mut self, patch: DocumentSummary) {
        let mut summary = self.document_summary();
        summary.merge(patch.clone());
        let doc = &mut self.document;
        let mut wrote = false;
        for (path, data) in doc.extra_streams.iter_mut() {
            if is_summary_stream(path) {
                // 손대지 않은 FILETIME의 100ns와 원래 문자열 형식을 보존한다.
                *data = match PropertySet::parse(data) {
                    Some(set) => write_summary_stream(Some(set), &patch),
                    None => write_summary_stream(None, &summary),
                };
                wrote = true;
            }
        }
        if !wrote {
            doc.extra_streams.push((
                SUMMARY_PATH.to_string(),
                write_summary_stream(None, &summary),
            ));
        }
        let entry = doc
            .hwpx_aux_entries
            .iter_mut()
            .find(|(p, _)| p == CONTENT_HPF);
        match entry {
            Some((_, bytes)) => {
                let hpf = String::from_utf8_lossy(bytes).into_owned();
                let rebuilt = match metadata_range(&hpf) {
                    Some((s, e)) => {
                        let meta = write_metadata(Some(&hpf[s..e]), &patch);
                        format!("{}{}{}", &hpf[..s], meta, &hpf[e..])
                    }
                    None => match hpf
                        .find("<opf:package")
                        .and_then(|s| hpf[s..].find('>').map(|g| s + g + 1))
                    {
                        Some(at) => format!(
                            "{}{}{}",
                            &hpf[..at],
                            write_metadata(None, &summary),
                            &hpf[at..]
                        ),
                        None => write_metadata(None, &summary),
                    },
                };
                *bytes = rebuilt.into_bytes();
            }
            // HWP 로 연 문서: HWPX 로 저장할 때 직렬화기가 이 metadata 를 옮겨 싣는다.
            None => doc.hwpx_aux_entries.push((
                CONTENT_HPF.to_string(),
                write_metadata(None, &summary).into_bytes(),
            )),
        }
    }

    /// 그림 정보 탭의 그림 파일 목록. OLE 개체(Storage)는 그림이 아니어서 뺀다.
    pub fn bin_data_infos(&self) -> Vec<BinDataInfo> {
        use crate::renderer::render_tree::{RenderNode, RenderNodeType};
        let list = &self.document.doc_info.bin_data_list;
        let mut first: Vec<Option<u32>> = vec![None; list.len()];
        let mut left = list.len();
        fn visit(node: &RenderNode, page: u32, first: &mut [Option<u32>], left: &mut usize) {
            if let RenderNodeType::Image(image) = &node.node_type {
                let slot = usize::from(image.bin_data_id)
                    .checked_sub(1)
                    .and_then(|i| first.get_mut(i));
                if let Some(slot @ None) = slot {
                    *slot = Some(page);
                    *left -= 1;
                }
            }
            for child in &node.children {
                visit(child, page, first, left);
            }
        }
        for page in 0..self.page_count() {
            if left == 0 {
                break;
            }
            let _ = self.with_page_tree_cached(page, |tree| {
                visit(&tree.root, page + 1, &mut first, &mut left);
                Ok(())
            });
        }
        list.iter()
            .enumerate()
            .filter(|(_, bd)| bd.data_type != BinDataType::Storage)
            .map(|(i, bd)| {
                let link = bd.data_type == BinDataType::Link;
                BinDataInfo {
                    id: i + 1,
                    kind: if link { "link" } else { "embed" },
                    path: if link {
                        bd.abs_path
                            .clone()
                            .filter(|p| !p.is_empty())
                            .or_else(|| bd.rel_path.clone())
                            .unwrap_or_default()
                    } else {
                        String::new()
                    },
                    extension: bd.extension.clone().unwrap_or_default(),
                    first_page: first[i],
                }
            })
            .collect()
    }

    /// 저작권 탭의 값(`Document::license_mark`). 없으면 `None`.
    pub fn license_mark(&self) -> Option<(String, u32, u32)> {
        self.document.license_mark()
    }

    /// 한컴 12.30 CCL 넣기처럼 문서 정보 > 저작권에 CCL을 적는다(언어 6 국제). HWPX 원본은 머리
    /// 꼬리의 `hh:docOption`에, 그 밖은 HWP FileHeader에 적는다. 다른 형식으로 저장할 때는
    /// 직렬화기가 `Document::license_mark`를 그 형식의 자리로 옮긴다.
    pub fn set_ccl_license_mark(&mut self, flag: u32) -> Result<(), HwpError> {
        if flag & !0b111 != 0 || flag & 0b110 == 0b110 {
            return Err(HwpError::InvalidField(format!("CCL 조건이 아님: {flag}")));
        }
        self.write_license_mark(LICENSE_CCL_BIT, flag, CCL_LANG);
        Ok(())
    }

    /// 한컴 공공누리 넣기처럼 문서 정보 > 저작권에 공공누리(KOGL)를 적는다. `flag`는 CCL과 같은
    /// 조건 비트(1 상업적 이용 금지, 2 변경 금지)로 제1~4유형이고, `lang`은 HWP FileHeader의
    /// 공공누리 지원 국가(6 한국, 15 미국)다. 저장 자리는 [`Self::set_ccl_license_mark`]와 같다.
    pub fn set_kogl_license_mark(&mut self, flag: u32, lang: u32) -> Result<(), HwpError> {
        if flag & !0b11 != 0 || !matches!(lang, KOGL_LANG_KOR | KOGL_LANG_US) {
            return Err(HwpError::InvalidField(format!(
                "공공누리 조건이 아님: {flag}, {lang}"
            )));
        }
        self.write_license_mark(LICENSE_KOGL_BIT, flag, lang);
        Ok(())
    }

    /// 저작권 표시 하나를 원본 형식의 자리에 적는다. CCL·공공누리는 함께 두지 않는다.
    fn write_license_mark(&mut self, bit: u32, flag: u32, lang: u32) {
        let doc = &mut self.document;
        if let Some(tail) = doc.doc_info.hwpx_head_tail.as_mut() {
            let kind = if bit == LICENSE_KOGL_BIT {
                "KOGL"
            } else {
                "CCL"
            };
            *tail = splice_license_mark(tail, kind, flag, lang);
            return;
        }
        let mut raw = doc
            .header
            .raw_data
            .take()
            .unwrap_or_else(|| crate::serializer::header::serialize_file_header(&doc.header));
        // FileHeader는 256바이트다.
        raw.resize(raw.len().max(256), 0);
        let props = (u32_at(&raw, 36).unwrap_or(0) & !(LICENSE_KOGL_BIT | LICENSE_CCL_BIT)) | bit;
        raw[36..40].copy_from_slice(&props.to_le_bytes());
        raw[40..44].copy_from_slice(&flag.to_le_bytes());
        raw[48..52].copy_from_slice(&lang.to_le_bytes());
        doc.header.raw_data = Some(raw);
        doc.header.flags = props;
    }

    /// 사용자 금칙 문자(한컴 환경 설정 > 일반 > 금칙 처리 설정). 빈 문자열은 기본 값이다.
    /// `defaultLineStart`·`defaultLineEnd`는 사용자 정의를 고를 때 창에 채울 한컴 기본 목록이다.
    pub fn forbidden_chars_json(&self) -> String {
        use crate::model::forbidden_chars as fc;
        let lists = fc::lists(&self.document.doc_info);
        serde_json::json!({
            "lineStart": lists[fc::LINE_START],
            "lineEnd": lists[fc::LINE_END],
            "defaultLineStart": fc::HANCOM_LINE_START,
            "defaultLineEnd": fc::HANCOM_LINE_END,
        })
        .to_string()
    }

    /// 사용자 금칙 문자를 문서에 적고 줄을 다시 나눈다. 빈 문자열은 기본 값이고, 기본 목록과 같은
    /// 글자 모임도 한컴처럼 기본 값으로 저장한다. 한컴처럼 되돌리기 단계는 만들지 않는다.
    /// 바뀌었으면 `true`.
    pub fn set_forbidden_chars(&mut self, line_start: &str, line_end: &str) -> bool {
        use crate::model::forbidden_chars as fc;
        let mut lists = fc::lists(&self.document.doc_info);
        let next_start = fc::normalize(line_start, fc::HANCOM_LINE_START);
        let next_end = fc::normalize(line_end, fc::HANCOM_LINE_END);
        if lists[fc::LINE_START] == next_start && lists[fc::LINE_END] == next_end {
            return false;
        }
        lists[fc::LINE_START] = next_start;
        lists[fc::LINE_END] = next_end;
        fc::set_lists(&mut self.document.doc_info, &lists);
        self.document.doc_info.raw_stream_dirty = true;
        self.reflow_after_document_setting();
        true
    }

    /// 호환 문서 설정(한컴 파일 > 호환 문서) `{target, flags}`. `target`은 HWPX `targetProgram`
    /// 이름(`HWP201X` 한/글 문서, `HWP200X`, `MS_WORD` 오피스 호환 문서, `Hunmin`)이고 `flags`는
    /// HWP 5 표 56의 글자·문단·구역·개체·필드 수준 레이아웃 호환 비트다.
    pub fn compatible_document_json(&self) -> String {
        let compat = DocumentCompatibility::from_records(&self.document.doc_info);
        serde_json::json!({ "target": compat.target.xml_name(), "flags": compat.flags }).to_string()
    }

    /// 호환 대상을 바꾸고 문서를 다시 조판한다. 레이아웃 호환 비트는 한컴이 그 대상에 쓰는
    /// 기본 값으로 맞춘다. 이미 그 대상이면 비트를 그대로 두고 `false`.
    pub fn set_compatible_document_native(&mut self, target: &str) -> Result<bool, HwpError> {
        let target = CompatibilityTarget::from_xml(target)
            .ok_or_else(|| HwpError::InvalidField(format!("호환 대상이 아님: {target}")))?;
        if DocumentCompatibility::from_records(&self.document.doc_info).target == target {
            return Ok(false);
        }
        target.preset().write(&mut self.document.doc_info);
        self.document.doc_info.raw_stream_dirty = true;
        self.reflow_after_document_setting();
        Ok(true)
    }

    /// 줄 나눔·줄 높이를 정하는 문서 설정이 바뀐 뒤 문서 전체를 다시 조판한다.
    fn reflow_after_document_setting(&mut self) {
        self.rebuild_resolved_styles();
        // 안쪽부터 글상자마다, 중첩 표마다 첫 문단에서 한 번씩 영역 전체를 다시 짠다.
        // 본문 표는 아래에서 칸마다 폭을 다시 구하지 않고 표 단위로 처리한다.
        let areas = self.nested_paragraph_paths(&|control, path, _| {
            let Some(&(_, cell, 0)) = path.last() else {
                return false;
            };
            match control {
                Control::Shape(_) => true,
                // 문단 레코드가 하나도 없는 첫 칸은 순회에서 빠질 수 있다.
                Control::Table(table) => {
                    path.len() > 1
                        && table.cells.iter().position(|c| !c.paragraphs.is_empty()) == Some(cell)
                }
                _ => false,
            }
        });
        for (sec, pi, path) in areas.into_iter().rev() {
            self.reflow_nested_area(sec, pi, &path);
            self.mark_cell_control_dirty(sec, pi, path[0].0);
        }
        // 표·그림·수식의 캡션 글은 캡션 폭으로 문단마다 다시 짠다.
        let captions = self.nested_paragraph_paths(&|control, path, _| {
            let Some(&(_, cell, _)) = path.last() else {
                return false;
            };
            match control {
                Control::Table(_) => cell == 65534,
                Control::Picture(_) | Control::Equation(_) => true,
                _ => false,
            }
        });
        for (sec, pi, path) in captions {
            let para = path[path.len() - 1].2;
            self.reflow_cell_paragraph_by_path(sec, pi, &path, para);
            self.recalculate_cell_paragraph_vpos_by_path(sec, pi, &path, para, None);
            self.mark_cell_control_dirty(sec, pi, path[0].0);
        }
        for sec in 0..self.document.sections.len() {
            self.reflow_body_paragraphs_in_section(sec);
            let tables: Vec<(usize, usize, Vec<(usize, usize)>)> = self.document.sections[sec]
                .paragraphs
                .iter()
                .enumerate()
                .flat_map(|(pi, para)| {
                    para.controls
                        .iter()
                        .enumerate()
                        .filter_map(move |(ci, ctrl)| match ctrl {
                            Control::Table(table) => Some((
                                pi,
                                ci,
                                table
                                    .cells
                                    .iter()
                                    .enumerate()
                                    .map(|(i, cell)| (i, cell.paragraphs.len()))
                                    .collect(),
                            )),
                            _ => None,
                        })
                })
                .collect();
            for (pi, ci, cells) in tables {
                self.reflow_table_cell_paragraphs(sec, pi, ci, &cells);
                // 줄 수나 줄 높이가 달라진 칸에 맞춰 표 높이를 다시 잰다.
                self.mark_cell_control_dirty(sec, pi, ci);
            }
            self.reflow_body_footnotes(sec);
            // 미주 글은 각주와 같은 문단 재조판을 쓴다.
            let endnotes: Vec<(usize, usize, usize)> = self.document.sections[sec]
                .paragraphs
                .iter()
                .enumerate()
                .flat_map(|(pi, para)| {
                    para.controls
                        .iter()
                        .enumerate()
                        .filter_map(move |(ci, ctrl)| match ctrl {
                            Control::Endnote(note) => Some((pi, ci, note.paragraphs.len())),
                            _ => None,
                        })
                })
                .collect();
            for (pi, ci, count) in endnotes {
                for note_para in 0..count {
                    self.reflow_footnote_paragraph(sec, pi, ci, note_para);
                }
            }
        }
        self.recompose_all_with_horizontal_shaping();
        self.mark_all_sections_dirty();
        self.paginate_if_needed();
    }

    /// 문서 통계의 표·그림·글상자 수 — 본문과 그 속(표 셀·글상자·캡션), 머리말·꼬리말, 바탕쪽.
    pub fn object_count(&self) -> ObjectCount {
        let mut n = ObjectCount::default();
        for section in &self.document.sections {
            count_objects(&section.paragraphs, &mut n);
            for master in &section.section_def.master_pages {
                count_objects(&master.paragraphs, &mut n);
            }
        }
        n
    }

    pub fn document_summary_json(&self) -> String {
        serde_json::to_string(&self.document_summary()).unwrap_or_else(|_| "{}".to_string())
    }

    pub fn set_document_summary_json(&mut self, json: &str) -> Result<String, HwpError> {
        let patch: DocumentSummary =
            serde_json::from_str(json).map_err(|e| HwpError::InvalidField(e.to_string()))?;
        for date in [&patch.created_at, &patch.last_saved_at]
            .into_iter()
            .flatten()
        {
            if !date.is_empty() && iso_to_filetime(date).is_none() {
                return Err(HwpError::InvalidField(format!("날짜 꼴이 아님: {date}")));
            }
        }
        self.update_document_summary(patch);
        Ok("{\"ok\":true}".to_string())
    }

    pub fn bin_data_infos_json(&self) -> String {
        serde_json::to_string(&self.bin_data_infos()).unwrap_or_else(|_| "[]".to_string())
    }

    pub fn license_mark_json(&self) -> String {
        match self.license_mark() {
            Some((kind, flag, lang)) => {
                serde_json::json!({ "type": kind, "flag": flag, "lang": lang }).to_string()
            }
            None => "null".to_string(),
        }
    }

    pub fn object_count_json(&self) -> String {
        serde_json::to_string(&self.object_count()).unwrap_or_else(|_| "{}".to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn filetime_iso_round_trip() {
        // 한컴 저장본 master-page-picture: 작성 2004-09-15 12:15:12 UTC.
        let ft = 127_397_241_120_310_000u64;
        assert_eq!(filetime_to_iso(ft), "2004-09-15T12:15:12Z");
        assert_eq!(
            iso_to_filetime("2004-09-15T12:15:12Z"),
            Some(ft / 10_000_000 * 10_000_000)
        );
        // 없는 날짜는 다음 달로 넘기지 않고 거부한다(devel의 날짜 검증).
        assert_eq!(iso_to_filetime("2026-02-29T00:00:00Z"), None);
        assert_eq!(iso_to_filetime("2004-09-15 12:15:12"), None);
    }

    #[test]
    fn blank_document_does_not_inherit_template_identity() {
        use crate::parser::parse_document;
        use crate::serializer::{serialize_hwp, serialize_hwpx};

        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        let empty = summary_from_metadata("");
        assert_eq!(core.document_summary(), empty);
        let hwp = parse_document(&serialize_hwp(&core.document).unwrap()).unwrap();
        assert_eq!(stream_summary(&hwp.extra_streams), Some(empty.clone()));
        let hwpx = parse_document(&serialize_hwpx(&core.document).unwrap()).unwrap();
        assert_eq!(metadata_summary(&hwpx), Some(empty));
    }

    #[test]
    fn summary_uses_ole_codepage_when_converting_to_hwpx() {
        for (page, raw, expected) in [
            (949u16, &[0xb0, 0xa1, 0][..], "가"),
            (1252, &[0xe9, 0], "é"),
            (1200, &[65, 0, 66, 0, 0, 0], "AB"),
            (65001, "한글\0".as_bytes(), "한글"),
        ] {
            let mut narrow = VT_LPSTR.to_le_bytes().to_vec();
            narrow.extend((raw.len() as u32).to_le_bytes());
            narrow.extend(raw);
            let mut codepage = 2u32.to_le_bytes().to_vec();
            codepage.extend(page.to_le_bytes());
            let stream = PropertySet {
                head: SUMMARY_HEADER.to_vec(),
                props: vec![(PID_AUTHOR, narrow), (PID_CODEPAGE, codepage)],
            }
            .to_bytes();
            let xml = metadata_from_streams(&[(SUMMARY_PATH.into(), stream)]);
            assert_eq!(
                summary_from_metadata(&xml).author.as_deref(),
                Some(expected)
            );
        }
    }

    #[test]
    fn summary_clears_duplicate_identities_and_keeps_unedited_extensions() {
        let xml = r#"<opf:metadata><opf:meta name="creator">old1</opf:meta><opf:meta name="lastsaveby">old2</opf:meta><opf:meta name="extension"><opf:meta name="creator">nested</opf:meta></opf:meta><opf:meta name="creator"><![CDATA[old3]]></opf:meta><opf:meta name="lastsaveby">old4</opf:meta></opf:metadata>"#;
        let mut core = DocumentCore::new_empty();
        core.document
            .hwpx_aux_entries
            .push((CONTENT_HPF.into(), xml.as_bytes().to_vec()));
        let stream = PropertySet {
            head: SUMMARY_HEADER.to_vec(),
            props: vec![
                (PID_AUTHOR, lpwstr("old1")),
                (PID_LAST_SAVED_BY, lpwstr("old2")),
                (PID_AUTHOR, lpwstr("old3")),
                (PID_LAST_SAVED_BY, lpwstr("old4")),
            ],
        }
        .to_bytes();
        core.document
            .extra_streams
            .push((SUMMARY_PATH.into(), stream));
        core.set_document_summary_json(r#"{"author":"","lastSavedBy":"new"}"#)
            .unwrap();
        let xml = std::str::from_utf8(core.document.hwpx_aux_entry(CONTENT_HPF).unwrap()).unwrap();
        assert!(!xml.contains("old"));
        assert!(xml.contains(
            r#"<opf:meta name="extension"><opf:meta name="creator">nested</opf:meta></opf:meta>"#
        ));
        assert_eq!(
            metadata_entries(xml)
                .iter()
                .filter(|(k, _)| k == "creator")
                .count(),
            1
        );
        assert_eq!(
            metadata_entries(xml)
                .iter()
                .filter(|(k, _)| k == "lastsaveby")
                .count(),
            1
        );
        let set = PropertySet::parse(&core.document.extra_streams[0].1).unwrap();
        assert_eq!(set.props.len(), 2);
        let summary = stream_summary(&core.document.extra_streams).unwrap();
        assert_eq!(summary.author.as_deref(), Some(""));
        assert_eq!(summary.last_saved_by.as_deref(), Some("new"));
        assert_eq!(summary, core.document_summary());
    }

    #[test]
    fn summary_stream_keeps_unknown_properties_and_grows_strings() {
        let summary = DocumentSummary {
            title: Some("제목".into()),
            author: Some("가".into()),
            created_at: Some("2010-02-06T10:09:42Z".into()),
            ..Default::default()
        };
        let mut base = PropertySet {
            head: SUMMARY_HEADER.to_vec(),
            props: vec![(0x0E, vec![3, 0, 0, 0, 7, 0, 0, 0])],
        };
        base.set(PID_AUTHOR, lpwstr("아주 긴 원래 지은이"));
        let bytes = write_summary_stream(Some(base), &summary);
        let set = PropertySet::parse(&bytes).unwrap();
        assert_eq!(set.get(0x0E), Some(&[3, 0, 0, 0, 7, 0, 0, 0][..]));
        let read = summary_from_stream(&bytes).unwrap();
        assert_eq!(read.title.as_deref(), Some("제목"));
        assert_eq!(read.author.as_deref(), Some("가"));
        assert_eq!(read.subject.as_deref(), Some(""));
        assert_eq!(read.created_at.as_deref(), Some("2010-02-06T10:09:42Z"));
        assert_eq!(read.last_saved_at, None);
    }

    #[test]
    fn summary_converts_both_ways_without_editing_document_info() {
        use crate::parser::parse_document;
        use crate::serializer::{serialize_hwp, serialize_hwpx};

        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/samples/hwpx/form-01.hwpx"
        ))
        .unwrap();
        let mut doc = parse_document(&bytes).unwrap();
        let hpf = &mut doc
            .hwpx_aux_entries
            .iter_mut()
            .find(|(path, _)| path == CONTENT_HPF)
            .unwrap()
            .1;
        let original = std::str::from_utf8(hpf).unwrap();
        let (s, e) = metadata_range(original).unwrap();
        let meta = r#"<opf:metadata xml:lang="ko"><opf:title>제목 &amp; 부제</opf:title><opf:meta name="creator">작성자</opf:meta><opf:meta name="lastsaveby">수정자</opf:meta><opf:meta name="CreatedDate">2025-03-01T12:00:00.031+09:00</opf:meta><opf:meta name="ModifiedDate">2026-01-01T00:00:00Z</opf:meta><opf:meta name="keyword">키워드</opf:meta><opf:meta name="subject">주제</opf:meta><opf:meta name="description">첫 줄
둘째 줄</opf:meta><opf:meta name="date">날짜</opf:meta><opf:meta name="extension">추가</opf:meta></opf:metadata>"#;
        *hpf = format!("{}{}{}", &original[..s], meta, &original[e..]).into_bytes();
        let expected = summary_from_metadata(meta);
        assert_eq!(expected.created_at.as_deref(), Some("2025-03-01T03:00:00Z"));

        // 양식 자체의 예제 정보 대신 저장 직전 요약만 사용해야 한다.
        let hwpx = parse_document(&serialize_hwpx(&doc).unwrap()).unwrap();
        assert!(
            std::str::from_utf8(hwpx.hwpx_aux_entry(CONTENT_HPF).unwrap())
                .unwrap()
                .contains(meta)
        );
        let hwp = parse_document(&serialize_hwp(&hwpx).unwrap()).unwrap();
        let summaries: Vec<_> = hwp
            .extra_streams
            .iter()
            .filter(|(p, _)| is_summary_stream(p))
            .collect();
        assert_eq!(summaries.len(), 1);
        assert_eq!(summaries[0].0, SUMMARY_PATH);
        assert_eq!(summaries[0].1, write_summary_stream(None, &expected));
        let converted = parse_document(&serialize_hwpx(&hwp).unwrap()).unwrap();
        assert_eq!(metadata_summary(&converted), Some(expected));

        // 원본에서 요약을 지운 경우에도 이전 작성자나 예제의 다른 속성을 넣지 않는다.
        let hpf = &mut doc
            .hwpx_aux_entries
            .iter_mut()
            .find(|(path, _)| path == CONTENT_HPF)
            .unwrap()
            .1;
        *hpf = std::str::from_utf8(hpf)
            .unwrap()
            .replace(meta, "<opf:metadata/>")
            .into_bytes();
        let blank = parse_document(&serialize_hwp(&doc).unwrap()).unwrap();
        let bytes = &blank
            .extra_streams
            .iter()
            .find(|(p, _)| p == SUMMARY_PATH)
            .unwrap()
            .1;
        assert_eq!(
            *bytes,
            write_summary_stream(None, &summary_from_metadata(""))
        );
        let converted = parse_document(&serialize_hwpx(&blank).unwrap()).unwrap();
        assert_eq!(
            metadata_summary(&converted),
            Some(summary_from_metadata(""))
        );
    }

    #[test]
    fn temporary_summary_restores_original_storages_and_stamp_only_patches_named_fields() {
        let mut core = DocumentCore::new_empty();
        let ft = 127_397_241_120_310_000u64;
        let stream = PropertySet {
            head: SUMMARY_HEADER.to_vec(),
            props: vec![
                (PID_CREATED, filetime(ft)),
                (PID_LAST_SAVED, filetime(ft + 1)),
            ],
        }
        .to_bytes();
        let hpf = br#"<opf:metadata><opf:meta name="ModifiedDate" content="text">2004-09-15T12:15:12.031+00:00</opf:meta></opf:metadata>"#;
        let stamp = r#"{"lastSavedBy":"Kim","lastSavedAt":"2026-12-01T08:00:00Z"}"#;
        for (has_stream, has_hpf) in [(false, false), (false, true), (true, false), (true, true)] {
            core.document.extra_streams = has_stream
                .then(|| ("/HwpSummaryInformation".into(), stream.clone()))
                .into_iter()
                .collect();
            core.document.hwpx_aux_entries = has_hpf
                .then(|| (CONTENT_HPF.into(), hpf.to_vec()))
                .into_iter()
                .collect();
            let original = core.capture_document_summary();
            let before = (
                core.document.extra_streams.clone(),
                core.document.hwpx_aux_entries.clone(),
            );
            core.set_document_summary_json(stamp).unwrap();
            assert_eq!(
                core.document_summary().last_saved_by.as_deref(),
                Some("Kim")
            );
            if has_stream {
                let set = PropertySet::parse(&core.document.extra_streams[0].1).unwrap();
                assert_eq!(set.get(PID_CREATED).and_then(prop_filetime), Some(ft));
            }
            core.restore_document_summary(original);
            assert_eq!(core.document.extra_streams, before.0);
            assert_eq!(core.document.hwpx_aux_entries, before.1);
        }
    }

    #[test]
    fn metadata_rewrites_in_hancom_order_and_keeps_unknown_meta() {
        let hancom = r#"<opf:metadata><opf:title>제목 &amp; 부제</opf:title><opf:language>ko</opf:language><opf:meta name="creator" content="text">(주)한글과컴퓨터</opf:meta><opf:meta name="subject" content="text"/><opf:meta name="description" content="text"/><opf:meta name="lastsaveby" content="text">kkom</opf:meta><opf:meta name="CreatedDate" content="text">2004-09-15T12:15:12Z</opf:meta><opf:meta name="ModifiedDate" content="text">2026-11-15T12:46:54Z</opf:meta><opf:meta name="date" content="text">2010년 2월 6일 토요일 오후 7:09:42</opf:meta><opf:meta name="keyword" content="text"/><opf:meta name="extra" content="text">x</opf:meta></opf:metadata>"#;
        let read = summary_from_metadata(hancom);
        assert_eq!(read.title.as_deref(), Some("제목 & 부제"));
        assert_eq!(read.author.as_deref(), Some("(주)한글과컴퓨터"));
        assert_eq!(read.last_saved_by.as_deref(), Some("kkom"));
        assert_eq!(read.created_at.as_deref(), Some("2004-09-15T12:15:12Z"));
        assert_eq!(
            read.date.as_deref(),
            Some("2010년 2월 6일 토요일 오후 7:09:42")
        );
        let mut summary = read.clone();
        summary.keywords = Some("가<나".into());
        let written = write_metadata(Some(hancom), &summary);
        assert!(written.starts_with(r#"<opf:metadata><opf:title>제목 &amp; 부제</opf:title><opf:language>ko</opf:language><opf:meta name="creator" content="text">(주)한글과컴퓨터</opf:meta><opf:meta name="subject" content="text"/>"#));
        assert!(written.contains(r#"<opf:meta name="keyword" content="text">가&lt;나</opf:meta><opf:meta name="extra" content="text">x</opf:meta></opf:metadata>"#));
        assert_eq!(summary_from_metadata(&written), summary);
        summary.title = Some("■ 규정 ".into());
        let written = write_metadata(Some(hancom), &summary);
        assert!(written.contains(r#"<opf:title xml:space="preserve">■ 규정 </opf:title>"#));
        assert_eq!(
            summary_from_metadata(&written).title.as_deref(),
            Some("■ 규정 ")
        );
    }
}
