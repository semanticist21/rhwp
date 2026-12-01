//! 문단의 변경 추적 이력을 HWP 레코드에 되살린다 (ViewText 이력 스트림).
//!
//! 보이는 문단을 평소대로 레코드로 쓴 뒤, 이력 항목 자리에 숨은 조각의 글자·글자 모양·
//! 컨트롤을 끼우고 숨은 문단 경계에서 저장 문단을 나눈다. 영역 표지는 저장 문단 축의
//! 영역 태그(종류 0x10~0x13)로 쓴다. 저장 문단 끝까지 덮는 영역은 문단 끝 표지까지 덮는다.
//! 이 레코드를 `parser::tracked_viewtext::project` 로 투영하면 본문(BodyText)이 된다.

use crate::model::paragraph::Paragraph;
use crate::model::track_change::{ParagraphTracking, TrackedItem, DELETE, PARA_SHAPE};
use crate::parser::record::Record;
use crate::parser::tags;
use crate::parser::tracked_viewtext::{extended_slot, owned_slot};

/// 레코드로 쓴 문단 하나를 나눠 담은 것.
struct Parts {
    header: Vec<u8>,
    units: Vec<u16>,
    shapes: Vec<(u32, u32)>,
    line_segs: Option<Record>,
    ranges: Vec<(u32, u32, u32)>,
    others: Vec<Record>,
    controls: Vec<Vec<Record>>,
}

fn word(data: &[u8], at: usize) -> u32 {
    data.get(at..at + 4)
        .map_or(0, |b| u32::from_le_bytes(b.try_into().unwrap()))
}

fn split(records: Vec<Record>) -> Parts {
    let mut iter = records.into_iter();
    let header = iter.next().expect("PARA_HEADER");
    let level = header.level;
    let mut parts = Parts {
        header: header.data,
        units: Vec::new(),
        shapes: Vec::new(),
        line_segs: None,
        ranges: Vec::new(),
        others: Vec::new(),
        controls: Vec::new(),
    };
    for record in iter {
        if record.level > level + 1 {
            if let Some(control) = parts.controls.last_mut() {
                control.push(record);
            }
            continue;
        }
        match record.tag_id {
            tags::HWPTAG_PARA_TEXT => {
                parts.units = record
                    .data
                    .chunks_exact(2)
                    .map(|b| u16::from_le_bytes([b[0], b[1]]))
                    .collect();
            }
            tags::HWPTAG_PARA_CHAR_SHAPE => {
                parts.shapes = record
                    .data
                    .chunks_exact(8)
                    .map(|p| (word(p, 0), word(p, 4)))
                    .collect();
            }
            tags::HWPTAG_PARA_LINE_SEG => parts.line_segs = Some(record),
            tags::HWPTAG_PARA_RANGE_TAG => {
                parts.ranges = record
                    .data
                    .chunks_exact(12)
                    .map(|r| (word(r, 0), word(r, 4), word(r, 8)))
                    .collect();
            }
            tags::HWPTAG_CTRL_HEADER => parts.controls.push(vec![record]),
            _ => parts.others.push(record),
        }
    }
    if parts.units.last() == Some(&13) {
        parts.units.pop();
    }
    parts
}

/// 컨트롤 슬롯 시작 위치 (k번째가 k번째 CTRL_HEADER).
fn owned_slots(units: &[u16]) -> Vec<usize> {
    let mut slots = Vec::new();
    let mut at = 0;
    while at < units.len() {
        let unit = units[at];
        if owned_slot(unit) {
            slots.push(at);
        }
        at += if extended_slot(unit) { 8 } else { 1 };
    }
    slots
}

fn shape_at(shapes: &[(u32, u32)], pos: u32) -> u32 {
    shapes
        .iter()
        .rev()
        .find(|(start, _)| *start <= pos)
        .or(shapes.first())
        .map_or(0, |(_, id)| *id)
}

/// 만드는 중인 저장 문단.
struct Stored {
    header: Vec<u8>,
    units: Vec<u16>,
    shapes: Vec<(u32, u32)>,
    ranges: Vec<(u32, u32, u32)>,
    controls: Vec<Vec<Record>>,
    /// 영역 표지 (시작이면 true, 종류, 기록, 저장 위치, 문단 끝)
    marks: Vec<(bool, u8, u32, u32, bool)>,
    para_change: Option<u32>,
    mask: u32,
}

impl Stored {
    fn new(header: Vec<u8>, para_change: Option<u32>) -> Self {
        let mask = word(&header, 4);
        Self {
            header,
            units: Vec::new(),
            shapes: Vec::new(),
            ranges: Vec::new(),
            controls: Vec::new(),
            marks: Vec::new(),
            para_change,
            mask,
        }
    }

    fn len(&self) -> u32 {
        self.units.len() as u32
    }

    fn shape(&mut self, at: u32, id: u32) {
        match self.shapes.last_mut() {
            Some(last) if last.0 == at => last.1 = id,
            Some(last) if last.1 == id => {}
            _ => self.shapes.push((at, id)),
        }
    }

    /// 조각(보이는 문단의 `[from, to)` 또는 숨은 조각 전체)을 붙인다.
    fn append(&mut self, src: &Parts, slots: &[usize], from: usize, to: usize) {
        let offset = self.len();
        self.shape(offset, shape_at(&src.shapes, from as u32));
        for &(start, id) in &src.shapes {
            if (start as usize) > from && (start as usize) < to {
                self.shape(start - from as u32 + offset, id);
            }
        }
        self.units.extend_from_slice(&src.units[from..to]);
        for (k, &slot) in slots.iter().enumerate() {
            if slot >= from && slot < to {
                if let Some(control) = src.controls.get(k) {
                    self.controls.push(control.clone());
                }
            }
        }
    }

    /// `next_merged`: 다음 저장 문단이 병합 문단이면 글 끝에서 끝나는 삭제 영역이 끝 표지를 덮는다.
    fn finish(
        mut self,
        level: u16,
        last: bool,
        next_merged: bool,
        line_segs: Option<&Record>,
    ) -> Vec<Record> {
        let text_len = self.len();
        self.units.push(13);
        let cr_end = self.len();
        // 영역 표지를 영역 태그로 — 같은 종류·기록끼리 안쪽부터 짝짓는다.
        let mut open: Vec<(u8, u32, u32)> = Vec::new();
        for &(begin, kind, change, pos, paraend) in &self.marks {
            if begin {
                open.push((kind, change, pos));
                continue;
            }
            let start = open
                .iter()
                .rposition(|&(k, c, _)| k == kind && c == change)
                .map_or(0, |i| open.remove(i).2);
            let end = if paraend || (next_merged && kind == DELETE && pos == text_len) {
                cr_end
            } else {
                pos
            };
            self.ranges
                .push((start, end, (u32::from(kind) << 24) | (change & 0x00ff_ffff)));
        }
        for (kind, change, start) in open {
            self.ranges.push((
                start,
                text_len,
                (u32::from(kind) << 24) | (change & 0x00ff_ffff),
            ));
        }
        if let Some(change) = self.para_change {
            self.ranges.push((
                0,
                cr_end,
                (u32::from(PARA_SHAPE) << 24) | (change & 0x00ff_ffff),
            ));
        }
        self.ranges
            .sort_by_key(|&(start, end, tag)| (tag >> 24, start, end));
        if self.shapes.is_empty() {
            self.shapes.push((0, 0));
        }

        let mut present = 0u32;
        let mut at = 0;
        while at < self.units.len() {
            let unit = self.units[at];
            if unit < 32 {
                present |= 1 << unit;
            }
            at += if extended_slot(unit) { 8 } else { 1 };
        }
        let mut header = self.header;
        if header.len() >= 18 {
            let msb = if last { 0x8000_0000 } else { 0 };
            header[..4].copy_from_slice(&(msb | cr_end).to_le_bytes());
            header[4..8].copy_from_slice(&(self.mask & present).to_le_bytes());
            header[12..14].copy_from_slice(&(self.shapes.len() as u16).to_le_bytes());
            header[14..16].copy_from_slice(&(self.ranges.len() as u16).to_le_bytes());
            let segs = line_segs.map_or(0, |r| r.data.len() / 36);
            header[16..18].copy_from_slice(&(segs as u16).to_le_bytes());
        }
        let record = |tag_id, level, data: Vec<u8>| Record {
            tag_id,
            level,
            size: data.len() as u32,
            data,
        };
        let mut out = vec![record(tags::HWPTAG_PARA_HEADER, level, header)];
        out.push(record(
            tags::HWPTAG_PARA_TEXT,
            level + 1,
            self.units.iter().flat_map(|u| u.to_le_bytes()).collect(),
        ));
        out.push(record(
            tags::HWPTAG_PARA_CHAR_SHAPE,
            level + 1,
            self.shapes
                .iter()
                .flat_map(|(s, id)| s.to_le_bytes().into_iter().chain(id.to_le_bytes()))
                .collect(),
        ));
        if let Some(segs) = line_segs {
            out.push(segs.clone());
        }
        if !self.ranges.is_empty() {
            out.push(record(
                tags::HWPTAG_PARA_RANGE_TAG,
                level + 1,
                self.ranges
                    .iter()
                    .flat_map(|(s, e, t)| {
                        s.to_le_bytes()
                            .into_iter()
                            .chain(e.to_le_bytes())
                            .chain(t.to_le_bytes())
                    })
                    .collect(),
            ));
        }
        for control in self.controls {
            out.extend(control);
        }
        out
    }
}

/// 문단의 문단 모양 변경 기록 (첫 저장 문단·숨은 경계 뒤 머리).
fn para_change(tracking: Option<&ParagraphTracking>) -> Option<u32> {
    tracking?.items.iter().find_map(|t| match t.item {
        TrackedItem::Begin {
            kind: PARA_SHAPE,
            change,
            ..
        } => Some(Some(change)),
        TrackedItem::Break(_) => Some(None),
        _ => None,
    })?
}

/// 보이는 문단의 레코드(`visible`)와 이력에서 저장 문단 레코드들을 만든다.
///
/// `render`는 조각·머리 문단을 같은 깊이의 레코드로 쓴다.
pub(crate) fn unproject<E>(
    visible: Vec<Record>,
    tracking: &ParagraphTracking,
    next_merged: bool,
    mut render: impl FnMut(&Paragraph) -> Result<Vec<Record>, E>,
) -> Result<Vec<Record>, E> {
    let level = visible[0].level;
    let last = word(&visible[0].data, 0) & 0x8000_0000 != 0;
    let v = split(visible);
    let v_slots = owned_slots(&v.units);
    let restructured = tracking
        .items
        .iter()
        .any(|t| matches!(t.item, TrackedItem::Hidden(_) | TrackedItem::Break(_)));
    let line_segs = if restructured {
        None
    } else {
        v.line_segs.clone()
    };

    let mut done: Vec<Stored> = Vec::new();
    let mut cur = Stored::new(v.header.clone(), para_change(Some(tracking)));
    // 보이는 문단의 영역 태그(변경 추적 외)는 저장 축으로 옮긴다: (보이는 위치, 저장 문단, 저장 위치)
    let mut anchors: Vec<(u32, usize, u32)> = vec![(0, 0, 0)];
    let mut cursor = 0usize;
    let v_len = v.units.len();
    for t in &tracking.items {
        let pos = (t.pos as usize).min(v_len);
        if pos > cursor {
            anchors.push((cursor as u32, done.len(), cur.len()));
            cur.append(&v, &v_slots, cursor, pos);
            cursor = pos;
        }
        match &t.item {
            TrackedItem::Begin { kind, change, .. } if *kind != PARA_SHAPE => {
                cur.marks.push((true, *kind, *change, cur.len(), false));
            }
            TrackedItem::End {
                kind,
                change,
                paraend,
                ..
            } if *kind != PARA_SHAPE => {
                cur.marks.push((false, *kind, *change, cur.len(), *paraend));
            }
            TrackedItem::Begin { .. } | TrackedItem::End { .. } => {}
            TrackedItem::Hidden(fragment) => {
                // 조각 안 영역 표지는 바깥 표지와 짝을 이룰 수 있어 이 저장 문단의 표지로 합친다.
                let mut plain = (**fragment).clone();
                let marks = plain.tracking.take();
                let f = split(render(&plain)?);
                let f_slots = owned_slots(&f.units);
                let offset = cur.len();
                for t in marks.iter().flat_map(|m| m.items.iter()) {
                    match t.item {
                        TrackedItem::Begin { kind, change, .. } if kind != PARA_SHAPE => {
                            cur.marks.push((true, kind, change, offset + t.pos, false));
                        }
                        TrackedItem::End {
                            kind,
                            change,
                            paraend,
                            ..
                        } if kind != PARA_SHAPE => {
                            cur.marks
                                .push((false, kind, change, offset + t.pos, paraend));
                        }
                        _ => {}
                    }
                }
                cur.mask |= word(&f.header, 4);
                cur.append(&f, &f_slots, 0, f.units.len());
                for &(s, e, tag) in &f.ranges {
                    cur.ranges.push((s + offset, e + offset, tag));
                }
                if cursor < v_len {
                    cur.shape(cur.len(), shape_at(&v.shapes, cursor as u32));
                }
            }
            TrackedItem::Break(head) => {
                let h = split(render(head)?);
                let next = Stored::new(h.header, para_change(head.tracking.as_deref()));
                done.push(std::mem::replace(&mut cur, next));
            }
        }
    }
    if cursor < v_len || v_len == 0 {
        anchors.push((cursor as u32, done.len(), cur.len()));
        cur.append(&v, &v_slots, cursor, v_len);
    }
    done.push(cur);

    // 보이는 문단의 다른 영역 태그(글자 스타일 등)를 저장 위치로 옮긴다.
    let map = |p: u32| {
        let &(vis, index, stored) = anchors
            .iter()
            .rev()
            .find(|(vis, _, _)| *vis <= p)
            .unwrap_or(&(0, 0, 0));
        (index, stored + (p - vis))
    };
    for &(start, end, tag) in &v.ranges {
        let (si, s) = map(start);
        let (ei, e) = map(end);
        let e = if ei == si { e } else { done[si].len() };
        done[si].ranges.push((s, e, tag));
    }

    let count = done.len();
    let merged_after: Vec<bool> = done
        .iter()
        .skip(1)
        .map(|s| s.header.get(22..24).is_some_and(|v| v != [0, 0]))
        .chain(std::iter::once(next_merged))
        .collect();
    let mut out = Vec::new();
    for (i, stored) in done.into_iter().enumerate() {
        let segs = if i == 0 { line_segs.as_ref() } else { None };
        let first = out.len();
        out.extend(stored.finish(level, last && i + 1 == count, merged_after[i], segs));
        if i == 0 {
            // 보이는 문단의 알 수 없는 직속 레코드는 첫 저장 문단에 둔다.
            out.splice(first + 1..first + 1, v.others.iter().cloned());
        }
    }
    Ok(out)
}
