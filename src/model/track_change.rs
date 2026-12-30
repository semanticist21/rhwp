//! 변경 추적 기록과 검토자 — DocInfo `TRACK_CHANGE`·`TRACK_CHANGE_AUTHOR` 레코드가 정본이다.
//!
//! HWP는 레코드를 그대로 보존하고, HWPX 머리(`<hh:trackChanges>`·`<hh:trackChangeAuthors>`)는
//! 읽을 때 같은 레코드로 옮기고 쓸 때 레코드에서 다시 만든다. 레코드 배치는 한컴 2020이 같은
//! 문서를 HWP와 HWPX로 저장한 대조군(issue5169, 기록 229개·검토자 4명)에서 확인했다.
//!
//! - 기록: 종류 u32(0x10 삽입·0x11 삭제·0x12 글자 모양·0x13 문단 모양), 현지 시각 연·월·일·
//!   시·분 u16 다섯, 검토자 u16, 예약 u16, 속성 u32, (모양 변경이면 모양 번호 u32), 숨김 u32.
//!   HWPX `date`는 UTC(`Z`)라 한국 표준시(UTC+9)와 9시간 차이가 난다. 모양 번호는 해당 파일의 글자·문단 모양 표를 직접 가리킨다.
//! - 검토자: 이름 길이 u16, 예약 u16, 이름 UTF-16, 표시 u32, 예약 u32.

use serde::{Deserialize, Serialize};

use crate::model::document::{DocInfo, RawRecord};
use crate::model::paragraph::{LineSeg, Paragraph};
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
    let shape = matches!(kind, 0x12 | 0x13).then(|| attrs.shape_id.unwrap_or(u32::MAX));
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
        (word(data, 18)? == 4 && id != u32::MAX).then_some(id)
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

// ─── 본문의 변경 추적 이력 ───
//
// 저장 파일(HWP ViewText·HWPX 구역)은 숨은 삭제 내용과 숨은 문단 끝까지 담은 전체 이력이다.
// 편집 IR은 보이는 내용만 담고, 이력은 문단마다 보이는 글 축의 자리에 고정한 항목으로 둔다.
// 저장기는 보이는 문단에 이 항목을 다시 끼워 넣어 전체 이력을 만든다.

/// 삽입 영역 (HWP 영역 태그 종류 0x10, HWPX `insertBegin`)
pub const INSERT: u8 = 0x10;
/// 삭제 영역 (0x11, HWPX `deleteBegin`)
pub const DELETE: u8 = 0x11;
/// 글자 모양 변경 영역 (0x12, HWPX run `charTcId`)
pub const CHAR_SHAPE: u8 = 0x12;
/// 문단 모양 변경 영역 (0x13, HWPX 문단 `paraTcId`)
pub const PARA_SHAPE: u8 = 0x13;

/// 변경 추적 영역 태그인가 (HWP 영역 태그 상위 바이트).
pub fn is_tracking_tag(tag: u32) -> bool {
    matches!(tag >> 24, 0x10..=0x13)
}

/// 이력 항목 하나.
#[derive(Debug, Clone)]
pub enum TrackedItem {
    /// 영역 시작. 삽입·삭제의 `mark`는 HWPX `Id`다. 글자 모양에는 XML 표지 Id가 없어
    /// 같은 자리에 겹친 빈 run의 현재 모양 번호+1을 보관한다. 0이면 원본 값이 없다.
    Begin { kind: u8, change: u32, mark: u32 },
    /// 영역 끝. `paraend`는 저장 문단 끝 표지까지 덮는다.
    End {
        kind: u8,
        change: u32,
        mark: u32,
        paraend: bool,
    },
    /// 이 자리에 숨은 저장 내용 — 글자·개체와 그 안의 영역 표지를 담은 조각 문단이다.
    Hidden(Box<Paragraph>),
    /// 숨은 저장 문단 경계. 담긴 문단은 뒤 저장 문단의 머리(문단 모양·스타일·나누기·
    /// 인스턴스 번호·병합 표시(`raw_header_extra`)와 자기 `tracking`의 문단 모양 변경)다.
    Break(Box<Paragraph>),
}

/// 보이는 글 축의 자리에 고정한 이력 항목.
#[derive(Debug, Clone)]
pub struct TrackedAt {
    /// 보이는 문단 글 축의 UTF-16 위치
    pub pos: u32,
    pub item: TrackedItem,
}

/// 문단 하나의 변경 추적 이력. 같은 자리 항목은 저장 순서대로 둔다.
#[derive(Debug, Clone, Default)]
pub struct ParagraphTracking {
    pub items: Vec<TrackedAt>,
    /// HWPX가 숨은 원문을 포함한 저장 문단 축에서 계산한 줄. 보이는 문단의 조판에는 쓰지 않는다.
    pub hwpx_source_lines: Vec<LineSeg>,
    /// 서식만 바뀌어도 원본 줄 시작은 병합된 저장 문단의 경계를 구분한다.
    pub keep_hwpx_join_lines: bool,
    /// 숨은 문단 끝으로 이은 문단은 살아남은 마지막 문단 끝의 서식을 쓴다. 그때 첫 저장 문단이 원래 쓰던
    /// (문단 모양, 스타일)이다. 값이 있으면 보이는 문단의 서식은 마지막 저장 문단의 것이고, 없으면 첫 저장 문단의 것이다.
    pub first_format: Option<(u16, u8)>,
}

/// 이은 문단을 저장 문단 가운데서 나눈 앞쪽이 기억하는 서식. 두 쪽은 보이는 서식을 함께 쓰지만 나뉜 저장 문단의
/// 제 서식은 다를 수 있다. 뒤쪽을 다시 이으면 이 값으로 제 서식을 되찾는다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SplitTail {
    /// 나뉜 저장 문단의 (문단 모양, 스타일)
    pub own: (u16, u8),
    /// 나눌 때 보이던 (문단 모양, 스타일). 그 뒤 앞쪽의 서식을 바꿨으면 되찾지 않는다.
    pub shown: (u16, u8),
}

/// 숨은 문단 끝을 지닌 문단을 이을 때 바뀌는 서식. 이은 것을 되돌릴 때 양쪽에 그대로 돌려준다.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct JoinedFormat {
    visible: (u16, u8),
    first: Option<(u16, u8)>,
    split_tail: Option<SplitTail>,
    /// 이력 항목 수. 이음매에 놓인 항목은 자리만으로 어느 문단 것인지 모른다.
    items: usize,
}

/// 한 문단에 이어진 저장 문단마다의 서식. `head`는 그 저장 문단을 여는 경계 항목이고, 첫 저장 문단이면 `None`이다.
impl Paragraph {
    /// 보이는 서식의 주인인 저장 문단.
    fn format_owner(&self) -> Option<usize> {
        let tracking = self.tracking.as_deref()?;
        tracking.first_format?;
        tracking.last_break()
    }

    pub(crate) fn stored_format(&self, head: Option<usize>) -> (u16, u8) {
        let visible = (self.para_shape_id, self.style_id);
        if head == self.format_owner() {
            return visible;
        }
        let Some(tracking) = self.tracking.as_deref() else {
            return visible;
        };
        match head.map(|at| &tracking.items[at].item) {
            Some(TrackedItem::Break(head)) => (head.para_shape_id, head.style_id),
            _ => tracking.first_format.unwrap_or(visible),
        }
    }

    pub(crate) fn set_stored_format(&mut self, head: Option<usize>, format: (u16, u8)) {
        if head == self.format_owner() {
            (self.para_shape_id, self.style_id) = format;
        }
        let Some(tracking) = self.tracking.as_deref_mut() else {
            return;
        };
        match head.map(|at| &mut tracking.items[at].item) {
            Some(TrackedItem::Break(head)) => (head.para_shape_id, head.style_id) = format,
            _ if tracking.first_format.is_some() => tracking.first_format = Some(format),
            _ => {}
        }
    }

    /// 보이는 문단 모양을 그 주인인 저장 문단과 함께 바꾼다.
    pub(crate) fn set_visible_shape(&mut self, shape: u16) {
        self.set_stored_format(self.format_owner(), (shape, self.style_id));
    }

    /// 보이는 모양의 주인인 저장 문단이 `tracking` 항목에서 차지하는 자리.
    fn format_owner_items(&self) -> std::ops::Range<usize> {
        let items = self.tracking.as_ref().map_or(&[][..], |t| &t.items);
        let first = self.format_owner().map_or(0, |at| at + 1);
        let len = (items[first..].iter()).position(|t| matches!(t.item, TrackedItem::Break(_)));
        first..len.map_or(items.len(), |len| first + len)
    }

    /// 보이는 모양의 주인인 저장 문단에 이미 남은 문단 모양 변경의 번호.
    pub(crate) fn visible_shape_change(&self) -> Option<u32> {
        let items = &self.tracking.as_ref()?.items[self.format_owner_items()];
        items.iter().find_map(|t| match t.item {
            TrackedItem::Begin {
                kind: PARA_SHAPE,
                change,
                ..
            } => Some(change),
            _ => None,
        })
    }

    /// 보이는 모양의 주인인 저장 문단에 문단 모양 변경을 남긴다. 이미 기록이 있으면 처음 모양을 지키려고 그대로 둔다.
    pub(crate) fn record_visible_shape(&mut self, change: impl FnOnce() -> u32) {
        if self.visible_shape_change().is_some() {
            return;
        }
        let owner = self.format_owner();
        let end = self.stream_len();
        let std::ops::Range {
            start: first,
            end: last,
        } = self.format_owner_items();
        let items = &mut self.tracking.get_or_insert_with(Default::default).items;
        let from = owner.map_or(0, |at| items[at].pos);
        let to = items.get(last).map_or(end, |t| t.pos);
        let change = change();
        items.insert(
            last,
            TrackedAt {
                pos: to,
                item: TrackedItem::End {
                    kind: PARA_SHAPE,
                    change,
                    mark: 0,
                    paraend: true,
                },
            },
        );
        items.insert(
            first,
            TrackedAt {
                pos: from,
                item: TrackedItem::Begin {
                    kind: PARA_SHAPE,
                    change,
                    mark: 0,
                },
            },
        );
    }

    /// 방금 `at`에 둔 숨은 경계로 이은 문단이 살아남은 끝의 서식 `format`을 쓰게 한다. 저장하고 다시 연 모습과 같다.
    pub(crate) fn join_stored_format(&mut self, at: usize, format: (u16, u8)) {
        let visible = (self.para_shape_id, self.style_id);
        let Some(tracking) = self.tracking.as_deref_mut() else {
            return;
        };
        let is_break = |t: &TrackedAt| matches!(t.item, TrackedItem::Break(_));
        let had_format = tracking.first_format.is_some();
        tracking.first_format.get_or_insert(visible);
        if tracking.items[at + 1..].iter().any(is_break) {
            return;
        }
        // 지금까지 보이던 서식은 바로 앞 저장 문단의 것이다.
        if had_format {
            if let Some(TrackedItem::Break(head)) =
                (tracking.items[..at].iter_mut().rfind(|t| is_break(t))).map(|t| &mut t.item)
            {
                (head.para_shape_id, head.style_id) = visible;
            }
        }
        (self.para_shape_id, self.style_id) = format;
    }

    pub(crate) fn joined_format(&self) -> JoinedFormat {
        JoinedFormat {
            visible: (self.para_shape_id, self.style_id),
            first: self.tracking.as_deref().and_then(|t| t.first_format),
            split_tail: self.split_tail,
            items: self.tracking.as_deref().map_or(0, |t| t.items.len()),
        }
    }

    /// 이은 자리에서 나눈 이 문단과 `back`에 잇기 전의 이력과 서식을 돌려준다.
    pub(crate) fn undo_join(&mut self, back: &mut Paragraph, [front, removed]: [JoinedFormat; 2]) {
        let end = self.stream_len();
        let items = |p: &mut Paragraph| {
            (p.tracking.as_deref_mut()).map_or_else(Vec::new, |t| std::mem::take(&mut t.items))
        };
        let (mut head, mut tail) = (items(self), items(back));
        // 나누며 영역을 닫고 다시 열었으면 항목 수가 달라진다. 그때는 자리로 나눈 대로 둔다.
        if head.len() + tail.len() == front.items + removed.items {
            for item in &mut tail {
                item.pos += end;
            }
            head.append(&mut tail);
            tail = head.split_off(front.items);
            for item in &mut tail {
                item.pos = item.pos.saturating_sub(end);
            }
        }
        for (p, items) in [(&mut *self, head), (&mut *back, tail)] {
            if items.is_empty() {
                p.tracking = None;
            } else {
                p.tracking.get_or_insert_with(Default::default).items = items;
            }
        }
        self.set_joined_format(front);
        back.set_joined_format(removed);
    }

    fn set_joined_format(&mut self, format: JoinedFormat) {
        (self.para_shape_id, self.style_id) = format.visible;
        self.split_tail = format.split_tail;
        if let Some(tracking) = self.tracking.as_deref_mut() {
            tracking.first_format = format.first;
        }
    }

    /// `other`를 이으면 보이는 서식이 그 문단의 마지막 저장 문단 것으로 바뀌는가.
    pub(crate) fn join_changes_format(&self, other: &Paragraph) -> bool {
        let first = |p: &Paragraph| p.tracking.as_deref().and_then(|t| t.first_format);
        other
            .tracking
            .as_deref()
            .is_some_and(|t| t.last_break().is_some())
            && (first(self).is_some() || first(other).is_some())
    }

    /// 뒤 문단(`other`)의 이력을 `offset`에 잇는다. 뒤 문단이 숨은 경계를 지녔으면 그 마지막 저장 문단이 이은 문단의
    /// 마지막이 되어 보이는 서식을 정한다. 지금까지 보이던 이 문단의 서식은 제 저장 문단에 남긴다.
    pub(crate) fn append_tracking(&mut self, other: &Paragraph, offset: u32) {
        let visible = (self.para_shape_id, self.style_id);
        let changes = self.join_changes_format(other);
        let theirs = other.tracking.as_deref();
        let tracking = self.tracking.get_or_insert_with(Default::default);
        if let (Some(theirs), true) = (theirs, changes) {
            // 뒤 문단이 이 문단에서 나뉜 뒤쪽이면 나뉜 저장 문단의 제 서식을 되찾는다.
            let own = (self.split_tail)
                .filter(|tail| tail.shown == visible && theirs.first_format == Some(tail.own))
                .map_or(visible, |tail| tail.own);
            let front = (tracking.last_break()).filter(|_| tracking.first_format.is_some());
            match front.map(|at| &mut tracking.items[at].item) {
                Some(TrackedItem::Break(head)) => (head.para_shape_id, head.style_id) = own,
                _ => tracking.first_format = Some(own),
            }
            (self.para_shape_id, self.style_id) = other.stored_format(theirs.last_break());
            self.split_tail = other.split_tail;
        }
        tracking.append(theirs, offset);
    }

    /// 이력을 이 문단의 것으로 둔다. 숨은 경계가 없으면 첫 저장 문단의 서식을 따로 둘 까닭이 없다.
    pub(crate) fn set_tracked_items(&mut self, items: Vec<TrackedAt>, first: Option<(u16, u8)>) {
        self.tracking = (!items.is_empty()).then(|| {
            let joined = (items.iter()).any(|t| matches!(t.item, TrackedItem::Break(_)));
            Box::new(ParagraphTracking {
                items,
                first_format: first.filter(|_| joined),
                ..Default::default()
            })
        });
    }
}

impl ParagraphTracking {
    fn last_break(&self) -> Option<usize> {
        (self.items.iter()).rposition(|t| matches!(t.item, TrackedItem::Break(_)))
    }

    /// 다시 연 문서는 삭제된 문단 끝의 표지를 빈 원문 조각 안에 담는다.
    pub(crate) fn reopened_paragraph_deletion(items: &[TrackedAt]) -> Option<(&Paragraph, u32)> {
        let [TrackedAt {
            pos,
            item: TrackedItem::Hidden(fragment),
        }, TrackedAt {
            pos: next,
            item: TrackedItem::Break(_),
        }, ..] = items
        else {
            return None;
        };
        if pos != next
            || !fragment.text.is_empty()
            || !fragment.controls.is_empty()
            || !fragment.range_tags.is_empty()
            || !fragment.orphan_field_ends.is_empty()
            || !fragment.title_marks.is_empty()
            || !fragment.markpen_marks.is_empty()
        {
            return None;
        }
        let pair = &fragment.tracking.as_ref()?.items;
        if pair.len() != 2 || pair[0].pos != 0 {
            return None;
        }
        let (kind, change) = Self::paragraph_end_pair(pair)?;
        (kind == DELETE).then_some((fragment, change))
    }

    /// 같은 자리에서 시작하고 끝나는 문단 끝 표지 쌍.
    pub(crate) fn paragraph_end_pair(items: &[TrackedAt]) -> Option<(u8, u32)> {
        let [begin, end, ..] = items else {
            return None;
        };
        let (
            TrackedItem::Begin { kind, change, mark },
            TrackedItem::End {
                kind: end_kind,
                change: end_change,
                mark: end_mark,
                paraend: true,
            },
        ) = (&begin.item, &end.item)
        else {
            return None;
        };
        (begin.pos == end.pos && kind == end_kind && change == end_change && mark == end_mark)
            .then_some((*kind, *change))
    }

    /// 글 없이 문단 끝 하나를 가리키는 표지는 나란히 움직인다. 삭제에는 뒤 문단 머리까지 딸린다.
    pub(crate) fn boundary_len(items: &[TrackedAt]) -> usize {
        if let Some((kind, _)) = Self::paragraph_end_pair(items) {
            return match kind {
                DELETE
                    if items.get(2).is_some_and(|entry| {
                        entry.pos == items[0].pos && matches!(entry.item, TrackedItem::Break(_))
                    }) =>
                {
                    3
                }
                INSERT | DELETE | CHAR_SHAPE | PARA_SHAPE => 2,
                _ => 0,
            };
        }
        if Self::reopened_paragraph_deletion(items).is_some() {
            return 2;
        }
        0
    }

    /// 문단 끝까지 덮는 표지이거나, 그 끝을 지운 표지만 담은 빈 조각인가.
    fn covers_paragraph_end(item: &TrackedItem) -> bool {
        match item {
            TrackedItem::End { paraend, .. } => *paraend,
            TrackedItem::Hidden(original) => {
                original.char_count <= 1
                    && original
                        .tracking
                        .iter()
                        .flat_map(|tracking| &tracking.items)
                        .any(|inner| Self::covers_paragraph_end(&inner.item))
            }
            _ => false,
        }
    }

    fn stored_width(entry: &TrackedAt) -> u32 {
        match &entry.item {
            TrackedItem::Hidden(original) => original.char_count.saturating_sub(1),
            TrackedItem::Break(_) => 1,
            _ => 0,
        }
    }

    fn insert_saved_lines(&mut self, at: u32, len: u32) {
        self.keep_hwpx_join_lines = false;
        // 삽입점에서 시작한 줄은 그 자리에 둔다.
        for line in &mut self.hwpx_source_lines {
            if line.text_start > at {
                line.text_start += len;
            }
        }
    }

    /// 같은 자리에 입력하면 문단 끝 표지는 그 글 뒤에 둔다.
    pub fn insert(&mut self, at: u32, len: u32) {
        self.shift_after(at, len, true);
    }

    /// 글보다 앞에 서는 구역·단 정의가 `at`에 들어왔다. 그 자리의 이력은 모두 정의 뒤에 둔다.
    /// 앞에 남은 영역은 정의를 감싸 검토할 때 나누지 못한다.
    pub(crate) fn insert_leading(&mut self, at: u32, len: u32) {
        if len == 0 {
            return;
        }
        for t in self.items.iter_mut().filter(|t| t.pos >= at) {
            t.pos += len;
        }
        self.insert_saved_lines(at, len);
    }

    /// `[start, end)`의 글을 길이가 `len`인 표지 둘로 감쌌다. 그 글을 모두 덮던 영역은 표지까지 덮고, 일부만 덮던 영역은
    /// 표지 안에 남는다.
    pub(crate) fn wrap(&mut self, start: u32, end: u32, len: u32) {
        let mut open = Vec::new();
        let (mut inside, mut after) = (false, false);
        for index in 0..self.items.len() {
            let pos = self.items[index].pos;
            let item = &self.items[index].item;
            let paragraph_end = Self::covers_paragraph_end(item);
            // 표지 안에서 닫히는 시작은 첫 표지 안에, 표지 밖에서 연 끝은 끝 표지 밖에 둔다.
            let (closes_inside, covers) = match *item {
                TrackedItem::Begin { kind, change, mark } => {
                    open.push((kind, change, mark, pos));
                    let closes = self.items[index..].iter().any(|entry| {
                        entry.pos < end
                            && matches!(entry.item, TrackedItem::End { kind: k, change: c, mark: m, .. }
                                if (k, c, m) == (kind, change, mark))
                    });
                    (closes, true)
                }
                TrackedItem::End {
                    kind, change, mark, ..
                } => {
                    let begin = (open.iter())
                        .rposition(|&(k, c, m, _)| (k, c, m) == (kind, change, mark))
                        .map(|at| open.remove(at).3);
                    (false, begin.is_some_and(|begin| begin <= start))
                }
                TrackedItem::Hidden(_) => (false, false),
                TrackedItem::Break(_) => (false, true),
            };
            inside |= pos > start || (pos == start && closes_inside);
            after |= pos > end || (pos == end && (covers || paragraph_end));
            self.items[index].pos += len * (u32::from(inside) + u32::from(after));
        }
    }

    /// 한 글자가 길어지면 그 글 앞의 문단 끝과 숨은 원문은 그대로 두고 뒤 표지를 모두 민다.
    pub(crate) fn expand_character(&mut self, at: u32) {
        self.shift_after(at, 1, false);
    }

    fn shift_after(&mut self, at: u32, len: u32, move_paragraph_end: bool) {
        if len == 0 {
            return;
        }
        let mut hidden_width = 0;
        let mut owner = None;
        let mut index = 0;
        // 같은 자리에서 앞 항목이 밀리면 뒤 항목도 밀린다. 지운 문단 끝 뒤에 숨은 원문이 글 앞에 남으면 안 된다.
        let mut moved = false;
        while index < self.items.len() {
            let group = Self::boundary_len(&self.items[index..]);
            for (offset, entry) in self.items[index..index + group.max(1)]
                .iter_mut()
                .enumerate()
            {
                let moves = entry.pos > at
                    || (moved && entry.pos == at)
                    || (move_paragraph_end
                        && entry.pos == at
                        && (group > 0 || Self::covers_paragraph_end(&entry.item)));
                if moves {
                    entry.pos += len;
                    moved = true;
                } else {
                    hidden_width += Self::stored_width(entry);
                    if matches!(entry.item, TrackedItem::Break(_)) {
                        owner = Some((index + offset, entry.pos + hidden_width));
                    }
                }
            }
            index += group.max(1);
        }
        // 첫 저장 문단의 줄 좌표는 병합된 저장 문단 전체를 가리킨다.
        let stored_at = at + hidden_width;
        self.insert_saved_lines(stored_at, len);
        // 뒤 저장 문단에 따로 줄 배열이 있으면 자기 머리를 기준으로 옮긴다.
        if let Some((index, origin)) = owner {
            if let TrackedItem::Break(head) = &mut self.items[index].item {
                if let Some(tracking) = &mut head.tracking {
                    tracking.insert_saved_lines(stored_at - origin, len);
                }
            }
        }
    }

    /// `[start, end)`가 지워졌다. 그 안의 항목은 지운 자리로 모여 순서대로 남는다.
    pub fn delete(&mut self, start: u32, end: u32) {
        if start >= end {
            return;
        }
        self.keep_hwpx_join_lines = false;
        let has_saved_lines = !self.hwpx_source_lines.is_empty()
            || self.items.iter().any(|entry| match &entry.item {
                TrackedItem::Break(head) => head
                    .tracking
                    .as_deref()
                    .is_some_and(|tracking| !tracking.hwpx_source_lines.is_empty()),
                _ => false,
            });
        if has_saved_lines {
            let mut hidden_width = 0;
            let spans: Vec<_> = self
                .items
                .iter()
                .enumerate()
                .filter_map(|(i, entry)| {
                    let width = Self::stored_width(entry);
                    let stored = entry.pos + hidden_width;
                    hidden_width += width;
                    (width > 0).then_some((i, stored, width))
                })
                .collect();
            // 저장 축에서 해당 위치까지 숨은 문자와 CR을 빼면 실제로 지워진
            // 가시 글자 수를 알 수 있다. 구간 머리 이전에 지운 글은 지역 좌표와 무관하다.
            let removed_before = |pos: u32| {
                let hidden: u32 = spans
                    .iter()
                    .take_while(|(_, stored, _)| *stored < pos)
                    .map(|(_, stored, width)| (*width).min(pos - stored))
                    .sum();
                (pos - hidden).min(end).saturating_sub(start)
            };
            for line in &mut self.hwpx_source_lines {
                line.text_start -= removed_before(line.text_start);
            }
            for &(i, stored, width) in &spans {
                if let TrackedItem::Break(head) = &mut self.items[i].item {
                    if let Some(tracking) = &mut head.tracking {
                        let origin = stored + width;
                        let removed = removed_before(origin);
                        tracking.keep_hwpx_join_lines = false;
                        for line in &mut tracking.hwpx_source_lines {
                            line.text_start -= removed_before(origin + line.text_start) - removed;
                        }
                    }
                }
            }
        }
        for t in &mut self.items {
            if t.pos >= end {
                t.pos -= end - start;
            } else if t.pos > start {
                t.pos = start;
            }
        }
    }

    /// 위치를 `map`으로 옮긴다 (보이는 글 축이 다시 계산된 경우).
    pub fn map(&mut self, map: impl Fn(u32) -> u32) {
        for t in &mut self.items {
            t.pos = map(t.pos);
        }
    }

    /// `at`에서 문단을 나눈다. 뒤 문단의 이력을 돌려준다. 나눈 자리를 가로지른 영역은
    /// 앞 문단 끝에서 닫고 뒤 문단 처음에서 다시 연다. 문단 끝까지 덮던 영역은 `at`이 글 끝이어도
    /// 뒤 문단이 된 문단 끝을 가로지른다.
    pub fn split(&mut self, at: u32) -> Option<Box<ParagraphTracking>> {
        let mut back = Vec::new();
        let mut front = Vec::new();
        let mut input = std::mem::take(&mut self.items).into_iter();
        let mut opened_here = Vec::new();
        let mut covering = None;
        while let Some(first) = input.as_slice().first() {
            let group = Self::boundary_len(input.as_slice());
            let follows = first.pos == at
                && (group > 0
                    || match first.item {
                        TrackedItem::Begin { kind, change, mark } => {
                            opened_here.push((kind, change, mark));
                            true
                        }
                        TrackedItem::End {
                            kind, change, mark, ..
                        } => {
                            if let Some(i) = opened_here
                                .iter()
                                .rposition(|key| *key == (kind, change, mark))
                            {
                                opened_here.remove(i);
                                true
                            } else {
                                false
                            }
                        }
                        // 앞 항목이 뒤 문단으로 갔으면 그 뒤에 숨은 원문도 따라간다.
                        _ => !back.is_empty(),
                    });
            let to = if first.pos > at || follows {
                &mut back
            } else {
                &mut front
            };
            to.extend(input.by_ref().take(group.max(1)));
            if follows || group > 0 {
                continue;
            }
            // 바깥 영역이 먼저 열리고 나중에 닫히도록 시작은 앞에, 끝은 뒤에 끼운다.
            if let Some(TrackedAt {
                pos,
                item:
                    TrackedItem::End {
                        kind,
                        change,
                        mark,
                        paraend: paraend @ true,
                    },
            }) = front.last_mut().filter(|last| last.pos == at)
            {
                *paraend = false;
                let (pos, kind, change, mark) = (*pos, *kind, *change, *mark);
                back.insert(
                    *covering.get_or_insert(back.len()),
                    TrackedAt {
                        pos,
                        item: TrackedItem::Begin { kind, change, mark },
                    },
                );
                back.push(TrackedAt {
                    pos,
                    item: TrackedItem::End {
                        kind,
                        change,
                        mark,
                        paraend: true,
                    },
                });
            }
        }
        self.items = front;
        for t in &mut back {
            t.pos -= at;
        }
        // 나눈 자리의 저장 문단은 양쪽에 있다. 보이는 서식은 두 문단이 함께 쓴다.
        let joined = |items: &[TrackedAt]| {
            (items.iter().rev()).find_map(|t| match &t.item {
                TrackedItem::Break(head) => Some((head.para_shape_id, head.style_id)),
                _ => None,
            })
        };
        let front_last = joined(&self.items);
        let back_format = (self.first_format)
            .map(|first| front_last.unwrap_or(first))
            .filter(|_| joined(&back).is_some());
        self.first_format = self.first_format.filter(|_| front_last.is_some());
        let open = open_ranges(&self.items);
        // 안쪽 영역부터 닫아야 범위가 같아진 삽입의 안팎이 HWP에 남고, 다시 이을 때 짝이 맞는다.
        for &(kind, change, mark) in open.iter().rev() {
            self.items.push(TrackedAt {
                pos: at,
                item: TrackedItem::End {
                    kind,
                    change,
                    mark,
                    paraend: false,
                },
            });
        }
        back.splice(
            0..0,
            open.into_iter().map(|(kind, change, mark)| TrackedAt {
                pos: 0,
                item: TrackedItem::Begin { kind, change, mark },
            }),
        );
        (!back.is_empty()).then(|| {
            Box::new(ParagraphTracking {
                items: back,
                first_format: back_format,
                ..Default::default()
            })
        })
    }

    /// 뒤 문단(`other`, 이 문단 글 축의 `offset`부터)을 이어 붙인다. 이 문단 끝까지 덮던
    /// 영역은 이제 문단 가운데서 끝난다. 나눌 때 닫고 다시 연 영역은 하나로 잇는다.
    pub fn append(&mut self, other: Option<&ParagraphTracking>, offset: u32) {
        let mut hidden_break = None;
        for t in self.items.iter_mut().rev() {
            if matches!(t.item, TrackedItem::Break(_)) {
                hidden_break = Some(t.pos);
            }
            if t.pos == offset && hidden_break != Some(t.pos) {
                if let TrackedItem::End { paraend, .. } = &mut t.item {
                    *paraend = false;
                }
            }
        }
        let Some(other) = other else {
            return;
        };
        let mut incoming: Vec<TrackedAt> = other
            .items
            .iter()
            .map(|t| TrackedAt {
                pos: t.pos + offset,
                item: t.item.clone(),
            })
            .collect();
        // 이 문단 끝의 영역 끝과 뒤 문단 처음의 같은 영역 시작은 나누기가 만든 짝이다.
        while let (Some(last), Some(first)) = (self.items.last(), incoming.first()) {
            let joined = last.pos == offset
                && first.pos == offset
                && matches!(
                    (&last.item, &first.item),
                    (
                        TrackedItem::End { kind: a, change: c, .. },
                        TrackedItem::Begin { kind: b, change: d, .. },
                    ) if a == b && c == d
                );
            if !joined {
                break;
            }
            let begin = incoming.remove(0).item;
            let end = self.items.pop().map(|t| t.item);
            // 글자 모양의 번호는 표지의 짝이 아니라 모양을 가리키므로 그대로 둔다.
            if let (
                Some(TrackedItem::End { mark, .. }),
                TrackedItem::Begin {
                    kind: kind @ (INSERT | DELETE),
                    change,
                    mark: old,
                },
            ) = (end, begin)
            {
                rename_end(&mut incoming, (kind, change, old), mark);
            }
        }
        self.items.extend(incoming);
    }
}

/// 이은 영역의 끝 표지(숨은 조각 안의 것도)를 앞쪽 시작 표지의 번호로 맞춘다.
fn rename_end(items: &mut [TrackedAt], own: (u8, u32, u32), to: u32) -> bool {
    items.iter_mut().any(|t| match &mut t.item {
        TrackedItem::End {
            kind, change, mark, ..
        } if (*kind, *change, *mark) == own => {
            *mark = to;
            true
        }
        TrackedItem::Hidden(hidden) => {
            (hidden.tracking.as_mut()).is_some_and(|inner| rename_end(&mut inner.items, own, to))
        }
        _ => false,
    })
}

/// 열린 채 남은 영역 (종류, 기록 번호, 표지 번호). 한쪽 끝을 지운 영역의 표지는 숨은 조각 안에 있다.
pub(crate) fn open_ranges(items: &[TrackedAt]) -> Vec<(u8, u32, u32)> {
    fn walk(items: &[TrackedAt], open: &mut Vec<(u8, u32, u32)>) {
        for t in items {
            match &t.item {
                &TrackedItem::Begin { kind, change, mark } => open.push((kind, change, mark)),
                &TrackedItem::End { kind, change, .. } => {
                    if let Some(i) = open.iter().rposition(|&(k, c, _)| k == kind && c == change) {
                        open.remove(i);
                    }
                }
                TrackedItem::Hidden(hidden) => {
                    walk(hidden.tracking.as_ref().map_or(&[], |t| &t.items), open)
                }
                TrackedItem::Break(_) => {}
            }
        }
    }
    let mut open = Vec::new();
    walk(items, &mut open);
    open
}

/// 구역에 변경 추적 이력을 가진 문단이 있는가 (표·글상자·주석 안 포함).
pub fn section_has_history(section: &crate::model::document::Section) -> bool {
    fn any(paragraphs: &[Paragraph]) -> bool {
        paragraphs
            .iter()
            .any(|p| p.tracking.is_some() || p.controls.iter().any(control))
    }
    fn control(c: &crate::model::control::Control) -> bool {
        use crate::model::control::Control;
        match c {
            Control::Table(t) => {
                t.cells.iter().any(|cell| any(&cell.paragraphs))
                    || t.caption.as_ref().is_some_and(|cap| any(&cap.paragraphs))
            }
            Control::Shape(s) => crate::document_core::helpers::get_textbox_from_shape(s)
                .is_some_and(|tb| any(&tb.paragraphs)),
            Control::Picture(p) => p.caption.as_ref().is_some_and(|cap| any(&cap.paragraphs)),
            Control::Footnote(n) => any(&n.paragraphs),
            Control::Endnote(n) => any(&n.paragraphs),
            Control::Header(h) => any(&h.paragraphs),
            Control::Footer(f) => any(&f.paragraphs),
            _ => false,
        }
    }
    any(&section.paragraphs)
}

/// 문단의 변경 추적 영역 태그(HWP 0x10~0x13)를 이력 항목으로 옮긴다. 숨은 조각처럼 문단 전체가
/// 저장 축 그대로인 경우에 쓴다. 같은 자리에서는 끝이 시작보다 앞선다. 문단 끝까지 덮은 영역은 글의 끝 자리로 당겨 적지만
/// 그 자리에서 시작해 문단 끝만 덮은 영역보다 늦게 닫힌다.
pub fn lift_tracking_tags(para: &mut Paragraph) {
    let text_end = para.char_count.saturating_sub(1);
    let mut events: Vec<(u32, u8, u64, TrackedItem)> = Vec::new();
    let tags = para.range_tags.iter().enumerate();
    for (nth, tag) in tags.filter(|(_, t)| is_tracking_tag(t.tag)) {
        let kind = (tag.tag >> 24) as u8;
        let change = tag.tag & 0x00ff_ffff;
        let paraend = tag.end > text_end;
        let order = nesting_order(tag.start, tag.end, kind, nth);
        events.push((
            tag.start,
            1,
            order.0,
            TrackedItem::Begin {
                kind,
                change,
                mark: 0,
            },
        ));
        events.push((
            tag.end.min(text_end),
            if tag.start >= tag.end.min(text_end) {
                2
            } else if paraend {
                3
            } else {
                0
            },
            order.1,
            TrackedItem::End {
                kind,
                change,
                mark: 0,
                paraend,
            },
        ));
    }
    if events.is_empty() {
        return;
    }
    para.range_tags.retain(|t| !is_tracking_tag(t.tag));
    let tracking = para.tracking.get_or_insert_with(Default::default);
    // 이미 담긴 표지는 짝이 조각 밖에 있는 더 넓은 영역의 것이라, 같은 자리에서 먼저 열리고 늦게 닫힌다.
    events.extend(tracking.items.drain(..).map(|t| {
        let begin = matches!(t.item, TrackedItem::Begin { .. });
        let order = if begin { (1, 0) } else { (0, u64::MAX) };
        (t.pos, order.0, order.1, t.item)
    }));
    events.sort_by_key(|(pos, key, seq, _)| (*pos, *key, *seq));
    tracking.items = events
        .into_iter()
        .map(|(pos, _, _, item)| TrackedAt { pos, item })
        .collect();
}

/// 같은 자리 영역 표지의 순서 (시작, 끝). 바깥(긴) 영역이 먼저 열리고 안쪽이 먼저 닫힌다.
/// 범위가 같으면 삭제가 바깥이다(한컴 2020 HWPX 대조군의 겹침 순서). 범위가 같은 삽입끼리는 영역 태그의 순번 `nth`가
/// 뒤인 것이 바깥이다. 저장기는 먼저 닫힌 안쪽 영역부터 적는다.
pub(crate) fn nesting_order(start: u32, end: u32, kind: u8, nth: usize) -> (u64, u64) {
    let nth = nth.min(usize::from(u16::MAX)) as u16;
    let begin_nth = if kind == INSERT { !nth } else { nth };
    let pack = |far: u32, kind: u8, nth: u16| {
        (u64::from(far) << 24) | (u64::from(kind) << 16) | u64::from(nth)
    };
    (
        pack(u32::MAX - end, u8::MAX - kind, begin_nth),
        pack(u32::MAX - start, kind, nth),
    )
}

#[cfg(test)]
mod saved_line_tests {
    use super::*;

    fn lines(starts: &[u32]) -> Vec<LineSeg> {
        starts
            .iter()
            .map(|&text_start| LineSeg {
                text_start,
                ..Default::default()
            })
            .collect()
    }

    #[test]
    fn kana_expansion_moves_the_next_saved_line_but_keeps_the_current_start() {
        let mut tracking = ParagraphTracking {
            hwpx_source_lines: lines(&[0, 3, 4]),
            ..Default::default()
        };
        tracking.expand_character(3);
        assert_eq!(tracking.hwpx_source_lines[1].text_start, 3);
        assert_eq!(tracking.hwpx_source_lines[2].text_start, 5);
    }

    #[test]
    fn edits_inside_a_joined_paragraph_shift_global_and_local_line_starts() {
        let hidden = Paragraph {
            char_count: 4,
            text: "숨은글".into(),
            ..Default::default()
        };
        let head = Paragraph {
            tracking: Some(Box::new(ParagraphTracking {
                hwpx_source_lines: lines(&[0, 3, 6]),
                keep_hwpx_join_lines: true,
                ..Default::default()
            })),
            ..Default::default()
        };
        let mut tracking = ParagraphTracking {
            first_format: None,
            items: vec![
                TrackedAt {
                    pos: 2,
                    item: TrackedItem::Hidden(Box::new(hidden)),
                },
                TrackedAt {
                    pos: 4,
                    item: TrackedItem::Break(Box::new(head)),
                },
            ],
            hwpx_source_lines: lines(&[0, 6, 11, 15]),
            keep_hwpx_join_lines: true,
        };
        let snapshot = |tracking: &ParagraphTracking| {
            let TrackedItem::Break(head) = &tracking.items[1].item else {
                panic!("문단 끝이 없습니다.");
            };
            let local = head.tracking.as_ref().unwrap();
            assert!(!tracking.keep_hwpx_join_lines);
            assert!(!local.keep_hwpx_join_lines);
            (
                tracking
                    .hwpx_source_lines
                    .iter()
                    .map(|row| row.text_start)
                    .collect::<Vec<_>>(),
                local
                    .hwpx_source_lines
                    .iter()
                    .map(|row| row.text_start)
                    .collect::<Vec<_>>(),
            )
        };
        tracking.insert(6, 2);
        assert_eq!(snapshot(&tracking), (vec![0, 6, 13, 17], vec![0, 5, 8]));
        tracking.delete(6, 8);
        assert_eq!(snapshot(&tracking), (vec![0, 6, 11, 15], vec![0, 3, 6]));
    }
}
