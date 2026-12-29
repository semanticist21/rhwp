//! 문단의 변경 추적 이력을 HWP 레코드에 되살린다 (ViewText 이력 스트림).
//!
//! 보이는 문단을 평소대로 레코드로 쓴 뒤, 이력 항목 자리에 숨은 조각의 글자·글자 모양·
//! 컨트롤을 끼우고 숨은 문단 경계에서 저장 문단을 나눈다. 영역 표지는 저장 문단 축의
//! 영역 태그(종류 0x10~0x13)로 쓴다. 글 삭제와 문단 끝 표지의 삭제는 별도로 기록한다.
//! 이 레코드를 `parser::tracked_viewtext::project` 로 투영하면 본문(BodyText)이 된다.

use crate::model::paragraph::Paragraph;
use crate::model::track_change::{ParagraphTracking, TrackedItem, DELETE};
use crate::parser::record::Record;
use crate::parser::tags;
use crate::parser::tracked_viewtext::{extended_slot, owned_slot, JoinedRows};

/// 레코드로 쓴 문단 하나를 나눠 담은 것.
struct Parts {
    header: Vec<u8>,
    /// PARA_TEXT 레코드가 있었는가
    has_text: bool,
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
        has_text: false,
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
                parts.has_text = true;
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
    slots(units, owned_slot)
}

/// `wanted`가 고르는 제어 문자의 시작 위치.
fn slots(units: &[u16], wanted: impl Fn(u16) -> bool) -> Vec<usize> {
    let mut slots = Vec::new();
    let mut at = 0;
    while at < units.len() {
        let unit = units[at];
        if wanted(unit) {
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
    mask: u32,
    /// PARA_TEXT 레코드를 쓰는가 — 원본에 없던 빈 문단(끝 표지만)은 쓰지 않는다.
    text_record: bool,
}

impl Stored {
    fn new(header: Vec<u8>) -> Self {
        let mask = word(&header, 4);
        Self {
            header,
            units: Vec::new(),
            shapes: Vec::new(),
            ranges: Vec::new(),
            controls: Vec::new(),
            marks: Vec::new(),
            mask,
            text_record: false,
        }
    }

    fn len(&self) -> u32 {
        self.units.len() as u32
    }

    fn shape(&mut self, at: u32, id: u32) {
        match self.shapes.last_mut() {
            Some(last) if last.0 == at => last.1 = id,
            _ => self.shapes.push((at, id)),
        }
    }

    /// 조각(보이는 문단의 `[from, to)` 또는 숨은 조각 전체)을 붙인다. 글자 모양 항목은 원본
    /// 그대로 옮기고(같은 모양이 이어진 항목도 지킨다), 앞 조각이 모양을 바꿔 놓은 자리에서만
    /// 이어지는 모양을 다시 적는다.
    /// `fragment`: 숨은 조각이다 — 첫 항목은 떼어 낼 때 적은 이어지는 모양이라 원본 항목이 아니다.
    /// `last`: 문단 끝까지 붙이는 마지막 조각이다 — 글 끝 자리의 항목도 이때 옮긴다.
    fn append(
        &mut self,
        src: &Parts,
        slots: &[usize],
        from: usize,
        to: usize,
        fragment: bool,
        last: bool,
    ) {
        let offset = self.len();
        let exact = !fragment && src.shapes.iter().any(|&(start, _)| start as usize == from);
        let continuing = shape_at(&src.shapes, from as u32);
        if !exact && self.shapes.last().is_none_or(|&(_, id)| id != continuing) {
            self.shape(offset, continuing);
        }
        let end = if last { to + 1 } else { to };
        for &(start, id) in &src.shapes {
            let original = !fragment || start as usize > from;
            if original && (start as usize) >= from && (start as usize) < end {
                self.shape(start - from as u32 + offset, id);
            }
        }
        self.text_record |= from < to;
        self.units.extend_from_slice(&src.units[from..to]);
        for (k, &slot) in slots.iter().enumerate() {
            if slot >= from && slot < to {
                if let Some(control) = src.controls.get(k) {
                    self.controls.push(control.clone());
                }
            }
        }
    }

    /// `next_merged`: 명시적인 끝 표지 삭제가 없으면 뒤 문단의 병합 표시로 끝 표지 삭제를 추정한다.
    /// `carried`: 같은 목록의 앞 문단에서 열린 채 넘어온 영역(종류, 기록). 이 문단이 닫은 것은 빼고
    /// 이 문단 끝까지 열린 것은 더한다.
    fn finish(
        mut self,
        level: u16,
        last: bool,
        next_merged: bool,
        line_segs: Option<&Record>,
        carried: &mut Vec<(u8, u32)>,
    ) -> Vec<Record> {
        let text_len = self.len();
        self.units.push(13);
        let cr_end = self.len();
        // 영역 표지를 영역 태그로 — 같은 종류·기록끼리 안쪽부터 짝짓는다.
        let mut open: Vec<(u8, u32, u32)> = Vec::new();
        let first_mark_range = self.ranges.len();
        let mut explicit_end_deletion = false;
        for &(begin, kind, change, pos, paraend) in &self.marks {
            if begin {
                open.push((kind, change, pos));
                continue;
            }
            let start = match open.iter().rposition(|&(k, c, _)| k == kind && c == change) {
                Some(i) => open.remove(i).2,
                None => match carried.iter().rposition(|&(k, c)| k == kind && c == change) {
                    // 앞 문단에서 열린 채 넘어온 영역은 문단 처음부터 덮는다.
                    Some(i) => {
                        carried.remove(i);
                        0
                    }
                    // 이미 닫은 영역의 겹친 끝이나 열린 적 없는 끝은 아무것도 감싸지 않는다(한컴 Print).
                    // 문단 처음부터 덮으면 다시 열 때 문단 글 대부분이 지운 글이 된다(실문서 보도자료).
                    None => continue,
                },
            };
            explicit_end_deletion |= kind == DELETE && paraend && pos == text_len;
            self.ranges.push((
                start,
                if paraend { cr_end } else { pos },
                (u32::from(kind) << 24) | (change & 0x00ff_ffff),
            ));
        }
        if next_merged && !explicit_end_deletion {
            for (_, end, tag) in &mut self.ranges[first_mark_range..] {
                if *tag >> 24 == u32::from(DELETE) && *end == text_len {
                    *end = cr_end;
                }
            }
        }
        // 닫히지 않은 영역은 이 문단 끝까지 덮고 뒤 문단으로 넘어간다.
        // 범위가 같으면 안쪽 영역을 먼저 적는다(`nesting_order`).
        for (kind, change, start) in open.into_iter().rev() {
            self.ranges.push((
                start,
                text_len,
                (u32::from(kind) << 24) | (change & 0x00ff_ffff),
            ));
            carried.push((kind, change));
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
        if self.text_record {
            out.push(record(
                tags::HWPTAG_PARA_TEXT,
                level + 1,
                self.units.iter().flat_map(|u| u.to_le_bytes()).collect(),
            ));
        }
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

/// 보이는 문단의 레코드(`visible`)와 이력에서 저장 문단 레코드들을 만든다.
///
/// `render`는 조각·머리 문단을 같은 깊이의 레코드로 쓴다.
pub(crate) fn unproject<E>(
    visible: Vec<Record>,
    tracking: &ParagraphTracking,
    next_merged: bool,
    carried: &mut Vec<(u8, u32)>,
    mut render: impl FnMut(&Paragraph) -> Result<Vec<Record>, E>,
) -> Result<Vec<Record>, E> {
    let level = visible[0].level;
    let last = word(&visible[0].data, 0) & 0x8000_0000 != 0;
    let v = split(visible);
    let v_slots = owned_slots(&v.units);
    let wide = slots(&v.units, extended_slot);
    let restructured = tracking
        .items
        .iter()
        .any(|t| matches!(t.item, TrackedItem::Hidden(_) | TrackedItem::Break(_)));
    let mut done: Vec<Stored> = Vec::new();
    let mut cur = Stored::new(v.header.clone());
    // 보이는 서식은 마지막 저장 문단의 것이다. 첫 저장 문단에는 자기 서식을 되돌린다.
    let last_break = (tracking.first_format).and_then(|_| {
        (tracking.items.iter()).rposition(|t| matches!(t.item, TrackedItem::Break(_)))
    });
    if let (Some((shape, style)), true) = (tracking.first_format, last_break.is_some()) {
        cur.header[8..10].copy_from_slice(&shape.to_le_bytes());
        cur.header[10] = style;
    }
    cur.text_record = v.has_text;
    // 보이는 문단의 영역 태그(변경 추적 외)는 저장 축으로 옮긴다: (보이는 위치, 저장 문단, 저장 위치)
    let mut anchors: Vec<(u32, usize, u32)> = vec![(0, 0, 0)];
    let mut hidden_cr = None;
    let mut cursor = 0usize;
    let v_len = v.units.len();
    for (index, t) in tracking.items.iter().enumerate() {
        let mut pos = (t.pos as usize).min(v_len);
        // 어긋난 기록이 8유닛 제어 문자를 가르면 문단 전체를 읽지 못한다. 그 문자 뒤에 둔다.
        if let Some(&slot) = wide[..wide.partition_point(|&slot| slot < pos)].last() {
            if pos < slot + 8 {
                pos = slot + 8;
            }
        }
        if pos > cursor {
            anchors.push((cursor as u32, done.len(), cur.len()));
            cur.append(&v, &v_slots, cursor, pos, false, false);
            cursor = pos;
        }
        match &t.item {
            TrackedItem::Begin { kind, change, .. } => {
                cur.marks.push((true, *kind, *change, cur.len(), false));
            }
            TrackedItem::End {
                kind,
                change,
                paraend,
                ..
            } => {
                cur.marks.push((false, *kind, *change, cur.len(), *paraend));
            }
            TrackedItem::Hidden(fragment) => {
                // 조각 안 영역 표지는 바깥 표지와 짝을 이룰 수 있어 이 저장 문단의 표지로 합친다.
                let mut plain = (**fragment).clone();
                let marks = plain.tracking.take();
                let f = split(render(&plain)?);
                let f_slots = owned_slots(&f.units);
                let offset = cur.len();
                for t in marks.iter().flat_map(|m| m.items.iter()) {
                    match t.item {
                        TrackedItem::Begin { kind, change, .. } => {
                            cur.marks.push((true, kind, change, offset + t.pos, false));
                        }
                        TrackedItem::End {
                            kind,
                            change,
                            paraend,
                            ..
                        } => {
                            let at = offset + t.pos;
                            if kind == DELETE && paraend {
                                hidden_cr = Some((done.len(), at));
                            }
                            cur.marks.push((false, kind, change, at, paraend));
                        }
                        _ => {}
                    }
                }
                cur.mask |= word(&f.header, 4);
                cur.append(&f, &f_slots, 0, f.units.len(), true, true);
                for &(s, e, tag) in &f.ranges {
                    cur.ranges.push((s + offset, e + offset, tag));
                }
            }
            TrackedItem::Break(head) => {
                let mut h = split(render(head)?);
                if last_break == Some(index) {
                    h.header[8..11].copy_from_slice(&v.header[8..11]);
                }
                let next = Stored::new(h.header);
                done.push(std::mem::replace(&mut cur, next));
            }
        }
    }
    // 마지막 조각은 비어 있어도 붙인다 — 글 끝 자리의 글자 모양 항목이 여기서 옮겨진다.
    anchors.push((cursor as u32, done.len(), cur.len()));
    // 숨은 조각이 마지막 저장 문단의 끝 모양까지 가져온 경우에만 중복을 피한다.
    // 보이는 삭제 표시 뒤에는 본문의 문단 끝 글자 모양을 그대로 남겨야 한다.
    let hidden_end = cursor == v_len && hidden_cr == Some((done.len(), cur.len()));
    if !hidden_end {
        cur.append(&v, &v_slots, cursor, v_len, false, true);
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

    // 숨은 문단 끝으로 이은 문단의 공유 줄은 한컴처럼 첫 저장 문단에 저장 축 위치로 되돌린다
    // (devel `JoinedRows`의 역). 그 모양이 아니면 나눈 문단의 줄은 쓰지 않는다.
    let line_segs = match &v.line_segs {
        // 삭제한 문단 끝만 뒤의 끝 표지로 바뀌고 보이는 글의 축은 그대로인 경우다.
        // 이때 첫 저장 문단의 줄도 원래 글자 위치를 그대로 가리킨다.
        Some(segs)
            if done.len() > 1
                && done[0].units.len() == v_len
                && tracking
                    .items
                    .iter()
                    .find(|t| matches!(t.item, TrackedItem::Break(_)))
                    .is_some_and(|t| t.pos as usize == v_len)
                && done[0].marks.iter().any(|&(begin, kind, _, pos, end)| {
                    !begin && kind == DELETE && end && pos as usize == v_len
                })
                && segs
                    .data
                    .chunks_exact(36)
                    .all(|row| word(row, 0) as usize <= v_len) =>
        {
            Some(segs.clone())
        }
        Some(segs) if restructured => {
            let mut starts = vec![0u32];
            for stored in &done {
                // 손상된 입력에서도 넘치지 않게 포화 덧셈을 쓴다(디버그 빌드 패닉 방지).
                starts.push(
                    starts[starts.len() - 1]
                        .saturating_add(stored.len())
                        .saturating_add(1),
                );
            }
            let mut segs = segs.clone();
            // 첫 줄은 숨은 글로 시작해도 저장 축 0이다(devel은 첫 줄만 숨은 자리를 허용한다).
            for row in segs.data.chunks_exact_mut(36).skip(1) {
                let (index, at) = map(word(row, 0));
                row[..4].copy_from_slice(&starts[index].saturating_add(at).to_le_bytes());
            }
            (done.len() > 1
                && done.iter().all(|stored| stored.controls.is_empty())
                && JoinedRows::shared_shape(&segs.data, starts[1] as usize))
            .then_some(segs)
        }
        segs if !restructured => segs.clone(),
        _ => None,
    };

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
        out.extend(stored.finish(
            level,
            last && i + 1 == count,
            merged_after[i],
            segs,
            carried,
        ));
        if i == 0 {
            // 보이는 문단의 알 수 없는 직속 레코드는 첫 저장 문단에 둔다.
            out.splice(first + 1..first + 1, v.others.iter().cloned());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_paragraph_deletion_keeps_the_end_character_shape() {
        use crate::model::track_change::TrackedAt;

        for text in ["", "유지"] {
            let mut visible = Stored::new(vec![0; 24]);
            visible.text_record = !text.is_empty();
            visible.units.extend(text.encode_utf16());
            let pos = visible.len();
            if pos != 0 {
                visible.shape(0, 0);
            }
            visible.shape(pos, 5);
            let expected = visible.shapes.clone();
            let records = visible.finish(0, false, false, None, &mut Vec::new());
            let tracking = ParagraphTracking {
                items: vec![
                    TrackedAt {
                        pos,
                        item: TrackedItem::Begin {
                            kind: DELETE,
                            change: 1,
                            mark: 1,
                        },
                    },
                    TrackedAt {
                        pos,
                        item: TrackedItem::End {
                            kind: DELETE,
                            change: 1,
                            mark: 1,
                            paraend: true,
                        },
                    },
                ],
                ..Default::default()
            };
            let saved = unproject::<()>(
                records,
                &tracking,
                false,
                &mut Vec::new(),
                |_| unreachable!(),
            )
            .unwrap();
            let restored = split(saved);
            assert_eq!(restored.units, text.encode_utf16().collect::<Vec<_>>());
            assert_eq!(restored.shapes, expected, "{text:?}");
        }
    }

    #[test]
    fn inferred_hwp_paragraph_deletion_requires_no_explicit_boundary() {
        for (next_merged, explicit, expected) in
            [(false, false, 2), (true, false, 3), (true, true, 2)]
        {
            let mut stored = Stored::new(vec![0; 24]);
            stored.units.extend([0xd558, 0xb098]);
            stored
                .marks
                .extend([(true, DELETE, 1, 1, false), (false, DELETE, 1, 2, false)]);
            if explicit {
                stored
                    .marks
                    .extend([(true, DELETE, 2, 2, false), (false, DELETE, 2, 2, true)]);
            }
            let records = stored.finish(0, false, next_merged, None, &mut Vec::new());
            let ranges = &records
                .iter()
                .find(|r| r.tag_id == tags::HWPTAG_PARA_RANGE_TAG)
                .unwrap()
                .data;
            assert_eq!(ranges.len(), if explicit { 24 } else { 12 });
            assert_eq!((word(ranges, 0), word(ranges, 4)), (1, expected));
            if explicit {
                assert_eq!((word(ranges, 12), word(ranges, 16)), (2, 3));
            }
        }
    }
}
