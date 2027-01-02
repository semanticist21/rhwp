//! 글자처럼 둔 표나 수식만 있는 각주·미주 문단의 캐럿은 그 개체의 앞뒤에 선다. 전에는 미주의 표 문단이
//! "미주 커서 위치를 찾을 수 없습니다"로 실패하고, 각주의 표 문단은 각주 영역 맨 위에 캐럿을 두며, 수식 문단은
//! 수식 뒤 자리도 앞에 그렸다. 높이는 같은 표 옆에 글이 있을 때의 캐럿과 견준다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::renderer::render_tree::{BoundingBox, RenderNode, RenderNodeType};
use serde_json::Value;

type Path = Vec<(usize, usize, usize)>;

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn number(value: &Value, key: &str) -> f64 {
    value[key].as_f64().unwrap()
}

/// 본문(또는 본문 표 칸)에 주석을 넣고 둘째 주석 문단을 만든 문서. (문서, 주석 번호가 든 칸의 경로, 주석 컨트롤)
fn note(endnote: bool, in_cell: bool) -> (DocumentCore, Path, usize) {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    let mut path = Path::new();
    if in_cell {
        let table = json(
            &doc.create_table_ex_native(0, 0, 0, 1, 1, true, None, None)
                .unwrap(),
        );
        path.push((number(&table, "controlIdx") as usize, 0, 0));
    }
    let made = match (endnote, in_cell) {
        (false, false) => doc.insert_footnote_native(0, 0, 0),
        (true, false) => doc.insert_endnote_native(0, 0, 0),
        (false, true) => doc.insert_footnote_by_path_native(0, 0, &path, 0),
        (true, true) => doc.insert_endnote_by_path_native(0, 0, &path, 0),
    };
    let control = number(&json(&made.unwrap()), "controlIdx") as usize;
    let mut first = path.clone();
    first.push((control, 0, 0));
    doc.split_paragraph_in_cell_by_path(0, 0, &first, 2, None)
        .unwrap();
    (doc, path, control)
}

fn caret(
    doc: &DocumentCore,
    endnote: bool,
    path: &[(usize, usize, usize)],
    control: usize,
    offset: usize,
) -> (f64, f64, f64) {
    let rect = if !endnote {
        doc.get_cursor_rect_in_footnote_native(0, 0, 1, offset)
    } else if path.is_empty() {
        doc.get_cursor_rect_in_note_native(0, 0, control, 1, offset)
    } else {
        doc.get_cursor_rect_in_note_by_path_native(0, 0, path, control, 1, offset)
    };
    let rect = json(&rect.unwrap());
    (
        number(&rect, "x"),
        number(&rect, "y"),
        number(&rect, "height"),
    )
}

/// 쪽에 마지막으로 그린 표나 수식의 상자.
fn object(doc: &DocumentCore, equation: bool) -> BoundingBox {
    fn find(node: &RenderNode, equation: bool, last: &mut Option<BoundingBox>) {
        if match node.node_type {
            RenderNodeType::Table(_) => !equation,
            RenderNodeType::Equation(_) => equation,
            _ => false,
        } {
            *last = Some(node.bbox.clone());
        }
        for child in &node.children {
            find(child, equation, last);
        }
    }
    let mut last = None;
    find(
        &doc.build_page_render_tree(0).unwrap().root,
        equation,
        &mut last,
    );
    last.unwrap()
}

fn near(a: f64, b: f64, what: &str) {
    assert!((a - b).abs() < 0.2, "{what}: {a} / {b}");
}

#[test]
fn a_note_paragraph_with_only_a_table_has_carets_on_both_sides_of_it() {
    for (endnote, in_cell) in [(false, false), (true, false), (false, true), (true, true)] {
        let what = format!("미주 {endnote} 칸 {in_cell}");
        let (mut doc, path, control) = note(endnote, in_cell);
        let mut at = path.clone();
        at.push((control, 0, 1));
        doc.create_table_in_cell_by_path_native(
            0,
            0,
            &at,
            0,
            1,
            1,
            Some(&[6000]),
            Some(&[3000]),
            true,
        )
        .unwrap();
        let table = object(&doc, false);
        let before = caret(&doc, endnote, &path, control, 0);
        let after = caret(&doc, endnote, &path, control, 1);
        near(before.0, table.x, &what);
        near(after.0, table.x + table.width, &what);

        // 표 앞에 글을 치면 글줄이 생긴다. 표에 견준 캐럿 높이와 크기가 같아야 한다.
        doc.insert_text_in_cell_by_path(0, 0, &at, 0, "가").unwrap();
        let moved = object(&doc, false);
        let beside = caret(&doc, endnote, &path, control, 1);
        for caret in [before, after] {
            near(caret.1 - table.y, beside.1 - moved.y, &what);
            near(caret.2, beside.2, &what);
        }
    }
}

#[test]
fn a_note_paragraph_with_only_an_equation_has_a_caret_behind_it() {
    for (endnote, in_cell) in [(false, false), (true, false), (false, true), (true, true)] {
        let what = format!("미주 {endnote} 칸 {in_cell}");
        let (mut doc, path, control) = note(endnote, in_cell);
        let mut at = path.clone();
        at.push((control, 0, 1));
        doc.insert_equation_by_path_native(0, 0, &at, 0, "a over b", 1000, 0)
            .unwrap();
        let equation = object(&doc, true);
        let before = caret(&doc, endnote, &path, control, 0);
        let after = caret(&doc, endnote, &path, control, 1);
        // 수식은 바깥 여백(0.75px)만큼 글줄 자리에서 떨어져 그린다.
        for (caret, edge) in [
            (before.0, equation.x),
            (after.0, equation.x + equation.width),
        ] {
            assert!((caret - edge).abs() < 1.0, "{what}: {caret} / {edge}");
        }
        near(before.1, after.1, &what);
        near(before.2, after.2, &what);
    }
}
