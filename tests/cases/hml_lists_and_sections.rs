//! HWPML 의 번호·글머리표·탭·문단 선택 사항·구역 속성·표 나눔·글상자 정렬.
//!
//! `tests/fixtures/hml/options_*.hwpx` 는 이 시험을 위해 기본값이 아닌 값을 채워 만든 문서이고,
//! 같은 이름의 `.hml` 은 한컴 2024(13.0.0.4132)가 그 문서를 `HWPML2X` 로 옮긴 결과다(인코딩만 UTF-8로 바꿨다). 두 파일을
//! 같은 모델로 읽어야 한다. 속성을 뺀 HML의 기대값도 한컴이 그 HML을 다시 저장한 값이다.
#![cfg(not(target_arch = "wasm32"))]

use std::path::PathBuf;

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::document::Document;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::shape::{ShapeObject, TextWrap};
use rhwp::model::style::HeadType;
use rhwp::model::table::{Table, TablePageBreak, VerticalAlign};
use serde_json::{json, Value};

const OPTIONS: [&str; 3] = ["options_0", "options_1", "options_2"];

fn fixture(name: &str) -> DocumentCore {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/hml")
        .join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    DocumentCore::from_bytes(&bytes).unwrap_or_else(|e| panic!("{name}: {e:?}"))
}

fn open(head: &str, body: &str) -> DocumentCore {
    DocumentCore::from_bytes(
        format!(
            r#"<HWPML Version="2.91"><HEAD>{head}</HEAD><BODY><SECTION Id="0">{body}</SECTION></BODY><TAIL/></HWPML>"#
        )
        .as_bytes(),
    )
    .expect("HML 열기")
}

fn warnings(core: &DocumentCore) -> Vec<String> {
    let metadata = core.hml_metadata().unwrap();
    metadata
        .warnings
        .iter()
        // 원문을 간직했다가 그대로 저장하는 요소(`SCRIPTCODE` 등)는 잃는 것이 아니다.
        .filter(|warning| !warning.preserved)
        .map(|warning| format!("{} {}", warning.xml_path, warning.message))
        .collect()
}

fn save_and_reopen(core: &DocumentCore) -> (String, DocumentCore) {
    let saved = core.export_hml_native().expect("HML 저장");
    let reopened = DocumentCore::from_bytes(&saved).expect("저장본 열기");
    (String::from_utf8(saved).unwrap(), reopened)
}

fn numbering_view(doc: &Document, id: u16) -> Value {
    let Some(numbering) = doc.doc_info.numberings.get(usize::from(id).wrapping_sub(1)) else {
        return Value::Null;
    };
    json!([
        numbering.start_number,
        numbering.level_start_numbers,
        numbering.level_formats,
        numbering.heads
    ])
}

/// 문단이 가리키는 정의까지 풀어 본 문단 모양. 한컴이 옮기며 번호를 다시 매긴 것은 비교하지 않는다.
fn paragraph_view(doc: &Document, paragraph: &Paragraph) -> Value {
    let shape = &doc.doc_info.para_shapes[usize::from(paragraph.para_shape_id)];
    let list = match shape.head_type {
        HeadType::Number => numbering_view(doc, shape.numbering_id),
        HeadType::Bullet => {
            let bullet = &doc.doc_info.bullets[usize::from(shape.numbering_id) - 1];
            json!([
                bullet.bullet_char,
                bullet.attr,
                bullet.width_adjust,
                bullet.text_distance,
                bullet.char_shape_id
            ])
        }
        _ => Value::Null,
    };
    let tabs = &doc.doc_info.tab_defs[usize::from(shape.tab_def_id)];
    json!({
        "text": paragraph.text,
        "head": shape.head_type,
        "level": shape.para_level,
        "list": list,
        "attr1": shape.attr1,
        "attr2": shape.attr2,
        "align": shape.alignment,
        "margin": [shape.margin_left, shape.margin_right, shape.indent],
        "spacing": [shape.spacing_before, shape.spacing_after, shape.line_spacing],
        "border": shape.border_spacing,
        "tabs": [tabs.auto_tab_left, tabs.auto_tab_right],
        "items": tabs.tabs,
    })
}

fn section_view(doc: &Document) -> Value {
    let section = &doc.sections[0].section_def;
    let page = &section.page_def;
    let properties = &doc.doc_properties;
    json!({
        "flags": section.flags,
        "hide": [
            section.hide_header,
            section.hide_footer,
            section.hide_master_page,
            section.hide_border,
            section.hide_fill,
            section.hide_empty_line,
            section.first_page_border,
            section.first_page_fill
        ],
        "spacing": [
            i64::from(section.column_spacing),
            i64::from(section.default_tab_spacing),
            i64::from(section.line_grid),
            i64::from(section.char_grid)
        ],
        "numbers": [
            section.page_num,
            u16::from(section.page_num_type),
            section.picture_num,
            section.table_num,
            section.equation_num
        ],
        "begin": [
            properties.page_start_num,
            properties.footnote_start_num,
            properties.endnote_start_num,
            properties.picture_start_num,
            properties.table_start_num,
            properties.equation_start_num
        ],
        "direction": [section.text_direction, u8::from(section.vertical_header)],
        "outline": numbering_view(doc, section.outline_numbering_id),
        "page": page,
        "border": [section.page_border_fill],
        "borders": section.extra_page_border_fills,
    })
}

fn first_table(doc: &Document) -> &Table {
    doc.sections[0]
        .paragraphs
        .iter()
        .flat_map(|paragraph| &paragraph.controls)
        .find_map(|control| match control {
            Control::Table(table) => Some(table.as_ref()),
            _ => None,
        })
        .expect("표")
}

fn table_view(doc: &Document) -> Value {
    let table = first_table(doc);
    let cells = table
        .cells
        .iter()
        .map(|cell| {
            json!([
                cell.is_header,
                cell.apply_inner_margin,
                cell.cell_protect(),
                cell.editable_in_form(),
                cell.dirty_flag,
                cell.field_name,
                cell.text_direction,
                cell.line_wrap,
                cell.vertical_align
            ])
        })
        .collect::<Vec<_>>();
    json!([
        table.page_break,
        table.repeat_header,
        table.zones,
        table.common.text_wrap,
        // 한컴은 어울림일 때만 `TextFlow` 를 쓴다.
        (table.common.text_wrap == TextWrap::Square).then_some(table.common.text_flow),
        cells
    ])
}

fn document_view(core: &DocumentCore) -> Value {
    let doc = core.document();
    let paragraphs = doc.sections[0]
        .paragraphs
        .iter()
        .map(|paragraph| paragraph_view(doc, paragraph))
        .collect::<Vec<_>>();
    json!({
        "section": section_view(doc),
        "table": table_view(doc),
        "paragraphs": paragraphs,
    })
}

fn assert_same_view(actual: &Value, expected: &Value, name: &str) {
    for key in ["section", "table"] {
        assert_eq!(actual[key], expected[key], "{name} {key}");
    }
    let (actual, expected) = (
        actual["paragraphs"].as_array().unwrap(),
        expected["paragraphs"].as_array().unwrap(),
    );
    assert_eq!(actual.len(), expected.len(), "{name} 문단 수");
    for (index, (actual, expected)) in actual.iter().zip(expected).enumerate() {
        assert_eq!(actual, expected, "{name} 문단 {index}");
    }
}

#[test]
fn hancom_hml_opens_like_the_hwpx_it_came_from() {
    for name in OPTIONS {
        let hml = fixture(&format!("{name}.hml"));
        assert_eq!(warnings(&hml), Vec::<String>::new(), "{name}");
        let hwpx = fixture(&format!("{name}.hwpx"));
        assert_same_view(&document_view(&hml), &document_view(&hwpx), name);
    }
}

#[test]
fn options_survive_save_and_reopen() {
    for name in OPTIONS {
        let core = fixture(&format!("{name}.hml"));
        let (_, reopened) = save_and_reopen(&core);
        assert_same_view(&document_view(&reopened), &document_view(&core), name);
    }
}

/// 속성을 모두 뺀 정의. 한컴은 번호를 0부터 시작하게 하고, 수준마다 자동 내어쓰기·50%·본문 글자
/// 모양을 쓰며, 탭 채움은 없음으로 읽는다.
#[test]
fn absent_list_attributes_use_hancom_defaults() {
    let core = open(
        r#"<MAPPINGTABLE><TABDEFLIST><TABDEF Id="0"><TABITEM Pos="3000"/></TABDEF></TABDEFLIST><NUMBERINGLIST><NUMBERING Id="1"><PARAHEAD Level="1">^1.</PARAHEAD></NUMBERING></NUMBERINGLIST><BULLETLIST><BULLET Id="1" Char="■"><PARAHEAD/></BULLET></BULLETLIST><PARASHAPELIST><PARASHAPE Id="0"/></PARASHAPELIST></MAPPINGTABLE>"#,
        r#"<P ParaShape="0"><TEXT><CHAR>글</CHAR></TEXT></P>"#,
    );
    assert_eq!(warnings(&core), Vec::<String>::new());
    let info = &core.document().doc_info;
    let numbering = &info.numberings[0];
    let head = numbering.heads[0];
    assert_eq!(
        (numbering.start_number, numbering.level_start_numbers[0]),
        (0, 1)
    );
    assert_eq!(numbering.level_formats[0], "^1.");
    assert_eq!(
        (head.attr, head.text_distance, head.char_shape_id),
        (1 << 3, 50, u32::MAX)
    );
    assert_eq!(
        (
            info.bullets[0].bullet_char,
            info.bullets[0].attr,
            info.bullets[0].text_distance
        ),
        ('■', 1 << 3, 50)
    );
    let tab = &info.tab_defs[0].tabs[0];
    assert_eq!((tab.position, tab.tab_type, tab.fill_type), (3000, 0, 0));
    let shape = &info.para_shapes[0];
    assert_eq!((shape.attr1, shape.attr2), (0, 0));

    let (saved, _) = save_and_reopen(&core);
    // 원본에 없던 2~10수준을 만들지 않는다.
    assert_eq!(saved.matches("<PARAHEAD").count(), 2, "{saved}");
}

/// 한컴은 `STARTNUMBER` 가 없으면 그림·표·수식 번호를 97·114·116에서 시작한다.
#[test]
fn start_numbers_are_always_written() {
    let core = open("", "<P><TEXT><SECDEF/><CHAR>글</CHAR></TEXT></P>");
    let section = &core.document().sections[0].section_def;
    assert_eq!(
        (section.default_tab_spacing, section.column_spacing),
        (8000, 1134)
    );
    let (saved, _) = save_and_reopen(&core);
    assert!(
        saved.contains(
            r#"<STARTNUMBER PageStartsOn="Both" Page="0" Figure="0" Table="0" Equation="0"/>"#
        ),
        "{saved}"
    );
}

/// 한컴은 명세 철자 `BorderFill` 을 읽지 않고 1번 테두리를 쓴다.
#[test]
fn page_border_fill_follows_hancom_spelling() {
    let secdef = |attributes: &str| {
        format!(
            "<P><TEXT><SECDEF><PAGEBORDERFILL {attributes}/></SECDEF><CHAR>글</CHAR></TEXT></P>"
        )
    };
    let core = open("", &secdef(r#"Type="Both" BorferFill="2""#));
    let border = &core.document().sections[0].section_def.page_border_fill;
    assert_eq!(
        (border.border_fill_id, border.attr, border.spacing_left),
        (2, 1, 1417)
    );
    assert_eq!(warnings(&core), Vec::<String>::new());

    let core = open("", &secdef(r#"Type="Both" BorderFill="2""#));
    let border = &core.document().sections[0].section_def.page_border_fill;
    assert_eq!(border.border_fill_id, 1);
    assert_eq!(warnings(&core).len(), 1);
}

const TABLE: &str = r#"<P><TEXT><TABLE RowCount="1" ColCount="1"><SHAPEOBJECT><SIZE Width="1000" Height="500"/></SHAPEOBJECT><ROW><CELL ColAddr="0" RowAddr="0" Width="1000" Height="500"><PARALIST><P><TEXT><CHAR>칸</CHAR></TEXT></P></PARALIST></CELL></ROW></TABLE></TEXT></P>"#;

#[test]
fn absent_table_attributes_use_hancom_defaults() {
    let core = open("", TABLE);
    let table = first_table(core.document());
    assert_eq!(table.page_break, TablePageBreak::RowBreak);
    assert!(table.repeat_header);
    assert_eq!(table.common.text_wrap, TextWrap::TopAndBottom);
    let cell = &table.cells[0];
    assert!(!cell.apply_inner_margin && !cell.is_header);
    assert_eq!(cell.vertical_align, VerticalAlign::Top);

    let core = open(
        "",
        &TABLE.replace(
            "<SHAPEOBJECT>",
            r#"<SHAPEOBJECT TextWrap="Square" TextFlow="LeftOnly" ZOrder="3" Lock="true">"#,
        ),
    );
    let (_, reopened) = save_and_reopen(&core);
    for core in [&core, &reopened] {
        let common = &first_table(core.document()).common;
        assert_eq!(common.text_wrap, TextWrap::Square);
        assert_eq!(format!("{:?}", common.text_flow), "LeftOnly");
        assert_eq!((common.z_order, common.locked), (3, true));
    }
}

/// 비율로 적은 크기는 단위를 확인하지 못해 경고한다.
#[test]
fn relative_object_size_is_reported() {
    let core = open(
        "",
        &TABLE.replace(
            "Width=\"1000\" Height=\"500\"/>",
            "WidthRelTo=\"Column\" Width=\"100\" Height=\"500\"/>",
        ),
    );
    assert_eq!(warnings(&core).len(), 1, "{:?}", warnings(&core));
}

#[test]
fn text_box_alignment_and_direction_round_trip() {
    let open_box = |paralist: &str| {
        open(
            "",
            &format!(
                r#"<P><TEXT><RECTANGLE X0="0" X1="9" X2="9" X3="0" Y0="0" Y1="0" Y2="9" Y3="9"><SHAPEOBJECT><SIZE Width="9" Height="9"/></SHAPEOBJECT><DRAWINGOBJECT><SHAPECOMPONENT OriWidth="9" OriHeight="9" CurWidth="9" CurHeight="9"/><DRAWTEXT><TEXTMARGIN/><PARALIST{paralist}><P><TEXT><CHAR>글</CHAR></TEXT></P></PARALIST></DRAWTEXT></DRAWINGOBJECT></RECTANGLE></TEXT></P>"#
            ),
        )
    };
    let text_box = |core: &DocumentCore| {
        let Control::Shape(shape) = &core.document().sections[0].paragraphs[0].controls[0] else {
            panic!("사각형");
        };
        let ShapeObject::Rectangle(rectangle) = shape.as_ref() else {
            panic!("사각형");
        };
        assert_eq!(rectangle.common.text_wrap, TextWrap::TopAndBottom);
        let list = rectangle.drawing.text_box.as_ref().unwrap();
        (list.vertical_align, list.list_attr)
    };
    for (paralist, expected) in [
        ("", (VerticalAlign::Top, 0)),
        (r#" VertAlign="Top""#, (VerticalAlign::Top, 0)),
        (r#" VertAlign="Center""#, (VerticalAlign::Center, 1 << 5)),
        (
            r#" VertAlign="Bottom" TextDirection="1""#,
            (VerticalAlign::Bottom, 2 << 5 | 1),
        ),
    ] {
        let core = open_box(paralist);
        assert_eq!(text_box(&core), expected, "{paralist}");
        let (saved, reopened) = save_and_reopen(&core);
        assert_eq!(text_box(&reopened), expected, "{saved}");
    }
}
