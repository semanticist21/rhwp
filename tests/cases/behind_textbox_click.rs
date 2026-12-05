//! 관계형. 글 뒤로 글상자 안을 누르면 글상자 글과 그 위의 본문·칸 글 가운데 어디에 캐럿을 두는지 본다.
//!
//! 입력 `tests/fixtures/behind_textbox_click/`과 누른 자리는 한컴 12.30 Mac(2026-12-05)에서 누르고 글자를 쳐
//! 저장한 자리다. 누른 줄과 글자에 가까운 글로 갔고, 글자가 겹치면 본문·칸 글이 글상자 글보다 먼저였다.
//! 전에는 글상자가 늘 이겨 그 위의 본문을 누를 수 없었다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::wasm_api::HwpDocument;
use serde_json::Value;

#[derive(Debug, PartialEq)]
enum At {
    Body(u64),
    Cell(u64),
    Box(u64),
    CellBox(u64),
}
use At::*;

fn load(name: &str) -> DocumentCore {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/behind_textbox_click")
        .join(name);
    DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap()
}

fn press(core: &DocumentCore, x: f64, y: f64) -> At {
    at(&core.hit_test_native(0, x, y).unwrap())
}

fn at(hit: &str) -> At {
    let hit: Value = serde_json::from_str(hit).unwrap();
    let paragraph = hit["paragraphIndex"].as_u64().unwrap();
    match hit["cellPath"].as_array().map_or(0, Vec::len) {
        0 => Body(paragraph),
        1 if hit["isTextBox"] == true => Box(paragraph),
        1 => Cell(paragraph),
        _ => CellBox(paragraph),
    }
}

#[test]
fn click_shares_a_behind_text_box_between_body_and_box_text() {
    let mut core = load("body-and-cell.hwpx");
    assert_eq!(
        press(&core, 367.0, 207.0),
        Box(1),
        "본문 줄 오른쪽 상자 글자"
    );
    assert_eq!(press(&core, 367.0, 291.0), Box(5), "본문 글 아래 상자 글자");

    // 한컴이 Enter로 글상자에 들어가며 세로 가운데로 바꾼 뒤의 클릭이다.
    core.set_shape_properties_native(0, 1, 0, r#"{"tbVerticalAlign":"Center"}"#)
        .unwrap();
    assert_eq!(press(&core, 553.0, 328.6), Body(9), "빈 본문 줄 높이");
    assert!(
        matches!(press(&core, 367.0, 270.0), Box(_)),
        "상자 줄 사이의 글자 아래"
    );
    assert_eq!(press(&core, 131.4, 204.3), Body(3), "본문 글자");
}

#[test]
fn click_shares_a_behind_text_box_in_a_cell_with_the_cell_text() {
    let core = load("body-and-cell.hwpx");
    assert_eq!(
        press(&core, 147.0, 464.3),
        Cell(1),
        "칸 글자와 겹친 상자 글자"
    );
    assert_eq!(
        press(&core, 203.0, 488.6),
        CellBox(2),
        "칸 글 오른쪽 상자 글자"
    );
    assert_eq!(press(&core, 281.0, 535.7), CellBox(2), "두 글의 아래");

    let core = load("cell-rows.hwpx");
    assert_eq!(press(&core, 252.9, 251.4), Cell(3), "칸 줄만 있는 높이");
    assert_eq!(press(&core, 260.0, 191.4), CellBox(0), "두 줄이 있는 높이");
    assert_eq!(
        press(&core, 452.9, 378.6),
        Box(0),
        "본문 줄과 상자 줄이 있는 높이"
    );
    assert_eq!(press(&core, 324.0, 542.9), Box(0), "두 글의 아래");
    assert_eq!(press(&core, 324.0, 407.0), Box(0), "두 글 바로 아래");
}

#[test]
fn click_over_a_behind_text_box_with_little_text_goes_to_the_body() {
    let mut core = load("short-box-text.hwpx");
    assert_eq!(press(&core, 247.0, 244.0), Body(5), "본문 글자");
    assert_eq!(press(&core, 524.0, 292.0), Body(7), "줄 오른쪽 빈 곳");
    assert_eq!(press(&core, 381.0, 347.0), Body(9), "본문 끝 아래");

    // 글 앞으로·어울림 글상자는 안쪽을 누르면 늘 그 글이다.
    for wrap in ["InFrontOfText", "Square"] {
        core.set_shape_properties_native(0, 1, 0, &format!(r#"{{"textWrap":"{wrap}"}}"#))
            .unwrap();
        assert_eq!(press(&core, 524.0, 292.0), Box(0), "{wrap}");
        assert_eq!(press(&core, 381.0, 347.0), Box(0), "{wrap}");
    }
}

#[test]
fn hit_within_a_text_stays_in_that_text() {
    let core = load("body-and-cell.hwpx");
    let within = |x, y, parent, path: &[(usize, usize, usize)]| {
        at(&core
            .hit_test_within_native(0, x, y, Some((0, parent, path)))
            .unwrap())
    };
    let (body, text_box) = (&[][..], &[(0, 0, 0)][..]);
    // 상자 글자만 있는 자리와 본문 글자가 덮은 자리.
    assert_eq!(within(367.0, 207.0, 0, body), Body(3));
    assert_eq!(within(367.0, 207.0, 1, text_box), Box(1));
    assert_eq!(within(131.4, 204.3, 0, body), Body(3));
    assert_eq!(within(131.4, 204.3, 1, text_box), Box(1));
    // 칸 안 글상자.
    assert_eq!(within(203.0, 488.6, 14, text_box), Cell(2));
    assert_eq!(
        within(147.0, 464.3, 14, &[(0, 0, 0), (0, 0, 0)]),
        CellBox(1)
    );
}

#[test]
fn click_ignores_master_page_text() {
    let core = load("master-page-box.hwp");
    assert_eq!(press(&core, 200.0, 199.0), Body(0));
}

/// 본문 문단에 글 뒤로 글상자를 만든다.
fn behind_box(doc: &mut HwpDocument, left: u32, width: u32, text: &str) {
    let made: Value = serde_json::from_str(
        &doc.create_shape_control(&format!(
            r#"{{"sectionIdx":0,"paraIdx":0,"charOffset":0,"width":{width},"height":7000,"horzOffset":{left},"vertOffset":0,"treatAsChar":false,"textWrap":"BehindText","shapeType":"textbox"}}"#
        ))
        .unwrap(),
    )
    .unwrap();
    let index = |key: &str| made[key].as_u64().unwrap() as u32;
    let (para, control) = (index("paraIdx"), index("controlIdx"));
    doc.insert_text_in_cell(0, para, control, 0, 0, 0, text)
        .unwrap();
    let place = format!(
        r#"{{"textWrap":"BehindText","horzRelTo":"Column","vertRelTo":"Para","horzOffset":{left},"vertOffset":0}}"#
    );
    doc.set_shape_properties(0, para, control, &place).unwrap();
}

fn control_boxes(core: &DocumentCore, kind: &str) -> Vec<Value> {
    let layout: Value =
        serde_json::from_str(&core.get_page_control_layout_native(0).unwrap()).unwrap();
    layout["controls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|control| control["type"] == kind)
        .cloned()
        .collect()
}

#[test]
fn click_reaches_the_text_in_the_second_of_two_linked_boxes() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document().unwrap();
    behind_box(&mut doc, 0, 14000, &"가나다라마바사 ".repeat(60));
    behind_box(&mut doc, 24000, 14000, "");
    let linked = doc.link_text_boxes(0, 0, 2, 0, 3, false).unwrap();
    assert!(linked.contains("ok"), "{linked}");
    doc.insert_text(0, 0, 0, "본문").unwrap();
    let boxes = control_boxes(&doc, "shape");
    assert_eq!(boxes.len(), 2);
    for shape in boxes {
        let side = |key: &str| shape[key].as_f64().unwrap();
        let (x, y) = (side("x") + side("w") / 2.0, side("y") + side("h") / 2.0);
        assert_eq!(press(&doc, x, y), Box(0), "{shape}");
    }
}

/// 표의 칸을 누르면 글상자 글이나 본문 글자가 겹쳐도 그 칸이다. 표가 글상자 위에 있든 안에 있든 같다.
#[test]
fn click_in_a_cell_stays_in_the_cell_over_box_or_body_letters() {
    for (name, depth) in [("table-over-box.hwpx", 1), ("table-in-box.hwpx", 2)] {
        let core = load(name);
        let tables = control_boxes(&core, "table");
        for cell in tables[0]["cells"].as_array().unwrap() {
            let side = |key: &str| cell[key].as_f64().unwrap();
            for part in [0.2, 0.4, 0.6, 0.8] {
                let (x, y) = (side("x") + side("w") * part, side("y") + side("h") * part);
                let hit: Value =
                    serde_json::from_str(&core.hit_test_native(0, x, y).unwrap()).unwrap();
                let path = hit["cellPath"].as_array().map_or(&[][..], Vec::as_slice);
                assert_eq!(path.len(), depth, "{name} {x} {y} {hit}");
                assert_eq!(
                    path[depth - 1]["cellIndex"],
                    cell["cellIdx"],
                    "{name} {hit}"
                );
            }
        }
    }
}
