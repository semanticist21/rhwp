//! HWPML 2.91 본문의 책갈피·새 번호·쪽 번호·감추기·홀짝 조정·찾아보기·덧말·글자 겹침.
//!
//! `NEWNUM`·`PAGENUM`·`PAGEHIDING`·`DUTMAL`·`COMPOSE` 는 한컴 2024(13.0.0.4132) 저장본의
//! 표기이고, `BOOKMARK`·`PAGENUMCTRL`·`INDEXMARK` 는 HWPML 명세(표 163·167·170)를 따른다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::{AutoNumberType, Control, PageStartsOn};
use rhwp::model::page::ColumnType;
use rhwp::model::style::Alignment;

fn open(head: &str, text: &str) -> DocumentCore {
    DocumentCore::from_bytes(
        format!(
            r#"<HWPML Version="2.91"><HEAD><MAPPINGTABLE>{head}</MAPPINGTABLE></HEAD><BODY><SECTION Id="0"><P><TEXT><CHAR>앞</CHAR>{text}<CHAR>뒤</CHAR></TEXT></P></SECTION></BODY><TAIL/></HWPML>"#
        )
        .as_bytes(),
    )
    .expect("HML 열기")
}

/// 경고가 없고, 컨트롤이 글자 사이 8유닛 자리를 지키며, 저장본이 같은 구역으로 열리는지 본다.
fn open_control(text: &str) -> Control {
    let core = open("", text);
    let warnings = &core.hml_metadata().unwrap().warnings;
    assert!(warnings.is_empty(), "{warnings:?}");
    let paragraph = &core.document().sections[0].paragraphs[0];
    assert_eq!(paragraph.text, "앞뒤");
    assert_eq!(paragraph.char_offsets, [0, 9]);
    let saved = core.export_hml_native().expect("HML 저장");
    let reopened = DocumentCore::from_bytes(&saved).expect("저장본 열기");
    let json = |core: &DocumentCore| {
        let section = &core.document().sections[0];
        serde_json::to_value((&section.section_def, &section.paragraphs)).unwrap()
    };
    assert_eq!(
        json(&reopened),
        json(&core),
        "{}",
        String::from_utf8_lossy(&saved)
    );
    let [control] = paragraph.controls.as_slice() else {
        panic!("컨트롤 하나: {:?}", paragraph.controls);
    };
    control.clone()
}

#[test]
fn page_number_controls_round_trip() {
    let Control::NewNumber(number) = open_control(r#"<NEWNUM Number="7" NumberType="Page"/>"#)
    else {
        panic!("새 번호");
    };
    assert_eq!(
        (number.number, number.number_type),
        (7, AutoNumberType::Page)
    );

    let Control::PageNumberPos(number) =
        open_control(r#"<PAGENUM FormatType="RomanSmall" Pos="BottomCenter" SideChar="-"/>"#)
    else {
        panic!("쪽 번호 위치");
    };
    assert_eq!(
        (number.format, number.position, number.dash_char),
        (3, 5, '-')
    );

    let Control::PageHide(hide) =
        open_control(r#"<PAGEHIDING HideHeader="true" HidePageNum="true"/>"#)
    else {
        panic!("감추기");
    };
    assert!(hide.hide_header && hide.hide_page_num && !hide.hide_footer);

    let Control::PageNumCtrl(control) = open_control(r#"<PAGENUMCTRL PageStartsOn="Odd"/>"#) else {
        panic!("홀짝 조정");
    };
    assert_eq!(control.page_starts_on, PageStartsOn::Odd);
}

#[test]
fn bookmark_and_index_mark_round_trip() {
    let Control::Bookmark(bookmark) = open_control(r#"<BOOKMARK Name="제1장 &amp; 서론"/>"#)
    else {
        panic!("책갈피");
    };
    assert_eq!(bookmark.name, "제1장 & 서론");

    let Control::IndexMark(mark) =
        open_control("<INDEXMARK><KEYFIRST>한글</KEYFIRST><KEYSECOND>문서</KEYSECOND></INDEXMARK>")
    else {
        panic!("찾아보기 표식");
    };
    assert_eq!(
        (mark.first_key.as_str(), mark.second_key.as_str()),
        ("한글", "문서")
    );
}

#[test]
fn ruby_and_overlap_round_trip() {
    let Control::Ruby(ruby) = open_control(
        r#"<DUTMAL Align="Center" Option="4" PosType="Bottom" StyleNo="17"><MAINTEXT>漢字</MAINTEXT><SUBTEXT>한자</SUBTEXT></DUTMAL>"#,
    ) else {
        panic!("덧말");
    };
    assert_eq!(
        (ruby.main_text.as_str(), ruby.ruby_text.as_str()),
        ("漢字", "한자")
    );
    assert_eq!(
        (ruby.align, ruby.pos_type, ruby.option, ruby.style_id_ref),
        (3, 1, 4, 17)
    );

    let Control::CharOverlap(overlap) = open_control(
        r#"<COMPOSE CharShapeSize="3" CharSize="-3" CircleType="4" ComposeType="1">12<COMPCHARSHAPE ShapeID="7"/><COMPCHARSHAPE ShapeID="-1"/><COMPCHARSHAPE ShapeID="-1"/></COMPOSE>"#,
    ) else {
        panic!("글자 겹침");
    };
    assert_eq!(overlap.chars, ['1', '2']);
    assert_eq!(
        (
            overlap.border_type,
            overlap.inner_char_size,
            overlap.expansion
        ),
        (4, -3, 1)
    );
    assert_eq!(overlap.char_shape_ids, [7, u32::MAX, u32::MAX]);
}

#[test]
fn unknown_page_number_position_warns() {
    let core = open("", r#"<PAGENUM Pos="Middle"/>"#);
    assert_eq!(core.hml_metadata().unwrap().warnings.len(), 1);
    assert!(core.export_hml_native().is_err());
}

#[test]
fn specification_names_of_alignment_and_column_type_are_read() {
    let core = open(
        r#"<PARASHAPELIST><PARASHAPE Id="0" Align="DistributeSpace"><PARAMARGIN LineSpacing="160"/></PARASHAPE></PARASHAPELIST>"#,
        r#"<COLDEF Type="BalancedNewspaper" Count="2" Layout="Left" SameGap="1134" SameSize="true"/>"#,
    );
    let check = |core: &DocumentCore| {
        assert_eq!(
            core.document().doc_info.para_shapes[0].alignment,
            Alignment::Split
        );
        let Some(Control::ColumnDef(columns)) =
            core.document().sections[0].paragraphs[0].controls.first()
        else {
            panic!("단 정의");
        };
        assert_eq!(columns.column_type, ColumnType::Distribute);
    };
    check(&core);
    let saved = core.export_hml_native().expect("HML 저장");
    check(&DocumentCore::from_bytes(&saved).expect("저장본 열기"));
}
