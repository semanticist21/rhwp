//! 문단 스트림의 자리 순서.
//!
//! 필드 끝·다단락 필드 끝·제목 차례 표시는 스트림 위치를 스스로 지니고, 컨트롤은 남은 8유닛 자리를
//! `controls` 차례대로 채운다. 저장기와 편집이 이 순서 하나를 함께 쓴다.

use super::{FieldRange, Paragraph, CTRL_CHAR_CODE_UNITS};
use crate::model::control::{Control, Field};

/// 글자가 아닌 8유닛 자리의 주인.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StreamSlot {
    /// `controls` 번호
    Control(usize),
    /// `field_ranges` 번호의 끝 표지
    FieldEnd(usize),
    /// `orphan_field_ends` 번호
    OrphanEnd(usize),
    /// `title_marks` 번호
    TitleMark(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StreamEntry {
    /// 자리가 시작하는 스트림 위치. 자리를 차지하지 않는 컨트롤은 놓인 곳의 위치다.
    pub pos: u32,
    /// 이 자리가 앞에 놓인 글자 번호. 글자가 그 컨트롤의 자리표면 그 글자다.
    pub char_idx: usize,
    pub slot: StreamSlot,
    /// `char_idx` 글자가 이 컨트롤의 자리표다. 글자는 따로 쓰지 않는다.
    pub owns_char: bool,
}

/// 저장된 위치가 글자 위치와 맞지 않는 곳.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StreamFault {
    /// 주인 없는 자리 (위치, 폭)
    Hole(u32, u32),
    /// 글자나 다른 자리와 겹친 표지의 위치
    Overlap(u32),
    /// 들어갈 자리가 없는 컨트롤 번호
    NoRoom(usize),
}

impl Paragraph {
    /// 위치를 지닌 표지를 스트림 순서로.
    fn stream_marks(&self) -> Vec<(u32, StreamSlot)> {
        let mut marks: Vec<_> = (self.field_ranges.iter().enumerate())
            .map(|(i, r)| (r.end_pos, StreamSlot::FieldEnd(i)))
            .chain(
                (self.orphan_field_ends.iter().enumerate())
                    .map(|(i, e)| (e.pos, StreamSlot::OrphanEnd(i))),
            )
            .chain(
                (self.title_marks.iter().enumerate())
                    .map(|(i, m)| (m.pos, StreamSlot::TitleMark(i))),
            )
            .collect();
        marks.sort_by_key(|&(pos, _)| pos);
        marks
    }

    /// 글자가 아닌 자리를 스트림 순서로 모두 돌려준다. 맞지 않는 곳은 `faults`에 적는다.
    pub(crate) fn stream_slots(&self, faults: &mut Vec<StreamFault>) -> Vec<StreamEntry> {
        self.stream_walk(faults).0
    }

    /// 스트림 순서의 자리들과 문단 끝 표지 앞까지의 폭.
    fn stream_walk(&self, faults: &mut Vec<StreamFault>) -> (Vec<StreamEntry>, u32) {
        const WIDTH: u32 = CTRL_CHAR_CODE_UNITS;
        let chars: Vec<char> = self.text.chars().collect();
        let marks = self.stream_marks();
        let mut marks = marks.into_iter().peekable();
        let mut out = Vec::with_capacity(self.controls.len() + marks.len());
        let (mut cursor, mut next_control) = (0u32, 0usize);
        // HWP3는 개체 자리를 열지 않고 표식 글자만 1유닛으로 적기도 한다.
        let gapless = (self.char_offsets.iter().zip(&chars))
            .try_fold(0, |at, (&offset, &ch)| {
                (offset == at).then_some(at + Self::char_stream_len(ch))
            })
            .is_some();
        for char_idx in 0..=chars.len() {
            // 위치를 모르는 글자는 앞 글자에 이어 놓는다.
            let limit = (char_idx < chars.len())
                .then(|| self.char_offsets.get(char_idx).copied().unwrap_or(cursor));
            self.fill_gap(
                (char_idx, limit),
                (&mut cursor, &mut next_control),
                &mut marks,
                &mut out,
                faults,
            );
            let (Some(&ch), Some(offset)) = (chars.get(char_idx), limit) else {
                continue;
            };
            // 자리표 글자는 8유닛을 통째로 쓴다. 다음 글자까지의 거리로 가린다. 마지막 글자는 거리를 잴 수 없지만
            // 두 파서 모두 자동 번호마다 자리표를 남기므로, 아직 놓지 못한 번호가 있으면 그 자리표다.
            let next = self.char_offsets.get(char_idx + 1).copied();
            let whole =
                next.is_none_or(|next| next > offset && (next - offset).is_multiple_of(WIDTH));
            let owns = match self.controls.get(next_control) {
                Some(_) if ch == '\u{FFFC}' => whole || gapless,
                Some(Control::AutoNumber(_)) => ch == ' ' && whole,
                Some(Control::NewNumber(_)) => ch == ' ' && whole && next.is_some(),
                _ => false,
            };
            if owns {
                out.push(StreamEntry {
                    pos: offset,
                    char_idx,
                    slot: StreamSlot::Control(next_control),
                    owns_char: true,
                });
                next_control += 1;
                cursor = offset + if whole { WIDTH } else { 1 };
            } else {
                cursor = offset + Self::char_stream_len(ch);
            }
        }
        if cursor + 1 < self.char_count {
            faults.push(StreamFault::Hole(cursor, self.char_count - 1 - cursor));
        }
        (out, cursor)
    }

    /// `char_idx` 글자 앞 틈에 표지와 컨트롤을 차례대로 놓는다. `limit`은 그 글자의 위치이고, 문단 끝이면 없어서 남은 표지와
    /// 컨트롤이 모두 끝날 때까지 채운다.
    fn fill_gap(
        &self,
        (char_idx, limit): (usize, Option<u32>),
        (cursor, next_control): (&mut u32, &mut usize),
        marks: &mut std::iter::Peekable<std::vec::IntoIter<(u32, StreamSlot)>>,
        out: &mut Vec<StreamEntry>,
        faults: &mut Vec<StreamFault>,
    ) {
        const WIDTH: u32 = CTRL_CHAR_CODE_UNITS;
        loop {
            let mark = marks
                .peek()
                .map(|&(pos, _)| pos)
                .filter(|&pos| limit.is_none_or(|limit| pos < limit));
            if let Some(pos) = mark.filter(|&pos| pos <= *cursor) {
                if pos < *cursor {
                    faults.push(StreamFault::Overlap(pos));
                }
                let (_, slot) = marks.next().unwrap();
                out.push(StreamEntry {
                    pos: *cursor,
                    char_idx,
                    slot,
                    owns_char: false,
                });
                *cursor += WIDTH;
                continue;
            }
            let stop = mark.or(limit);
            let room = stop.is_none_or(|stop| *cursor + WIDTH <= stop);
            match self.controls.get(*next_control) {
                Some(control) if room => {
                    // 저장본에 자리가 없는 컨트롤은 놓인 곳만 가지고 폭은 쓰지 않는다.
                    let width = u32::from(control.occupies_ctrl_char_slot()) * WIDTH;
                    if stop.is_none() && *cursor + WIDTH >= self.char_count.max(1) {
                        faults.push(StreamFault::NoRoom(*next_control));
                    }
                    out.push(StreamEntry {
                        pos: *cursor,
                        char_idx,
                        slot: StreamSlot::Control(*next_control),
                        owns_char: false,
                    });
                    *next_control += 1;
                    *cursor += width;
                }
                _ => {
                    let Some(stop) = stop else { break };
                    if stop > *cursor {
                        faults.push(StreamFault::Hole(*cursor, stop - *cursor));
                        *cursor = stop;
                    }
                    if mark.is_none() {
                        break;
                    }
                }
            }
        }
    }

    /// 제어마다, 마지막 글자 뒤에서 그 제어보다 앞에 놓이는 `controls[]` 밖 8유닛 슬롯의 수. `first`는 글이 끝난 뒤 처음
    /// 놓이는 컨트롤이고 `text_end`는 글이 끝나는 위치다. 줄마다 부르므로 글자를 훑지 않는다.
    ///
    /// 누름틀 끝·다단락 누름틀 끝·제목 차례 표시는 CTRL_HEADER 없이 원시 스트림의 8유닛을 차지한다.
    /// 한/글이 저장한 줄 시작(`LineSeg::text_start`)도 이 슬롯을 센 값이다.
    pub(crate) fn trailing_auxiliary_slots(&self, first: usize, text_end: u32) -> Vec<u32> {
        let mut before = vec![0; self.controls.len()];
        let mut marks = self.stream_marks();
        // 마지막 글자보다 앞에 놓인 표지는 글 사이에서 이미 놓였다.
        let last = self.char_offsets.last().copied().unwrap_or(0);
        marks.retain(|&(pos, _)| pos >= last);
        if before.is_empty() || marks.is_empty() {
            return before;
        }
        let (mut cursor, mut next_control) = (text_end, first);
        let mut slots = Vec::with_capacity(self.controls.len() + marks.len());
        self.fill_gap(
            (0, None),
            (&mut cursor, &mut next_control),
            &mut marks.into_iter().peekable(),
            &mut slots,
            &mut Vec::new(),
        );
        let mut seen = 0;
        for entry in slots {
            match entry.slot {
                StreamSlot::Control(index) => before[index] = seen,
                _ => seen += 1,
            }
        }
        before
    }

    /// 글과 컨트롤이 실제로 차지하는 저장 폭. 문단 끝 표지는 세지 않는다.
    pub(crate) fn stream_len(&self) -> u32 {
        self.stream_walk(&mut Vec::new()).1
    }

    /// `at` 글자 바로 앞 틈의 자리들. 글자 자신이 자리표인 컨트롤은 들지 않는다.
    pub(super) fn stream_gap(&self, at: usize) -> Vec<StreamEntry> {
        let mut slots = self.stream_slots(&mut Vec::new());
        slots.retain(|entry| entry.char_idx == at && !entry.owns_char);
        slots
    }

    /// `at` 글자 앞 틈이 끝나는 위치. 글 끝이면 문단 끝 표지 앞이다.
    pub(crate) fn gap_end(&self, at: usize) -> u32 {
        (self.char_offsets.get(at).copied()).unwrap_or_else(|| self.stream_len())
    }

    /// `at` 글자 앞 틈이 시작하는 위치. 앞 글자가 끝난 바로 뒤다.
    pub(crate) fn gap_start(&self, at: usize) -> u32 {
        (self.stream_gap(at).first()).map_or_else(|| self.gap_end(at), |entry| entry.pos)
    }

    /// 이 문단에서 닫힌 필드의 시작과 끝 표지 위치.
    pub(crate) fn field_marks(&self, range: &FieldRange) -> Option<[u32; 2]> {
        let slots = self.stream_slots(&mut Vec::new());
        let begin = (slots.iter())
            .find(|entry| entry.slot == StreamSlot::Control(range.control_idx))?
            .pos;
        Some([begin, range.end_pos])
    }

    /// `at` 글자 앞까지 놓인 컨트롤 수. 글자 자신이 자리표인 컨트롤은 세지 않는다.
    pub(crate) fn controls_through(&self, at: usize) -> usize {
        (self.stream_slots(&mut Vec::new()).iter())
            .take_while(|entry| entry.char_idx < at || (entry.char_idx == at && !entry.owns_char))
            .filter(|entry| matches!(entry.slot, StreamSlot::Control(_)))
            .count()
    }

    /// 컨트롤 번호 `begin`으로 여는 필드를 `pos`에서 닫을 때의 위치. 거기서 이어 닫히는 안쪽 필드는 먼저 닫는다.
    pub(crate) fn closing_pos(&self, begin: usize, pos: u32) -> u32 {
        let mut pos = pos;
        for entry in self.stream_slots(&mut Vec::new()) {
            let inner = matches!(entry.slot, StreamSlot::FieldEnd(i) if self.field_ranges[i].control_idx >= begin);
            if entry.pos == pos && inner {
                pos += CTRL_CHAR_CODE_UNITS;
            }
        }
        pos
    }

    /// 필드의 시작 표지를 `begin`에, 끝 표지를 `end`에 넣는다. 두 위치는 넣기 전 스트림의 것이고 시작 컨트롤은
    /// `controls[control_idx]`가 된다.
    pub(crate) fn insert_field(&mut self, control_idx: usize, begin: u32, end: u32, field: Field) {
        self.shift_field_controls_for_insert(control_idx);
        self.open_field_begin(begin, &field);
        let end_pos = end + CTRL_CHAR_CODE_UNITS;
        self.open_field_end(end_pos);
        self.align_ctrl_data_records();
        self.controls.insert(control_idx, Control::Field(field));
        self.ctrl_data_records.insert(control_idx, None);
        self.field_ranges.push(FieldRange {
            control_idx,
            end_pos,
            ..Default::default()
        });
        self.field_ranges.sort_by_key(|range| range.end_pos);
        self.settle_marks();
        self.char_count = self.stream_len() + 1;
        self.has_para_text = true;
        self.invalidate_layout_inputs();
    }

    /// 스트림에서 필드 끝 표지보다 앞에 놓인 컨트롤 수.
    pub(crate) fn controls_before(&self, end: StreamSlot) -> usize {
        (self.stream_slots(&mut Vec::new()).iter())
            .take_while(|entry| entry.slot != end)
            .filter(|entry| matches!(entry.slot, StreamSlot::Control(_)))
            .count()
    }

    /// 필드가 시작 표지와 끝 표지 사이에 품은 컨트롤 번호.
    pub fn controls_within(&self, range: usize) -> std::ops::Range<usize> {
        let start = self.field_ranges[range].control_idx + 1;
        start..self.controls_before(StreamSlot::FieldEnd(range)).max(start)
    }

    /// 표지의 글자 번호를 위치에서 다시 계산한다. 위치가 원본이고 글자 번호는 그 계산 결과다.
    pub(crate) fn settle_marks(&mut self) {
        if self.field_ranges.is_empty()
            && self.orphan_field_ends.is_empty()
            && self.title_marks.is_empty()
        {
            return;
        }
        let (ranges, ends, marks) = self.settled_marks();
        for (range, (start, end)) in self.field_ranges.iter_mut().zip(ranges) {
            (range.start_char_idx, range.end_char_idx) = (start, end);
        }
        for (end, at) in self.orphan_field_ends.iter_mut().zip(ends) {
            end.char_idx = at;
        }
        for (mark, at) in self.title_marks.iter_mut().zip(marks) {
            mark.char_idx = at;
        }
    }

    /// 위치에서 계산한 글자 번호: 필드의 (시작, 끝), 다단락 필드 끝, 제목 차례 표시.
    fn settled_marks(&self) -> (Vec<(usize, usize)>, Vec<usize>, Vec<usize>) {
        let mut starts = vec![0; self.controls.len()];
        let mut ranges = vec![(0, 0); self.field_ranges.len()];
        let mut ends = vec![0; self.orphan_field_ends.len()];
        let mut marks = vec![0; self.title_marks.len()];
        for entry in self.stream_slots(&mut Vec::new()) {
            let at = entry.char_idx;
            match entry.slot {
                StreamSlot::Control(i) => starts[i] = at,
                StreamSlot::FieldEnd(i) => ranges[i].1 = at,
                StreamSlot::OrphanEnd(i) => ends[i] = at,
                StreamSlot::TitleMark(i) => marks[i] = at,
            }
        }
        for (found, range) in ranges.iter_mut().zip(&self.field_ranges) {
            found.0 = (starts.get(range.control_idx).copied()).unwrap_or(range.start_char_idx);
        }
        (ranges, ends, marks)
    }

    /// `pos`에 `width`유닛을 연다. 그 위치에서 시작하던 글자와 자리, 같은 좌표를 쓰는 정보가 모두 뒤로 밀린다.
    pub(crate) fn open_stream(&mut self, pos: u32, width: u32) {
        self.shift_format_positions(pos, width);
        if let Some(tracking) = &mut self.tracking {
            tracking.insert(pos, width);
        }
    }

    /// `pos`에 `field`의 시작 표지 자리를 연다.
    pub(crate) fn open_field_begin(&mut self, pos: u32, field: &Field) {
        if !field.is_memo() {
            return self.open_stream(pos, CTRL_CHAR_CODE_UNITS);
        }
        self.shift_format_positions(pos, CTRL_CHAR_CODE_UNITS);
        if let Some(tracking) = &mut self.tracking {
            tracking.insert_memo_begin(pos, CTRL_CHAR_CODE_UNITS);
        }
    }

    /// `pos`에 필드의 끝 표지 자리를 연다.
    pub(crate) fn open_field_end(&mut self, pos: u32) {
        self.shift_format_positions(pos, CTRL_CHAR_CODE_UNITS);
        if let Some(tracking) = &mut self.tracking {
            tracking.insert_field_end(pos, CTRL_CHAR_CODE_UNITS);
        }
    }

    /// 글자와 표지의 스트림 위치마다 `f`를 부른다. 글자만 옮기면 표지가 다른 글자로 넘어간다.
    pub(crate) fn each_stream_pos(&mut self, mut f: impl FnMut(&mut u32)) {
        self.char_offsets.iter_mut().for_each(&mut f);
        self.each_mark_pos(f);
    }

    /// 스트림 위치를 지닌 표지마다 `f`를 부른다.
    pub(crate) fn each_mark_pos(&mut self, mut f: impl FnMut(&mut u32)) {
        self.field_ranges.iter_mut().for_each(|r| f(&mut r.end_pos));
        (self.orphan_field_ends.iter_mut()).for_each(|end| f(&mut end.pos));
        self.title_marks.iter_mut().for_each(|m| f(&mut m.pos));
    }

    /// 새 컨트롤이 `controls[control_idx]`로 들어갈 때 열어야 할 위치. 지금 그 번호인 컨트롤이 같은 틈에 있으면
    /// 그 바로 앞이고, 없으면 틈의 끝이다.
    pub(crate) fn control_insert_pos(&self, control_idx: usize, char_offset: usize) -> u32 {
        let at = char_offset.min(self.char_offsets.len());
        (self.stream_slots(&mut Vec::new()).iter())
            .find(|e| e.slot == StreamSlot::Control(control_idx) && e.char_idx == at)
            .map_or_else(|| self.gap_end(at), |e| e.pos)
    }

    /// 위치가 없는 문단(HWP3, 새로 만든 문단)의 표지에 위치를 한 번 정해 준다. 글자 번호와 컨트롤 차례만 아는
    /// 상태에서, 틈마다 앞에서 연 필드의 끝, 다단락 필드 끝, 제목 차례 표시, 컨트롤(빈 필드는 곧바로 닫는다)
    /// 순서로 놓는다. 틈의 폭은 부르기 전에 자리 수와 맞아 있어야 한다.
    pub(crate) fn seat_marks(&mut self) {
        self.seat_marks_in(&[]);
    }

    /// [`Self::seat_marks`]와 같고, 같은 틈의 자리는 `order`의 순서를 따른다. 이미 위치가 있던 문단에서 자리를 빼거나 더해
    /// 다시 놓을 때 쓴다. `order`에 없는 자리는 앞에 둔다.
    pub(crate) fn seat_marks_in(&mut self, order: &[StreamSlot]) {
        if self.field_ranges.is_empty()
            && self.orphan_field_ends.is_empty()
            && self.title_marks.is_empty()
        {
            return;
        }
        let empty = |r: &FieldRange| r.start_char_idx == r.end_char_idx;
        // (글자 번호, 차례, 자리). 차례는 컨트롤 앞의 표지가 0..3, 컨트롤 `ci`가 3 + 2ci, 그 빈 필드의 끝이 다음이다.
        let mut seats: Vec<(usize, usize, StreamSlot)> = Vec::new();
        let mut ranges: Vec<_> = (0..self.field_ranges.len()).collect();
        ranges.sort_by_key(|&i| std::cmp::Reverse(self.field_ranges[i].control_idx));
        for i in ranges {
            let range = &self.field_ranges[i];
            let rank = if empty(range) {
                4 + 2 * range.control_idx
            } else {
                0
            };
            seats.push((range.end_char_idx, rank, StreamSlot::FieldEnd(i)));
        }
        for (i, end) in self.orphan_field_ends.iter().enumerate() {
            seats.push((end.char_idx, 1, StreamSlot::OrphanEnd(i)));
        }
        for (i, mark) in self.title_marks.iter().enumerate() {
            seats.push((mark.char_idx, 2, StreamSlot::TitleMark(i)));
        }
        let chars: Vec<char> = self.text.chars().collect();
        let mut positions = self.slot_positions();
        for range in &self.field_ranges {
            if let Some(at) = positions.get_mut(range.control_idx) {
                *at = range.start_char_idx;
            }
        }
        for (ci, &at) in positions.iter().enumerate() {
            if !self.control_owns_char(ci, at, &chars, &self.char_offsets) {
                seats.push((at, 3 + 2 * ci, StreamSlot::Control(ci)));
            }
        }
        seats.sort_by_key(|&(at, rank, slot)| (at, order.iter().position(|&s| s == slot), rank));
        let (mut gap, mut pos) = (usize::MAX, 0);
        for (at, _, slot) in seats {
            let at = at.min(chars.len());
            if at != gap {
                gap = at;
                pos = at.checked_sub(1).map_or(0, |prev| {
                    let start = self.char_offsets.get(prev).copied().unwrap_or(0);
                    let owned = (positions.iter().enumerate()).any(|(ci, &at)| {
                        at == prev && self.control_owns_char(ci, prev, &chars, &self.char_offsets)
                    });
                    start
                        + if owned {
                            CTRL_CHAR_CODE_UNITS
                        } else {
                            Self::char_stream_len(chars[prev])
                        }
                });
            }
            match slot {
                StreamSlot::Control(_) => {}
                StreamSlot::FieldEnd(i) => self.field_ranges[i].end_pos = pos,
                StreamSlot::OrphanEnd(i) => self.orphan_field_ends[i].pos = pos,
                StreamSlot::TitleMark(i) => self.title_marks[i].pos = pos,
            }
            pos += CTRL_CHAR_CODE_UNITS;
        }
    }

    /// 표지의 위치와 글자 번호가 서로 맞고 임자 없는 자리가 없는가. 편집이 글자 위치를 손으로 옮기고 표지를 빠뜨리거나
    /// 뺀 컨트롤의 자리를 남기면 여기서 드러난다.
    pub(crate) fn stream_disagreement(&self) -> Option<String> {
        if self.field_ranges.is_empty()
            && self.orphan_field_ends.is_empty()
            && self.title_marks.is_empty()
        {
            return None;
        }
        let mut faults = Vec::new();
        self.stream_slots(&mut faults);
        if let Some(fault) = (faults.iter()).find(|f| !matches!(f, StreamFault::NoRoom(_))) {
            return Some(format!("{fault:?}: {:?}", self.stream_marks()));
        }
        let ranges = self.field_ranges.iter();
        let ends = self.orphan_field_ends.iter();
        let kept = (
            (ranges.map(|r| (r.start_char_idx, r.end_char_idx))).collect(),
            ends.map(|e| e.char_idx).collect(),
            (self.title_marks.iter().map(|m| m.char_idx)).collect(),
        );
        let expected = self.settled_marks();
        (kept != expected).then(|| format!("글자 번호 {kept:?}, 위치로는 {expected:?}"))
    }
}

/// 테스트에서 스트림 차례를 글로 적고 읽는다. `(`·`)`와 `[`·`]`는 링크 둘의 시작과 끝, `N`은 각주, `Q`는 글자처럼 놓인
/// 수식, `S`는 숨은 설명, `D`는 단 정의, `T`는 제목 차례 표시, `P`는 떠 있는 도형이고 나머지는 글자다.
#[cfg(test)]
impl Paragraph {
    pub(crate) fn spelled(spec: &str) -> Self {
        use super::TitleMark;
        use crate::model::control::{Equation, FieldType};
        let mut p = Self::new_empty();
        let (mut pos, mut opened) = (0, [0; 3]);
        for ch in spec.chars() {
            let mut field = |id: u32| {
                opened[id as usize] = p.controls.len();
                Control::Field(Field {
                    field_type: FieldType::Hyperlink,
                    ctrl_id: crate::parser::tags::FIELD_HYPERLINK,
                    field_id: id,
                    ..Default::default()
                })
            };
            let control = match ch {
                '(' => field(1),
                '[' => field(2),
                'N' => Control::Footnote(Default::default()),
                'Q' => {
                    let mut equation = Equation::default();
                    equation.common.treat_as_char = true;
                    Control::Equation(Box::new(equation))
                }
                'S' => Control::HiddenComment(Default::default()),
                'D' => Control::ColumnDef(Default::default()),
                'P' => Control::Shape(Box::new(crate::model::shape::ShapeObject::Rectangle(
                    Default::default(),
                ))),
                ')' | ']' | 'T' => {
                    if ch == 'T' {
                        p.title_marks.push(TitleMark {
                            pos,
                            ..Default::default()
                        });
                    } else {
                        p.field_ranges.push(FieldRange {
                            control_idx: opened[if ch == ')' { 1 } else { 2 }],
                            end_pos: pos,
                            ..Default::default()
                        });
                    }
                    pos += CTRL_CHAR_CODE_UNITS;
                    continue;
                }
                _ => {
                    p.text.push(ch);
                    p.char_offsets.push(pos);
                    pos += Self::char_stream_len(ch);
                    continue;
                }
            };
            p.controls.push(control);
            pos += CTRL_CHAR_CODE_UNITS;
        }
        p.char_count = pos + 1;
        p.settle_marks();
        assert_eq!(p.spell(), spec);
        p
    }

    /// 스트림을 차례대로 적는다. 표지의 위치와 글자 번호가 어긋난 문단이면 멈춘다.
    pub(crate) fn spell(&self) -> String {
        assert_eq!(self.stream_disagreement(), None);
        let slots = self.stream_slots(&mut Vec::new());
        let link = |control: usize, marks: [char; 2]| match &self.controls[control] {
            Control::Field(field) => marks[field.field_id as usize - 1],
            other => panic!("{other:?}"),
        };
        let mut slots = slots.iter().peekable();
        let mut out = String::new();
        for at in 0..=self.text.chars().count() {
            while let Some(entry) = slots.next_if(|entry| entry.char_idx == at) {
                out.push(match entry.slot {
                    StreamSlot::FieldEnd(i) => link(self.field_ranges[i].control_idx, [')', ']']),
                    StreamSlot::OrphanEnd(_) => 'O',
                    StreamSlot::TitleMark(_) => 'T',
                    StreamSlot::Control(i) => match &self.controls[i] {
                        Control::Field(_) => link(i, ['(', '[']),
                        Control::Footnote(_) => 'N',
                        Control::Equation(_) => 'Q',
                        Control::HiddenComment(_) => 'S',
                        Control::ColumnDef(_) => 'D',
                        Control::Shape(_) => 'P',
                        other => panic!("{other:?}"),
                    },
                });
            }
            out.extend(self.text.chars().nth(at));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 문단 맨 앞의 단 정의를 떼면 글이 없는 문단에서도 뒤 표지가 모두 그만큼 당겨진다.
    #[test]
    fn detaching_leading_definitions_closes_their_slots() {
        for (from, to) in [
            ("DD()", "()"),
            ("D()S", "()S"),
            ("DT(Q)", "T(Q)"),
            ("DD(가)나", "(가)나"),
            ("D(가D나)", "(가D나)"),
        ] {
            let mut p = Paragraph::spelled(from);
            p.remove_leading_column_definitions();
            assert_eq!(p.spell(), to, "{from}");
            assert_eq!(p.char_count, p.stream_len() + 1, "{from}");
        }
    }

    /// 손상된 파일은 필드 범위만 있고 그 컨트롤이 없을 수 있다. 그런 문단도 어디서든 나눌 수 있고 글을 잃지 않는다.
    /// 글이 끝난 뒤의 개체 자리는 글자를 훑지 않고 세지만, 스트림을 처음부터 훑은 자리와 같다.
    #[test]
    fn control_positions_behind_the_text_follow_the_stream() {
        fn orders(left: &str, made: String, out: &mut Vec<String>) {
            if left.is_empty() {
                out.push(made);
                return;
            }
            for (at, ch) in left.char_indices() {
                let rest = format!("{}{}", &left[..at], &left[at + ch.len_utf8()..]);
                orders(&rest, format!("{made}{ch}"), out);
            }
        }
        let mut seen = 0;
        for (head, tail) in [
            ("(가나", ")NQST"),
            ("(가\t", ")NSP"),
            ("(가)N나[다", "]NQT"),
            ("T가N나", "()QT"),
            ("", "()NQT"),
        ] {
            let mut specs = Vec::new();
            orders(tail, head.to_string(), &mut specs);
            specs.retain(|spec| spec.find('(') < spec.find(')'));
            for spec in specs {
                let p = Paragraph::spelled(&spec);
                let positions = p.control_source_positions();
                for entry in p.stream_slots(&mut Vec::new()) {
                    if let StreamSlot::Control(index) = entry.slot {
                        assert_eq!(positions[index].utf16, entry.pos, "{spec:?} {index}");
                    }
                }
                seen += 1;
            }
        }
        assert_eq!(seen, 120 + 24 + 24 + 12 + 60);
    }

    #[test]
    fn a_range_without_its_control_can_be_split_anywhere() {
        for text_first in [true, false] {
            for at in 0..=4 {
                let mut p = Paragraph::spelled(if text_first {
                    "가(나다)라"
                } else {
                    "(가나다)라"
                });
                p.controls.clear();
                p.ctrl_data_records.clear();
                let next = p.split_at(at);
                assert_eq!(format!("{}{}", p.text, next.text), "가나다라", "{at}");
                assert_eq!(p.field_ranges.len() + next.field_ranges.len(), 1, "{at}");
            }
        }
    }
    use crate::model::document::Document;
    use crate::model::track_change::TrackedItem;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect(&path, out);
            } else if path.extension().is_some_and(|e| {
                ["hwp", "hwpx"].contains(&e.to_string_lossy().to_lowercase().as_str())
            }) {
                out.push(path);
            }
        }
    }

    /// 글자 사이에 놓인 자리의 순서. 글자는 번호로만 적고, 저장할 때 개체로 바뀌는 HWP3 자리표는 세지 않는다. HWP3
    /// 하이퍼링크는 저장본처럼 시작과 끝 표지로 적는다.
    fn order(p: &Paragraph, faults: &mut Vec<StreamFault>) -> String {
        let mut out = String::new();
        let field = |c: &Control| matches!(c, Control::Field(_) | Control::Hyperlink(_));
        for entry in p.stream_slots(faults) {
            let slot = match entry.slot {
                StreamSlot::Control(i) => match &p.controls[i] {
                    Control::SectionDef(_) => "S".into(),
                    Control::ColumnDef(_) => "D".into(),
                    Control::PageNumberPos(_) => "N".into(),
                    other if field(other) => "F".into(),
                    other => {
                        format!("{:?}", std::mem::discriminant(other)).replace("Discriminant", "C")
                    }
                },
                StreamSlot::FieldEnd(i) => {
                    let begin = (p.controls[..p.field_ranges[i].control_idx].iter())
                        .filter(|c| field(c))
                        .count();
                    format!("E{begin}")
                }
                StreamSlot::OrphanEnd(_) => "O".into(),
                StreamSlot::TitleMark(i) => format!("T{}", u8::from(p.title_marks[i].ignore)),
            };
            let before = p.text.chars().take(entry.char_idx);
            let at = before.filter(|&c| c != '\u{fffc}').count();
            out += &format!("{at}:{slot} ");
            if let StreamSlot::Control(i) = entry.slot {
                if matches!(p.controls[i], Control::Hyperlink(_)) {
                    let begin = p.controls[..i].iter().filter(|c| field(c)).count();
                    out += &format!("{at}:E{begin} ");
                }
            }
        }
        out
    }

    /// 두 저장기가 한컴에 맞춰 구역 정의 바로 뒤로 옮기는 단 정의(`with_adjoined_column_def`)를 원본에서도 옮긴다.
    fn adjoin(line: &mut String) {
        let mut slots: Vec<&str> = line.split_whitespace().collect();
        let find = |from: usize, kind: &str| {
            let at = slots[from..].iter().position(|slot| slot.ends_with(kind));
            at.map(|at| from + at)
        };
        let Some(section) = find(0, ":S") else { return };
        let Some(column) = find(section, ":D").filter(|&at| slots[at] == "0:D") else {
            return;
        };
        let between = &mut slots[section + 1..=column];
        if !between.iter().any(|slot| slot.contains(":F")) {
            between.rotate_right(1);
            *line = slots.join(" ") + " ";
        }
    }

    /// HWPX에서는 구역 머리 앞의 제목 차례 표시를 두 정의 뒤에 쓴다. 표시가 맨 앞에 온 HWP를 한컴 2024가 HWPX로 저장한
    /// 차례다.
    fn marks_behind_head(line: &str) -> String {
        let mut slots: Vec<&str> = line.split_whitespace().collect();
        let mark = |slot: &&str| slot.starts_with("0:T");
        let head = (slots.iter())
            .take_while(|slot| mark(slot) || ["0:S", "0:D"].contains(slot))
            .count();
        if slots[..head].contains(&"0:S") {
            slots[..head].sort_by_key(mark);
        }
        slots.iter().map(|slot| format!("{slot} ")).collect()
    }

    fn orders(doc: &Document, faults: &mut Vec<(usize, StreamFault)>) -> Vec<String> {
        fn add(list: &[Paragraph], out: &mut Vec<String>, faults: &mut Vec<(usize, StreamFault)>) {
            crate::document_core::hyperlink::walk_paragraphs(list, &mut |p| {
                let mut found = Vec::new();
                out.push(order(p, &mut found));
                faults.extend(found.into_iter().map(|f| (out.len() - 1, f)));
                for entry in p.tracking.iter().flat_map(|t| &t.items) {
                    if let TrackedItem::Hidden(f) | TrackedItem::Break(f) = &entry.item {
                        add(std::slice::from_ref(f.as_ref()), out, faults);
                    }
                }
            });
        }
        let mut out = Vec::new();
        for section in &doc.sections {
            let first = out.len();
            add(&section.paragraphs, &mut out, faults);
            out.get_mut(first).map(adjoin);
        }
        out
    }

    /// 저장 규칙이 일부러 바꾸는 것을 뺀 순서. HWPX는 한 문단의 쪽 번호 자리를 하나만 쓰고, 없던
    /// 구역·단 정의는 두 형식 모두 만들어 쓴다.
    fn kept<'a>(line: &'a str, source: &str) -> Vec<&'a str> {
        let mut numbered = false;
        (line.split_whitespace())
            .filter(|slot| match slot.split_once(':').unwrap().1 {
                "N" => !std::mem::replace(&mut numbered, true),
                made @ ("S" | "D") => source.contains(&format!(":{made} ")),
                _ => true,
            })
            .collect()
    }

    /// 실제 파일마다 두 형식으로 저장해 다시 열어도 자리 순서가 원본 그대로다.
    #[test]
    fn saving_keeps_the_slot_order_of_every_sample() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples");
        let mut files = Vec::new();
        collect(&root, &mut files);
        files.sort();
        let (next, read) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let lines = Mutex::new(Vec::new());
        let check = |path: &Path| -> Option<Vec<String>> {
            let name = path.strip_prefix(&root).unwrap().display().to_string();
            let doc = crate::parser::parse_document(&std::fs::read(path).ok()?).ok()?;
            read.fetch_add(1, Ordering::Relaxed);
            let mut out = Vec::new();
            let mut faults = Vec::new();
            let source = orders(&doc, &mut faults);
            if !faults.is_empty() {
                let shown = &faults[..faults.len().min(4)];
                out.push(format!("SOURCE {name}: {} {shown:?}", faults.len()));
            }
            // 파서가 스트림에서 센 필드의 글자 번호와, 위치만으로 계산한 번호가 같다.
            for section in &doc.sections {
                crate::document_core::hyperlink::walk_paragraphs(&section.paragraphs, &mut |p| {
                    if let Some(fault) = p.stream_disagreement() {
                        out.push(format!("MARKS {name}: {fault}"));
                    }
                });
            }
            // 원본 스트림을 그대로 내보내지 않고 저장기가 다시 쓰게 한다.
            let mut rebuilt = doc.clone();
            rebuilt.doc_info.raw_stream_dirty = true;
            for section in &mut rebuilt.sections {
                section.raw_stream = None;
            }
            for (kind, saved) in [
                ("HWP", crate::serializer::serialize_document(&rebuilt)),
                ("HWPX", crate::serializer::hwpx::serialize_hwpx(&doc)),
            ] {
                let again = saved
                    .map_err(|e| format!("save {e:?}"))
                    .and_then(|b| crate::parser::parse_document(&b).map_err(|e| format!("{e:?}")));
                let got = match again {
                    Ok(again) => orders(&again, &mut Vec::new()),
                    Err(e) => {
                        out.push(format!("FAIL {kind} {name}: {e}"));
                        continue;
                    }
                };
                let want = if kind == "HWPX" {
                    source.iter().map(|line| marks_behind_head(line)).collect()
                } else {
                    source.clone()
                };
                if got.len() != want.len() {
                    out.push(format!("COUNT {kind} {name}: {} {}", want.len(), got.len()));
                    continue;
                }
                let moved: Vec<_> = (want.iter().zip(&got).enumerate())
                    .map(|(at, (a, b))| (at, kept(a, a), kept(b, a)))
                    .filter(|(_, a, b)| a != b)
                    .collect();
                // 사라지거나 생긴 자리는 순서와 따로 센다.
                let slots = |line: &[&str]| {
                    let mut slots: Vec<_> = (line.iter())
                        .map(|slot| slot.split_once(':').unwrap().1.to_string())
                        .collect();
                    slots.sort();
                    slots
                };
                let (order, lost): (Vec<_>, Vec<_>) =
                    (moved.into_iter()).partition(|(_, a, b)| slots(a) == slots(b));
                for (label, list) in [("ORDER", order), ("LOST", lost)] {
                    if let Some((at, a, b)) = list.first() {
                        let (a, b) = (a.join(" "), b.join(" "));
                        out.push(format!(
                            "{label} {kind} {name}: {} paragraphs, first {at}\n    {a}\n    {b}",
                            list.len()
                        ));
                    }
                }
            }
            Some(out)
        };
        std::thread::scope(|scope| {
            for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
                std::thread::Builder::new()
                    .stack_size(64 << 20)
                    .spawn_scoped(scope, || {
                        while let Some(path) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                            let found = check(path).unwrap_or_default();
                            lines.lock().unwrap().extend(found);
                        }
                    })
                    .unwrap();
            }
        });
        let mut lines = lines.into_inner().unwrap();
        lines.sort();
        let count = |kind: &str| lines.iter().filter(|l| l.starts_with(kind)).count();
        println!("{}", lines.join("\n"));
        println!(
            "samples {} read {} | order HWP {} HWPX {} | lost HWP {} HWPX {} | count HWP {} HWPX {} | fail {} | source faults {}",
            files.len(),
            read.load(Ordering::Relaxed),
            count("ORDER HWP "),
            count("ORDER HWPX "),
            count("LOST HWP "),
            count("LOST HWPX "),
            count("COUNT HWP "),
            count("COUNT HWPX "),
            count("FAIL"),
            count("SOURCE"),
        );
        assert_eq!((count("ORDER"), count("MARKS")), (0, 0));
    }
}
