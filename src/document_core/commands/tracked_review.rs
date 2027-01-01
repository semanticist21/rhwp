//! 보이는 본문과 숨은 원문을 같은 변경 기록에 연결한다.
mod boundaries;
mod field_marks;
mod format;
mod overlap;
#[cfg(test)]
mod overlap_cases;
#[cfg(test)]
mod overlap_order;

use super::control_codes::child_lists;
use crate::document_core::queries::document_info::iso_to_filetime;
use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::control::{Control, FieldType};
use crate::model::document::{DocInfo, Document, RawRecord};
use crate::model::paragraph::{Paragraph, StreamSlot};
use crate::model::track_change::{self as tc, TrackedAt, TrackedItem};
use crate::parser::tags::{HWPTAG_TRACK_CHANGE, HWPTAG_TRACK_CHANGE_AUTHOR};

fn unsupported() -> HwpError {
    HwpError::RenderError(
        "다른 변경이나 개체가 걸친 범위에서는 글자 제안을 적용할 수 없습니다.".into(),
    )
}

fn axis(p: &Paragraph, index: usize) -> u32 {
    p.char_offsets.get(index).copied().unwrap_or_else(|| {
        p.char_offsets
            .last()
            .copied()
            .zip(p.text.chars().next_back())
            .map_or_else(
                || p.control_utf16_positions().len() as u32 * 8,
                |(at, c)| at + Paragraph::char_stream_len(c),
            )
    })
}

/// 글자 범위에 준 모양이 끝나는 저장 축 자리. 링크 끝에서 끝나는 서식은 끝 표지 앞까지만 바뀐다.
fn format_end(p: &Paragraph, start: usize, end: usize) -> u32 {
    match p.char_shape_range_bounds(start, end) {
        Some((_, to, _)) if end < p.char_offsets.len() => to,
        _ => axis(p, end),
    }
}

fn author_record(info: &mut DocInfo, name: &str) -> Result<u16, HwpError> {
    let found = tc::author_records(info)
        .position(|r| tc::author_from_record(&r.data).is_some_and(|a| a.name == name));
    if let Some(index) = found {
        return u16::try_from(index + 1).map_err(|_| unsupported());
    }
    let id = u16::try_from(tc::author_records(info).count() + 1).map_err(|_| unsupported())?;
    let at = info
        .extra_records
        .iter()
        .position(|r| r.tag_id == HWPTAG_TRACK_CHANGE)
        .or_else(|| {
            info.extra_records
                .iter()
                .rposition(|r| r.tag_id == HWPTAG_TRACK_CHANGE_AUTHOR)
                .map(|i| i + 1)
        });
    let data = tc::author_record_from_hwpx(&tc::TrackChangeAuthor {
        name: name.into(),
        mark: true,
    });
    if let Some(at) = at {
        info.extra_records.insert(
            at,
            RawRecord {
                tag_id: HWPTAG_TRACK_CHANGE_AUTHOR,
                level: 1,
                data,
            },
        );
    } else {
        tc::insert_records(info, vec![data], vec![]);
    }
    Ok(id)
}

fn record(info: &mut DocInfo, kind: u8, author_id: u16, date: &str) -> u32 {
    record_with_shape(info, kind, author_id, date, None)
}
fn record_with_shape(
    info: &mut DocInfo,
    kind: u8,
    author_id: u16,
    date: &str,
    shape_id: Option<u32>,
) -> u32 {
    let id = tc::change_records(info).count() as u32 + 1;
    let at = info
        .extra_records
        .iter()
        .rposition(|r| matches!(r.tag_id, HWPTAG_TRACK_CHANGE | HWPTAG_TRACK_CHANGE_AUTHOR))
        .map_or(0, |i| i + 1);
    let data = tc::change_record_from_hwpx(&tc::TrackChangeAttrs {
        kind: match kind {
            tc::INSERT => "Insert",
            tc::DELETE => "Delete",
            tc::CHAR_SHAPE => "CharShape",
            tc::PARA_SHAPE => "ParaShape",
            _ => unreachable!(),
        }
        .into(),
        date: date.into(),
        author_id,
        hide: kind == tc::DELETE,
        shape_id,
    });
    info.extra_records.insert(
        at,
        RawRecord {
            tag_id: HWPTAG_TRACK_CHANGE,
            level: 1,
            data,
        },
    );
    id
}

fn markers(kind: u8, change: u32, a: u32, b: u32) -> [TrackedAt; 2] {
    piece_markers(kind, change, change, a, b)
}

/// 한 기록의 여러 조각은 표지 번호가 달라야 한다. `mark`가 0이면 저장기가 새 번호를 붙인다.
fn piece_markers(kind: u8, change: u32, mark: u32, a: u32, b: u32) -> [TrackedAt; 2] {
    [
        TrackedAt {
            pos: a,
            item: TrackedItem::Begin { kind, change, mark },
        },
        TrackedAt {
            pos: b,
            item: TrackedItem::End {
                kind,
                change,
                mark,
                paraend: false,
            },
        },
    ]
}

fn plain_span(p: &Paragraph, a: usize, b: usize) -> bool {
    review_span(p, a, b, false)
}

fn review_span(p: &Paragraph, a: usize, b: usize, format_only: bool) -> bool {
    span_is_reviewable(p, a, b, format_only, false)
}

/// 문단 경계 표지는 이 문단 전체의 바깥에 둔다. 한 문단 안에서 닫힌 필드는 자르지 않는다.
fn paragraph_edge(p: &Paragraph, at: usize) -> bool {
    span_is_reviewable(p, at, at, false, true)
}

fn span_is_reviewable(
    p: &Paragraph,
    a: usize,
    b: usize,
    format_only: bool,
    boundary: bool,
) -> bool {
    if b > p.text.chars().count() || a > b {
        return false;
    }
    // 필드 경계와 개체 슬롯을 걸치면 같은 글자 자리라도 제안 표지가 놓일 쪽을 정할 수 없다.
    // 범위 밖의 필드와 개체는 문단의 글 편집이 옮겨 주므로 그 앞뒤의 일반 글은 검토할 수 있다.
    // 모양만 바꾸면 글자와 개체가 자리를 지키므로 같은 문단에서 닫힌 필드와 개체를 걸쳐도 된다.
    if p.field_ranges
        .iter()
        .any(|f| !boundary && !format_only && a <= f.end_char_idx && f.start_char_idx <= b)
        || p.orphan_field_ends
            .iter()
            .any(|f| boundary || a <= f.char_idx)
        // 문단 끝의 변경은 표시를 가르지 않는다.
        || (!boundary && p.title_marks.iter().any(|m| (a..=b).contains(&m.char_idx)))
    {
        return false;
    }
    let at = axis(p, a);
    let until = axis(p, b);
    // 모양만 바꾸거나 거절할 때는 글자 위치와 스타일 연결을 그대로 둔다.
    if p.range_tags
        .iter()
        .any(|r| at <= r.end && r.start <= until && !(format_only && r.char_style_id().is_some()))
    {
        return false;
    }
    if p.controls
        .iter()
        .all(|c| matches!(c, Control::SectionDef(_) | Control::ColumnDef(_)))
    {
        return true;
    }
    let positions = p.control_edit_positions();
    p.controls.iter().enumerate().all(|(i, c)| {
        if format_only && !matches!(c, Control::Field(_)) {
            return true;
        }
        if matches!(c, Control::SectionDef(_) | Control::ColumnDef(_)) {
            return true;
        }
        if boundary {
            // 문단 끝의 변경은 앞 문단 마지막 슬롯 뒤, 뒤 문단 첫 슬롯 앞이다.
            // 개체의 글자 위치가 그 끝과 같아도 개체 자체를 잘라내지 않는다.
            if c.is_floating_object()
                || c.is_treat_as_char_object()
                || matches!(
                    c,
                    Control::Table(_)
                        | Control::Footnote(_)
                        | Control::Endnote(_)
                        | Control::Bookmark(_)
                )
            {
                return true;
            }
            if matches!(c, Control::Field(_)) {
                return p.field_ranges.iter().any(|r| r.control_idx == i);
            }
        }
        positions.get(i).is_some_and(|pos| {
            (format_only || !(a..=b).contains(pos))
                && (!matches!(c, Control::Field(_))
                    || p.field_ranges.iter().any(|r| r.control_idx == i)
                    || b < *pos)
        })
    })
}

/// 두 문단에 걸칠 수 없는 필드(하이퍼링크·상호 참조 등)의 시작 표지 뒤부터 끝 표지까지 안쪽인가.
/// 그 안에서 나누면 필드가 앞쪽에서 닫혀, 다시 이어도 되살아나지 않는다.
fn inside_closed_field(p: &Paragraph, pos: u32) -> bool {
    inside_field(p, pos, |index| p.spanning_field_id(index).is_none())
}

/// 저장 축에서 나눈다. [`Paragraph::merge_from`]으로 다시 이으면 나눈 자리에 걸친 필드도 되살아난다. 필드 번호가 없으면
/// 짝을 찾지 못하므로 거절한다.
fn split_to_rejoin(p: &mut Paragraph, pos: u32) -> Result<Paragraph, HwpError> {
    let unnamed = |index: usize| matches!(&p.controls[index], Control::Field(f) if f.field_id == 0);
    if inside_field(p, pos, unnamed) {
        return Err(unsupported());
    }
    Ok(p.split_to_rejoin(pos))
}

/// `wanted`인 필드의 시작 표지 뒤부터 끝 표지까지 안쪽인가.
fn inside_field(p: &Paragraph, pos: u32, wanted: impl Fn(usize) -> bool) -> bool {
    let slots = crate::serializer::body_text::control_stream_slots(p);
    let index = p.char_offsets.partition_point(|&at| at < pos);
    p.field_ranges.iter().any(|range| {
        if !wanted(range.control_idx) {
            return false;
        }
        match slots.get(range.control_idx).copied().flatten() {
            Some((begin, _)) => {
                begin < pos && pos < range.end_pos + crate::model::control::CTRL_CHAR_CODE_UNITS
            }
            // 저장 자리를 모르면 글자 자리로 가린다.
            None => range.start_char_idx < index && index < range.end_char_idx,
        }
    })
}

/// 저장 축의 `[from, to)`를 떼어 낸다. 안에 든 개체와 필드 표지는 조각을 따라간다. 한쪽 표지만 떼면 부르는 쪽이 다른
/// 표지도 떼어 짝을 맞춘다.
fn cut_span(p: &mut Paragraph, from: u32, to: u32) -> Result<Paragraph, HwpError> {
    let total = p.stream_len();
    if from > to
        || to > total
        || p.range_tags
            .iter()
            .any(|r| (r.start < from && from < r.end) || (r.start < to && to < r.end))
    {
        return Err(unsupported());
    }
    let right = split_to_rejoin(p, to)?;
    let middle = split_to_rejoin(p, from)?;
    p.merge_from(&right);
    if p.stream_len() != total - (to - from) || middle.stream_len() != to - from {
        return Err(unsupported());
    }
    Ok(middle)
}

/// 글자 `[start, end)`가 저장 축에서 차지하는 범위. 글자 사이에 든 개체와 필드 표지는 범위에 든다.
/// 양 끝에 놓인 개체(각주 번호 등)는 캐럿이 그 개체 바깥쪽에 있을 때만 들고, 글과 그 개체 사이의 필드 표지도 함께 든다
/// (`sides`: 시작·끝 캐럿이 같은 글자 자리의 개체 뒤인가). 바깥의 필드 시작·끝 표지는 맞붙어도 범위 밖이다.
fn stream_span(
    p: &Paragraph,
    start: usize,
    end: usize,
    sides: [Option<bool>; 2],
) -> Option<(u32, u32)> {
    let slots: Vec<u32> = crate::serializer::body_text::control_stream_slots(p)
        .into_iter()
        .zip(&p.controls)
        .filter(|(_, c)| c.is_logical_inline())
        .filter_map(|(slot, _)| slot.map(|(at, _)| at))
        .collect();
    let width = crate::model::control::CTRL_CHAR_CODE_UNITS;
    let char_end = |index: usize| {
        Some(p.char_offsets.get(index)? + Paragraph::char_stream_len(p.text.chars().nth(index)?))
    };
    let gap = start.checked_sub(1).map_or(Some(0), char_end)?;
    if start == end {
        // 글자 없이 같은 자리의 개체만 고른 범위. 그 자리의 개체가 이어져 있어야 한다.
        if sides != [Some(false), Some(true)] {
            return None;
        }
        let next = p.char_offsets.get(start).copied();
        let here = slots
            .iter()
            .filter(|at| gap <= **at && next.is_none_or(|next| **at < next));
        let (from, to) = (*here.clone().min()?, *here.clone().max()? + width);
        return (to - from == here.count() as u32 * width).then_some((from, to));
    }
    let mut from = *p.char_offsets.get(start)?;
    let mut to = char_end(end - 1)?;
    if sides[0] == Some(false) {
        let before = slots.iter().filter(|at| (gap..from).contains(*at));
        from = before.copied().min().unwrap_or(from);
    }
    if sides[1] == Some(true) {
        let next = p.char_offsets.get(end).copied().unwrap_or(u32::MAX);
        let after = slots.iter().filter(|at| (to..next).contains(*at));
        to = after.max().map_or(to, |at| at + width);
    }
    Some((from, to))
}

/// 보이는 글을 덮은 채 열려 있는 삭제 범위가 있는가. 삭제한 글은 숨은 조각에 있어 보이는 글을 덮지 않는다.
fn open_deletion(items: &[TrackedAt]) -> bool {
    let mut open = Vec::new();
    for item in items {
        match item.item {
            TrackedItem::Begin {
                kind: tc::DELETE,
                change,
                mark,
            } => open.push((change, mark)),
            TrackedItem::End {
                kind: tc::DELETE,
                change,
                mark,
                ..
            } => {
                if let Some(at) = open.iter().rposition(|key| *key == (change, mark)) {
                    open.remove(at);
                }
            }
            _ => {}
        }
    }
    !open.is_empty()
}

/// 같은 자리의 앞 변경 끝과 숨은 원문은 새 글 앞에 둔다. 뒤 변경의 시작은 새 글과 함께 옮긴다. 지운 문단 끝까지 담은
/// 원문은 새 글 뒤에 둔다. 새 글이 그 문단 끝과 뒤 문단 머리 사이에 들면 HWP에서는 지운 글에 묻혀 사라진다.
fn stays_before(item: &TrackedAt, pos: u32) -> bool {
    let ends_paragraph =
        |entry: &TrackedAt| matches!(entry.item, TrackedItem::End { paraend: true, .. });
    item.pos < pos
        || (item.pos == pos
            && match &item.item {
                TrackedItem::End { paraend, .. } => !paraend,
                TrackedItem::Hidden(original) => !(original.tracking.iter())
                    .flat_map(|tracking| &tracking.items)
                    .any(ends_paragraph),
                _ => false,
            })
}

// 자신이 방금 넣은 글은 같은 삽입 기록을 고친다. 다른 검토자의 글과 겹친 영역은 그대로 둔다.
fn own_insertion(
    items: &[TrackedAt],
    at: u32,
    until: u32,
    info: &DocInfo,
    author: &str,
) -> Option<(usize, u32)> {
    items.windows(2).enumerate().find_map(|(index, pair)| {
        let TrackedItem::Begin {
            kind: tc::INSERT,
            change,
            mark,
        } = pair[0].item
        else {
            return None;
        };
        let TrackedItem::End {
            kind: tc::INSERT,
            change: end,
            mark: end_mark,
            paraend: false,
        } = pair[1].item
        else {
            return None;
        };
        if change != end
            || mark != end_mark
            || pair[0].pos > at
            || pair[1].pos < until
            || covered_by_other(&items[..index], change)
        {
            return None;
        }
        change_belongs_to(info, change, "Insert", author).then_some((index, change))
    })
}

/// 자기 삽입에서 지우는 `[from, to)`의 글자 사이에 시작이나 끝 표지가 든 필드의 컨트롤 번호. 한글은 그런 링크를 통째로
/// 걷고, 표지가 고른 범위의 가장자리에 닿기만 한 링크는 글이 없어도 남긴다.
fn own_links_across(p: &Paragraph, from: u32, to: u32, info: &DocInfo, author: &str) -> Vec<usize> {
    let Some(tracking) = &p.tracking else {
        return Vec::new();
    };
    let slots = crate::serializer::body_text::control_stream_slots(p);
    let own = |at: u32| {
        let after = at + crate::model::control::CTRL_CHAR_CODE_UNITS;
        from < at && at < to && own_insertion(&tracking.items, at, after, info, author).is_some()
    };
    let mut links: Vec<usize> = (p.field_ranges.iter())
        .filter(|range| {
            super::field_marks::goes_with_mark(p.controls.get(range.control_idx))
                && (own(range.end_pos)
                    || matches!(slots.get(range.control_idx), Some(Some((at, _))) if own(*at)))
        })
        .map(|range| range.control_idx)
        .collect();
    links.sort_unstable();
    links
}

/// `[from, to)`를 그 안의 이미 지운 글과, `typing`이면 자기 삽입의 경계에서 나눈 저장 축 범위. 자기 삽입에서 나눌 때
/// 조각 가장자리의 필드 표지는 지우는 글이 아니므로 빼고, 글과 함께 걷는 필드의 표지(`crossed`)는 남긴다.
fn erased_pieces(
    p: &Paragraph,
    (from, to): (u32, u32),
    crossed: &[[u32; 2]],
    info: &DocInfo,
    author: &str,
    typing: bool,
) -> Vec<(u32, u32)> {
    let mut edges = vec![from];
    for marker in p.tracking.iter().flat_map(|tracking| &tracking.items) {
        let parts = match marker.item {
            TrackedItem::Begin {
                kind: tc::INSERT,
                change,
                ..
            }
            | TrackedItem::End {
                kind: tc::INSERT,
                change,
                ..
            } => typing && change_belongs_to(info, change, "Insert", author),
            TrackedItem::Hidden(_) | TrackedItem::Break(_) => true,
            _ => false,
        };
        if parts && from < marker.pos && marker.pos < to {
            edges.push(marker.pos);
        }
    }
    edges.push(to);
    if !typing {
        return edges.windows(2).map(|pair| (pair[0], pair[1])).collect();
    }
    let slots = p.stream_slots(&mut Vec::new());
    let mark_at = |at: u32| {
        (slots.iter()).any(|entry| {
            entry.pos == at
                && !crossed.iter().flatten().any(|&pos| pos == at)
                && match entry.slot {
                    StreamSlot::Control(i) => matches!(p.controls[i], Control::Field(_)),
                    StreamSlot::FieldEnd(_) | StreamSlot::OrphanEnd(_) => true,
                    StreamSlot::TitleMark(_) => false,
                }
        })
    };
    let width = crate::model::control::CTRL_CHAR_CODE_UNITS;
    let trimmed = edges.windows(2).map(|pair| {
        let (mut start, mut stop) = (pair[0], pair[1]);
        while start < stop && mark_at(start) {
            start += width;
        }
        while start + width <= stop && mark_at(stop - width) {
            stop -= width;
        }
        (start, stop)
    });
    trimmed.filter(|(start, stop)| start < stop).collect()
}

/// `index`번째 표지가 여는 삽입의 `pos`에 `length`유닛의 글이 들어왔다. 그 글은 삽입에 들고 뒤 표지는 모두 밀린다.
fn widen(tracking: &mut tc::ParagraphTracking, index: usize, pos: u32, length: u32) {
    let after = |tracking: &tc::ParagraphTracking| -> Vec<u32> {
        (tracking.items[index + 1..].iter())
            .map(|item| item.pos + length)
            .collect()
    };
    let wanted = after(tracking);
    tracking.insert(pos, length);
    for (item, pos) in tracking.items[index + 1..].iter_mut().zip(wanted) {
        item.pos = pos;
    }
}

fn change_belongs_to(info: &DocInfo, change: u32, kind: &str, author: &str) -> bool {
    let Some(attrs) = change
        .checked_sub(1)
        .and_then(|i| tc::change_records(info).nth(i as usize))
        .and_then(|r| tc::change_attrs_from_record(&r.data))
    else {
        return false;
    };
    let reviewer = attrs
        .author_id
        .checked_sub(1)
        .or_else(|| (tc::author_records(info).count() == 1).then_some(0))
        .and_then(|i| tc::author_records(info).nth(i as usize))
        .and_then(|r| tc::author_from_record(&r.data));
    attrs.kind == kind && reviewer.is_some_and(|who| who.name == author)
}

impl DocumentCore {
    /// 한 문단의 선택 원문을 보존하고 새 글을 현재 본문에 표시한다.
    #[allow(clippy::too_many_arguments)]
    pub fn propose_text_change(
        &mut self,
        section: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        start: usize,
        end: usize,
        new_text: &str,
        author: &str,
        date: &str,
    ) -> Result<(), HwpError> {
        self.record_text_edit(
            section, para, path, start, end, new_text, author, date, false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn record_text_edit(
        &mut self,
        section: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        start: usize,
        end: usize,
        new_text: &str,
        author: &str,
        date: &str,
        typing: bool,
    ) -> Result<(), HwpError> {
        self.record_text_edit_at(
            section, para, path, start, end, new_text, author, date, typing, [None; 2],
        )
    }

    /// `sides`는 시작·끝 캐럿이 같은 글자 자리의 개체(각주 번호 등) 뒤에 있는지다. 모르면 `None`이고,
    /// 그때 양 끝에 맞붙은 개체는 범위 밖이며 새 글은 개체 앞에 놓인다.
    #[allow(clippy::too_many_arguments)]
    pub fn record_text_edit_at(
        &mut self,
        section: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        start: usize,
        end: usize,
        new_text: &str,
        author: &str,
        date: &str,
        typing: bool,
        sides: [Option<bool>; 2],
    ) -> Result<(), HwpError> {
        self.record_text_span(
            section, para, path, start, end, new_text, author, date, typing, sides,
        )?;
        Ok(())
    }

    /// 배포용 문서나 보호한 칸이 아니고 작성자와 시각을 적을 수 있는가.
    fn check_reviewer(
        &self,
        section: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        author: &str,
        date: &str,
    ) -> Result<(), HwpError> {
        let author = author.trim();
        let protected = (1..=path.len()).any(|depth| {
            self.resolve_cell_by_path(section, para, &path[..depth])
                .is_ok_and(|cell| cell.cell_protect())
        });
        if self.document.header.distribution
            || author.is_empty()
            || author.encode_utf16().count() > usize::from(u16::MAX)
            || iso_to_filetime(date).is_none()
            || tc::change_records(&self.document.doc_info).count() > 0x00ff_fffd
            || protected
        {
            return Err(unsupported());
        }
        Ok(())
    }

    /// 기록할 수 있는 편집이면 그 문단을 돌려준다.
    #[allow(clippy::too_many_arguments)]
    fn recordable_paragraph(
        &mut self,
        section: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        start: usize,
        end: usize,
        new_text: &str,
        author: &str,
        date: &str,
        erases: bool,
    ) -> Result<Paragraph, HwpError> {
        self.check_reviewer(section, para, path, author, date)?;
        if new_text.chars().any(|c| c.is_control() && c != '\t') || (!erases && new_text.is_empty())
        {
            return Err(unsupported());
        }
        let p = self.code_paragraph_mut(section, para, path)?.clone();
        if end > p.text.chars().count() || start > end {
            return Err(unsupported());
        }
        let (at, until) = (axis(&p, start), axis(&p, end));
        // 제목 차례 표시와 영역 태그는 표지가 놓일 쪽을 정할 수 없어 걸친 편집을 받지 않는다.
        if p.title_marks
            .iter()
            .any(|m| (start..=end).contains(&m.char_idx))
            || p.range_tags.iter().any(|r| at <= r.end && r.start <= until)
        {
            return Err(unsupported());
        }
        Ok(p)
    }

    /// 글자 자리의 범위를 바꾸고 지운 글을 기록했는지 돌려준다. 여러 기록으로 나뉘는 범위는 조각마다
    /// [`Self::record_piece`]를 부른다. 두 일을 한 함수에 두면 되부를 때마다 큰 스택 틀이 쌓인다.
    #[allow(clippy::too_many_arguments)]
    fn record_text_span(
        &mut self,
        section: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        start: usize,
        end: usize,
        new_text: &str,
        author: &str,
        date: &str,
        typing: bool,
        sides: [Option<bool>; 2],
    ) -> Result<bool, HwpError> {
        let erases = start < end || sides == [Some(false), Some(true)];
        let p = self.recordable_paragraph(
            section, para, path, start, end, new_text, author, date, erases,
        )?;
        let author = author.trim();
        // 지우는 글 사이에 표지가 든 필드는 표지까지 함께 지운다. 자기 삽입과 다른 글을 함께 덮으면 자기 삽입의 경계에서,
        // 이미 지운 글을 걸치면 그 자리에서 나누어 뒤 조각부터 지운다. 이미 지운 글은 제 기록에 남는다.
        if erases {
            let info = &self.document.doc_info;
            let (from, to) = stream_span(&p, start, end, sides).ok_or_else(unsupported)?;
            let links = if typing {
                own_links_across(&p, from, to, info, author)
            } else {
                Vec::new()
            };
            let keep = [(0, start), (end, p.text.chars().count())];
            if !links.is_empty() {
                let original = self.document.clone();
                let edited = (|| {
                    for control in links.into_iter().rev() {
                        self.withdraw_own_field(section, para, path, control, &keep, author, date)?;
                    }
                    self.record_text_span(
                        section, para, path, start, end, new_text, author, date, typing, sides,
                    )
                })();
                if edited.is_err() {
                    self.swap_document(original);
                    self.rebuild_derived_state();
                }
                return edited;
            }
            let crossed = field_marks::marks_crossed(&p, from, to)?;
            let width = crate::model::control::CTRL_CHAR_CODE_UNITS;
            let mut pieces = if start < end {
                erased_pieces(&p, (from, to), &crossed, info, author, typing)
            } else {
                vec![(from, to)]
            };
            let outside = |pos: u32| pos < from || to <= pos;
            let marks = crossed.iter().flatten().filter(|&&pos| outside(pos));
            pieces.extend(marks.map(|&pos| (pos, pos + width)));
            pieces.sort_unstable();
            if pieces != [(from, to)] {
                let original = self.document.clone();
                let edited = (|| {
                    let at = |pos: u32| p.char_offsets.partition_point(|&at| at < pos);
                    let pieces: Vec<_> = (pieces.into_iter())
                        .map(|piece| (at(piece.0), at(piece.1), piece))
                        .collect();
                    let fields: Vec<usize> = (p.field_ranges.iter())
                        .filter(|range| {
                            (p.field_marks(range)).is_some_and(|marks| crossed.contains(&marks))
                        })
                        .map(|range| range.control_idx)
                        .collect();
                    for field in fields {
                        self.release_link_format(section, para, path, field, &keep, author, date)?;
                    }
                    // 한 번에 지운 조각들은 한 기록이어야 함께 수락하고 거절한다.
                    let mut joins = false;
                    for (start, end, piece) in pieces.into_iter().rev() {
                        joins |= self.record_piece(
                            section,
                            para,
                            path,
                            start,
                            end,
                            "",
                            author,
                            date,
                            typing,
                            [None; 2],
                            Some((piece, joins)),
                        )?;
                    }
                    if new_text.is_empty() {
                        return Ok(joins);
                    }
                    let sides = [sides[0]; 2];
                    self.record_text_edit_at(
                        section, para, path, start, start, new_text, author, date, typing, sides,
                    )?;
                    Ok(joins)
                })();
                if edited.is_err() {
                    self.swap_document(original);
                    self.rebuild_derived_state();
                }
                return edited;
            }
        }
        self.record_piece(
            section, para, path, start, end, new_text, author, date, typing, sides, None,
        )
    }

    /// `span`이 있으면 글자 자리 대신 그 저장 축 범위를 지운다. 함께 적은 참이면 마지막 삭제 기록의 다른 조각이다. 지운 글을
    /// 기록했는지 돌려준다.
    #[allow(clippy::too_many_arguments)]
    fn record_piece(
        &mut self,
        section: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        start: usize,
        end: usize,
        new_text: &str,
        author: &str,
        date: &str,
        typing: bool,
        sides: [Option<bool>; 2],
        span: Option<((u32, u32), bool)>,
    ) -> Result<bool, HwpError> {
        let erases = start < end || span.is_some() || sides == [Some(false), Some(true)];
        let joins = span.is_some_and(|(_, joins)| joins);
        let span = span.map(|(span, _)| span);
        let mut p = self.recordable_paragraph(
            section, para, path, start, end, new_text, author, date, erases,
        )?;
        let author = author.trim();
        // 탭은 글자 하나지만 문단 좌표로는 8유닛이다.
        let length: u32 = new_text.chars().map(Paragraph::char_stream_len).sum();
        // 자기가 넣은 글은 그 삽입에서 덜어 낸다. 고른 글만 사라지고 범위 밖의 개체와 표지는 삽입에 그대로 남는다.
        if typing && (start < end || span.is_some()) {
            let info = &self.document.doc_info;
            let (from, to) =
                (span.or_else(|| stream_span(&p, start, end, sides))).ok_or_else(unsupported)?;
            let items = p.tracking.as_ref().map_or(&[][..], |t| &t.items);
            if let Some((index, id)) = own_insertion(items, from, to, info, author) {
                // 삽입한 글과 그 안의 개체를 모두 지우는 것은 그 기록을 거두는 일이다.
                if new_text.is_empty() && [from, to] == [items[index].pos, items[index + 1].pos] {
                    self.withdraw_own_piece(section, para, path, index, id, author, date, false)?;
                    return Ok(false);
                }
                let holds = (p.stream_slots(&mut Vec::new()).iter())
                    .any(|entry| from <= entry.pos && entry.pos < to);
                if !holds {
                    let replaced = p.replaced_text(start, end - start);
                    p.delete_text_at(start, end - start);
                    if !new_text.is_empty() {
                        let mut tracking = p.tracking.take().ok_or_else(unsupported)?;
                        p.insert_text_at_stream(start, from, new_text);
                        p.keep_shared_marks(replaced, new_text);
                        widen(&mut tracking, index, from, length);
                        p.tracking = Some(tracking);
                    }
                    self.finish_recorded_text(section, para, path, p)?;
                    return Ok(false);
                }
            }
        }
        let mut history = p.tracking.take().unwrap_or_default();
        let mut tail = std::mem::take(&mut history.items);
        let replaced = p.replaced_text(start, end - start);
        let mut removed = None;
        // 숨은 원문과 새 글이 놓일 저장 축 자리와, 그 앞에 남는 표지 수
        let mut slot = None;
        let mut kept = None;
        if erases {
            let (from, to) = span
                .or_else(|| stream_span(&p, start, end, sides))
                .ok_or_else(unsupported)?;
            let mut fragment = cut_span(&mut p, from, to)?;
            if !new_text.is_empty() && fragment.controls.is_empty() && fragment.text == new_text {
                return Err(HwpError::refusal("바뀐 글자가 없습니다."));
            }
            // 지울 글은 같은 자리에 먼저 지운 글과 문단 끝의 뒤에 있다.
            let passed = |m: &TrackedAt| {
                m.pos < from || (m.pos == from && !matches!(m.item, TrackedItem::Begin { .. }))
            };
            let head = tail.iter().rposition(passed).map_or(0, |last| last + 1);
            let inside = tail[head..]
                .iter()
                .take_while(|m| {
                    m.pos < to
                        || (m.pos == to
                            && matches!(m.item, TrackedItem::End { paraend: false, .. }))
                })
                .count();
            // 범위 안에 있던 다른 변경의 표지는 지운 글과 함께 원문 조각에 담는다.
            // 숨은 원문이나 문단 경계를 걸친 범위는 부르기 전에 나눈다.
            let mut inner: Vec<TrackedAt> = tail.drain(head..head + inside).collect();
            if inner.iter().any(|m| {
                !matches!(
                    m.item,
                    TrackedItem::Begin { .. } | TrackedItem::End { paraend: false, .. }
                )
            }) {
                return Err(unsupported());
            }
            for item in &mut inner {
                item.pos -= from;
            }
            for item in &mut tail[head..] {
                item.pos -= to - from;
            }
            fragment.tracking = Some(Box::new(tc::ParagraphTracking {
                items: inner,
                ..Default::default()
            }));
            removed = Some(fragment);
            slot = Some(from);
            kept = Some(head);
        }
        if !new_text.is_empty() {
            // 지운 글이 있던 쪽(개체의 앞이나 뒤)에 넣는다.
            // 누름틀 문단이나 캐럿이 든 필드는 본문 입력처럼 누름틀 경계와 저장 슬롯을 지키며 넣는다.
            let active = super::text_editing::active_field_control(
                self.active_field.as_ref(),
                section,
                para,
                (!path.is_empty()).then_some(path),
            );
            let place = |after: bool| {
                let mut trial = p.clone();
                let index = if trial.has_clickhere_field_range() || active.is_some() {
                    trial.replace_text_keeping_slots(start, 0, new_text, active, after);
                    start
                } else {
                    trial.insert_text_at_caret(start, new_text, after)
                };
                let pos = trial.char_offsets.get(index).copied();
                (trial, pos, index)
            };
            let after = sides[0].unwrap_or(false);
            let mut placed = place(after);
            if slot.is_some() && placed.1 != slot {
                placed = place(!after);
            }
            let (trial, Some(pos), index) = placed else {
                return Err(unsupported());
            };
            if slot.is_some_and(|from| from != pos) {
                // 지운 자리가 필드 끝 표지 앞이면 새 글이 그 자리에 놓이지 않는다(책갈피 끝에 친 글은 책갈피 밖이다).
                // 지우기와 넣기를 따로 기록하고, 넣기를 기록하지 못하면 지우기도 되돌린다.
                let before = (
                    self.code_paragraph_mut(section, para, path)?.clone(),
                    self.document.doc_info.clone(),
                );
                self.record_text_edit_at(
                    section, para, path, start, end, "", author, date, typing, sides,
                )?;
                let inserted = self.record_text_edit_at(
                    section,
                    para,
                    path,
                    start,
                    start,
                    new_text,
                    author,
                    date,
                    typing,
                    [sides[0]; 2],
                );
                if inserted.is_err() {
                    self.document.doc_info = before.1;
                    self.finish_recorded_text(section, para, path, before.0)?;
                }
                inserted?;
                return Ok(true);
            }
            let last = new_text
                .chars()
                .next_back()
                .map_or(0, Paragraph::char_stream_len);
            if trial
                .char_offsets
                .get(index + new_text.chars().count() - 1)
                .copied()
                != Some(pos + length - last)
            {
                return Err(unsupported());
            }
            let info = &self.document.doc_info;
            let own = (typing && start == end)
                .then(|| own_insertion(&tail, pos, pos, info, author))
                .flatten();
            if let Some((own, _)) = own {
                history.items = tail;
                widen(&mut history, own, pos, length);
                p = trial;
                p.tracking = Some(history);
                self.finish_recorded_text(section, para, path, p)?;
                return Ok(false);
            }
            p = trial;
            if index == start {
                p.keep_shared_marks(replaced, new_text);
            }
            slot = Some(pos);
        }
        let slot = slot.ok_or_else(unsupported)?;
        let head =
            kept.unwrap_or_else(|| tail.iter().take_while(|m| stays_before(m, slot)).count());
        if open_deletion(&tail[..head]) {
            return Err(unsupported());
        }
        let mut later = tail.split_off(head);
        for item in &mut later {
            item.pos += length;
        }
        let info = &mut self.document.doc_info;
        let author_id = author_record(info, author)?;
        if let Some(mut fragment) = removed {
            // 새 글로 바꾸면 처음과 끝에 그대로 남은 글자는 보이는 글이 표지를 지닌다. 지운 원문을 되살려도 겹치지 않게
            // 한다. 조각에 든 개체는 보이는 글에 없으므로 자기 표지를 지킨다.
            if !new_text.is_empty() {
                fragment.marks = Default::default();
            }
            let last = tc::change_records(info).count() as u32;
            let (change, mark) = if joins {
                (last, 0)
            } else {
                (record(info, tc::DELETE, author_id, date), last + 1)
            };
            let [begin, finish] = piece_markers(tc::DELETE, change, mark, 0, fragment.stream_len());
            let inner = &mut fragment.tracking.get_or_insert_with(Default::default).items;
            inner.insert(0, begin);
            inner.push(finish);
            tail.push(TrackedAt {
                pos: slot,
                item: TrackedItem::Hidden(Box::new(fragment)),
            });
        }
        if !new_text.is_empty() {
            let change = record(info, tc::INSERT, author_id, date);
            tail.extend(markers(tc::INSERT, change, slot, slot + length));
        }
        tail.append(&mut later);
        history.items = tail;
        p.tracking = Some(history);
        info.raw_stream_dirty = true;
        self.finish_recorded_text(section, para, path, p)?;
        Ok(erases)
    }

    /// 자기 삽입의 `index`번째 표지가 여는 조각을 거둔다. 나눈 문단에 남은 조각도 같은 기록을 쓰므로, 다른 조각이 있으면
    /// 이 조각만 새 기록으로 옮겨 그 기록을 거절한다. 글을 이미 지운 조각은 `accept`로 수락한다.
    #[allow(clippy::too_many_arguments)]
    fn withdraw_own_piece(
        &mut self,
        section: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        index: usize,
        id: u32,
        author: &str,
        date: &str,
        accept: bool,
    ) -> Result<(), HwpError> {
        // 실패할 수 있는 일은 표지를 옮기기 전에 한다. 자기 삽입이므로 사람 기록은 이미 있다.
        let author_id = author_record(&mut self.document.doc_info, author)?;
        let apart = tc::change_records(&self.document.doc_info).count() as u32 + 1;
        self.move_piece(section, para, path, index, apart)?;
        if !document_references(&mut self.document).contains(&id) {
            self.move_piece(section, para, path, index, id)?;
            return self.decide_text_change(id, accept);
        }
        let before = self.document.doc_info.clone();
        record(&mut self.document.doc_info, tc::INSERT, author_id, date);
        let withdrawn = self.decide_text_change(apart, accept);
        if withdrawn.is_err() {
            self.document.doc_info = before;
            self.move_piece(section, para, path, index, id)?;
        }
        withdrawn
    }

    fn move_piece(
        &mut self,
        section: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        index: usize,
        to: u32,
    ) -> Result<(), HwpError> {
        let p = self.code_paragraph_mut(section, para, path)?;
        let items = p.tracking.iter_mut().flat_map(|t| &mut t.items);
        for entry in items.skip(index).take(2) {
            if let TrackedItem::Begin { change, .. } | TrackedItem::End { change, .. } =
                &mut entry.item
            {
                *change = to;
            }
        }
        Ok(())
    }

    pub(super) fn finish_recorded_text(
        &mut self,
        section: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        mut p: Paragraph,
    ) -> Result<(), HwpError> {
        p.invalidate_layout_inputs();
        *self.code_paragraph_mut(section, para, path)? = p;
        self.document.sections[section].raw_stream = None;
        let (body, nested) = if path.is_empty() {
            (vec![(section, para)], vec![])
        } else {
            (vec![], vec![(section, para, path.to_vec())])
        };
        // 고친 문단만 다시 짠다. 구역 전체를 다시 짜면 여러 곳을 바꾸는 편집이 문단 수의 제곱으로 느려진다.
        self.reflow_after_code_erase(body, nested, &[]);
        self.recompose_cell_host(section, para);
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();
        Ok(())
    }
}

fn target(item: &TrackedItem, id: u32) -> bool {
    matches!(item,TrackedItem::Begin{change,..}|TrackedItem::End{change,..} if *change==id)
}

fn has_target(p: &Paragraph, id: u32) -> bool {
    p.tracking.as_ref().is_some_and(|t| t.items.iter().any(|m|
        target(&m.item,id) || matches!(&m.item,TrackedItem::Hidden(f)|TrackedItem::Break(f) if has_target(f,id))))
}

fn covered_by_other(items: &[TrackedAt], id: u32) -> bool {
    let mut active = Vec::new();
    for item in items {
        match item.item {
            TrackedItem::Begin { kind, change, mark } if change != id => {
                active.push((kind, change, mark))
            }
            TrackedItem::End {
                kind, change, mark, ..
            } if change != id => {
                if let Some(at) = active.iter().rposition(|key| *key == (kind, change, mark)) {
                    active.remove(at);
                }
            }
            _ => {}
        }
    }
    !active.is_empty()
}

struct HiddenSpan {
    id: u32,
    kind: u8,
    start: usize,
    end: usize,
}

// HWP는 붙은 삭제 범위의 원문을 하나로 합칠 수 있다. 같은 원문 조각 안에서 순서가 증명된 표지만 사용한다.
fn plain_hidden_spans(p: &Paragraph) -> Option<Vec<HiddenSpan>> {
    if !p.controls.is_empty() || !plain_span(p, 0, p.text.chars().count()) {
        return None;
    }
    let history = p.tracking.as_ref()?;
    let mut spans = Vec::new();
    for pair in history.items.chunks(2) {
        let [TrackedAt {
            pos: from,
            item: TrackedItem::Begin { kind, change, mark },
        }, TrackedAt {
            pos: to,
            item:
                TrackedItem::End {
                    kind: end_kind,
                    change: end_id,
                    mark: end_mark,
                    paraend: false,
                },
        }] = pair
        else {
            return None;
        };
        let start = p.utf16_pos_to_char_idx(*from);
        let end = p.utf16_pos_to_char_idx(*to);
        if kind != end_kind
            || change != end_id
            || mark != end_mark
            || start >= end
            || axis(p, start) != *from
            || axis(p, end) != *to
            || spans
                .last()
                .is_some_and(|prior: &HiddenSpan| prior.end > start)
        {
            return None;
        }
        spans.push(HiddenSpan {
            id: *change,
            kind: *kind,
            start,
            end,
        });
    }
    (!spans.is_empty()).then_some(spans)
}

// 검토 결정으로 보이는 값이 달라진 셀만 찾는다. 다른 표의 수동 계산 결과는 유지한다.
fn changed_table_inputs(
    before: &Paragraph,
    after: &Paragraph,
    path: &mut Vec<(usize, usize, usize)>,
    inputs: &mut Vec<Vec<(usize, usize, usize)>>,
) {
    for (control, (before, after)) in before.controls.iter().zip(&after.controls).enumerate() {
        let (Control::Table(before), Control::Table(after)) = (before, after) else {
            continue;
        };
        for (cell, (before, after)) in before.cells.iter().zip(&after.cells).enumerate() {
            path.push((control, cell, 0));
            if before
                .paragraphs
                .iter()
                .map(|p| &p.text)
                .ne(after.paragraphs.iter().map(|p| &p.text))
            {
                inputs.push(path.clone());
            }
            for (index, (old, new)) in before.paragraphs.iter().zip(&after.paragraphs).enumerate() {
                path.last_mut().unwrap().2 = index;
                changed_table_inputs(old, new, path, inputs);
            }
            path.pop();
        }
    }
}

fn same_content(old: &Paragraph, new: &Paragraph) -> bool {
    let shapes = |p: &Paragraph| -> Vec<_> {
        let shapes = p.char_shapes.iter();
        shapes.map(|s| (s.start_pos, s.char_shape_id)).collect()
    };
    old.text == new.text
        && shapes(old) == shapes(new)
        && old.para_shape_id == new.para_shape_id
        && old.controls.len() == new.controls.len()
}

// 글·모양·개체 수가 달라진 칸·글상자·주석 문단의 경로를 준다. 문단이 나뉘거나 합쳐진 목록은 앞뒤의 같은 문단을
// 뺀 나머지이고, 문단만 없어졌으면 그 자리의 문단이다.
fn changed_nested_paragraphs(
    before: &Paragraph,
    after: &Paragraph,
    path: &mut Vec<(usize, usize, usize)>,
    changed: &mut dyn FnMut(&[(usize, usize, usize)]),
) {
    for (control, (before, after)) in before.controls.iter().zip(&after.controls).enumerate() {
        let lists = (child_lists(before, true).into_iter()).zip(child_lists(after, true));
        for ((cell, _, _, old), (_, _, _, new)) in lists {
            let aligned = old.len() == new.len();
            let same = |(a, b): &(&Paragraph, &Paragraph)| same_content(a, b);
            let head = old.iter().zip(new).take_while(same).count();
            let tail = (old.iter().rev().zip(new.iter().rev()))
                .take(old.len().min(new.len()) - head)
                .take_while(same)
                .count();
            for (index, paragraph) in new.iter().enumerate() {
                path.push((control, cell, index));
                let differs = if aligned {
                    !same_content(&old[index], paragraph)
                } else {
                    index == head || (index > head && index < new.len() - tail)
                };
                if differs {
                    changed(path);
                }
                if aligned {
                    changed_nested_paragraphs(&old[index], paragraph, path, changed);
                }
                path.pop();
            }
        }
    }
}

// 기록 번호는 파일의 DocInfo 순번이므로 하나를 없애면 뒤 기록을 가리키는 표지도 함께 옮긴다.
fn remap_tag(tag: &mut u32, id: u32, modified: &mut bool) -> Result<(), HwpError> {
    if tc::is_tracking_tag(*tag) {
        let number = *tag & 0x00ff_ffff;
        if number == id {
            return Err(unsupported());
        }
        if number > id {
            *modified = true;
            *tag -= 1;
        }
    }
    Ok(())
}

// 표·글상자·캡션·주석·바탕쪽에 같은 보호 규칙을 적용한다.
type OwnedVisitor<'a> = dyn FnMut(&mut Vec<Paragraph>, bool, bool) -> Result<(), HwpError> + 'a;
fn visit_owned(p: &mut Paragraph, visit: &mut OwnedVisitor<'_>) -> Result<(), HwpError> {
    use crate::model::shape::ShapeObject;
    fn shape(s: &mut ShapeObject, visit: &mut OwnedVisitor<'_>) -> Result<(), HwpError> {
        if let ShapeObject::Group(g) = s {
            for child in &mut g.children {
                shape(child, visit)?;
            }
        }
        if let Some(tb) = s.drawing_mut().and_then(|d| d.text_box.as_mut()) {
            visit(&mut tb.paragraphs, true, false)?;
        }
        if let Some(cap) = DocumentCore::shape_caption_mut(s) {
            visit(&mut cap.paragraphs, true, false)?;
        }
        Ok(())
    }
    for ctl in &mut p.controls {
        match ctl {
            Control::SectionDef(s) => {
                for m in &mut s.master_pages {
                    visit(&mut m.paragraphs, true, true)?;
                }
            }
            Control::Table(t) => {
                for c in &mut t.cells {
                    let can_edit = !c.cell_protect();
                    visit(&mut c.paragraphs, can_edit, false)?;
                }
                if let Some(c) = &mut t.caption {
                    visit(&mut c.paragraphs, true, false)?;
                }
            }
            Control::Header(h) => visit(&mut h.paragraphs, true, false)?,
            Control::Footer(h) => visit(&mut h.paragraphs, true, false)?,
            Control::Footnote(n) => visit(&mut n.paragraphs, true, false)?,
            Control::Endnote(n) => visit(&mut n.paragraphs, true, false)?,
            Control::HiddenComment(c) => visit(&mut c.paragraphs, true, false)?,
            Control::Field(f) => visit(&mut f.memo_paragraphs, true, false)?,
            Control::Picture(pic) => {
                if let Some(c) = &mut pic.caption {
                    visit(&mut c.paragraphs, true, false)?;
                }
            }
            Control::Shape(s) => {
                shape(s, visit)?;
            }
            _ => {}
        }
    }
    Ok(())
}

// 결정이 있으면 먼저 그 변경을 처리하고, 남은 표지의 기록 번호를 하나씩 당긴다.
fn visit_paragraph_list(
    paragraphs: &mut Vec<Paragraph>,
    id: u32,
    decision: Option<&overlap::Decision>,
    modified: &mut bool,
) -> Result<usize, HwpError> {
    let resolved = match decision {
        Some(decision) => overlap::resolve(paragraphs, decision)?,
        None => 0,
    };
    *modified |= resolved > 0;
    Ok(resolved + visit_paragraphs(paragraphs, id, decision, modified)?)
}

fn visit_paragraphs(
    paragraphs: &mut [Paragraph],
    id: u32,
    decision: Option<&overlap::Decision>,
    modified: &mut bool,
) -> Result<usize, HwpError> {
    let mut found = 0;
    for p in paragraphs {
        for tag in &mut p.range_tags {
            remap_tag(&mut tag.tag, id, modified)?;
        }
        if let Some(t) = &mut p.tracking {
            for it in &mut t.items {
                match &mut it.item {
                    TrackedItem::Begin { change, .. } | TrackedItem::End { change, .. } => {
                        if *change == id {
                            return Err(unsupported());
                        }
                        if *change > id {
                            *modified = true;
                            *change -= 1;
                        }
                    }
                    TrackedItem::Hidden(f) | TrackedItem::Break(f) => {
                        found += visit_paragraphs(
                            std::slice::from_mut(f.as_mut()),
                            id,
                            decision,
                            modified,
                        )?;
                    }
                }
            }
        }
        visit_owned(p, &mut |ps, writable, _| {
            found += visit_paragraph_list(ps, id, decision.filter(|_| writable), modified)?;
            Ok(())
        })?;
    }
    Ok(found)
}

// 본문과 숨은 원문이 가리키는 기록 번호를 하나씩 돈다.
fn each_change(paragraphs: &mut [Paragraph], visit: &mut dyn FnMut(&mut u32)) {
    for p in paragraphs {
        for r in (p.range_tags.iter_mut()).filter(|r| tc::is_tracking_tag(r.tag)) {
            let mut change = r.tag & 0x00ff_ffff;
            visit(&mut change);
            r.tag = (r.tag & 0xff00_0000) | change;
        }
        for entry in p.tracking.iter_mut().flat_map(|t| &mut t.items) {
            match &mut entry.item {
                TrackedItem::Begin { change, .. } | TrackedItem::End { change, .. } => {
                    visit(change);
                }
                TrackedItem::Hidden(f) | TrackedItem::Break(f) => {
                    each_change(std::slice::from_mut(f.as_mut()), visit)
                }
            }
        }
        let _ = visit_owned(p, &mut |children, _, _| {
            each_change(children, visit);
            Ok(())
        });
    }
}

fn referenced(paragraphs: &mut [Paragraph], ids: &mut std::collections::BTreeSet<u32>) {
    each_change(paragraphs, &mut |change| {
        ids.insert(*change);
    });
}

fn document_references(doc: &mut Document) -> std::collections::BTreeSet<u32> {
    let mut ids = std::collections::BTreeSet::new();
    for section in &mut doc.sections {
        referenced(&mut section.paragraphs, &mut ids);
        for master in &mut section.section_def.master_pages {
            referenced(&mut master.paragraphs, &mut ids);
        }
    }
    ids
}

/// 붙일 조각의 변경 기록 가운데 문서에도 있는 기록과 그 지운 글을 조각에서 뺀다. 이 조각에만 남은 기록은 여기서 빼면
/// 지운 글이 어디에도 남지 않으므로 그대로 둔다. `moves`면 원래 글이 곧 없어지므로 문서에 있는 기록도 둔다. 문서에서
/// 이미 없앤 기록은 늘 뺀다.
pub(super) fn drop_copied_history(doc: &mut Document, copied: &mut [Paragraph], moves: bool) {
    use std::collections::BTreeSet;
    fn ids_in(p: &mut Paragraph) -> BTreeSet<u32> {
        let mut ids = BTreeSet::new();
        referenced(std::slice::from_mut(p), &mut ids);
        ids
    }
    fn strip(paragraphs: &mut [Paragraph], dropped: &BTreeSet<u32>) {
        for p in paragraphs {
            if ids_in(p).is_disjoint(dropped) {
                continue;
            }
            p.range_tags.retain(|r| {
                !tc::is_tracking_tag(r.tag) || !dropped.contains(&(r.tag & 0x00ff_ffff))
            });
            if let Some(tracking) = &mut p.tracking {
                // 번호 없는 문단 경계는 바로 앞 지운 글을 따른다.
                let mut kept = false;
                tracking.items.retain_mut(|entry| match &mut entry.item {
                    TrackedItem::Begin { change, .. } | TrackedItem::End { change, .. } => {
                        !dropped.contains(change)
                    }
                    TrackedItem::Hidden(original) | TrackedItem::Break(original) => {
                        let ids = ids_in(original);
                        if !ids.is_empty() {
                            kept = !ids.is_subset(dropped);
                        }
                        strip(std::slice::from_mut(original), dropped);
                        kept
                    }
                });
                tracking.hwpx_source_lines.clear();
                if tracking.items.is_empty() {
                    p.tracking = None;
                }
            }
            let _ = visit_owned(p, &mut |children, _, _| {
                strip(children, dropped);
                Ok(())
            });
        }
    }
    let mut ids = BTreeSet::new();
    referenced(copied, &mut ids);
    if ids.is_empty() {
        return;
    }
    let last = tc::change_records(&doc.doc_info).count() as u32;
    let kept = document_references(doc);
    ids.retain(|id| *id > last || (!moves && kept.contains(id)));
    strip(copied, &ids);
}

// 기록 하나를 문서에서 없애고 뒤 기록 번호를 당긴다. 처리한 범위 수와 바뀐 바탕쪽의 구역을 돌려준다.
fn remove_change(
    doc: &mut Document,
    id: u32,
    decision: Option<&overlap::Decision>,
    masters: &mut Vec<usize>,
) -> Result<usize, HwpError> {
    let mut found = 0;
    for (section_idx, section) in doc.sections.iter_mut().enumerate() {
        let mut raw_master_target = false;
        let mut modified = false;
        if let Some(tail) = &mut section.trailing_lists {
            let master_mask = tail.master_list_mask();
            for (record, master) in tail.records.iter_mut().zip(master_mask) {
                if record.tag_id == crate::parser::tags::HWPTAG_PARA_RANGE_TAG {
                    for r in record.data.chunks_exact_mut(12) {
                        let mut tag = u32::from_le_bytes(r[8..12].try_into().unwrap());
                        if master && tc::is_tracking_tag(tag) && tag & 0x00ff_ffff == id {
                            raw_master_target = true;
                            continue;
                        }
                        remap_tag(&mut tag, id, &mut modified)?;
                        r[8..12].copy_from_slice(&tag.to_le_bytes());
                    }
                }
            }
        }
        let mut master_changed = false;
        for m in &mut section.section_def.master_pages {
            found += visit_paragraph_list(&mut m.paragraphs, id, decision, &mut master_changed)?;
        }
        if master_changed {
            masters.push(section_idx);
            modified = true;
        }
        // 이미 바꾼 바탕쪽의 원본 목록은 결정을 마칠 때 버린다.
        if raw_master_target && !masters.contains(&section_idx) {
            return Err(unsupported());
        }
        found += visit_paragraph_list(&mut section.paragraphs, id, decision, &mut modified)?;
        if modified {
            section.raw_stream = None;
        }
    }
    let index = doc
        .doc_info
        .extra_records
        .iter()
        .enumerate()
        .filter(|(_, r)| r.tag_id == HWPTAG_TRACK_CHANGE)
        .nth(id as usize - 1)
        .ok_or_else(unsupported)?
        .0;
    doc.doc_info.extra_records.remove(index);
    Ok(found)
}

fn mask_hidden_paragraphs(
    paragraphs: &mut [Paragraph],
    editable: bool,
    edits: &[(u32, String, String, usize)],
    seen: &mut [usize],
    count: bool,
) -> Result<bool, HwpError> {
    let mut modified = false;
    for paragraph in paragraphs {
        if let Some(tracking) = &mut paragraph.tracking {
            for entry in &mut tracking.items {
                let TrackedItem::Hidden(original) = &mut entry.item else {
                    continue;
                };
                if !edits.iter().any(|(id, _, _, _)| has_target(original, *id)) {
                    continue;
                }
                let Some(spans) = plain_hidden_spans(original) else {
                    continue;
                };
                let chars: Vec<_> = original.text.chars().collect();
                let mut target = chars.clone();
                let mut touched = false;
                for span in &spans {
                    let source = chars[span.start..span.end].iter().collect::<String>();
                    let mut matching = edits
                        .iter()
                        .enumerate()
                        .filter(|(_, (id, old, _, _))| *id == span.id && *old == source);
                    let Some((index, (_, _, replacement, _))) = matching.next() else {
                        continue;
                    };
                    if !editable
                        || matching.next().is_some()
                        || replacement.chars().count() != span.end - span.start
                    {
                        return Err(unsupported());
                    }
                    for (slot, new) in target[span.start..span.end]
                        .iter_mut()
                        .zip(replacement.chars())
                    {
                        if *slot != new
                            && (slot.is_control()
                                || new.is_control()
                                || *slot == '\u{fffc}'
                                || new == '\u{fffc}')
                        {
                            return Err(unsupported());
                        }
                        *slot = new;
                    }
                    if count {
                        seen[index] += 1;
                    }
                    touched = true;
                }
                if touched {
                    // 문서 번호·검토자·원문 순서를 보존한다. 대체 문자가 두 UTF-16 단위여도 조각 끝을 다시 맞춘다.
                    let mut history = original.tracking.take().ok_or_else(unsupported)?;
                    for (at, (old, new)) in chars.iter().zip(&target).enumerate() {
                        if old != new
                            && original.replace_text_inheriting_char_shapes(at, 1, &new.to_string())
                                != 1
                        {
                            return Err(unsupported());
                        }
                    }
                    if original.text.chars().ne(target) {
                        return Err(unsupported());
                    }
                    for (pair, span) in history.items.chunks_exact_mut(2).zip(spans) {
                        pair[0].pos = axis(original, span.start);
                        pair[1].pos = axis(original, span.end);
                    }
                    original.tracking = Some(history);
                    modified = true;
                }
            }
        }
        visit_owned(paragraph, &mut |children, writable, master_copy| {
            modified |= mask_hidden_paragraphs(
                children,
                editable && writable,
                edits,
                seen,
                count && !master_copy,
            )?;
            Ok(())
        })?;
    }
    Ok(modified)
}

/// 본문 문단에 놓인 표의 (구역, 문단, 컨트롤) 자리.
fn table_places(document: &Document) -> impl Iterator<Item = (usize, usize, usize)> + '_ {
    document
        .sections
        .iter()
        .enumerate()
        .flat_map(|(s, section)| {
            section
                .paragraphs
                .iter()
                .enumerate()
                .flat_map(move |(p, paragraph)| {
                    paragraph
                        .controls
                        .iter()
                        .enumerate()
                        .filter(|(_, control)| matches!(control, Control::Table(_)))
                        .map(move |(c, _)| (s, p, c))
                })
        })
}

impl DocumentCore {
    /// 문서를 고친 사본으로 바꾸고 앞 문서를 돌려준다. 글이 늘거나 준 표라는 표시는 표의 메모리 주소에
    /// 걸려 있어 사본에 옮겨 적는다. 배치 안에서는 아직 쪽을 나누지 않아, 표시를 잃으면 옛 높이가 남는다.
    /// 표가 놓인 자리가 달라진 사본에는 옮기지 않는다.
    pub(super) fn swap_document(&mut self, document: Document) -> Document {
        let marks = self.text_reflowed_table_paths_for_snapshot();
        let same = table_places(&self.document).eq(table_places(&document));
        let previous = std::mem::replace(&mut self.document, document);
        if same {
            self.restore_text_reflowed_tables_from_snapshot(&marks);
        }
        previous
    }

    // 바탕쪽을 바꾼 뒤에도 HWP가 원본 레코드를 다시 쓰지 않게 한다.
    // 새 문서를 설치하는 동안 원본을 보관해 어느 구역이든 해제하지 못하면 함께 원복한다.
    pub(super) fn install_review_document(
        &mut self,
        candidate: crate::model::document::Document,
        masters: &[usize],
    ) -> Result<crate::model::document::Document, HwpError> {
        let sealed = !masters.is_empty()
            && crate::model::section_tail::validate_preservation(&self.document).is_ok();
        let original = self.swap_document(candidate);
        for &section in masters {
            if let Err(error) = self.release_raw_master_pages(section) {
                self.swap_document(original);
                return Err(error);
            }
            self.sync_section_def_controls_from_section(section);
        }
        if sealed {
            let digest = crate::model::section_tail::projection_digest(&self.document);
            for section in &mut self.document.sections {
                if let Some(tail) = section.trailing_lists.as_mut() {
                    tail.projection_seal = Some(digest);
                }
            }
        }
        Ok(original)
    }

    /// 개인 정보 찾기가 보이지 않는 원문까지 확인해야 하는지 먼저 살핀다.
    pub fn has_hidden_review_text(&self) -> bool {
        tc::change_records(&self.document.doc_info).any(|record| {
            tc::change_attrs_from_record(&record.data)
                .is_some_and(|a| a.hide && matches!(a.kind.as_str(), "Insert" | "Delete"))
        })
    }

    /// 검토 기록의 원문만 같은 위치에서 마스킹해 제안·작성자·서식을 보존한다.
    pub fn mask_hidden_review_text(
        &mut self,
        edits: &[(u32, String, String, usize)],
    ) -> Result<(), HwpError> {
        if edits.is_empty() {
            return Ok(());
        }
        if self.document.header.distribution {
            return Err(unsupported());
        }
        let mut doc = self.document.clone();
        let mut seen = vec![0; edits.len()];
        let mut masters = Vec::new();
        for (index, section) in doc.sections.iter_mut().enumerate() {
            // 원본 HWP의 목록을 그대로 다시 쓰면 그 안의 바꾸기 전 원문이 되살아난다.
            if section.trailing_lists.as_ref().is_some_and(|tail| {
                tail.records
                    .iter()
                    .zip(tail.master_list_mask())
                    .filter(|(_, master)| !*master)
                    .map(|(r, _)| r)
                    .filter(|r| r.tag_id == crate::parser::tags::HWPTAG_PARA_RANGE_TAG)
                    .flat_map(|r| r.data.chunks_exact(12))
                    .map(|r| u32::from_le_bytes(r[8..12].try_into().unwrap()))
                    .any(|t| {
                        tc::is_tracking_tag(t)
                            && edits.iter().any(|(id, _, _, _)| *id == t & 0x00ff_ffff)
                    })
            }) {
                return Err(unsupported());
            }
            let mut changed =
                mask_hidden_paragraphs(&mut section.paragraphs, true, edits, &mut seen, true)?;
            let mut master_changed = false;
            for master in &mut section.section_def.master_pages {
                master_changed |=
                    mask_hidden_paragraphs(&mut master.paragraphs, true, edits, &mut seen, true)?;
            }
            if master_changed {
                masters.push(index);
                changed = true;
            }
            if changed {
                section.raw_stream = None
            }
        }
        // 바탕쪽 원본과 본문 안의 같은 사본은 한 곳으로 센다. 미확인 원문이 하나라도 있으면 바꾸지 않는다.
        if seen
            .iter()
            .zip(edits)
            .any(|(actual, (_, _, _, expected))| *expected == 0 || actual != expected)
        {
            return Err(unsupported());
        }
        doc.discard_saved_previews();
        self.install_review_document(doc, &masters).map(|_| ())
    }

    /// 검증된 삽입·삭제의 원문과 결과를 적용한다. 한 부분이라도 해석할 수 없으면 문서 전체를 유지한다.
    pub fn decide_text_change(&mut self, id: u32, accept: bool) -> Result<(), HwpError> {
        self.decide_change(id, accept, false)
    }

    /// 결정을 적용한 문서, 바뀐 바탕쪽이 있는 구역, 없앤 차례의 기록 번호. 열린 문서는 그대로 둔다.
    fn decided_document(
        &self,
        id: u32,
        accept: bool,
        single: bool,
    ) -> Result<(Document, Vec<usize>, Vec<u32>), HwpError> {
        if self.document.header.distribution {
            return Err(unsupported());
        }
        let mut doc = self.document.clone();
        let rec = tc::change_records(&doc.doc_info)
            .nth(
                usize::try_from(id.checked_sub(1).ok_or_else(unsupported)?)
                    .map_err(|_| unsupported())?,
            )
            .ok_or_else(unsupported)?;
        let kind = match rec.data.get(..4) {
            Some([0x10, 0, 0, 0]) => tc::INSERT,
            Some([0x11, 0, 0, 0]) => tc::DELETE,
            Some([0x12, 0, 0, 0]) => tc::CHAR_SHAPE,
            Some([0x13, 0, 0, 0]) => tc::PARA_SHAPE,
            _ => return Err(unsupported()),
        };
        let text = matches!(kind, tc::INSERT | tc::DELETE);
        let decision = text.then(|| overlap::Decision {
            id,
            kind,
            accept,
            hidden: tc::change_records(&doc.doc_info)
                .map(|r| {
                    tc::change_attrs_from_record(&r.data)
                        .filter(|a| a.hide)
                        .and_then(|a| match a.kind.as_str() {
                            "Insert" => Some(tc::INSERT),
                            "Delete" => Some(tc::DELETE),
                            _ => None,
                        })
                })
                .collect(),
        });
        let before = document_references(&mut doc);
        let mut found = if text {
            0
        } else {
            self.apply_verified_format(&mut doc, id, accept)?
        };
        let mut masters = Vec::new();
        found += remove_change(&mut doc, id, decision.as_ref(), &mut masters)?;
        // 기록을 끄고 지워 원문까지 버린 변경은 바꿀 글이 없다. 적용하거나 삽입을 거절하면 기록만 지운다. 되살릴
        // 글이 없는 삭제는 거절하지 않는다.
        let gone = text && !single && (accept || kind == tc::INSERT) && !before.contains(&id);
        if (found == 0 && !gone) || (single && found != 1) {
            return Err(unsupported());
        }
        let mut removed = vec![id];
        // 지운 글에만 걸려 있던 다른 변경은 더 검토할 내용이 없으므로 기록도 없앤다.
        let after = document_references(&mut doc);
        for orphan in before
            .into_iter()
            .filter(|&old| old != id)
            .map(|old| old - u32::from(old > id))
            .filter(|now| !after.contains(now))
            .collect::<Vec<_>>()
            .into_iter()
            .rev()
        {
            remove_change(&mut doc, orphan, None, &mut masters)?;
            removed.push(orphan);
        }
        masters.sort_unstable();
        masters.dedup();
        doc.doc_info.raw_stream_dirty = true;
        if !tc::has_changes(&doc.doc_info) {
            doc.header.flags &= !(1 << 14);
            if let Some(byte) = doc.header.raw_data.as_mut().and_then(|d| d.get_mut(37)) {
                *byte &= !0x40;
            }
        }
        Ok((doc, masters, removed))
    }

    /// 칸·글상자·주석의 글이나 모양을 바꾼 결정은 먼저 그 편집처럼 줄을 다시 짜고 쪽을 나눈다. 기록하며 자란
    /// 글자처럼 취급 표의 높이와 표가 놓인 줄, 뒤 글은 직전에 잰 높이와 견줘야 되돌릴 수 있어, 파생 상태를 새로
    /// 만들기 전에 부른다.
    fn reflow_decided_cells(&mut self, original: &Document) {
        let pairs = (original.sections.iter()).zip(&self.document.sections);
        let mut nested = Vec::new();
        let mut hosts = Vec::new();
        for (section, (before, after)) in pairs.enumerate() {
            if before.paragraphs.len() != after.paragraphs.len() {
                // 본문 문단을 나누거나 합치는 결정은 칸을 바꾸지 않는다.
                return;
            }
            for (para, (old, new)) in before.paragraphs.iter().zip(&after.paragraphs).enumerate() {
                let known = nested.len();
                changed_nested_paragraphs(old, new, &mut Vec::new(), &mut |path| {
                    nested.push((section, para, path.to_vec()));
                });
                if nested.len() > known || !same_content(old, new) {
                    hosts.push((section, para));
                }
            }
        }
        if nested.is_empty() {
            return;
        }
        self.rebuild_resolved_styles();
        self.reflow_after_code_erase(vec![], nested, &[]);
        for (section, para) in hosts {
            self.recompose_paragraph(section, para);
        }
        self.paginate();
    }

    fn decide_change(&mut self, id: u32, accept: bool, single: bool) -> Result<(), HwpError> {
        let (doc, masters, removed) = self.decided_document(id, accept, single)?;
        let original = self.install_review_document(doc, &masters)?;
        self.reflow_decided_cells(&original);
        let mut measured = std::mem::take(&mut self.measured_sections);
        if self.viewport_layout.is_some() || measured.len() != self.document.sections.len() {
            measured.clear();
        }
        for (rows, section) in measured.iter_mut().zip(&self.document.sections) {
            rows.follow_tables(&section.paragraphs);
        }
        self.rebuild_derived_state_after(measured);
        let mut path = Vec::new();
        let mut tables = Vec::new();
        for (section, (before, after)) in original
            .sections
            .iter()
            .zip(&self.document.sections)
            .enumerate()
        {
            for (para, (old, new)) in before.paragraphs.iter().zip(&after.paragraphs).enumerate() {
                let mut inputs = Vec::new();
                changed_table_inputs(old, new, &mut path, &mut inputs);
                tables.extend(inputs.into_iter().map(|p| (section, para, p)));
            }
        }
        for (section, para, path) in tables {
            if let Err(error) = self.recalculate_table_formulas_by_path(section, para, &path, true)
            {
                self.swap_document(original);
                self.rebuild_derived_state();
                return Err(error);
            }
        }
        let log = [self.removed_changes.as_slice(), &removed].concat();
        self.follow_removed_changes(log);
        Ok(())
    }

    /// 문서에서 없앤 기록의 목록을 `log`로 바꾸고, 담아 둔 조각의 기록 번호를 문서와 함께 당긴다. 되돌리기로 목록이
    /// 짧아지면 번호도 되돌린다. 없앤 기록은 어느 기록과도 겹치지 않는 번호로 바꿔 두어 붙일 때 뺀다.
    pub(super) fn follow_removed_changes(&mut self, log: Vec<u32>) {
        const GONE: u32 = 0x0080_0000;
        let old = std::mem::replace(&mut self.removed_changes, log);
        let new = &self.removed_changes;
        let same = old.iter().zip(new).take_while(|(a, b)| a == b).count();
        if same == old.len() && same == new.len() {
            return;
        }
        let mut renumber = |id: &mut u32| {
            for (index, &change) in old.iter().enumerate().skip(same).rev() {
                if *id == GONE + index as u32 {
                    *id = change;
                } else if (change..GONE).contains(&*id) {
                    *id += 1;
                }
            }
            for (index, &change) in new.iter().enumerate().skip(same) {
                if *id == change {
                    *id = GONE + index as u32;
                } else if (change..GONE).contains(&*id) {
                    *id -= 1;
                }
            }
        };
        let saved = self.saved_clipboards.iter_mut().map(|s| &mut s.clipboard);
        for clip in saved.chain([&mut self.clipboard]).flatten() {
            each_change(&mut clip.paragraphs, &mut renumber);
        }
        let swapped = [
            &mut self.table_transpose_clipboard,
            &mut self.aside_table_transpose_clipboard,
        ];
        for transpose in swapped.into_iter().flatten() {
            for paragraphs in transpose.data.cells.iter_mut().flatten() {
                each_change(paragraphs, &mut renumber);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn visible_redaction_preserves_the_order_of_hidden_text_at_its_end() {
        for mask in ['*', '🔒'] {
            let mut core = DocumentCore::new_empty();
            core.create_blank_document_native().unwrap();
            let email = "user@example.com";
            let outside = format!("화면 {email}");
            let deleted = format!("이전 {email} 끝");
            let full = format!("{outside}{deleted}");
            core.document.sections[0].paragraphs[0].insert_text_at(0, &full);
            core.propose_text_change(
                0,
                0,
                &[],
                outside.chars().count(),
                full.chars().count(),
                "",
                "검토자",
                "2026-12-02T06:15:00Z",
            )
            .unwrap();
            core.mask_text_at_path(0, 0, &[], None, 3, email, mask)
                .unwrap();
            core.decide_text_change(1, false).unwrap();
            assert_eq!(
                core.document.sections[0].paragraphs[0].text,
                format!("화면 {}{deleted}", mask.to_string().repeat(email.len()))
            );
        }
    }

    #[test]
    fn redaction_changes_hidden_fragment_but_keeps_review_and_allows_rejection() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        assert!(!core.has_hidden_review_text());
        let original = "문의 user@example.com 끝";
        let masked = format!("문의 {} 끝", "🔒".repeat(16));
        core.document.sections[0].paragraphs[0].insert_text_at(0, original);
        core.propose_text_change(
            0,
            0,
            &[],
            0,
            original.chars().count(),
            "새 연락처",
            "검토자",
            "2026-12-02T06:15:00Z",
        )
        .unwrap();
        assert!(core.has_hidden_review_text());
        let edit = (1, original.to_owned(), masked.clone(), 1);
        let before = format!("{:?}", core.document);
        assert!(core
            .mask_hidden_review_text(&[edit.clone(), (42, "다른 원문".into(), "*****".into(), 1)])
            .is_err());
        assert_eq!(format!("{:?}", core.document), before);
        assert!(core
            .mask_hidden_review_text(&[(1, original.into(), masked.clone(), 2)])
            .is_err());
        assert_eq!(format!("{:?}", core.document), before);
        core.mask_hidden_review_text(&[edit]).unwrap();
        assert_eq!(core.document.sections[0].paragraphs[0].text, "새 연락처");
        assert_eq!(tc::change_records(&core.document.doc_info).count(), 2);
        core.decide_text_change(2, false).unwrap();
        core.decide_text_change(1, false).unwrap();
        assert_eq!(core.document.sections[0].paragraphs[0].text, masked);
    }

    #[test]
    fn rejecting_numeric_cell_typing_refreshes_dependent_formulas() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        let table: serde_json::Value =
            serde_json::from_str(&core.create_table_native(0, 0, 0, 1, 3).unwrap()).unwrap();
        let para = table["paraIdx"].as_u64().unwrap() as usize;
        let ctl = table["controlIdx"].as_u64().unwrap() as usize;
        for (cell, text) in [(0, "10"), (1, "2")] {
            core.insert_text_in_cell_native(0, para, ctl, cell, 0, 0, text)
                .unwrap();
        }
        core.set_table_cell_formula(0, para, ctl, 2, "=SUM(LEFT)", "%g")
            .unwrap();
        core.record_text_edit(
            0,
            para,
            &[(ctl, 0, 0)],
            1,
            2,
            "",
            "김",
            "2026-12-02T06:15:00Z",
            true,
        )
        .unwrap();
        core.recalculate_table_formulas(0, para, ctl, true).unwrap();
        assert_eq!(
            core.code_paragraph_mut(0, para, &[(ctl, 2, 0)])
                .unwrap()
                .text,
            "3"
        );
        core.decide_text_change(1, false).unwrap();
        assert_eq!(
            core.code_paragraph_mut(0, para, &[(ctl, 2, 0)])
                .unwrap()
                .text,
            "12"
        );
    }

    /// 다른 검토자의 글에 걸친 편집을 기록해 `shown`이 되고, 새 기록을 거절하면 앞 글과 기록 수로 돌아간다.
    fn records_then_rejects(
        core: &mut DocumentCore,
        shown: &str,
        edit: impl FnOnce(&mut DocumentCore) -> Result<(), HwpError>,
    ) {
        let before = tc::change_records(&core.document.doc_info).count();
        let text = core.document.sections[0].paragraphs[0].text.clone();
        edit(core).unwrap();
        assert_eq!(core.document.sections[0].paragraphs[0].text, shown);
        while tc::change_records(&core.document.doc_info).count() > before {
            let id = tc::change_records(&core.document.doc_info).count() as u32;
            core.decide_text_change(id, false).unwrap();
        }
        assert_eq!(core.document.sections[0].paragraphs[0].text, text);
    }

    /// 기록하는 편집도 고친 문단만 다시 짠다. 구역 전체를 다시 짜면 1,600곳 바꾸기가 6초에서 48초로 늘어난다.
    #[test]
    fn recording_lays_out_only_the_edited_paragraph() {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().unwrap();
        for para in 0..4 {
            doc.insert_text_native(0, para, 0, "가나다").unwrap();
            doc.split_paragraph_native(0, para, 3, None).unwrap();
        }
        doc.begin_batch_native().unwrap();
        doc.record_text_edit(0, 1, &[], 1, 2, "라", "나", "2026-12-24T00:00:00Z", true)
            .unwrap();
        doc.record_text_edit(0, 3, &[], 0, 0, "마", "나", "2026-12-24T00:00:00Z", true)
            .unwrap();
        assert_eq!(
            doc.dirty_paragraphs[0],
            Some(vec![false, true, false, true, false])
        );
        doc.end_batch_native().unwrap();
    }

    /// 글자처럼 취급 표의 칸에 기록하며 줄을 늘리면 기록하지 않을 때처럼 뒤 글이 표 아래로 내려간다.
    #[test]
    fn recording_in_an_inline_table_moves_the_text_below_it() {
        let line_end = |tracked: bool| {
            let mut doc = DocumentCore::new_empty();
            doc.create_blank_document_native().unwrap();
            doc.create_table_ex_native(0, 0, 0, 1, 1, true, Some(&[6000]), None)
                .unwrap();
            let table = doc.document.sections[0].paragraphs[0]
                .controls
                .iter()
                .position(|c| matches!(c, Control::Table(_)))
                .unwrap();
            doc.insert_text_in_cell_native(0, 0, table, 0, 0, 0, "가")
                .unwrap();
            let path = [(table, 0, 0)];
            let text = "나".repeat(40);
            if tracked {
                doc.record_text_edit(0, 0, &path, 1, 1, &text, "나", "2026-12-24T00:00:00Z", true)
                    .unwrap();
            } else {
                doc.insert_text_in_cell_by_path(0, 0, &path, 1, &text)
                    .unwrap();
            }
            doc.document.sections[0].paragraphs[0].line_segs[0].line_height
        };
        assert_eq!(line_end(true), line_end(false));
    }

    #[test]
    fn live_typing_can_extend_edit_and_erase_its_own_insertion() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.document.sections[0].paragraphs[0].insert_text_at(0, "원문");
        let when = "2026-12-02T06:15:00Z";
        for (a, b, t) in [(1, 1, "한"), (2, 2, "국"), (2, 3, "글😀"), (2, 3, "")] {
            core.record_text_edit(0, 0, &[], a, b, t, "김", when, true)
                .unwrap();
        }
        assert_eq!(core.document.sections[0].paragraphs[0].text, "원한😀문");
        assert_eq!(tc::change_records(&core.document.doc_info).count(), 1);
        // 다른 검토자가 넣은 글을 바꾸면 그 글과 표시를 지운 원문에 담아 기록하고, 거절하면 되살린다.
        records_then_rejects(&mut core, "원한외문", |core| {
            core.record_text_edit(0, 0, &[], 2, 3, "외", "이", when, true)
        });
        core.record_text_edit(0, 0, &[], 1, 3, "", "김", when, true)
            .unwrap();
        assert_eq!(core.document.sections[0].paragraphs[0].text, "원문");
        assert_eq!(tc::change_records(&core.document.doc_info).count(), 0);
    }

    #[test]
    fn rejecting_recorded_deletions_restores_tabs_and_text_after_inline_controls() {
        let date = "2026-12-02T06:15:00Z";
        for (original, deletions, edited, footnote) in [
            ("앞가\t나사뒤", &[(1, 4), (2, 3)][..], "앞사", false),
            ("앞가\t", &[(2, 3)], "앞가", false),
            ("가나다라마바사", &[(3, 5)], "가나다바사", true),
        ] {
            let mut core = DocumentCore::new_empty();
            core.create_blank_document_native().unwrap();
            core.insert_text_native(0, 0, 0, original).unwrap();
            if footnote {
                core.insert_footnote_native(0, 0, 1).unwrap();
            }
            for &(from, to) in deletions {
                core.record_text_edit(0, 0, &[], from, to, "", "검토자", date, true)
                    .unwrap();
            }

            for format in ["live", "HWP", "HWPX"] {
                let mut reviewed = match format {
                    "HWP" => DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap(),
                    "HWPX" => {
                        DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap()
                    }
                    _ => {
                        let mut copy = DocumentCore::new_empty();
                        copy.set_document(core.document.clone());
                        copy
                    }
                };
                assert_eq!(reviewed.document.sections[0].paragraphs[0].text, edited);
                for step in 0..deletions.len() {
                    reviewed
                        .decide_text_change(1, false)
                        .unwrap_or_else(|error| {
                            panic!("format={format} original={original:?} step={step}: {error}")
                        });
                }
                let paragraph = &reviewed.document.sections[0].paragraphs[0];
                assert_eq!(paragraph.text, original, "format={format}");
                assert!(!tc::has_changes(&reviewed.document.doc_info));
                if footnote {
                    let position = paragraph
                        .controls
                        .iter()
                        .zip(paragraph.control_edit_positions())
                        .find_map(|(control, pos)| {
                            matches!(control, Control::Footnote(_)).then_some(pos)
                        });
                    assert_eq!(position, Some(1), "format={format}");
                }
            }
        }
    }

    #[test]
    fn reviewed_typing_and_rejection_keep_a_separate_hyperlink() {
        use crate::document_core::hyperlink::HyperlinkTarget;
        let link = HyperlinkTarget::body(0, 0);
        let when = "2026-12-02T06:15:00Z";
        for hwp in [false, true] {
            let mut core = DocumentCore::new_empty();
            core.create_blank_document_native().unwrap();
            core.document.sections[0].paragraphs[0].insert_text_at(0, "앞문장 출처 뒷문장");
            core.insert_hyperlink_native(&link, 4, 6, "https://example.com")
                .unwrap();
            core.record_text_edit(0, 0, &[], 0, 1, "새", "김", when, true)
                .unwrap();
            core.record_text_edit(0, 0, &[], 9, 10, "끝", "김", when, true)
                .unwrap();
            let reopened = if hwp {
                crate::parser::parse_hwp(
                    &crate::serializer::serialize_document(&core.document).unwrap(),
                )
                .unwrap()
            } else {
                crate::parser::hwpx::parse_hwpx(
                    &crate::serializer::hwpx::serialize_hwpx(&core.document).unwrap(),
                )
                .unwrap()
            };
            core.set_document(reopened);
            assert_eq!(
                core.document.sections[0].paragraphs[0].text,
                "새문장 출처 뒷문끝"
            );
            for id in [4, 3, 2, 1] {
                core.decide_text_change(id, false).unwrap();
            }
            assert_eq!(
                core.document.sections[0].paragraphs[0].text,
                "앞문장 출처 뒷문장"
            );
            let links = core.hyperlinks_native(&link).unwrap();
            assert_eq!(links.len(), 1);
            assert_eq!(
                (links[0].start, links[0].end, links[0].text.as_str()),
                (4, 6, "출처")
            );
        }
    }

    #[test]
    fn live_typing_replaces_own_insertions_and_originals_as_one_range() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.document.sections[0].paragraphs[0].insert_text_at(0, "앞가나뒤");
        let when = "2026-12-02T06:15:00Z";
        core.record_text_edit(0, 0, &[], 2, 2, "추가", "김", when, true)
            .unwrap();
        records_then_rejects(&mut core, "앞덮기뒤", |core| {
            core.record_text_edit(0, 0, &[], 1, 5, "덮기", "이", when, true)
        });
        core.record_text_edit(0, 0, &[], 1, 5, "교체", "김", when, true)
            .unwrap();
        assert_eq!(core.document.sections[0].paragraphs[0].text, "앞교체뒤");
        while tc::has_changes(&core.document.doc_info) {
            let id = tc::change_records(&core.document.doc_info).count() as u32;
            core.decide_text_change(id, false).unwrap();
        }
        assert_eq!(core.document.sections[0].paragraphs[0].text, "앞가나뒤");
    }

    #[test]
    fn live_typing_keeps_source_order_for_adjacent_deletions_and_neighbor_insertions() {
        for backward in [false, true] {
            let mut core = DocumentCore::new_empty();
            core.create_blank_document_native().unwrap();
            core.document.sections[0].paragraphs[0].insert_text_at(0, "앞가나뒤");
            let when = "2026-12-02T06:15:00Z";
            for i in [if backward { 2 } else { 1 }, 1] {
                core.record_text_edit(0, 0, &[], i, i + 1, "", "김", when, true)
                    .unwrap();
            }
            core.record_text_edit(0, 0, &[], 1, 1, "끝", "김", when, true)
                .unwrap();
            assert_eq!(core.document.sections[0].paragraphs[0].text, "앞끝뒤");
            for id in [3, 2, 1] {
                core.decide_text_change(id, false).unwrap();
            }
            assert_eq!(core.document.sections[0].paragraphs[0].text, "앞가나뒤");
        }
    }

    #[test]
    fn adjacent_deletions_stay_separate_after_hwp_and_hwpx_reopen() {
        for hwp in [true, false] {
            for (first, kept) in [(1, "앞가뒤"), (2, "앞나뒤")] {
                let mut core = DocumentCore::new_empty();
                core.create_blank_document_native().unwrap();
                core.document.sections[0].paragraphs[0].insert_text_at(0, "앞가나뒤");
                for (author, date) in [
                    ("김", "2026-12-02T06:15:00Z"),
                    ("이", "2026-12-02T06:16:00Z"),
                ] {
                    core.record_text_edit(0, 0, &[], 1, 2, "", author, date, true)
                        .unwrap();
                }
                let doc = if hwp {
                    crate::parser::parse_hwp(
                        &crate::serializer::serialize_document(&core.document).unwrap(),
                    )
                    .unwrap()
                } else {
                    crate::parser::hwpx::parse_hwpx(
                        &crate::serializer::hwpx::serialize_hwpx(&core.document).unwrap(),
                    )
                    .unwrap()
                };
                core.set_document(doc);
                core.decide_text_change(first, false).unwrap();
                assert_eq!(core.document.sections[0].paragraphs[0].text, kept);
                core.decide_text_change(1, true).unwrap();
                assert_eq!(core.document.sections[0].paragraphs[0].text, kept);
                assert_eq!(tc::change_records(&core.document.doc_info).count(), 0);
            }
        }
    }

    #[test]
    fn rejecting_a_change_after_letter_conversion_keeps_the_split_voicing_mark() {
        for typed in [true, false] {
            let mut core = DocumentCore::new_empty();
            core.create_blank_document_native().unwrap();
            core.document.sections[0].paragraphs[0].insert_text_at(0, "ガ뒤");
            let (end, text) = if typed { (1, "새") } else { (2, "") };
            core.record_text_edit(0, 0, &[], 1, end, text, "김", "2026-12-02T06:15:00Z", false)
                .unwrap();
            core.convert_letters_at_path(0, 0, &[], None, &[(0, "ガ".into(), "ｶﾞ".into())])
                .unwrap();
            core.decide_text_change(1, false).unwrap();
            assert_eq!(core.document.sections[0].paragraphs[0].text, "ｶﾞ뒤");
        }
    }

    #[test]
    fn creates_paired_proposal_and_preserves_original_text() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.document.sections[0].paragraphs[0].insert_text_at(0, "연구제안서");
        core.propose_text_change(0, 0, &[], 2, 4, "계획", "검토자", "2026-12-02T06:15:00Z")
            .unwrap();
        let p = &core.document.sections[0].paragraphs[0];
        assert_eq!(p.text, "연구계획서");
        let items = &p.tracking.as_ref().unwrap().items;
        assert!(matches!(&items[0].item, TrackedItem::Hidden(original) if original.text=="제안"));
        assert_eq!(tc::change_records(&core.document.doc_info).count(), 2);
        assert_eq!(tc::author_records(&core.document.doc_info).count(), 1);
        records_then_rejects(&mut core, "연구겹침획서", |core| {
            core.propose_text_change(0, 0, &[], 2, 3, "겹침", "별도", "2026-12-02T06:15:00Z")
        });
        let p = &core.document.sections[0].paragraphs[0];
        let items = &p.tracking.as_ref().unwrap().items;
        assert!(matches!(&items[0].item, TrackedItem::Hidden(original) if original.text=="제안"));
    }
    #[test]
    fn separate_proposals_in_one_paragraph_keep_the_other_original() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.document.sections[0].paragraphs[0].insert_text_at(0, "가나다라마바사");
        core.propose_text_change(0, 0, &[], 1, 2, "둘", "가", "2026-12-02T06:15:00Z")
            .unwrap();
        core.propose_text_change(0, 0, &[], 4, 5, "다섯", "나", "2026-12-02T06:16:00Z")
            .unwrap();
        let ids: Vec<_> = tc::change_records(&core.document.doc_info)
            .map(|r| tc::change_attrs_from_record(&r.data).unwrap().author_id)
            .collect();
        assert_eq!(ids, [1, 1, 2, 2]);
        core.decide_text_change(1, false).unwrap();
        core.decide_text_change(1, false).unwrap();
        assert_eq!(
            core.document.sections[0].paragraphs[0].text,
            "가나다라다섯바사"
        );
        assert_eq!(tc::change_records(&core.document.doc_info).count(), 2);
    }
    #[test]
    fn individual_decisions_survive_hwp_and_hwpx() {
        for accept in [true, false] {
            for hwp in [true, false] {
                let mut core = DocumentCore::new_empty();
                core.create_blank_document_native().unwrap();
                core.document.sections[0].paragraphs[0].insert_text_at(0, "연구제안서");
                core.propose_text_change(0, 0, &[], 2, 4, "계획", "검토자", "2026-12-02T06:15:00Z")
                    .unwrap();
                let reload = |c: &mut DocumentCore| {
                    let doc = if hwp {
                        crate::parser::parse_hwp(
                            &crate::serializer::serialize_document(&c.document).unwrap(),
                        )
                        .unwrap()
                    } else {
                        crate::parser::hwpx::parse_hwpx(
                            &crate::serializer::hwpx::serialize_hwpx(&c.document).unwrap(),
                        )
                        .unwrap()
                    };
                    c.set_document(doc);
                };
                reload(&mut core);
                assert_eq!(core.document.sections[0].paragraphs[0].text, "연구계획서");
                core.decide_text_change(1, accept).unwrap();
                reload(&mut core);
                core.decide_text_change(1, accept).unwrap();
                reload(&mut core);
                assert_eq!(
                    core.document.sections[0].paragraphs[0].text,
                    if accept {
                        "연구계획서"
                    } else {
                        "연구제안서"
                    }
                );
                assert_eq!(tc::change_records(&core.document.doc_info).count(), 0);
            }
        }
    }

    #[test]
    fn accepting_formatted_insertion_keeps_the_separate_format_change() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가나다라마바사").unwrap();
        let date = "2026-12-02T06:15:00Z";
        core.record_text_edit(0, 0, &[], 2, 2, "검수", "검토자", date, true)
            .unwrap();
        let old = core.document.sections[0].paragraphs[0]
            .char_shape_id_at(2)
            .unwrap();
        core.apply_char_format_native(0, 0, 2, 4, r#"{"fontSize":2600}"#)
            .unwrap();
        let new = core.document.sections[0].paragraphs[0]
            .char_shape_id_at(2)
            .unwrap();
        let format = serde_json::json!([{
            "kind": "CharShape", "sectionIndex": 0, "paragraphIndex": 0,
            "charOffset": 2, "endCharOffset": 4,
            "previousShapeId": old, "currentShapeId": new
        }]);
        assert_ne!(old, new);
        core.record_format_changes_json(&format.to_string(), "검토자", date)
            .unwrap();
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
            let old = reopened.document.sections[0].paragraphs[0]
                .char_shape_id_at(1)
                .unwrap();
            let new = reopened.document.sections[0].paragraphs[0]
                .char_shape_id_at(2)
                .unwrap();
            assert_ne!(old, new);
            // 넣은 글을 거절하면 그 글에만 걸린 서식 변경도 함께 사라진다.
            let (rejected, ..) = reopened.decided_document(1, false, false).unwrap();
            assert_eq!(rejected.sections[0].paragraphs[0].text, "가나다라마바사");
            assert_eq!(tc::change_records(&rejected.doc_info).count(), 0);
            reopened.decide_text_change(1, true).unwrap();
            assert_eq!(tc::change_records(&reopened.document.doc_info).count(), 1);
            let p = &reopened.document.sections[0].paragraphs[0];
            assert_eq!(p.text, "가나검수다라마바사");
            assert_eq!(p.char_shape_id_at(2), Some(new));
            assert_eq!(p.char_shape_id_at(3), Some(new));
            reopened.decide_text_change(1, false).unwrap();
            let p = &reopened.document.sections[0].paragraphs[0];
            assert_eq!(p.text, "가나검수다라마바사");
            assert_eq!(p.char_shape_id_at(2), Some(old));
            assert_eq!(p.char_shape_id_at(3), Some(old));
            assert_eq!(tc::change_records(&reopened.document.doc_info).count(), 0);
        }
    }

    #[test]
    fn independent_decision_preserves_other_hancom_changes() {
        fn subject(doc: &crate::model::document::Document) -> &str {
            let table = doc.sections[0].paragraphs[0]
                .controls
                .iter()
                .find_map(|control| match control {
                    Control::Table(table) => Some(table),
                    _ => None,
                })
                .expect("한컴 원본의 첫 표");
            &table.cell_at(0, 0).expect("제목 셀").paragraphs[0].text
        }

        let bytes=include_bytes!("../../../tests/fixtures/issue5169_tracked_visibility/issue5169_viewtext_changetracking.hwpx");
        for id in [11u32, 12] {
            let mut core = DocumentCore::new_empty();
            core.set_document(crate::parser::hwpx::parse_hwpx(bytes).unwrap());
            assert_eq!(subject(&core.document), "연구계획서");
            let original: Vec<_> = tc::change_records(&core.document.doc_info)
                .map(|r| r.data.clone())
                .collect();
            assert!(core.decide_text_change(27, false).is_err());
            assert_eq!(tc::change_records(&core.document.doc_info).count(), 229);
            core.decide_text_change(id, false).unwrap();
            let expected = if id == 11 {
                "연구제안계획서"
            } else {
                "연구서"
            };
            assert_eq!(subject(&core.document), expected);
            let after: Vec<_> = tc::change_records(&core.document.doc_info)
                .map(|r| r.data.clone())
                .collect();
            assert_eq!(
                after,
                original
                    .into_iter()
                    .enumerate()
                    .filter_map(|(i, r)| (i + 1 != id as usize).then_some(r))
                    .collect::<Vec<_>>()
            );
            let reload = crate::parser::hwpx::parse_hwpx(
                &crate::serializer::hwpx::serialize_hwpx(&core.document).unwrap(),
            )
            .unwrap();
            assert_eq!(subject(&reload), expected);
            let binary = crate::serializer::cfb_writer::serialize_hwp(&core.document).unwrap();
            assert_eq!(
                subject(&crate::parser::parse_hwp(&binary).unwrap()),
                expected
            );
        }
    }
}
