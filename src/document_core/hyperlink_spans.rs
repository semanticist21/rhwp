//! 여러 문단에 걸친 글자 하이퍼링크. 한컴처럼 링크는 하나이고, 시작 표지는 첫 문단에, 끝 표지는 끝 문단에 있다.
//! 그 사이 표의 칸은 다른 문단 목록이라 링크에 들지 않는다.

use super::hyperlink::{
    after_field_insert, lead_shape_from_mark, link_field, HyperlinkDestination, HyperlinkTarget,
    PreparedLink,
};
use super::queries::BookmarkPlace;
use super::DocumentCore;
use crate::error::HwpError;
use crate::model::control::{Control, Field, FieldType};
use crate::model::event::DocumentEvent;
use crate::model::paragraph::Paragraph;

/// 한 문단 목록에서 여러 문단에 걸친 링크.
#[derive(Debug)]
pub(crate) struct LinkSpan {
    field_id: u32,
    pub(crate) first: usize,
    /// 첫 문단에서 링크를 여는 컨트롤.
    pub(crate) control: usize,
    start: usize,
    pub(crate) last: usize,
    end: usize,
}

impl LinkSpan {
    pub(crate) fn covers(&self, para: usize) -> bool {
        (self.first..=self.last).contains(&para)
    }

    /// `list`의 `para` 문단에서 링크가 덮은 글자 범위.
    pub(crate) fn part(&self, list: &[Paragraph], para: usize) -> Option<(usize, usize)> {
        let len = list.get(para)?.text.chars().count();
        let start = if para == self.first { self.start } else { 0 };
        let end = if para == self.last { self.end } else { len };
        self.covers(para).then_some((start, end))
    }

    pub(crate) fn field<'a>(&self, list: &'a [Paragraph]) -> Option<&'a Field> {
        match list.get(self.first)?.controls.get(self.control)? {
            Control::Field(field) => Some(field),
            _ => None,
        }
    }

    /// 링크가 지나는 문단 `target`에서 시작 표지가 있는 문단의 주소.
    pub(crate) fn owner(&self, target: &HyperlinkTarget) -> HyperlinkTarget {
        let mut owner = target.clone();
        match owner.cell_path.last_mut() {
            Some(step) => step.2 = self.first,
            None => owner.para = self.first,
        }
        owner
    }
}

/// 끝 표지까지 있는 여러 문단 링크를 끝 문단 차례로 준다.
pub(crate) fn link_spans(list: &[Paragraph]) -> Vec<LinkSpan> {
    let mut open: Vec<(u32, usize, usize)> = Vec::new();
    let mut spans = Vec::new();
    for (index, p) in list.iter().enumerate() {
        for end in &p.orphan_field_ends {
            let Some(at) = open.iter().rposition(|&(id, ..)| id == end.begin_id_ref) else {
                continue;
            };
            let (field_id, first, control) = open.remove(at);
            spans.push(LinkSpan {
                field_id,
                first,
                control,
                start: list[first].control_text_positions()[control],
                last: index,
                end: end.char_idx,
            });
        }
        for (control, item) in p.controls.iter().enumerate() {
            if let Control::Field(field) = item {
                if field.field_type == FieldType::Hyperlink
                    && field.field_id != 0
                    && !p.field_ranges.iter().any(|r| r.control_idx == control)
                {
                    open.push((field.field_id, index, control));
                }
            }
        }
    }
    spans
}

fn place(target: &HyperlinkTarget) -> BookmarkPlace {
    BookmarkPlace {
        section: target.section,
        para: target.para,
        cell_path: target.cell_path.clone(),
        header_footer: None,
    }
}

/// 다른 필드의 한쪽 끝만 덮은 범위. 필드는 서로 안에 들 수만 있다.
pub(super) fn cuts_field() -> HwpError {
    HwpError::refusal(
        "다른 필드의 한쪽 끝에 걸친 글에는 하이퍼링크를 넣을 수 없습니다. 필드 전체나 필드 안의 글을 골라 주세요",
    )
}

fn invalid(message: &str) -> HwpError {
    HwpError::InvalidField(message.into())
}

impl DocumentCore {
    /// `target` 문단을 지나는 여러 문단 링크 가운데 번호가 `field_id`인 것.
    pub(super) fn link_span(
        &self,
        target: &HyperlinkTarget,
        field_id: u32,
    ) -> Result<Option<LinkSpan>, HwpError> {
        let (list, index) = self.hyperlink_paragraph_list(target)?;
        Ok(link_spans(list)
            .into_iter()
            .find(|span| span.field_id == field_id && span.covers(index)))
    }

    /// `target` 문단의 `start` 글자부터 같은 문단 목록의 `end`(문단, 글자)까지 링크 하나를 건다. 문단은 나뉜 채로 둔다.
    pub fn insert_spanning_hyperlink_native(
        &mut self,
        target: &HyperlinkTarget,
        start: usize,
        end: (usize, usize),
        destination: &HyperlinkDestination,
        tooltip: &str,
        mail_as_web: bool,
    ) -> Result<u32, HwpError> {
        let (list, first) = self.hyperlink_paragraph_list(target)?;
        if end.0 < first {
            return Err(invalid("하이퍼링크는 앞에서 뒤로의 범위가 필요합니다"));
        }
        if end.0 == first {
            return self.insert_described_hyperlink_native(
                target,
                start,
                end.1,
                destination,
                tooltip,
                mail_as_web,
            );
        }
        let covered = list
            .get(first..=end.0)
            .ok_or_else(|| invalid("문단 인덱스 초과"))?;
        let middle = &covered[1..covered.len() - 1];
        if start >= covered[0].text.chars().count()
            && end.1 == 0
            && middle.iter().all(|p| p.text.is_empty())
        {
            return Err(invalid("하이퍼링크는 비어 있지 않은 범위가 필요합니다"));
        }
        let PreparedLink { command, assign } =
            self.prepare_link(destination, tooltip, mail_as_web)?;
        let field_id = self.next_click_here_field_id();
        let wrapped = self.wrap_field(
            &place(target),
            start,
            end,
            false,
            link_field(command, field_id),
            ("하이퍼링크는", "하이퍼링크를"),
        )?;
        if !wrapped {
            return Err(cuts_field());
        }
        let control = (self.hyperlink_paragraph(target)?.controls.iter())
            .position(|c| matches!(c, Control::Field(field) if field.field_id == field_id))
            .ok_or_else(|| invalid("하이퍼링크 필드를 찾을 수 없습니다"))?;
        if start == 0 {
            let p = match target.cell_path.as_slice() {
                [] => &mut self.document.sections[target.section].paragraphs[target.para],
                path => self.get_cell_paragraph_mut_by_path(target.section, target.para, path)?,
            };
            let slots = crate::serializer::body_text::control_stream_slots(p);
            if let Some((mark, _)) = slots[control] {
                lead_shape_from_mark(p, mark);
            }
        }
        if let Some((kind, at, id)) = assign {
            self.set_link_object_id(kind, &after_field_insert(at, target, control), id)?;
        }
        self.link_changed(target, field_id);
        Ok(field_id)
    }

    /// 여러 문단 링크의 시작과 끝 표지만 걷는다. 글과 지금 서식은 남긴다.
    pub(super) fn remove_link_span(
        &mut self,
        target: &HyperlinkTarget,
        span: &LinkSpan,
    ) -> Result<(), HwpError> {
        let owner = span.owner(target);
        self.unwrap_field(&place(&owner), span.control)?;
        self.link_changed(&owner, span.field_id);
        Ok(())
    }

    fn link_changed(&mut self, target: &HyperlinkTarget, field_id: u32) {
        self.invalidate_page_tree_cache();
        self.event_log.push(DocumentEvent::HyperlinkChanged {
            section: target.section,
            para: target.para,
            cell_path: target.cell_path.clone(),
            field_id,
        });
    }
}
