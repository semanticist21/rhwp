//! HWPML 2.91 본문의 제어 글자·각주·미주·숨은 설명·캡션을 잃지 않는지 본다.
//!
//! 입력의 요소·속성 이름은 한컴 2024(13.0.0.4132)가 `HWPML2X` 로 저장한 결과에서 옮겼다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::footnote::{FootnoteNumbering, FootnotePlacement};
use rhwp::model::paragraph::Paragraph;
use rhwp::parser::hml::{parse_hml, HmlWarningCode};
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

fn hml(body: &str) -> String {
    format!(
        r#"<HWPML Version="2.91"><HEAD/><BODY><SECTION Id="0">{body}</SECTION></BODY><TAIL/></HWPML>"#
    )
}

fn open(xml: &str) -> DocumentCore {
    DocumentCore::from_bytes(xml.as_bytes()).expect("HML 열기")
}

fn paragraphs(core: &DocumentCore) -> &[Paragraph] {
    &core.document().sections[0].paragraphs
}

/// 저장한 HML을 다시 열었을 때 구역(본문·주석·주석 모양)이 그대로인지 본다.
fn assert_round_trip(core: &DocumentCore) {
    let saved = core.export_hml_native().expect("HML 저장");
    let reopened = DocumentCore::from_bytes(&saved).expect("저장본 열기");
    let json = |core: &DocumentCore| {
        let section = &core.document().sections[0];
        serde_json::to_value((&section.section_def, &section.paragraphs)).unwrap()
    };
    assert_eq!(
        json(&reopened),
        json(core),
        "{}",
        String::from_utf8_lossy(&saved)
    );
}

fn paralist(text: &str) -> String {
    format!(
        r#"<PARALIST LineWrap="Break" LinkListID="0" LinkListIDNext="0" TextDirection="0" VertAlign="Top"><P ParaShape="0" Style="0"><TEXT CharShape="0">{text}</TEXT></P></PARALIST>"#
    )
}

fn note(element: &str, number_type: &str, number: u16, text: &str) -> String {
    let list = paralist(&format!(
        r#"<AUTONUM Number="{number}" NumberType="{number_type}"><AUTONUMFORMAT SuffixChar=")" Superscript="false" Type="Digit"/></AUTONUM><CHAR> {text}</CHAR>"#
    ));
    format!("<{element}>{list}</{element}>")
}

#[test]
fn control_characters_inside_char_keep_their_place() {
    let core = open(&hml(
        r#"<P><TEXT><CHAR>가<TAB/>나<LINEBREAK/>다<HYPEN/>라<NBSPACE/>마<FWSPACE/>바<TITLEMARK Ignore="true"/>사<MARKPENBEGIN Color="55295"/>아<MARKPENEND/>자</CHAR></TEXT></P>"#,
    ));
    let paragraph = &paragraphs(&core)[0];

    assert_eq!(paragraph.text, "가\t나\n다\u{AD}라\u{A0}마\u{2007}바사아자");
    // 탭과 제목 차례 표지는 8유닛, 나머지 제어 글자는 1유닛이다.
    assert_eq!(
        paragraph.char_offsets,
        [0, 1, 9, 10, 11, 12, 13, 14, 15, 16, 17, 26, 27, 28]
    );
    assert_eq!(paragraph.char_count, 30);
    assert_eq!(paragraph.tab_extended.len(), 1);
    let title_mark = &paragraph.title_marks[0];
    assert_eq!(
        (title_mark.char_idx, title_mark.pos, title_mark.ignore),
        (11, 18, true)
    );
    // 55295 = 0x00D7FF(BGR) → 노랑 #FFD700
    assert_eq!(paragraph.markpen_marks[0].color.as_deref(), Some("#FFD700"));
    let highlight = &paragraph.range_tags[0];
    assert_eq!(
        (highlight.start, highlight.end, highlight.tag),
        (27, 28, 0x0200_D7FF)
    );
    assert!(core.hml_metadata().unwrap().warnings.is_empty());
    assert_round_trip(&core);
}

#[test]
fn literal_special_spaces_stay_literal_after_saving() {
    let core = open(&hml(
        "<P><TEXT><CHAR>가\u{2007}나<FWSPACE/>다\u{A0}라<NBSPACE/>마</CHAR></TEXT></P>",
    ));
    let paragraph = &paragraphs(&core)[0];
    assert_eq!(paragraph.literal_figure_spaces, [1]);
    assert_eq!(paragraph.nb_space_control_indices, Some(vec![7]));
    assert_round_trip(&core);
}

#[test]
fn unknown_char_child_and_char_style_warn() {
    let core = open(&hml(
        r#"<P><TEXT><CHAR Style="3">가<FUTURE/>나</CHAR></TEXT></P>"#,
    ));
    let warnings = &core.hml_metadata().unwrap().warnings;
    let found = |code, suffix: &str| {
        warnings
            .iter()
            .any(|warning| warning.code == code && warning.xml_path.ends_with(suffix))
    };
    assert!(
        found(HmlWarningCode::UnsupportedElement, "/CHAR/FUTURE"),
        "{warnings:?}"
    );
    assert!(
        found(HmlWarningCode::UnsupportedAttribute, "/CHAR"),
        "{warnings:?}"
    );
}

#[test]
fn notes_in_the_first_paragraph_stay_out_of_the_body() {
    let secdef = r#"<SECDEF><PAGEDEF Width="59528" Height="84188"><PAGEMARGIN Left="8504" Right="8504" Top="5668" Bottom="4252" Header="4252" Footer="4252" Gutter="0"/></PAGEDEF><FOOTNOTESHAPE><AUTONUMFORMAT SuffixChar=")" Superscript="false" Type="Digit"/><NOTELINE Length="5cm" Type="Dash" Width="0.12mm"/><NOTESPACING AboveLine="850" BelowLine="567" BetweenNotes="283"/><NOTENUMBERING NewNumber="1" Type="OnPage"/><NOTEPLACEMENT BeneathText="false" Place="MergedColumn"/></FOOTNOTESHAPE><ENDNOTESHAPE><AUTONUMFORMAT SuffixChar=")" Superscript="false" Type="RomanSmall"/><NOTELINE Length="14692344" Type="Solid" Width="0.12mm"/><NOTESPACING AboveLine="850" BelowLine="567" BetweenNotes="0"/><NOTENUMBERING NewNumber="1" Type="Continuous"/><NOTEPLACEMENT BeneathText="false" Place="EndOfSection"/></ENDNOTESHAPE></SECDEF>"#;
    let core = open(&hml(&format!(
        "<P><TEXT>{secdef}<CHAR>앞</CHAR>{}<CHAR>가운데</CHAR>{}{}<CHAR>뒤</CHAR></TEXT></P><P><TEXT><CHAR>둘째</CHAR></TEXT></P>",
        note("FOOTNOTE", "Footnote", 1, "각주글"),
        note("ENDNOTE", "Endnote", 1, "미주글"),
        format!("<HIDDENCOMMENT>{}</HIDDENCOMMENT>", paralist("<CHAR>설명글</CHAR>")),
    )));
    let body = paragraphs(&core);

    assert_eq!(
        body.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(),
        ["앞가운데뒤", "둘째"]
    );
    assert_eq!(body[0].char_offsets, [0, 9, 10, 11, 28]);
    match body[0].controls.as_slice() {
        [Control::Footnote(footnote), Control::Endnote(endnote), Control::HiddenComment(comment)] =>
        {
            assert_eq!((footnote.number, endnote.number), (1, 1));
            assert_eq!(footnote.after_decoration_letter, u16::from(b')'));
            assert_eq!(footnote.before_decoration_letter, 0);
            assert_eq!(footnote.paragraphs[0].text, "  각주글");
            assert_eq!(endnote.paragraphs[0].text, "  미주글");
            assert_eq!(comment.paragraphs[0].text, "설명글");
        }
        other => panic!("각주·미주·숨은 설명이 아님: {other:?}"),
    }

    let section = &core.document().sections[0].section_def;
    let footnotes = &section.footnote_shape;
    assert_eq!(footnotes.separator_length, -1);
    assert_eq!(footnotes.separator_line_type, 2);
    assert_eq!(footnotes.separator_above_margin_hu(), 850);
    assert_eq!(footnotes.note_spacing, 567);
    assert_eq!(footnotes.raw_unknown, 283);
    assert_eq!(footnotes.numbering, FootnoteNumbering::RestartPage);
    assert_eq!(footnotes.placement, FootnotePlacement::BelowText);
    assert_eq!(section.endnote_shape.separator_length, 14_692_344);
    assert!(core.hml_metadata().unwrap().warnings.is_empty());
    assert_round_trip(&core);

    // 각주 글은 본문이 아니라 각주 자리에 그려진다.
    fn texts(node: &RenderNode, in_notes: bool, out: &mut [String; 2]) {
        let in_notes = in_notes || matches!(node.node_type, RenderNodeType::FootnoteArea);
        if let RenderNodeType::TextRun(run) = &node.node_type {
            out[usize::from(in_notes)].push_str(&run.text);
        }
        for child in &node.children {
            texts(child, in_notes, out);
        }
    }
    let tree = core.build_page_render_tree(0).expect("첫 쪽");
    let mut drawn = [String::new(), String::new()];
    texts(&tree.root, false, &mut drawn);
    assert!(!drawn[0].contains("각주글"), "{drawn:?}");
    assert!(drawn[1].contains("각주글"), "{drawn:?}");
}

#[test]
fn caption_belongs_to_its_table_and_blocks_saving() {
    let caption = format!(
        r#"<CAPTION FullSize="false" Gap="850" LastWidth="20000" Side="Top" Width="8504">{}</CAPTION>"#,
        paralist("<CHAR>표 설명</CHAR>")
    );
    let mut core = open(&hml(&format!(
        r#"<P><TEXT><TABLE ColCount="1" RowCount="1"><SHAPEOBJECT>{caption}</SHAPEOBJECT><ROW><CELL ColAddr="0" RowAddr="0" ColSpan="1" RowSpan="1" Width="20000" Height="1000">{}</CELL></ROW></TABLE></TEXT></P>"#,
        paralist("<CHAR>칸</CHAR>")
    )));
    let body = paragraphs(&core);
    assert_eq!(body.len(), 1);
    let [Control::Table(table)] = body[0].controls.as_slice() else {
        panic!("표가 아님: {:?}", body[0].controls);
    };
    let caption = table.caption.as_ref().expect("표 캡션");
    assert_eq!(caption.paragraphs[0].text, "표 설명");
    assert_eq!((caption.width, caption.spacing), (8504, 850));
    assert_eq!(table.cells[0].paragraphs.len(), 1);
    core.hml_export_preflight()
        .expect_err("캡션은 아직 쓰지 않는다");
    // 저장을 막은 것이 캡션뿐인지 확인한다.
    let Control::Table(table) = &mut core.document_mut().sections[0].paragraphs[0].controls[0]
    else {
        unreachable!()
    };
    table.caption = None;
    core.hml_export_preflight().expect("캡션이 없으면 저장된다");
}

#[test]
fn text_of_unmodeled_parents_warns_instead_of_joining_the_body() {
    let parsed = parse_hml(
        hml(&format!(
            r#"<P><TEXT><SECDEF><MASTERPAGE Type="Both">{}</MASTERPAGE></SECDEF><CHAR>본문</CHAR><RECTANGLE X0="0" X1="9" X2="9" X3="0" Y0="0" Y1="0" Y2="9" Y3="9"><DRAWINGOBJECT><LINESHAPE Style="Solid" Width="33"/><DRAWTEXT>{}</DRAWTEXT></DRAWINGOBJECT></RECTANGLE></TEXT></P>"#,
            paralist("<CHAR>바탕쪽</CHAR>"),
            paralist(&format!(
                r#"<ELLIPSE><DRAWINGOBJECT><LINESHAPE Style="Solid" Width="99"/><DRAWTEXT>{}</DRAWTEXT></DRAWINGOBJECT></ELLIPSE><CHAR>사각형</CHAR>"#,
                paralist("<CHAR>타원</CHAR>")
            )),
        ))
        .as_bytes(),
    )
    .expect("HML 읽기");
    let body = &parsed.document.sections[0].paragraphs;
    assert_eq!(body.len(), 1);
    assert_eq!(body[0].text, "본문");
    let Some(Control::Shape(shape)) = body[0].controls.first() else {
        panic!("사각형이 아님");
    };
    let drawing = shape.drawing().expect("그리기 개체");
    let text_box = drawing.text_box.as_ref().expect("글상자");
    assert_eq!(text_box.paragraphs.len(), 1);
    assert_eq!(text_box.paragraphs[0].text, "사각형");
    assert_eq!(
        drawing.border_line.width, 33,
        "안쪽 타원의 선이 덮지 않는다"
    );
    for suffix in ["/MASTERPAGE", "/ELLIPSE"] {
        assert!(parsed
            .warnings
            .iter()
            .any(|warning| warning.xml_path.ends_with(suffix)));
    }
}
