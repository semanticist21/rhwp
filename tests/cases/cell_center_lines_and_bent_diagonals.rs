#![cfg(not(target_arch = "wasm32"))]
//! 관계형: 셀 중심선과 꺾인 대각선의 속성 비트와 그린 선을 한컴 12.30(Mac)이 저장한 표와 비교한다.
//!
//! `hancom-mac-12.30.{hwp,hwpx}`는 4×4 표를 한컴에서 열어 두 형식으로 저장한 파일이다(만든 이 이름만 바꿈).
//! 한컴은 비트 13이 켜지면 비트 8을 가로 중심선, 9를 세로 중심선으로, 꺼지면 8을 ／, 9를 ＼의 꺾은선으로
//! 쓴다. HWPX는 방향과 상관없이 centerLine="VERTICAL"이고 두 비트를 slash의 Crooked에 담는다. Windows
//! 한컴 2024 저장본(추진일정 0x2100, 대각선샘플3 0x2300, 대각선샘플 0x0240)도 같다.

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::style::CenterLine;
use rhwp::renderer::render_tree::{BoundingBox, RenderNode, RenderNodeType};
use rhwp::wasm_api::HwpDocument;
use std::io::Read;

const HWP: &[u8] = include_bytes!("../fixtures/cell_center_lines/hancom-mac-12.30.hwp");
const HWPX: &[u8] = include_bytes!("../fixtures/cell_center_lines/hancom-mac-12.30.hwpx");

/// 한컴이 저장한 칸별 속성 비트(a~p). ／는 비트 2~4, ＼는 5~7의 모양이다.
const ATTRS: [u16; 16] = [
    // 가로선, 세로선, 십자, 꺾인 ／
    0x2100, 0x2200, 0x2300, 0x0108,
    // 꺾인 ＼, 둘 다 꺾임, ／만 꺾임, ＼만 꺾임
    0x0240, 0x0348, 0x0148, 0x0248,
    // 역방향 ／, 가운데 아래 ／, 모두 ／, 가운데 위 ＼(모두 꺾임)
    0x0908, 0x010c, 0x011c, 0x02c0,
    // 곧은 ＼, 곧은 ／, 없음, 곧은 ＼(／의 꺾은선 비트만 있음)
    0x0040, 0x0008, 0x0000, 0x0140,
];

type Lines = Vec<[f64; 4]>;

fn collect(node: &RenderNode, cells: &mut Vec<(u16, u16, BoundingBox)>, lines: &mut Lines) {
    match &node.node_type {
        RenderNodeType::TableCell(cell) => cells.push((cell.row, cell.col, node.bbox)),
        // 빨간 선만 대각선·중심선이다. 칸 테두리는 검다.
        RenderNodeType::Line(l) if l.style.color == 0x0000ff => {
            lines.push([l.x1, l.y1, l.x2, l.y2]);
        }
        _ => {}
    }
    for child in &node.children {
        collect(child, cells, lines);
    }
}

/// 칸마다 빨간 선을 칸 왼쪽 위에서 잰 좌표로 모은다. 결과는 (너비, 높이, 선)이고 줄·칸 순서다.
fn drawn(core: &DocumentCore) -> Vec<(f64, f64, Lines)> {
    let page = core.build_page_render_tree(0).expect("1쪽");
    let (mut cells, mut lines) = (Vec::new(), Vec::new());
    collect(&page.root, &mut cells, &mut lines);
    cells.sort_by_key(|(row, col, _)| (*row, *col));
    cells
        .into_iter()
        .map(|(_, _, b)| {
            let inside = lines
                .iter()
                .filter(|[x1, y1, x2, y2]| {
                    let (x, y) = ((x1 + x2) / 2.0, (y1 + y2) / 2.0);
                    x > b.x && x < b.x + b.width && y > b.y && y < b.y + b.height
                })
                .map(|[x1, y1, x2, y2]| [x1 - b.x, y1 - b.y, x2 - b.x, y2 - b.y])
                .collect();
            (b.width, b.height, inside)
        })
        .collect()
}

/// 60도로 꺾인 ／(`up`) 또는 ＼.
fn bent(w: f64, h: f64, up: bool) -> Lines {
    let (knee, from, to) = if up {
        (h / 2.0 / 3f64.sqrt(), h, 0.0)
    } else {
        (h / 2.0 / 3f64.sqrt(), 0.0, h)
    };
    vec![
        [0.0, from, knee, h / 2.0],
        [knee, h / 2.0, w - knee, h / 2.0],
        [w - knee, h / 2.0, w, to],
    ]
}

fn assert_lines(name: &str, actual: &Lines, expected: &Lines) {
    let same = actual.len() == expected.len()
        && actual
            .iter()
            .flatten()
            .zip(expected.iter().flatten())
            .all(|(a, b)| (a - b).abs() < 0.1);
    assert!(same, "{name}: 그린 선 {actual:?}, 한컴 {expected:?}");
}

/// 첫 표의 칸 순서대로 테두리/배경 (속성, 중심선).
fn cell_fills(doc: &rhwp::model::document::Document) -> Vec<(u16, CenterLine)> {
    let table = doc.sections[0]
        .paragraphs
        .iter()
        .flat_map(|p| &p.controls)
        .find_map(|c| match c {
            Control::Table(table) => Some(table),
            _ => None,
        })
        .expect("표");
    table
        .cells
        .iter()
        .map(|cell| {
            let fill = &doc.doc_info.border_fills[usize::from(cell.border_fill_id) - 1];
            (fill.attr, fill.center_line)
        })
        .collect()
}

/// HWPX 머리에서 빨간 대각선 정의마다 centerLine 값과 slash의 Crooked를 모은다.
fn hwpx_center_values(bytes: &[u8]) -> Vec<(String, String)> {
    let mut xml = String::new();
    zip::ZipArchive::new(std::io::Cursor::new(bytes))
        .expect("HWPX")
        .by_name("Contents/header.xml")
        .expect("header.xml")
        .read_to_string(&mut xml)
        .expect("UTF-8");
    let value = |text: &str, key: &str| {
        let rest = &text[text.find(key).expect(key) + key.len()..];
        rest[..rest.find('"').unwrap()].to_string()
    };
    xml.split("<hh:borderFill ")
        .skip(1)
        .filter(|fill| fill.to_ascii_uppercase().contains("#FF0000"))
        .map(|fill| (value(fill, "centerLine=\""), value(fill, "Crooked=\"")))
        .collect()
}

#[test]
fn hancom_center_lines_and_bent_diagonals_draw_as_in_hancom() {
    for (format, bytes) in [("HWP", HWP), ("HWPX", HWPX)] {
        let core = DocumentCore::from_bytes(bytes).expect(format);
        let cells = drawn(&core);
        assert_eq!(cells.len(), 16, "{format}");
        for (index, (w, h, lines)) in cells.iter().enumerate() {
            let (w, h) = (*w, *h);
            let across = [0.0, h / 2.0, w, h / 2.0];
            let down = [w / 2.0, 0.0, w / 2.0, h];
            let slash = vec![[0.0, h, w, 0.0]];
            let back = vec![[0.0, 0.0, w, h]];
            let expected = match index {
                0 => vec![across],
                1 => vec![down],
                2 => vec![down, across],
                3 | 8 | 9 | 10 => bent(w, h, true),
                4 | 11 => bent(w, h, false),
                5 => [bent(w, h, true), bent(w, h, false)].concat(),
                6 => [bent(w, h, true), back].concat(),
                7 => [slash, bent(w, h, false)].concat(),
                12 | 15 => back,
                13 => slash,
                _ => Vec::new(),
            };
            assert_lines(&format!("{format} 칸 {index}"), lines, &expected);
        }
    }
}

/// 한컴에서 너비 10488인 칸은 높이 18000에서 조금 꺾이고 18800에서 곧다(경계는 너비 × √3).
#[test]
fn bent_diagonal_is_straight_where_the_bends_would_cross() {
    let mut doc = HwpDocument::create_empty();
    doc.create_table_ex_native(0, 0, 0, 2, 1, true, Some(&[10488]), Some(&[18000, 18800]))
        .expect("표");
    let props =
        r##"{"diagonalLine":1,"diagonalWidth":1,"diagonalColor":"#ff0000","diagonalSlash":2}"##;
    for cell in 0..2 {
        doc.set_cell_properties_native(0, 0, 0, cell, props)
            .expect("대각선");
    }
    let mut model = doc.document().clone();
    for fill in &mut model.doc_info.border_fills {
        if fill.attr & (2 << 2) != 0 {
            fill.attr |= 1 << 8;
        }
    }
    doc.set_document(model);
    let cells = drawn(&doc);
    let (w, h, lines) = &cells[0];
    assert_lines("높이 18000", lines, &bent(*w, *h, true));
    let (w, h, lines) = &cells[1];
    assert_lines("높이 18800", lines, &vec![[0.0, *h, *w, 0.0]]);
}

#[test]
fn hancom_attributes_survive_both_formats() {
    for (format, bytes) in [("HWP", HWP), ("HWPX", HWPX)] {
        let mut doc = HwpDocument::from_bytes(bytes).expect(format);
        let attrs = |doc: &HwpDocument| -> Vec<u16> {
            cell_fills(doc.document()).iter().map(|f| f.0).collect()
        };
        assert_eq!(attrs(&doc), ATTRS, "{format} 읽기");
        // 원본 레코드를 그대로 쓰지 않고 모델에서 다시 쓰게 한다.
        let mut model = doc.document().clone();
        for fill in &mut model.doc_info.border_fills {
            fill.raw_data = None;
        }
        model.doc_info.raw_stream_dirty = true;
        doc.set_document(model);
        let hwpx = doc.export_hwpx_native().expect("HWPX 저장");
        assert_eq!(
            hwpx_center_values(&hwpx),
            hwpx_center_values(HWPX),
            "{format} → HWPX의 centerLine과 Crooked"
        );
        for saved in [hwpx, doc.export_hwp_with_adapter().expect("HWP 저장")] {
            let reopened = HwpDocument::from_bytes(&saved).expect("다시 열기");
            assert_eq!(attrs(&reopened), ATTRS, "{format} 저장 뒤");
        }
    }
}

#[test]
fn center_lines_set_in_the_cell_dialog_save_with_hancom_bits() {
    let mut doc = HwpDocument::create_empty();
    doc.create_table_ex_native(0, 0, 0, 1, 3, true, None, None)
        .expect("표");
    let expected = [
        (0x2100, CenterLine::Vertical),
        (0x2200, CenterLine::Horizontal),
        (0x2300, CenterLine::Cross),
    ];
    for (cell, name) in ["VERTICAL", "HORIZONTAL", "CROSS"].into_iter().enumerate() {
        let props = format!(
            r##"{{"diagonalLine":1,"diagonalWidth":1,"diagonalColor":"#ff0000","centerLine":"{name}"}}"##
        );
        doc.set_cell_properties_native(0, 0, 0, cell, &props)
            .expect(name);
    }
    let hwpx = doc.export_hwpx_native().expect("HWPX 저장");
    assert_eq!(
        hwpx_center_values(&hwpx),
        ["1", "2", "3"].map(|crooked| ("VERTICAL".to_string(), crooked.to_string()))
    );
    for saved in [hwpx, doc.export_hwp_with_adapter().expect("HWP 저장")] {
        let reopened = HwpDocument::from_bytes(&saved).expect("다시 열기");
        assert_eq!(cell_fills(reopened.document()), expected);
    }
}

/// 예전 rhwp가 비트 10으로 저장한 세로선과 십자는 알아볼 수 있어 뜻대로 읽고 한컴 값으로 다시 쓴다.
/// 예전 가로선(0x2300)은 한컴의 십자와 값이 같아 한컴처럼 십자로 읽는다.
#[test]
fn older_rhwp_center_lines_are_read_and_rewritten() {
    for (attr, line, saved) in [
        (0x2400, CenterLine::Horizontal, 0x2200),
        (0x2700, CenterLine::Cross, 0x2300),
        (0x2300, CenterLine::Cross, 0x2300),
    ] {
        let fill = rhwp::model::style::BorderFill {
            attr,
            ..Default::default()
        };
        assert_eq!(CenterLine::from_hwp_attr(attr), line, "0x{attr:04x}");
        let bytes = rhwp::serializer::doc_info::serialize_border_fill(&fill);
        assert_eq!(u16::from_le_bytes([bytes[0], bytes[1]]), saved);
    }
}

#[test]
fn changing_the_colour_keeps_the_stored_bends() {
    let mut doc = HwpDocument::from_bytes(HWP).expect("HWP");
    let (paragraph, control) = doc.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(p, paragraph)| {
            let c = paragraph
                .controls
                .iter()
                .position(|c| matches!(c, Control::Table(_)))?;
            Some((p, c))
        })
        .expect("표");
    for cell in (0..16).filter(|cell| *cell != 14) {
        doc.set_cell_properties_native(
            0,
            paragraph,
            control,
            cell,
            r##"{"diagonalColor":"#0000ff"}"##,
        )
        .expect("색 바꾸기");
        assert_eq!(cell_fills(doc.document())[cell].0, ATTRS[cell], "칸 {cell}");
    }
}

/// Windows 한/글이 HTML 끝에 싣는 문서 모델(hwpjson)의 표를 붙인다. 한/글 2022가 클립보드에 올린 표의 칸
/// 정의만 바꿔 한컴 12.30(Mac)에 붙이고 HWPX로 저장해 값의 뜻을 쟀다: `cl`의 첫 비트는 중심선(비트 13),
/// `sc`는 slash의 Crooked 두 비트(8·9), `st`·`bt`는 ／·＼의 모양 세 비트다.
#[test]
fn hancom_clipboard_model_keeps_center_lines_and_bends() {
    const EXPECTED: [u16; 16] = [
        0x2100, 0x2200, 0x2300, 0x0108, 0x0240, 0x0348, 0x0148, 0x0248, 0x0140, 0x000c, 0x0018,
        0x001c, 0x00e0, 0x0008, 0x0040, 0x0048,
    ];
    let mut model: serde_json::Value =
        serde_json::from_str(include_str!("../fixtures/issue_9172/s14-controls.json")).unwrap();
    let key = |tail: &str| format!("01DD684C83582CA0000000{tail}");
    // 4×4 표가 든 문단만 남긴다.
    let mut paragraph = model["ro"][key("77")].clone();
    paragraph["np"] = "".into();
    model["ro"] = serde_json::json!({ "hp": key("77"), key("77"): paragraph });
    let rows = model["cs"][key("38")]["tr"].clone();
    let cells = rows
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|row| row.as_array().unwrap());
    for (index, (cell, attr)) in cells.zip(EXPECTED).enumerate() {
        let tc = &mut model["sl"][cell["so"].as_str().unwrap()]["tc"];
        let old = tc["bf"].as_str().unwrap().to_string();
        let id = format!("center-{index}");
        tc["bf"] = id.clone().into();
        let mut fill = model["bf"][old].clone();
        fill["id"] = (100 + index).into();
        fill["cl"] = ((attr >> 13) & 1).into();
        fill["sc"] = ((attr >> 8) & 3).into();
        fill["st"] = ((attr >> 2) & 7).into();
        fill["bt"] = ((attr >> 5) & 7).into();
        model["bf"][id] = fill;
    }
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.paste_hwp_json_native(0, 0, 0, &model.to_string())
        .expect("붙이기");
    let attrs = |doc: &HwpDocument| -> Vec<String> {
        cell_fills(doc.document())
            .iter()
            .map(|fill| format!("{:04x}", fill.0))
            .collect()
    };
    let expected: Vec<String> = EXPECTED.iter().map(|attr| format!("{attr:04x}")).collect();
    assert_eq!(attrs(&doc), expected);
    for saved in [
        doc.export_hwpx_native().expect("HWPX 저장"),
        doc.export_hwp_with_adapter().expect("HWP 저장"),
    ] {
        let reopened = HwpDocument::from_bytes(&saved).expect("다시 열기");
        assert_eq!(attrs(&reopened), expected, "저장 뒤");
    }
}
