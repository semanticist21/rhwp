//! HWPML 2.91 테두리·대각선·면 채우기·개체 선과 글자 모양의 선·그림자.
//!
//! 이름과 코드의 짝은 한컴 2024(13.0.0.4132)에 HWPX를 열어 `HWPML2X` 로 저장한 결과다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::style::{BorderLineType, FillType, UnderlineType};
use rhwp::parser::hml::HmlWarningCode;

const LINE_TYPES: [(&str, BorderLineType); 17] = [
    ("None", BorderLineType::None),
    ("Solid", BorderLineType::Solid),
    ("Dash", BorderLineType::Dash),
    ("Dot", BorderLineType::Dot),
    ("DashDot", BorderLineType::DashDot),
    ("DashDotDot", BorderLineType::DashDotDot),
    ("LongDash", BorderLineType::LongDash),
    ("Circle", BorderLineType::Circle),
    ("DoubleSlim", BorderLineType::Double),
    ("SlimThick", BorderLineType::ThinThickDouble),
    ("ThickSlim", BorderLineType::ThickThinDouble),
    ("SlimThickSlim", BorderLineType::ThinThickThinTriple),
    ("Wave", BorderLineType::Wave),
    ("Thick3D", BorderLineType::Thick3D),
    ("ThickRev3D", BorderLineType::Thick3DReverse),
    ("3D", BorderLineType::Thin3D),
    ("Rev3D", BorderLineType::Thin3DReverse),
];

fn open(head: &str, body: &str) -> DocumentCore {
    DocumentCore::from_bytes(
        format!(
            r#"<HWPML Version="2.91"><HEAD><MAPPINGTABLE>{head}</MAPPINGTABLE></HEAD><BODY><SECTION Id="0"><P><TEXT>{body}<CHAR>글</CHAR></TEXT></P></SECTION></BODY><TAIL/></HWPML>"#
        )
        .as_bytes(),
    )
    .expect("HML 열기")
}

fn border_fills(items: &[String]) -> String {
    let items = items
        .iter()
        .enumerate()
        .map(|(index, item)| {
            item.replacen(
                "<BORDERFILL",
                &format!("<BORDERFILL Id=\"{}\"", index + 1),
                1,
            )
        })
        .collect::<String>();
    format!("<BORDERFILLLIST>{items}</BORDERFILLLIST>")
}

fn char_shapes(items: &[&str]) -> String {
    let items = items
        .iter()
        .enumerate()
        .map(|(index, item)| format!(r#"<CHARSHAPE Id="{index}" Height="1000">{item}</CHARSHAPE>"#))
        .collect::<String>();
    format!("<CHARSHAPELIST>{items}</CHARSHAPELIST>")
}

fn rectangle(drawing: &str) -> String {
    format!(
        r#"<RECTANGLE X0="0" X1="900" X2="900" X3="0" Y0="0" Y1="0" Y2="900" Y3="900"><SHAPEOBJECT><SIZE Width="900" Height="900"/></SHAPEOBJECT><DRAWINGOBJECT><SHAPECOMPONENT OriWidth="900" OriHeight="900" CurWidth="900" CurHeight="900"/>{drawing}</DRAWINGOBJECT></RECTANGLE>"#
    )
}

/// 경고가 없고, 저장한 HML을 다시 열었을 때 모양 표와 구역이 그대로인지 본다.
fn assert_round_trip(core: &DocumentCore) {
    let warnings = &core.hml_metadata().unwrap().warnings;
    assert!(warnings.is_empty(), "{warnings:?}");
    let saved = core.export_hml_native().expect("HML 저장");
    let reopened = DocumentCore::from_bytes(&saved).expect("저장본 열기");
    let json = |core: &DocumentCore| {
        let document = core.document();
        serde_json::to_value((
            &document.doc_info.border_fills,
            &document.doc_info.char_shapes,
            &document.sections[0].paragraphs,
        ))
        .unwrap()
    };
    assert_eq!(
        json(&reopened),
        json(core),
        "{}",
        String::from_utf8_lossy(&saved)
    );
}

fn unsupported_attributes(core: &DocumentCore) -> Vec<&str> {
    core.hml_metadata()
        .unwrap()
        .warnings
        .iter()
        .filter(|warning| warning.code == HmlWarningCode::UnsupportedAttribute)
        .map(|warning| warning.xml_path.rsplit('/').next().unwrap())
        .collect()
}

#[test]
fn every_named_border_line_round_trips() {
    let core = open(
        &border_fills(
            &LINE_TYPES
                .iter()
                .map(|(name, _)| {
                    format!(
                        r#"<BORDERFILL Slash="0" BackSlash="0" CenterLine="0" CrookedSlash="0" Shadow="false"><LEFTBORDER Type="{name}" Width="0.4mm" Color="255"/><RIGHTBORDER Type="{name}" Width="0.1mm"/><TOPBORDER Type="{name}" Width="0.1mm"/><BOTTOMBORDER Type="{name}" Width="5mm"/><DIAGONAL Type="Solid" Width="0.1mm"/></BORDERFILL>"#
                    )
                })
                .collect::<Vec<_>>(),
        ),
        "",
    );
    for ((name, line_type), fill) in LINE_TYPES
        .iter()
        .zip(&core.document().doc_info.border_fills)
    {
        for border in fill.borders {
            assert_eq!(border.line_type, *line_type, "{name}");
        }
        assert_eq!((fill.borders[0].color, fill.borders[0].width), (255, 6));
    }
    assert_round_trip(&core);
}

#[test]
fn diagonals_and_window_brushes_round_trip() {
    let core = open(
        &border_fills(&[
            // 한컴은 면색이 없는 테두리에도 이 요소를 쓴다.
            r#"<BORDERFILL Slash="3" BackSlash="6"><DIAGONAL Type="Dash" Width="0.4mm" Color="255"/><FILLBRUSH><WINDOWBRUSH Alpha="0" FaceColor="4294967295" HatchColor="10066329"/></FILLBRUSH></BORDERFILL>"#.to_string(),
            r#"<BORDERFILL CounterSlash="1" CounterBackSlash="1" ThreeD="true" BreakCellSeparateLine="1"><FILLBRUSH><WINDOWBRUSH Alpha="0" FaceColor="33023" HatchColor="16744448" HatchStyle="Slash"/></FILLBRUSH></BORDERFILL>"#.to_string(),
        ]),
        "",
    );
    let [lines, hatch] = core.document().doc_info.border_fills.as_slice() else {
        panic!("테두리 둘");
    };
    assert_eq!(lines.attr, 3 << 2 | 6 << 5);
    assert_eq!(
        (
            lines.diagonal.diagonal_type,
            lines.diagonal.width,
            lines.diagonal.color
        ),
        (2, 6, 255)
    );
    assert_eq!(lines.fill.fill_type, FillType::None);
    assert_eq!(hatch.attr, 1 | 1 << 11 | 1 << 12);
    assert!(hatch.three_d && hatch.break_cell_separate_line);
    assert_eq!(hatch.fill.fill_type, FillType::Solid);
    let solid = hatch.fill.solid.expect("면 채우기");
    assert_eq!((solid.background_color, solid.pattern_type), (33023, 2));
    assert_round_trip(&core);
}

#[test]
fn rectangle_line_and_hatch_round_trip() {
    let core = open(
        "",
        &rectangle(
            r#"<LINESHAPE Alpha="128" Color="7876503" EndCap="Round" OutlineStyle="Inner" Style="Dot" Width="283"/><FILLBRUSH><WINDOWBRUSH Alpha="20" FaceColor="255" HatchColor="0" HatchStyle="Cross"/></FILLBRUSH><SHADOW Alpha="0" Color="11711154" OffsetX="0" OffsetY="0" Type="0"/>"#,
        ),
    );
    let Some(Control::Shape(shape)) = core.document().sections[0].paragraphs[0].controls.first()
    else {
        panic!("사각형");
    };
    let drawing = shape.drawing().expect("그리기 개체");
    let line = &drawing.border_line;
    assert_eq!(
        (
            line.attr,
            line.width,
            line.color,
            line.outline_style,
            line.alpha
        ),
        (3, 283, 7_876_503, 2, 128)
    );
    assert_eq!(drawing.fill.solid.unwrap().pattern_type, 4);
    assert_round_trip(&core);
}

#[test]
fn character_lines_outline_and_shadow_round_trip() {
    let core = open(
        &char_shapes(&[
            r#"<UNDERLINE Color="255" Shape="Wave" Type="Bottom"/>"#,
            r#"<UNDERLINE Color="65280" Shape="Dot" Type="Top"/><STRIKEOUT Color="16711680" Shape="DoubleSlim" Type="Continuous"/>"#,
            r#"<UNDERLINE Color="0" Shape="Solid" Type="Center"/><OUTLINE Type="DashDot"/>"#,
            r#"<SHADOW Color="3351057" OffsetX="7" OffsetY="-5" Type="Cont"/>"#,
            r#"<UNDERLINE Color="255" Shape="3D" Type="Bottom"/><STRIKEOUT Color="0" Shape="3D" Type="Continuous"/>"#,
        ]),
        "",
    );
    let shapes = &core.document().doc_info.char_shapes;
    let underline = |index: usize| {
        (
            shapes[index].underline_type,
            shapes[index].underline_shape,
            shapes[index].underline_color,
        )
    };
    assert_eq!(underline(0), (UnderlineType::Bottom, 11, 255));
    assert_eq!(underline(1), (UnderlineType::Top, 2, 65280));
    assert_eq!(
        (
            shapes[1].strikethrough,
            shapes[1].strike_shape,
            shapes[1].strike_color
        ),
        (true, 7, 16_711_680)
    );
    assert_eq!(underline(2), (UnderlineType::Center, 0, 0));
    assert_eq!(shapes[2].outline_type, 4);
    assert_eq!(
        (
            shapes[3].shadow_type,
            shapes[3].shadow_color,
            shapes[3].shadow_offset_x,
            shapes[3].shadow_offset_y
        ),
        (2, 3_351_057, 7, -5)
    );
    // 한컴은 꺼진 선을 3D 로 적는다.
    assert_eq!(underline(4), (UnderlineType::None, 0, 0));
    assert!(!shapes[4].strikethrough);
    assert_round_trip(&core);
}

#[test]
fn emphasis_kerning_and_font_space_round_trip() {
    let core = open(
        r#"<CHARSHAPELIST><CHARSHAPE Id="0" Height="1000" SymMark="2" UseFontSpace="true" UseKerning="true"/></CHARSHAPELIST>"#,
        "",
    );
    let shape = &core.document().doc_info.char_shapes[0];
    assert_eq!(
        (shape.emphasis_dot, shape.use_font_space, shape.kerning),
        (2, true, true)
    );
    assert_round_trip(&core);
}

#[test]
fn values_without_a_mapping_warn_and_block_saving() {
    for (head, body, element) in [
        (
            border_fills(&[r#"<BORDERFILL CenterLine="1"/>"#.to_string()]),
            String::new(),
            "BORDERFILL",
        ),
        (
            char_shapes(&[r#"<UNDERLINE Shape="Thick3D" Type="Bottom"/>"#]),
            String::new(),
            "UNDERLINE",
        ),
        (
            char_shapes(&[r#"<OUTLINE Type="LongDash"/>"#]),
            String::new(),
            "OUTLINE",
        ),
        (
            String::new(),
            rectangle(r#"<LINESHAPE HeadStyle="Arrow" Style="Solid" Width="33"/>"#),
            "LINESHAPE",
        ),
        (
            String::new(),
            rectangle(r#"<SHADOW Type="Drop"/>"#),
            "SHADOW",
        ),
    ] {
        let core = open(&head, &body);
        assert_eq!(unsupported_attributes(&core), [element]);
        assert!(core.export_hml_native().is_err(), "{element}");
    }
    let core = open(
        &border_fills(&[
            r#"<BORDERFILL><FILLBRUSH><GRADATION Type="Linear"><COLOR Value="0"/></GRADATION></FILLBRUSH></BORDERFILL>"#.to_string(),
        ]),
        "",
    );
    assert!(core
        .hml_metadata()
        .unwrap()
        .warnings
        .iter()
        .any(|warning| warning.xml_path.ends_with("/FILLBRUSH/GRADATION")));
}

/// 한컴 2024는 `RENDERINGINFO` 가 없는 사각형을 만나면 본문을 모두 버린다. 기대 행렬은 한컴이
/// 같은 크기의 사각형에 쓴 값이다.
#[test]
fn rectangle_writes_the_matrices_and_margin_hancom_reads() {
    let core = open(
        "",
        r#"<RECTANGLE X0="0" X1="11235" X2="11235" X3="0" Y0="0" Y1="0" Y2="4345" Y3="4345"><SHAPEOBJECT><SIZE Width="8504" Height="5669"/><OUTSIDEMARGIN Left="1" Right="2" Top="3" Bottom="4"/></SHAPEOBJECT><DRAWINGOBJECT><SHAPECOMPONENT OriWidth="11235" OriHeight="4345" CurWidth="8504" CurHeight="5669" HorzFlip="false" VertFlip="false"><ROTATIONINFO Angle="0" CenterX="4252" CenterY="2834"/></SHAPECOMPONENT><LINESHAPE Style="Solid" Width="33"/></DRAWINGOBJECT></RECTANGLE>"#,
    );
    assert_round_trip(&core);
    let saved = String::from_utf8(core.export_hml_native().unwrap()).unwrap();
    for expected in [
        r#"<ROTATIONINFO Angle="0" CenterX="4252" CenterY="2834"/>"#,
        r#"<SCAMATRIX E1="0.75692" E2="0.00000" E3="0.00000" E4="0.00000" E5="1.30472" E6="0.00000"/>"#,
        r#"<OUTSIDEMARGIN Left="1" Right="2" Top="3" Bottom="4"/>"#,
    ] {
        assert!(saved.contains(expected), "{expected}\n{saved}");
    }
}

#[test]
fn rotated_or_flipped_rectangle_warns_and_blocks_saving() {
    let rotated = rectangle(r#"<LINESHAPE Style="Solid" Width="33"/>"#).replace(
        r#"CurHeight="900"/>"#,
        r#"CurHeight="900" HorzFlip="true"><ROTATIONINFO Angle="30"/></SHAPECOMPONENT>"#,
    );
    let core = open("", &rotated);
    assert_eq!(
        unsupported_attributes(&core),
        ["SHAPECOMPONENT", "ROTATIONINFO"]
    );
    assert!(core.export_hml_native().is_err());
}

/// 바깥 여백 0도 쓴다. 요소가 없으면 한컴 2024는 표에 141을 넣는다.
#[test]
fn zero_table_margin_is_written() {
    let core = open(
        "",
        r#"<TABLE ColCount="1" RowCount="1"><SHAPEOBJECT><OUTSIDEMARGIN Left="0" Right="0" Top="0" Bottom="0"/></SHAPEOBJECT><ROW><CELL ColAddr="0" RowAddr="0" ColSpan="1" RowSpan="1" Width="900" Height="900"><PARALIST><P><TEXT><CHAR>칸</CHAR></TEXT></P></PARALIST></CELL></ROW></TABLE>"#,
    );
    let saved = String::from_utf8(core.export_hml_native().unwrap()).unwrap();
    assert!(saved.contains(r#"<OUTSIDEMARGIN Left="0" Right="0" Top="0" Bottom="0"/>"#));
}
