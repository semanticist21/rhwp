//! 블록 책갈피와 메모의 필드 경계. 같은 글자 위치의 개체는 컨트롤 순서로 구분한다.

use super::field_query::{control_index_at_gap_end, raw_slot_gaps};
use crate::document_core::helpers::{logical_paragraph_length, logical_to_text_slot};
use crate::error::HwpError;
use crate::model::control::{Control, Field};
use crate::model::paragraph::{FieldRange, OrphanFieldEnd, Paragraph};

/// 필드 표지 앞까지 지나온 개체를 더한다. 글자 앞의 개체는 필드 안의 슬롯 수를 기록하지
/// 않던 문서에서도 세고, 글자와 같은 자리에 있을 때만 표지의 컨트롤 순서로 가린다.
fn field_logical(para: &Paragraph, text: usize, before_control: usize) -> usize {
    if !para.controls.iter().any(Control::is_logical_inline) {
        return text;
    }
    let len = para.text.chars().count();
    text + para
        .controls
        .iter()
        .zip(para.control_edit_positions())
        .enumerate()
        .filter(|(ci, (control, at))| {
            control.is_logical_inline() && ((*at).min(len), *ci) < (text, before_control)
        })
        .count()
}

#[derive(Debug, Clone, Copy)]
pub(super) struct FieldPoint {
    pub(super) paragraph: usize,
    pub(super) text: usize,
    pub(super) logical: usize,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct FieldAnchor {
    pub(super) start: FieldPoint,
    /// 손상된 파일에서 끝 표지가 빠졌어도 필드 본문과 시작 위치는 읽는다.
    pub(super) end: Option<FieldPoint>,
}

/// 한 문단에서 닫히는 필드의 두 경계. 필드 목록과 메모·책갈피가 같은 위치를 본다.
pub(super) fn field_range_points(
    para: &Paragraph,
    paragraph: usize,
    range: &FieldRange,
) -> (FieldPoint, FieldPoint) {
    let point = |text, before| FieldPoint {
        paragraph,
        text,
        logical: field_logical(para, text, before),
    };
    (
        point(range.start_char_idx, range.control_idx),
        point(
            range.end_char_idx,
            range.control_idx + 1 + range.inner_slot_count,
        ),
    )
}

/// 블록 책갈피와 메모의 양 끝을 글자와 논리 자리로 함께 읽는다.
pub(super) fn field_anchor(
    paragraphs: &[Paragraph],
    index: usize,
    ci: usize,
    field: &Field,
    position: impl FnOnce() -> usize,
) -> FieldAnchor {
    let para = &paragraphs[index];
    if let Some(range) = para
        .field_ranges
        .iter()
        .find(|range| range.control_idx == ci)
    {
        let (start, end) = field_range_points(para, index, range);
        return FieldAnchor {
            start,
            end: Some(end),
        };
    }
    let text = position().min(para.char_offsets.len());
    let start = FieldPoint {
        paragraph: index,
        text,
        logical: field_logical(para, text, ci),
    };
    let end = paragraphs
        .iter()
        .enumerate()
        .skip(index + 1)
        .find_map(|(paragraph, para)| {
            para.orphan_field_ends
                .iter()
                .find(|end| field.field_id != 0 && end.begin_id_ref == field.field_id)
                .map(|end| FieldPoint {
                    paragraph,
                    text: end.char_idx,
                    logical: field_logical(para, end.char_idx, end.control_count),
                })
        });
    FieldAnchor { start, end }
}

#[derive(Clone, Copy)]
struct Boundary {
    text: usize,
    raw: u32,
    control: usize,
    paragraph_end: u32,
}

/// 여는 표지는 같은 위치의 다른 필드 뒤에, 닫는 표지는 다음 필드 앞에 둔다.
fn boundary(
    para: &Paragraph,
    offset: usize,
    logical: bool,
    opening: bool,
) -> Result<Boundary, HwpError> {
    let invalid = || HwpError::InvalidField("필드 범위가 문단과 맞지 않습니다".into());
    let (text, passed) = if logical {
        if offset > logical_paragraph_length(para) {
            return Err(invalid());
        }
        logical_to_text_slot(para, offset)
    } else {
        (offset, 0)
    };
    let gaps = raw_slot_gaps(para)?;
    let &(first, last) = gaps.get(text).ok_or_else(invalid)?;
    let paragraph_end = gaps[gaps.len() - 1].1;
    let (raw, control) =
        if !opening && passed == 0 {
            (
                first,
                text.checked_sub(1)
                    .map_or(0, |prev| control_index_at_gap_end(para, &gaps, prev)),
            )
        } else if logical && para.controls.iter().any(Control::is_logical_inline) {
            // 같은 글자 자리의 다음 개체 앞에서 연다. 끝은 마지막으로 지난 개체 바로 뒤다.
            let slots = crate::serializer::body_text::control_stream_slots(para);
            let mut here = para.controls.iter().zip(slots).enumerate().filter_map(
                |(index, (control, slot))| {
                    let (position, at) = slot?;
                    (control.is_logical_inline() && at == text).then_some((position, index))
                },
            );
            if opening {
                here.nth(passed)
                    .unwrap_or_else(|| (last, control_index_at_gap_end(para, &gaps, text)))
            } else {
                let (position, index) = here.nth(passed - 1).ok_or_else(invalid)?;
                (position + 8, index + 1)
            }
        } else {
            (last, control_index_at_gap_end(para, &gaps, text))
        };
    Ok(Boundary {
        text,
        raw,
        control,
        paragraph_end,
    })
}

/// 글자 `text`에서 열어 `end`에서 닫는 필드가 그 자리의 개인 정보 보호 필드보다 앞에서 열려야 하면 그
/// (원시 위치, 컨트롤 번호). 빈 필드는 보호한 글에 들지 않고, 보호한 글을 모두 감싼 필드는 보호 필드를 품는다.
pub(super) fn slot_before_protection(
    para: &Paragraph,
    text: usize,
    end: usize,
) -> Option<(u32, usize)> {
    let control = para.protection_starting_at(text)?;
    let range = para
        .field_ranges
        .iter()
        .find(|range| range.control_idx == control)?;
    if text < end && end < range.end_char_idx {
        return None;
    }
    let (raw, _) = (*crate::serializer::body_text::control_stream_slots(para).get(control)?)?;
    Some((raw, control))
}

/// 문단 목록에서 고른 범위에 시작·끝 표지를 함께 넣고 시작 컨트롤 번호를 돌려준다.
/// 호출자가 필드 종류별 겹침 규칙을 검사한다. 양쪽 경계를 모두 확인한 뒤에만 문서를 바꾼다.
pub(crate) fn wrap_field_slots(
    list: &mut [Paragraph],
    start: (usize, usize),
    end: (usize, usize),
    logical: bool,
    field: Field,
) -> Result<usize, HwpError> {
    if start > end || end.0 >= list.len() {
        return Err(HwpError::InvalidField(
            "필드 범위가 문단과 맞지 않습니다".into(),
        ));
    }
    let mut begin = boundary(&list[start.0], start.1, logical, true)?;
    let mut close = if start == end {
        begin
    } else {
        boundary(&list[end.0], end.1, logical, false)?
    };
    let single = start.0 == end.0;
    let last = if single { close.text } else { usize::MAX };
    if let Some((raw, control)) = slot_before_protection(&list[start.0], begin.text, last)
        .filter(|&(_, control)| control < begin.control)
    {
        (begin.raw, begin.control) = (raw, control);
        if start == end {
            close = begin;
        }
    }
    if single && (close.control < begin.control || close.raw < begin.raw) {
        return Err(HwpError::InvalidField(
            "필드의 끝이 시작보다 앞에 있습니다".into(),
        ));
    }
    let field_id = field.field_id;
    let (begin_ctrl_id, memo_index) = crate::parser::body_text::field_end_identity(&field);
    let para = &mut list[start.0];
    // 한 문단의 글을 감싸면 그 글의 변경 기록이 두 표지까지 덮는다. 끝 표지만 밖에 남으면 그 기록을 거절할 때 메모가 빈다.
    let tracking = (single && begin.raw < close.raw)
        .then(|| para.tracking.take())
        .flatten();
    para.shift_field_controls_for_insert(begin.control, begin.text);
    para.shift_position_metadata_for_stream_insertion(begin.raw, 8);
    for offset in &mut para.char_offsets[begin.text..] {
        *offset += 8;
    }
    para.align_ctrl_data_records();
    para.controls.insert(begin.control, Control::Field(field));
    para.ctrl_data_records.insert(begin.control, None);
    para.char_count = begin.paragraph_end + 9;
    para.has_para_text = true;
    para.invalidate_layout_inputs();
    let para = &mut list[end.0];
    let shifted = if single { 8 } else { 0 };
    para.shift_position_metadata_for_stream_insertion(close.raw + shifted, 8);
    if let Some(mut tracking) = tracking {
        tracking.wrap(begin.raw, close.raw, 8);
        para.tracking = Some(tracking);
        para.invalidate_stored_text_partition();
    }
    for offset in &mut para.char_offsets[close.text..] {
        *offset += 8;
    }
    para.char_count = close.paragraph_end + shifted + 9;
    para.has_para_text = true;
    para.invalidate_layout_inputs();
    if single {
        para.field_ranges.push(FieldRange {
            start_char_idx: begin.text,
            end_char_idx: close.text,
            control_idx: begin.control,
            inner_slot_count: close.control - begin.control,
            ..Default::default()
        });
        // 같은 자리에서 닫는 댓글은 안쪽(나중에 연 필드)부터 쓴다.
        para.field_ranges
            .sort_by_key(|range| (range.end_char_idx, std::cmp::Reverse(range.control_idx)));
    } else {
        let at = para.orphan_field_ends.partition_point(|other| {
            (other.char_idx, other.control_count) < (close.text, close.control)
        });
        para.orphan_field_ends.insert(
            at,
            OrphanFieldEnd {
                char_idx: close.text,
                control_count: close.control,
                begin_id_ref: field_id,
                begin_ctrl_id,
                memo_index,
                ..Default::default()
            },
        );
    }
    Ok(begin.control)
}
