//! 변경 추적 기록과 검토자 — DocInfo `TRACK_CHANGE`·`TRACK_CHANGE_AUTHOR` 레코드가 정본이다.
//!
//! HWP는 레코드를 그대로 보존하고, HWPX 머리(`<hh:trackChanges>`·`<hh:trackChangeAuthors>`)는
//! 읽을 때 같은 레코드로 옮기고 쓸 때 레코드에서 다시 만든다. 레코드 배치는 한컴 2020이 같은
//! 문서를 HWP와 HWPX로 저장한 대조군(issue5169, 기록 229개·검토자 4명)에서 확인했다.
//!
//! - 기록: 종류 u32(0x10 삽입·0x11 삭제·0x12 글자 모양·0x13 문단 모양), 현지 시각 연·월·일·
//!   시·분 u16 다섯, 검토자 u16, 예약 u16, 속성 u32, (모양 변경이면 모양 번호 u32), 숨김 u32.
//!   HWPX `date`는 UTC(`Z`)라 한국 표준시(UTC+9)와 9시간 차이가 난다. 문단 모양 번호는 HWP가
//!   HWPX `parashapeID`보다 1 크다.
//! - 검토자: 이름 길이 u16, 예약 u16, 이름 UTF-16, 표시 u32, 예약 u32.

use crate::model::document::{DocInfo, RawRecord};
use crate::parser::tags::{HWPTAG_MEMO_SHAPE, HWPTAG_TRACK_CHANGE, HWPTAG_TRACK_CHANGE_AUTHOR};

/// HWPX `date`(UTC)와 HWP 기록 시각(한국 표준시)의 차이, 분.
const LOCAL_OFFSET_MINUTES: i64 = 9 * 60;

const KINDS: [(u32, &str); 4] = [
    (0x10, "Insert"),
    (0x11, "Delete"),
    (0x12, "CharShape"),
    (0x13, "ParaShape"),
];

/// HWPX `<hh:trackChange>` 속성 하나.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrackChangeAttrs {
    pub kind: String,
    /// `YYYY-MM-DDTHH:MM:SSZ`
    pub date: String,
    pub author_id: u16,
    pub hide: bool,
    /// `charshapeID`·`parashapeID` (HWPX 번호)
    pub shape_id: Option<u32>,
}

/// HWPX `<hh:trackChangeAuthor>` 속성 하나.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrackChangeAuthor {
    pub name: String,
    pub mark: bool,
}

fn word(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

fn half(data: &[u8], at: usize) -> Option<u16> {
    Some(u16::from_le_bytes(data.get(at..at + 2)?.try_into().ok()?))
}

/// 1970-01-01부터의 날 수 (그레고리력).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (m + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

fn civil_from_days(z: i64) -> (i64, i64, i64) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (
        if m <= 2 {
            yoe + era * 400 + 1
        } else {
            yoe + era * 400
        },
        m,
        d,
    )
}

/// 연·월·일·시·분을 `offset`분 옮긴다.
fn shift_minutes(t: [i64; 5], offset: i64) -> [i64; 5] {
    let total = (days_from_civil(t[0], t[1], t[2]) * 24 + t[3]) * 60 + t[4] + offset;
    let (days, rest) = (total.div_euclid(1440), total.rem_euclid(1440));
    let (y, m, d) = civil_from_days(days);
    [y, m, d, rest / 60, rest % 60]
}

fn parse_utc(date: &str) -> Option<[i64; 5]> {
    let field = |range: std::ops::Range<usize>| date.get(range)?.parse::<i64>().ok();
    Some([
        field(0..4)?,
        field(5..7)?,
        field(8..10)?,
        field(11..13)?,
        field(14..16)?,
    ])
}

/// HWPX 기록 속성을 HWP `TRACK_CHANGE` 레코드 본문으로 만든다.
pub fn change_record_from_hwpx(attrs: &TrackChangeAttrs) -> Vec<u8> {
    let kind = KINDS
        .iter()
        .find(|(_, name)| *name == attrs.kind)
        .map_or(0, |(kind, _)| *kind);
    let local = parse_utc(&attrs.date)
        .map(|utc| shift_minutes(utc, LOCAL_OFFSET_MINUTES))
        .unwrap_or_default();
    let mut data = Vec::with_capacity(30);
    data.extend(kind.to_le_bytes());
    for value in local {
        data.extend((value as u16).to_le_bytes());
    }
    data.extend(attrs.author_id.to_le_bytes());
    data.extend(0u16.to_le_bytes());
    let shape = matches!(kind, 0x12 | 0x13).then(|| {
        let id = attrs.shape_id.unwrap_or(0);
        if kind == 0x13 {
            id + 1
        } else {
            id
        }
    });
    data.extend(if shape.is_some() { 4u32 } else { 0 }.to_le_bytes());
    if let Some(shape) = shape {
        data.extend(shape.to_le_bytes());
    }
    data.extend(u32::from(attrs.hide).to_le_bytes());
    data
}

/// HWP `TRACK_CHANGE` 레코드 본문을 HWPX 기록 속성으로 읽는다.
pub fn change_attrs_from_record(data: &[u8]) -> Option<TrackChangeAttrs> {
    let kind = word(data, 0)?;
    let mut local = [0i64; 5];
    for (i, value) in local.iter_mut().enumerate() {
        *value = i64::from(half(data, 4 + 2 * i)?);
    }
    let utc = shift_minutes(local, -LOCAL_OFFSET_MINUTES);
    let shape = matches!(kind, 0x12 | 0x13);
    let shape_id = if shape {
        let id = word(data, 22)?;
        Some(if kind == 0x13 {
            id.saturating_sub(1)
        } else {
            id
        })
    } else {
        None
    };
    let hide = word(data, if shape { 26 } else { 22 })? != 0;
    Some(TrackChangeAttrs {
        kind: KINDS
            .iter()
            .find(|(k, _)| *k == kind)
            .map_or("Insert", |(_, name)| name)
            .to_string(),
        date: format!(
            "{:04}-{:02}-{:02}T{:02}:{:02}:00Z",
            utc[0], utc[1], utc[2], utc[3], utc[4]
        ),
        author_id: half(data, 14)?,
        hide,
        shape_id,
    })
}

/// HWPX 검토자를 HWP `TRACK_CHANGE_AUTHOR` 레코드 본문으로 만든다.
pub fn author_record_from_hwpx(author: &TrackChangeAuthor) -> Vec<u8> {
    let name: Vec<u16> = author.name.encode_utf16().collect();
    let mut data = Vec::with_capacity(12 + name.len() * 2);
    data.extend((name.len() as u16).to_le_bytes());
    data.extend(0u16.to_le_bytes());
    for unit in name {
        data.extend(unit.to_le_bytes());
    }
    data.extend(u32::from(author.mark).to_le_bytes());
    data.extend(0u32.to_le_bytes());
    data
}

/// HWP `TRACK_CHANGE_AUTHOR` 레코드 본문을 HWPX 검토자로 읽는다.
pub fn author_from_record(data: &[u8]) -> Option<TrackChangeAuthor> {
    let len = usize::from(half(data, 0)?);
    let units: Vec<u16> = (0..len)
        .map(|i| half(data, 4 + 2 * i))
        .collect::<Option<_>>()?;
    Some(TrackChangeAuthor {
        name: String::from_utf16_lossy(&units),
        mark: word(data, 4 + 2 * len).is_some_and(|mark| mark != 0),
    })
}

/// 문서의 변경 추적 기록 레코드 (DocInfo 순서 = 1부터 세는 기록 번호).
pub fn change_records(info: &DocInfo) -> impl Iterator<Item = &RawRecord> {
    info.extra_records
        .iter()
        .filter(|r| r.tag_id == HWPTAG_TRACK_CHANGE)
}

/// 문서의 검토자 레코드.
pub fn author_records(info: &DocInfo) -> impl Iterator<Item = &RawRecord> {
    info.extra_records
        .iter()
        .filter(|r| r.tag_id == HWPTAG_TRACK_CHANGE_AUTHOR)
}

/// 변경 추적 기록이 있는 문서인가.
pub fn has_changes(info: &DocInfo) -> bool {
    change_records(info).next().is_some()
}

/// HWPX 머리에서 읽은 검토자·기록을 한컴 HWP의 자리(메모 모양 뒤, 검토자 먼저)에 싣는다.
pub fn insert_records(info: &mut DocInfo, authors: Vec<Vec<u8>>, changes: Vec<Vec<u8>>) {
    if authors.is_empty() && changes.is_empty() {
        return;
    }
    let at = info
        .extra_records
        .iter()
        .rposition(|r| r.tag_id == HWPTAG_MEMO_SHAPE)
        .map_or(0, |i| i + 1);
    let records = authors
        .into_iter()
        .map(|data| (HWPTAG_TRACK_CHANGE_AUTHOR, data))
        .chain(changes.into_iter().map(|data| (HWPTAG_TRACK_CHANGE, data)))
        .map(|(tag_id, data)| RawRecord {
            tag_id,
            level: 1,
            data,
        });
    info.extra_records.splice(at..at, records);
}

/// 변경 추적 이력을 산출물에 다시 쓰지 못했다는 손실 한 건.
pub(crate) fn history_loss_with_storage<S: crate::storage::Storage>(
    storage: &S,
) -> Result<crate::serializer::content_loss::ContentLoss, S::Error> {
    use crate::serializer::content_loss::*;
    Ok(ContentLoss {
        code: ContentLossCode::MetadataReduced,
        subject: ContentLossSubject::TrackChanges,
        path: storage.string("변경 추적 기록의 위치와 숨은 삭제 내용")?,
        reason: ContentLossReason::NotYetSerialized,
        resource_id: None,
    })
}
