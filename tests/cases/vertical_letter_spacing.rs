//! 세로쓰기 칸·글상자의 자간. 기대 값은 한/글 12.30 Mac이 같은 문서를 저장한 열 경계와 인쇄한 PDF의 글자
//! 자리다(2026-12-23, 10pt, 5800×8504HU). 자간은 글자·빈칸·눕힌 영문이 나아가는 길이에 비율로 들고, 열을
//! 나누거나 끝에 맞출 때 열의 끝 글자 뒤에 드는 몫은 세지 않는다.
//!
//! 표본은 줄마다 자간 5·20·50·-10·-30·-50%, 칸마다 (양쪽 긴 글, 양쪽, 왼쪽, 가운데, 오른쪽, 배분, 영문 세움
//! 왼쪽)이다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use rhwp::wasm_api::HwpDocument;

const CELLS: &[u8] = include_bytes!("../fixtures/vertical_letter_spacing/cells-hancom.hwpx");
const BOXES: &[u8] = include_bytes!("../fixtures/vertical_letter_spacing/boxes-hancom.hwpx");
const LONG: &str = "가나다라마바사아자차카타파하가나다라마바사아자차카타파하가나다라마바사아자차";
const MIXED: &str = "가나 다라AB 마ab바사 아1자, 차카타 파하가나 다라마바사아 자차";

/// 그릇(칸·글상자)마다 첫 열부터 (열 가운데 x, 글자마다 안쪽 위끝에서 잰 자리). 빈칸은 뺀다.
type Columns = Vec<(i32, Vec<(String, i32)>)>;

fn containers(doc: &HwpDocument, inset: i32) -> Vec<Columns> {
    fn runs(node: &RenderNode, top: i32, out: &mut Columns) {
        let hu = |px: f64| (px * 75.0).round() as i32;
        if let RenderNodeType::TextRun(run) = &node.node_type {
            if run.is_vertical && !run.text.trim().is_empty() {
                let x = hu(node.bbox.x + node.bbox.width / 2.0);
                let letter = (run.text.clone(), hu(node.bbox.y) - top);
                match out.last_mut().filter(|column| (column.0 - x).abs() < 20) {
                    Some(column) => column.1.push(letter),
                    None => out.push((x, vec![letter])),
                }
            }
        }
        node.children.iter().for_each(|child| runs(child, top, out));
    }
    fn walk(node: &RenderNode, inset: i32, out: &mut Vec<Columns>) {
        if matches!(
            node.node_type,
            RenderNodeType::TableCell(_) | RenderNodeType::Rectangle(_)
        ) {
            let mut columns = Vec::new();
            let top = (node.bbox.y * 75.0).round() as i32 + inset;
            runs(node, top, &mut columns);
            if !columns.is_empty() {
                out.push(columns);
                return;
            }
        }
        node.children
            .iter()
            .for_each(|child| walk(child, inset, out));
    }
    let mut out = Vec::new();
    walk(
        &doc.build_page_render_tree(0).unwrap().root,
        inset,
        &mut out,
    );
    assert_eq!(out.len(), 42, "여섯 줄 일곱 칸");
    out
}

/// 한컴이 저장한 문서와 그 문서를 HWP로 바꿔 다시 연 문서.
fn formats(bytes: &[u8]) -> [(&'static str, HwpDocument); 2] {
    let hwpx = HwpDocument::from_bytes(bytes).unwrap();
    let hwp = HwpDocument::from_bytes(&hwpx.export_hwp_native().unwrap()).unwrap();
    [("HWPX", hwpx), ("HWP", hwp)]
}

#[test]
fn stored_columns_with_letter_spacing_draw_every_letter() {
    let letters = |text: &str| text.chars().filter(|ch| *ch != ' ').count();
    for (kind, bytes, inset) in [("칸", CELLS, 141), ("글상자", BOXES, 283)] {
        for (format, doc) in formats(bytes) {
            for (index, columns) in containers(&doc, inset).iter().enumerate() {
                let expected = match index % 7 {
                    0 => letters(LONG),
                    1 | 2 | 6 => letters(MIXED),
                    _ => 6,
                };
                let drawn: usize = columns.iter().map(|column| column.1.len()).sum();
                assert_eq!(drawn, expected, "{kind} {format} {index}번: {columns:?}");
            }
        }
    }
}

#[test]
fn letters_stand_where_hancom_prints_them() {
    // (줄, 칸, 첫 열의 글자 자리). 눕힌 영문은 글리프 상자가 달라 빼고 세운 영문은 넣는다.
    let boxes: &[(usize, usize, &[(&str, i32)])] = &[
        (
            1,
            0,
            &[
                ("가", 0),
                ("나", 1380),
                ("다", 2772),
                ("라", 4152),
                ("마", 5544),
                ("바", 6936),
            ],
        ),
        (1, 2, &[("가", 0), ("나", 1200), ("다", 3000), ("라", 4200)]),
        (
            1,
            3,
            &[("가", 576), ("나", 1776), ("다", 3576), ("라", 6348)],
        ),
        (
            1,
            4,
            &[("가", 1164), ("나", 2364), ("다", 4164), ("라", 6936)],
        ),
        (1, 5, &[("가", 0), ("나", 1392), ("다", 3576), ("라", 6936)]),
        (
            1,
            6,
            &[
                ("가", 0),
                ("나", 1200),
                ("다", 3000),
                ("라", 4200),
                ("A", 5400),
                ("B", 6600),
            ],
        ),
        (
            4,
            0,
            &[
                ("가", 0),
                ("나", 768),
                ("다", 1536),
                ("라", 2304),
                ("마", 3072),
                ("바", 3840),
                ("사", 4620),
                ("아", 5388),
                ("자", 6156),
                ("차", 6924),
            ],
        ),
        (
            4,
            3,
            &[("가", 1776), ("나", 2484), ("다", 3528), ("라", 5148)],
        ),
        (
            4,
            4,
            &[("가", 3564), ("나", 4260), ("다", 5316), ("라", 6936)],
        ),
        (5, 2, &[("가", 0), ("나", 504), ("다", 1248), ("라", 1752)]),
    ];
    let cells: &[(usize, usize, &[(&str, i32)])] = &[
        (
            1,
            0,
            &[
                ("가", 0),
                ("나", 1212),
                ("다", 2412),
                ("라", 3612),
                ("마", 4812),
                ("바", 6024),
                ("사", 7224),
            ],
        ),
        (1, 2, &[("가", 0), ("나", 1200), ("다", 3000), ("라", 4200)]),
        (
            1,
            3,
            &[("가", 732), ("나", 1932), ("다", 3732), ("라", 6504)],
        ),
        (
            1,
            4,
            &[("가", 1452), ("나", 2652), ("다", 4452), ("라", 7224)],
        ),
        (4, 2, &[("가", 0), ("나", 708), ("다", 1752), ("라", 2448)]),
        (
            4,
            3,
            &[("가", 1932), ("나", 2628), ("다", 3684), ("라", 5304)],
        ),
        (
            4,
            4,
            &[("가", 3852), ("나", 4560), ("다", 5604), ("라", 7224)],
        ),
    ];
    for (kind, bytes, inset, expected) in [("칸", CELLS, 141, cells), ("글상자", BOXES, 283, boxes)]
    {
        for (format, doc) in formats(bytes) {
            let all = containers(&doc, inset);
            for (row, col, letters) in expected {
                let column = &all[row * 7 + col][0].1;
                for (letter, y) in *letters {
                    let got = column.iter().find(|got| got.0 == *letter);
                    assert!(
                        got.is_some_and(|got| (got.1 - y).abs() <= 30),
                        "{kind} {format} 줄 {row} 칸 {col} {letter}={y}: {column:?}"
                    );
                }
            }
        }
    }
}

/// 새로 친 글의 열마다 첫 글자 번호. 안 길이는 글상자 7938, 칸 8222HU다.
fn typed(cell: bool, percent: i8, text: &str) -> Vec<u32> {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let made: serde_json::Value = serde_json::from_str(&if cell {
        doc.create_table_native(0, 0, 0, 1, 2).unwrap()
    } else {
        doc.create_shape_control_native(
            0,
            0,
            0,
            5800,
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
        .unwrap()
    })
    .unwrap();
    let para = made["paraIdx"].as_u64().unwrap() as usize;
    let control = made["controlIdx"].as_u64().unwrap() as usize;
    if cell {
        let props = r#"{"textDirection":1,"height":8504}"#;
        doc.set_cell_properties_native(0, para, control, 0, props)
            .unwrap();
    } else {
        let props = r#"{"tbTextDirection":"Vertical","tbMarginTop":283,"tbMarginBottom":283}"#;
        doc.set_shape_properties_native(0, para, control, props)
            .unwrap();
    }
    let units = r#"{"koreanBreakUnit":1,"englishBreakUnit":0}"#;
    doc.apply_para_format_in_cell_native(0, para, control, 0, 0, units)
        .unwrap();
    doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, text)
        .unwrap();
    let spacing = format!(
        r#"{{"spacings":[{}]}}"#,
        vec![percent.to_string(); 7].join(",")
    );
    let end = text.chars().count();
    doc.apply_char_format_in_cell_native(0, para, control, 0, 0, 0, end, &spacing)
        .unwrap();
    let starts = |paragraph: &Paragraph| -> Vec<u32> {
        paragraph
            .line_segs
            .iter()
            .map(|line| line.text_start)
            .collect()
    };
    match &doc.document().sections[0].paragraphs[para].controls[control] {
        Control::Table(table) => starts(&table.cells[0].paragraphs[0]),
        Control::Shape(shape) => {
            let text_box = shape.drawing().unwrap().text_box.as_ref().unwrap();
            starts(&text_box.paragraphs[0])
        }
        _ => unreachable!(),
    }
}

#[test]
fn typed_columns_break_where_hancom_breaks_them() {
    let boxes: [(i8, &[u32], &[u32]); 6] = [
        (5, &[0, 7, 14, 21, 28, 35], &[0, 9, 19, 28, 36]),
        (20, &[0, 6, 12, 18, 24, 30, 36], &[0, 8, 16, 23, 30]),
        (50, &[0, 5, 10, 15, 20, 25, 30, 35], &[0, 5, 12, 19, 25, 31]),
        (-10, &[0, 8, 16, 24, 32], &[0, 11, 21, 30]),
        (-30, &[0, 10, 20, 30], &[0, 14, 26]),
        (-50, &[0, 14, 28], &[0, 19, 35]),
    ];
    let cells: [(i8, &[u32], &[u32]); 6] = [
        (5, &[0, 7, 14, 21, 28, 35], &[0, 9, 19, 28, 36]),
        (20, &[0, 7, 14, 21, 28, 35], &[0, 8, 16, 24, 31]),
        (50, &[0, 5, 10, 15, 20, 25, 30, 35], &[0, 5, 12, 19, 25, 31]),
        (-10, &[0, 9, 18, 27, 36], &[0, 11, 21, 31]),
        (-30, &[0, 11, 22, 33], &[0, 14, 26]),
        (-50, &[0, 15, 30], &[0, 19, 35]),
    ];
    for (cell, expected) in [(false, boxes), (true, cells)] {
        for (percent, long, mixed) in expected {
            assert_eq!(typed(cell, percent, LONG), long, "칸 {cell} 자간 {percent}");
            assert_eq!(
                typed(cell, percent, MIXED),
                mixed,
                "칸 {cell} 자간 {percent}"
            );
        }
    }
}
