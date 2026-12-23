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
        // 한 글자의 저장 폭 가운데에 걸린 검토 기록은 옮길 자리가 없다. 바꾸기 전에 거른다.
        let splits_character = |pos: u32| {
            chars
                .iter()
                .zip(&self.char_offsets[start..end])
                .any(|(&c, &at)| at < pos && pos < at.saturating_add(Self::char_stream_len(c)))
        };
        if let Some(history) = &self.tracking {
            if history
                .items
                .iter()
                .any(|entry| splits_character(entry.pos))
            {
                return Err(invalid());
            }
        }
        // 가린 글의 암호화된 원문도 남기지 않는다. 걷은 슬롯만큼 뒤 검토 기록도 당겨지므로 그 자리를 세기 전에 걷는다.
        self.unwrap_private_info_within(start, end, None);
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
                let shift = offset.checked_sub(1).map_or(0, |i| after[i].1);
                mapped.push(u32::try_from(i64::from(entry.pos) + shift).map_err(|_| invalid())?);
            }
        }
        let mut history = self.tracking.take();
        // 글자마다 제자리에서 가리므로 그 글자의 자리는 그대로다.
        let marks = self.marks.clone();
        if chars.contains(&'\t') {
            // 탭은 저장 폭이 8유닛이고 폭 기록도 따로 있어 제자리에서 바꾸지 않는다.
            self.replace_text_inheriting_char_shapes(
                start,
                chars.len(),
                &mask.to_string().repeat(chars.len()),
            );
        } else {
            let changes: Vec<_> = (start..end).map(|at| (at, mask)).collect();
            self.replace_characters_in_place(&changes);
        }
        self.marks = marks;
        if let Some(tracking) = &mut history {
            for (entry, pos) in tracking.items.iter_mut().zip(mapped) {
                entry.pos = pos;
            }
        }
        self.tracking = history;
        Ok(())
    }

    /// `(글자 번호, 새 글자)`마다 글자를 제자리에서 바꾼다. 번호는 오름차순이고 탭은 받지 않는다. 글자 수가
    /// 그대로여서 필드·책갈피·글자 모양·형광펜과 검토 표지는 저마다 같은 글자에 남는다. 지우고 넣으면 그
    /// 글자에서 끝나거나 시작하는 필드가 줄어든다.
    pub(crate) fn replace_characters_in_place(&mut self, changes: &[(usize, char)]) {
        let mut chars: Vec<char> = self.text.chars().collect();
        let changes = &changes[..changes.partition_point(|&(at, _)| at < chars.len())];
        if changes.is_empty() {
            return;
        }
        let mut tabs = Vec::new();
        let (mut cursor, mut tab_count) = (0, 0);
        for &(at, new) in changes {
            let (before, after) = (chars[at].len_utf16(), new.len_utf16());
            if before != after {
                self.resize_character(at, before > after);
            }
            tab_count += Self::tab_count(&chars[cursor..at]);
            cursor = at;
            if tabs.last() != Some(&tab_count) {
                tabs.push(tab_count);
            }
            chars[at] = new;
        }
        self.text = chars.into_iter().collect();
        // 옛 글자의 저장 표기는 새 글자의 것이 아니다.
        let kept = |index: &usize| changes.binary_search_by_key(index, |&(at, _)| at).is_err();
        self.literal_figure_spaces.retain(kept);
        self.literal_figure_spaces.extend(
            changes
                .iter()
                .filter(|&&(_, new)| new == '\u{2007}')
                .map(|&(at, _)| at),
        );
        self.literal_figure_spaces.sort_unstable();
        self.unpaired_surrogates.retain(|(index, _)| kept(index));
        let mut nb_spaces = self.materialized_nb_space_controls();
        nb_spaces.retain(kept);
        self.nb_space_control_indices = Some(nb_spaces);
        self.refresh_nb_space_control_mask();
        for at in tabs {
            self.drop_stale_tab_widths(at, at);
        }
        self.invalidate_layout_inputs();
    }

    /// 글자 `at`의 UTF-16 폭을 하나 줄이거나 늘리고 뒤 저장 좌표를 맞춘다. 글자 번호는 그대로다.
    fn resize_character(&mut self, at: usize, shorter: bool) {
        let unit = self.char_offsets[at] + 1;
        if shorter {
            self.remove_stream_units(unit, 1, false);
            self.char_count -= 1;
            return;
        }
        // 그 글자 바로 뒤, 뒤따르는 책갈피·필드 슬롯 앞에 한 칸 늘린다.
        // 캐럿 입력은 같은 자리의 표식을 안팎으로 고를 수 있어 여기서는 원문 스트림 축을 쓴다.
        self.shift_format_positions(unit, 1);
        if let Some(tracking) = &mut self.tracking {
            tracking.expand_character(self.char_offsets[at]);
        }
        for pos in &mut self.char_offsets[at + 1..] {
            *pos += 1;
        }
        self.char_count += 1;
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
            let before = old.encode_utf16().count();
            let after = new.encode_utf16().count();
            let end = at.checked_add(from).ok_or_else(invalid)?;
            if *at < cursor
                || end > chars.len()
                || !(1..=2).contains(&from)
                || !(1..=2).contains(&to)
                || before > 2
                || after > 2
                || (from != to && (from != before || to != after))
                || old.chars().ne(chars[*at..end].iter().copied())
                || old
                    .chars()
                    .chain(new.chars())
                    .any(|c| c.is_control() || c == '\u{fffc}')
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
            if before != after {
                sizes.push((*at, before > after, from != to));
            }
            cursor = end;
        }
        output.extend(&chars[cursor..]);
        for (at, shorter, change_count) in sizes.into_iter().rev() {
            let after = at + 1;
            let unit = self.char_offsets[at] + 1;
            // 확장 한자는 한 글자에 UTF-16 두 자리다. 글자와 필드의 번호는 바꾸지 않는다.
            if !change_count {
                self.resize_character(at, shorter);
                continue;
            }
            if shorter {
                // 탁점을 합칠 때 본체 글자와 그 서식은 그대로 두고 둘째 글자만 줄인다.
                self.delete_text_at(after, 1);
                continue;
            }
            self.resize_character(at, false);
            self.char_offsets.insert(after, unit);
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
            // 원래 글자의 표지는 둘째 글자가 이어, 그 글자 뒤의 자리가 두 글자 뒤로 간다.
            self.marks.insert(at, 1);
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
    fn replacing_characters_keeps_shapes_and_width_records_of_the_others() {
        let mut p = Paragraph::new_empty();
        p.insert_text_at(0, "가𠮷\t나\u{2007}다\u{2007}\u{a0}라\u{a0}");
        p.literal_figure_spaces = vec![4, 6];
        p.nb_space_control_indices = Some(vec![7, 9]);
        let origin = p.char_offsets[3];
        p.char_shapes = [(0, 1), (origin, 2)]
            .map(|(start_pos, char_shape_id)| CharShapeRef {
                start_pos,
                char_shape_id,
            })
            .to_vec();
        let count = p.char_count;
        p.replace_characters_in_place(&[(1, '*'), (3, '\u{2007}'), (4, '*'), (7, '𠮷'), (99, 'x')]);
        assert_eq!(p.text, "가*\t\u{2007}*다\u{2007}𠮷라\u{a0}");
        assert_eq!(p.char_count, count);
        assert_eq!(p.char_offsets[3], origin - 1);
        assert_eq!(p.char_shape_id_at(2), Some(1));
        assert_eq!(p.char_shape_id_at(3), Some(2));
        assert_eq!(p.literal_figure_spaces, [3, 6]);
        assert_eq!(p.nb_space_control_indices, Some(vec![9]));
        for pair in p.char_offsets.windows(2).zip(p.text.chars()) {
            let ([from, to], c) = (pair.0, pair.1) else {
                unreachable!()
            };
            assert_eq!(to - from, Paragraph::char_stream_len(c));
        }
    }

    #[test]
    fn supplementary_hanja_moves_stream_offsets_without_moving_characters() {
        let mut p = Paragraph::new_empty();
        p.insert_text_at(0, "길한글");
        let origin = p.char_offsets[1];
        let count = p.char_count;
        p.char_shapes.push(CharShapeRef {
            start_pos: origin,
            char_shape_id: 2,
        });
        p.range_tags.push(RangeTag {
            start: origin,
            end: origin + 1,
            tag: 10,
        });
        p.title_marks.push(TitleMark {
            char_idx: 1,
            ..Default::default()
        });
        p.convert_letters(&[(0, "길".into(), "𠮷".into())]).unwrap();
        assert_eq!(p.text, "𠮷한글");
        assert_eq!(p.char_count, count + 1);
        assert_eq!(p.char_offsets[1], origin + 1);
        assert_eq!(p.char_shape_id_at(1), Some(2));
        assert_eq!(p.range_tags[0].start, origin + 1);
        assert_eq!(p.title_marks[0].char_idx, 1);
        p.convert_letters(&[(0, "𠮷".into(), "길".into())]).unwrap();
        assert_eq!(p.text, "길한글");
        assert_eq!(p.char_count, count);
        assert_eq!(p.char_offsets[1], origin);
        assert_eq!(p.char_shapes.last().unwrap().start_pos, origin);
        assert_eq!(p.range_tags[0].start, origin);
        assert_eq!(p.title_marks[0].char_idx, 1);
    }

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
