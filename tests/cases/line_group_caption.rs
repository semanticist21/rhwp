//! 직선·연결선·묶음 캡션. 한컴 12.30은 새로 그린 이 개체들을 그림과 함께 세어 "그림 N"을 달고,
//! 칸 안에서도 캡션을 그린다. 세로선처럼 좁은 개체의 위·아래 캡션은 1440HU 줄로 나누고 개체 폭에서 자른다.
//! 입력 `tests/fixtures/line_group_caption`은 한컴 12.30이 저장한 문서이고, 기대 좌표는 그 PDF에서 쟀다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::text_clip::ClipCommand;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use rhwp::wasm_api::HwpDocument;
use serde_json::{json, Value};

const CAPTION: usize = 65534;

/// 한컴 PDF에서 잰 캡션 첫 글자 왼쪽과 글줄 위끝(px). 글줄 위끝은 PDF 글자 상자 위에서 2.8px 아래다.
const HANCOM: &[(&str, f64, f64)] = &[
    ("그림 1 la", 120.0, 444.6),
    ("그림 2 ra", 266.7, 178.0),
    ("그림 4 ga", 120.0, 311.3),
    ("그림 5 gkid", 400.0, 311.3),
    ("그림 6 lb", 266.7, 444.6),
    ("그림 8 rb", 533.4, 444.6),
    ("그림 9 cl", 120.3, 200.1),
    ("cg", 120.3, 286.2),
    ("last", 113.4, 374.0),
];

fn parse(text: String) -> Value {
    serde_json::from_str(&text).unwrap()
}

fn blank() -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "가나다라").unwrap();
    doc
}

/// 첫 문단의 `at`번째 글자 앞에 떠 있는 도형을 넣고 컨트롤 번호를 준다. 글자 차례가 곧 문서 차례다.
fn add(doc: &mut HwpDocument, kind: &str, at: u32, w: u32, h: u32) -> usize {
    let made = parse(
        doc.create_shape_control(
            &json!({"sectionIdx":0,"paraIdx":0,"charOffset":at,"shapeType":kind,"width":w,"height":h,
                "horzOffset":9000 + at * 11000,"vertOffset":12000,"treatAsChar":false,"textWrap":"InFrontOfText"})
            .to_string(),
        )
        .unwrap(),
    );
    made["controlIdx"].as_u64().unwrap() as usize
}

fn set(doc: &mut HwpDocument, control: usize, props: Value) {
    let done = doc
        .set_shape_properties_native(0, 0, control, &props.to_string())
        .unwrap();
    assert_eq!(parse(done)["ok"], true);
}

fn numbering(doc: &HwpDocument, control: usize) -> String {
    parse(doc.get_shape_properties_native(0, 0, control).unwrap())["numberingType"]
        .as_str()
        .unwrap()
        .to_string()
}

struct Line {
    text: String,
    x: f64,
    y: f64,
    clip: Option<(f64, f64)>,
}

/// 쪽의 캡션 글줄. 글, 왼쪽 위, 가로 자름 범위.
fn caption_lines(doc: &HwpDocument) -> Vec<Line> {
    fn walk(node: &RenderNode, clip: Option<(f64, f64)>, out: &mut Vec<Line>) {
        let clip = node.paint_clip.as_ref().map_or(clip, |clips| {
            let xs = clips[0].commands.iter().filter_map(|c| match c {
                ClipCommand::Move(x, _) | ClipCommand::Line(x, _) => Some(*x),
                _ => None,
            });
            Some(xs.fold((f64::MAX, f64::MIN), |(l, r), x| (l.min(x), r.max(x))))
        });
        if matches!(node.node_type, RenderNodeType::TextLine(_)) {
            let mut text = String::new();
            let mut caption = false;
            for child in &node.children {
                if let RenderNodeType::TextRun(run) = &child.node_type {
                    text.push_str(run.display_text.as_deref().unwrap_or(&run.text));
                    caption |= run
                        .cell_context
                        .as_ref()
                        .and_then(|c| c.path.last())
                        .is_some_and(|last| last.cell_index == CAPTION);
                }
            }
            if caption {
                out.push(Line {
                    text: text.trim().to_string(),
                    x: node.bbox.x,
                    y: node.bbox.y,
                    clip,
                });
            }
        }
        node.children.iter().for_each(|c| walk(c, clip, out));
    }
    let mut out = Vec::new();
    walk(&doc.build_page_render_tree(0).unwrap().root, None, &mut out);
    out
}

fn texts(doc: &HwpDocument) -> Vec<String> {
    let mut texts: Vec<_> = caption_lines(doc).into_iter().map(|l| l.text).collect();
    texts.sort();
    texts
}

fn both_formats(doc: &mut HwpDocument) -> [HwpDocument; 2] {
    [
        HwpDocument::from_bytes(&doc.export_hwp_native().unwrap()).unwrap(),
        HwpDocument::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap(),
    ]
}

#[test]
fn new_lines_connectors_and_groups_count_as_pictures() {
    let mut doc = blank();
    let mut last = 0;
    for (kind, at) in [("rectangle", 1), ("line", 2), ("connector-straight", 3)] {
        last = add(&mut doc, kind, at, 5000, 2500);
        assert_eq!(numbering(&doc, last), "Picture", "{kind}");
    }
    set(&mut doc, last, json!({"hasCaption":true}));
    assert_eq!(texts(&doc), ["그림 3"]);
    let first = add(&mut doc, "line", 0, 5000, 2500);
    assert_eq!(
        texts(&doc),
        ["그림 4"],
        "앞에 넣은 캡션 없는 직선도 번호를 차지한다"
    );
    let picture = parse(
        doc.insert_picture(
            0, 0, 0, "", b"\x89PNG", 5000, 2500, 1, 1, "png", "", None, None,
        )
        .unwrap(),
    )["controlIdx"]
        .as_u64()
        .unwrap() as usize;
    assert_eq!(texts(&doc), ["그림 5"], "앞에 넣은 그림도 뒤 번호를 민다");
    doc.delete_picture_control_native(0, 0, picture).unwrap();
    assert_eq!(texts(&doc), ["그림 4"]);
    let made = parse(
        doc.group_shapes_native(0, &[(0, first), (0, first + 1)])
            .unwrap(),
    );
    let group = made["controlIdx"].as_u64().unwrap() as usize;
    assert_eq!(numbering(&doc, group), "Picture");
    set(&mut doc, group, json!({"hasCaption":true}));
    assert_eq!(texts(&doc), ["그림 1", "그림 3"], "묶음은 하나로 센다");
    for reopened in both_formats(&mut doc) {
        assert_eq!(texts(&reopened), ["그림 1", "그림 3"]);
    }
    set(&mut doc, group, json!({"hasCaption":false}));
    doc.ungroup_shape_native(0, 0, group).unwrap();
    assert_eq!(texts(&doc), ["그림 4"]);
}

#[test]
fn a_group_with_an_unnumbered_member_and_saved_none_stay_unnumbered() {
    let mut doc = blank();
    let line = add(&mut doc, "line", 0, 5000, 2500);
    add(&mut doc, "line", 1, 5000, 2500);
    set(&mut doc, line, json!({"numberingType":"None"}));
    for mut reopened in both_formats(&mut doc) {
        assert_eq!(numbering(&reopened, line), "None");
        set(&mut reopened, line, json!({"hasCaption":true}));
        assert_eq!(
            reopened
                .get_text_in_cell_native(0, 0, line, CAPTION, 0, 0, 9)
                .unwrap(),
            ""
        );
        let made = parse(
            reopened
                .group_shapes_native(0, &[(0, line), (0, line + 1)])
                .unwrap(),
        );
        let group = made["controlIdx"].as_u64().unwrap() as usize;
        assert_eq!(numbering(&reopened, group), "None");
    }
}

/// 칸 안 직선 캡션은 직선 아래에 그리고 칸을 키우며, 누르면 그 캡션에 캐럿이 들고 친 글이 두 형식에 남는다.
#[test]
fn a_line_caption_inside_a_cell_is_drawn_and_edited() {
    for inline in [true, false] {
        let mut doc = blank();
        let table = parse(doc.create_table_native(0, 0, 0, 1, 1).unwrap());
        let (para, control) = (
            table["paraIdx"].as_u64().unwrap() as u32,
            table["controlIdx"].as_u64().unwrap() as u32,
        );
        let cell = json!([{"controlIndex":control,"cellIndex":0,"cellParaIndex":0}]).to_string();
        let made = parse(
            doc.create_shape_control(
                &json!({"sectionIdx":0,"paraIdx":para,"cellPath":serde_json::from_str::<Value>(&cell).unwrap(),
                    "charOffset":0,"shapeType":"line","width":8000,"height":2500,"treatAsChar":inline,
                    "textWrap":"Square"})
                .to_string(),
            )
            .unwrap(),
        );
        let inner = made["controlIdx"].as_u64().unwrap() as u32;
        let set = |doc: &mut HwpDocument, props: Value| {
            doc.set_cell_shape_properties_by_path(0, para, &cell, inner, &props.to_string())
                .unwrap();
        };
        set(
            &mut doc,
            json!({"vertRelTo":"Para","horzRelTo":"Para","vertOffset":0,"horzOffset":0,"restrictInPage":true}),
        );
        let row = |doc: &HwpDocument| {
            let boxes = parse(
                doc.get_table_cell_bboxes_by_path_native(0, para as usize, &cell)
                    .unwrap(),
            );
            (
                boxes[0]["y"].as_f64().unwrap(),
                boxes[0]["h"].as_f64().unwrap(),
            )
        };
        let before = row(&doc).1;
        set(
            &mut doc,
            json!({"hasCaption":true,"captionDirection":"Bottom"}),
        );
        let caption = json!([
            {"controlIndex":control,"cellIndex":0,"cellParaIndex":0},
            {"controlIndex":inner,"cellIndex":CAPTION,"cellParaIndex":0}
        ])
        .to_string();
        doc.insert_text_in_cell_by_path_api(0, para, &caption, 4, " 설명")
            .unwrap();
        let check = |doc: &HwpDocument, label: &str| {
            let label = format!("{label} inline={inline}");
            let lines = caption_lines(doc);
            assert_eq!(texts(doc), ["그림 1 설명"], "{label}");
            let (top, height) = row(doc);
            // 간격 850 + 줄 1000HU
            assert!(
                height > before + 20.0,
                "{label}: 칸이 캡션까지 자란다 {before} → {height}"
            );
            assert!(
                lines[0].y > top + 2500.0 / 75.0 && lines[0].y + 13.0 <= top + height + 0.5,
                "{label}: 캡션은 직선 아래, 칸 안에 든다 {} {top} {height}",
                lines[0].y
            );
            let hit = parse(
                doc.hit_test_native(0, lines[0].x + 2.0, lines[0].y + 6.0)
                    .unwrap(),
            );
            assert_eq!(
                hit["cellPath"].as_array().unwrap().len(),
                2,
                "{label} {hit}"
            );
            assert_eq!(hit["cellPath"][1]["cellIndex"], CAPTION, "{label} {hit}");
        };
        check(&doc, "편집");
        let [hwp, hwpx] = both_formats(&mut doc);
        check(&hwp, "HWP");
        check(&hwpx, "HWPX");
    }
}

/// 세로선은 폭이 1HU라 한컴처럼 글을 1440HU 줄로 나누고 선 폭에서 잘라, 글이 자리만 차지한다.
#[test]
fn a_vertical_line_caption_wraps_at_the_minimum_width_and_is_clipped_to_the_line() {
    let mut doc = blank();
    let line = add(&mut doc, "line", 0, 0, 6000);
    set(&mut doc, line, json!({"horzOffset":12000}));
    set(&mut doc, line, json!({"hasCaption":true}));
    doc.insert_text_in_cell_native(0, 0, line, CAPTION, 0, 4, " 가나")
        .unwrap();
    let hancom =
        HwpDocument::from_bytes(include_bytes!("../fixtures/line_group_caption/narrow.hwpx"))
            .unwrap();
    for (doc, count) in [(&doc, 5), (&hancom, 3)] {
        let clipped: Vec<_> = caption_lines(doc)
            .into_iter()
            .filter(|l| (l.x - 12000.0 / 75.0).abs() < 0.5)
            .collect();
        assert_eq!(clipped.len(), count);
        for l in &clipped {
            let (left, right) = l.clip.unwrap();
            assert!((right - left - 1.0 / 75.0).abs() < 1e-6, "{left} {right}");
        }
    }
    // 폭 1000HU 직선은 그 폭에서, 가로선은 자르지 않는다.
    let clip = |text: &str| {
        caption_lines(&hancom)
            .into_iter()
            .find(|l| l.text == text)
            .unwrap()
            .clip
    };
    assert!(clip("그림 4").is_none());
}

/// 한컴 12.30 저장본. 번호는 캡션 없는 직선·묶음까지 문서 차례로 세고, 번호 종류가 없음이면 1이다.
/// 묶음 속 개체의 캡션은 한컴이 저장할 때 버린다.
#[test]
fn hancom_line_and_group_captions_open_with_the_same_numbers_and_places() {
    // (글, PDF에서 잰 글자 왼쪽 px)
    for bytes in [
        &include_bytes!("../fixtures/line_group_caption/numbering.hwpx")[..],
        &include_bytes!("../fixtures/line_group_caption/numbering.hwp")[..],
    ] {
        let doc = HwpDocument::from_bytes(bytes).unwrap();
        let lines = caption_lines(&doc);
        for (text, x, y) in HANCOM {
            let l = lines
                .iter()
                .find(|l| l.text == *text)
                .unwrap_or_else(|| panic!("{text}: {:?}", texts(&doc)));
            assert!(
                (l.x - x).abs() < 1.0 && (l.y - y).abs() < 1.5,
                "{text}: 한컴 ({x}, {y}) 우리 ({}, {})",
                l.x,
                l.y
            );
        }
        // 칸 안 묶음의 캡션을 누르면 칸 → 묶음 캡션 경로다.
        let cg = lines.iter().find(|l| l.text == "cg").unwrap();
        let hit = parse(doc.hit_test_native(0, cg.x + 2.0, cg.y + 6.0).unwrap());
        assert_eq!(hit["cellPath"][1]["cellIndex"], CAPTION, "{hit}");
    }
}

/// 글자처럼 취급·자리차지 직선에 캡션을 달면 한컴처럼 간격 850과 캡션 한 줄 1000HU만큼 글과 뒤 문단을 민다.
#[test]
fn adding_a_caption_opens_room_in_the_text() {
    for (inline, wrap) in [(true, "Square"), (false, "TopAndBottom")] {
        let mut doc = blank();
        doc.split_paragraph_native(0, 0, 4, None).unwrap();
        doc.insert_text_native(0, 1, 0, "뒤").unwrap();
        let made = parse(
            doc.create_shape_control(
                &json!({"sectionIdx":0,"paraIdx":0,"charOffset":0,"shapeType":"line","width":5000,"height":2500,
                    "treatAsChar":inline,"textWrap":wrap})
                .to_string(),
            )
            .unwrap(),
        );
        let line = made["controlIdx"].as_u64().unwrap() as usize;
        set(
            &mut doc,
            line,
            json!({"vertRelTo":"Para","horzRelTo":"Column","vertOffset":0,"horzOffset":0}),
        );
        // (직선 위끝, 뒤 문단 글줄 위끝)
        let places = |doc: &HwpDocument| {
            fn walk(node: &RenderNode, out: &mut (f64, f64)) {
                match &node.node_type {
                    RenderNodeType::Line(_) => out.0 = node.bbox.y,
                    RenderNodeType::TextRun(run) if run.text == "뒤" => out.1 = node.bbox.y,
                    _ => {}
                }
                node.children.iter().for_each(|c| walk(c, out));
            }
            let mut out = (0.0, 0.0);
            walk(&doc.build_page_render_tree(0).unwrap().root, &mut out);
            out
        };
        let before = places(&doc);
        for (side, shift) in [("Bottom", 0.0), ("Top", 1850.0 / 75.0)] {
            set(
                &mut doc,
                line,
                json!({"hasCaption":true,"captionDirection":side}),
            );
            let label = format!("inline={inline} {side}");
            let [hwp, hwpx] = both_formats(&mut doc);
            for (doc, form) in [(&doc, "편집"), (&hwp, "HWP"), (&hwpx, "HWPX")] {
                let after = places(doc);
                assert!(
                    (after.0 - before.0 - shift).abs() < 1.0,
                    "{label} {form}: 직선 {before:?} → {after:?}"
                );
                assert!(
                    (after.1 - before.1 - 1850.0 / 75.0).abs() < 1.0,
                    "{label} {form}: 뒤 문단 {before:?} → {after:?}"
                );
            }
        }
        set(&mut doc, line, json!({"hasCaption":false}));
        let removed = places(&doc);
        assert!(
            (removed.0 - before.0).abs() < 1.0 && (removed.1 - before.1).abs() < 1.0,
            "inline={inline}: 캡션을 빼면 되돌아온다 {before:?} → {removed:?}"
        );
    }
}

/// 한컴 PDF에서 잰 (쪽, 글, 왼쪽, 글줄 위끝) px. `Lf0`은 직선 캡션, `LF0`은 그 문단의 글이다. H는 가로선, G는 묶음이고
/// 0~3은 아래·위·왼쪽·오른쪽 캡션이다. 끝의 a·b는 칸 안 글자처럼 취급·자리차지 개체다. 쪽 끝에 딱 맞는 `GF2`부터는
/// 캡션이 없는 도형 문단도 우리가 다음 쪽으로 넘기므로 뺀다.
#[rustfmt::skip]
const HANCOM_FLOW: &[(u32, &str, f64, f64)] = &[
    (1, "Lf0", 113.4, 444.9), (1, "LF0", 113.4, 458.2), (1, "Lf1", 113.4, 479.6), (1, "LF1", 113.4, 537.6),
    (1, "Lf2", 113.4, 559.0), (1, "LF2", 113.4, 592.3), (1, "Lf3", 191.5, 613.6), (1, "LF3", 113.4, 647.0),
    (1, "Hf0", 113.4, 679.6), (1, "HF0", 113.4, 692.9), (1, "Hf1", 113.4, 714.2), (1, "HF1", 113.4, 739.0),
    (1, "HF2", 113.4, 760.3), (1, "HF3", 113.4, 781.7), (1, "Gf0", 113.4, 847.6), (1, "GF0", 113.4, 860.9),
    (1, "Gf1", 113.4, 882.4), (1, "GF1", 113.4, 940.3),
    (4, "La", 120.3, 261.9), (4, "LA", 186.9, 255.2), (4, "Lb", 386.9, 261.9), (4, "LB", 386.9, 275.2),
    (4, "Ha", 120.3, 311.6), (4, "HA", 186.9, 310.0), (4, "Hb", 386.9, 311.6), (4, "HB", 386.9, 325.1),
    (4, "Ga", 120.3, 394.8), (4, "GA", 186.9, 388.1), (4, "Gb", 386.9, 394.8), (4, "GB", 386.9, 408.1),
];

#[test]
fn captioned_lines_and_groups_that_take_a_band_push_text_like_hancom() {
    let doc = HwpDocument::from_bytes(include_bytes!("../fixtures/line_group_caption/flow.hwpx"))
        .unwrap();
    assert_eq!(doc.page_count(), 5);
    fn runs(node: &RenderNode, out: &mut Vec<(String, f64, f64)>) {
        if let RenderNodeType::TextLine(_) = node.node_type {
            for child in &node.children {
                if let RenderNodeType::TextRun(run) = &child.node_type {
                    // 10pt 글줄의 기준선은 위끝에서 11.33px 아래다. 개체로 커진 줄도 글 자리로 잰다.
                    let top = child.bbox.y + run.baseline - 11.33;
                    out.push((run.text.trim().to_string(), child.bbox.x, top));
                }
            }
        }
        node.children.iter().for_each(|c| runs(c, out));
    }
    let mut wrong = Vec::new();
    for page in [1, 4] {
        let mut found = Vec::new();
        runs(&doc.build_page_render_tree(page).unwrap().root, &mut found);
        for (_, text, x, y) in HANCOM_FLOW.iter().filter(|row| row.0 == page) {
            match found.iter().find(|run| run.0 == *text) {
                Some(run) if (run.1 - x).abs() < 1.0 && (run.2 - y).abs() < 1.6 => {}
                run => wrong.push(format!("{text}: 한컴 ({x}, {y}) 우리 {run:?}")),
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// 한컴 12.30은 칸 안 문단 기준 자리차지·어울림 직선의 캡션만큼 행을 키운다. 안 여백 141HU·직선 1500HU·
/// 간격 850HU·캡션 한 줄 1000HU·안 여백 141HU = 3632HU(48.4px).
#[test]
fn a_floating_line_caption_grows_its_cell_row() {
    for wrap in ["TopAndBottom", "Square"] {
        floating_line_caption_grows_its_cell_row(wrap);
    }
}

fn floating_line_caption_grows_its_cell_row(wrap: &str) {
    let mut doc = blank();
    let table = parse(doc.create_table_native(0, 0, 0, 2, 1).unwrap());
    let (para, control) = (
        table["paraIdx"].as_u64().unwrap() as u32,
        table["controlIdx"].as_u64().unwrap() as u32,
    );
    let path = json!([{"controlIndex":control,"cellIndex":0,"cellParaIndex":0}]);
    let cell = path.to_string();
    let made = parse(
        doc.create_shape_control(
            &json!({"sectionIdx":0,"paraIdx":para,"cellPath":path,"charOffset":0,"shapeType":"line",
                "width":12000,"height":1500,"treatAsChar":false,"textWrap":wrap})
            .to_string(),
        )
        .unwrap(),
    );
    let inner = made["controlIdx"].as_u64().unwrap() as u32;
    let set = |doc: &mut HwpDocument, props: Value| {
        doc.set_cell_shape_properties_by_path(0, para, &cell, inner, &props.to_string())
            .unwrap();
    };
    set(
        &mut doc,
        json!({"vertRelTo":"Para","horzRelTo":"Para","vertOffset":0,"horzOffset":0,"restrictInPage":true}),
    );
    // (첫 칸 위끝·높이, 직선 위끝)
    let places = |doc: &HwpDocument| {
        fn line(node: &RenderNode) -> Option<f64> {
            match &node.node_type {
                RenderNodeType::Line(line) if line.control_index.is_some() => Some(node.bbox.y),
                _ => node.children.iter().find_map(line),
            }
        }
        let boxes = parse(
            doc.get_table_cell_bboxes_by_path_native(0, para as usize, &cell)
                .unwrap(),
        );
        (
            boxes[0]["y"].as_f64().unwrap(),
            boxes[0]["h"].as_f64().unwrap(),
            line(&doc.build_page_render_tree(0).unwrap().root).unwrap(),
        )
    };
    let bare = places(&doc).1;
    for side in ["Bottom", "Top"] {
        set(&mut doc, json!({"hasCaption":true,"captionDirection":side}));
        let [hwp, hwpx] = both_formats(&mut doc);
        for (doc, form) in [(&doc, "편집"), (&hwp, "HWP"), (&hwpx, "HWPX")] {
            let (top, height, line) = places(doc);
            let label = format!("{wrap} {side} {form}: 캡션 없이 {bare}, 있으면 {height}");
            assert!((height - 3632.0 / 75.0).abs() < 0.6, "{label}");
            let caption = &caption_lines(doc)[0];
            assert!(
                caption.y >= top && caption.y + 13.0 <= top + height,
                "{label}: 캡션 {}",
                caption.y
            );
            // 캡션이 직선(높이 20px)을 덮지 않는다.
            if side == "Bottom" {
                assert!(
                    caption.y >= line + 20.0,
                    "{label}: 직선 {line} 캡션 {}",
                    caption.y
                );
            } else {
                assert!(
                    line >= caption.y + 13.0,
                    "{label}: 직선 {line} 캡션 {}",
                    caption.y
                );
            }
        }
    }
    set(&mut doc, json!({"hasCaption":false}));
    assert!(
        (places(&doc).1 - bare).abs() < 0.6,
        "캡션을 빼면 되돌아온다"
    );
}

/// `cell-rows.hwpx`를 연 한컴 12.30 Mac 화면에서 잰 행 높이(px, 오차 0.5). 행마다 칸 안 직선(높이 1500HU)의 배치·캡션이 다르다.
/// 종이 기준 자리차지 직선의 두 행(번호 13·14)은 뺀다. 한컴은 직선만큼도 키우지 않아 17.0px인데 우리는 직선만큼 키운다.
const HANCOM_CELL_ROWS: [(usize, &str, f64); 14] = [
    (0, "자리차지, 아래", 48.3),
    (1, "자리차지, 위", 48.5),
    (2, "자리차지, 아래, 글", 61.7),
    (3, "자리차지, 위, 글", 62.1),
    (4, "자리차지, 왼쪽", 23.7),
    (5, "자리차지, 아래, 칸 밖으로 나감", 17.0),
    (6, "글 앞, 아래", 48.3),
    (7, "글 앞, 위", 48.5),
    (8, "자리차지, 아래, 세로 1000HU", 61.9),
    (9, "자리차지, 아래, 바깥 여백 300HU", 56.7),
    (10, "어울림, 아래", 48.5),
    (11, "어울림, 위", 48.3),
    (12, "자리차지, 캡션 없음", 23.9),
    (15, "글 앞, 종이 기준, 아래", 17.0),
];

#[test]
fn captioned_lines_in_cells_grow_their_rows_like_hancom() {
    let bytes = include_bytes!("../fixtures/line_group_caption/cell-rows.hwpx");
    let mut opened = HwpDocument::from_bytes(bytes).unwrap();
    let [hwp, hwpx] = both_formats(&mut opened);
    let mut wrong = Vec::new();
    for (doc, form) in [(&opened, "연 문서"), (&hwp, "HWP"), (&hwpx, "HWPX")] {
        let table = doc.document().sections[0].paragraphs[0]
            .controls
            .iter()
            .position(|control| matches!(control, rhwp::model::control::Control::Table(_)))
            .unwrap();
        let path = json!([{"controlIndex":table,"cellIndex":0,"cellParaIndex":0}]).to_string();
        let boxes = parse(
            doc.get_table_cell_bboxes_by_path_native(0, 0, &path)
                .unwrap(),
        );
        for (row, name, height) in HANCOM_CELL_ROWS {
            let ours = boxes[row]["h"].as_f64().unwrap();
            if (ours - height).abs() > 0.7 {
                wrong.push(format!("{form} {row} {name}: 한컴 {height} 우리 {ours}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
