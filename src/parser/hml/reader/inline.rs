//! `TEXT`·`CHAR` 안의 글자 모양 밖 요소: 제어 글자와 표지, 각주·미주·숨은 설명, 캡션,
//! 문단을 품지 않는 컨트롤.

use super::*;
use crate::model::control::{
    Bookmark, CharOverlap, IndexMark, NewNumber, PageHide, PageNumCtrl, PageNumberPos,
    PageStartsOn, Ruby,
};
use crate::model::footnote::{FootnoteNumbering, FootnotePlacement};

/// 읽은 그대로 [`Control`] 하나가 되는 `TEXT` 의 자식(명세 5.15, 5.18~5.24).
pub(super) fn is_leaf_control(name: &str) -> bool {
    matches!(
        name,
        "BOOKMARK"
            | "NEWNUM"
            | "PAGENUM"
            | "PAGENUMCTRL"
            | "PAGEHIDING"
            | "INDEXMARK"
            | "DUTMAL"
            | "COMPOSE"
    )
}

impl ReadState<'_> {
    /// `CHAR` 의 자식 — 글자로 적을 수 없는 제어 글자와 글자 사이 표지(명세 표 70~78).
    /// 이 목록에 없는 자식은 [`Self::warn_if_unsupported`] 가 경고를 남긴다.
    pub(super) fn capture_char_child(
        &mut self,
        name: &str,
        element: &BytesStart<'_>,
    ) -> Result<(), HmlError> {
        let ignore = name == "TITLEMARK" && parse_bool_attribute(element, b"Ignore")?;
        let color: u32 = match name {
            "MARKPENBEGIN" => parse_attribute(element, b"Color")?.unwrap_or(0),
            _ => 0,
        };
        let paragraph = self.current_paragraph()?;
        let char_idx = paragraph.char_offsets.len();
        match name {
            "TAB" => paragraph.push_character('\t'),
            "LINEBREAK" => paragraph.push_character('\n'),
            // 요소 이름은 명세와 한컴 모두 `HYPEN` 이다.
            "HYPEN" => {
                paragraph.control_mask |= 1 << 0x18;
                paragraph.push_character('\u{00AD}');
            }
            "NBSPACE" => {
                paragraph.control_mask |= 1 << 0x1E;
                paragraph.nb_space_control_indices.push(char_idx);
                paragraph.push_character('\u{00A0}');
            }
            "FWSPACE" => {
                paragraph.control_mask |= 1 << 0x1F;
                paragraph.push_character('\u{2007}');
            }
            "TITLEMARK" => {
                paragraph.title_marks.push(TitleMark {
                    char_idx,
                    ignore,
                    pos: paragraph.raw_pos,
                });
                paragraph.raw_pos += crate::model::control::CTRL_CHAR_CODE_UNITS;
            }
            "MARKPENBEGIN" | "MARKPENEND" => paragraph.markpen_marks.push(MarkpenMark {
                char_idx,
                // HWPML 색은 0x00BBGGRR 이고 표지는 HWPX 와 같은 `#RRGGBB` 를 쓴다.
                color: (name == "MARKPENBEGIN").then(|| {
                    format!(
                        "#{:02X}{:02X}{:02X}",
                        color & 0xFF,
                        (color >> 8) & 0xFF,
                        (color >> 16) & 0xFF
                    )
                }),
                utf16_pos: Some(paragraph.raw_pos),
            }),
            _ => {}
        }
        Ok(())
    }

    pub(super) fn start_note(&mut self, name: &str) -> Result<(), HmlError> {
        self.reserve_control_slot()?;
        self.notes.push(HmlNote {
            kind: match name {
                "FOOTNOTE" => HmlNoteKind::Footnote,
                "ENDNOTE" => HmlNoteKind::Endnote,
                _ => HmlNoteKind::HiddenComment,
            },
            paragraphs: Vec::new(),
        });
        Ok(())
    }

    pub(super) fn finish_note(&mut self) -> Result<(), HmlError> {
        let note = self
            .notes
            .pop()
            .ok_or_else(|| HmlError::InvalidXml("unexpected note end".to_string()))?;
        self.current_paragraph()?
            .controls
            .push(HmlControl::Note(note));
        Ok(())
    }

    pub(super) fn start_caption(&mut self, element: &BytesStart<'_>) -> Result<(), HmlError> {
        let direction = self.named_attribute(element, "Side", |value| {
            Some(match value {
                "Left" => CaptionDirection::Left,
                "Right" => CaptionDirection::Right,
                "Top" => CaptionDirection::Top,
                "Bottom" => CaptionDirection::Bottom,
                _ => return None,
            })
        })?;
        self.captions.push(HmlCaption {
            caption: Caption {
                direction: direction.unwrap_or(CaptionDirection::Left),
                width: parse_attribute(element, b"Width")?.unwrap_or(0),
                spacing: parse_attribute(element, b"Gap")?.unwrap_or(850),
                max_width: parse_attribute(element, b"LastWidth")?.unwrap_or(0),
                include_margin: parse_bool_attribute(element, b"FullSize")?,
                ..Default::default()
            },
            paragraphs: Vec::new(),
        });
        Ok(())
    }

    /// 모델링하지 않는 개체의 캡션은 그 개체와 함께 버린다(개체의 경고가 이미 있다).
    pub(super) fn finish_caption(&mut self) {
        let caption = self.captions.pop();
        match self.nearest_object() {
            Some(NearestObject::Table) => {
                if let Some(table) = self.tables.last_mut() {
                    table.caption = caption;
                }
            }
            Some(NearestObject::Rectangle) => {
                if let Some(rectangle) = self.rectangles.last_mut() {
                    rectangle.caption = caption;
                }
            }
            Some(NearestObject::Picture) => {
                if let Some((_, slot)) = self.pictures.last_mut() {
                    *slot = caption;
                }
            }
            None => {}
        }
    }

    /// `FOOTNOTESHAPE`·`ENDNOTESHAPE` 의 자식(명세 표 88~92). 필드 배치는 HWPX
    /// `footNotePr`·`endNotePr` 파서와 같다.
    pub(super) fn capture_note_shape(
        &mut self,
        name: &str,
        element: &BytesStart<'_>,
    ) -> Result<(), HmlError> {
        let endnote = self.parent_is("ENDNOTESHAPE");
        let Some(section) = self.source.sections.last() else {
            return Ok(());
        };
        let mut shape = if endnote {
            section.section_def.endnote_shape.clone()
        } else {
            section.section_def.footnote_shape.clone()
        };
        match name {
            "AUTONUMFORMAT" => {
                let format = self.named_attribute(element, "Type", names::number_format_code)?;
                shape.number_format =
                    FootnoteShape::number_format_from_attr_code(format.unwrap_or(0).into());
                let decoration = |key: &[u8]| -> Result<char, HmlError> {
                    Ok(attribute(element, key)?
                        .and_then(|value| value.chars().next())
                        .unwrap_or('\0'))
                };
                shape.user_char = decoration(b"UserChar")?;
                shape.prefix_char = decoration(b"PrefixChar")?;
                shape.suffix_char = decoration(b"SuffixChar")?;
                shape.number_code_superscript = parse_bool_attribute(element, b"Superscript")?;
                shape.deco_chars_from_source = true;
            }
            "NOTELINE" => {
                shape.separator_length = self
                    .named_attribute(element, "Length", |value| match value {
                        "5cm" => Some(-1),
                        "2cm" => Some(-2),
                        "Column/3" => Some(-3),
                        "Column" => Some(-4),
                        _ => value.parse().ok(),
                    })?
                    .unwrap_or(0);
                shape.separator_line_type = self
                    .named_attribute(element, "Type", names::line_type_code)?
                    .unwrap_or(BorderLineType::Solid as u8);
                shape.separator_line_width = parse_border_width(element)?;
                shape.separator_color = parse_attribute(element, b"Color")?.unwrap_or(0);
            }
            "NOTESPACING" => {
                shape.separator_margin_top = parse_attribute(element, b"AboveLine")?.unwrap_or(567);
                shape.note_spacing = parse_attribute(element, b"BelowLine")?.unwrap_or(567);
                shape.raw_unknown = parse_attribute(element, b"BetweenNotes")?.unwrap_or(850);
            }
            "NOTENUMBERING" => {
                shape.numbering = self
                    .named_attribute(element, "Type", |value| {
                        Some(match value {
                            "Continuous" => FootnoteNumbering::Continue,
                            "OnSection" => FootnoteNumbering::RestartSection,
                            "OnPage" => FootnoteNumbering::RestartPage,
                            _ => return None,
                        })
                    })?
                    .unwrap_or_default();
                shape.start_number = parse_attribute(element, b"NewNumber")?.unwrap_or(1);
            }
            "NOTEPLACEMENT" => {
                shape.placement = self
                    .named_attribute(element, "Place", |value| {
                        Some(match value {
                            "EachColumn" | "EndOfDocument" => FootnotePlacement::EachColumn,
                            "MergedColumn" | "EndOfSection" => FootnotePlacement::BelowText,
                            "RightMostColumn" => FootnotePlacement::RightColumn,
                            _ => return None,
                        })
                    })?
                    .unwrap_or_default();
                shape.print_inline_after_text = parse_bool_attribute(element, b"BeneathText")?;
            }
            _ => {}
        }
        shape.attr = shape.encode_attr();
        if let Some(section) = self.source.sections.last_mut() {
            if endnote {
                section.section_def.endnote_shape = shape;
            } else {
                section.section_def.footnote_shape = shape;
            }
        }
        Ok(())
    }

    pub(super) fn start_leaf_control(
        &mut self,
        name: &str,
        element: &BytesStart<'_>,
    ) -> Result<(), HmlError> {
        let control = match name {
            "BOOKMARK" => Control::Bookmark(Bookmark {
                name: attribute(element, b"Name")?.unwrap_or_default(),
            }),
            "NEWNUM" => Control::NewNumber(NewNumber {
                number_type: parse_auto_number_type(attribute(element, b"NumberType")?.as_deref()),
                number: parse_attribute(element, b"Number")?.unwrap_or(1),
            }),
            "PAGENUM" => Control::PageNumberPos(PageNumberPos {
                format: self
                    .named_attribute(element, "FormatType", names::number_format_code)?
                    .unwrap_or(0),
                position: self
                    .named_attribute(element, "Pos", names::page_number_position_code)?
                    .unwrap_or(1),
                // 한컴은 빈 장식 문자를 적지 않으므로 없는 속성은 줄표 없음이다(HWPX `sideChar` 와 같다).
                dash_char: attribute(element, b"SideChar")?
                    .and_then(|value| value.chars().next())
                    .filter(|value| !value.is_whitespace())
                    .unwrap_or('\0'),
                ..Default::default()
            }),
            "PAGENUMCTRL" => Control::PageNumCtrl(PageNumCtrl {
                page_starts_on: self
                    .named_attribute(element, "PageStartsOn", |value| match value {
                        "Both" => Some(PageStartsOn::Both),
                        "Even" => Some(PageStartsOn::Even),
                        "Odd" => Some(PageStartsOn::Odd),
                        _ => None,
                    })?
                    .unwrap_or_default(),
            }),
            "PAGEHIDING" => Control::PageHide(PageHide {
                hide_header: parse_bool_attribute(element, b"HideHeader")?,
                hide_footer: parse_bool_attribute(element, b"HideFooter")?,
                hide_master_page: parse_bool_attribute(element, b"HideMasterPage")?,
                hide_border: parse_bool_attribute(element, b"HideBorder")?,
                hide_fill: parse_bool_attribute(element, b"HideFill")?,
                hide_page_num: parse_bool_attribute(element, b"HidePageNum")?,
            }),
            "INDEXMARK" => Control::IndexMark(IndexMark::default()),
            "DUTMAL" => Control::Ruby(Ruby {
                pos_type: self
                    .named_attribute(element, "PosType", |value| match value {
                        "Top" => Some(0),
                        "Bottom" => Some(1),
                        _ => None,
                    })?
                    .unwrap_or(0),
                align: self
                    .named_attribute(element, "Align", names::ruby_align_code)?
                    .unwrap_or(3),
                sz_ratio: parse_attribute(element, b"SizeRatio")?.unwrap_or(0),
                option: parse_attribute(element, b"Option")?.unwrap_or(0),
                style_id_ref: parse_attribute(element, b"StyleNo")?.unwrap_or(0),
                ..Default::default()
            }),
            _ => Control::CharOverlap(CharOverlap {
                border_type: parse_attribute(element, b"CircleType")?.unwrap_or(0),
                inner_char_size: parse_attribute(element, b"CharSize")?.unwrap_or(0),
                expansion: parse_attribute(element, b"ComposeType")?.unwrap_or(0),
                ..Default::default()
            }),
        };
        self.reserve_control_slot()?;
        self.current_paragraph()?
            .controls
            .push(HmlControl::Leaf(control));
        Ok(())
    }

    /// `COMPOSE/COMPCHARSHAPE`. 한컴은 안 쓰는 칸을 -1로 채우고, HWPX·HWP5는 같은 칸이 0xFFFFFFFF 다.
    pub(super) fn capture_compose_shape(
        &mut self,
        element: &BytesStart<'_>,
    ) -> Result<(), HmlError> {
        let id = parse_attribute::<i64>(element, b"ShapeID")?.unwrap_or(-1);
        if let Some(HmlControl::Leaf(Control::CharOverlap(overlap))) =
            self.current_paragraph()?.controls.last_mut()
        {
            overlap
                .char_shape_ids
                .push(u32::try_from(id).unwrap_or(u32::MAX));
        }
        Ok(())
    }

    /// 덧말·찾아보기 표식·글자 겹침이 요소 값으로 나르는 글.
    pub(super) fn append_leaf_text(&mut self, text: &str) -> Result<(), HmlError> {
        let Some(name @ ("KEYFIRST" | "KEYSECOND" | "MAINTEXT" | "SUBTEXT" | "COMPOSE")) =
            self.stack.last().map(String::as_str)
        else {
            return Ok(());
        };
        let name = name.to_string();
        let Some(HmlControl::Leaf(control)) = self.current_paragraph()?.controls.last_mut() else {
            return Ok(());
        };
        match (control, name.as_str()) {
            (Control::IndexMark(mark), "KEYFIRST") => mark.first_key.push_str(text),
            (Control::IndexMark(mark), "KEYSECOND") => mark.second_key.push_str(text),
            (Control::Ruby(ruby), "MAINTEXT") => ruby.main_text.push_str(text),
            (Control::Ruby(ruby), "SUBTEXT") => ruby.ruby_text.push_str(text),
            (Control::CharOverlap(overlap), "COMPOSE") => overlap.chars.extend(text.chars()),
            _ => {}
        }
        Ok(())
    }
}
