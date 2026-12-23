//! 글상자 글 방향(`tbTextDirection`) 쓰기.
//!
//! 한/글 12.30 입력 > 개체 > 세로 글상자는 `textDirection="VERTICAL"` 글상자를 만들고,
//! 글 줄 길이는 상자 높이에서 위·아래 여백을 뺀 값이다(한컴 저장본 8504 HU 상자의
//! lineseg horzsize 7936). 종전 rhwp는 글상자 글 방향을 바꿀 길이 없었고, 세로 글상자에
//! 글을 넣어도 상자 너비로 줄을 나눴다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::model::shape::TextBox;
use rhwp::wasm_api::HwpDocument;

const TEXT: &str = "가나다라마바사아자차카타파하";

/// 빈 문서에 너비 8504·높이 20000 HU 떠 있는 글상자를 만들고 글을 넣는다.
fn doc_with_textbox() -> (HwpDocument, usize, usize) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let result: serde_json::Value = serde_json::from_str(
        &doc.create_shape_control_native(
            0,
            0,
            0,
            8504,
            20000,
            1000,
            1000,
            false,
            "InFrontOfText",
            "textbox",
            false,
            false,
            &[],
        )
        .unwrap(),
    )
    .unwrap();
    let para = result["paraIdx"].as_u64().unwrap() as usize;
    let control = result["controlIdx"].as_u64().unwrap() as usize;
    doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, TEXT)
        .unwrap();
    (doc, para, control)
}

fn text_box(doc: &HwpDocument, para: usize, control: usize) -> &TextBox {
    match &doc.document().sections[0].paragraphs[para].controls[control] {
        Control::Shape(shape) => shape.drawing().unwrap().text_box.as_ref().unwrap(),
        _ => panic!("글상자가 아니다"),
    }
}

fn direction(doc: &HwpDocument, para: usize, control: usize) -> String {
    let props: serde_json::Value =
        serde_json::from_str(&doc.get_shape_properties_native(0, para, control).unwrap()).unwrap();
    props["tbTextDirection"]
        .as_str()
        .unwrap_or_default()
        .to_string()
}

#[test]
fn vertical_textbox_breaks_lines_by_box_height_and_round_trips() {
    let (mut doc, para, control) = doc_with_textbox();
    assert_eq!(direction(&doc, para, control), "Horizontal");
    let horizontal_lines = text_box(&doc, para, control).paragraphs[0].line_segs.len();
    assert!(
        horizontal_lines >= 2,
        "가로 글상자는 너비 8504로 줄을 나눈다"
    );

    doc.set_shape_properties_native(0, para, control, r#"{"tbTextDirection":"Vertical"}"#)
        .unwrap();
    assert_eq!(direction(&doc, para, control), "Vertical");
    let tb = text_box(&doc, para, control);
    assert_eq!(tb.list_attr & 0x07, 1);
    let lines = &tb.paragraphs[0].line_segs;
    assert_eq!(
        lines.len(),
        1,
        "14글자는 높이 20000 HU 한 열에 든다: {lines:?}"
    );
    assert!(
        (lines[0].segment_width - (20000 - 283 * 2)).abs() <= 4,
        "열 길이는 상자 높이 - 위·아래 여백: {}",
        lines[0].segment_width
    );
    assert_eq!(
        doc.get_cell_text_direction(0, para as u32, control as u32, 0)
            .unwrap(),
        1
    );

    // 세로 글상자에 더 친 글도 높이로 나눈다.
    doc.insert_text_in_cell_native(0, para, control, 0, 0, TEXT.chars().count(), TEXT)
        .unwrap();
    assert_eq!(
        text_box(&doc, para, control).paragraphs[0].line_segs.len(),
        2
    );

    for bytes in [doc.export_hwp().unwrap(), doc.export_hwpx().unwrap()] {
        let reopened = HwpDocument::from_bytes(&bytes).unwrap();
        assert_eq!(direction(&reopened, para, control), "Vertical");
    }

    doc.set_shape_properties_native(0, para, control, r#"{"tbTextDirection":"Horizontal"}"#)
        .unwrap();
    assert_eq!(direction(&doc, para, control), "Horizontal");
    assert!(text_box(&doc, para, control).paragraphs[0].line_segs.len() > 2);
}

#[test]
fn vertical_all_is_kept_in_hwpx() {
    let (mut doc, para, control) = doc_with_textbox();
    doc.set_shape_properties_native(0, para, control, r#"{"tbTextDirection":"VerticalAll"}"#)
        .unwrap();
    assert_eq!(direction(&doc, para, control), "VerticalAll");
    let reopened = HwpDocument::from_bytes(&doc.export_hwpx().unwrap()).unwrap();
    assert_eq!(direction(&reopened, para, control), "VerticalAll");
    assert_eq!(
        reopened
            .get_cell_text_direction(0, para as u32, control as u32, 0)
            .unwrap(),
        2
    );
}

/// 영문 세움은 HWP에 2로 담긴다. 한컴이 같은 문서를 HWPX와 HWP로 저장한 쌍과 앱에서 정한 글상자를 두
/// 형식으로 번갈아 저장해도 남는다. 종전에는 HWPX→HWP에서 눕힘으로, HWP→HWPX에서 가로로 바뀌었다.
#[test]
fn vertical_all_survives_saving_across_formats() {
    fn first_box(doc: &HwpDocument) -> (usize, usize) {
        let paragraphs = &doc.document().sections[0].paragraphs;
        paragraphs
            .iter()
            .enumerate()
            .find_map(|(para, p)| {
                let control = p.controls.iter().position(|control| {
                    matches!(control, Control::Shape(shape)
                        if shape.drawing().is_some_and(|drawing| drawing.text_box.is_some()))
                })?;
                Some((para, control))
            })
            .expect("글상자")
    }
    let (mut made, para, control) = doc_with_textbox();
    made.set_shape_properties_native(0, para, control, r#"{"tbTextDirection":"VerticalAll"}"#)
        .unwrap();
    let hancom = |path: &str| HwpDocument::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    for (label, doc) in [
        ("앱", made),
        ("한컴 HWPX", hancom("samples/hwpx/tbox-v-flow-01.hwpx")),
        (
            "한컴 HWP",
            hancom("samples/hwpx/hancom-hwp/tbox-v-flow-01.hwp"),
        ),
    ] {
        let hwp = HwpDocument::from_bytes(&doc.export_hwp().unwrap()).unwrap();
        let hwpx = HwpDocument::from_bytes(&doc.export_hwpx().unwrap()).unwrap();
        let hwp_to_hwpx = HwpDocument::from_bytes(&hwp.export_hwpx().unwrap()).unwrap();
        let hwpx_to_hwp = HwpDocument::from_bytes(&hwpx.export_hwp().unwrap()).unwrap();
        for (path, saved) in [
            ("그대로", &doc),
            ("HWP", &hwp),
            ("HWPX", &hwpx),
            ("HWP→HWPX", &hwp_to_hwpx),
            ("HWPX→HWP", &hwpx_to_hwp),
        ] {
            let (para, control) = first_box(saved);
            assert_eq!(
                direction(saved, para, control),
                "VerticalAll",
                "{label} {path}"
            );
            assert_eq!(text_box(saved, para, control).list_attr & 0x07, 2);
        }
    }
}

/// 문서 안 모든 글상자와 칸의 방향을 (자리, 방향)으로 훑는다. `set`이 있으면 그 방향으로 바꾼다.
fn directions(
    doc: &mut rhwp::model::document::Document,
    set: Option<u8>,
) -> Vec<(&'static str, u8)> {
    use rhwp::model::paragraph::Paragraph;
    use rhwp::model::shape::ShapeObject;
    type Out = Vec<(&'static str, u8)>;

    fn shape(object: &mut ShapeObject, place: &'static str, set: Option<u8>, out: &mut Out) {
        if let ShapeObject::Group(group) = object {
            for child in &mut group.children {
                shape(child, "묶음", set, out);
            }
        }
        if let Some(tb) = object.drawing_mut().and_then(|d| d.text_box.as_mut()) {
            if let Some(code) = set {
                tb.list_attr = (tb.list_attr & !0x07) | u32::from(code);
            }
            let linked = tb.link_list_id != 0 || tb.link_list_next_id != 0;
            let place = if linked { "연결" } else { place };
            out.push((place, (tb.list_attr & 0x07) as u8));
            list(&mut tb.paragraphs, place, set, out);
        }
    }
    fn list(paragraphs: &mut [Paragraph], place: &'static str, set: Option<u8>, out: &mut Out) {
        for control in paragraphs.iter_mut().flat_map(|p| &mut p.controls) {
            match control {
                Control::Shape(object) => shape(object, place, set, out),
                Control::Table(table) => {
                    let inner = match place {
                        "머리말" => "머리말 칸",
                        "꼬리말" => "꼬리말 칸",
                        _ => "칸",
                    };
                    for cell in &mut table.cells {
                        if let Some(code) = set {
                            cell.text_direction = code;
                        }
                        out.push(("표 칸 방향", cell.text_direction));
                        list(&mut cell.paragraphs, inner, set, out);
                    }
                }
                Control::Header(header) => list(&mut header.paragraphs, "머리말", set, out),
                Control::Footer(footer) => list(&mut footer.paragraphs, "꼬리말", set, out),
                _ => {}
            }
        }
    }
    let mut out = Vec::new();
    for section in &mut doc.sections {
        if set.is_some() {
            // 고친 모델을 쓰게 원본 바이트를 버린다.
            section.raw_stream = None;
        }
        list(&mut section.paragraphs, "본문", set, &mut out);
        for page in &mut section.section_def.master_pages {
            list(&mut page.paragraphs, "바탕쪽", set, &mut out);
        }
        if set.is_some() {
            // HWP 기본 바탕쪽은 원본 레코드가 남은 동안 그 레코드로 저장된다. 편집 API처럼 버린다.
            section.section_def.extra_child_records.clear();
            let masters = section.section_def.master_pages.clone();
            for control in section.paragraphs.iter_mut().flat_map(|p| &mut p.controls) {
                if let Control::SectionDef(own) = control {
                    own.extra_child_records.clear();
                    own.master_pages = masters.clone();
                }
            }
        }
    }
    out
}

/// 글상자가 본문·묶음·연결·칸·머리말 칸·꼬리말 칸·바탕쪽 어디에 있어도, 또 표 칸에서도 눕힘(1)과
/// 세움(2)이 HWP와 HWPX를 오가며 남는다.
#[test]
fn every_text_direction_survives_both_formats_wherever_it_is() {
    use rhwp::parser::parse_document;
    use rhwp::serializer::{serialize_hwp, serialize_hwpx};
    let mut places = std::collections::BTreeSet::new();
    let mut lost = Vec::new();
    for path in [
        "samples/hwpx/tbox-v-flow-01.hwpx",
        "tests/fixtures/group_linked_textbox_hancom.hwp",
        "tests/fixtures/group_grown_textbox_hancom.hwp",
        "tests/fixtures/behind_textbox_click/master-page-box.hwp",
        "tests/fixtures/header_cell_page_objects/restricted-shapes-hancom.hwpx",
    ] {
        let source = std::fs::read(path).unwrap();
        for code in [1, 2] {
            let mut doc = parse_document(&source).unwrap();
            let expected = directions(&mut doc, Some(code));
            assert!(expected.iter().all(|(_, found)| *found == code));
            places.extend(expected.iter().map(|(place, _)| *place));
            let hwp = serialize_hwp(&doc).unwrap();
            let hwpx = serialize_hwpx(&doc).unwrap();
            let crossed = serialize_hwpx(&parse_document(&hwp).unwrap()).unwrap();
            let back = serialize_hwp(&parse_document(&hwpx).unwrap()).unwrap();
            for (label, bytes) in [
                ("HWP", hwp),
                ("HWPX", hwpx),
                ("HWP→HWPX", crossed),
                ("HWPX→HWP", back),
            ] {
                let mut saved = parse_document(&bytes).unwrap();
                let found = directions(&mut saved, None);
                if found != expected {
                    lost.push(format!("{path} {code} {label}: {found:?} != {expected:?}"));
                }
            }
        }
    }
    assert!(lost.is_empty(), "{lost:#?}");
    let wanted = [
        "꼬리말 칸",
        "머리말 칸",
        "묶음",
        "바탕쪽",
        "본문",
        "연결",
        "칸",
        "표 칸 방향",
    ];
    for place in wanted {
        assert!(places.contains(place), "{place} 표본이 없다: {places:?}");
    }
}

/// 30mm 세로 글상자(8504 HU, 위·아래 안 여백 283)를 만들고 `text`를 넣는다.
fn vertical_box(text: &str) -> (HwpDocument, usize, usize) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let result: serde_json::Value = serde_json::from_str(
        &doc.create_shape_control_native(
            0,
            0,
            0,
            8504,
            8504,
            8000,
            8000,
            false,
            "InFrontOfText",
            "textbox",
            false,
            false,
            &[],
        )
        .unwrap(),
    )
    .unwrap();
    let para = result["paraIdx"].as_u64().unwrap() as usize;
    let control = result["controlIdx"].as_u64().unwrap() as usize;
    doc.set_shape_properties_native(
        0,
        para,
        control,
        r#"{"tbTextDirection":"Vertical","tbMarginTop":283,"tbMarginBottom":283}"#,
    )
    .unwrap();
    if !text.is_empty() {
        doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, text)
            .unwrap();
    }
    (doc, para, control)
}

fn rect(doc: &HwpDocument, para: usize, control: usize, offset: usize) -> serde_json::Value {
    serde_json::from_str(
        &doc.get_cursor_rect_in_cell_native(0, para, control, 0, 0, offset)
            .unwrap_or_else(|e| panic!("세로 글상자 {offset} 자리 캐럿: {e}")),
    )
    .unwrap()
}

/// 한/글 12.30은 30mm 세로 글상자(안 길이 7938 HU)의 10pt 한 열에 한글 7자를 둔다(1em씩
/// 내려 8자는 7938을 넘는다). 종전 rhwp는 가로 글자 폭으로 열을 나눠 8자를 두고, 그리기가
/// 열을 넘는 8번째 글자를 그리지 않았다.
#[test]
fn vertical_textbox_column_holds_seven_hangul_and_draws_all() {
    let text = "가나다라마바사아자차카타";
    let (doc, para, control) = vertical_box(text);
    let lines = &text_box(&doc, para, control).paragraphs[0].line_segs;
    assert_eq!(
        lines.iter().map(|l| l.text_start).collect::<Vec<_>>(),
        vec![0, 7],
        "열마다 한글 7자"
    );
    assert!(lines[1].vertical_pos > lines[0].vertical_pos);
    let svg = doc.render_page_svg_native(0).unwrap();
    let drawn = text
        .chars()
        .filter(|ch| svg.contains(&format!(">{ch}<")))
        .count();
    assert_eq!(drawn, text.chars().count(), "모든 글자를 그린다");
}

/// 한/글 12.30은 열 끝을 넘는 빈칸을 그 열 끝에 매달고 다음 열을 글자부터 연다
/// (연결된 세로 글상자 확인, 2026-12-02 맥미니).
#[test]
fn vertical_textbox_hangs_overflowing_space_at_column_end() {
    let text = "가나다라마바사 아자";
    let (doc, para, control) = vertical_box(text);
    let lines = &text_box(&doc, para, control).paragraphs[0].line_segs;
    assert_eq!(
        lines.iter().map(|l| l.text_start).collect::<Vec<_>>(),
        vec![0, 8],
        "둘째 열은 빈칸 뒤 글자부터"
    );
}

/// 세로 글상자의 캐럿은 열을 따라 위에서 아래로 나아가는 가로 막대다. 빈 상자에도 자리가
/// 있다. 종전 rhwp는 빈 상자에서 오류를, 글 끝에서 가로로 옮긴 자리를 줬다.
#[test]
fn vertical_textbox_caret_runs_down_the_column() {
    let (empty, para, control) = vertical_box("");
    let r = rect(&empty, para, control, 0);
    assert_eq!(r["vertical"], true, "{r}");

    let (doc, para, control) = vertical_box("가나");
    let rs: Vec<_> = (0..3).map(|o| rect(&doc, para, control, o)).collect();
    let num = |r: &serde_json::Value, k: &str| r[k].as_f64().unwrap();
    for r in &rs {
        assert_eq!(r["vertical"], true, "{r}");
        assert!(
            (num(r, "x") - num(&rs[0], "x")).abs() < 0.2,
            "한 열: {rs:?}"
        );
        assert!(num(r, "width") > 10.0);
    }
    assert!((num(&rs[1], "y") - num(&rs[0], "y") - num(&rs[0], "height")).abs() < 0.2);
    assert!((num(&rs[2], "y") - num(&rs[1], "y") - num(&rs[1], "height")).abs() < 0.2);

    // 글자 위쪽 반을 누르면 그 글자 앞, 아래쪽 반은 뒤 자리다.
    let (x, y, w, h) = (
        num(&rs[0], "x"),
        num(&rs[0], "y"),
        num(&rs[0], "width"),
        num(&rs[0], "height"),
    );
    let offset = |px: f64, py: f64| -> u64 {
        let hit: serde_json::Value =
            serde_json::from_str(&doc.hit_test_native(0, px, py).unwrap()).unwrap();
        assert_eq!(hit["isTextBox"], true, "{hit}");
        hit["charOffset"].as_u64().unwrap()
    };
    assert_eq!(offset(x + w * 0.7, y + h * 0.25), 0);
    assert_eq!(offset(x + w * 0.3, y + h * 0.75), 1);
}
