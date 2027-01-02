//! `MAPPINGTABLE` 의 번호·글머리표·탭 정의와 그것을 쓰는 문단 모양.
//!
//! 속성이 없을 때의 값은 한컴 2024(13.0)가 그 속성을 뺀 HML을 다시 저장한 값이다.
//! 명세의 기본값과 다른 것이 있다(`SnapToGrid`·`AutoSpaceEAsian*`·`UseInstWidth`는 `false`,
//! 탭 `Leader`는 `None`).

use super::*;
use crate::model::style::{Bullet, HeadType, Numbering, NumberingHead, TabItem, NUMBERING_LEVELS};

/// 자식 `PARAHEAD`·`TABITEM` 을 받을, 지금 열린 정의의 자리.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum OpenList {
    Numbering(usize),
    Bullet(usize),
    TabDef(usize),
}

impl ReadState<'_> {
    /// 1부터 세는 `Id` 를 목록의 자리로 바꾼다.
    fn one_based_id(
        &mut self,
        name: &str,
        element: &BytesStart<'_>,
    ) -> Result<Option<usize>, HmlError> {
        let id = parse_attribute::<usize>(element, b"Id")?.unwrap_or(1);
        if id == 0 || id > self.max_resource_id {
            self.warn_resource_id_out_of_range(name, id);
            return Ok(None);
        }
        Ok(Some(id - 1))
    }

    pub(super) fn start_numbering(&mut self, element: &BytesStart<'_>) -> Result<(), HmlError> {
        let numbering = Numbering {
            start_number: parse_attribute(element, b"Start")?.unwrap_or(0),
            ..Default::default()
        };
        self.open_list = self.one_based_id("NUMBERING", element)?.map(|index| {
            let max = self.max_resource_id;
            set_indexed(&mut self.source.numberings, index, numbering, max);
            OpenList::Numbering(index)
        });
        Ok(())
    }

    pub(super) fn start_bullet(&mut self, element: &BytesStart<'_>) -> Result<(), HmlError> {
        // 그림 글머리표는 명세에 그림을 가리키는 속성이 없다.
        self.warn_unless_default(element, &[("Image", "false")])?;
        let bullet = Bullet {
            bullet_char: attribute(element, b"Char")?
                .and_then(|value| value.chars().next())
                .unwrap_or_default(),
            ..Default::default()
        };
        self.open_list = self.one_based_id("BULLET", element)?.map(|index| {
            let max = self.max_resource_id;
            set_indexed(&mut self.source.bullets, index, bullet, max);
            OpenList::Bullet(index)
        });
        Ok(())
    }

    /// `PARAHEAD` — 번호의 한 수준이나 글머리표의 배치. 비트 자리는 HWP5 문단 머리 정보(표 41)다.
    pub(super) fn capture_para_head(&mut self, element: &BytesStart<'_>) -> Result<(), HmlError> {
        let align = self.named_attribute(element, "Alignment", names::head_align_code)?;
        let unit = self.named_attribute(element, "TextOffsetType", |value| match value {
            "percent" => Some(0),
            "hwpunit" => Some(1),
            _ => None,
        })?;
        let auto_indent = attribute(element, b"AutoIndent")?.as_deref() != Some("false");
        let mut head = NumberingHead {
            attr: u32::from(align.unwrap_or(0))
                | u32::from(parse_bool_attribute(element, b"UseInstWidth")?) << 2
                | u32::from(auto_indent) << 3
                | unit.unwrap_or(0) << 4,
            width_adjust: parse_attribute(element, b"WidthAdjust")?.unwrap_or(0),
            text_distance: parse_attribute(element, b"TextOffset")?.unwrap_or(50),
            // 한컴은 본문 글자 모양을 따르는 머리(0xFFFFFFFF)에 `CharShape` 를 쓰지 않는다.
            char_shape_id: parse_attribute(element, b"CharShape")?.unwrap_or(u32::MAX),
            number_format: 0,
        };
        match self.open_list {
            Some(OpenList::Numbering(index)) => {
                head.number_format = self
                    .named_attribute(element, "NumFormat", names::number_format_code)?
                    .unwrap_or(0);
                head.attr |= u32::from(head.number_format) << 5;
                let start = parse_attribute(element, b"Start")?.unwrap_or(1);
                let level = self.named_attribute(element, "Level", |value| {
                    value
                        .parse::<usize>()
                        .ok()
                        .filter(|level| (1..=NUMBERING_LEVELS).contains(level))
                })?;
                if let Some(level) = level {
                    let numbering = &mut self.source.numberings[index];
                    numbering.heads[level - 1] = head;
                    numbering.level_start_numbers[level - 1] = start;
                    self.open_head_level = Some(level - 1);
                }
            }
            Some(OpenList::Bullet(index)) => {
                let bullet = &mut self.source.bullets[index];
                bullet.attr = head.attr;
                bullet.width_adjust = head.width_adjust;
                bullet.text_distance = head.text_distance;
                bullet.char_shape_id = head.char_shape_id;
            }
            _ => {}
        }
        Ok(())
    }

    /// `PARAHEAD` 의 글은 번호 모양(`^1.`)이다.
    pub(super) fn append_para_head_text(&mut self, text: &str) {
        if let (Some(OpenList::Numbering(index)), Some(level)) =
            (self.open_list, self.open_head_level)
        {
            self.source.numberings[index].level_formats[level].push_str(text);
        }
    }

    pub(super) fn start_tab_def(&mut self, element: &BytesStart<'_>) -> Result<(), HmlError> {
        let id = parse_attribute::<usize>(element, b"Id")?.unwrap_or(0);
        let tab_def = TabDef {
            auto_tab_left: parse_bool_attribute(element, b"AutoTabLeft")?,
            auto_tab_right: parse_bool_attribute(element, b"AutoTabRight")?,
            ..Default::default()
        };
        self.open_list = Some(OpenList::TabDef(id));
        if !set_indexed(&mut self.source.tab_defs, id, tab_def, self.max_resource_id) {
            self.warn_resource_id_out_of_range("TABDEF", id);
            self.open_list = None;
        }
        Ok(())
    }

    pub(super) fn capture_tab_item(&mut self, element: &BytesStart<'_>) -> Result<(), HmlError> {
        let item = TabItem {
            position: parse_attribute(element, b"Pos")?.unwrap_or(0),
            tab_type: self
                .named_attribute(element, "Type", names::tab_type_code)?
                .unwrap_or(0),
            fill_type: self
                .named_attribute(element, "Leader", names::tab_leader_code)?
                .unwrap_or(0),
        };
        if let Some(OpenList::TabDef(index)) = self.open_list {
            self.source.tab_defs[index].tabs.push(item);
        }
        Ok(())
    }

    pub(super) fn capture_para_shape(&mut self, element: &BytesStart<'_>) -> Result<(), HmlError> {
        let id = parse_attribute::<usize>(element, b"Id")?.unwrap_or(0);
        let mut attr1 = para_shape_break_attr1(element)?;
        let mut attr2 = parse_line_wrap(attribute(element, b"LineWrap")?.as_deref());
        attr1 |= parse_attribute::<u32>(element, b"Condense")?
            .unwrap_or(0)
            .min(75)
            << 9;
        let vertical = self.named_attribute(element, "VerAlign", names::para_vertical_code)?;
        attr1 |= u32::from(vertical.unwrap_or(0)) << 20;
        let flag = |key: &[u8], bit: u32| -> Result<u32, HmlError> {
            Ok(u32::from(parse_bool_attribute(element, key)?) << bit)
        };
        attr1 |= flag(b"SnapToGrid", 8)? | flag(b"FontLineHeight", 22)?;
        attr2 |= flag(b"AutoSpaceEAsianEng", 4)? | flag(b"AutoSpaceEAsianNum", 5)?;
        let head_type = self.named_attribute(element, "HeadingType", |value| {
            Some(match value {
                "None" => HeadType::None,
                "Outline" => HeadType::Outline,
                "Number" => HeadType::Number,
                "Bullet" => HeadType::Bullet,
                _ => return None,
            })
        })?;
        let shape = ParaShape {
            alignment: parse_alignment(attribute(element, b"Align")?.as_deref()),
            tab_def_id: parse_attribute(element, b"TabDef")?.unwrap_or(0),
            head_type: head_type.unwrap_or_default(),
            numbering_id: parse_attribute(element, b"Heading")?.unwrap_or(0),
            para_level: parse_attribute(element, b"Level")?.unwrap_or(0),
            attr1,
            attr2,
            ..crate::parser::hml::default_para_shape()
        };
        if !set_indexed(
            &mut self.source.para_shapes,
            id,
            shape,
            self.max_resource_id,
        ) {
            self.warn_resource_id_out_of_range("PARASHAPE", id);
            // 건너뛴 PARASHAPE 의 PARAMARGIN/PARABORDER 자식도 버린다.
            self.current_para_shape = None;
            return Ok(());
        }
        self.source.para_margin_elements.insert(id, false);
        self.current_para_shape = Some(id);
        Ok(())
    }

    pub(super) fn capture_para_border(&mut self, element: &BytesStart<'_>) -> Result<(), HmlError> {
        let Some(shape) = self
            .current_para_shape
            .and_then(|index| self.source.para_shapes.get_mut(index))
        else {
            return Ok(());
        };
        shape.border_fill_id = parse_attribute(element, b"BorderFill")?.unwrap_or(0);
        for (spacing, key) in shape.border_spacing.iter_mut().zip([
            &b"OffsetLeft"[..],
            b"OffsetRight",
            b"OffsetTop",
            b"OffsetBottom",
        ]) {
            *spacing = parse_attribute(element, key)?.unwrap_or(0);
        }
        shape.attr1 |= u32::from(parse_bool_attribute(element, b"Connect")?) << 28
            | u32::from(parse_bool_attribute(element, b"IgnoreMargin")?) << 29;
        Ok(())
    }
}
