//! 선택한 글자를 제자리에서 바꿔 글자 모양, 책갈피와 필드의 경계를 보존한다.

use super::Paragraph;
use crate::error::HwpError;

impl Paragraph {
    /// 글자를 가려도 선택 끝에 붙은 삭제 원문 등이 선택 앞으로 이동하지 않도록 저장 축을 보존한다.
    pub(crate) fn mask_text_preserving_review(
        &mut self,
        start: usize,
        text: &str,
        mask: char,
    ) -> Result<(), HwpError> {
        let invalid = || HwpError::InvalidField("가릴 원문의 글자나 위치가 바뀌었습니다".into());
        let chars: Vec<_> = text.chars().collect();
        let end = start.checked_add(chars.len()).ok_or_else(invalid)?;
        if chars.is_empty()
            || mask.is_control()
            || mask.is_whitespace()
            || mask == '\u{fffc}'
            || self.char_offsets.get(start..end).is_none()
            || text.contains('\u{fffc}')
            || self
                .text
                .chars()
                .skip(start)
                .take(chars.len())
                .ne(chars.iter().copied())
        {
            return Err(invalid());
        }
        let mut mapped = Vec::new();
        if let Some(history) = &self.tracking {
            let mut delta = 0i64;
            let mut after = Vec::with_capacity(chars.len());
            for (i, c) in chars.iter().enumerate() {
                let last = self.char_offsets[start + i]
                    .checked_add(Self::char_stream_len(*c))
                    .ok_or_else(invalid)?;
                delta +=
                    i64::from(Self::char_stream_len(mask)) - i64::from(Self::char_stream_len(*c));
                after.push((last, delta));
            }
            for entry in &history.items {
                let offset = after.partition_point(|(last, _)| *last <= entry.pos);
                if offset < chars.len() && self.char_offsets[start + offset] < entry.pos {
                    return Err(invalid());
                }
                let shift = offset.checked_sub(1).map_or(0, |i| after[i].1);
                mapped.push(u32::try_from(i64::from(entry.pos) + shift).map_err(|_| invalid())?);
            }
        }
        let mut history = self.tracking.take();
        self.replace_text_inheriting_char_shapes(
            start,
            chars.len(),
            &mask.to_string().repeat(chars.len()),
        );
        if let Some(tracking) = &mut history {
            for (entry, pos) in tracking.items.iter_mut().zip(mapped) {
                entry.pos = pos;
            }
        }
        self.tracking = history;
        Ok(())
    }

    pub(crate) fn convert_letters(
        &mut self,
        changes: &[(usize, String, String)],
    ) -> Result<(), HwpError> {
        let invalid = || HwpError::InvalidField("글자 변환 위치와 원문이 일치하지 않습니다".into());
        let chars: Vec<char> = self.text.chars().collect();
        if self.char_offsets.len() != chars.len() {
            return Err(invalid());
        }
        let mut output = String::with_capacity(self.text.len());
        let mut cursor = 0;
        let mut sizes = Vec::new();
        let mut tabs = Vec::new();
        let mut tab_count = 0;
        for (at, old, new) in changes {
            let from = old.chars().count();
            let to = new.chars().count();
            let end = at.checked_add(from).ok_or_else(invalid)?;
            if *at < cursor
                || end > chars.len()
                || !(1..=2).contains(&from)
                || !(1..=2).contains(&to)
                || old.chars().ne(chars[*at..end].iter().copied())
                || old
                    .chars()
                    .chain(new.chars())
                    .any(|c| c.is_control() || c == '\u{fffc}' || Self::char_stream_len(c) != 1)
            {
                return Err(invalid());
            }
            // 두 글자 사이에 검토 경계가 있으면 합친 뒤 각각의 변경을 거절할 수 없다.
            if from > to
                && self.tracking.as_ref().is_some_and(|tracking| {
                    tracking.items.iter().any(|entry| {
                        self.char_offsets[*at] < entry.pos && entry.pos <= self.char_offsets[at + 1]
                    })
                })
            {
                return Err(HwpError::refusal(
                    "글자와 탁점 사이의 변경 내용을 먼저 검토해 주세요.",
                ));
            }
            tab_count += Self::tab_count(&chars[cursor..*at]);
            if tabs.last() != Some(&tab_count) {
                tabs.push(tab_count);
            }
            output.extend(&chars[cursor..*at]);
            output.push_str(new);
            if from != to {
                sizes.push((*at, from, to));
            }
            cursor = end;
        }
        output.extend(&chars[cursor..]);
        for (at, from, to) in sizes.into_iter().rev() {
            let after = at + 1;
            if from > to {
                // 탁점을 합칠 때 본체 글자와 그 서식은 그대로 두고 둘째 글자만 줄인다.
                self.delete_text_at(after, 1);
                for mark in &mut self.title_marks {
                    if mark.char_idx > after {
                        mark.char_idx -= 1;
                    }
                }
                continue;
            }
            // 탁점을 펼칠 때 본체 바로 뒤, 뒤따르는 책갈피·필드 슬롯 앞에 한 칸 늘린다.
            // 캐럿 입력은 같은 자리의 표식을 안팎으로 고를 수 있어 여기서는 원문 스트림 축을 쓴다.
            let unit = self.char_offsets[at] + 1;
            self.shift_format_positions(unit, 1);
            if let Some(tracking) = &mut self.tracking {
                tracking.expand_character(self.char_offsets[at]);
            }
            for pos in &mut self.char_offsets[after..] {
                *pos += 1;
            }
            self.char_offsets.insert(after, unit);
            self.char_count += 1;
            let advance = |p: &mut usize| {
                if *p >= after {
                    *p += 1;
                }
            };
            for r in &mut self.field_ranges {
                advance(&mut r.start_char_idx);
                advance(&mut r.end_char_idx);
            }
            for e in &mut self.orphan_field_ends {
                advance(&mut e.char_idx);
            }
            for m in &mut self.title_marks {
                advance(&mut m.char_idx);
            }
            for m in &mut self.markpen_marks {
                advance(&mut m.char_idx);
            }
            for pos in &mut self.literal_figure_spaces {
                advance(pos);
            }
            for pos in self.nb_space_control_indices.iter_mut().flatten() {
                advance(pos);
            }
            crate::model::hyperlink_format::text_edit(self, after, after, 1);
            let byte = self
                .text
                .char_indices()
                .nth(after)
                .map_or(self.text.len(), |(p, _)| p);
            self.text.insert(byte, 'ﾞ');
        }
        self.text = output;
        for at in tabs {
            self.drop_stale_tab_widths(at, at);
        }
        self.invalidate_layout_inputs();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::paragraph::{CharShapeRef, RangeTag, TitleMark};

    #[test]
    fn letter_conversion_keeps_original_shape_and_marker_positions_when_kana_changes_length() {
        let mut p = Paragraph::new_empty();
        p.insert_text_at(0, "aガｱﾟx");
        let origin = p.char_offsets[3];
        p.char_shapes.push(CharShapeRef {
            start_pos: origin,
            char_shape_id: 3,
        });
        p.range_tags.push(RangeTag {
            start: origin,
            end: origin + 1,
            tag: 10,
        });
        p.title_marks.push(TitleMark {
            char_idx: 2,
            ..Default::default()
        });
        p.convert_letters(&[
            (0, "a".into(), "A".into()),
            (1, "ガ".into(), "ｶﾞ".into()),
            (2, "ｱ".into(), "ア".into()),
            (3, "ﾟ".into(), "゚".into()),
        ])
        .unwrap();
        assert_eq!(p.text, "Aｶﾞア゚x");
        assert_eq!(p.char_shape_id_at(4), Some(3));
        assert_eq!(p.char_shapes.last().unwrap().start_pos, origin + 1);
        assert_eq!(p.range_tags.last().unwrap().start, origin + 1);
        assert_eq!(p.title_marks[0].char_idx, 3);
        p.convert_letters(&[(1, "ｶﾞ".into(), "ガ".into())]).unwrap();
        assert_eq!(p.char_shapes.last().unwrap().start_pos, origin);
        assert_eq!(p.title_marks[0].char_idx, 2);
        let snapshot = p.text.clone();
        assert!(p
            .convert_letters(&[(0, "A".into(), "a".into()), (1, "x".into(), "y".into())])
            .is_err());
        assert_eq!(p.text, snapshot);
    }
}
