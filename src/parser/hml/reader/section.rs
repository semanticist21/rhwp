//! `SECDEF` 의 속성과 자식(시작 번호, 감추기, 용지, 쪽 테두리), 문서의 시작 번호.
//!
//! 속성이 없을 때의 값은 한컴 2024(13.0)가 그 속성을 뺀 HML을 다시 저장한 값이다.

use super::*;
use crate::model::document::SectionDef;
use crate::model::page::{BindingMethod, PageBorderBasis, PageBorderFill, PageBorderUiBasis};
use crate::parser::hwpx::section::{page_border_fill_attr, push_page_border_fill};

/// 구역 속성(HWP5 표 130)의 비트와 `HIDE` 속성 이름. 쓰기도 같은 표를 쓴다.
pub(crate) const HIDE_FLAGS: [(&str, u32); 7] = [
    ("Header", 1),
    ("Footer", 1 << 1),
    ("MasterPage", 1 << 2),
    ("Border", 1 << 3),
    ("Fill", 1 << 4),
    ("PageNumPos", 1 << 5),
    ("EmptyLine", 1 << 19),
];

/// 첫 쪽에만 테두리·배경을 보이는 구역 속성 비트와 `SECDEF` 속성 이름.
pub(crate) const FIRST_PAGE_FLAGS: [(&str, u32); 2] =
    [("FirstBorder", 1 << 8), ("FirstFill", 1 << 9)];

/// `SECDEF` 가 아무것도 적지 않은 구역.
pub(super) fn default_section_def() -> SectionDef {
    SectionDef {
        page_def: PageDef::a4_default(),
        default_tab_spacing: 8000,
        column_spacing: 1134,
        ..Default::default()
    }
}

impl ReadState<'_> {
    fn section_def(&mut self) -> Result<&mut SectionDef, HmlError> {
        self.source
            .sections
            .last_mut()
            .map(|section| &mut section.section_def)
            .ok_or_else(|| HmlError::InvalidXml("SECDEF outside SECTION".to_string()))
    }

    /// 플래그 비트와 같은 뜻의 필드를 함께 맞춘다(HWPX·HWP5 파서와 같은 계약).
    fn set_section_flags(&mut self, bits: u32) -> Result<(), HmlError> {
        let section = self.section_def()?;
        section.flags |= bits;
        let on = |bit: u32| section.flags & bit != 0;
        section.hide_header = on(1);
        section.hide_footer = on(1 << 1);
        section.hide_master_page = on(1 << 2);
        section.hide_border = on(1 << 3);
        section.hide_fill = on(1 << 4);
        section.first_page_border = on(1 << 8);
        section.first_page_fill = on(1 << 9);
        section.hide_empty_line = on(1 << 19);
        Ok(())
    }

    pub(super) fn capture_section_def(&mut self, element: &BytesStart<'_>) -> Result<(), HmlError> {
        let direction =
            self.named_attribute(element, "TextDirection", names::text_direction_code)?;
        let section = self.section_def()?;
        section.text_direction = direction.unwrap_or(0);
        section.vertical_header = parse_bool_attribute(element, b"TextVerticalWidthHead")?;
        section.sync_body_direction();
        section.line_grid = parse_attribute(element, b"LineGrid")?.unwrap_or(0);
        section.char_grid = parse_attribute(element, b"CharGrid")?.unwrap_or(0);
        section.outline_numbering_id = parse_attribute(element, b"OutlineShape")?.unwrap_or(0);
        if let Some(spacing) = parse_attribute(element, b"SpaceColumns")? {
            section.column_spacing = spacing;
        }
        if let Some(spacing) = parse_attribute(element, b"TabStop")? {
            section.default_tab_spacing = spacing;
        }
        self.capture_flags(element, &FIRST_PAGE_FLAGS)
    }

    pub(super) fn capture_hide(&mut self, element: &BytesStart<'_>) -> Result<(), HmlError> {
        self.capture_flags(element, &HIDE_FLAGS)
    }

    fn capture_flags(
        &mut self,
        element: &BytesStart<'_>,
        flags: &[(&str, u32)],
    ) -> Result<(), HmlError> {
        let mut bits = 0;
        for (key, bit) in flags {
            if parse_bool_attribute(element, key.as_bytes())? {
                bits |= bit;
            }
        }
        self.set_section_flags(bits)
    }

    /// 한컴 2024는 `STARTNUMBER` 나 그 속성이 없으면 그림·표·수식 번호를 97·114·116 같은 뜻 없는
    /// 값에서 시작한다. 여기서는 없는 값을 이어서(0)로 읽고 저장할 때 모두 적는다.
    pub(super) fn capture_start_number(
        &mut self,
        element: &BytesStart<'_>,
    ) -> Result<(), HmlError> {
        let kind = self.named_attribute(element, "PageStartsOn", names::page_starts_on_code)?;
        let section = self.section_def()?;
        section.page_num_type = kind.unwrap_or(0);
        section.page_num = parse_attribute(element, b"Page")?.unwrap_or(0);
        section.picture_num = parse_attribute(element, b"Figure")?.unwrap_or(0);
        section.table_num = parse_attribute(element, b"Table")?.unwrap_or(0);
        section.equation_num = parse_attribute(element, b"Equation")?.unwrap_or(0);
        Ok(())
    }

    /// `DOCSETTING/BEGINNUMBER`. 명세의 기본값은 모두 1이다.
    pub(super) fn capture_begin_number(
        &mut self,
        element: &BytesStart<'_>,
    ) -> Result<(), HmlError> {
        let number = |key: &[u8]| -> Result<u16, HmlError> {
            Ok(parse_attribute(element, key)?.unwrap_or(1))
        };
        let properties = &mut self.source.doc_properties;
        properties.page_start_num = number(b"Page")?;
        properties.footnote_start_num = number(b"Footnote")?;
        properties.endnote_start_num = number(b"Endnote")?;
        properties.picture_start_num = number(b"Picture")?;
        properties.table_start_num = number(b"Table")?;
        properties.equation_start_num = number(b"Equation")?;
        Ok(())
    }

    pub(super) fn capture_page_def(&mut self, element: &BytesStart<'_>) -> Result<(), HmlError> {
        let binding = self.named_attribute(element, "GutterType", names::gutter_type_code)?;
        let binding = u32::from(binding.unwrap_or(0));
        let page = &mut self.section_def()?.page_def;
        page.width = parse_attribute(element, b"Width")?.unwrap_or(page.width);
        page.height = parse_attribute(element, b"Height")?.unwrap_or(page.height);
        page.landscape = parse_attribute::<u8>(element, b"Landscape")?.unwrap_or(0) != 0;
        page.attr = (page.attr & !(0x03 << 1)) | binding << 1;
        page.binding = match binding {
            1 => BindingMethod::DuplexSided,
            2 => BindingMethod::TopFlip,
            _ => BindingMethod::SingleSided,
        };
        Ok(())
    }

    pub(super) fn capture_page_margin(&mut self, element: &BytesStart<'_>) -> Result<(), HmlError> {
        let page = &mut self.section_def()?.page_def;
        page.margin_left = parse_attribute(element, b"Left")?.unwrap_or(page.margin_left);
        page.margin_right = parse_attribute(element, b"Right")?.unwrap_or(page.margin_right);
        page.margin_top = parse_attribute(element, b"Top")?.unwrap_or(page.margin_top);
        page.margin_bottom = parse_attribute(element, b"Bottom")?.unwrap_or(page.margin_bottom);
        page.margin_header = parse_attribute(element, b"Header")?.unwrap_or(page.margin_header);
        page.margin_footer = parse_attribute(element, b"Footer")?.unwrap_or(page.margin_footer);
        page.margin_gutter = parse_attribute(element, b"Gutter")?.unwrap_or(page.margin_gutter);
        Ok(())
    }

    /// 쪽 테두리/배경. 한컴은 테두리 번호를 `BorferFill` 로 쓰고, 명세 철자 `BorderFill` 은 읽지 않는다.
    pub(super) fn start_page_border_fill(
        &mut self,
        element: &BytesStart<'_>,
    ) -> Result<(), HmlError> {
        self.named_attribute(element, "BorderFill", |_| None::<()>)?;
        let text_border = attribute(element, b"TextBorder")?.as_deref() != Some("false");
        let apply_type = self
            .named_attribute(element, "Type", |value| {
                matches!(value, "Both" | "Even" | "Odd").then(|| value.to_string())
            })?
            .unwrap_or_else(|| "Both".to_string());
        let fill_area = self
            .named_attribute(element, "FillArea", |value| {
                matches!(value, "Paper" | "Page" | "Border").then(|| value.to_string())
            })?
            .unwrap_or_default();
        let (basis, ui_basis) = if text_border {
            (PageBorderBasis::BodyBased, PageBorderUiBasis::Page)
        } else {
            (PageBorderBasis::PaperBased, PageBorderUiBasis::Paper)
        };
        let border = PageBorderFill {
            attr: page_border_fill_attr(
                if text_border { "PAPER" } else { "CONTENT" },
                &fill_area,
                &apply_type,
                parse_bool_attribute(element, b"HeaderInside")?,
                parse_bool_attribute(element, b"FooterInside")?,
            ),
            spacing_left: 1417,
            spacing_right: 1417,
            spacing_top: 1417,
            spacing_bottom: 1417,
            border_fill_id: parse_attribute(element, b"BorferFill")?.unwrap_or(1),
            basis,
            ui_basis,
        };
        self.page_border_fill = Some((border, apply_type));
        Ok(())
    }

    pub(super) fn capture_page_offset(&mut self, element: &BytesStart<'_>) -> Result<(), HmlError> {
        if let Some((border, _)) = self.page_border_fill.as_mut() {
            border.spacing_left = parse_attribute(element, b"Left")?.unwrap_or(1417);
            border.spacing_right = parse_attribute(element, b"Right")?.unwrap_or(1417);
            border.spacing_top = parse_attribute(element, b"Top")?.unwrap_or(1417);
            border.spacing_bottom = parse_attribute(element, b"Bottom")?.unwrap_or(1417);
        }
        Ok(())
    }

    pub(super) fn finish_page_border_fill(&mut self) -> Result<(), HmlError> {
        if let Some((border, apply_type)) = self.page_border_fill.take() {
            push_page_border_fill(self.section_def()?, border, &apply_type, &mut 0);
        }
        Ok(())
    }
}
