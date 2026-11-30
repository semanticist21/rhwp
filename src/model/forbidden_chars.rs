//! 사용자 금칙 문자 — 한컴 환경 설정 > 일반 > 금칙 처리 설정.
//!
//! 한컴 12.30 Mac 저장본에서 쟀다. 문서마다 저장하며 HWP는 DocInfo `HWPTAG_FORBIDDEN_CHAR`,
//! HWPX는 머리 꼬리(`</hh:refList>` 뒤) `hh:forbiddenWordList`에 싣는다. 목록은 넷이고 셋째가
//! 줄 앞 금칙, 넷째가 줄 뒤 금칙이다(앞의 둘은 뜻을 모르므로 그대로 옮긴다).
//! - HWP 레코드: `u32` 글자 수 넷, 이어서 그 수만큼의 UTF-16 글자를 차례로 붙인다. 기본 값은 0 넷(16바이트).
//! - HWPX: `hh:forbiddenWord` 넷, 값은 UTF-16LE를 base64로 쓴 것. 빈 목록은 공백 한 글자(`IAA=`)이고,
//!   넷 다 비면 요소를 쓰지 않는다.
//!
//! 빈 목록은 "기본 값"이다. 한컴은 사용자 정의에서 바꾸지 않은 목록을 비워 두고, 바꾼 목록은
//! 글자 코드 차례로 늘어놓은 전체 목록으로 저장한다.

use super::document::{DocInfo, RawRecord};
use crate::parser::tags::HWPTAG_FORBIDDEN_CHAR;
use base64::Engine as _;

/// 한컴 12.30 기본 줄 앞 금칙 문자(사용자 정의를 고를 때 창에 채우는 값).
pub const HANCOM_LINE_START: &str = "!%),.:;>?]^`}~°·〉》」』】〕〗〙〛・！％），．：；＞？］＾｀｝～･ぁぃぅぇぉっゃゅょゎァィゥェォッャュョヮヵヶ、。〃々ー゛゜ゝゞヽヾ’”․‥…‰‱′″‴‵‶‷℃℉";
/// 한컴 12.30 기본 줄 뒤 금칙 문자.
pub const HANCOM_LINE_END: &str =
    "(<[\\{§‘“〈《「『【〔〖〘〚＄（＜［＼｛￠￡￥￦$¢£¤¥৲৳฿₠₡₢₣₤₥₦₧₨₩₪₫€";

pub const LINE_START: usize = 2;
pub const LINE_END: usize = 3;

/// 금칙 목록 넷. 빈 문자열은 기본 값.
pub type ForbiddenLists = [String; 4];

/// HWP 레코드 본문을 읽는다. 글자 수가 본문을 넘으면 깨진 레코드로 보고 `None`.
pub fn parse_record(data: &[u8]) -> Option<ForbiddenLists> {
    let counts: Vec<usize> = (0..4)
        .map(|i| {
            data.get(i * 4..i * 4 + 4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        })
        .collect::<Option<_>>()?;
    let units: Vec<u16> = data[16..]
        .chunks_exact(2)
        .map(|b| u16::from_le_bytes([b[0], b[1]]))
        .collect();
    let mut lists: ForbiddenLists = Default::default();
    let mut at = 0usize;
    for (list, count) in lists.iter_mut().zip(counts) {
        let end = at.checked_add(count)?;
        *list = String::from_utf16_lossy(units.get(at..end)?);
        at = end;
    }
    Some(lists)
}

pub fn record_bytes(lists: &ForbiddenLists) -> Vec<u8> {
    let units: Vec<Vec<u16>> = lists.iter().map(|s| s.encode_utf16().collect()).collect();
    let mut data = Vec::new();
    for u in &units {
        data.extend_from_slice(&(u.len() as u32).to_le_bytes());
    }
    for u in units.iter().flatten() {
        data.extend_from_slice(&u.to_le_bytes());
    }
    data
}

/// HWPX 머리 꼬리의 `hh:forbiddenWordList`를 읽는다. 없으면 `None`.
pub fn parse_word_list(tail: &str) -> Option<ForbiddenLists> {
    let start = tail.find("<hh:forbiddenWordList")?;
    let end = tail[start..].find("</hh:forbiddenWordList>")? + start;
    let mut lists: ForbiddenLists = Default::default();
    let mut rest = &tail[start..end];
    for list in lists.iter_mut() {
        let Some(open) = rest.find("<hh:forbiddenWord>") else {
            break;
        };
        rest = &rest[open + "<hh:forbiddenWord>".len()..];
        let close = rest.find("</hh:forbiddenWord>")?;
        // 한컴은 base64를 72글자마다 줄을 바꿔 쓴다.
        let encoded: String = rest[..close].split_whitespace().collect();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(encoded)
            .ok()?;
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .collect();
        let text = String::from_utf16_lossy(&units);
        // 한컴은 빈 목록을 공백 한 글자로 쓴다.
        *list = if text == " " { String::new() } else { text };
        rest = &rest[close..];
    }
    Some(lists)
}

/// 넷 다 비었으면 빈 문자열(요소를 쓰지 않는다).
pub fn word_list_xml(lists: &ForbiddenLists) -> String {
    if lists.iter().all(String::is_empty) {
        return String::new();
    }
    let mut xml = String::from("<hh:forbiddenWordList itemCnt=\"4\">");
    for list in lists {
        let text = if list.is_empty() { " " } else { list };
        let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
        let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
        let lines: Vec<&str> = encoded
            .as_bytes()
            .chunks(72)
            .map(|line| std::str::from_utf8(line).unwrap_or_default())
            .collect();
        xml.push_str("<hh:forbiddenWord>");
        xml.push_str(&lines.join("\n"));
        xml.push_str("</hh:forbiddenWord>");
    }
    xml.push_str("</hh:forbiddenWordList>");
    xml
}

/// 머리 꼬리의 금칙 목록을 바꾼다. 한컴처럼 꼬리 맨 앞(`compatibleDocument` 앞)에 둔다.
pub fn splice_word_list(tail: &str, lists: &ForbiddenLists) -> String {
    let mut rest = tail.to_string();
    if let Some(start) = rest.find("<hh:forbiddenWordList") {
        let end = rest[start..]
            .find("</hh:forbiddenWordList>")
            .map(|e| start + e + "</hh:forbiddenWordList>".len())
            .or_else(|| rest[start..].find("/>").map(|e| start + e + 2))
            .unwrap_or(rest.len());
        rest.replace_range(start..end, "");
    }
    word_list_xml(lists) + &rest
}

/// 창에 적은 금칙 문자를 한컴 저장 꼴로 맞춘다: 공백·제어 문자를 빼고, 겹친 글자를 하나로,
/// 글자 코드 차례로. 기본 목록과 같은 글자 모임이면 빈 문자열(기본 값)이다.
pub fn normalize(input: &str, default: &str) -> String {
    let mut chars: Vec<char> = input
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .collect();
    chars.sort_unstable();
    chars.dedup();
    let mut base: Vec<char> = default.chars().collect();
    base.sort_unstable();
    base.dedup();
    if chars == base {
        String::new()
    } else {
        chars.into_iter().collect()
    }
}

/// 문서의 금칙 목록. 레코드가 없거나 깨졌으면 기본 값(넷 다 빈 목록).
pub fn lists(doc_info: &DocInfo) -> ForbiddenLists {
    doc_info
        .extra_records
        .iter()
        .find(|r| r.tag_id == HWPTAG_FORBIDDEN_CHAR)
        .and_then(|r| parse_record(&r.data))
        .unwrap_or_default()
}

/// 금칙 목록을 레코드와(HWPX 출처면) 머리 꼬리에 함께 적는다.
pub fn set_lists(doc_info: &mut DocInfo, lists: &ForbiddenLists) {
    set_record(doc_info, lists);
    if let Some(tail) = doc_info.hwpx_head_tail.as_mut() {
        *tail = splice_word_list(tail, lists);
    }
    doc_info.raw_stream_dirty = true;
}

/// 레코드만 적는다. HWPX를 읽을 때 머리 꼬리의 목록을 레코드로 옮기는 데도 쓴다.
pub fn set_record(doc_info: &mut DocInfo, lists: &ForbiddenLists) {
    let data = record_bytes(lists);
    match doc_info
        .extra_records
        .iter_mut()
        .find(|r| r.tag_id == HWPTAG_FORBIDDEN_CHAR)
    {
        Some(record) => record.data = data,
        None => {
            // 한컴 저장본처럼 DOC_DATA 바로 뒤에 둔다.
            let at = doc_info
                .extra_records
                .iter()
                .position(|r| r.tag_id == crate::parser::tags::HWPTAG_DOC_DATA)
                .map_or(doc_info.extra_records.len(), |i| i + 1);
            doc_info.extra_records.insert(
                at,
                RawRecord {
                    tag_id: HWPTAG_FORBIDDEN_CHAR,
                    level: 1,
                    data,
                },
            );
        }
    }
}

/// 조판이 쓰는 한 쪽(줄 앞 또는 줄 뒤)의 사용자 목록. 한컴 기본 목록에 비해 더한 글자와 뺀 글자다.
/// 바뀌지 않은 글자는 조판기의 기존 금칙 판정을 그대로 따른다.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct ForbiddenDelta {
    pub added: Vec<char>,
    pub removed: Vec<char>,
}

impl ForbiddenDelta {
    /// 빈 목록(기본 값)이거나 기본과 같으면 `None`.
    pub fn new(list: &str, default: &str) -> Option<Self> {
        if list.is_empty() {
            return None;
        }
        let delta = Self {
            added: list.chars().filter(|c| !default.contains(*c)).collect(),
            removed: default.chars().filter(|c| !list.contains(*c)).collect(),
        };
        (delta != Self::default()).then_some(delta)
    }

    /// 사용자 목록이 정하는 판정. 바뀌지 않은 글자면 `None`.
    pub fn decide(&self, ch: char) -> Option<bool> {
        if self.added.contains(&ch) {
            Some(true)
        } else if self.removed.contains(&ch) {
            Some(false)
        } else {
            None
        }
    }
}

/// 문서의 사용자 금칙(줄 앞, 줄 뒤). 둘 다 기본이면 `None`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UserForbiddenChars {
    pub line_start: Option<ForbiddenDelta>,
    pub line_end: Option<ForbiddenDelta>,
}

impl UserForbiddenChars {
    pub fn from_doc_info(doc_info: &DocInfo) -> Option<Self> {
        let lists = lists(doc_info);
        let user = Self {
            line_start: ForbiddenDelta::new(&lists[LINE_START], HANCOM_LINE_START),
            line_end: ForbiddenDelta::new(&lists[LINE_END], HANCOM_LINE_END),
        };
        (user != Self::default()).then_some(user)
    }
}
