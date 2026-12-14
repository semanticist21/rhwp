//! 문단 띠 — 한/글 12.30 `입력 > 개체 > 문단 띠`가 넣는 사각형의 값과 문단에 따른 너비.
//! 근거: 한/글이 저장한 `문단띠로 사각형입니다.` 개체(너비 PARA 100%, 높이 300, 자리 차지,
//! 문단 기준 왼쪽 위, 선 없음, 검정 면)와 도움말 `insert/line.htm`(문단 왼쪽 여백부터 오른쪽 여백까지).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::wasm_api::HwpDocument;
use serde_json::Value;

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn with_band() -> (HwpDocument, usize) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "가나다").unwrap();
    let made = json(
        &doc.create_shape_control_native(
            0,
            0,
            0,
            42520,
            300,
            0,
            0,
            false,
            "TopAndBottom",
            "para-band",
            false,
            false,
            &[],
        )
        .unwrap(),
    );
    let control = made["controlIdx"].as_u64().unwrap() as usize;
    (doc, control)
}

fn frame(doc: &HwpDocument, control: usize) -> (f64, f64, f64) {
    let b = json(&doc.get_shape_bbox(0, 0, control as u32).unwrap());
    let at = |key: &str| b[key].as_f64().unwrap();
    (at("x"), at("width"), at("height"))
}

#[test]
fn para_band_spans_the_paragraph_between_its_margins() {
    let (mut doc, control) = with_band();
    let (x, width, height) = frame(&doc, control);
    assert!((height - 4.0).abs() < 0.2, "두께 300HU {height}");
    doc.apply_para_format_native(0, 0, r#"{"marginLeft":6000}"#)
        .unwrap();
    let (left_x, left_width, _) = frame(&doc, control);
    assert!(left_x > x + 10.0, "왼쪽 여백만큼 옮긴다 {x} {left_x}");
    assert!((x + width - left_x - left_width).abs() < 0.2);
    doc.apply_para_format_native(0, 0, r#"{"marginRight":6000}"#)
        .unwrap();
    let (both_x, both_width, _) = frame(&doc, control);
    assert!((both_x - left_x).abs() < 0.2);
    assert!((left_width - both_width - (left_x - x)).abs() < 0.2);
}

#[test]
fn para_band_keeps_hancom_values_in_both_formats() {
    let (doc, control) = with_band();
    let hwp = doc.export_hwp_native().unwrap();
    let hwpx = doc.export_hwpx_native().unwrap();
    for bytes in [hwp, hwpx] {
        let reopened = HwpDocument::from_bytes(&bytes).unwrap();
        let props = json(&reopened.get_shape_properties_native(0, 0, control).unwrap());
        for (key, value) in [
            ("width", Value::from(10000)),
            ("widthRelTo", Value::from("Para")),
            ("height", Value::from(300)),
            ("treatAsChar", Value::from(false)),
            ("textWrap", Value::from("TopAndBottom")),
            ("vertRelTo", Value::from("Para")),
            ("horzRelTo", Value::from("Para")),
            ("restrictInPage", Value::from(true)),
            ("allowOverlap", Value::from(false)),
            ("fillBgColor", Value::from(0)),
            ("description", Value::from("문단띠로 사각형입니다.")),
        ] {
            assert_eq!(props[key], value, "{key} {props}");
        }
        assert_eq!(frame(&reopened, control), frame(&doc, control));
    }
}

#[test]
fn new_width_makes_a_relative_width_fixed_and_can_be_restored() {
    let (mut doc, control) = with_band();
    let before = frame(&doc, control);
    doc.set_shape_properties_native(0, 0, control, r#"{"width":15000}"#)
        .unwrap();
    assert!((frame(&doc, control).1 - 200.0).abs() < 0.2);
    let props = json(&doc.get_shape_properties_native(0, 0, control).unwrap());
    assert!(props["widthRelTo"].is_null(), "{props}");
    doc.set_shape_properties_native(0, 0, control, r#"{"width":10000,"widthRelTo":"Para"}"#)
        .unwrap();
    assert_eq!(frame(&doc, control), before);
}

/// 문단별 첫 글줄의 위끝(px).
fn line_tops(doc: &HwpDocument) -> Vec<f64> {
    let layout = json(&doc.get_page_text_layout_native(0).unwrap());
    let runs = layout["runs"].as_array().unwrap();
    (0..2)
        .map(|para| {
            let run = runs.iter().find(|run| run["paraIdx"] == para).unwrap();
            run["y"].as_f64().unwrap()
        })
        .collect()
}

/// 한/글이 저장한 문단 띠 문단의 첫 줄은 띠 높이 300만큼 내려 있다(`vertpos="300"`).
#[test]
fn take_place_shape_moves_its_own_line_and_the_next_paragraph_once() {
    for (shape, height, host) in [
        ("para-band", 300, 0),
        ("para-band", 300, 1),
        ("rectangle", 3000, 0),
        ("rectangle", 3000, 1),
    ] {
        let mut doc = HwpDocument::create_empty();
        doc.create_blank_document_native().unwrap();
        doc.insert_text_native(0, 0, 0, "첫 문단").unwrap();
        doc.split_paragraph_native(0, 0, 4, None).unwrap();
        doc.insert_text_native(0, 1, 0, "둘째 문단").unwrap();
        let before = line_tops(&doc);
        let made = json(
            &doc.create_shape_control_native(
                0,
                host,
                0,
                30000,
                height,
                0,
                0,
                false,
                "TopAndBottom",
                shape,
                false,
                false,
                &[],
            )
            .unwrap(),
        );
        let control = made["controlIdx"].as_u64().unwrap() as usize;
        doc.set_shape_properties_native(
            0,
            host,
            control,
            r#"{"vertRelTo":"Para","horzRelTo":"Para","vertOffset":0,"horzOffset":0}"#,
        )
        .unwrap();
        let pushed = f64::from(height) / 75.0;
        let check = |doc: &HwpDocument, how: &str| {
            for (para, (top, now)) in before.iter().zip(line_tops(doc)).enumerate() {
                let want = if para >= host { top + pushed } else { *top };
                assert!(
                    (now - want).abs() < 0.2,
                    "{shape} {host} {how} 문단 {para}: {now} != {want}"
                );
            }
        };
        check(&doc, "넣은 뒤");
        doc.insert_text_native(0, host, 1, "글").unwrap();
        check(&doc, "친 뒤");
        for (how, bytes) in [
            ("hwp", doc.export_hwp_native().unwrap()),
            ("hwpx", doc.export_hwpx_native().unwrap()),
        ] {
            check(&HwpDocument::from_bytes(&bytes).unwrap(), how);
        }
        doc.delete_shape_control_native(0, host, control).unwrap();
        for (top, now) in before.iter().zip(line_tops(&doc)) {
            assert!(
                (now - top).abs() < 0.2,
                "{shape} {host} 지운 뒤 {now} != {top}"
            );
        }
    }
}

/// 빈 칸의 첫 글자는 띠 아래로 내려가고, 미룬 조판도 칸이 자란 것을 알린다.
#[test]
fn first_character_under_a_cell_band_reports_the_grown_cell() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let table = json(&doc.create_table_native(0, 0, 0, 1, 1).unwrap());
    let para = table["paraIdx"].as_u64().unwrap() as usize;
    let control = table["controlIdx"].as_u64().unwrap() as usize;
    doc.create_shape_control_by_path_native(
        0,
        para,
        &[(control, 0, 0)],
        0,
        (1, 300),
        (0, 0),
        false,
        "TopAndBottom",
        "para-band",
        (false, false),
        &[],
        None,
    )
    .unwrap();
    let caret = |doc: &HwpDocument| {
        json(
            &doc.get_cursor_rect_in_cell_native(0, para, control, 0, 0, 0)
                .unwrap(),
        )["y"]
            .as_f64()
            .unwrap()
    };
    let empty = caret(&doc);
    let typed = json(
        &doc.insert_text_in_cell_native_deferred_pagination(0, para, control, 0, 0, 0, "가")
            .unwrap(),
    );
    assert_eq!(typed["cellFlowChanged"], true);
    // 칸이 자랐다고 알리면 앱은 미룬 쪽 나눔을 바로 마친다.
    doc.flush_deferred_pagination().unwrap();
    assert!((caret(&doc) - empty - 4.0).abs() < 0.2);
}

/// 바탕쪽 문단 띠는 종이 위끝이 아니라 그 문단 위에 놓이고, 그 문단의 글은 띠 아래에 선다.
#[test]
fn master_page_band_sits_on_its_paragraph_and_pushes_the_text() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.create_master_page_native(0, r#"{"applyTo":0}"#)
        .unwrap();
    let root = rhwp::document_core::MASTER_PAGE_ROOT_PARA;
    let path = [(0, 0, 0)];
    let master = rhwp::document_core::MASTER_PAGE_APPLY_BASE;
    doc.insert_text_in_header_footer_native(0, true, master, 0, 0, "바탕")
        .unwrap();
    let text_y = |doc: &HwpDocument| {
        let svg = doc.render_page_svg_native(0).unwrap();
        let at = svg.find(">바<").unwrap();
        let tag = &svg[svg[..at].rfind("<text").unwrap()..at];
        let y = tag.split(" y=\"").nth(1).unwrap();
        y.split('"').next().unwrap().parse::<f64>().unwrap()
    };
    let before = text_y(&doc);
    doc.create_shape_control_by_path_native(
        0,
        root,
        &path,
        0,
        (1, 300),
        (0, 0),
        false,
        "TopAndBottom",
        "para-band",
        (false, false),
        &[],
        None,
    )
    .unwrap();
    assert!((text_y(&doc) - before - 4.0).abs() < 0.2);
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let reopened = HwpDocument::from_bytes(&bytes).unwrap();
        assert!((text_y(&reopened) - before - 4.0).abs() < 0.2);
    }
}

/// 둘째 줄에 걸린 자리차지 도형은 첫 줄을 두고 그 줄부터 민다. 열 때도 같은 자리다.
#[test]
fn take_place_shape_on_a_later_line_leaves_the_lines_above() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, &"가나다 라마바 ".repeat(20))
        .unwrap();
    let tops = |doc: &HwpDocument| -> Vec<f64> {
        let layout = json(&doc.get_page_text_layout_native(0).unwrap());
        let mut tops: Vec<f64> = layout["runs"]
            .as_array()
            .unwrap()
            .iter()
            .map(|run| run["y"].as_f64().unwrap())
            .collect();
        tops.dedup();
        tops
    };
    let before = tops(&doc);
    assert!(before.len() > 2);
    let made = json(
        &doc.create_shape_control_native(
            0,
            0,
            70,
            30000,
            3000,
            0,
            0,
            false,
            "TopAndBottom",
            "rectangle",
            false,
            false,
            &[],
        )
        .unwrap(),
    );
    let control = made["controlIdx"].as_u64().unwrap() as usize;
    doc.set_shape_properties_native(
        0,
        0,
        control,
        r#"{"vertRelTo":"Para","horzRelTo":"Para","vertOffset":0,"horzOffset":0}"#,
    )
    .unwrap();
    let check = |doc: &HwpDocument, how: &str| {
        let now = tops(doc);
        assert_eq!(now.len(), before.len(), "{how}");
        assert!((now[0] - before[0]).abs() < 0.2, "{how} 첫 줄 {now:?}");
        for (now, top) in now.iter().zip(&before).skip(1) {
            assert!((now - top - 40.0).abs() < 0.2, "{how} {now} {top}");
        }
        let b = json(&doc.get_shape_bbox(0, 0, control as u32).unwrap());
        assert!(
            (b["y"].as_f64().unwrap() - before[1]).abs() < 0.8,
            "{how} 도형 {b}"
        );
    };
    check(&doc, "넣은 뒤");
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        check(&HwpDocument::from_bytes(&bytes).unwrap(), "다시 연 뒤");
    }
}

fn text_top(doc: &HwpDocument, needle: char) -> f64 {
    let layout = json(&doc.get_page_text_layout_native(0).unwrap());
    layout["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|run| run["text"].as_str().unwrap().contains(needle))
        .unwrap_or_else(|| panic!("글 {needle}: {layout}"))["y"]
        .as_f64()
        .unwrap()
}

/// 쪽에 그린 띠(두께 4px 사각형)의 (왼쪽, 위, 너비).
fn drawn_band(doc: &HwpDocument) -> Option<(f64, f64, f64)> {
    use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
    fn find(node: &RenderNode) -> Option<(f64, f64, f64)> {
        if matches!(node.node_type, RenderNodeType::Rectangle(_))
            && (node.bbox.height - 4.0).abs() < 0.2
        {
            return Some((node.bbox.x, node.bbox.y, node.bbox.width));
        }
        node.children.iter().find_map(find)
    }
    find(&doc.build_page_render_tree(0).unwrap().root)
}

fn insert_band(doc: &mut HwpDocument, para: usize, path: &[(usize, usize, usize)]) -> usize {
    let made = json(
        &doc.create_shape_control_by_path_native(
            0,
            para,
            path,
            0,
            (1, 300),
            (0, 0),
            false,
            "TopAndBottom",
            "para-band",
            (false, false),
            &[],
            None,
        )
        .unwrap(),
    );
    made["controlIdx"].as_u64().unwrap() as usize
}

/// 한/글 12.30은 표 캡션의 띠를 캡션 문단 너비로 그 위끝에 놓고, 첫 줄을 띠 두께만큼 아래
/// (`vertpos=300`)에 저장한다. 표도 그만큼 내려간다.
#[test]
fn caption_band_spans_the_caption_and_pushes_its_text_and_the_table() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let table = json(&doc.create_table_native(0, 0, 0, 1, 1).unwrap());
    let para = table["paraIdx"].as_u64().unwrap() as usize;
    let control = table["controlIdx"].as_u64().unwrap() as usize;
    doc.set_table_properties_native(
        0,
        para,
        control,
        r#"{"hasCaption":true,"captionDirection":2}"#,
    )
    .unwrap();
    doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, "칸")
        .unwrap();
    let path = [(control, 65534, 0)];
    doc.insert_text_in_cell_by_path(0, para, &path, 0, "캡션")
        .unwrap();
    let before = (text_top(&doc, '캡'), text_top(&doc, '칸'));
    assert!(before.0 < before.1, "위 캡션 {before:?}");
    let band = insert_band(&mut doc, para, &path);
    let check = |doc: &HwpDocument, how: &str| {
        let (x, y, width) = drawn_band(doc).unwrap_or_else(|| panic!("{how} 띠가 없다"));
        let bbox = json(&doc.get_table_bbox(0, para as u32, control as u32).unwrap());
        assert!(
            (width - bbox["width"].as_f64().unwrap()).abs() < 4.0,
            "{how} 너비 {width} {bbox}"
        );
        assert!((x - bbox["x"].as_f64().unwrap()).abs() < 4.0, "{how} {x}");
        assert!((y - before.0).abs() < 0.2, "{how} 띠 {y} {before:?}");
        assert!(
            (text_top(doc, '캡') - before.0 - 4.0).abs() < 0.2,
            "{how} 캡션 글 {} {before:?}",
            text_top(doc, '캡')
        );
        assert!(
            (text_top(doc, '칸') - before.1 - 4.0).abs() < 0.2,
            "{how} 표 {} {before:?}",
            text_top(doc, '칸')
        );
    };
    check(&doc, "넣은 뒤");
    doc.insert_text_in_cell_by_path(0, para, &path, 2, "글")
        .unwrap();
    check(&doc, "타자 뒤");
    for (how, bytes) in [
        ("HWP", doc.export_hwp_native().unwrap()),
        ("HWPX", doc.export_hwpx_native().unwrap()),
    ] {
        check(&HwpDocument::from_bytes(&bytes).unwrap(), how);
    }
    doc.delete_cell_shape_control_by_path_native(
        0,
        para,
        &format!(r#"[{{"controlIndex":{control},"cellIndex":65534,"cellParaIndex":0}}]"#),
        band,
    )
    .unwrap();
    assert!(drawn_band(&doc).is_none());
    assert!((text_top(&doc, '캡') - before.0).abs() < 0.2, "지운 뒤");
    assert!((text_top(&doc, '칸') - before.1).abs() < 0.2, "지운 뒤 표");
}

/// 각주의 띠도 글자처럼 취급하지 않는 자리차지 개체라 각주 글이 그 아래에 선다.
#[test]
fn footnote_band_floats_and_pushes_the_note_text() {
    use rhwp::model::control::Control;
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "본문").unwrap();
    doc.insert_footnote_native(0, 0, 2).unwrap();
    let note = doc.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .position(|control| matches!(control, Control::Footnote(_)))
        .unwrap();
    doc.insert_text_in_footnote_native(0, 0, note, 0, 2, "주석")
        .unwrap();
    insert_band(&mut doc, 0, &[(note, 0, 0)]);
    let check = |doc: &HwpDocument, how: &str| {
        let (_, y, width) = drawn_band(doc).unwrap_or_else(|| panic!("{how} 띠가 없다"));
        assert!(width > 500.0, "{how} 너비 {width}");
        assert!(
            (text_top(doc, '주') - y - 4.0).abs() < 0.2,
            "{how} 글 {} 띠 {y}",
            text_top(doc, '주')
        );
        let Control::Footnote(footnote) = &doc.document().sections[0].paragraphs[0].controls[note]
        else {
            panic!("각주");
        };
        assert_eq!(
            footnote.paragraphs[0].line_segs[0].vertical_pos, 300,
            "{how}"
        );
    };
    check(&doc, "넣은 뒤");
    doc.insert_text_in_footnote_native(0, 0, note, 0, 4, "글")
        .unwrap();
    check(&doc, "타자 뒤");
    for (how, bytes) in [
        ("HWP", doc.export_hwp_native().unwrap()),
        ("HWPX", doc.export_hwpx_native().unwrap()),
    ] {
        check(&HwpDocument::from_bytes(&bytes).unwrap(), how);
    }
}

/// 둘째 문단에 위 1000·아래 500HU 간격과 두께 `height`의 띠를 둔 네 문단 문서.
fn spaced_band_doc(height: u32) -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    for (para, text) in ["가", "나", "다", "라"].iter().enumerate() {
        doc.insert_text_native(0, para, 0, text).unwrap();
        if para < 3 {
            doc.split_paragraph_native(0, para, 1, None).unwrap();
        }
    }
    doc.apply_para_format_native(0, 1, r#"{"spacingBefore":2000,"spacingAfter":1000}"#)
        .unwrap();
    doc.create_shape_control_native(
        0,
        1,
        0,
        1,
        height,
        0,
        0,
        false,
        "TopAndBottom",
        "para-band",
        false,
        false,
        &[],
    )
    .unwrap();
    doc
}

/// 첫 문단에서 잰 글줄 위끝이 한/글이 저장한 `vertpos`와 같은지 본다.
fn assert_hancom_rows(doc: &HwpDocument, rows: [i32; 4], label: &str) {
    let first = text_top(doc, '가');
    for (needle, vertpos) in ['나', '다', '라'].into_iter().zip(&rows[1..]) {
        let drawn = (text_top(doc, needle) - first) * 75.0;
        assert!(
            (drawn - f64::from(vertpos - rows[0])).abs() < 15.0,
            "{label} {needle}: {drawn} / 한/글 {vertpos}"
        );
    }
}

/// 한/글 12.30은 위 간격이 있는 문단의 글을 간격과 개체 높이 가운데 큰 쪽만큼만 내린다.
/// 간격 안에 든 얇은 띠는 글도 다음 문단도 밀지 않는다.
#[test]
fn spaced_paragraph_moves_by_the_larger_of_its_gap_and_the_shape() {
    for (height, rows) in [(300, [0, 2600, 4700, 6300]), (3000, [0, 4600, 6700, 8300])] {
        let mut doc = spaced_band_doc(height);
        assert_hancom_rows(&doc, rows, &format!("{height} 편집"));
        for bytes in [
            doc.export_hwp_native().unwrap(),
            doc.export_hwpx_native().unwrap(),
        ] {
            let reopened = HwpDocument::from_bytes(&bytes).unwrap();
            assert_hancom_rows(&reopened, rows, &format!("{height} 다시 열기"));
        }
        // 저장 줄이 한/글 것이어도 도형 높이를 다음 문단에 또 더하지 않는다.
        let mut stored = doc.document().clone();
        for (para, vertpos) in stored.sections[0].paragraphs.iter_mut().zip(rows) {
            for line in &mut para.line_segs {
                line.vertical_pos = vertpos;
                line.tag = 393_216;
            }
            para.layout_float_band = false;
        }
        doc.set_document(stored);
        assert_hancom_rows(&doc, rows, &format!("{height} 한/글 저장 줄"));
    }
}

/// 한/글 12.30은 구역 첫 문단의 위 간격도 둔다(간격 1000 → `vertpos=1000`).
#[test]
fn first_paragraph_keeps_its_gap_while_editing_and_after_reopening() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "가").unwrap();
    doc.split_paragraph_native(0, 0, 1, None).unwrap();
    doc.insert_text_native(0, 1, 0, "나").unwrap();
    let before = (text_top(&doc, '가'), text_top(&doc, '나'));
    let moved = |doc: &HwpDocument| {
        (
            (text_top(doc, '가') - before.0) * 75.0,
            (text_top(doc, '나') - before.1) * 75.0,
        )
    };
    let check = |doc: &HwpDocument, gap: f64, how: &str| {
        let (first, second) = moved(doc);
        assert!(
            (first - gap).abs() < 15.0 && (second - gap).abs() < 15.0,
            "{how}: 첫 문단 {first}, 둘째 {second} / {gap}"
        );
    };
    doc.apply_para_format_native(0, 0, r#"{"spacingBefore":2000}"#)
        .unwrap();
    check(&doc, 1000.0, "간격을 준 뒤");
    doc.insert_text_native(0, 0, 1, "다").unwrap();
    check(&doc, 1000.0, "타자 뒤");
    for (how, bytes) in [
        ("HWP", doc.export_hwp_native().unwrap()),
        ("HWPX", doc.export_hwpx_native().unwrap()),
    ] {
        check(&HwpDocument::from_bytes(&bytes).unwrap(), 1000.0, how);
    }
    doc.apply_para_format_native(0, 0, r#"{"spacingBefore":0}"#)
        .unwrap();
    check(&doc, 0.0, "간격을 지운 뒤");
}

/// 칸 첫 문단도 위 간격 1000과 띠 300·3000 가운데 큰 쪽만큼 내려간다(한/글 12.30 `vertpos` 1000·3000).
#[test]
fn first_cell_paragraph_moves_by_the_larger_of_its_gap_and_the_shape() {
    for (height, first) in [(300, 1000.0), (3000, 3000.0)] {
        let mut doc = HwpDocument::create_empty();
        doc.create_blank_document_native().unwrap();
        let table = json(&doc.create_table_native(0, 0, 0, 1, 1).unwrap());
        let para = table["paraIdx"].as_u64().unwrap() as usize;
        let control = table["controlIdx"].as_u64().unwrap() as usize;
        doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, "가")
            .unwrap();
        doc.split_paragraph_in_cell_native(0, para, control, 0, 0, 1, None)
            .unwrap();
        doc.insert_text_in_cell_native(0, para, control, 0, 1, 0, "나")
            .unwrap();
        let origin = text_top(&doc, '가');
        doc.apply_para_format_in_cell_native(
            0,
            para,
            control,
            0,
            0,
            r#"{"spacingBefore":2000,"spacingAfter":1000}"#,
        )
        .unwrap();
        doc.create_shape_control_by_path_native(
            0,
            para,
            &[(control, 0, 0)],
            0,
            (1, height),
            (0, 0),
            false,
            "TopAndBottom",
            "para-band",
            (false, false),
            &[],
            None,
        )
        .unwrap();
        let check = |doc: &HwpDocument, how: &str| {
            let tops = ['가', '나'].map(|needle| (text_top(doc, needle) - origin) * 75.0);
            assert!(
                (tops[0] - first).abs() < 15.0 && (tops[1] - first - 2100.0).abs() < 15.0,
                "{height} {how}: {tops:?} / 한/글 {first}"
            );
        };
        check(&doc, "편집");
        for (how, bytes) in [
            ("HWP", doc.export_hwp_native().unwrap()),
            ("HWPX", doc.export_hwpx_native().unwrap()),
        ] {
            check(&HwpDocument::from_bytes(&bytes).unwrap(), how);
        }
    }
}

/// 그림 캡션의 띠는 HWPX로 저장해 다시 열어도 캡션 글을 띠 두께만큼 민다.
#[test]
fn picture_caption_band_still_pushes_its_text_after_reopening() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "본문").unwrap();
    let picture = json(
        &doc.insert_picture_native(
            0,
            0,
            0,
            &[],
            include_bytes!("../../assets/logo/logo-16.png"),
            9600,
            9600,
            16,
            16,
            "png",
            "그림",
            None,
            None,
        )
        .unwrap(),
    );
    let control = picture["controlIdx"].as_u64().unwrap() as usize;
    doc.set_picture_properties_native(
        0,
        0,
        control,
        r#"{"hasCaption":true,"captionDirection":"Bottom"}"#,
    )
    .unwrap();
    let path = [(control, 0, 0)];
    doc.insert_text_in_cell_by_path(0, 0, &path, 0, "캡")
        .unwrap();
    let before = text_top(&doc, '캡');
    insert_band(&mut doc, 0, &path);
    let check = |doc: &HwpDocument, how: &str| {
        let top = text_top(doc, '캡');
        assert!((top - before - 4.0).abs() < 0.2, "{how}: {before} → {top}");
    };
    check(&doc, "넣은 뒤");
    for (how, bytes) in [
        ("HWP", doc.export_hwp_native().unwrap()),
        ("HWPX", doc.export_hwpx_native().unwrap()),
    ] {
        check(&HwpDocument::from_bytes(&bytes).unwrap(), how);
    }
}
