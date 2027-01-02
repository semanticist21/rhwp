use crate::model::control::{AutoNumber, Control};
use crate::model::document::Document;
use crate::model::page::ColumnDef;
use crate::model::paragraph::{ColumnBreakType, Paragraph};
use crate::model::shape::{
    CommonObjAttr, RectangleShape, ShapeComponentAttr, ShapeObject, TextBox,
};
use crate::model::style::{
    BorderFill, Bullet, CharShape, Fill, FillType, Numbering, ParaShape, ShapeBorderLine, TabDef,
    UnderlineType,
};
use crate::model::table::{
    Cell, Table, CELL_FLAG_EDITABLE_IN_FORM, CELL_FLAG_HAS_MARGIN, CELL_FLAG_HEADER,
    CELL_FLAG_PROTECT,
};
use crate::parser::hml::names;
use crate::parser::hml::reader::section::{FIRST_PAGE_FLAGS, HIDE_FLAGS};
use crate::parser::HmlImportMetadata;

use super::error::{HmlExportError, HmlSaveBlocker};
use super::inline::{self, InlineItem};

pub(crate) fn validate_document(
    document: &Document,
    metadata: &HmlImportMetadata,
    implicit_equations: bool,
) -> Result<(), HmlExportError> {
    let blockers = collect_with_equation_layout(document, metadata, implicit_equations);
    if blockers.is_empty() {
        Ok(())
    } else {
        Err(HmlExportError::UnsupportedIr { blockers })
    }
}

pub(crate) fn collect_blockers(
    document: &Document,
    metadata: &HmlImportMetadata,
) -> Vec<HmlSaveBlocker> {
    let implicit_equations =
        super::implicit_equations::implicit_equation_styles(document).is_some();
    collect_with_equation_layout(document, metadata, implicit_equations)
}

fn collect_with_equation_layout(
    document: &Document,
    metadata: &HmlImportMetadata,
    implicit_equations: bool,
) -> Vec<HmlSaveBlocker> {
    let mut blockers = Vec::new();
    if crate::model::document_link::read(document) != Ok(Default::default()) {
        blockers.push(HmlSaveBlocker {
            code: "HML_DOCUMENT_LINK",
            xml_path: "/HWPML/HEAD".into(),
            message: "연결 문서 설정을 유지하려면 HWP 또는 HWPX로 저장해 주세요.".into(),
        });
    }
    validate_metadata(document, metadata, &mut blockers);
    validate_resources(document, &mut blockers);
    validate_binary_data(document, &mut blockers);
    for (section_index, section) in document.sections.iter().enumerate() {
        validate_section(section, section_index, &mut blockers);
        for (paragraph_index, paragraph) in section.paragraphs.iter().enumerate() {
            validate_paragraph(
                paragraph,
                &format!("/HWPML/BODY/SECTION[{section_index}]/P[{paragraph_index}]"),
                implicit_equations,
                &mut blockers,
            );
        }
    }
    blockers
}

fn validate_metadata(
    document: &Document,
    metadata: &HmlImportMetadata,
    blockers: &mut Vec<HmlSaveBlocker>,
) {
    for value in [&metadata.sub_version, &metadata.style]
        .into_iter()
        .flatten()
    {
        validate_xml_value(value, "/HWPML", blockers);
    }
    for fragment in &metadata.preserved_fragments {
        if let Err(message) = super::raw_fragment::validate(fragment, document.sections.len()) {
            blockers.push(HmlSaveBlocker {
                code: "HML_INVALID_RAW_FRAGMENT",
                xml_path: fragment.xml_path.clone(),
                message,
            });
        }
    }
}

fn validate_resources(document: &Document, blockers: &mut Vec<HmlSaveBlocker>) {
    let info = &document.doc_info;
    validate_fonts(document, blockers);
    for (index, shape) in info.char_shapes.iter().enumerate() {
        validate_char_shape(
            shape,
            &resource_path("CHARSHAPELIST", "CHARSHAPE", index),
            blockers,
        );
    }
    for (index, tab) in info.tab_defs.iter().enumerate() {
        validate_tab_def(tab, &resource_path("TABDEFLIST", "TABDEF", index), blockers);
    }
    for (index, numbering) in info.numberings.iter().enumerate() {
        validate_numbering(
            numbering,
            &resource_path("NUMBERINGLIST", "NUMBERING", index),
            blockers,
        );
    }
    for (index, bullet) in info.bullets.iter().enumerate() {
        validate_bullet(
            bullet,
            &resource_path("BULLETLIST", "BULLET", index),
            blockers,
        );
    }
    for (index, shape) in info.para_shapes.iter().enumerate() {
        validate_para_shape(
            shape,
            &resource_path("PARASHAPELIST", "PARASHAPE", index),
            blockers,
        );
    }
    for (index, fill) in info.border_fills.iter().enumerate() {
        validate_border_fill(fill, index, blockers);
    }
    for (index, style) in info.styles.iter().enumerate() {
        let path = resource_path("STYLELIST", "STYLE", index);
        validate_xml_value(&style.local_name, &path, blockers);
        validate_xml_value(&style.english_name, &path, blockers);
        let unsupported = style.raw_data.is_some() || style.style_type > 1;
        push_if(
            unsupported,
            &path,
            "style fields cannot round-trip through HML",
            blockers,
        );
    }
}

fn validate_fonts(document: &Document, blockers: &mut Vec<HmlSaveBlocker>) {
    let path = "/HWPML/HEAD/MAPPINGTABLE/FACENAMELIST";
    push_if(
        document.doc_info.font_faces.len() != 7,
        path,
        "HML requires all seven language font groups",
        blockers,
    );
    for (language, fonts) in document.doc_info.font_faces.iter().enumerate().take(7) {
        for (index, font) in fonts.iter().enumerate() {
            let font_path = format!("{path}/FONTFACE[{language}]/FONT[{index}]");
            validate_xml_value(&font.name, &font_path, blockers);
            let omitted = font.raw_data.is_some()
                || font.alt_type > 2
                || font.alt_name.is_some()
                || font.type_info.is_some()
                || font.default_name.is_some()
                || font.subst_font.is_some();
            push_if(
                omitted,
                &font_path,
                "font fields omitted by the HML reader",
                blockers,
            );
        }
    }
}

fn validate_binary_data(document: &Document, blockers: &mut Vec<HmlSaveBlocker>) {
    push_if(
        !document.doc_info.bin_data_list.is_empty(),
        "/HWPML/HEAD/MAPPINGTABLE/BINDATALIST",
        "BinData descriptors are not mapped by the HML reader",
        blockers,
    );
    push_if(
        !document.bin_data_content.is_empty(),
        "/HWPML/BINDATA",
        "embedded BinData content is not mapped by the HML reader",
        blockers,
    );
}

fn validate_section(
    section: &crate::model::document::Section,
    index: usize,
    blockers: &mut Vec<HmlSaveBlocker>,
) {
    let path = format!("/HWPML/BODY/SECTION[{index}]");
    let section_def = &section.section_def;
    let mapped_flags = HIDE_FLAGS
        .iter()
        .chain(&FIRST_PAGE_FLAGS)
        .fold(0, |bits, (_, bit)| bits | bit);
    // 원고지 정서법·줄 번호·메모 모양·프레젠테이션은 HWPML 이름이 없고, 바탕쪽은 아직 쓰지 않는다.
    push_if(
        section_def.flags & !mapped_flags != 0
            || names::text_direction_name(section_def.text_direction).is_none()
            || names::page_starts_on_name(section_def.page_num_type).is_none()
            || section_def.line_number != Default::default()
            || section_def.memo_shape_id != 0
            || section_def.presentation.is_some()
            || !section_def.master_pages.is_empty()
            || !section_def.extra_child_records.is_empty(),
        &path,
        "section fields cannot round-trip through HML",
        blockers,
    );
    // 가로 방향(비트 0)과 제책(1~2)은 `Landscape`·`GutterType` 이 나른다.
    push_if(
        section_def.page_def.attr & !0x07 != 0,
        &format!("{path}/P[0]/TEXT/SECDEF/PAGEDEF"),
        "page attribute bits cannot round-trip through HML",
        blockers,
    );
    let borders = &section_def.extra_page_border_fills;
    push_if(
        borders.len() > 2
            || std::iter::once(&section_def.page_border_fill)
                .chain(borders)
                .any(|border| border.attr & !0x1f != 0 || border.attr & 0x18 == 0x18),
        &format!("{path}/P[0]/TEXT/SECDEF/PAGEBORDERFILL"),
        "page-border fields cannot round-trip through HML",
        blockers,
    );
    for (name, shape) in [
        ("FOOTNOTESHAPE", &section.section_def.footnote_shape),
        ("ENDNOTESHAPE", &section.section_def.endnote_shape),
    ] {
        let omitted = names::line_type_name(shape.separator_line_type).is_none()
            || shape.separator_line_width > 15
            || shape.separator_length < -4
            // 구분선 위 여백은 한 값만 쓴다. HWP5 는 아래 칸에, HWPX 는 위 칸에 둔다.
            || i32::from(shape.separator_above_margin_hu())
                != i32::from(shape.separator_margin_top)
                    + i32::from(shape.separator_margin_bottom)
            || shape.attr & !0x3fff != 0;
        push_if(
            omitted,
            &format!("{path}/P[0]/TEXT/SECDEF/{name}"),
            "note-shape fields cannot round-trip through HML",
            blockers,
        );
    }
}

fn resource_path(list: &str, item: &str, index: usize) -> String {
    format!("/HWPML/HEAD/MAPPINGTABLE/{list}/{item}[{index}]")
}

fn validate_char_shape(shape: &CharShape, path: &str, blockers: &mut Vec<HmlSaveBlocker>) {
    let omitted = shape.raw_data.is_some()
        // [#9031] 기울임·진하게(bit 0·1), 양각·음각·위/아래 첨자(bit 13~16)는 같은 이름의
        // 빈 자식 요소로 왕복한다. 비트와 플래그가 어긋난 IR 은 표현할 수 없다.
        || shape.attr & !(0x03 | (0x0F << 13)) != 0
        || (shape.attr & 0x01 != 0) != shape.italic
        || (shape.attr & 0x02 != 0) != shape.bold
        || (shape.attr & (1 << 13) != 0) != shape.emboss
        || (shape.attr & (1 << 14) != 0) != shape.engrave
        || (shape.attr & (1 << 15) != 0) != shape.superscript
        || (shape.attr & (1 << 16) != 0) != shape.subscript
        // 선과 그림자는 켜졌을 때만 요소를 쓴다. 꺼진 채 남은 값은 표현할 수 없다.
        || (shape.underline_type == UnderlineType::None
            && (shape.underline_shape, shape.underline_color) != (0, 0))
        || (!shape.strikethrough && (shape.strike_shape, shape.strike_color) != (0, 0))
        // 글자 모양의 선 번호 11이 물결선(12)이고, 그 뒤는 HWPML 이름이 없다.
        || shape.underline_shape > 11
        || shape.strike_shape > 11
        || names::outline_type_name(shape.outline_type).is_none()
        || shape.shadow_type > 2
        || (shape.shadow_type == 0
            && (
                shape.shadow_offset_x,
                shape.shadow_offset_y,
                shape.shadow_color,
            ) != (0, 0, 0));
    push_if(
        omitted,
        path,
        "character-shape fields omitted by the HML reader",
        blockers,
    );
}

fn validate_tab_def(tab: &TabDef, path: &str, blockers: &mut Vec<HmlSaveBlocker>) {
    let omitted = tab.raw_data.is_some()
        // HWP5 는 자동 탭을 비트로도 둔다.
        || tab.attr & !0x03 != 0
        || tab.tabs.iter().any(|item| {
            names::tab_type_name(item.tab_type).is_none() || item.fill_type > 11
        });
    push_if(
        omitted,
        path,
        "tab-definition fields omitted by the HML reader",
        blockers,
    );
}

fn validate_numbering(numbering: &Numbering, path: &str, blockers: &mut Vec<HmlSaveBlocker>) {
    for format in &numbering.level_formats {
        validate_xml_value(format, path, blockers);
    }
    let omitted = numbering.raw_data.is_some()
        || numbering.raw_para_heads.is_some()
        || numbering.heads.iter().any(|head| {
            head.attr & 0x1f != head.attr ^ (u32::from(head.number_format) << 5)
                || head.attr & 0x03 == 0x03
                || names::number_format_name(head.number_format).is_none()
        });
    push_if(
        omitted,
        path,
        "numbering fields cannot round-trip through HML",
        blockers,
    );
}

/// 체크 글머리표와 그림 글머리표는 HWPML 에 적을 자리가 없다.
fn validate_bullet(bullet: &Bullet, path: &str, blockers: &mut Vec<HmlSaveBlocker>) {
    if bullet.bullet_char != '\0' {
        validate_xml_value(&bullet.bullet_char.to_string(), path, blockers);
    }
    let omitted = bullet.raw_data.is_some()
        || bullet.raw_para_head.is_some()
        || bullet.attr & !0x1f != 0
        || bullet.attr & 0x03 == 0x03
        || bullet.image_bullet != 0
        || bullet.hwpx_image_without_ref
        || bullet.image_data != [0; 5]
        || bullet.check_bullet_char != '\0';
    push_if(
        omitted,
        path,
        "bullet fields cannot round-trip through HML",
        blockers,
    );
}

fn validate_para_shape(shape: &ParaShape, path: &str, blockers: &mut Vec<HmlSaveBlocker>) {
    // [#9031] 줄 나눔 단위(bit 5-7), 줄 격자(8), 공백 최소값(9-15), 문단 보호(16-19),
    // 세로 정렬(20-21), 글꼴 줄 높이(22), 문단 테두리 연결·여백 무시(28-29)와
    // 줄 바꿈 방식(attr2 bit 0-1), 자동 간격(4-5)은 `PARASHAPE`·`PARABORDER` 속성으로 왕복한다.
    const HML_ATTR1_MAPPED: u32 = (0x1F << 5) | (0x3F << 10) | (0x7F << 16) | (0x03 << 28);
    const HML_ATTR2_MAPPED: u32 = crate::model::style::PARA_ATTR2_LINE_WRAP_MASK | (0x03 << 4);
    let omitted = shape.raw_data.is_some()
        || shape.attr1 & !HML_ATTR1_MAPPED != 0
        || (shape.attr1 >> 5) & 0x03 == 3
        || (shape.attr1 >> 9) & 0x7F > 75
        || shape.attr2 & !HML_ATTR2_MAPPED != 0
        || shape.attr2 & crate::model::style::PARA_ATTR2_LINE_WRAP_MASK == 3
        || shape.attr3 != 0
        || shape.line_spacing_v2 != 0
        || shape.break_latin_word.is_some();
    push_if(
        omitted,
        path,
        "paragraph-shape fields omitted by the HML reader",
        blockers,
    );
}

fn validate_border_fill(fill: &BorderFill, index: usize, blockers: &mut Vec<HmlSaveBlocker>) {
    let path = resource_path("BORDERFILLLIST", "BORDERFILL", index);
    let container_omitted = fill.raw_data.is_some()
        // 3D(비트 0), 대각선 모양(2~7)과 역방향(11·12)만 이름이 있다. 꺾은선과 중심선은 없다.
        || fill.attr & !0x18FD != 0
        || (fill.attr & 1 != 0) != fill.three_d
        || names::line_type_name(fill.diagonal.diagonal_type).is_none()
        || fill.diagonal.width > 15
        || fill.center_line != Default::default()
        || !is_window_brush_fill(&fill.fill);
    push_if(
        container_omitted,
        &path,
        "border-fill fields omitted by the HML reader",
        blockers,
    );
    for (name, line) in ["LEFTBORDER", "RIGHTBORDER", "TOPBORDER", "BOTTOMBORDER"]
        .into_iter()
        .zip(fill.borders)
    {
        let unsupported = names::line_type_name(line.line_type as u8).is_none() || line.width > 15;
        push_if(
            unsupported,
            &format!("{path}/{name}"),
            "border-line value cannot round-trip through HML",
            blockers,
        );
    }
}

/// 채우기가 없거나 `WINDOWBRUSH` 하나로 다시 만들 수 있는가(reader 의 `capture_window_brush`).
fn is_window_brush_fill(fill: &Fill) -> bool {
    let fill_type = match fill.solid {
        None if fill.alpha != 0 => return false,
        Some(solid)
            if solid.background_color != crate::model::color::NONE || solid.hatch().is_some() =>
        {
            FillType::Solid
        }
        _ => FillType::None,
    };
    fill.fill_type == fill_type && fill.gradient.is_none() && fill.image.is_none()
}

fn validate_paragraph(
    paragraph: &Paragraph,
    path: &str,
    implicit_equations: bool,
    blockers: &mut Vec<HmlSaveBlocker>,
) {
    validate_xml_value(&paragraph.text, path, blockers);
    push_if(
        !paragraph_layout_is_reconstructable(paragraph),
        path,
        "paragraph character offsets cannot reconstruct inline control positions",
        blockers,
    );
    push_if(
        !paragraph_char_shapes_are_reconstructable(paragraph),
        path,
        "paragraph character-shape runs cannot be reconstructed by the HML reader",
        blockers,
    );
    let supported_break = matches!(
        (paragraph.column_type, paragraph.raw_break_type),
        (ColumnBreakType::None, 0)
            | (ColumnBreakType::Page, 0x04)
            | (ColumnBreakType::Column, 0x08)
    );
    let unmapped_tags = paragraph
        .range_tags
        .iter()
        .any(|tag| tag.tag >> 24 != 2 || paragraph.markpen_marks.is_empty())
        || paragraph
            .markpen_marks
            .iter()
            .filter_map(|mark| mark.color.as_deref())
            .any(|color| super::body::markpen_color(color).is_none());
    push_if(
        unmapped_tags,
        path,
        "text range tags cannot round-trip through HML",
        blockers,
    );
    push_if(
        !supported_break,
        path,
        "paragraph break kind cannot round-trip through HML",
        blockers,
    );
    for (index, control) in paragraph.controls.iter().enumerate() {
        let control_path = format!("{path}/CONTROL[{index}]");
        match control {
            Control::Table(table) => {
                validate_table(table, &format!("{control_path}/TABLE"), blockers)
            }
            Control::Equation(equation) => validate_equation(
                equation,
                &format!("{control_path}/EQUATION"),
                implicit_equations,
                blockers,
            ),
            Control::Shape(shape) => match shape.as_ref() {
                ShapeObject::Rectangle(rectangle) => {
                    validate_rectangle(rectangle, &format!("{control_path}/RECTANGLE"), blockers)
                }
                _ => blockers.push(unsupported(
                    control_path,
                    "shape kind is not mapped by the HML reader",
                )),
            },
            Control::ColumnDef(column_def) => {
                validate_column_def(column_def, &format!("{control_path}/COLDEF"), blockers)
            }
            Control::AutoNumber(number) => validate_auto_number(number, &control_path, blockers),
            Control::Footnote(note) => {
                validate_note(
                    (
                        note.number,
                        note.before_decoration_letter,
                        note.after_decoration_letter,
                        note.number_shape,
                    ),
                    note.list_header_property != 0 || note.decoration_is_user_char,
                    &note.paragraphs,
                    &format!("{control_path}/FOOTNOTE"),
                    blockers,
                );
            }
            Control::Endnote(note) => {
                validate_note(
                    (
                        note.number,
                        note.before_decoration_letter,
                        note.after_decoration_letter,
                        note.number_shape,
                    ),
                    note.list_header_property != 0 || note.decoration_is_user_char,
                    &note.paragraphs,
                    &format!("{control_path}/ENDNOTE"),
                    blockers,
                );
            }
            Control::HiddenComment(comment) => validate_note_paragraphs(
                &comment.paragraphs,
                &format!("{control_path}/HIDDENCOMMENT"),
                blockers,
            ),
            _ => match super::leaf::is_representable(control) {
                Some(true) => {}
                Some(false) => blockers.push(unsupported(
                    control_path,
                    "control fields cannot round-trip through HML",
                )),
                None => blockers.push(unsupported(
                    control_path,
                    "control kind is not mapped by the HML reader",
                )),
            },
        }
    }
}

fn validate_auto_number(number: &AutoNumber, path: &str, blockers: &mut Vec<HmlSaveBlocker>) {
    push_if(
        names::number_format_name(number.format).is_none()
            || number.assigned_number != number.number,
        &format!("{path}/AUTONUM"),
        "automatic-number fields cannot round-trip through HML",
        blockers,
    );
}

/// HWPML 의 각주·미주는 번호와 장식을 본문의 `AUTONUM` 으로만 나른다. 컨트롤의 값이 그와
/// 다르면 다시 열 때 달라지므로 막는다.
fn validate_note(
    (number, before, after, shape): (u16, u16, u16, u32),
    omitted: bool,
    paragraphs: &[Paragraph],
    path: &str,
    blockers: &mut Vec<HmlSaveBlocker>,
) {
    let carried = paragraphs
        .iter()
        .flat_map(|paragraph| &paragraph.controls)
        .find_map(|control| match control {
            Control::AutoNumber(auto) => Some(
                auto.number == number
                    && auto.prefix_char as u32 == u32::from(before)
                    && auto.suffix_char as u32 == u32::from(after)
                    && u32::from(auto.format) == shape,
            ),
            _ => None,
        })
        .unwrap_or((number, before, after, shape) == (0, 0, 0, 0));
    push_if(
        omitted || !carried,
        path,
        "note number cannot round-trip through HML",
        blockers,
    );
    validate_note_paragraphs(paragraphs, path, blockers);
}

fn validate_note_paragraphs(
    paragraphs: &[Paragraph],
    path: &str,
    blockers: &mut Vec<HmlSaveBlocker>,
) {
    for (index, paragraph) in paragraphs.iter().enumerate() {
        validate_paragraph(paragraph, &format!("{path}/P[{index}]"), false, blockers);
    }
}

fn validate_equation(
    equation: &crate::model::control::Equation,
    path: &str,
    implicit: bool,
    blockers: &mut Vec<HmlSaveBlocker>,
) {
    validate_xml_value(&equation.script, &format!("{path}/SCRIPT"), blockers);
    validate_xml_value(&equation.version_info, path, blockers);
    validate_xml_value(&equation.font_name, path, blockers);

    let represented = if implicit {
        crate::parser::hml::implicit_equation_print::fallback_frame()
    } else {
        let expected_size =
            crate::renderer::equation::intrinsic_size_hwp(&equation.script, equation.font_size);
        push_if(
            (equation.common.width, equation.common.height) != expected_size,
            path,
            "equation intrinsic size does not match its script and BaseUnit",
            blockers,
        );
        CommonObjAttr {
            treat_as_char: true,
            ..Default::default()
        }
    };
    let mut common_without_packed_attr = equation.common.clone();
    common_without_packed_attr.attr = 0;
    validate_common(
        &common_without_packed_attr,
        crate::parser::tags::CTRL_EQUATION,
        path,
        false,
        blockers,
    );
    let common = &equation.common;
    // [#4400] pack_common_attr_bits 는 serializer 소유로 이동했다.
    let packed_attr = crate::serializer::control::pack_common_attr_bits(common);
    let omitted = !matches!(common.attr, 0) && common.attr != packed_attr
        || common.vertical_offset != 0
        || common.horizontal_offset != 0
        || common.treat_as_char != represented.treat_as_char
        || common.flow_with_text != represented.flow_with_text
        || common.allow_overlap
        || common.vert_rel_to != represented.vert_rel_to
        || common.vert_align != Default::default()
        || common.horz_rel_to != represented.horz_rel_to
        || common.horz_align != Default::default()
        || common.text_wrap != represented.text_wrap
        || (implicit
            && (common.affect_line_spacing
                || common.locked
                || common.drop_cap_style != Default::default()
                || common.hwp5_header_ctrl_data.is_some()
                || common.cell_frame_paint
                || common.cell_border_paint.is_some()
                || common.outside_cell_border_paint.is_some()));
    push_if(
        omitted,
        path,
        "equation object placement is not represented by HML EQUATION",
        blockers,
    );
    push_if(
        equation.unknown != 0 || !equation.raw_ctrl_data.is_empty(),
        path,
        "equation binary-only fields are not represented by HML EQUATION",
        blockers,
    );
}

/// [#4386] `COLDEF`은 `Count`/`Layout`/`SameGap`/`SameSize`/`Type`만 왕복한다(HML
/// 실물에서 관찰된 속성 전부). `widths`/`gaps`(단별 개별 폭·간격) 및
/// `separator_*`/`raw_attr`(단 구분선, HWPX `colLine`에 대응)는 HML `COLDEF`에 실을
/// 자리가 없다 — 이 필드들이 기본값이 아니면 조용히 잘라내는 대신 export를 막는다.
fn validate_column_def(column_def: &ColumnDef, path: &str, blockers: &mut Vec<HmlSaveBlocker>) {
    let default = ColumnDef::default();
    push_if(
        !column_def.widths.is_empty()
            || !column_def.gaps.is_empty()
            || column_def.proportional_widths != default.proportional_widths
            || column_def.separator_type != default.separator_type
            || column_def.separator_width != default.separator_width
            || column_def.separator_color != default.separator_color
            || column_def.raw_attr != default.raw_attr,
        path,
        "column per-column widths/gaps/separator fields are not represented by HML COLDEF",
        blockers,
    );
}

fn validate_xml_value(value: &str, path: &str, blockers: &mut Vec<HmlSaveBlocker>) {
    if let Err(message) = super::raw_fragment::validate_xml_chars(value) {
        blockers.push(HmlSaveBlocker {
            code: "HML_INVALID_XML_CHARACTER",
            xml_path: path.to_string(),
            message,
        });
    }
}

fn paragraph_layout_is_reconstructable(paragraph: &Paragraph) -> bool {
    paragraph_run_offsets(paragraph).is_some_and(|(_, raw_end)| paragraph.char_count == raw_end + 1)
}

fn paragraph_char_shapes_are_reconstructable(paragraph: &Paragraph) -> bool {
    let Some((run_offsets, _)) = paragraph_run_offsets(paragraph) else {
        return true;
    };
    let mut expected = Vec::new();
    for offset in run_offsets {
        let shape_id = char_shape_at(paragraph, offset);
        if expected
            .last()
            .is_none_or(|(_, previous_id)| *previous_id != shape_id)
        {
            expected.push((offset, shape_id));
        }
    }
    paragraph.char_shapes.len() == expected.len()
        && paragraph
            .char_shapes
            .iter()
            .zip(expected)
            .all(|(actual, expected)| (actual.start_pos, actual.char_shape_id) == expected)
}

/// 글자 모양이 바뀔 수 있는 자리와 글자 축의 끝. 형광펜 표지는 축을 차지하지 않아 뺀다.
fn paragraph_run_offsets(paragraph: &Paragraph) -> Option<(Vec<u32>, u32)> {
    let (items, end) = inline::items(paragraph)?;
    let mut offsets = items
        .iter()
        .filter(|(_, item)| !matches!(item, InlineItem::MarkpenBegin(_) | InlineItem::MarkpenEnd))
        .map(|(offset, _)| *offset)
        .collect::<Vec<_>>();
    if offsets.is_empty() {
        offsets.push(0);
    }
    Some((offsets, end))
}

fn char_shape_at(paragraph: &Paragraph, offset: u32) -> u32 {
    paragraph
        .char_shapes
        .iter()
        .rev()
        .find(|reference| reference.start_pos <= offset)
        .map(|reference| reference.char_shape_id)
        .unwrap_or(0)
}

fn validate_rectangle(rectangle: &RectangleShape, path: &str, blockers: &mut Vec<HmlSaveBlocker>) {
    let coords_canonicalize = (rectangle.x_coords == [0; 4] && rectangle.common.width != 0)
        || (rectangle.y_coords == [0; 4] && rectangle.common.height != 0);
    push_if(
        rectangle.round_rate != 0 || coords_canonicalize,
        path,
        "rectangle geometry omitted or canonicalized by the HML reader",
        blockers,
    );
    let size_canonicalizes = (rectangle.common.width == 0
        && rectangle.drawing.shape_attr.original_width != 0)
        || (rectangle.common.height == 0 && rectangle.drawing.shape_attr.original_height != 0);
    push_if(
        size_canonicalizes,
        &format!("{path}/SHAPEOBJECT"),
        "zero object size is replaced from original shape size by the HML reader",
        blockers,
    );
    validate_common(&rectangle.common, 0x2472_6563, path, true, blockers);
    validate_shape_attr(&rectangle.drawing.shape_attr, path, blockers);
    validate_shape_line(&rectangle.drawing.border_line, path, blockers);
    validate_shape_fill(&rectangle.drawing.fill, path, blockers);
    validate_drawing_extras(rectangle, path, blockers);
    if let Some(text_box) = &rectangle.drawing.text_box {
        validate_text_box(text_box, rectangle.common.width, path, blockers);
        for (index, paragraph) in text_box.paragraphs.iter().enumerate() {
            validate_paragraph(
                paragraph,
                &format!("{path}/DRAWTEXT/P[{index}]"),
                false,
                blockers,
            );
        }
    }
}

fn validate_common(
    common: &CommonObjAttr,
    ctrl_id: u32,
    path: &str,
    shape_object: bool,
    blockers: &mut Vec<HmlSaveBlocker>,
) {
    let omitted = common.ctrl_id != ctrl_id
        || common.attr != 0
        // [#9031] 표와 사각형만 `SHAPEOBJECT` 를 방출한다.
        || (!shape_object
            && (common.z_order != 0
                || common.locked
                || common.size_protect
                || common.affect_line_spacing
                || common.prevent_page_break != 0
                || common.text_flow != Default::default()
                || padding_nonzero(common.margin)))
        || common.instance_id != 0
        || common.prevent_page_break > 1
        || common.hwp5_gen_shape_attr_bit28
        || common.width_criterion != Default::default()
        || common.height_criterion != Default::default()
        || !common.description.is_empty()
        || common.numbering_type != Default::default()
        || !common.raw_extra.is_empty();
    push_if(
        omitted,
        &format!("{path}/SHAPEOBJECT"),
        "common-object fields omitted by the HML reader",
        blockers,
    );
}

fn padding_nonzero(padding: crate::model::Padding) -> bool {
    [padding.left, padding.right, padding.top, padding.bottom] != [0; 4]
}

fn validate_shape_attr(shape: &ShapeComponentAttr, path: &str, blockers: &mut Vec<HmlSaveBlocker>) {
    let default = ShapeComponentAttr::default();
    let omitted = shape.ctrl_id != default.ctrl_id
        || shape.is_two_ctrl_id != default.is_two_ctrl_id
        || shape.group_level != default.group_level
        || shape.local_file_version != default.local_file_version
        || shape.current_width_was_zero
        || shape.current_height_was_zero
        || shape.flip != default.flip
        || shape.horz_flip != default.horz_flip
        || shape.vert_flip != default.vert_flip
        || shape.rotation_angle != default.rotation_angle
        || shape.rotate_image != default.rotate_image
        || shape.rotation_center.x != default.rotation_center.x
        || shape.rotation_center.y != default.rotation_center.y
        || !shape.raw_rendering.is_empty()
        || shape.render_tx != default.render_tx
        || shape.render_ty != default.render_ty
        || shape.render_sx != default.render_sx
        || shape.render_sy != default.render_sy
        || shape.render_b != default.render_b
        || shape.render_c != default.render_c
        || (shape.current_width == 0 && shape.original_width != 0)
        || (shape.current_height == 0 && shape.original_height != 0);
    push_if(
        omitted,
        &format!("{path}/DRAWINGOBJECT/SHAPECOMPONENT"),
        "shape-component fields cannot round-trip through HML",
        blockers,
    );
}

fn validate_shape_line(line: &ShapeBorderLine, path: &str, blockers: &mut Vec<HmlSaveBlocker>) {
    // 선 모양(비트 0~5)은 삼중선까지, 끝 모양(6~9)은 둥글게·평평하게만, 화살표는 없다.
    let omitted = line.attr & 0x3F > 11
        || (line.attr >> 6) & 0x0F > 1
        || line.attr >> 10 != 0
        || line.outline_style > 2;
    push_if(
        omitted,
        &format!("{path}/DRAWINGOBJECT/LINESHAPE"),
        "line fields cannot round-trip through HML",
        blockers,
    );
}

fn validate_shape_fill(fill: &Fill, path: &str, blockers: &mut Vec<HmlSaveBlocker>) {
    push_if(
        !is_window_brush_fill(fill),
        &format!("{path}/DRAWINGOBJECT/FILLBRUSH"),
        "fill fields cannot round-trip through HML",
        blockers,
    );
}

fn validate_drawing_extras(
    rectangle: &RectangleShape,
    path: &str,
    blockers: &mut Vec<HmlSaveBlocker>,
) {
    let drawing = &rectangle.drawing;
    let omitted = drawing.shadow_type != 0
        || drawing.shadow_color != 0
        || drawing.shadow_offset_x != 0
        || drawing.shadow_offset_y != 0
        || drawing.inst_id != 0
        || drawing.shadow_alpha != 0
        || drawing.caption.is_some();
    push_if(
        omitted,
        &format!("{path}/DRAWINGOBJECT"),
        "drawing fields omitted by the HML reader",
        blockers,
    );
}

fn validate_text_box(
    text_box: &TextBox,
    width: u32,
    path: &str,
    blockers: &mut Vec<HmlSaveBlocker>,
) {
    let omitted = text_box.paragraphs.is_empty()
        // 글 방향(비트 0~2)과 세로 정렬(5~6)만 이름이 있다.
        || text_box.list_attr & !0x67 != 0
        || names::text_direction_name((text_box.list_attr & 0x07) as u8).is_none()
        || text_box.max_width != width
        || !text_box.raw_list_header_extra.is_empty();
    push_if(
        omitted,
        &format!("{path}/DRAWTEXT"),
        "text-box fields cannot round-trip through HML",
        blockers,
    );
}

fn table_attr_has_unrepresentable_bits(table: &Table) -> bool {
    table.attr & !0x01 != 0 || (table.attr & 0x01 != 0 && !table.common.treat_as_char)
}

fn validate_table(table: &Table, path: &str, blockers: &mut Vec<HmlSaveBlocker>) {
    let expected_rows = (0..table.row_count)
        .map(|row| table.cells.iter().filter(|cell| cell.row == row).count() as i16)
        .collect::<Vec<_>>();
    let mut rebuilt = table.clone();
    rebuilt.rebuild_grid();
    let max_cell_row = table.cells.iter().map(|c| c.row).max().unwrap_or(0);
    let inflated_rows = table.row_count > max_cell_row.saturating_add(5);
    let omitted = table_attr_has_unrepresentable_bits(table)
        || table.caption.is_some()
        // [#9031] 바깥 여백은 `SHAPEOBJECT/OUTSIDEMARGIN` 하나로 왕복하므로
        // 개체 공통 여백과 같은 값일 때만 표현할 수 있다.
        || [
            table.outer_margin_left,
            table.outer_margin_right,
            table.outer_margin_top,
            table.outer_margin_bottom,
        ] != [
            table.common.margin.left,
            table.common.margin.right,
            table.common.margin.top,
            table.common.margin.bottom,
        ]
        || !table.raw_ctrl_data.is_empty()
        || table.raw_table_record_attr != 0
        || !table.raw_table_record_extra.is_empty()
        || table.row_sizes != expected_rows
        || table.cell_grid != rebuilt.cell_grid
        || inflated_rows
        || table
            .cells
            .windows(2)
            .any(|cells| cells[0].row > cells[1].row)
        || table
            .cells
            .iter()
            .any(|cell| cell.row >= table.row_count || cell.col >= table.col_count);
    push_if(
        omitted,
        path,
        "table fields cannot round-trip through HML",
        blockers,
    );
    validate_common(&table.common, 0, path, true, blockers);
    for (index, cell) in table.cells.iter().enumerate() {
        validate_cell(cell, &format!("{path}/CELL[{index}]"), blockers);
    }
}

const CELL_FLAGS: u16 =
    CELL_FLAG_HAS_MARGIN | CELL_FLAG_PROTECT | CELL_FLAG_HEADER | CELL_FLAG_EDITABLE_IN_FORM;

fn validate_cell(cell: &Cell, path: &str, blockers: &mut Vec<HmlSaveBlocker>) {
    // [#3189] cell.vertical_align 은 이제 PARALIST@VertAlign 으로 왕복하므로
    // 더 이상 blocker 가 아니다 (Top/Bottom 셀도 저장 가능).
    // [#9031] `apply_inner_margin` 은 `CELL@HasMargin` 으로 왕복한다.
    // 안 여백·보호·제목·양식 편집 비트와 글 방향, 줄 나눔, 필드 이름도 `CELL`·`PARALIST` 속성이다.
    if let Some(name) = &cell.field_name {
        validate_xml_value(name, path, blockers);
    }
    let omitted = cell.list_header_width_ref & !CELL_FLAGS != 0
        || names::text_direction_name(cell.text_direction).is_none()
        || cell.line_wrap > 2
        || !cell.raw_list_extra.is_empty()
        || cell.meta_tag.is_some();
    push_if(
        omitted,
        path,
        "cell fields cannot round-trip through HML",
        blockers,
    );
    for (index, paragraph) in cell.paragraphs.iter().enumerate() {
        validate_paragraph(paragraph, &format!("{path}/P[{index}]"), false, blockers);
    }
}

fn push_if(condition: bool, path: &str, message: &str, blockers: &mut Vec<HmlSaveBlocker>) {
    if condition {
        blockers.push(unsupported(path.to_string(), message));
    }
}

fn unsupported(path: String, message: impl Into<String>) -> HmlSaveBlocker {
    HmlSaveBlocker {
        code: "HML_UNSUPPORTED_IR",
        xml_path: path,
        message: message.into(),
    }
}
