use crate::model::control::{AutoNumber, AutoNumberType, Control, Equation};
use crate::model::document::{Document, Section, SectionDef};
use crate::model::footnote::{FootnoteNumbering, FootnotePlacement, FootnoteShape};
use crate::model::page::{BindingMethod, ColumnDef, ColumnDirection, ColumnType};
use crate::model::paragraph::{ColumnBreakType, Paragraph};
use crate::model::shape::{
    CommonObjAttr, HorzAlign, HorzRelTo, RectangleShape, ShapeObject, TextFlow, TextWrap,
    VertAlign, VertRelTo,
};
use crate::model::table::{Cell, Table, TablePageBreak, VerticalAlign};
use crate::parser::HmlImportMetadata;

use crate::model::style::border_width_mm_str;
use crate::parser::hml::names;
use crate::parser::hml::reader::section::{FIRST_PAGE_FLAGS, HIDE_FLAGS};

use super::error::{unsupported_ir, HmlExportError};
use super::inline::{self, InlineItem};
use super::xml::XmlWriter;

pub(crate) fn write_body(
    writer: &mut XmlWriter,
    document: &Document,
    metadata: &HmlImportMetadata,
) -> Result<(), HmlExportError> {
    writer.open("BODY", &[]);
    super::fragments::write_at_anchor(writer, metadata, "BODY", 0);
    for (section_index, section) in document.sections.iter().enumerate() {
        write_section(writer, section, section_index)?;
        super::fragments::write_at_anchor(writer, metadata, "BODY", section_index + 1);
    }
    writer.close("BODY");
    Ok(())
}

fn write_section(
    writer: &mut XmlWriter,
    section: &Section,
    section_index: usize,
) -> Result<(), HmlExportError> {
    writer.open("SECTION", &[("Id", section_index.to_string())]);
    for (paragraph_index, paragraph) in section.paragraphs.iter().enumerate() {
        let section_def = (paragraph_index == 0).then_some(&section.section_def);
        let path = format!("/HWPML/BODY/SECTION[{section_index}]/P[{paragraph_index}]");
        write_paragraph(writer, paragraph, section_def, &path)?;
    }
    writer.close("SECTION");
    Ok(())
}

fn write_paragraph(
    writer: &mut XmlWriter,
    paragraph: &Paragraph,
    section_def: Option<&SectionDef>,
    path: &str,
) -> Result<(), HmlExportError> {
    writer.open(
        "P",
        &[
            ("ParaShape", paragraph.para_shape_id.to_string()),
            ("Style", paragraph.style_id.to_string()),
            (
                "PageBreak",
                (paragraph.column_type == ColumnBreakType::Page).to_string(),
            ),
            (
                "ColumnBreak",
                (paragraph.column_type == ColumnBreakType::Column).to_string(),
            ),
        ],
    );
    if let Some(section_def) = section_def {
        write_section_definition(writer, paragraph, section_def);
    }
    write_paragraph_content(writer, paragraph, path)?;
    writer.close("P");
    Ok(())
}

fn write_section_definition(
    writer: &mut XmlWriter,
    paragraph: &Paragraph,
    section_def: &SectionDef,
) {
    let page = &section_def.page_def;
    let flag =
        |(name, bit): (&'static str, u32)| (name, (section_def.flags & bit != 0).to_string());
    writer.open(
        "TEXT",
        &[("CharShape", char_shape_at(paragraph, 0).to_string())],
    );
    let mut attributes = vec![
        ("TextDirection", section_def.text_direction.to_string()),
        (
            "TextVerticalWidthHead",
            u8::from(section_def.vertical_header).to_string(),
        ),
        ("SpaceColumns", section_def.column_spacing.to_string()),
        ("TabStop", section_def.default_tab_spacing.to_string()),
        ("LineGrid", section_def.line_grid.to_string()),
        ("CharGrid", section_def.char_grid.to_string()),
    ];
    attributes.extend(FIRST_PAGE_FLAGS.map(flag));
    if section_def.outline_numbering_id != 0 {
        attributes.push(("OutlineShape", section_def.outline_numbering_id.to_string()));
    }
    writer.open("SECDEF", &attributes);
    // 빠진 번호를 한컴은 97·114·116에서 시작하므로 모두 적는다.
    writer.empty(
        "STARTNUMBER",
        &[
            (
                "PageStartsOn",
                names::page_starts_on_name(section_def.page_num_type)
                    .unwrap_or("Both")
                    .into(),
            ),
            ("Page", section_def.page_num.to_string()),
            ("Figure", section_def.picture_num.to_string()),
            ("Table", section_def.table_num.to_string()),
            ("Equation", section_def.equation_num.to_string()),
        ],
    );
    writer.empty("HIDE", &HIDE_FLAGS.map(flag));
    let gutter = match page.binding {
        BindingMethod::SingleSided => 0,
        BindingMethod::DuplexSided => 1,
        BindingMethod::TopFlip => 2,
    };
    writer.open(
        "PAGEDEF",
        &[
            ("Width", page.width.to_string()),
            ("Height", page.height.to_string()),
            ("Landscape", u8::from(page.landscape).to_string()),
            (
                "GutterType",
                names::gutter_type_name(gutter).unwrap_or("LeftOnly").into(),
            ),
        ],
    );
    writer.empty(
        "PAGEMARGIN",
        &[
            ("Left", page.margin_left.to_string()),
            ("Right", page.margin_right.to_string()),
            ("Top", page.margin_top.to_string()),
            ("Bottom", page.margin_bottom.to_string()),
            ("Header", page.margin_header.to_string()),
            ("Footer", page.margin_footer.to_string()),
            ("Gutter", page.margin_gutter.to_string()),
        ],
    );
    writer.close("PAGEDEF");
    write_note_shape(writer, "FOOTNOTESHAPE", &section_def.footnote_shape);
    write_note_shape(writer, "ENDNOTESHAPE", &section_def.endnote_shape);
    write_page_border_fills(writer, section_def);
    writer.close("SECDEF");
    writer.close("TEXT");
}

/// 쪽 테두리/배경. 받은 적 없는 구역(모두 기본값)에는 쓰지 않는다.
fn write_page_border_fills(writer: &mut XmlWriter, section_def: &SectionDef) {
    let extras = &section_def.extra_page_border_fills;
    if extras.is_empty() && section_def.page_border_fill.border_fill_id == 0 {
        return;
    }
    let borders = std::iter::once(&section_def.page_border_fill).chain(extras);
    for (kind, border) in ["Both", "Even", "Odd"].into_iter().zip(borders) {
        let area = match border.attr & 0x18 {
            0x08 => "Page",
            0x10 => "Border",
            _ => "Paper",
        };
        writer.open(
            "PAGEBORDERFILL",
            &[
                ("Type", kind.into()),
                // 한컴이 쓰고 읽는 철자다. 명세의 `BorderFill` 은 한컴이 읽지 않는다.
                ("BorferFill", border.border_fill_id.to_string()),
                ("TextBorder", (border.attr & 1 != 0).to_string()),
                ("HeaderInside", (border.attr & 2 != 0).to_string()),
                ("FooterInside", (border.attr & 4 != 0).to_string()),
                ("FillArea", area.into()),
            ],
        );
        writer.empty(
            "PAGEOFFSET",
            &padding_attributes(
                border.spacing_left,
                border.spacing_right,
                border.spacing_top,
                border.spacing_bottom,
            ),
        );
        writer.close("PAGEBORDERFILL");
    }
}

/// 각주·미주 모양. 모양을 받은 적 없는 구역(기본값)에는 쓰지 않아 여는 쪽 기본값에 맡긴다.
fn write_note_shape(writer: &mut XmlWriter, name: &str, shape: &FootnoteShape) {
    if *shape == FootnoteShape::default() {
        return;
    }
    writer.open(name, &[]);
    let format = FootnoteShape::number_format_attr_code(shape.number_format) as u8;
    writer.empty(
        "AUTONUMFORMAT",
        &auto_number_format_attributes(
            format,
            shape.number_code_superscript,
            shape.user_char,
            shape.prefix_char,
            shape.suffix_char,
        ),
    );
    let length = match shape.separator_length {
        -1 => "5cm".to_string(),
        -2 => "2cm".to_string(),
        -3 => "Column/3".to_string(),
        -4 => "Column".to_string(),
        length => length.to_string(),
    };
    writer.empty(
        "NOTELINE",
        &[
            ("Length", length),
            (
                "Type",
                names::line_type_name(shape.separator_line_type)
                    .unwrap_or("Solid")
                    .into(),
            ),
            (
                "Width",
                format!("{}mm", border_width_mm_str(shape.separator_line_width)),
            ),
            ("Color", shape.separator_color.to_string()),
        ],
    );
    writer.empty(
        "NOTESPACING",
        &[
            ("AboveLine", shape.separator_above_margin_hu().to_string()),
            ("BelowLine", shape.note_spacing.to_string()),
            ("BetweenNotes", shape.raw_unknown.to_string()),
        ],
    );
    let numbering = match shape.numbering {
        FootnoteNumbering::Continue => "Continuous",
        FootnoteNumbering::RestartSection => "OnSection",
        FootnoteNumbering::RestartPage => "OnPage",
    };
    writer.empty(
        "NOTENUMBERING",
        &[
            ("Type", numbering.into()),
            ("NewNumber", shape.start_number.to_string()),
        ],
    );
    let place = match (name, shape.placement) {
        ("ENDNOTESHAPE", FootnotePlacement::BelowText) => "EndOfSection",
        ("ENDNOTESHAPE", _) => "EndOfDocument",
        (_, FootnotePlacement::EachColumn) => "EachColumn",
        (_, FootnotePlacement::BelowText) => "MergedColumn",
        (_, FootnotePlacement::RightColumn) => "RightMostColumn",
    };
    writer.empty(
        "NOTEPLACEMENT",
        &[
            ("Place", place.into()),
            ("BeneathText", shape.print_inline_after_text.to_string()),
        ],
    );
    writer.close(name);
}

fn auto_number_format_attributes(
    format: u8,
    superscript: bool,
    user_symbol: char,
    prefix: char,
    suffix: char,
) -> Vec<(&'static str, String)> {
    let mut attributes = vec![(
        "Type",
        names::number_format_name(format).unwrap_or("Digit").into(),
    )];
    for (name, value) in [
        ("UserChar", user_symbol),
        ("PrefixChar", prefix),
        ("SuffixChar", suffix),
    ] {
        // 빈 값도 적는다 — 명세의 기본값은 `)` 라서 빼면 "장식 없음"이 사라진다.
        let value = if value == '\0' {
            String::new()
        } else {
            value.to_string()
        };
        if name == "SuffixChar" || !value.is_empty() {
            attributes.push((name, value));
        }
    }
    attributes.push(("Superscript", superscript.to_string()));
    attributes
}

fn write_paragraph_content(
    writer: &mut XmlWriter,
    paragraph: &Paragraph,
    path: &str,
) -> Result<(), HmlExportError> {
    let Some((items, _)) = inline::items(paragraph) else {
        return Err(unsupported_ir(
            path,
            "문단 문자 위치 정보가 편집된 텍스트와 일치하지 않습니다",
        ));
    };
    // 열려 있는 `TEXT/CHAR` 의 글자 모양.
    let mut open_shape = None;
    for &(offset, item) in &items {
        let shape_id = char_shape_at(paragraph, offset);
        let is_control = matches!(item, InlineItem::Control(_));
        if open_shape.is_some_and(|open| is_control || open != shape_id) {
            writer.close("CHAR");
            writer.close("TEXT");
            open_shape = None;
        }
        if let InlineItem::Control(index) = item {
            write_control_run(
                writer,
                paragraph,
                &paragraph.controls[index],
                offset,
                &format!("{path}/CONTROL[{index}]"),
            )?;
            continue;
        }
        if open_shape.is_none() {
            writer.open("TEXT", &[("CharShape", shape_id.to_string())]);
            writer.open("CHAR", &[]);
            open_shape = Some(shape_id);
        }
        match item {
            InlineItem::Character(index, character) => {
                write_character(writer, paragraph, index, character)
            }
            InlineItem::TitleMark { ignore } => {
                writer.empty("TITLEMARK", &[("Ignore", ignore.to_string())])
            }
            InlineItem::MarkpenBegin(color) => writer.empty(
                "MARKPENBEGIN",
                &[("Color", markpen_color(color).unwrap_or(0).to_string())],
            ),
            InlineItem::MarkpenEnd => writer.empty("MARKPENEND", &[]),
            InlineItem::Control(_) => {}
        }
    }
    if open_shape.is_some() {
        writer.close("CHAR");
        writer.close("TEXT");
    }
    if items.is_empty() {
        write_empty_text(writer, paragraph);
    }
    Ok(())
}

/// 제어 글자는 reader 의 `capture_char_child` 가 읽는 빈 요소로 적는다. 같은 글자의 리터럴
/// 표기가 따로 있는 고정폭 빈칸·묶음 빈칸·하이픈은 문단이 기억한 원래 표기를 따른다.
fn write_character(writer: &mut XmlWriter, paragraph: &Paragraph, index: usize, character: char) {
    let element = match character {
        '\t' => "TAB",
        '\n' => "LINEBREAK",
        '\u{2007}' if !paragraph.literal_figure_spaces.contains(&index) => "FWSPACE",
        '\u{00A0}' if paragraph.nb_space_is_control_at(index) => "NBSPACE",
        '\u{00AD}' if paragraph.control_mask & (1 << 0x18) != 0 => "HYPEN",
        _ => return writer.text(character.encode_utf8(&mut [0; 4])),
    };
    writer.empty(element, &[]);
}

/// 형광펜 표지의 `#RRGGBB` → HWPML 색(0x00BBGGRR).
pub(super) fn markpen_color(value: &str) -> Option<u32> {
    let digits = value.strip_prefix('#').filter(|digits| digits.len() == 6)?;
    let rgb = u32::from_str_radix(digits, 16).ok()?;
    Some((rgb & 0xFF) << 16 | rgb & 0xFF00 | rgb >> 16)
}

fn write_empty_text(writer: &mut XmlWriter, paragraph: &Paragraph) {
    writer.open(
        "TEXT",
        &[("CharShape", char_shape_at(paragraph, 0).to_string())],
    );
    writer.empty("CHAR", &[]);
    writer.close("TEXT");
}

fn write_control_run(
    writer: &mut XmlWriter,
    paragraph: &Paragraph,
    control: &Control,
    offset: u32,
    path: &str,
) -> Result<(), HmlExportError> {
    writer.open(
        "TEXT",
        &[("CharShape", char_shape_at(paragraph, offset).to_string())],
    );
    let result = match control {
        Control::Equation(equation) => write_equation(writer, equation),
        Control::Table(table) => write_table(writer, table, path),
        Control::Shape(shape) => write_shape(writer, shape, path),
        Control::ColumnDef(column_def) => write_column_def(writer, column_def),
        Control::AutoNumber(number) => write_auto_number(writer, number),
        Control::Footnote(note) => write_note(writer, "FOOTNOTE", &note.paragraphs, path),
        Control::Endnote(note) => write_note(writer, "ENDNOTE", &note.paragraphs, path),
        Control::HiddenComment(comment) => {
            write_note(writer, "HIDDENCOMMENT", &comment.paragraphs, path)
        }
        _ if super::leaf::write(writer, control) => Ok(()),
        _ => Err(unsupported_ir(
            path,
            "HML reader가 매핑하지 않는 컨트롤입니다",
        )),
    };
    writer.close("TEXT");
    result
}

/// 주석 번호는 본문 문단의 `AUTONUM` 이 나른다(reader 의 `into_note` 참고).
fn write_note(
    writer: &mut XmlWriter,
    name: &str,
    paragraphs: &[Paragraph],
    path: &str,
) -> Result<(), HmlExportError> {
    writer.open(name, &[]);
    writer.open("PARALIST", &[]);
    for (index, paragraph) in paragraphs.iter().enumerate() {
        write_paragraph(
            writer,
            paragraph,
            None,
            &format!("{path}/{name}/P[{index}]"),
        )?;
    }
    writer.close("PARALIST");
    writer.close(name);
    Ok(())
}

fn write_auto_number(writer: &mut XmlWriter, number: &AutoNumber) -> Result<(), HmlExportError> {
    writer.open(
        "AUTONUM",
        &[
            ("Number", number.number.to_string()),
            (
                "NumberType",
                auto_number_type_name(number.number_type).into(),
            ),
        ],
    );
    writer.empty(
        "AUTONUMFORMAT",
        &auto_number_format_attributes(
            number.format,
            number.superscript,
            number.user_symbol,
            number.prefix_char,
            number.suffix_char,
        ),
    );
    writer.close("AUTONUM");
    Ok(())
}

pub(super) fn auto_number_type_name(value: AutoNumberType) -> &'static str {
    match value {
        AutoNumberType::Page => "Page",
        AutoNumberType::Footnote => "Footnote",
        AutoNumberType::Endnote => "Endnote",
        AutoNumberType::Picture => "Figure",
        AutoNumberType::Table => "Table",
        AutoNumberType::Equation => "Equation",
        AutoNumberType::TotalPage => "TotalPage",
    }
}

fn write_equation(writer: &mut XmlWriter, equation: &Equation) -> Result<(), HmlExportError> {
    let mut attributes = vec![
        ("BaseLine", equation.baseline.to_string()),
        ("BaseUnit", equation.font_size.to_string()),
        ("TextColor", equation.color.to_string()),
        ("Version", equation.version_info.clone()),
    ];
    if !equation.font_name.is_empty() {
        attributes.push(("Font", equation.font_name.clone()));
    }
    writer.open("EQUATION", &attributes);
    writer.open("SCRIPT", &[]);
    writer.text(&equation.script);
    writer.close("SCRIPT");
    writer.close("EQUATION");
    Ok(())
}

/// [#4386] `Control::ColumnDef` → `COLDEF`. reader.rs의 `capture_col_def`가 읽는
/// `Count`/`Layout`/`SameGap`/`SameSize`/`Type` 다섯 속성만 왕복한다(HML 실물에서 관찰된
/// 전부). `widths`/`gaps`/`separator_*`/`raw_attr`는 `validate_column_def`(preflight)가
/// 기본값이 아니면 미리 export를 막으므로 여기서는 항상 무시해도 안전하다.
fn write_column_def(writer: &mut XmlWriter, column_def: &ColumnDef) -> Result<(), HmlExportError> {
    writer.empty(
        "COLDEF",
        &[
            ("Count", column_def.column_count.to_string()),
            (
                "Layout",
                column_direction_name(column_def.direction).to_string(),
            ),
            ("SameGap", column_def.spacing.to_string()),
            ("SameSize", column_def.same_width.to_string()),
            ("Type", column_type_name(column_def.column_type).to_string()),
        ],
    );
    Ok(())
}

fn column_type_name(column_type: ColumnType) -> &'static str {
    match column_type {
        ColumnType::Normal => "Newspaper",
        ColumnType::Distribute => "BalancedNewspaper",
        ColumnType::Parallel => "Parallel",
    }
}

fn column_direction_name(direction: ColumnDirection) -> &'static str {
    match direction {
        ColumnDirection::LeftToRight => "Left",
        ColumnDirection::RightToLeft => "Right",
        ColumnDirection::Mirror => "Mirror",
    }
}

fn write_shape(
    writer: &mut XmlWriter,
    shape: &ShapeObject,
    path: &str,
) -> Result<(), HmlExportError> {
    let ShapeObject::Rectangle(rectangle) = shape else {
        return Err(unsupported_ir(
            path,
            "HML reader가 매핑하지 않는 도형 종류입니다",
        ));
    };
    write_rectangle(writer, rectangle, path)
}

fn write_rectangle(
    writer: &mut XmlWriter,
    rectangle: &RectangleShape,
    path: &str,
) -> Result<(), HmlExportError> {
    writer.open("RECTANGLE", &rectangle_coordinates(rectangle));
    write_shape_object(writer, &rectangle.common, "Figure");
    writer.open("DRAWINGOBJECT", &[]);
    write_shape_component(writer, rectangle);
    write_line_shape(writer, rectangle);
    super::head::write_window_brush(writer, &rectangle.drawing.fill);
    if let Some(text_box) = &rectangle.drawing.text_box {
        writer.open("DRAWTEXT", &[]);
        writer.empty(
            "TEXTMARGIN",
            &padding_attributes(
                text_box.margin_left,
                text_box.margin_right,
                text_box.margin_top,
                text_box.margin_bottom,
            ),
        );
        let mut attributes =
            list_attributes(text_box.vertical_align, (text_box.list_attr & 0x07) as u8);
        for (name, id) in [
            ("LinkListID", text_box.link_list_id),
            ("LinkListIDNext", text_box.link_list_next_id),
        ] {
            if id != 0 {
                attributes.push((name, id.to_string()));
            }
        }
        writer.open("PARALIST", &attributes);
        for (index, paragraph) in text_box.paragraphs.iter().enumerate() {
            write_paragraph(
                writer,
                paragraph,
                None,
                &format!("{path}/DRAWTEXT/P[{index}]"),
            )?;
        }
        writer.close("PARALIST");
        writer.close("DRAWTEXT");
    }
    writer.close("DRAWINGOBJECT");
    writer.close("RECTANGLE");
    Ok(())
}

fn rectangle_coordinates(rectangle: &RectangleShape) -> Vec<(&'static str, String)> {
    ["X0", "X1", "X2", "X3"]
        .into_iter()
        .zip(rectangle.x_coords)
        .chain(["Y0", "Y1", "Y2", "Y3"].into_iter().zip(rectangle.y_coords))
        .map(|(name, value)| (name, value.to_string()))
        .collect()
}

fn write_shape_object(writer: &mut XmlWriter, common: &CommonObjAttr, numbering_type: &str) {
    writer.open(
        "SHAPEOBJECT",
        &[
            ("NumberingType", numbering_type.into()),
            ("TextWrap", text_wrap_name(common.text_wrap).into()),
            ("TextFlow", text_flow_name(common.text_flow).into()),
            ("ZOrder", common.z_order.to_string()),
            ("Lock", common.locked.to_string()),
        ],
    );
    writer.empty(
        "SIZE",
        &[
            ("Width", common.width.to_string()),
            ("Height", common.height.to_string()),
            ("Protect", common.size_protect.to_string()),
        ],
    );
    writer.empty("POSITION", &position_attributes(common));
    // [#9031] 바깥 여백은 0이어도 쓴다. 요소가 없으면 한컴 2024는 표에 141을 넣는다.
    let margin = common.margin;
    writer.empty(
        "OUTSIDEMARGIN",
        &padding_attributes(margin.left, margin.right, margin.top, margin.bottom),
    );
    writer.close("SHAPEOBJECT");
}

/// 한컴 2024는 `RENDERINGINFO` 가 없는 사각형을 만나면 본문 전체를 버린다. 회전·뒤집기가 있는
/// 사각형은 저장 전 검사가 막으므로 행렬은 `현재 크기 / 원래 크기` 배율뿐이다.
fn write_shape_component(writer: &mut XmlWriter, rectangle: &RectangleShape) {
    let shape = &rectangle.drawing.shape_attr;
    writer.open(
        "SHAPECOMPONENT",
        &[
            ("XPos", shape.offset_x.to_string()),
            ("YPos", shape.offset_y.to_string()),
            ("OriWidth", shape.original_width.to_string()),
            ("OriHeight", shape.original_height.to_string()),
            ("CurWidth", shape.current_width.to_string()),
            ("CurHeight", shape.current_height.to_string()),
        ],
    );
    writer.empty(
        "ROTATIONINFO",
        &[
            ("Angle", "0".into()),
            ("CenterX", (shape.current_width / 2).to_string()),
            ("CenterY", (shape.current_height / 2).to_string()),
        ],
    );
    let scale = |current: u32, original: u32| match original {
        0 => 1.0,
        _ => f64::from(current) / f64::from(original),
    };
    let matrices = [
        ("TRANSMATRIX", 1.0, 1.0),
        (
            "SCAMATRIX",
            scale(shape.current_width, shape.original_width),
            scale(shape.current_height, shape.original_height),
        ),
        ("ROTMATRIX", 1.0, 1.0),
    ];
    writer.open("RENDERINGINFO", &[]);
    for (name, x, y) in matrices {
        let elements = ["E1", "E2", "E3", "E4", "E5", "E6"]
            .into_iter()
            .zip([x, 0.0, 0.0, 0.0, y, 0.0])
            .map(|(key, value)| (key, format!("{value:.5}")))
            .collect::<Vec<_>>();
        writer.empty(name, &elements);
    }
    writer.close("RENDERINGINFO");
    writer.close("SHAPECOMPONENT");
}

fn write_line_shape(writer: &mut XmlWriter, rectangle: &RectangleShape) {
    let line = &rectangle.drawing.border_line;
    let mut attributes = vec![
        ("Width", line.width.to_string()),
        (
            "Style",
            names::line_type_name((line.attr & 0x3F) as u8)
                .unwrap_or("Solid")
                .into(),
        ),
        (
            "EndCap",
            if (line.attr >> 6) & 0x0F == 0 {
                "Round"
            } else {
                "Flat"
            }
            .into(),
        ),
        ("Alpha", line.alpha.to_string()),
    ];
    if line.color != 0 {
        attributes.push(("Color", line.color.to_string()));
    }
    match line.outline_style {
        1 => attributes.push(("OutlineStyle", "Outer".into())),
        2 => attributes.push(("OutlineStyle", "Inner".into())),
        _ => {}
    }
    writer.empty("LINESHAPE", &attributes);
}

fn write_table(writer: &mut XmlWriter, table: &Table, path: &str) -> Result<(), HmlExportError> {
    writer.open(
        "TABLE",
        &[
            ("RowCount", table.row_count.to_string()),
            ("ColCount", table.col_count.to_string()),
            ("CellSpacing", table.cell_spacing.to_string()),
            ("BorderFill", table.border_fill_id.to_string()),
            (
                "PageBreak",
                match table.page_break {
                    TablePageBreak::CellBreak => "Table",
                    TablePageBreak::RowBreak => "Cell",
                    TablePageBreak::None => "None",
                }
                .into(),
            ),
            ("RepeatHeader", table.repeat_header.to_string()),
        ],
    );
    write_shape_object(writer, &table.common, "Table");
    writer.empty(
        "INSIDEMARGIN",
        &padding_attributes(
            table.padding.left,
            table.padding.right,
            table.padding.top,
            table.padding.bottom,
        ),
    );
    if !table.zones.is_empty() {
        writer.open("CELLZONELIST", &[("Count", table.zones.len().to_string())]);
        for zone in &table.zones {
            writer.empty(
                "CELLZONE",
                &[
                    ("StartRowAddr", zone.start_row.to_string()),
                    ("StartColAddr", zone.start_col.to_string()),
                    ("EndRowAddr", zone.end_row.to_string()),
                    ("EndColAddr", zone.end_col.to_string()),
                    ("BorderFill", zone.border_fill_id.to_string()),
                ],
            );
        }
        writer.close("CELLZONELIST");
    }
    // [#2751] 실셀의 최대 행까지만 <ROW> 방출. 무검증 row_count가 과도하게 크면
    // 빈 <ROW>가 다수 방출되어 XML이 25배 이상 팽창하고 저장이 4.4초 지연된다.
    let row_end = table
        .cells
        .iter()
        .map(|c| c.row)
        .max()
        .map(|max_row| (max_row.saturating_add(1)).min(table.row_count))
        .unwrap_or(table.row_count);
    for row in 0..row_end {
        writer.open("ROW", &[]);
        for (cell_index, cell) in table
            .cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| cell.row == row)
        {
            write_cell(writer, cell, &format!("{path}/CELL[{cell_index}]"))?;
        }
        writer.close("ROW");
    }
    writer.close("TABLE");
    Ok(())
}

fn write_cell(writer: &mut XmlWriter, cell: &Cell, path: &str) -> Result<(), HmlExportError> {
    let mut attributes = vec![
        ("ColAddr", cell.col.to_string()),
        ("RowAddr", cell.row.to_string()),
        ("ColSpan", cell.col_span.to_string()),
        ("RowSpan", cell.row_span.to_string()),
        ("Width", cell.width.to_string()),
        ("Height", cell.height.to_string()),
        ("BorderFill", cell.border_fill_id.to_string()),
    ];
    if let Some(name) = &cell.field_name {
        attributes.push(("Name", name.clone()));
    }
    for (name, on) in [
        ("HasMargin", cell.apply_inner_margin),
        ("Header", cell.is_header),
        ("Protect", cell.cell_protect()),
        ("Editable", cell.editable_in_form()),
        ("Dirty", cell.dirty_flag),
    ] {
        attributes.push((name, on.to_string()));
    }
    writer.open("CELL", &attributes);
    writer.empty(
        "CELLMARGIN",
        &padding_attributes(
            cell.padding.left,
            cell.padding.right,
            cell.padding.top,
            cell.padding.bottom,
        ),
    );
    // [#3189] 종전엔 속성 없이 방출해 셀 세로 정렬이 저장 때마다 사라졌다.
    // 한컴 실물 HML 도 CELL/PARALIST 에 VertAlign 을 적어 넣는다.
    let mut attributes = list_attributes(cell.vertical_align, cell.text_direction);
    match cell.line_wrap {
        1 => attributes.push(("LineWrap", "Squeeze".into())),
        2 => attributes.push(("LineWrap", "Keep".into())),
        _ => {}
    }
    writer.open("PARALIST", &attributes);
    for (index, paragraph) in cell.paragraphs.iter().enumerate() {
        write_paragraph(writer, paragraph, None, &format!("{path}/P[{index}]"))?;
    }
    writer.close("PARALIST");
    writer.close("CELL");
    Ok(())
}

/// 칸과 글상자의 `PARALIST` 속성. 가로쓰기는 기본값이라 뺀다.
fn list_attributes(vertical: VerticalAlign, direction: u8) -> Vec<(&'static str, String)> {
    let mut attributes = vec![("VertAlign", cell_vert_align_name(vertical).to_string())];
    if direction != 0 {
        attributes.push(("TextDirection", direction.to_string()));
    }
    attributes
}

fn position_attributes(common: &CommonObjAttr) -> Vec<(&'static str, String)> {
    vec![
        ("HorzOffset", (common.horizontal_offset as i32).to_string()),
        ("VertOffset", (common.vertical_offset as i32).to_string()),
        ("TreatAsChar", common.treat_as_char.to_string()),
        ("FlowWithText", common.flow_with_text.to_string()),
        ("AllowOverlap", common.allow_overlap.to_string()),
        ("AffectLSpacing", common.affect_line_spacing.to_string()),
        (
            "HoldAnchorAndSO",
            (common.prevent_page_break != 0).to_string(),
        ),
        ("HorzRelTo", horz_rel_name(common.horz_rel_to).into()),
        ("VertRelTo", vert_rel_name(common.vert_rel_to).into()),
        ("HorzAlign", horz_align_name(common.horz_align).into()),
        ("VertAlign", vert_align_name(common.vert_align).into()),
    ]
}

fn padding_attributes(left: i16, right: i16, top: i16, bottom: i16) -> Vec<(&'static str, String)> {
    vec![
        ("Left", left.to_string()),
        ("Right", right.to_string()),
        ("Top", top.to_string()),
        ("Bottom", bottom.to_string()),
    ]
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

fn vert_rel_name(value: VertRelTo) -> &'static str {
    match value {
        VertRelTo::Page => "Page",
        VertRelTo::Para => "Para",
        VertRelTo::Paper => "Paper",
    }
}

fn vert_align_name(value: VertAlign) -> &'static str {
    match value {
        VertAlign::Center => "Center",
        VertAlign::Bottom => "Bottom",
        VertAlign::Inside => "Inside",
        VertAlign::Outside => "Outside",
        VertAlign::Top => "Top",
    }
}

/// [#3189] 셀 세로 정렬 이름. 개체 위치용 `vert_align_name`(VertAlign) 과 달리
/// 표 셀은 Top/Center/Bottom 세 값뿐이다.
fn cell_vert_align_name(value: VerticalAlign) -> &'static str {
    match value {
        VerticalAlign::Top => "Top",
        VerticalAlign::Center => "Center",
        VerticalAlign::Bottom => "Bottom",
    }
}

fn horz_rel_name(value: HorzRelTo) -> &'static str {
    match value {
        HorzRelTo::Page => "Page",
        HorzRelTo::Column => "Column",
        HorzRelTo::Para => "Para",
        HorzRelTo::Paper => "Paper",
    }
}

fn horz_align_name(value: HorzAlign) -> &'static str {
    match value {
        HorzAlign::Center => "Center",
        HorzAlign::Right => "Right",
        HorzAlign::Inside => "Inside",
        HorzAlign::Outside => "Outside",
        HorzAlign::Left => "Left",
    }
}

fn text_flow_name(value: TextFlow) -> &'static str {
    match value {
        TextFlow::BothSides => "BothSides",
        TextFlow::LeftOnly => "LeftOnly",
        TextFlow::RightOnly => "RightOnly",
        TextFlow::LargestOnly => "LargestOnly",
    }
}

fn text_wrap_name(value: TextWrap) -> &'static str {
    match value {
        TextWrap::Tight => "Tight",
        TextWrap::Through => "Through",
        TextWrap::TopAndBottom => "TopAndBottom",
        TextWrap::BehindText => "BehindText",
        TextWrap::InFrontOfText => "InFrontOfText",
        TextWrap::Square => "Square",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::table::Cell;

    /// row_count 행 중 실제 셀은 cell_rows 행만 덮는 표를 만든다 (행당 1셀, 1열).
    fn table_with_rows(row_count: u16, cell_rows: u16) -> Table {
        let mut table = Table {
            row_count,
            col_count: 1,
            ..Default::default()
        };
        table.cells = (0..cell_rows)
            .map(|row| Cell {
                row,
                col: 0,
                col_span: 1,
                row_span: 1,
                ..Default::default()
            })
            .collect();
        table
    }

    fn serialize_table_to_hml(table: &Table) -> String {
        let mut writer = XmlWriter::default();
        write_table(&mut writer, table, "/TABLE").expect("table should serialize");
        String::from_utf8(writer.finish()).expect("HML is UTF-8")
    }

    // [#2751 회귀] row_count 는 크게, 실셀은 적게: 방출되는 <ROW> 는 실셀 범위로
    // 제한되어야 한다. 종전에는 무검증 row_count 만큼 빈 <ROW> 9600개가 방출되어
    // XML 이 25배 팽창하고 저장이 4.4초 지연됐다. 이 결함은 되돌아가도 abort 없이
    // 조용히 통과하므로 방출 개수 자체를 고정한다.
    #[test]
    fn hml_table_row_emission_is_bounded_by_actual_cells() {
        let table = table_with_rows(10_000, 400);

        let xml = serialize_table_to_hml(&table);
        let row_count = xml.matches("<ROW").count();

        assert!(
            row_count <= 400,
            "실셀 범위를 넘는 <ROW> 가 방출됨: {row_count}"
        );
        assert_eq!(row_count, 400, "실셀이 있는 행은 전부 방출되어야 함");
    }

    // [#2751 회귀] row_count 와 실셀 범위가 일치하는 정상 표는 종전과 동일하게
    // row_count 만큼 <ROW> 를 방출해야 한다 — 과하게 잘라내지 않는다.
    #[test]
    fn normal_table_row_emission_unchanged() {
        let table = table_with_rows(400, 400);

        let xml = serialize_table_to_hml(&table);
        assert_eq!(
            xml.matches("<ROW").count(),
            400,
            "정상 표의 <ROW> 방출 개수가 달라짐"
        );

        // 셀이 하나도 없는 비정상 표도 종전 동작(row_count 만큼 방출)을 유지한다.
        let empty = table_with_rows(3, 0);
        assert_eq!(serialize_table_to_hml(&empty).matches("<ROW").count(), 3);
    }
}
