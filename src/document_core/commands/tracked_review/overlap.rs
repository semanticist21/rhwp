//! 여러 변경이 겹친 문단에서 한 변경만 처리한다.
//!
//! 편집 IR은 숨은 원문을 보이는 글 사이의 조각으로 둔다. 겹친 변경의 표지는 조각 안팎을 넘나들며 짝을
//! 이루므로, 그 변경이 닿는 조각만 문단에 펴고 표지와 글을 처리한 뒤 남은 삭제 표지대로 다시 접는다.
use super::*;

/// 검토자의 결정 하나. `hidden`은 기록 번호 순서로, 글을 숨기는 기록의 종류다.
pub(super) struct Decision {
    pub id: u32,
    pub kind: u8,
    pub accept: bool,
    pub hidden: Vec<Option<u8>>,
}

impl Decision {
    fn hides(&self, kind: u8, change: u32) -> bool {
        change
            .checked_sub(1)
            .and_then(|i| self.hidden.get(i as usize))
            .is_some_and(|k| *k == Some(kind))
    }

    fn is_mark(&self, item: &TrackedItem, begin: bool) -> bool {
        matches!(key(item), Some((b, kind, change, _)) if b == begin && kind == self.kind && change == self.id)
    }

    fn begins(&self, item: &TrackedItem, pair: u32) -> bool {
        self.is_mark(item, true) && key(item).is_some_and(|(_, _, _, mark)| mark == pair)
    }
}

/// 항목이나 그 숨은 조각에서 `wanted`인 마지막 표지의 번호.
fn last_mark(entry: &TrackedAt, wanted: impl Fn(&TrackedItem) -> bool) -> Option<u32> {
    let found = match &entry.item {
        TrackedItem::Hidden(f) => f
            .tracking
            .iter()
            .flat_map(|t| &t.items)
            .map(|at| &at.item)
            .rfind(|item| wanted(item)),
        item => Some(item).filter(|item| wanted(item)),
    };
    found.and_then(key).map(|(_, _, _, mark)| mark)
}

/// 문단의 변경 추적 항목을 편 순서의 표지. `inner`면 숨은 조각 안에 있던 표지다.
struct Mark {
    pos: u32,
    item: TrackedItem,
    inner: bool,
}

fn length(p: &Paragraph) -> u32 {
    p.stream_len()
}

/// 저장 축의 정확한 자리에서 나눈다. 영역 태그나 하이퍼링크를 가르거나 자리가 어긋나면 거절한다.
/// 책갈피·메모·누름틀 안에서 나눈 두 쪽은 다시 이으면 필드가 되살아난다. 한쪽을 떼어 내는 쪽은 [`cut_span`]이 가린다.
fn split_exact(p: &mut Paragraph, pos: u32) -> Result<Paragraph, HwpError> {
    let total = length(p);
    if pos > total
        || p.range_tags.iter().any(|r| r.start < pos && pos < r.end)
        || inside_closed_field(p, pos)
    {
        return Err(unsupported());
    }
    let right = p.split_at_stream(pos);
    if length(p) != pos || length(&right) != total - pos {
        return Err(unsupported());
    }
    Ok(right)
}

fn key(item: &TrackedItem) -> Option<(bool, u8, u32, u32)> {
    match *item {
        TrackedItem::Begin { kind, change, mark } => Some((true, kind, change, mark)),
        TrackedItem::End {
            kind, change, mark, ..
        } => Some((false, kind, change, mark)),
        _ => None,
    }
}

fn ends_paragraph(item: &TrackedItem) -> bool {
    matches!(item, TrackedItem::End { paraend: true, .. })
}

/// 항목 하나를 표지로 편다. 조각은 자기 글을 문단에 넣고 안쪽 표지를 내놓는다.
fn unfold(
    p: &mut Paragraph,
    entry: TrackedAt,
    shift: &mut u32,
    out: &mut Vec<Mark>,
) -> Result<(), HwpError> {
    let pos = entry.pos + *shift;
    let TrackedItem::Hidden(mut fragment) = entry.item else {
        out.push(Mark {
            pos,
            item: entry.item,
            inner: false,
        });
        return Ok(());
    };
    let width = length(&fragment);
    for at in fragment.tracking.take().into_iter().flat_map(|t| t.items) {
        if key(&at.item).is_none() || at.pos > width {
            return Err(unsupported());
        }
        out.push(Mark {
            pos: pos + at.pos,
            item: at.item,
            inner: true,
        });
    }
    if width > 0 {
        let right = split_exact(p, pos)?;
        p.merge_from(&fragment);
        p.merge_from(&right);
        if length(p) != pos + width + length(&right) {
            return Err(unsupported());
        }
        *shift += width;
    }
    Ok(())
}

/// 남은 숨김 표지대로 글을 다시 조각에 담는다.
fn fold(
    p: &mut Paragraph,
    marks: Vec<Mark>,
    decision: &Decision,
) -> Result<Vec<TrackedAt>, HwpError> {
    let mut out: Vec<TrackedAt> = Vec::new();
    let mut open: Vec<(u8, u32, u32)> = Vec::new();
    let mut fragment: Vec<TrackedAt> = Vec::new();
    let mut start = 0;
    let mut removed = 0;
    for mark in marks {
        let pos = mark.pos - removed;
        let hides = mark.inner
            && matches!(key(&mark.item), Some((_, kind, change, _)) if decision.hides(kind, change));
        let Some((begin, kind, change, id)) = key(&mark.item).filter(|_| hides) else {
            if open.is_empty() {
                out.push(TrackedAt {
                    pos,
                    item: mark.item,
                });
            } else if matches!(mark.item, TrackedItem::Break(_)) {
                return Err(unsupported());
            } else {
                fragment.push(TrackedAt {
                    pos: pos - start,
                    item: mark.item,
                });
            }
            continue;
        };
        if begin {
            if open.is_empty() {
                start = pos;
            }
            open.push((kind, change, id));
        }
        fragment.push(TrackedAt {
            pos: pos - start,
            item: mark.item,
        });
        if !begin {
            let at = open
                .iter()
                .rposition(|&o| o == (kind, change, id))
                .ok_or_else(unsupported)?;
            open.remove(at);
            if open.is_empty() {
                let mut body = if pos > start {
                    cut_span(p, start, pos)?
                } else {
                    let mut empty = Paragraph::new_empty_like(p);
                    empty.char_shapes = vec![crate::model::paragraph::CharShapeRef {
                        start_pos: 0,
                        char_shape_id: p
                            .char_shape_id_at(p.utf16_pos_to_char_idx(pos))
                            .unwrap_or_default(),
                    }];
                    empty
                };
                body.tracking = Some(Box::new(tc::ParagraphTracking {
                    items: std::mem::take(&mut fragment),
                    ..Default::default()
                }));
                out.push(TrackedAt {
                    pos: start,
                    item: TrackedItem::Hidden(Box::new(body)),
                });
                removed += pos - start;
            }
        }
    }
    if open.is_empty() {
        Ok(out)
    } else {
        Err(unsupported())
    }
}

/// `at` 앞의 저장 문단 끝에서 닫히는 표지 가운데 `wanted`가 있는가. `at`은 숨은 문단 경계나 목록의 끝이다.
fn reaches(
    items: &[TrackedAt],
    at: usize,
    pos: u32,
    wanted: impl Fn(&TrackedItem) -> bool,
) -> bool {
    for entry in items[..at].iter().rev() {
        if entry.pos != pos {
            return false;
        }
        match &entry.item {
            TrackedItem::Break(_) => return false,
            TrackedItem::Hidden(f) => {
                let width = length(f);
                if f.tracking
                    .iter()
                    .flat_map(|t| &t.items)
                    .any(|at| at.pos >= width && wanted(&at.item))
                {
                    return true;
                }
                // 글이 든 조각 앞의 표지는 문단 끝에 닿지 않는다.
                if width > 0 {
                    return false;
                }
            }
            item if wanted(item) => return true,
            _ => {}
        }
    }
    false
}

/// 문단 경계가 사라지면 그 끝을 덮던 범위는 더는 문단 끝을 덮지 않는다. 앞선 숨은 경계의 범위는 그대로 둔다.
fn forget_end(items: &mut [TrackedAt], pos: u32) {
    fn forget(item: &mut TrackedItem) {
        if let TrackedItem::End { paraend, .. } = item {
            *paraend = false;
        }
    }
    for entry in items.iter_mut().rev().take_while(|e| e.pos == pos) {
        match &mut entry.item {
            TrackedItem::Break(_) => return,
            TrackedItem::Hidden(f) => {
                let width = length(f);
                let inner = f.tracking.iter_mut().flat_map(|t| &mut t.items);
                inner
                    .filter(|at| at.pos >= width)
                    .for_each(|at| forget(&mut at.item));
                if width > 0 {
                    return;
                }
            }
            item => forget(item),
        }
    }
}

/// 숨은 문단 경계를 되살려 뒤 문단을 나눈다.
fn reopen(
    paragraphs: &mut Vec<Paragraph>,
    index: usize,
    at: usize,
    end_shape: Option<u32>,
) -> Result<(), HwpError> {
    let p = &mut paragraphs[index];
    let before = |p: &Paragraph| {
        let items = &p.tracking.as_deref()?.items;
        (items[..at].iter()).rposition(|t| matches!(t.item, TrackedItem::Break(_)))
    };
    let left_format = p.stored_format(before(p));
    let right_format = p.stored_format(Some(at));
    let visible = (p.para_shape_id, p.style_id);
    let tracking = p.tracking.take().ok_or_else(unsupported)?;
    let first_format = tracking.first_format;
    let mut left = tracking.items;
    let mut following = left.split_off(at);
    let TrackedAt {
        pos,
        item: TrackedItem::Break(head),
    } = following.remove(0)
    else {
        return Err(unsupported());
    };
    let mut meta = head.capture_meta();
    if let Some(flag) = meta.raw_header_extra.get_mut(10) {
        *flag &= !1;
    }
    let mut right = split_exact(p, pos)?;
    right.apply_meta(meta);
    for entry in &mut following {
        entry.pos = entry.pos.checked_sub(pos).ok_or_else(unsupported)?;
    }
    if let Some(char_shape_id) = end_shape {
        // 문단 끝에만 붙어 있던 서식을 뒤 문단의 첫 글자와 섞지 않는다.
        if p.char_shape_id_at(p.text.chars().count()) != Some(char_shape_id) {
            p.char_shapes.retain(|shape| shape.start_pos < pos);
            p.char_shapes.push(crate::model::paragraph::CharShapeRef {
                start_pos: pos,
                char_shape_id,
            });
        }
    }
    p.set_tracked_items(left, first_format);
    right.set_tracked_items(following, first_format.map(|_| right_format));
    // 끝이 기억하던 서식은 끝을 지닌 뒤 문단이 가져갔다.
    p.split_tail = None;
    if first_format.is_some() {
        // 앞 문단은 자기 마지막 저장 문단의, 뒤 문단은 이은 문단 전체의 마지막 서식을 쓴다.
        (p.para_shape_id, p.style_id) = left_format;
        (right.para_shape_id, right.style_id) = visible;
    }
    p.invalidate_layout_inputs();
    right.invalidate_layout_inputs();
    paragraphs.insert(index + 1, right);
    Ok(())
}

/// 넣은 문단 끝을 거절하면 뒤 문단과 잇는다. 이은 문단은 앞 문단의 모양을 쓴다. 앞 문단의 넣은 글을 먼저 거절해 비었어도
/// 같아야 처리하는 순서와 관계없이 원래 모양이 돌아온다. 지운 문단 끝(`deleted`)이면 한글처럼 뒤 문단 맨 앞의 단 정의도
/// 지운다.
fn join_next(paragraphs: &mut Vec<Paragraph>, index: usize, deleted: bool) -> Result<(), HwpError> {
    if index + 1 >= paragraphs.len() {
        return Ok(());
    }
    let p = &mut paragraphs[index];
    let empty = p.text.is_empty()
        && p.controls.is_empty()
        && p.tracking
            .iter()
            .flat_map(|t| &t.items)
            .all(|e| match &e.item {
                TrackedItem::Hidden(f) => length(f) == 0,
                TrackedItem::Break(_) => false,
                _ => true,
            });
    if let Some(tracking) = p.tracking.as_mut().filter(|_| empty) {
        // 글이 없는 문단에 남은 기록 가운데 문단 모양의 것만 이은 문단에서도 뜻이 있다.
        let shape = |e: &TrackedAt| matches!(key(&e.item), Some((_, tc::PARA_SHAPE, _, _)));
        tracking.items.retain(shape);
        if tracking.items.is_empty() {
            p.tracking = None;
        }
    }
    if deleted && !empty {
        let next = &mut paragraphs[index + 1];
        while let Some(at) = (next.controls.iter()).position(|c| matches!(c, Control::ColumnDef(_)))
        {
            next.remove_control(at);
        }
    }
    if paragraphs[index + 1]
        .controls
        .iter()
        .any(|c| matches!(c, Control::SectionDef(_) | Control::ColumnDef(_)))
    {
        if !empty {
            return Err(unsupported());
        }
        // 구역·단 정의로 시작하는 문단은 앞 문단에 이을 수 없으므로 빈 문단만 없앤다.
        paragraphs.remove(index);
        return Ok(());
    }
    let right = paragraphs.remove(index + 1);
    paragraphs[index].merge_from(&right);
    paragraphs[index].invalidate_layout_inputs();
    Ok(())
}

/// 아직 닫히지 않은 삽입. `stored`는 원본 표지 번호, `mark`는 지금 조각의 번호다.
struct OpenInsertion {
    change: u32,
    stored: u32,
    mark: u32,
    /// 안쪽 삽입 앞에서 닫아 두었다.
    closed: bool,
    /// 안쪽 삽입 뒤에서 다시 열었다.
    reopened: bool,
}

/// 결정한 삽입의 글과 그 안팎의 다른 삽입의 글을 한글처럼 겹치지 않는 조각으로 나눈다. 거절하면 그 삽입을 안쪽 삽입
/// 앞뒤로 나누어 안쪽 글을 남기고, 수락하면 바깥 삽입들을 그 삽입 앞뒤로 나누어 나중에 바깥을 거절해도 남게 한다. 다른
/// 삽입끼리의 겹침은 그대로 둔다. 새 조각의 표지 번호는 저장기가 붙인다.
fn separate_insertions(
    items: &mut Vec<TrackedAt>,
    open: &mut Vec<OpenInsertion>,
    decision: &Decision,
) {
    // `open[at]`이 안쪽에 열린 삽입에 글을 내주는가.
    let yields = |open: &[OpenInsertion], at: usize| {
        let own = |o: &OpenInsertion| o.change == decision.id;
        let inner = &open[at + 1..];
        if decision.accept {
            inner.iter().any(own)
        } else {
            own(&open[at]) && inner.iter().any(|o| !own(o))
        }
    };
    let begins = |entry: &TrackedAt, pos: u32, own: &OpenInsertion| {
        entry.pos == pos
            && matches!(entry.item, TrackedItem::Begin { kind: tc::INSERT, change, mark }
                if (change, mark) == (own.change, own.mark))
    };
    let resume = |open: &mut [OpenInsertion], pos: u32, out: &mut Vec<TrackedAt>| {
        for at in 0..open.len() {
            if !open[at].closed || yields(open, at) {
                continue;
            }
            let outer = &mut open[at];
            (outer.closed, outer.mark, outer.reopened) = (false, 0, true);
            out.push(TrackedAt {
                pos,
                item: TrackedItem::Begin {
                    kind: tc::INSERT,
                    change: outer.change,
                    mark: 0,
                },
            });
        }
    };
    let mut out: Vec<TrackedAt> = Vec::with_capacity(items.len());
    for mut entry in items.drain(..) {
        let pos = entry.pos;
        match &mut entry.item {
            TrackedItem::Hidden(fragment) => {
                if let Some(tracking) = &mut fragment.tracking {
                    separate_insertions(&mut tracking.items, open, decision);
                }
            }
            TrackedItem::Begin {
                kind: tc::INSERT,
                change,
                mark,
            } => {
                open.push(OpenInsertion {
                    change: *change,
                    stored: *mark,
                    mark: *mark,
                    closed: false,
                    reopened: false,
                });
                for at in (0..open.len() - 1).rev() {
                    if open[at].closed || !yields(open, at) {
                        continue;
                    }
                    let outer = &mut open[at];
                    outer.closed = true;
                    if out.last().is_some_and(|last| begins(last, pos, outer)) {
                        out.pop();
                        continue;
                    }
                    out.push(TrackedAt {
                        pos,
                        item: TrackedItem::End {
                            kind: tc::INSERT,
                            change: outer.change,
                            mark: outer.mark,
                            paraend: false,
                        },
                    });
                }
            }
            TrackedItem::End {
                kind: tc::INSERT,
                change,
                mark,
                paraend,
            } => {
                let Some(at) = open
                    .iter()
                    .rposition(|o| (o.change, o.stored) == (*change, *mark))
                else {
                    out.push(entry);
                    continue;
                };
                let own = open.remove(at);
                let paraend = *paraend;
                *mark = own.mark;
                if !own.closed {
                    // 안쪽 삽입과 함께 끝나 글이 남지 않은 뒤쪽 조각은 두지 않는다. 문단 끝만 이 삽입의 것이면 남긴다.
                    let empty = own.reopened
                        && !paraend
                        && out.last().is_some_and(|last| begins(last, pos, &own));
                    if empty {
                        out.pop();
                    } else {
                        out.push(entry);
                    }
                }
                // 안쪽 삽입이 문단 끝까지 덮었으면 바깥 삽입에 남은 것은 숨은 문단 경계 뒤의 글뿐이다.
                if !paraend {
                    resume(open, pos, &mut out);
                }
                continue;
            }
            TrackedItem::Break(_) => {
                out.push(entry);
                resume(open, pos, &mut out);
                continue;
            }
            _ => {}
        }
        out.push(entry);
    }
    *items = out;
}

/// 결정한 변경의 범위들(표지 번호, 시작, 끝). 숨은 조각 안의 표지는 조각이 놓인 자리로 본다.
fn spans(items: &[TrackedAt], decision: &Decision) -> Vec<(u32, u32, u32)> {
    let mut open: Vec<(u32, u32)> = Vec::new();
    let mut spans = Vec::new();
    for entry in items {
        let inner = match &entry.item {
            TrackedItem::Hidden(f) => f.tracking.as_deref().map_or(&[][..], |t| &t.items),
            _ => std::slice::from_ref(entry),
        };
        for item in inner.iter().map(|at| &at.item) {
            let Some((begin, _, _, mark)) =
                key(item).filter(|&(begin, ..)| decision.is_mark(item, begin))
            else {
                continue;
            };
            if begin {
                open.push((mark, entry.pos));
            } else if let Some(at) = open.iter().rposition(|(m, _)| *m == mark) {
                spans.push((mark, open.remove(at).1, entry.pos));
            }
        }
    }
    spans
}

/// `at`이 든 범위.
fn holding(spans: &[(u32, u32, u32)], at: u32) -> Option<&(u32, u32, u32)> {
    spans
        .iter()
        .find(|(_, from, to)| (*from..*to).contains(&at))
}

/// 거절한 삽입이 넣은 필드 안에 다른 사람의 글이 남으면 필드를 걷고 그 글을 본문에 둔다. `whole`은 안쪽 삽입을 떼어 내기
/// 전의 범위다. 시작 표지가 이 삽입 밖의 원문이면 필드는 원래 있던 것이므로 건드리지 않는다.
fn lift_shared_fields(p: &mut Paragraph, decision: &Decision, whole: &[(u32, u32, u32)]) {
    let pieces = (p.tracking.as_ref()).map_or_else(Vec::new, |t| spans(&t.items, decision));
    let slots = crate::serializer::body_text::control_stream_slots(p);
    let ends = crate::serializer::body_text::field_stream_ends(p);
    let mut shared: Vec<usize> = (p.field_ranges.iter().zip(ends))
        .filter_map(|(range, end)| {
            let (begin, _) = (*slots.get(range.control_idx)?)?;
            let end = end?;
            let (first, last) = (holding(&pieces, begin), holding(&pieces, end));
            let inserted = first.is_some()
                || (last.is_some()
                    && holding(whole, begin).is_some_and(|w| holding(whole, end) == Some(w)));
            (inserted && first != last).then_some(range.control_idx)
        })
        .collect();
    shared.sort_unstable();
    for index in shared.into_iter().rev() {
        p.unwrap_field_control(index);
    }
}

/// 목록의 문단에서 결정한 변경의 범위를 모두 처리하고 그 수를 돌려준다.
pub(super) fn resolve(
    paragraphs: &mut Vec<Paragraph>,
    decision: &Decision,
) -> Result<usize, HwpError> {
    let erase = (decision.kind == tc::INSERT) != decision.accept;
    // 다른 문단에서 닫히는 범위는 글을 모두 지울 수 없다. 앞 문단만 지우고 기록을 없애면 뒤 문단의 글이 본문이 된다.
    let left_open = |p: &Paragraph| {
        let items = p.tracking.as_ref().map_or(&[][..], |t| &t.items);
        let open = tc::open_ranges(items);
        (open.iter()).any(|&(kind, change, _)| (kind, change) == (decision.kind, decision.id))
    };
    if erase && paragraphs.iter().any(left_open) {
        return Err(unsupported());
    }
    let mut count = 0;
    if decision.kind == tc::INSERT {
        for p in paragraphs.iter_mut().filter(|p| has_target(p, decision.id)) {
            let items = &mut p.tracking.as_mut().ok_or_else(unsupported)?.items;
            let whole = spans(items, decision);
            separate_insertions(items, &mut Vec::new(), decision);
            // 안쪽 삽입이 모두 덮은 삽입은 제 글이 없어 표지까지 사라졌다. 처리할 글이 없는 결정으로 센다.
            count += usize::from(!has_target(p, decision.id));
            if erase {
                lift_shared_fields(p, decision, &whole);
            }
        }
    }
    let loose_ends = if erase {
        loose_field_ends(paragraphs)
    } else {
        Vec::new()
    };
    for index in (0..paragraphs.len()).rev() {
        let ends = Ends::of(&paragraphs[index], decision, erase);
        let p = &mut paragraphs[index];
        if erase && decision.kind == tc::DELETE {
            spare_field_ends(p, decision);
        }
        if erase || decision.hides(decision.kind, decision.id) {
            while resolve_last(p, decision, erase, &loose_ends)? {
                count += 1;
            }
        } else {
            count += strip(p, decision);
        }
        ends.apply(paragraphs, index, decision, erase)?;
    }
    Ok(count)
}

/// 결정한 변경이 덮는 문단 끝. 글을 지우면 떨어져 있던 표지가 문단 끝에 닿으므로 글보다 먼저 정한다.
struct Ends {
    /// 숨은 문단 경계의 순서와, 그 끝에만 붙어 있던 글자 모양.
    hidden: Vec<(usize, Option<u32>)>,
    /// 보이는 문단 끝까지 덮는가.
    visible: bool,
}

impl Ends {
    fn of(p: &Paragraph, decision: &Decision, erase: bool) -> Self {
        let mut ends = Self {
            hidden: Vec::new(),
            visible: false,
        };
        let Some(items) = p.tracking.as_ref().map(|t| &t.items) else {
            return ends;
        };
        let insert = decision.kind == tc::INSERT;
        let own = |item: &TrackedItem| decision.is_mark(item, false);
        let hides = |item: &TrackedItem| {
            matches!(*item, TrackedItem::End { kind: tc::DELETE, change, .. }
                if decision.hides(tc::DELETE, change))
        };
        if insert && !erase {
            return ends;
        }
        let breaks = items
            .iter()
            .enumerate()
            .filter(|(_, e)| matches!(e.item, TrackedItem::Break(_)));
        for (order, (at, entry)) in breaks.enumerate() {
            let reaches = |wanted: &dyn Fn(&TrackedItem) -> bool| {
                reaches(items, at, entry.pos, |item| wanted(item))
            };
            // 문단 끝까지 지웠다고 적은 삭제가 없을 때만, 저장 문단의 끝에서 닫힌 삭제가 그 끝도 지운 것으로 본다.
            // 삽입은 문단 끝까지 넣었다고 적은 것만 해당한다.
            let explicit = insert || reaches(&|item| hides(item) && ends_paragraph(item));
            let covers = |item: &TrackedItem| !explicit || ends_paragraph(item);
            if reaches(&|item| own(item) && covers(item))
                && (erase || !reaches(&|item| !own(item) && hides(item) && covers(item)))
            {
                let shape = items[..at].iter().rev().find_map(|e| match &e.item {
                    TrackedItem::Hidden(f) if e.pos == entry.pos && length(f) == 0 => {
                        f.char_shape_id_at(0)
                    }
                    _ => None,
                });
                ends.hidden.push((order, shape));
            }
        }
        // 보이는 채로 남긴 삭제도 문단 끝까지 지웠다고 적었으면 뒤 문단과 잇는다. 숨긴 삭제의 문단 끝은 위의 숨은 경계다.
        ends.visible = (insert || (erase && !decision.hides(tc::DELETE, decision.id)))
            && reaches(items, items.len(), length(p), |item| {
                own(item) && ends_paragraph(item)
            });
        ends
    }

    fn apply(
        self,
        paragraphs: &mut Vec<Paragraph>,
        index: usize,
        decision: &Decision,
        erase: bool,
    ) -> Result<(), HwpError> {
        if self.visible {
            join_next(paragraphs, index, decision.kind == tc::DELETE)?;
        }
        for (order, shape) in self.hidden.into_iter().rev() {
            let p = &mut paragraphs[index];
            let at = (p.tracking.as_ref().ok_or_else(unsupported)?.items)
                .iter()
                .enumerate()
                .filter(|(_, e)| matches!(e.item, TrackedItem::Break(_)))
                .nth(order)
                .ok_or_else(unsupported)?
                .0;
            if erase {
                drop_break(p, at, decision.kind == tc::INSERT);
            } else {
                reopen(paragraphs, index, at, shape)?;
            }
        }
        Ok(())
    }
}

/// 숨은 문단 경계를 없앤다. 앞 문단에 합쳐지는 문단의 서식 변경은 바꿀 문단이 없으므로 함께 뺀다.
///
/// 지운 끝을 받아들이면 뒤 저장 문단의 서식이 남고, 넣은 끝을 거절하면(`insert`) 앞 저장 문단의 서식이 남는다.
fn drop_break(p: &mut Paragraph, at: usize, insert: bool) {
    let Some(tracking) = p.tracking.as_deref() else {
        return;
    };
    let front =
        (tracking.items[..at].iter()).rposition(|t| matches!(t.item, TrackedItem::Break(_)));
    let format = p.stored_format(if insert { front } else { Some(at) });
    let first_format = tracking.first_format;
    let mut items = p.tracking.take().map(|t| t.items).unwrap_or_default();
    let pos = items.remove(at).pos;
    forget_end(&mut items[..at], pos);
    let next = items[at..]
        .iter()
        .position(|e| matches!(e.item, TrackedItem::Break(_)))
        .map_or(items.len(), |i| at + i);
    let mut index = 0;
    items.retain(|entry| {
        let own = (at..next).contains(&index);
        index += 1;
        !own || !matches!(key(&entry.item), Some((_, tc::PARA_SHAPE, _, _)))
    });
    p.set_tracked_items(items, first_format);
    if first_format.is_some() {
        p.set_stored_format(front, format);
        p.invalidate_layout_inputs();
    }
}

/// 보이는 글을 그대로 두는 결정은 표지만 뺀다.
fn strip(p: &mut Paragraph, decision: &Decision) -> usize {
    let Some(tracking) = &mut p.tracking else {
        return 0;
    };
    let mut count = 0;
    let mut keep = |item: &TrackedItem| {
        count += usize::from(decision.is_mark(item, false));
        !decision.is_mark(item, false) && !decision.is_mark(item, true)
    };
    for entry in &mut tracking.items {
        if let TrackedItem::Hidden(f) = &mut entry.item {
            if let Some(inner) = &mut f.tracking {
                inner.items.retain(|at| keep(&at.item));
            }
        }
    }
    tracking.items.retain(|at| keep(&at.item));
    if tracking.items.is_empty() {
        p.tracking = None;
    }
    if count > 0 {
        p.invalidate_layout_inputs();
    }
    count
}

/// 항목에 있는 이 결정의 마지막 끝 표지 하나만 뺀다.
fn drop_end(p: &mut Paragraph, at: usize, decision: &Decision) {
    let Some(tracking) = &mut p.tracking else {
        return;
    };
    let removed = match &mut tracking.items[at].item {
        TrackedItem::Hidden(f) => f.tracking.as_mut().and_then(|t| {
            let ends = |e: &TrackedAt| decision.is_mark(&e.item, false);
            let end = t.items.iter().rposition(ends)?;
            Some(t.items.remove(end))
        }),
        _ => Some(tracking.items.remove(at)),
    };
    debug_assert!(removed.is_some());
    if tracking.items.is_empty() {
        p.tracking = None;
    }
    p.invalidate_layout_inputs();
}

/// 앞 문단에서 시작한 필드를 닫는 끝 표지의 필드 번호. 숨은 원문 안의 것도 든다.
fn loose_field_ends(paragraphs: &[Paragraph]) -> Vec<u32> {
    let mut ids = Vec::new();
    for p in paragraphs {
        ids.extend(p.orphan_field_ends.iter().map(|end| end.begin_id_ref));
        for entry in p.tracking.iter().flat_map(|t| &t.items) {
            if let TrackedItem::Hidden(fragment) = &entry.item {
                ids.extend(loose_field_ends(std::slice::from_ref(fragment)));
            }
        }
    }
    ids
}

/// 필드의 시작과 끝 표지를 서로 다른 범위로 지우면 한글은 필드를 걷고 사이의 글을 남긴다. 끝 표지는 시작 표지를 지우는
/// 범위가 함께 걷으므로, 끝 표지가 든 범위는 그 표지 앞뒤로 나눈다.
fn spare_field_ends(p: &mut Paragraph, decision: &Decision) {
    let slots = crate::serializer::body_text::control_stream_slots(p);
    let ends = crate::serializer::body_text::field_stream_ends(p);
    let Some(items) = p.tracking.as_ref().map(|t| &t.items) else {
        return;
    };
    let spans = spans(items, decision);
    let mut cuts: Vec<(u32, u32)> = (p.field_ranges.iter().zip(&ends))
        .filter(|(range, _)| p.spanning_field_id(range.control_idx).is_some())
        .filter_map(|(range, end)| {
            let (begin, _) = (*slots.get(range.control_idx)?)?;
            let end = (*end)?;
            let (first, last) = (holding(&spans, begin)?, holding(&spans, end)?);
            (first != last).then_some((end, last.0))
        })
        .collect();
    cuts.sort_unstable();
    let Some(tracking) = p.tracking.as_mut() else {
        return;
    };
    let items = &mut tracking.items;
    for (end, mark) in cuts {
        let entry = |pos, item| TrackedAt { pos, item };
        let (kind, change) = (tc::DELETE, decision.id);
        let at = items.partition_point(|e| e.pos <= end);
        let after = end + crate::model::control::CTRL_CHAR_CODE_UNITS;
        let closed = TrackedItem::End {
            kind,
            change,
            mark,
            paraend: false,
        };
        items.insert(at, entry(end, closed));
        items.insert(
            at + 1,
            entry(after, TrackedItem::Begin { kind, change, mark }),
        );
    }
}

/// `pos` 앞에서 걷은 끝 표지의 폭.
fn lifted_before(lifted: &[u32], pos: u32) -> u32 {
    lifted.iter().filter(|&&end| end < pos).count() as u32
        * crate::model::control::CTRL_CHAR_CODE_UNITS
}

/// 지운 것으로 정한 `[from, to)`를 떼어 낸다. 한글처럼 시작 표지만 범위에 든 누름틀·책갈피·메모는 필드를 걷고 남은 글을
/// 본문에 두며, 필드 안의 글만 지우면 필드를 남긴다. 범위 뒤에서 함께 걷은 끝 표지의 자리(원래 축)를 돌려준다.
fn erase_deleted(
    p: &mut Paragraph,
    from: u32,
    mut to: u32,
    loose_ends: &[u32],
) -> Result<Vec<u32>, HwpError> {
    let slots = crate::serializer::body_text::control_stream_slots(p);
    // 필드를 걷을 때마다 `field_ranges`가 줄므로 원래 축의 끝 자리를 시작 컨트롤로 찾는다.
    let ends: Vec<(usize, Option<u32>)> = (p.field_ranges.iter().map(|r| r.control_idx))
        .zip(crate::serializer::body_text::field_stream_ends(p))
        .collect();
    let until = to;
    let mut lifted = Vec::new();
    for index in (0..p.controls.len()).rev() {
        let starts_inside =
            matches!(slots.get(index), Some(Some((at, _))) if (from..to).contains(at));
        let Some((id, _)) = p.spanning_field_id(index).filter(|_| starts_inside) else {
            continue;
        };
        let removed = match ends.iter().find(|(control, _)| *control == index) {
            Some((_, end)) => {
                let end = end.ok_or_else(unsupported)?;
                if end < until {
                    continue;
                }
                lifted.push(end);
                p.unwrap_field_control(index)
            }
            // 다른 문단이나 숨은 원문에서 닫히는 필드는 짝을 함께 걷을 수 없다.
            None => !loose_ends.contains(&id) && p.remove_unclosed_field_begin(index),
        };
        if !removed {
            return Err(unsupported());
        }
        to -= crate::model::control::CTRL_CHAR_CODE_UNITS;
    }
    if from < to {
        erase_span(p, from, to)?;
    }
    Ok(lifted)
}

/// `[from, to)`의 글을 지운다. 링크처럼 나누면 되살아나지 않는 필드는 안쪽 글만 지운다.
fn erase_span(p: &mut Paragraph, from: u32, to: u32) -> Result<(), HwpError> {
    let start = p.char_offsets.partition_point(|&at| at < from);
    let stop = p.char_offsets.partition_point(|&at| at < to);
    let text: u32 = (p.text.chars().skip(start).take(stop - start))
        .map(Paragraph::char_stream_len)
        .sum();
    if inside_closed_field(p, from) || inside_closed_field(p, to) {
        // 링크 글이 하나도 남지 않는 범위는 받지 않는다.
        let within = p.field_ranges.iter().any(|r| {
            r.start_char_idx <= start
                && stop <= r.end_char_idx
                && stop - start < r.end_char_idx - r.start_char_idx
        });
        if !within || text != to - from || p.char_offsets.get(start) != Some(&from) {
            return Err(unsupported());
        }
        p.delete_text_at(start, stop - start);
        return Ok(());
    }
    if (cut_span(p, from, to)?.controls.iter())
        .any(|c| matches!(c, Control::SectionDef(_) | Control::ColumnDef(_)))
    {
        return Err(unsupported());
    }
    Ok(())
}

fn resolve_last(
    p: &mut Paragraph,
    decision: &Decision,
    erase: bool,
    loose_ends: &[u32],
) -> Result<bool, HwpError> {
    let Some(items) = p.tracking.as_ref().map(|t| &t.items) else {
        return Ok(false);
    };
    let closing = |e: &TrackedAt| last_mark(e, |item| decision.is_mark(item, false));
    let Some(mut last) = items.iter().rposition(|e| closing(e).is_some()) else {
        return Ok(false);
    };
    let pair = closing(&items[last]).ok_or_else(unsupported)?;
    let Some(mut first) = items[..=last]
        .iter()
        .rposition(|e| last_mark(e, |item| decision.begins(item, pair)).is_some())
    else {
        // 한글은 여는 짝이 없는 끝 표지를 남기기도 한다. 감싼 내용이 없으므로 그 표지만 뺀다.
        drop_end(p, last, decision);
        return Ok(true);
    };
    if items[first..=last]
        .iter()
        .any(|e| matches!(e.item, TrackedItem::Break(_)))
    {
        return Err(unsupported());
    }
    // 같은 글을 바깥에서 감싼 다른 변경의 표지까지 함께 본다.
    while first > 0
        && items[first - 1].pos == items[first].pos
        && key(&items[first - 1].item).is_some()
    {
        first -= 1;
    }
    while items
        .get(last + 1)
        .is_some_and(|e| e.pos == items[last].pos && key(&e.item).is_some())
    {
        last += 1;
    }
    // 이 범위 뒤에 글 없이 숨은 문단 경계가 이어지는가.
    let edge = items[last].pos;
    let meets_break = items[last + 1..]
        .iter()
        .take_while(|e| {
            e.pos == edge && !matches!(&e.item, TrackedItem::Hidden(f) if length(f) > 0)
        })
        .any(|e| matches!(e.item, TrackedItem::Break(_)));
    let before = length(p);

    let tracking = p.tracking.take().unwrap();
    let first_format = tracking.first_format;
    let mut items = tracking.items;
    let mut tail = items.split_off(last + 1);
    let mut marks = Vec::new();
    let (mut shift, mut flat_end) = (0, 0);
    for entry in items.split_off(first) {
        let pos = entry.pos;
        unfold(p, entry, &mut shift, &mut marks)?;
        flat_end = pos + shift;
    }
    let end = marks
        .iter()
        .rposition(|m| decision.is_mark(&m.item, false))
        .ok_or_else(unsupported)?;
    let closing = marks.remove(end);
    let begin = marks[..end]
        .iter()
        .rposition(|m| decision.begins(&m.item, pair))
        .ok_or_else(unsupported)?;
    let (from, to) = (marks.remove(begin).pos, closing.pos);
    let end = end - 1;
    let mut lifted = Vec::new();
    let ending = matches!(closing.item, TrackedItem::End { paraend: true, .. });
    // 지우는 삽입이 문단 끝은 두고 글만 덮으면, 그 끝을 숨기는 다른 삭제는 남아야 한다.
    let spares_end = decision.kind == tc::INSERT && !ending && meets_break && to == flat_end;
    if erase {
        if from < to && decision.kind == tc::DELETE {
            lifted = erase_deleted(p, from, to, loose_ends)?;
        } else if from < to {
            erase_span(p, from, to)?;
        }
        if from < to || ending {
            // 지운 글에만 걸린 다른 변경은 함께 사라진다. 남는 문단 끝까지 덮거나 그 끝을 숨기는 것은 남긴다.
            let mut open: Vec<usize> = Vec::new();
            let mut gone = vec![false; marks.len()];
            for at in 0..marks.len() {
                let Some((starts, kind, change, mark)) = key(&marks[at].item) else {
                    continue;
                };
                if starts {
                    open.push(at);
                    continue;
                }
                let Some(pair) = open
                    .iter()
                    .rposition(|&o| key(&marks[o].item) == Some((true, kind, change, mark)))
                else {
                    continue;
                };
                let pair = open.remove(pair);
                let (start, stop) = (marks[pair].pos, marks[at].pos);
                let within = begin <= pair && at < end;
                let keeps = (!ending && ends_paragraph(&marks[at].item))
                    || (spares_end
                        && stop == to
                        && kind == tc::DELETE
                        && decision.hides(kind, change));
                let erased = from <= start && stop <= to && (within || start < stop) && !keeps;
                gone[pair] = erased;
                gone[at] = erased;
            }
            let mut gone = gone.into_iter();
            marks.retain(|_| !gone.next().unwrap());
        }
        for mark in &mut marks {
            mark.pos = if mark.pos >= to {
                mark.pos - (to - from) - lifted_before(&lifted, mark.pos)
            } else {
                mark.pos.min(from)
            };
        }
    }
    items.extend(fold(p, marks, decision)?);
    let after = length(p);
    let whole = lifted_before(&lifted, u32::MAX);
    for entry in &mut tail {
        let pulled = lifted_before(&lifted, entry.pos + shift);
        entry.pos = entry.pos + after + whole - before - pulled;
    }
    items.extend(tail);
    p.set_tracked_items(items, first_format);
    p.invalidate_layout_inputs();
    p.char_count = after + 1;
    Ok(true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::{BTreeMap, BTreeSet};

    /// 저장된 글자 하나와 그 글자를 덮는 변경 번호. 문단 끝은 `¶`다.
    type Flow = Vec<(String, BTreeSet<u32>)>;

    fn history(items: Vec<TrackedAt>) -> Option<Box<tc::ParagraphTracking>> {
        Some(Box::new(tc::ParagraphTracking {
            items,
            ..Default::default()
        }))
    }

    fn attribute<'a>(tag: &'a str, name: &str) -> Option<&'a str> {
        tag.split_once(&format!(" {name}=\""))?
            .1
            .split_once('"')
            .map(|found| found.0)
    }

    /// 엔진의 모델을 거치지 않고 저장된 XML만 읽어, 글자마다 걸린 변경을 센다.
    fn flow(bytes: &[u8]) -> (Flow, BTreeMap<u32, String>) {
        let mut file = crate::parser::hwpx::reader::HwpxReader::open(bytes).unwrap();
        let header = file.read_file("Contents/header.xml").unwrap();
        let records = header
            .split("<hh:trackChange ")
            .skip(1)
            .map(|rest| {
                let tag = format!(" {}", rest.split_once('>').unwrap().0);
                let part = |name| attribute(&tag, name).unwrap_or_default().to_string();
                (
                    part("id").parse().unwrap(),
                    ["type", "date", "authorID", "hide"].map(part).join("|"),
                )
            })
            .collect();
        let section = file.read_file("Contents/section0.xml").unwrap();
        let (mut out, mut open) = (Flow::new(), Vec::<Vec<u32>>::new());
        // 문단 끝까지 덮는 변경
        let mut ends = Vec::<[BTreeSet<u32>; 2]>::new();
        // 깊이마다 바로 앞 문단의 끝과, 거기서 닫힌 삭제
        let mut previous = Vec::<(usize, BTreeSet<u32>)>::new();
        let mut text = 0;
        for piece in section.split('<').skip(1) {
            let (tag, body) = piece.split_once('>').unwrap();
            let name = tag.split([' ', '/']).next().unwrap();
            let covers = |open: &[Vec<u32>]| open.iter().flatten().copied().collect();
            match name {
                "hp:p" => {
                    // 삭제는 다음 문단이 앞에 합쳐져 숨은 경계일 때만 문단 끝을 덮는다.
                    if attribute(tag, "merged") == Some("1") {
                        if let Some((at, deletes)) = previous.get(open.len()).cloned() {
                            out[at].1.extend(deletes);
                        }
                    }
                    previous.truncate(open.len() + 1);
                    open.push(Vec::new());
                    ends.push([BTreeSet::new(), BTreeSet::new()]);
                }
                "hp:t" if !tag.ends_with('/') => text += 1,
                "hp:insertBegin" | "hp:deleteBegin" => open
                    .last_mut()
                    .unwrap()
                    .push(attribute(tag, "TcId").unwrap().parse().unwrap()),
                "hp:insertEnd" | "hp:deleteEnd" => {
                    let id = attribute(tag, "TcId").unwrap().parse().unwrap();
                    let list = open.last_mut().unwrap();
                    if let Some(at) = list.iter().rposition(|&o| o == id) {
                        list.remove(at);
                    }
                    let [inserted, deleted] = ends.last_mut().unwrap();
                    if name == "hp:deleteEnd" {
                        deleted.insert(id);
                    } else if attribute(tag, "paraend") == Some("1") {
                        inserted.insert(id);
                    }
                }
                "hp:tab" | "hp:lineBreak" | "hp:fwSpace" | "hp:nbSpace" | "hp:tbl" | "hp:pic" => {
                    if !tag.starts_with('/') {
                        ends.last_mut().unwrap()[1].clear();
                        out.push((name.into(), covers(&open)));
                    }
                }
                "" if tag == "/hp:t" => text -= 1,
                "" if tag == "/hp:p" => {
                    open.pop();
                    let [mut end, deletes] = ends.pop().unwrap();
                    end.extend(open.iter().flatten());
                    previous.resize(open.len() + 1, Default::default());
                    previous[open.len()] = (out.len(), deletes);
                    out.push(("¶".into(), end));
                }
                _ => {}
            }
            if text > 0 && !body.is_empty() {
                ends.last_mut().unwrap()[1].clear();
                for c in body.chars() {
                    out.push((c.into(), covers(&open)));
                }
            }
        }
        (out, records)
    }

    /// 변경 하나를 처리한 뒤 남아야 할 글과 다른 변경.
    fn expected(flow: &Flow, id: u32, erase: bool) -> Flow {
        flow.iter()
            .filter(|(_, covers)| !erase || !covers.contains(&id))
            .map(|(c, covers)| {
                (
                    c.clone(),
                    covers.iter().copied().filter(|&o| o != id).collect(),
                )
            })
            .collect()
    }

    fn named(flow: &Flow, records: &BTreeMap<u32, String>) -> Vec<String> {
        flow.iter()
            .filter(|(c, _)| c != "¶")
            .map(|(c, covers)| {
                let mut names: Vec<_> = covers.iter().map(|id| records[id].as_str()).collect();
                names.sort_unstable();
                format!("{c}{names:?}")
            })
            .collect()
    }

    #[test]
    fn deciding_one_change_keeps_the_others() {
        let source = include_bytes!("../../../../tests/fixtures/issue5169_tracked_visibility/issue5169_viewtext_changetracking.hwpx");
        let mut core = DocumentCore::new_empty();
        core.set_document(crate::parser::hwpx::parse_hwpx(source).unwrap());
        let (before, records) =
            flow(&crate::serializer::hwpx::serialize_hwpx(&core.document).unwrap());
        let mut wrong = Vec::new();
        // 저장이 느려 일부만 대조한다. 모든 변경을 처리할 수 있는지는 아래 시험이 확인한다.
        for (&id, record) in records.iter().step_by(13) {
            let insert = record.starts_with("Insert|");
            if !insert && !record.starts_with("Delete|") {
                continue;
            }
            for accept in [true, false] {
                let decided = match core.decided_document(id, accept, false) {
                    Ok((decided, ..)) => decided,
                    Err(error) => {
                        wrong.push(format!("{id} {accept} {record}: {error}"));
                        continue;
                    }
                };
                let (after, left) =
                    flow(&crate::serializer::hwpx::serialize_hwpx(&decided).unwrap());
                let want = expected(&before, id, insert != accept);
                let (got, wanted) = (named(&after, &left), named(&want, &records));
                if got != wanted {
                    let at = got.iter().zip(&wanted).take_while(|(a, b)| a == b).count();
                    let near = |list: &[String]| {
                        list.iter()
                            .skip(at.saturating_sub(3))
                            .take(7)
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(" ")
                    };
                    wrong.push(format!(
                        "{id} {accept} {record}: 글 {}/{}\n  결과 {}\n  정답 {}",
                        got.len(),
                        wanted.len(),
                        near(&got),
                        near(&wanted)
                    ));
                    continue;
                }
                let ends = |flow: &Flow| flow.iter().filter(|(c, _)| c == "¶").count();
                if ends(&after) != ends(&want) {
                    wrong.push(format!(
                        "{id} {accept} {record}: 문단 {}/{}",
                        ends(&after),
                        ends(&want)
                    ));
                }
            }
        }
        assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
    }
    #[test]
    fn an_end_mark_without_its_begin_covers_no_text() {
        let mark = |pos, item| TrackedAt { pos, item };
        let end = |mark| TrackedItem::End {
            kind: tc::INSERT,
            change: 1,
            mark,
            paraend: false,
        };
        let begin = TrackedItem::Begin {
            kind: tc::INSERT,
            change: 1,
            mark: 7,
        };
        let mut p = Paragraph::new_empty();
        p.insert_text_at(0, "가나다라마바");
        p.set_tracked_items(vec![mark(0, begin), mark(3, end(7)), mark(6, end(8))], None);
        let mut paragraphs = vec![p];
        let decision = Decision {
            id: 1,
            kind: tc::INSERT,
            accept: false,
            hidden: vec![None],
        };
        resolve(&mut paragraphs, &decision).unwrap();
        assert_eq!(paragraphs[0].text, "라마바");
        assert!(paragraphs[0].tracking.is_none());
    }

    #[test]
    fn changes_after_a_note_number_are_decided() {
        let when = "2026-12-02T06:15:00Z";
        for accept in [true, false] {
            let mut core = DocumentCore::new_empty();
            core.create_blank_document_native().unwrap();
            core.insert_text_native(0, 0, 0, "본문").unwrap();
            core.insert_footnote_native(0, 0, 1).unwrap();
            let note = core.document.sections[0].paragraphs[0]
                .controls
                .iter()
                .position(|c| matches!(c, Control::Footnote(_)))
                .unwrap();
            let path = [(note, 0, 0)];
            let p = core.code_paragraph_mut(0, 0, &path).unwrap();
            let (number, start) = (p.text.clone(), p.text.chars().count());
            p.insert_text_at(start, "하나둘");
            for (from, to, new) in [(start + 1, start + 1, "글"), (start + 3, start + 4, "")] {
                core.record_text_edit(0, 0, &path, from, to, new, "김", when, false)
                    .unwrap();
            }
            let hwp = crate::serializer::serialize_document(&core.document).unwrap();
            let hwpx = crate::serializer::hwpx::serialize_hwpx(&core.document).unwrap();
            for document in [
                crate::parser::parse_hwp(&hwp).unwrap(),
                crate::parser::hwpx::parse_hwpx(&hwpx).unwrap(),
                core.document.clone(),
            ] {
                let mut core = DocumentCore::new_empty();
                core.set_document(document);
                core.decide_text_change(1, accept).unwrap();
                core.decide_text_change(1, accept).unwrap();
                let p = core.code_paragraph_mut(0, 0, &path).unwrap();
                let left = if accept { "하글나" } else { "하나둘" };
                assert_eq!(p.text, format!("{number}{left}"));
                assert_eq!(p.char_count, p.stream_len() + 1);
            }
        }
    }

    #[test]
    fn deciding_every_change_in_turn_leaves_only_the_chosen_text() {
        let source = include_bytes!("../../../../tests/fixtures/issue5169_tracked_visibility/issue5169_viewtext_changetracking.hwpx");
        let mut core = DocumentCore::new_empty();
        core.set_document(crate::parser::hwpx::parse_hwpx(source).unwrap());
        let (before, records) =
            flow(&crate::serializer::hwpx::serialize_hwpx(&core.document).unwrap());
        for accept in [true, false] {
            let erased = if accept { "Delete|" } else { "Insert|" };
            let want: Vec<_> = before
                .iter()
                .filter(|(_, covers)| !covers.iter().any(|id| records[id].starts_with(erased)))
                .map(|(c, _)| c.clone())
                .collect();
            let mut core = DocumentCore::new_empty();
            core.document = crate::parser::hwpx::parse_hwpx(source).unwrap();
            while let Some(id) = tc::change_records(&core.document.doc_info)
                .map(|r| r.data[0])
                .collect::<Vec<_>>()
                .iter()
                .rposition(|kind| matches!(kind, 0x10 | 0x11))
            {
                core.document = core
                    .decided_document(id as u32 + 1, accept, false)
                    .unwrap_or_else(|error| panic!("{accept} {}: {error}", id + 1))
                    .0;
            }
            let hwp = crate::serializer::serialize_document(&core.document).unwrap();
            for document in [&core.document, &crate::parser::parse_hwp(&hwp).unwrap()] {
                let (after, _) = flow(&crate::serializer::hwpx::serialize_hwpx(document).unwrap());
                let got: Vec<_> = after.into_iter().map(|(c, _)| c).collect();
                let at = got.iter().zip(&want).take_while(|(a, b)| a == b).count();
                assert!(
                    got == want,
                    "{accept} {}/{} {:?} | {:?}",
                    got.len(),
                    want.len(),
                    &got[at.saturating_sub(20)..(at + 20).min(got.len())],
                    &want[at.saturating_sub(20)..(at + 20).min(want.len())]
                );
            }
        }
    }

    /// 한글 2024(Windows)가 누름틀·책갈피·메모의 앞쪽, 링크 글의 일부, 문단 끝, 단 정의가 든 문단, 각주에 걸쳐 기록한
    /// 삭제 하나와 그 파일을 모두 적용한 결과.
    const RECORDED: &[u8] =
        include_bytes!("../../../../tests/fixtures/tracked_deletion_across_fields/recorded.hwpx");
    const ACCEPTED: &[u8] =
        include_bytes!("../../../../tests/fixtures/tracked_deletion_across_fields/accepted.hwpx");
    /// 갑의 삽입 안에 을의 삽입이 든 문단, 따로 놓인 문단, 을의 삭제가 든 문단.
    const NESTED: &[u8] = include_bytes!(
        "../../../../tests/fixtures/tracked_deletion_across_fields/nested-insertions.hwpx"
    );

    fn open(bytes: &[u8]) -> DocumentCore {
        let mut core = DocumentCore::new_empty();
        core.set_document(crate::parser::hwpx::parse_hwpx(bytes).unwrap());
        core
    }

    /// 문단마다 글과 남은 필드(감싼 글), 단 정의·새 번호·각주의 수.
    fn outline(document: &Document) -> Vec<String> {
        let paragraphs = &document.sections[0].paragraphs;
        let describe = |p: &Paragraph| {
            let chars: Vec<char> = p.text.chars().collect();
            let fields: Vec<String> = (p.controls.iter().enumerate())
                .filter_map(|(index, c)| match c {
                    Control::Field(f) => {
                        let range = p.field_ranges.iter().find(|r| r.control_idx == index);
                        let text = range.map(|r| {
                            chars[r.start_char_idx..r.end_char_idx]
                                .iter()
                                .collect::<String>()
                        });
                        Some(format!("{:?}:{text:?}", f.field_type))
                    }
                    Control::ColumnDef(_) => Some("단".into()),
                    Control::NewNumber(_) => Some("새 번호".into()),
                    Control::Footnote(_) => Some("각주".into()),
                    _ => None,
                })
                .collect();
            assert!(p.orphan_field_ends.is_empty(), "{}", p.text);
            format!("{} {fields:?}", p.text)
        };
        paragraphs.iter().map(describe).collect()
    }

    fn reopened(document: &Document) -> [Document; 3] {
        let hwp = crate::serializer::serialize_document(document).unwrap();
        let hwpx = crate::serializer::hwpx::serialize_hwpx(document).unwrap();
        [
            document.clone(),
            crate::parser::parse_hwp(&hwp).unwrap(),
            crate::parser::hwpx::parse_hwpx(&hwpx).unwrap(),
        ]
    }

    #[test]
    fn accepting_a_deletion_across_fields_matches_hancom() {
        let want = outline(&open(ACCEPTED).document);
        for source in reopened(&open(RECORDED).document) {
            let mut core = DocumentCore::new_empty();
            core.set_document(source.clone());
            let before = outline(&core.document);
            core.decide_text_change(1, true).unwrap();
            assert!(!tc::has_changes(&core.document.doc_info));
            for p in &core.document.sections[0].paragraphs {
                assert_eq!(p.char_count, p.stream_len() + 1, "{}", p.text);
                assert!(p.tracking.is_none(), "{}", p.text);
            }
            for document in reopened(&core.document) {
                assert_eq!(outline(&document), want);
            }
            let mut core = DocumentCore::new_empty();
            core.set_document(source);
            core.decide_text_change(1, false).unwrap();
            for document in reopened(&core.document) {
                assert_eq!(outline(&document), before);
            }
        }
    }

    /// HWP에서는 필드의 끝 표지도 지운 범위로 남는다. 그 범위가 바깥 글까지 이어질 수도 있다.
    #[test]
    fn a_field_deleted_by_two_ranges_leaves_the_text_between_them() {
        for (reach, want) in [(0, "일 앞글자 뒷글자"), (2, "일 앞글자글자")] {
            let mut core = open(RECORDED);
            let p = &mut core.document.sections[0].paragraphs[1];
            let end = crate::serializer::body_text::field_stream_ends(p)[0].unwrap();
            let items = &mut p.tracking.as_mut().unwrap().items;
            items.retain(|e| !matches!(e.item, TrackedItem::End { .. }) || e.pos < end);
            items.extend(markers(tc::DELETE, 1, end, end + 8 + reach));
            core.decide_text_change(1, true).unwrap();
            for document in reopened(&core.document) {
                let p = &document.sections[0].paragraphs[1];
                assert_eq!(p.text, want);
                assert!(p.controls.is_empty());
            }
        }
    }

    #[test]
    fn a_change_after_a_lifted_field_keeps_its_text() {
        let when = "2026-12-28T01:00:00Z";
        let mut core = open(RECORDED);
        let info = &mut core.document.doc_info;
        let author = author_record(info, "을").unwrap();
        let change = record(info, tc::INSERT, author, when);
        let p = &mut core.document.sections[0].paragraphs[1];
        assert_eq!(p.text, "일 앞글자 누름틀글자 뒷글자");
        // 필드 끝 표지 앞의 '자'와 뒤의 '뒷'을 을의 삽입으로 둔다.
        let at = |index: usize| (p.char_offsets[index], p.char_offsets[index] + 1);
        let (inside, outside) = (at(10), at(12));
        let items = &mut p.tracking.as_mut().unwrap().items;
        let place = items.len() - 1;
        items.splice(
            place..place,
            markers(tc::INSERT, change, inside.0, inside.1),
        );
        items.extend(markers(tc::INSERT, change, outside.0, outside.1));
        core.decide_text_change(1, true).unwrap();
        core.decide_text_change(1, false).unwrap();
        assert_eq!(core.document.sections[0].paragraphs[1].text, "일 앞글 글자");
    }

    #[test]
    fn a_field_closed_in_another_paragraph_is_not_cut_in_half() {
        let mut core = open(RECORDED);
        let paragraphs = &mut core.document.sections[0].paragraphs;
        let id = paragraphs[3].spanning_field_id(0).unwrap().0;
        paragraphs[13]
            .orphan_field_ends
            .push(crate::model::paragraph::OrphanFieldEnd {
                begin_id_ref: id,
                ..Default::default()
            });
        // 앞선 문단까지 처리하다 거절해도 저장한 결과가 한 바이트도 바뀌지 않아야 한다.
        let saved = |document: &Document| {
            (
                crate::serializer::serialize_document(document).unwrap(),
                crate::serializer::hwpx::serialize_hwpx(document).unwrap(),
            )
        };
        let before = saved(&core.document);
        assert!(core.decide_text_change(1, true).is_err());
        assert!(saved(&core.document) == before);
    }

    #[test]
    fn deciding_an_insertion_keeps_another_reviewers_insertion_inside_it() {
        let texts = |document: &Document| -> Vec<String> {
            let paragraphs = document.sections[0].paragraphs[1..4].iter();
            paragraphs.map(|p| p.text.clone()).collect()
        };
        for source in reopened(&open(NESTED).document) {
            let opened = || {
                let mut core = DocumentCore::new_empty();
                core.set_document(source.clone());
                core
            };
            // 갑을 거절하면 갑의 글만 사라지고 을의 글은 삽입 기록으로 남는다.
            let mut core = opened();
            core.decide_text_change(1, false).unwrap();
            let left = ["겹침 앞 을둘  뒤", "나눔 앞 을둘  뒤", "지움 앞  뒤"];
            for document in reopened(&core.document) {
                assert_eq!(texts(&document), left);
                let mut core = DocumentCore::new_empty();
                core.set_document(document);
                assert_eq!(tc::change_records(&core.document.doc_info).count(), 1);
                core.decide_text_change(1, false).unwrap();
                assert_eq!(
                    texts(&core.document),
                    ["겹침 앞  뒤", "나눔 앞  뒤", "지움 앞  뒤"]
                );
            }
            // 을의 글을 먼저 수락하면 본문이 되어, 갑을 거절해도 남는다.
            let mut core = opened();
            core.decide_text_change(2, true).unwrap();
            for document in reopened(&core.document) {
                let mut core = DocumentCore::new_empty();
                core.set_document(document);
                core.decide_text_change(1, false).unwrap();
                assert_eq!(texts(&core.document), left);
            }
            // 을을 거절하면 을의 글만 사라지고 갑의 앞뒤 글은 갑의 기록으로 남는다.
            let mut core = opened();
            core.decide_text_change(2, false).unwrap();
            assert_eq!(texts(&core.document)[0], "겹침 앞 갑하나 갑셋 뒤");
            core.decide_text_change(1, false).unwrap();
            assert_eq!(texts(&core.document)[0], "겹침 앞  뒤");
        }
    }

    #[test]
    fn an_insertion_fully_covered_by_another_only_loses_its_record() {
        let when = "2026-12-28T01:00:00Z";
        for accept in [true, false] {
            let mut core = DocumentCore::new_empty();
            core.create_blank_document_native().unwrap();
            core.insert_text_native(0, 0, 0, "앞을뒤").unwrap();
            let info = &mut core.document.doc_info;
            for name in ["갑", "을"] {
                let author = author_record(info, name).unwrap();
                record(info, tc::INSERT, author, when);
            }
            let p = &mut core.document.sections[0].paragraphs[0];
            let at = p.char_offsets[1];
            let [outer_begin, outer_end] = markers(tc::INSERT, 1, at, at + 1);
            let [begin, end] = markers(tc::INSERT, 2, at, at + 1);
            p.tracking = history(vec![outer_begin, begin, end, outer_end]);
            core.decide_text_change(1, accept).unwrap();
            assert_eq!(core.document.sections[0].paragraphs[0].text, "앞을뒤");
            assert_eq!(tc::change_records(&core.document.doc_info).count(), 1);
            core.decide_text_change(1, false).unwrap();
            assert_eq!(core.document.sections[0].paragraphs[0].text, "앞뒤");
        }
    }

    /// 본문과 표의 두 칸에 세 사람의 삽입을 세 겹으로 두고, 결정하는 순서와 수락·거절을 모두 바꿔 본다.
    #[test]
    fn three_nested_insertions_in_body_and_cells_keep_each_authors_text() {
        const LETTERS: &str = "앞가나다라마뒤";
        let when = "2026-12-28T01:00:00Z";
        // 글자마다 그 글을 넣은 사람. 0은 원래 있던 글이다.
        let owners = [0, 1, 2, 3, 2, 1, 0];
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.create_table_native(0, 0, 0, 1, 2).unwrap();
        for name in ["갑", "을", "병"] {
            let info = &mut core.document.doc_info;
            let author = author_record(info, name).unwrap();
            record(info, tc::INSERT, author, when);
        }
        fn table(document: &mut Document) -> &mut crate::model::table::Table {
            let paragraphs = &mut document.sections[0].paragraphs;
            let mut controls = paragraphs.iter_mut().flat_map(|p| &mut p.controls);
            let table = controls.find_map(|c| match c {
                Control::Table(table) => Some(table),
                _ => None,
            });
            table.unwrap()
        }
        fn texts(document: &mut Document) -> [String; 3] {
            let body = document.sections[0].paragraphs.last().unwrap().text.clone();
            let [left, right] = &table(document).cells[..] else {
                panic!("두 칸이 아니다");
            };
            let cell = |c: &crate::model::table::Cell| c.paragraphs[0].text.clone();
            [body, cell(left), cell(right)]
        }
        let nest = |p: &mut Paragraph| {
            assert!(p.text.is_empty());
            p.insert_text_at(0, LETTERS);
            let at = |index: usize| p.char_offsets[index];
            let [a, a_end] = markers(tc::INSERT, 1, at(1), at(6));
            let [b, b_end] = markers(tc::INSERT, 2, at(2), at(5));
            let [c, c_end] = markers(tc::INSERT, 3, at(3), at(4));
            p.tracking = history(vec![a, b, c, c_end, b_end, a_end]);
        };
        nest(core.document.sections[0].paragraphs.last_mut().unwrap());
        for cell in &mut table(&mut core.document).cells {
            nest(&mut cell.paragraphs[0]);
        }
        let orders = [
            [1, 2, 3],
            [1, 3, 2],
            [2, 1, 3],
            [2, 3, 1],
            [3, 1, 2],
            [3, 2, 1],
        ];
        for source in reopened(&core.document) {
            for order in orders {
                for choice in 0..8 {
                    let mut core = DocumentCore::new_empty();
                    core.set_document(source.clone());
                    let mut rejected = Vec::new();
                    for (turn, &who) in order.iter().enumerate() {
                        let accept = choice & (1 << who >> 1) != 0;
                        let id = who - order[..turn].iter().filter(|&&o| o < who).count() as u32;
                        core.decide_text_change(id, accept).unwrap();
                        if !accept {
                            rejected.push(who);
                        }
                        let want: String = (LETTERS.chars().zip(owners))
                            .filter(|(_, owner)| !rejected.contains(owner))
                            .map(|(c, _)| c)
                            .collect();
                        for mut document in reopened(&core.document) {
                            let left = 2 - turn;
                            assert_eq!(tc::change_records(&document.doc_info).count(), left);
                            let case = format!("{order:?} {choice} {turn}");
                            for text in texts(&mut document) {
                                assert_eq!(text, want, "{case}");
                            }
                        }
                    }
                }
            }
        }
    }

    /// 칸 안의 같은 삭제도 본문과 같게 처리하고, 칸 하나라도 처리할 수 없으면 문서를 그대로 둔다.
    #[test]
    fn a_deletion_across_fields_in_table_cells_is_decided_whole() {
        fn cells(document: &mut Document) -> &mut Vec<crate::model::table::Cell> {
            let paragraphs = &mut document.sections[0].paragraphs;
            let mut controls = paragraphs.iter_mut().flat_map(|p| &mut p.controls);
            let table = controls.find_map(|c| match c {
                Control::Table(table) => Some(&mut table.cells),
                _ => None,
            });
            table.unwrap()
        }
        let mut core = open(RECORDED);
        let fields = core.document.sections[0].paragraphs[1..5].to_vec();
        cells(&mut core.document)[0].paragraphs = fields[..2].to_vec();
        cells(&mut core.document)[1].paragraphs = fields[2..].to_vec();
        let texts = |document: &mut Document| -> Vec<String> {
            let paragraphs = cells(document).iter().flat_map(|c| &c.paragraphs);
            paragraphs.map(|p| p.text.clone()).collect()
        };
        let before = texts(&mut core.document);
        let source = core.document.clone();
        for (accept, want) in [
            (
                true,
                vec![
                    "일 앞글자 뒷글자".to_string(),
                    "이 앞글자 뒷글자".into(),
                    "삼 앞자들 뒷글자".into(),
                    "사 앞글자 하이글자 뒷글자".into(),
                ],
            ),
            (false, before),
        ] {
            let mut core = DocumentCore::new_empty();
            core.set_document(source.clone());
            core.decide_text_change(1, accept).unwrap();
            for mut document in reopened(&core.document) {
                assert_eq!(texts(&mut document), want);
            }
        }
        let mut core = DocumentCore::new_empty();
        core.set_document(source);
        // 둘째 칸의 링크를 반만 지우는 범위로 바꾼다.
        let p = &mut cells(&mut core.document)[1].paragraphs[1];
        let begin = crate::serializer::body_text::control_stream_slots(p)[0]
            .unwrap()
            .0;
        p.tracking = history(markers(tc::DELETE, 1, begin - 1, begin + 10).to_vec());
        let before = crate::serializer::serialize_document(&core.document).unwrap();
        assert!(core.decide_text_change(1, true).is_err());
        let after = crate::serializer::serialize_document(&core.document).unwrap();
        assert!(before == after);
    }

    /// 갑의 삽입 안에서 을이 글을 치다 문단을 나눴으면, 나눈 문단 끝도 을의 것이다.
    #[test]
    fn a_nested_paragraph_break_follows_its_own_author() {
        let when = "2026-12-28T01:00:00Z";
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "앞갑을둘셋뒤").unwrap();
        core.split_paragraph_native(0, 0, 3, None).unwrap();
        for name in ["갑", "을"] {
            let info = &mut core.document.doc_info;
            let author = author_record(info, name).unwrap();
            record(info, tc::INSERT, author, when);
        }
        core.document.doc_info.raw_stream_dirty = true;
        let paragraphs = &mut core.document.sections[0].paragraphs;
        let spans = |p: &Paragraph, ranges: [(usize, usize); 2], paraend: bool| {
            let at = |i: usize| p.char_offsets.get(i).copied().unwrap_or(length(p));
            let [outer, inner] = [0, 1].map(|i| {
                let (from, to) = ranges[i];
                let [begin, mut end] = markers(tc::INSERT, i as u32 + 1, at(from), at(to));
                if let TrackedItem::End { paraend: ends, .. } = &mut end.item {
                    *ends = paraend;
                }
                (begin, end)
            });
            history(vec![outer.0, inner.0, inner.1, outer.1])
        };
        paragraphs[0].tracking = spans(&paragraphs[0], [(1, 3), (2, 3)], true);
        paragraphs[1].tracking = spans(&paragraphs[1], [(0, 2), (0, 1)], false);
        let texts = |document: &Document| -> Vec<String> {
            let paragraphs = document.sections[0].paragraphs.iter();
            paragraphs.map(|p| p.text.clone()).collect()
        };
        assert_eq!(texts(&core.document), ["앞갑을", "둘셋뒤"]);
        for source in reopened(&core.document) {
            for (id, want) in [(1, vec!["앞을", "둘뒤"]), (2, vec!["앞갑셋뒤"])] {
                let mut core = DocumentCore::new_empty();
                core.set_document(source.clone());
                core.decide_text_change(id, false).unwrap();
                for document in reopened(&core.document) {
                    assert_eq!(texts(&document), want);
                    let mut core = DocumentCore::new_empty();
                    core.set_document(document);
                    core.decide_text_change(1, false).unwrap();
                    assert_eq!(texts(&core.document), ["앞뒤"]);
                }
            }
        }
    }
}
