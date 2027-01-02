//! 본문 세로쓰기(쪽 > 글자 방향 설정): 한컴 12.30 Mac 저장본을 읽고 같은 값으로 다시 쓰며,
//! 본문을 눕힌 쪽에 짜 오른쪽 열부터 세로로 세운다(tests/fixtures/vertical_section/README.md).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

fn open(name: &str) -> DocumentCore {
    DocumentCore::from_bytes(
        &std::fs::read(format!("tests/fixtures/vertical_section/{name}")).unwrap(),
    )
    .unwrap()
}

fn direction(core: &DocumentCore) -> (u8, bool) {
    let sd = &core.document().sections[0].section_def;
    (sd.text_direction, sd.vertical_header)
}

fn body_runs(core: &DocumentCore) -> Vec<(String, f64, f64, f64)> {
    fn walk(node: &RenderNode, in_body: bool, out: &mut Vec<(String, f64, f64, f64)>) {
        let in_body = in_body || matches!(node.node_type, RenderNodeType::Body { .. });
        if let (true, RenderNodeType::TextRun(run)) = (in_body, &node.node_type) {
            if !run.text.trim().is_empty() {
                assert!(run.is_vertical, "세로 본문 글자: {}", run.text);
                out.push((run.text.clone(), node.bbox.x, node.bbox.y, run.rotation));
            }
        }
        for child in &node.children {
            walk(child, in_body, out);
        }
    }
    let tree = core.build_page_render_tree(0).unwrap();
    let mut out = Vec::new();
    walk(&tree.root, false, &mut out);
    out
}

#[test]
fn hancom_vertical_section_reads_and_survives_both_formats() {
    for (name, expected) in [
        ("lie.hwpx", (1, false)),
        ("lie.hwp", (1, false)),
        ("upright.hwpx", (2, false)),
        ("upright_header.hwpx", (2, true)),
        ("upright_header.hwp", (2, true)),
    ] {
        let core = open(name);
        assert_eq!(direction(&core), expected, "{name}");
        let json = core.get_section_def_native(0).unwrap();
        assert!(
            json.contains(&format!("\"textDirection\":{}", expected.0)),
            "{json}"
        );
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let again = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(direction(&again), expected, "{name} 다시 열기");
        }
    }
}

#[test]
fn vertical_body_columns_run_right_to_left_top_down() {
    let core = open("lie.hwpx");
    let runs = body_runs(&core);
    let first = runs.iter().find(|r| r.0 == "세").expect("첫 글자");
    let second = runs.iter().find(|r| r.0 == "로").expect("둘째 글자");
    // 한 열 안에서는 아래로 내려간다.
    assert!(
        (first.1 - second.1).abs() < 0.5 && second.2 > first.2,
        "{first:?} {second:?}"
    );
    // 첫 열은 오른쪽 여백(눕힌 쪽의 위 여백 20mm ≈ 75.6px) 안에 있다. A4 폭 793.7px.
    assert!(
        first.1 > 793.7 - 75.6 - 20.0 && first.1 < 793.7 - 75.6,
        "{first:?}"
    );
    // 첫 글자는 위 여백 30mm와 머리말 15mm 아래(≈170px)에서 시작한다.
    assert!((first.2 - 170.1).abs() < 2.0, "{first:?}");
    // 둘째 문단은 왼쪽 열이다.
    let next = runs.iter().find(|r| r.0 == "둘").expect("둘째 문단");
    assert!(next.1 < first.1 - 10.0, "{next:?}");
    // 영문 눕힘: 영문은 돌리고 한글은 세운다.
    assert_eq!(runs.iter().find(|r| r.0 == "H").unwrap().3, 90.0);
    assert_eq!(first.3, 0.0);
}

#[test]
fn upright_latin_stands_and_takes_a_full_cell() {
    let core = open("upright.hwpx");
    let runs = body_runs(&core);
    let h = runs.iter().position(|r| r.0 == "H").unwrap();
    assert_eq!(runs[h].3, 0.0, "영문 세움");
    let step = runs[h + 1].2 - runs[h].2;
    assert!(
        (step - 13.3).abs() < 0.5,
        "영숫자도 한 칸(10pt) 내려간다: {step}"
    );
}

#[test]
fn setting_text_direction_reflows_columns_to_column_length() {
    let mut core = DocumentCore::from_bytes(
        &std::fs::read("tests/fixtures/vertical_section/lie.hwpx").unwrap(),
    )
    .unwrap();
    let width =
        |core: &DocumentCore| core.document().sections[0].paragraphs[1].line_segs[0].segment_width;
    core.set_section_def_native(0, r#"{"textDirection":0}"#)
        .unwrap();
    // 가로쓰기 본문 폭: 용지 폭 - 왼쪽·오른쪽 여백.
    assert!((width(&core) - 42520).abs() < 10, "{}", width(&core));
    core.set_section_def_native(0, r#"{"textDirection":2,"verticalHeader":true}"#)
        .unwrap();
    assert_eq!(direction(&core), (2, true));
    // 한컴 저장본처럼 열 길이 = 용지 높이 - 왼쪽·오른쪽 여백(머리말도 세로면 빼지 않는다).
    assert!((width(&core) - 67176).abs() < 10, "{}", width(&core));
    let json = core.get_section_def_native(0).unwrap();
    assert!(json.contains("\"verticalHeader\":true"), "{json}");
    let again = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    assert_eq!(direction(&again), (2, true));
    assert!(core
        .set_section_def_native(0, r#"{"textDirection":3}"#)
        .is_err());
}

fn value(text: String) -> serde_json::Value {
    serde_json::from_str(&text).expect("JSON")
}

fn vertical_doc() -> rhwp::wasm_api::HwpDocument {
    rhwp::wasm_api::HwpDocument::from_bytes(
        &std::fs::read("tests/fixtures/vertical_section/lie.hwpx").unwrap(),
    )
    .unwrap()
}

/// 캐럿 (x, y, 폭, 높이). 세로 본문 캐럿은 글자 칸 위 변의 가로 막대다.
fn bar(doc: &rhwp::wasm_api::HwpDocument, para: usize, offset: usize) -> (f64, f64, f64, f64) {
    let c = value(doc.get_cursor_rect_native(0, para, offset).unwrap());
    assert_eq!(c["vertical"], true, "세로 캐럿: {c}");
    let f = |k: &str| c[k].as_f64().unwrap();
    (f("x"), f("y"), f("width"), f("height"))
}

#[test]
fn vertical_body_caret_is_a_bar_moving_down_the_column() {
    let doc = vertical_doc();
    let (x0, y0, w0, h0) = bar(&doc, 0, 0);
    let (x1, y1, w1, _) = bar(&doc, 0, 1);
    // 첫 열(오른쪽)의 첫 글자 칸 위, 다음 자리는 한 칸 아래 같은 열이다.
    assert!(x0 > 793.7 - 75.6 - 25.0 && x0 < 793.7 - 75.6, "{x0}");
    assert!((y0 - 170.1).abs() < 2.0, "{y0}");
    assert!(w0 > 10.0 && (w0 - w1).abs() < 0.1 && (x0 - x1).abs() < 0.1);
    assert!((y1 - y0 - h0).abs() < 0.5, "{y0} {y1} {h0}");
    // 문단 끝은 마지막 글자 칸 아래 변이다.
    let len = doc.document().sections[0].paragraphs[0]
        .text
        .chars()
        .count();
    let (xe, ye, _, _) = bar(&doc, 0, len);
    assert!((xe - x0).abs() < 0.1 && ye > y1 + 100.0, "{xe} {ye}");
}

#[test]
fn vertical_body_line_moves_go_to_the_next_column_keeping_height() {
    let doc = vertical_doc();
    // 둘째 문단은 두 열이다(65자에서 넘어간다). 다음 줄은 왼쪽 열, 같은 높이다.
    let (x, y, _, _) = bar(&doc, 1, 10);
    let moved = value(
        doc.move_vertical(0, 1, 10, 1, y, u32::MAX, 0, 0, 0)
            .unwrap(),
    );
    assert_eq!(moved["paragraphIndex"], 1, "{moved}");
    let offset = moved["charOffset"].as_u64().unwrap() as usize;
    assert!(offset > 65, "{moved}");
    let (nx, ny, _, _) = bar(&doc, 1, offset);
    assert!(
        nx < x - 10.0 && (ny - y).abs() < 10.0,
        "{x},{y} -> {nx},{ny}"
    );
    assert_eq!(moved["vertical"], true);
    // 앞 줄로 돌아오면 첫 문단(오른쪽 열)으로 넘어간다.
    let back = value(
        doc.move_vertical(0, 1, 3, -1, -1.0, u32::MAX, 0, 0, 0)
            .unwrap(),
    );
    assert_eq!(back["paragraphIndex"], 0, "{back}");
    let (bx, by, _, _) = bar(&doc, 0, back["charOffset"].as_u64().unwrap() as usize);
    let (x3, y3, _, _) = bar(&doc, 1, 3);
    assert!(bx > x3 + 10.0 && (by - y3).abs() < 10.0, "{back}");
}

#[test]
fn vertical_body_selection_and_clicks_follow_columns() {
    let doc = vertical_doc();
    let (x0, y0, w0, _) = bar(&doc, 0, 0);
    let (_, y3, _, _) = bar(&doc, 0, 3);
    let rects = value(doc.get_selection_rects(0, 0, 0, 0, 3).unwrap());
    let rects = rects.as_array().unwrap();
    assert_eq!(rects.len(), 1, "{rects:?}");
    let r = &rects[0];
    let f = |k: &str| r[k].as_f64().unwrap();
    assert!(
        (f("x") - x0).abs() < 0.2 && (f("width") - w0).abs() < 0.2,
        "{r}"
    );
    assert!(
        (f("y") - y0).abs() < 0.2 && (f("y") + f("height") - y3).abs() < 0.5,
        "{r}"
    );
    // 두 열에 걸친 선택은 열마다 한 상자다.
    let both = value(doc.get_selection_rects(0, 1, 60, 1, 70).unwrap());
    assert_eq!(both.as_array().unwrap().len(), 2, "{both}");

    // 글자 아래 반을 누르면 그 뒤, 열 끝 아래 빈자리를 누르면 그 열의 끝이다.
    let (_, y2, _, h2) = bar(&doc, 0, 2);
    let hit = value(
        doc.hit_test_native(0, x0 + w0 / 2.0, y2 + h2 * 0.75)
            .unwrap(),
    );
    assert_eq!(
        (hit["paragraphIndex"].as_u64(), hit["charOffset"].as_u64()),
        (Some(0), Some(3)),
        "{hit}"
    );
    let len = doc.document().sections[0].paragraphs[0]
        .text
        .chars()
        .count() as u64;
    let below = value(doc.hit_test_native(0, x0 + w0 / 2.0, 1000.0).unwrap());
    assert_eq!(
        (
            below["paragraphIndex"].as_u64(),
            below["charOffset"].as_u64()
        ),
        (Some(0), Some(len)),
        "{below}"
    );
}

#[test]
fn vertical_periods_and_commas_stand_at_the_top_right_of_their_cell() {
    // 한컴 12.30: 마침표·쉼표(., 。, ,)는 영문 눕힘에서도 돌리지 않고 。、 모양으로 칸 오른쪽 위에 둔다.
    let core = open("lie.hwpx");
    let runs = body_runs(&core);
    let da = runs.iter().position(|r| r.0 == "다").unwrap();
    let stop = &runs[da + 1];
    assert_eq!((stop.0.as_str(), stop.3), ("\u{3002}", 0.0), "{stop:?}");
    assert!(
        stop.1 > runs[da].1 + 3.0,
        "칸 오른쪽: {stop:?} {:?}",
        runs[da]
    );
    let commas: Vec<_> = runs.iter().filter(|r| r.0 == "\u{3001}").collect();
    assert_eq!(commas.len(), 2, "{runs:?}");
    assert!(commas.iter().all(|r| r.3 == 0.0));
}

/// 머리말·꼬리말·쪽 번호(가운데 아래)·각주를 넣은 세로 본문(영문 눕힘) 쪽.
fn vertical_page_areas(vertical_header: bool) -> DocumentCore {
    let mut core = open("lie.hwpx");
    core.set_section_def_native(
        0,
        &format!(r#"{{"textDirection":1,"verticalHeader":{vertical_header}}}"#),
    )
    .unwrap();
    for is_header in [true, false] {
        core.create_header_footer_native(0, is_header, 0).unwrap();
        core.insert_text_in_header_footer_native(0, is_header, 0, 0, 0, "머리글")
            .unwrap();
    }
    core.set_page_number_position_native(0, 5, 0, false)
        .unwrap();
    let note = value(core.insert_footnote_native(0, 0, 4).unwrap());
    let control = note["controlIdx"].as_u64().unwrap() as usize;
    core.insert_text_in_footnote_native(0, 0, control, 0, 0, "각주글")
        .unwrap();
    core
}

/// 영역 노드 안의 (글자, x, y, 세로 여부).
fn area_runs(node: &RenderNode, out: &mut Vec<(String, f64, f64, bool)>) {
    if let RenderNodeType::TextRun(run) = &node.node_type {
        if !run.text.trim().is_empty() {
            out.push((run.text.clone(), node.bbox.x, node.bbox.y, run.is_vertical));
        }
    }
    for child in &node.children {
        area_runs(child, out);
    }
}

fn page_areas(core: &DocumentCore) -> Vec<(&'static str, Vec<(String, f64, f64, bool)>)> {
    let tree = core.build_page_render_tree(0).unwrap();
    let mut out = Vec::new();
    for node in &tree.root.children {
        let kind = match node.node_type {
            RenderNodeType::Header => "header",
            RenderNodeType::Footer => "footer",
            RenderNodeType::FootnoteArea => "footnote",
            RenderNodeType::Body { .. } => "body",
            _ => continue,
        };
        let mut runs = Vec::new();
        area_runs(node, &mut runs);
        out.push((kind, runs));
    }
    out
}

fn runs_of<'a>(
    areas: &'a [(&'static str, Vec<(String, f64, f64, bool)>)],
    kind: &str,
) -> &'a [(String, f64, f64, bool)] {
    &areas
        .iter()
        .find(|a| a.0 == kind)
        .unwrap_or_else(|| panic!("{kind}"))
        .1
}

#[test]
fn vertical_footnote_is_a_column_left_of_the_body_with_a_vertical_separator() {
    // 한컴 12.30: 각주는 본문 왼쪽 끝에서 위에서 아래로 쓴 열이고, 그 오른쪽에 세로 구분선이 있다.
    let core = vertical_page_areas(false);
    let areas = page_areas(&core);
    let body_left = runs_of(&areas, "body")
        .iter()
        .map(|r| r.1)
        .fold(f64::MAX, f64::min);
    let note = runs_of(&areas, "footnote");
    let ga = note.iter().find(|r| r.0 == "각").expect("각주 글");
    let geul = note.iter().find(|r| r.0 == "글").expect("각주 글");
    assert!(ga.3 && geul.3, "{note:?}");
    assert!((ga.1 - geul.1).abs() < 0.5 && geul.2 > ga.2, "{note:?}");
    assert!(ga.1 < body_left, "{ga:?} 본문 왼쪽 {body_left}");
    let tree = core.build_page_render_tree(0).unwrap();
    let area = tree
        .root
        .children
        .iter()
        .find(|n| matches!(n.node_type, RenderNodeType::FootnoteArea))
        .unwrap();
    assert!(area.bbox.height > area.bbox.width, "{:?}", area.bbox);
    let separator = area
        .children
        .iter()
        .find_map(|n| match &n.node_type {
            RenderNodeType::Line(line) => Some((line.x1, line.y1, line.x2, line.y2)),
            _ => None,
        })
        .expect("구분선");
    assert!(
        (separator.0 - separator.2).abs() < 0.5 && separator.3 > separator.1 + 20.0,
        "{separator:?}"
    );
    assert!(
        separator.0 > ga.1,
        "구분선은 각주 열 오른쪽: {separator:?} {ga:?}"
    );
}

#[test]
fn horizontal_header_stays_on_top_when_only_the_body_is_vertical() {
    let areas = page_areas(&vertical_page_areas(false));
    let header = runs_of(&areas, "header");
    assert!(
        !header.is_empty() && header.iter().all(|r| !r.3),
        "{header:?}"
    );
    let body_top = runs_of(&areas, "body")
        .iter()
        .map(|r| r.2)
        .fold(f64::MAX, f64::min);
    assert!(header.iter().all(|r| r.2 < body_top), "{header:?}");
}

#[test]
fn vertical_header_footer_and_page_number_stand_in_the_side_margins() {
    // 한컴 12.30: 머리말은 본문 오른쪽, 꼬리말은 본문 왼쪽 여백의 세로 열이고,
    // 가운데 아래 쪽 번호는 왼쪽 여백의 세로 가운데에 있다.
    let areas = page_areas(&vertical_page_areas(true));
    let body = runs_of(&areas, "body");
    let body_left = body.iter().map(|r| r.1).fold(f64::MAX, f64::min);
    let body_right = body.iter().map(|r| r.1).fold(f64::MIN, f64::max);
    let body_top = body.iter().map(|r| r.2).fold(f64::MAX, f64::min);
    let header = runs_of(&areas, "header");
    assert_eq!(header.len(), 3, "{header:?}");
    assert!(header.iter().all(|r| r.3 && r.1 > body_right), "{header:?}");
    assert!((header[0].1 - header[2].1).abs() < 0.5 && header[2].2 > header[0].2);
    assert!(
        (header[0].2 - body_top).abs() < 5.0,
        "{header:?} {body_top}"
    );
    let footer = runs_of(&areas, "footer");
    let (text, number): (Vec<_>, Vec<_>) = footer.iter().partition(|r| r.0 != "1");
    assert_eq!(text.len(), 3, "{footer:?}");
    assert!(text.iter().all(|r| r.3 && r.1 < body_left), "{footer:?}");
    let number = number.first().expect("쪽 번호");
    assert!(number.3 && number.1 < body_left, "{number:?}");
    // A4 높이 1122.5px의 가운데.
    assert!((number.2 - 561.0).abs() < 30.0, "{number:?}");
}

#[test]
fn clicks_in_vertical_page_areas_pick_the_letter_down_the_column() {
    let core = vertical_page_areas(true);
    let areas = page_areas(&core);
    for (kind, text) in [
        ("header", ["머", "리", "글"]),
        ("footer", ["머", "리", "글"]),
        ("footnote", ["각", "주", "글"]),
    ] {
        let runs = runs_of(&areas, kind);
        let letters = text.map(|letter| runs.iter().find(|run| run.0 == letter).unwrap());
        let step = letters[1].2 - letters[0].2;
        let click = |x: f64, y: f64| {
            let hit = match kind {
                "footnote" => core.hit_test_in_footnote_native(0, x, y),
                _ => core.hit_test_in_header_footer_native(0, kind == "header", x, y),
            };
            let hit = value(hit.unwrap());
            assert_eq!(hit["hit"], true, "{kind}: {hit}");
            hit["charOffset"].as_u64().unwrap()
        };
        let start = click(letters[0].1 + 1.0, letters[0].2 + 1.0);
        for (index, letter) in letters.iter().enumerate() {
            let before = start + index as u64;
            for x in [letter.1 + 1.0, letter.1 + step * 0.8] {
                assert_eq!(
                    click(x, letter.2 + step * 0.2),
                    before,
                    "{kind}: {letter:?}"
                );
                assert_eq!(
                    click(x, letter.2 + step * 0.8),
                    before + 1,
                    "{kind}: {letter:?}"
                );
            }
        }
    }
}

const MM: f64 = 25.4 / 96.0;

/// 본문의 (종류, x, y, 폭, 높이) mm. 종류는 "table"·"image".
fn body_objects(core: &DocumentCore, page: u32) -> Vec<(&'static str, f64, f64, f64, f64)> {
    fn walk(node: &RenderNode, out: &mut Vec<(&'static str, f64, f64, f64, f64)>) {
        let kind = match node.node_type {
            RenderNodeType::Table(_) => Some("table"),
            RenderNodeType::Image(_) => Some("image"),
            _ => None,
        };
        if let Some(kind) = kind {
            let b = node.bbox;
            out.push((kind, b.x * MM, b.y * MM, b.width * MM, b.height * MM));
        }
        for child in &node.children {
            walk(child, out);
        }
    }
    let tree = core.build_page_render_tree(page).unwrap();
    let mut out = Vec::new();
    for node in &tree.root.children {
        if matches!(node.node_type, RenderNodeType::Body { .. }) {
            walk(node, &mut out);
        }
    }
    out
}

#[test]
fn inline_table_and_picture_stand_upright_across_their_column() {
    // 한컴 12.30: 글자처럼 둔 개체는 돌리지 않고 세운다. 열 두께는 개체 폭 + 좌우 여백(표 9070),
    // 열을 따라서는 개체 높이만큼 나아가며, 개체는 열 가운데에 선다.
    let core = open("objects.hwpx");
    let objects = body_objects(&core, 0);
    let tables: Vec<_> = objects.iter().filter(|o| o.0 == "table").collect();
    assert_eq!(tables.len(), 1, "{objects:?}");
    let t = tables[0];
    let near = |a: f64, b: f64| (a - b).abs() < 1.0;
    assert!(near(t.1, 94.9) && near(t.1 + t.3, 125.0), "표 가로: {t:?}");
    assert!(near(t.2, 46.4) && near(t.2 + t.4, 66.3), "표 세로: {t:?}");
    // 그림(9600): 쪽 오른쪽 190mm에서 3200 HU 들어간 9600 두께 열의 가운데, 본문 위 45mm부터.
    let image = objects.iter().find(|o| o.0 == "image").expect("그림");
    assert!(
        near(
            image.1 + image.3 / 2.0,
            190.0 - 3200.0 / 7200.0 * 25.4 - 9600.0 / 7200.0 * 25.4 / 2.0
        ),
        "그림: {image:?}"
    );
    assert!(
        near(image.3, 9600.0 / 7200.0 * 25.4) && near(image.4, image.3),
        "그림 크기: {image:?}"
    );
    assert!(near(image.2, 45.0), "그림 위: {image:?}");
    // 표 다음 열은 표 열(9070) 왼쪽에 선다.
    let bracket = body_runs(&core)
        .into_iter()
        .find(|r| r.0 == "괄")
        .expect("괄");
    assert!(near(bracket.1 * MM, 88.8), "괄: {bracket:?}");
}

#[test]
fn wide_inline_table_takes_a_page_of_its_own() {
    // 한컴 12.30: 폭 148mm 표는 열 두께 42520이라 혼자 2쪽에 서고 뒤 문단은 3쪽으로 간다.
    let core = open("objects_wide.hwpx");
    assert_eq!(core.page_count(), 3);
    assert!(body_objects(&core, 0).iter().all(|o| o.0 != "table"));
    let tables: Vec<_> = body_objects(&core, 1)
        .into_iter()
        .filter(|o| o.0 == "table")
        .collect();
    assert_eq!(tables.len(), 1, "{tables:?}");
    assert!(
        (tables[0].3 - 41954.0 / 7200.0 * 25.4).abs() < 1.0,
        "{tables:?}"
    );
}

#[test]
fn editing_beside_an_inline_table_keeps_its_column_thickness() {
    // 편집 재조판도 표를 세운 크기로 줄을 나눈다: 줄 높이(열 두께)는 표 폭 + 좌우 여백이다.
    let mut core = open("objects.hwpx");
    core.insert_text_native(0, 5, 0, "가").unwrap();
    let para = &core.document().sections[0].paragraphs[5];
    let thickest = para.line_segs.iter().map(|s| s.line_height).max();
    assert_eq!(thickest, Some(9070), "{:?}", para.line_segs);
}

/// 본문 글자 런 (글자, x, y) mm — 가로로 선 캡션 글자도 든다.
fn body_texts(core: &DocumentCore) -> Vec<(String, f64, f64)> {
    fn walk(node: &RenderNode, in_body: bool, out: &mut Vec<(String, f64, f64)>) {
        let in_body = in_body || matches!(node.node_type, RenderNodeType::Body { .. });
        if let (true, RenderNodeType::TextRun(run)) = (in_body, &node.node_type) {
            if !run.text.trim().is_empty() {
                out.push((run.text.clone(), node.bbox.x * MM, node.bbox.y * MM));
            }
        }
        for child in &node.children {
            walk(child, in_body, out);
        }
    }
    let mut out = Vec::new();
    walk(
        &core.build_page_render_tree(0).unwrap().root,
        false,
        &mut out,
    );
    out
}

#[test]
fn captions_stand_with_their_upright_objects() {
    // 한컴 12.30: 캡션은 개체와 함께 가로로 선다. 그림 왼쪽 캡션은 열 두께에 들어가고(18954 =
    // 그림 9600 + 캡션 8504 + 간격 850) 그림은 그 열 오른쪽에, 표 아래 캡션은 표 밑에 놓인다.
    let core = open("captions.hwpx");
    let near = |a: f64, b: f64, tolerance: f64| (a - b).abs() < tolerance;
    let hu = |v: f64| v / 7200.0 * 25.4;
    let objects = body_objects(&core, 0);
    let image = objects.iter().find(|o| o.0 == "image").expect("그림");
    let column_right = 190.0 - hu(3200.0);
    assert!(
        near(image.1 + image.3, column_right, 1.0),
        "그림: {image:?}"
    );
    let texts = body_texts(&core);
    let caption_left = texts
        .iter()
        .filter(|t| t.0.contains('그') && t.1 < image.1)
        .map(|t| t.1)
        .reduce(f64::min)
        .expect("그림 캡션");
    assert!(
        near(caption_left, column_right - hu(18954.0), 1.5),
        "그림 캡션 {caption_left}"
    );
    let table = objects.iter().find(|o| o.0 == "table").expect("표");
    assert!(
        near(table.1, 61.8, 1.0) && near(table.1 + table.3, 91.8, 1.0),
        "표: {table:?}"
    );
    let caption = texts.iter().find(|t| t.0.contains('표')).expect("표 캡션");
    assert!(
        caption.2 > table.2 + table.4 && near(caption.1, table.1, 2.0),
        "표 캡션: {caption:?}"
    );
    // 표 다음 열은 표 열(9070) 왼쪽: 190 - 37224 HU에서 끝나는 1000 두께 열.
    let bracket = texts.iter().find(|t| t.0 == "괄").expect("괄");
    assert!(
        near(bracket.1, 190.0 - hu(37224.0) - hu(1000.0), 1.0),
        "괄: {bracket:?}"
    );
}

#[test]
fn editing_beside_a_captioned_picture_counts_its_side_caption() {
    let mut core = open("captions.hwpx");
    core.insert_text_native(0, 2, 0, "가").unwrap();
    let para = &core.document().sections[0].paragraphs[2];
    let thickest = para.line_segs.iter().map(|s| s.line_height).max();
    assert_eq!(thickest, Some(18954), "{:?}", para.line_segs);
}

#[test]
fn clicking_a_cell_of_an_upright_table_enters_that_cell() {
    // 세운 표의 칸을 누르면 그 칸에 들어가고, 칸 캐럿도 세운 표 안에 선다.
    let core = open("objects.hwpx");
    let table = *body_objects(&core, 0)
        .iter()
        .find(|o| o.0 == "table")
        .expect("표");
    let px = |mm: f64| mm / MM;
    let hit = value(
        core.hit_test_native(0, px(table.1 + 2.0), px(table.2 + 2.0))
            .unwrap(),
    );
    assert_eq!(hit["parentParaIndex"].as_u64(), Some(5), "{hit}");
    assert_eq!(hit["cellIndex"].as_u64(), Some(0), "{hit}");
    let caret = value(
        core.get_cursor_rect_in_cell_native(0, 5, 0, 0, 0, 0)
            .unwrap(),
    );
    let (x, y) = (
        caret["x"].as_f64().unwrap() * MM,
        caret["y"].as_f64().unwrap() * MM,
    );
    assert!(
        x >= table.1
            && x <= table.1 + table.3 / 2.0
            && y >= table.2
            && y <= table.2 + table.4 / 2.0,
        "칸 캐럿 ({x}, {y}) 표 {table:?}"
    );
}

/// 영문 세움 구역의 주석과 세로 머리말은 본문처럼 글자마다 한 칸씩 내려가며 열을 나눈다. 한컴 12.30은 세로
/// 구역의 각주 줄 길이를 본문 열 길이(58672)로 저장한다(`objects.hwpx`). 각주·미주 스타일은 둘째 줄부터
/// 1310을 들여 쓰므로 10pt 글자는 그 열에 57자씩 든다.
/// 가로 글자 폭으로 나누면 영문이 좁아서 한 열에 칠십 자 가까이 들어가 쪽 아래로 넘친다.
#[test]
fn vertical_notes_and_headers_break_by_vertical_advance() {
    use rhwp::model::control::Control;
    use rhwp::model::paragraph::Paragraph;
    let text = "가A".repeat(90);
    fn starts(paragraphs: &[Paragraph]) -> Vec<u32> {
        paragraphs[0]
            .line_segs
            .iter()
            .map(|line| line.text_start)
            .collect()
    }
    let notes = |core: &DocumentCore| -> Vec<Vec<u32>> {
        core.document().sections[0]
            .paragraphs
            .iter()
            .flat_map(|para| &para.controls)
            .filter_map(|control| match control {
                Control::Footnote(note) => Some(starts(&note.paragraphs)),
                Control::Endnote(note) => Some(starts(&note.paragraphs)),
                _ => None,
            })
            .collect()
    };
    let breaks_at_cells = |lines: &[u32], cells: u32, name: &str| {
        // 첫 열에는 번호가 들고 끝 열은 남은 글이다.
        let middle: Vec<u32> = lines.windows(2).map(|w| w[1] - w[0]).skip(1).collect();
        assert!(
            !middle.is_empty() && middle.iter().all(|count| *count == cells),
            "{name}: {lines:?}"
        );
    };
    let mut core = open("lie.hwpx");
    core.set_section_def_native(0, r#"{"textDirection":2,"verticalHeader":false}"#)
        .unwrap();
    for endnote in [false, true] {
        let made = value(
            if endnote {
                core.insert_endnote_native(0, 1, 0)
            } else {
                core.insert_footnote_native(0, 0, 4)
            }
            .unwrap(),
        );
        let control = made["controlIdx"].as_u64().unwrap() as usize;
        core.insert_text_in_footnote_native(0, usize::from(endnote), control, 0, 2, &text)
            .unwrap();
    }
    let typed = notes(&core);
    assert_eq!(typed.len(), 2);
    for lines in &typed {
        breaks_at_cells(lines, 57, "친 주석");
    }
    // 우리가 쓴 HWPX에는 우리가 나눈 줄이 없다. 다시 열 때도 같은 열로 나눈다.
    for bytes in [
        core.export_hwpx_native().unwrap(),
        core.export_hwp_native().unwrap(),
    ] {
        assert_eq!(notes(&DocumentCore::from_bytes(&bytes).unwrap()), typed);
    }
    // 가로로 바꿨다가 되돌리면 이미 있는 주석도 그때마다 다시 나눈다.
    core.set_section_def_native(0, r#"{"textDirection":0}"#)
        .unwrap();
    assert_ne!(notes(&core), typed);
    core.set_section_def_all_native(r#"{"textDirection":2}"#)
        .unwrap();
    assert_eq!(notes(&core), typed);

    // 머리말·꼬리말도 세로로 쓰면 열이 그만큼 길다(67176).
    let mut core = open("lie.hwpx");
    core.set_section_def_native(0, r#"{"textDirection":2,"verticalHeader":true}"#)
        .unwrap();
    core.create_header_footer_native(0, true, 0).unwrap();
    core.insert_text_in_header_footer_native(0, true, 0, 0, 0, &text)
        .unwrap();
    let header = core.document().sections[0]
        .paragraphs
        .iter()
        .flat_map(|para| &para.controls)
        .find_map(|control| match control {
            Control::Header(header) => Some(starts(&header.paragraphs)),
            _ => None,
        })
        .unwrap();
    breaks_at_cells(&header, 67, "머리말");
}
