//! 문단을 HWP5 글자 축 위의 글자·컨트롤·표지로 펼친다. 저장 전 검사와 쓰기가 같은 순서를 쓴다.

use crate::model::control::{Control, CTRL_CHAR_CODE_UNITS};
use crate::model::paragraph::Paragraph;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum InlineItem<'a> {
    Character(usize, char),
    Control(usize),
    TitleMark { ignore: bool },
    MarkpenBegin(&'a str),
    MarkpenEnd,
}

/// `(축 위치, 항목)` 목록과 축의 끝. 글자 위치가 컨트롤·표지 자리와 맞지 않으면 `None`.
pub(super) fn items(paragraph: &Paragraph) -> Option<(Vec<(u32, InlineItem<'_>)>, u32)> {
    let characters = paragraph.text.chars().collect::<Vec<_>>();
    if paragraph.char_offsets.len() != characters.len() {
        return None;
    }
    let mut cursor = Cursor {
        paragraph,
        items: Vec::new(),
        position: 0,
        controls: 0,
        title_marks: 0,
    };
    for (index, (&character, &offset)) in characters.iter().zip(&paragraph.char_offsets).enumerate()
    {
        while cursor.position + CTRL_CHAR_CODE_UNITS <= offset && cursor.push_slot() {}
        if cursor.position != offset {
            return None;
        }
        let next = paragraph
            .char_offsets
            .get(index + 1)
            .copied()
            .unwrap_or(paragraph.char_count.saturating_sub(1));
        if cursor.is_auto_number_placeholder(character, next) {
            cursor.push_slot();
            continue;
        }
        cursor
            .items
            .push((offset, InlineItem::Character(index, character)));
        cursor.position += match character {
            '\t' => CTRL_CHAR_CODE_UNITS,
            _ => character.len_utf16() as u32,
        };
    }
    while cursor.push_slot() {}
    if cursor.title_marks != paragraph.title_marks.len() {
        return None;
    }
    let Cursor {
        mut items,
        position,
        ..
    } = cursor;
    // 형광펜 표지는 축을 차지하지 않는다. 같은 자리의 글자·컨트롤보다 앞에 둔다.
    let mut from = 0;
    for mark in &paragraph.markpen_marks {
        let offset = mark.stream_position(paragraph);
        let at = from
            + items[from..]
                .iter()
                .position(|(start, _)| *start >= offset)
                .unwrap_or(items.len() - from);
        let item = match &mark.color {
            Some(color) => InlineItem::MarkpenBegin(color),
            None => InlineItem::MarkpenEnd,
        };
        items.insert(at, (offset, item));
        from = at + 1;
    }
    Some((items, position))
}

struct Cursor<'a> {
    paragraph: &'a Paragraph,
    items: Vec<(u32, InlineItem<'a>)>,
    position: u32,
    controls: usize,
    title_marks: usize,
}

impl Cursor<'_> {
    /// 현재 위치의 8유닛 자리에 제목 차례 표지나 다음 컨트롤을 놓는다. 놓을 것이 없으면 `false`.
    fn push_slot(&mut self) -> bool {
        let item = match self.paragraph.title_marks.get(self.title_marks) {
            Some(mark) if mark.pos == self.position => {
                self.title_marks += 1;
                InlineItem::TitleMark {
                    ignore: mark.ignore,
                }
            }
            _ if self.controls < self.paragraph.controls.len() => {
                self.controls += 1;
                InlineItem::Control(self.controls - 1)
            }
            _ => return false,
        };
        self.items.push((self.position, item));
        self.position += CTRL_CHAR_CODE_UNITS;
        true
    }

    /// 자동 번호는 컨트롤 자리에 공백 글자 하나를 겹쳐 둔다. 그 공백은 글자가 아니다.
    fn is_auto_number_placeholder(&self, character: char, next: u32) -> bool {
        character == ' '
            && next >= self.position + CTRL_CHAR_CODE_UNITS
            && matches!(
                self.paragraph.controls.get(self.controls),
                Some(Control::AutoNumber(_))
            )
            && self
                .paragraph
                .title_marks
                .get(self.title_marks)
                .is_none_or(|mark| mark.pos > self.position + 1)
    }
}
