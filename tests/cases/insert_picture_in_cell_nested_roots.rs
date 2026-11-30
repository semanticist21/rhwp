//! 관계형. 머리말·꼬리말과 각주·미주 안 표 칸에도 `insertPictureInCell` 로 그림을 칸 문단 안에 넣는다.
//! 경로의 첫 마디가 머리말 컨트롤이거나 주석 컨트롤이면 글상자 판별(`cell_path_terminates_at_textbox`)이
//! 그 마디를 지나가지 못해 "표/글상자가 아닙니다"로 거절했다. 넣은 그림은 본문 표 칸 그림과 같이
//! 칸 문단의 컨트롤(가로 기준 단, 세로 기준 문단, 글자처럼 취급 아님)이고 HWP·HWPX 저장 뒤에도 남는다.

#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::shape::{HorzRelTo, VertRelTo};
use rhwp::wasm_api::HwpDocument;
use serde_json::Value;

/// 1×1 PNG (투명 픽셀 하나).
const PNG: [u8; 65] = [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60,
    0x82,
];

type Path = Vec<(usize, usize, usize)>;

fn json_path(path: &[(usize, usize, usize)]) -> String {
    serde_json::json!(path
        .iter()
        .map(|&(c, cell, p)| serde_json::json!({
            "controlIndex": c, "cellIndex": cell, "cellParaIndex": p
        }))
        .collect::<Vec<_>>())
    .to_string()
}

fn parse_path(value: &Value) -> Path {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|s| {
            (
                s["controlIndex"].as_u64().unwrap() as usize,
                s["cellIndex"].as_u64().unwrap() as usize,
                s["cellParaIndex"].as_u64().unwrap() as usize,
            )
        })
        .collect()
}

/// 경로가 가리키는 문단(머리말·주석·표 칸·글상자 마디를 따라간다).
fn path_para<'a>(
    doc: &'a HwpDocument,
    para: usize,
    path: &[(usize, usize, usize)],
) -> &'a Paragraph {
    let mut p = &doc.document().sections[0].paragraphs[para];
    for &(c, cell, cp) in path {
        p = match &p.controls[c] {
            Control::Table(t) => &t.cells[cell].paragraphs[cp],
            Control::Header(h) => &h.paragraphs[cp],
            Control::Footer(f) => &f.paragraphs[cp],
            Control::Footnote(n) => &n.paragraphs[cp],
            Control::Endnote(n) => &n.paragraphs[cp],
            other => panic!("경로 마디 {other:?}"),
        };
    }
    p
}

/// 뿌리 경로(머리말 문단이나 주석 문단) 안에 1×1 표를 만들고 그 칸에 그림을 넣는다. 칸 경로를 돌려준다.
fn insert_into_table(doc: &mut HwpDocument, para: usize, root: &Path) -> Path {
    let table: Value = serde_json::from_str(
        &doc.create_table_in_cell_by_path(
            0,
            para as u32,
            &json_path(root),
            0,
            r#"{"rowCount":1,"colCount":1,"treatAsChar":true}"#,
        )
        .unwrap(),
    )
    .unwrap();
    let cell = parse_path(&table["cellPath"]);
    let result: Value = serde_json::from_str(
        &doc.insert_picture_in_cell(
            0,
            para as u32,
            0,
            &json_path(&cell),
            &PNG,
            1500,
            1500,
            1,
            1,
            "png",
            "",
            Some(300),
            Some(0),
        )
        .expect("머리말·주석 안 표 칸에 그림을 넣는다"),
    )
    .unwrap();
    assert_eq!(result["ok"], true);
    cell
}

fn assert_cell_picture(doc: &HwpDocument, para: usize, cell: &Path, label: &str) {
    let pics: Vec<_> = path_para(doc, para, cell)
        .controls
        .iter()
        .filter_map(|c| match c {
            Control::Picture(p) => Some(p),
            _ => None,
        })
        .collect();
    let [pic] = pics.as_slice() else {
        panic!("{label}: 칸 문단 안 그림 하나: {}", pics.len());
    };
    let c = &pic.common;
    assert_eq!(
        (
            c.horz_rel_to,
            c.vert_rel_to,
            c.treat_as_char,
            c.horizontal_offset
        ),
        (HorzRelTo::Column, VertRelTo::Para, false, 300),
        "{label}"
    );
}

fn check_round_trip(doc: &HwpDocument, para: usize, cell: &Path, label: &str) {
    assert_cell_picture(doc, para, cell, label);
    for (format, bytes) in [
        ("hwp", doc.export_hwp_native().unwrap()),
        ("hwpx", doc.export_hwpx_native().unwrap()),
    ] {
        let reopened = HwpDocument::from_bytes(&bytes).unwrap();
        assert_cell_picture(&reopened, para, cell, &format!("{label} {format}"));
    }
}

#[test]
fn picture_goes_into_header_table_cell() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let info: Value = serde_json::from_str(&doc.create_header_footer(0, true, 0).unwrap()).unwrap();
    let para = info["paraIndex"].as_u64().unwrap() as usize;
    let control = info["controlIndex"].as_u64().unwrap() as usize;
    let cell = insert_into_table(&mut doc, para, &vec![(control, 0, 0)]);
    check_round_trip(&doc, para, &cell, "머리말 표");
}

#[test]
fn picture_goes_into_footnote_table_cell() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "본문").unwrap();
    doc.insert_footnote_native(0, 0, 1).unwrap();
    let note = doc.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .position(|c| matches!(c, Control::Footnote(_)))
        .unwrap();
    let cell = insert_into_table(&mut doc, 0, &vec![(note, 0, 0)]);
    check_round_trip(&doc, 0, &cell, "각주 표");
}
