//! 관계형. 글 뒤로 글상자 안을 누르면 글상자 글과 그 위의 본문·칸 글 가운데 어디에 캐럿을 두는지 본다.
//!
//! 입력 `tests/fixtures/behind_textbox_click/`과 누른 자리는 한컴 12.30 Mac(2026-12-05)에서 누르고 글자를 쳐
//! 저장한 자리다. 누른 줄과 글자에 가까운 글로 갔고, 글자가 겹치면 본문·칸 글이 글상자 글보다 먼저였다.
//! 전에는 글상자가 늘 이겨 그 위의 본문을 누를 수 없었다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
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
    let hit: Value = serde_json::from_str(&core.hit_test_native(0, x, y).unwrap()).unwrap();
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
