//! 세로쓰기 칸·글상자의 자간. 기대 값은 한/글 12.30 Mac이 같은 문서를 저장한 열 경계와 인쇄한 PDF의 글자
//! 자리다(2026-12-23, 10pt, 5800×8504HU). 자간은 글자·빈칸·눕힌 영문이 나아가는 길이에 비율로 들고, 열을
//! 나누거나 끝에 맞출 때 열의 끝 글자 뒤에 드는 몫은 세지 않는다.
//!
//! 표본은 줄마다 자간 5·20·50·-10·-30·-50%, 칸마다 (양쪽 긴 글, 양쪽, 왼쪽, 가운데, 오른쪽, 배분, 영문 세움
//! 왼쪽)이다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use rhwp::wasm_api::HwpDocument;

const CELLS: &[u8] = include_bytes!("../fixtures/vertical_letter_spacing/cells-hancom.hwpx");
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
    for (kind, bytes, inset) in [("칸", CELLS, 141)] {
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
