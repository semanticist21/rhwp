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
