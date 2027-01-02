use crate::model::document::Document;
use crate::model::style::{
    border_width_mm_str, Alignment, BorderFill, CharShape, Fill, HeadType, LineSpacingType,
    NumberingHead, ParaShape, UnderlineType,
};
use crate::model::ColorRef;
use crate::parser::hml::names;
use crate::parser::HmlImportMetadata;

use super::error::{unsupported_ir, HmlExportError};
use super::implicit_equations::ImplicitEquationStyles;
use super::xml::XmlWriter;

const LANGUAGE_NAMES: [&str; 7] = [
    "Hangul", "Latin", "Hanja", "Japanese", "Other", "Symbol", "User",
];

pub(crate) fn write_head(
    writer: &mut XmlWriter,
    document: &Document,
    metadata: &HmlImportMetadata,
    implicit_equations: Option<&ImplicitEquationStyles>,
) -> Result<(), HmlExportError> {
    writer.open("HEAD", &[("SecCnt", document.sections.len().to_string())]);
    super::fragments::write_at_anchor(writer, metadata, "HEAD", 0);
    write_document_setting(writer, document);
    writer.open("MAPPINGTABLE", &[]);
    write_fonts(writer, document);
    write_border_fills(writer, document)?;
    write_char_shapes(writer, document, implicit_equations);
    write_tab_defs(writer, document);
    write_numberings(writer, document);
    write_bullets(writer, document);
    write_para_shapes(writer, document, implicit_equations);
    write_styles(writer, document);
    writer.close("MAPPINGTABLE");
    super::fragments::write_at_anchor(writer, metadata, "HEAD", 1);
    writer.close("HEAD");
    Ok(())
}

/// 문서의 시작 번호. 받은 적 없는 문서(모두 0)에는 쓰지 않는다.
fn write_document_setting(writer: &mut XmlWriter, document: &Document) {
    let properties = &document.doc_properties;
    let numbers = [
        ("Page", properties.page_start_num),
        ("Footnote", properties.footnote_start_num),
        ("Endnote", properties.endnote_start_num),
        ("Picture", properties.picture_start_num),
        ("Table", properties.table_start_num),
        ("Equation", properties.equation_start_num),
    ];
    if numbers.iter().all(|(_, number)| *number == 0) {
        return;
    }
    writer.open("DOCSETTING", &[]);
    writer.empty(
        "BEGINNUMBER",
        &numbers.map(|(name, number)| (name, number.to_string())),
    );
    writer.close("DOCSETTING");
}

fn write_fonts(writer: &mut XmlWriter, document: &Document) {
    writer.open("FACENAMELIST", &[]);
    for (language_index, fonts) in document.doc_info.font_faces.iter().enumerate().take(7) {
        let language = LANGUAGE_NAMES[language_index];
        writer.open(
            "FONTFACE",
            &[
                ("Count", fonts.len().to_string()),
                ("Lang", language.into()),
            ],
        );
        for (id, font) in fonts.iter().enumerate() {
            let mut attributes = vec![("Id", id.to_string()), ("Name", font.name.clone())];
            let font_type = match font.alt_type {
                1 => Some("ttf"),
                2 => Some("hft"),
                _ => None,
            };
            if let Some(font_type) = font_type {
                attributes.push(("Type", font_type.to_string()));
            }
            writer.empty("FONT", &attributes);
        }
        writer.close("FONTFACE");
    }
    writer.close("FACENAMELIST");
}

fn write_border_fills(writer: &mut XmlWriter, document: &Document) -> Result<(), HmlExportError> {
    writer.open(
        "BORDERFILLLIST",
        &[("Count", document.doc_info.border_fills.len().to_string())],
    );
    for (index, fill) in document.doc_info.border_fills.iter().enumerate() {
        writer.open("BORDERFILL", &border_fill_attributes(index + 1, fill));
        for (name, line) in [
            ("LEFTBORDER", fill.borders[0]),
            ("RIGHTBORDER", fill.borders[1]),
            ("TOPBORDER", fill.borders[2]),
            ("BOTTOMBORDER", fill.borders[3]),
        ] {
            let path =
                format!("/HWPML/HEAD/MAPPINGTABLE/BORDERFILLLIST/BORDERFILL[{index}]/{name}");
            write_border_line(
                writer,
                name,
                (line.line_type as u8, line.width, line.color),
                &path,
            )?;
        }
        if fill.diagonal != Default::default() {
            let line = fill.diagonal;
            let path =
                format!("/HWPML/HEAD/MAPPINGTABLE/BORDERFILLLIST/BORDERFILL[{index}]/DIAGONAL");
            write_border_line(
                writer,
                "DIAGONAL",
                (line.diagonal_type, line.width, line.color),
                &path,
            )?;
        }
        write_window_brush(writer, &fill.fill);
        writer.close("BORDERFILL");
    }
    writer.close("BORDERFILLLIST");
    Ok(())
}

fn write_border_line(
    writer: &mut XmlWriter,
    name: &str,
    (code, width, color): (u8, u8, ColorRef),
    path: &str,
) -> Result<(), HmlExportError> {
    let line_type = names::line_type_name(code).ok_or_else(|| {
        unsupported_ir(path, format!("HWPML에 이름이 없는 선 종류입니다: {code}"))
    })?;
    let mut attributes = vec![
        ("Type", line_type.to_string()),
        ("Width", format!("{}mm", border_width_mm_str(width))),
    ];
    if color != 0 {
        attributes.push(("Color", color.to_string()));
    }
    writer.empty(name, &attributes);
    Ok(())
}

/// 한컴처럼 대각선 속성을 쓰되 기본값은 뺀다.
fn border_fill_attributes(id: usize, fill: &BorderFill) -> Vec<(&'static str, String)> {
    let mut attributes = vec![("Id", id.to_string())];
    for (name, shift, mask) in [
        ("Slash", 2, 0x07),
        ("BackSlash", 5, 0x07),
        ("CounterSlash", 11, 0x01),
        ("CounterBackSlash", 12, 0x01),
    ] {
        let value = (fill.attr >> shift) & mask;
        if value != 0 {
            attributes.push((name, value.to_string()));
        }
    }
    if fill.three_d {
        attributes.push(("ThreeD", "true".to_string()));
    }
    if fill.break_cell_separate_line {
        attributes.push(("BreakCellSeparateLine", "1".to_string()));
    }
    attributes
}

/// 면 채우기. 테두리/배경과 그리기 개체가 같은 요소를 쓴다.
pub(super) fn write_window_brush(writer: &mut XmlWriter, fill: &Fill) {
    let Some(solid) = fill.solid else {
        return;
    };
    let mut attributes = vec![
        ("FaceColor", solid.background_color.to_string()),
        ("HatchColor", solid.pattern_color.to_string()),
        ("Alpha", fill.alpha.to_string()),
    ];
    if let Some(hatch) = names::hatch_style_name(solid.pattern_type) {
        attributes.push(("HatchStyle", hatch.to_string()));
    }
    writer.open("FILLBRUSH", &[]);
    writer.empty("WINDOWBRUSH", &attributes);
    writer.close("FILLBRUSH");
}

fn write_char_shapes(
    writer: &mut XmlWriter,
    document: &Document,
    implicit_equations: Option<&ImplicitEquationStyles>,
) {
    writer.open(
        "CHARSHAPELIST",
        &[("Count", document.doc_info.char_shapes.len().to_string())],
    );
    for (id, shape) in document.doc_info.char_shapes.iter().enumerate() {
        let mut attributes = vec![
            ("Id", id.to_string()),
            ("Height", shape.base_size.to_string()),
            ("BorderFillId", shape.border_fill_id.to_string()),
            ("TextColor", shape.text_color.to_string()),
            ("ShadeColor", shape.shade_color.to_string()),
        ];
        if shape.emphasis_dot != 0 {
            attributes.push(("SymMark", shape.emphasis_dot.to_string()));
        }
        for (on, name) in [
            (shape.use_font_space, "UseFontSpace"),
            (shape.kerning, "UseKerning"),
        ] {
            if on {
                attributes.push((name, "true".to_string()));
            }
        }
        writer.open("CHARSHAPE", &attributes);
        let implicit = implicit_equations.is_some_and(|styles| styles.char_shapes.contains(&id));
        write_language_array(writer, "FONTID", &shape.font_ids);
        if !implicit {
            write_language_array(writer, "RATIO", &shape.ratios);
        }
        write_language_array(writer, "CHARSPACING", &shape.spacings);
        if !implicit {
            write_language_array(writer, "RELSIZE", &shape.relative_sizes);
        }
        write_language_array(writer, "CHAROFFSET", &shape.char_offsets);
        // [#9031] HML reader 가 읽는 빈 자식 요소. 켜졌을 때만 방출한다.
        if shape.italic {
            writer.empty("ITALIC", &[]);
        }
        if shape.bold {
            writer.empty("BOLD", &[]);
        }
        write_char_decorations(writer, shape);
        for (on, name) in [
            (shape.emboss, "EMBOSS"),
            (shape.engrave, "ENGRAVE"),
            (shape.superscript, "SUPERSCRIPT"),
            (shape.subscript, "SUBSCRIPT"),
        ] {
            if on {
                writer.empty(name, &[]);
            }
        }
        writer.close("CHARSHAPE");
    }
    writer.close("CHARSHAPELIST");
}

fn write_char_decorations(writer: &mut XmlWriter, shape: &CharShape) {
    let position = match shape.underline_type {
        UnderlineType::None => None,
        UnderlineType::Bottom => Some("Bottom"),
        UnderlineType::Center => Some("Center"),
        UnderlineType::Top => Some("Top"),
    };
    for (name, position, line, color) in [
        (
            "UNDERLINE",
            position,
            shape.underline_shape,
            shape.underline_color,
        ),
        (
            "STRIKEOUT",
            shape.strikethrough.then_some("Continuous"),
            shape.strike_shape,
            shape.strike_color,
        ),
    ] {
        if let Some(position) = position {
            writer.empty(
                name,
                &[
                    ("Type", position.to_string()),
                    (
                        "Shape",
                        names::line_type_name(line + 1).unwrap_or("Solid").into(),
                    ),
                    ("Color", color.to_string()),
                ],
            );
        }
    }
    if let Some(outline) =
        names::outline_type_name(shape.outline_type).filter(|name| *name != "None")
    {
        writer.empty("OUTLINE", &[("Type", outline.into())]);
    }
    if shape.shadow_type != 0 {
        writer.empty(
            "SHADOW",
            &[
                (
                    "Type",
                    if shape.shadow_type == 1 {
                        "Drop"
                    } else {
                        "Cont"
                    }
                    .into(),
                ),
                ("Color", shape.shadow_color.to_string()),
                ("OffsetX", shape.shadow_offset_x.to_string()),
                ("OffsetY", shape.shadow_offset_y.to_string()),
            ],
        );
    }
}

fn write_language_array<T: ToString>(writer: &mut XmlWriter, name: &str, values: &[T; 7]) {
    let attributes = LANGUAGE_NAMES
        .iter()
        .zip(values)
        .map(|(language, value)| (*language, value.to_string()))
        .collect::<Vec<_>>();
    writer.empty(name, &attributes);
}

fn write_tab_defs(writer: &mut XmlWriter, document: &Document) {
    writer.open(
        "TABDEFLIST",
        &[("Count", document.doc_info.tab_defs.len().to_string())],
    );
    for (id, tab_def) in document.doc_info.tab_defs.iter().enumerate() {
        writer.open(
            "TABDEF",
            &[
                ("Id", id.to_string()),
                ("AutoTabLeft", tab_def.auto_tab_left.to_string()),
                ("AutoTabRight", tab_def.auto_tab_right.to_string()),
            ],
        );
        for tab in &tab_def.tabs {
            writer.empty(
                "TABITEM",
                &[
                    ("Pos", tab.position.to_string()),
                    (
                        "Type",
                        names::tab_type_name(tab.tab_type).unwrap_or("Left").into(),
                    ),
                    (
                        "Leader",
                        names::line_type_name(tab.fill_type)
                            .unwrap_or("None")
                            .into(),
                    ),
                ],
            );
        }
        writer.close("TABDEF");
    }
    writer.close("TABDEFLIST");
}

fn write_numberings(writer: &mut XmlWriter, document: &Document) {
    let numberings = &document.doc_info.numberings;
    if numberings.is_empty() {
        return;
    }
    writer.open("NUMBERINGLIST", &[("Count", numberings.len().to_string())]);
    for (index, numbering) in numberings.iter().enumerate() {
        writer.open(
            "NUMBERING",
            &[
                ("Id", (index + 1).to_string()),
                ("Start", numbering.start_number.to_string()),
            ],
        );
        for (level, head) in numbering.heads.iter().enumerate() {
            let start = numbering.level_start_numbers[level];
            let format = &numbering.level_formats[level];
            // 원본에 없던 수준(옛 문서의 8~10수준)은 만들지 않는다.
            if is_unset_head(head) && start == 0 && format.is_empty() {
                continue;
            }
            let mut attributes = vec![
                ("Level", (level + 1).to_string()),
                ("Start", start.to_string()),
                (
                    "NumFormat",
                    names::number_format_name(head.number_format)
                        .unwrap_or("Digit")
                        .into(),
                ),
            ];
            attributes.extend(para_head_attributes(head));
            writer.open("PARAHEAD", &attributes);
            writer.text(format);
            writer.close("PARAHEAD");
        }
        writer.close("NUMBERING");
    }
    writer.close("NUMBERINGLIST");
}

fn is_unset_head(head: &NumberingHead) -> bool {
    (
        head.attr,
        head.width_adjust,
        head.text_distance,
        head.char_shape_id,
    ) == (0, 0, 0, 0)
}

fn write_bullets(writer: &mut XmlWriter, document: &Document) {
    let bullets = &document.doc_info.bullets;
    if bullets.is_empty() {
        return;
    }
    writer.open("BULLETLIST", &[("Count", bullets.len().to_string())]);
    for (index, bullet) in bullets.iter().enumerate() {
        let mut attributes = vec![("Id", (index + 1).to_string())];
        if bullet.bullet_char != '\0' {
            attributes.push(("Char", bullet.bullet_char.to_string()));
        }
        writer.open("BULLET", &attributes);
        let head = NumberingHead {
            attr: bullet.attr,
            width_adjust: bullet.width_adjust,
            text_distance: bullet.text_distance,
            char_shape_id: bullet.char_shape_id,
            number_format: 0,
        };
        writer.empty("PARAHEAD", &para_head_attributes(&head));
        writer.close("BULLET");
    }
    writer.close("BULLETLIST");
}

fn para_head_attributes(head: &NumberingHead) -> Vec<(&'static str, String)> {
    let mut attributes = vec![
        (
            "Alignment",
            names::head_align_name((head.attr & 0x03) as u8)
                .unwrap_or("Left")
                .into(),
        ),
        ("UseInstWidth", (head.attr & (1 << 2) != 0).to_string()),
        ("AutoIndent", (head.attr & (1 << 3) != 0).to_string()),
        ("WidthAdjust", head.width_adjust.to_string()),
        (
            "TextOffsetType",
            if head.attr & (1 << 4) == 0 {
                "percent"
            } else {
                "hwpunit"
            }
            .into(),
        ),
        ("TextOffset", head.text_distance.to_string()),
    ];
    if head.char_shape_id != u32::MAX {
        attributes.push(("CharShape", head.char_shape_id.to_string()));
    }
    attributes
}

fn write_para_shapes(
    writer: &mut XmlWriter,
    document: &Document,
    implicit_equations: Option<&ImplicitEquationStyles>,
) {
    writer.open(
        "PARASHAPELIST",
        &[("Count", document.doc_info.para_shapes.len().to_string())],
    );
    for (id, shape) in document.doc_info.para_shapes.iter().enumerate() {
        let implicit = implicit_equations.is_some_and(|styles| styles.para_shapes.contains(&id));
        write_para_shape(writer, id, shape, implicit);
    }
    writer.close("PARASHAPELIST");
}

fn write_para_shape(writer: &mut XmlWriter, id: usize, shape: &ParaShape, implicit: bool) {
    let mut attributes = vec![
        ("Id", id.to_string()),
        ("Align", alignment_name(shape.alignment).into()),
        ("TabDef", shape.tab_def_id.to_string()),
        ("Level", shape.para_level.to_string()),
    ];
    let heading = match shape.head_type {
        HeadType::None => None,
        HeadType::Outline => Some("Outline"),
        HeadType::Number => Some("Number"),
        HeadType::Bullet => Some("Bullet"),
    };
    if let Some(heading) = heading {
        attributes.push(("HeadingType", heading.into()));
    }
    if shape.numbering_id != 0 {
        attributes.push(("Heading", shape.numbering_id.to_string()));
    }
    attributes.extend(para_break_attributes(shape));
    writer.open("PARASHAPE", &attributes);
    if !implicit {
        writer.empty(
            "PARAMARGIN",
            &[
                ("Left", shape.margin_left.to_string()),
                ("Right", shape.margin_right.to_string()),
                ("Indent", shape.indent.to_string()),
                ("Prev", shape.spacing_before.to_string()),
                ("Next", shape.spacing_after.to_string()),
                ("LineSpacing", shape.line_spacing.to_string()),
                (
                    "LineSpacingType",
                    line_spacing_name(shape.line_spacing_type).into(),
                ),
            ],
        );
    }
    let mut border = vec![("BorderFill", shape.border_fill_id.to_string())];
    for (name, spacing) in ["OffsetLeft", "OffsetRight", "OffsetTop", "OffsetBottom"]
        .into_iter()
        .zip(shape.border_spacing)
    {
        if spacing != 0 {
            border.push((name, spacing.to_string()));
        }
    }
    for (name, bit) in [("Connect", 28), ("IgnoreMargin", 29)] {
        if shape.attr1 & (1 << bit) != 0 {
            border.push((name, "true".to_string()));
        }
    }
    writer.empty("PARABORDER", &border);
    writer.close("PARASHAPE");
}

/// [#9031] HML reader 가 문단 모양 속성1·2 로 읽는 줄 나눔·문단 보호 속성.
/// 기본값(모두 0)이면 방출하지 않아 종전 저장 결과를 바꾸지 않는다.
fn para_break_attributes(shape: &ParaShape) -> Vec<(&'static str, String)> {
    let mut attributes = Vec::new();
    match (shape.attr1 >> 5) & 0x03 {
        1 => attributes.push(("BreakLatinWord", "Hyphenation".to_string())),
        2 => attributes.push(("BreakLatinWord", "BreakWord".to_string())),
        _ => {}
    }
    if shape.attr1 & (1 << 7) != 0 {
        attributes.push(("BreakNonLatinWord", "true".to_string()));
    }
    let condense = (shape.attr1 >> 9) & 0x7f;
    if condense != 0 {
        attributes.push(("Condense", condense.to_string()));
    }
    if let Some(vertical) = names::para_vertical_name(((shape.attr1 >> 20) & 0x03) as u8)
        .filter(|_| shape.attr1 & (3 << 20) != 0)
    {
        attributes.push(("VerAlign", vertical.to_string()));
    }
    for (name, attr, bit) in [
        ("SnapToGrid", shape.attr1, 8),
        ("WidowOrphan", shape.attr1, 16),
        ("KeepWithNext", shape.attr1, 17),
        ("KeepLines", shape.attr1, 18),
        ("PageBreakBefore", shape.attr1, 19),
        ("FontLineHeight", shape.attr1, 22),
        ("AutoSpaceEAsianEng", shape.attr2, 4),
        ("AutoSpaceEAsianNum", shape.attr2, 5),
    ] {
        if attr & (1 << bit) != 0 {
            attributes.push((name, "true".to_string()));
        }
    }
    match shape.attr2 & crate::model::style::PARA_ATTR2_LINE_WRAP_MASK {
        1 => attributes.push(("LineWrap", "Squeeze".to_string())),
        2 => attributes.push(("LineWrap", "Keep".to_string())),
        _ => {}
    }
    attributes
}

fn write_styles(writer: &mut XmlWriter, document: &Document) {
    writer.open(
        "STYLELIST",
        &[("Count", document.doc_info.styles.len().to_string())],
    );
    for (id, style) in document.doc_info.styles.iter().enumerate() {
        writer.empty(
            "STYLE",
            &[
                ("Id", id.to_string()),
                ("Name", style.local_name.clone()),
                ("EngName", style.english_name.clone()),
                (
                    "Type",
                    if style.style_type == 1 {
                        "Char"
                    } else {
                        "Para"
                    }
                    .into(),
                ),
                ("NextStyle", style.next_style_id.to_string()),
                ("LangId", style.lang_id.to_string()),
                ("ParaShape", style.para_shape_id.to_string()),
                ("CharShape", style.char_shape_id.to_string()),
            ],
        );
    }
    writer.close("STYLELIST");
}

fn alignment_name(value: Alignment) -> &'static str {
    match value {
        Alignment::Left => "Left",
        Alignment::Right => "Right",
        Alignment::Center => "Center",
        Alignment::Distribute => "Distribute",
        Alignment::Split => "DistributeSpace",
        Alignment::Justify => "Justify",
    }
}

fn line_spacing_name(value: LineSpacingType) -> &'static str {
    match value {
        LineSpacingType::Fixed => "Fixed",
        LineSpacingType::SpaceOnly => "BetweenLines",
        LineSpacingType::Minimum => "AtLeast",
        LineSpacingType::Percent => "Percent",
    }
}
