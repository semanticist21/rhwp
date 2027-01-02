//! 링크·누름틀·책갈피·메모의 시작·끝 표지를 지우는 편집.
//!
//! 한글은 표지 하나가 지운 글 사이에 들면 필드를 걷고 남은 글을 본문에 둔다. 지운 글이 표지에 닿기만 하면 글을 모두
//! 잃은 필드도 남긴다. 표지 자리에서 누른 백스페이스·Delete는 글자 대신 필드만 걷는다.

use super::clipboard::ALL_OBJECTS;
use super::text_editing::boundary_controls_to_delete;
use crate::document_core::hyperlink::{original_link_formats, HyperlinkTarget};
use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::control::{Control, FieldType, CTRL_CHAR_CODE_UNITS};
use crate::model::paragraph::{Paragraph, StreamSlot};
use crate::model::style::CharShapeMods;

/// (문단, (글자, 그 자리에서 지나온 개체 수))
pub(super) type RangeEnd = (usize, (usize, usize));
/// 링크를 걸기 전 모양으로 되돌릴 (글자 시작, 글자 끝, 모양)
type LinkFormat = (usize, usize, CharShapeMods);

/// 표지 하나를 잃으면 걷는 필드인가. 다른 필드는 한글에서 확인하지 않았다.
pub(super) fn goes_with_mark(control: Option<&Control>) -> bool {
    matches!(control, Some(Control::Field(field))
        if field.is_memo()
            || matches!(field.field_type, FieldType::Hyperlink | FieldType::ClickHere | FieldType::Bookmark))
}

/// 문단의 `[start, end)`에서 지우는 첫 자리부터 마지막 자리까지의 저장 범위. `edges`는 범위의 시작과 끝이 이 문단에
/// 있는지다. 없으면 그쪽은 문단 끝까지다.
fn erased_span(
    p: &Paragraph,
    start: (usize, usize),
    end: (usize, usize),
    edges: (bool, bool),
) -> Option<(u32, u32)> {
    let chars = p.text.chars().enumerate().skip(start.0);
    let chars = chars
        .take(end.0.saturating_sub(start.0))
        .filter_map(|(i, c)| {
            let at = *p.char_offsets.get(i)?;
            Some((at, at + Paragraph::char_stream_len(c)))
        });
    let objects = boundary_controls_to_delete(p, start, end, edges);
    let slots = p.stream_slots(&mut Vec::new());
    let objects = slots.iter().filter_map(|entry| match entry.slot {
        StreamSlot::Control(i)
            if objects.contains(&i) && Paragraph::is_split_movable_control(&p.controls[i]) =>
        {
            Some((entry.pos, entry.pos + CTRL_CHAR_CODE_UNITS))
        }
        _ => None,
    });
    let (from, to) = (chars.chain(objects)).reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))?;
    Some((
        if edges.0 { from } else { 0 },
        if edges.1 { to } else { u32::MAX },
    ))
}

/// 두 문단에 걸친 필드 `id`의 시작과 끝 표지를 함께 걷는다. 짝을 찾지 못하면 그대로 둔다.
fn lift_spanning_field(paragraphs: &mut [Paragraph], id: u32) -> bool {
    let begin = paragraphs.iter().enumerate().find_map(|(index, p)| {
        let own = |(ci, c): (usize, &Control)| {
            (goes_with_mark(Some(c))
                && matches!(c, Control::Field(f) if f.field_id == id)
                && !p.field_ranges.iter().any(|r| r.control_idx == ci))
            .then_some(ci)
        };
        Some((index, p.controls.iter().enumerate().find_map(own)?))
    });
    let end = paragraphs.iter().enumerate().find_map(|(index, p)| {
        let mut ends = p.orphan_field_ends.iter();
        Some((index, ends.position(|end| end.begin_id_ref == id)?))
    });
    let (Some(begin), Some(end)) = (begin, end) else {
        return false;
    };
    paragraphs[end.0].remove_orphan_field_end(end.1);
    paragraphs[begin.0].remove_unclosed_field_begin(begin.1)
}

/// 지우는 글 사이에 시작이나 끝 표지가 든 필드를 걷고, 링크를 걸기 전 모양을 문단 번호와 함께 돌려준다. 글자 자리는
/// 그대로다.
fn lift_crossed_fields(
    paragraphs: &mut [Paragraph],
    start: RangeEnd,
    end: RangeEnd,
) -> Vec<(usize, Vec<LinkFormat>)> {
    let mut formats = Vec::new();
    let mut kept = vec![0];
    for index in start.0..(end.0 + 1).min(paragraphs.len()) {
        let edges = (index == start.0, index == end.0);
        loop {
            let p = &paragraphs[index];
            if !p.controls.iter().any(|c| goes_with_mark(Some(c))) && p.orphan_field_ends.is_empty()
            {
                break;
            }
            let from = if edges.0 { start.1 } else { (0, 0) };
            let to = if edges.1 {
                end.1
            } else {
                (p.text.chars().count(), ALL_OBJECTS)
            };
            let Some(span) = erased_span(p, from, to, edges) else {
                break;
            };
            let within = |pos: u32| span.0 <= pos && pos < span.1;
            let crossed = p.field_ranges.iter().find(|range| {
                (edges.0 || edges.1)
                    && goes_with_mark(p.controls.get(range.control_idx))
                    && (p.field_marks(range)).is_some_and(|marks| marks.into_iter().any(within))
            });
            if let Some(range) = crossed {
                let control = range.control_idx;
                formats.push((index, original_link_formats(p, range)));
                if paragraphs[index].unwrap_field_control(control) {
                    continue;
                }
                break;
            }
            let spanning = (p.stream_slots(&mut Vec::new()).iter())
                .filter(|entry| within(entry.pos))
                .find_map(|entry| {
                    match entry.slot {
                        StreamSlot::OrphanEnd(i) => Some(p.orphan_field_ends[i].begin_id_ref),
                        StreamSlot::Control(i) if goes_with_mark(p.controls.get(i)) => {
                            let closed = p.field_ranges.iter().any(|r| r.control_idx == i);
                            match &p.controls[i] {
                                Control::Field(field) if !closed => Some(field.field_id),
                                _ => None,
                            }
                        }
                        _ => None,
                    }
                    .filter(|id| !kept.contains(id))
                });
            let Some(id) = spanning else { break };
            if !lift_spanning_field(paragraphs, id) {
                kept.push(id);
            }
        }
    }
    formats.retain(|(_, formats)| !formats.is_empty());
    formats
}

/// 캐럿 옆의 필드 표지.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FieldEdge {
    pub control_index: usize,
    pub field_id: u32,
    /// `hyperlink`·`clickHere`·`bookmark`
    pub kind: &'static str,
    /// 캐럿 옆에 있는 것이 시작 표지인가.
    pub begin: bool,
}

impl DocumentCore {
    /// `[start, end)`를 지우기 전에 부른다. [`lift_crossed_fields`]를 하고, 걷은 링크의 남은 글을 링크를 걸기 전 모양으로
    /// 되돌린다. `list`는 `start`와 `end`의 문단 번호가 가리키는 목록이다. 잘못된 범위는 지우는 쪽이 거절한다.
    pub(super) fn drop_crossed_fields(
        &mut self,
        list: impl for<'a> Fn(&'a mut Self) -> Result<&'a mut [Paragraph], HwpError>,
        start: RangeEnd,
        end: RangeEnd,
    ) -> Result<(), HwpError> {
        let paragraphs = list(self)?;
        let length = |index: usize| paragraphs.get(index).map(|p| p.text.chars().count());
        if start.0 > end.0
            || (start.0 == end.0 && start.1 .0 > end.1 .0)
            || length(start.0).is_none_or(|length| start.1 .0 > length)
            || length(end.0).is_none()
        {
            return Ok(());
        }
        let formats = lift_crossed_fields(paragraphs, start, end);
        for (index, formats) in formats {
            let mut p = list(self)?[index].clone();
            self.restore_link_format(&mut p, formats)?;
            list(self)?[index] = p;
            self.rebuild_resolved_styles();
        }
        Ok(())
    }

    /// 글자 `offset`에 선 캐럿에서 백스페이스(`forward`가 거짓)나 Delete를 누르면 글자 대신 만나는 필드 표지.
    /// `inside`는 캐럿이 든 필드의 컨트롤 번호이고, `after_object`는 캐럿이 그 자리의 개체 뒤인가다. 한글은 여기서 필드를
    /// 지울지 묻고, 빈 필드 안에서는 아무것도 하지 않는다.
    #[allow(clippy::too_many_arguments)]
    pub fn field_edge_at_caret_native(
        &self,
        section: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        offset: usize,
        after_object: bool,
        inside: Option<usize>,
        forward: bool,
    ) -> Result<Option<FieldEdge>, HwpError> {
        let p = self.hyperlink_paragraph(&HyperlinkTarget {
            section,
            para,
            cell_path: path.to_vec(),
        })?;
        let caret = p.caret_stream_pos(offset, after_object, inside);
        let found = p.field_ranges.iter().find_map(|range| {
            let marks = p.field_marks(range)?;
            let next = |pos: u32| {
                if forward {
                    pos == caret
                } else {
                    pos + CTRL_CHAR_CODE_UNITS == caret
                }
            };
            let at = marks.into_iter().position(next)?;
            let empty = marks[0] + CTRL_CHAR_CODE_UNITS == marks[1];
            (!(empty && inside == Some(range.control_idx))).then_some((range.control_idx, at == 0))
        });
        let Some((control_index, begin)) = found else {
            return Ok(None);
        };
        let Some(Control::Field(field)) = p.controls.get(control_index) else {
            return Ok(None);
        };
        let kind = match field.field_type {
            FieldType::Hyperlink => "hyperlink",
            FieldType::ClickHere => "clickHere",
            FieldType::Bookmark => "bookmark",
            // 메모 끝에 친 글은 메모에 들어 캐럿이 표지 안팎 어디인지 알 수 없다. 방금 친 글자를 지울 수 있게 묻지 않는다.
            _ => return Ok(None),
        };
        Ok(Some(FieldEdge {
            control_index,
            field_id: field.field_id,
            kind,
            begin,
        }))
    }

    /// 필드의 두 표지만 걷고 글을 남긴다. 링크의 글은 링크를 걸기 전 모양으로 돌아간다. `record`는 변경을 추적할 때의
    /// 작성자와 시각이다.
    pub fn remove_field_marks_native(
        &mut self,
        section: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        control: usize,
        record: Option<(&str, &str)>,
    ) -> Result<(), HwpError> {
        if let Some((author, date)) = record {
            return self.record_field_removal(section, para, path, control, author, date);
        }
        let mut p = self.code_paragraph_mut(section, para, path)?.clone();
        let range = (p.field_ranges.iter())
            .find(|range| range.control_idx == control && goes_with_mark(p.controls.get(control)))
            .cloned()
            .ok_or_else(|| HwpError::InvalidField("지울 필드를 찾을 수 없습니다".into()))?;
        let formats = original_link_formats(&p, &range);
        let turns = self.field_turns();
        if !p.unwrap_field_control(control) {
            return Err(HwpError::InvalidField(
                "필드의 시작과 끝을 찾을 수 없습니다".into(),
            ));
        }
        self.restore_link_format(&mut p, formats)?;
        self.rebuild_resolved_styles();
        self.finish_recorded_text(section, para, path, p)?;
        self.restore_field_turns(turns);
        Ok(())
    }
}
