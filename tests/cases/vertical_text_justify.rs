//! 세로쓰기 글상자·칸의 열 정렬과 열 간격. 기대 값은 한/글 12.30 Mac이 같은 글(10pt, 5800×8504HU,
//! 줄 간격 160%, 글자 단위 줄 나눔)을 인쇄한 PDF의 글자 자리다(2026-12-23 맥미니).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use rhwp::wasm_api::HwpDocument;

const TEXT: &str = "가나다 라마 바사아자 차카타파하 가나 다라마바사 아자차";
const WORD: &str = "가나다라마바사아자차카타파하 가나";

/// 열마다 (글자, 열 머리에서 잰 위쪽 끝). 열은 오른쪽부터다.
type Column = (i32, Vec<(String, i32)>);

fn columns(cell: bool, text: &str, alignment: &str, underline: bool) -> (Vec<Column>, HwpDocument) {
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
        // 안 길이를 글상자와 같은 7938로 맞춘다.
        doc.set_cell_properties_native(
            0,
            para,
            control,
            0,
            r#"{"textDirection":1,"height":8220,"width":5800}"#,
        )
        .unwrap();
    } else {
        doc.set_shape_properties_native(
            0,
            para,
            control,
            r#"{"tbTextDirection":"Vertical","tbMarginTop":283,"tbMarginBottom":283}"#,
        )
        .unwrap();
    }
    doc.apply_para_format_in_cell_native(
        0,
        para,
        control,
        0,
        0,
        &format!(r#"{{"alignment":"{alignment}","koreanBreakUnit":1,"englishBreakUnit":2}}"#),
    )
    .unwrap();
    doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, text)
        .unwrap();
    if underline {
        doc.apply_char_format_in_cell_native(
            0,
            para,
            control,
            0,
            0,
            0,
            text.chars().count(),
            r#"{"underline":true}"#,
        )
        .unwrap();
    }
    fn walk(node: &RenderNode, out: &mut Vec<(i32, String, i32)>) {
        if let RenderNodeType::TextRun(run) = &node.node_type {
            if run.is_vertical && !run.text.trim().is_empty() {
                let b = &node.bbox;
                out.push((
                    ((b.x + b.width / 2.0) * 75.0).round() as i32,
                    run.text.clone(),
                    (b.y * 75.0).round() as i32,
                ));
            }
        }
        node.children.iter().for_each(|child| walk(child, out));
    }
    let mut runs = Vec::new();
    walk(&doc.build_page_render_tree(0).unwrap().root, &mut runs);
    let top = runs.iter().map(|run| run.2).min().unwrap();
    let mut columns: Vec<Column> = Vec::new();
    for (x, text, y) in runs {
        match columns
            .last_mut()
            .filter(|column| (column.0 - x).abs() < 20)
        {
            Some(column) => column.1.push((text, y - top)),
            None => columns.push((x, vec![(text, y - top)])),
        }
    }
    (columns, doc)
}

/// 한컴 PDF의 글자 자리(HU)와 견준다. PDF는 0.12pt 단위로 반올림한다.
fn assert_column(column: &Column, expected: &[(&str, i32)], label: &str) {
    let got: Vec<_> = column.1.iter().map(|(t, y)| (t.as_str(), *y)).collect();
    assert_eq!(
        got.iter().map(|g| g.0).collect::<String>(),
        expected.iter().map(|e| e.0).collect::<String>(),
        "{label}"
    );
    for (g, e) in got.iter().zip(expected) {
        assert!((g.1 - e.1).abs() <= 25, "{label}: {got:?} ≠ {expected:?}");
    }
}

#[test]
fn justified_columns_widen_the_word_spaces_to_the_column_end() {
    for cell in [false, true] {
        let (columns, _) = columns(cell, TEXT, "justify", false);
        assert_column(
            &columns[0],
            &[
                ("가", 0),
                ("나", 996),
                ("다", 2004),
                ("라", 3972),
                ("마", 4968),
                ("바", 6936),
            ],
            &format!("칸 {cell} 첫 열"),
        );
        assert_column(
            &columns[1],
            &[
                ("사", 0),
                ("아", 996),
                ("자", 2004),
                ("차", 3936),
                ("카", 4932),
                ("타", 5940),
                ("파", 6936),
            ],
            &format!("칸 {cell} 둘째 열"),
        );
        // 문단 끝 열은 벌리지 않는다.
        let last = columns.last().unwrap();
        for pair in last.1.windows(2) {
            assert!(pair[1].1 - pair[0].1 <= 1510, "칸 {cell} 끝 열 {last:?}");
        }
    }
}

#[test]
fn columns_stand_one_line_pitch_apart() {
    for cell in [false, true] {
        let (columns, _) = columns(cell, TEXT, "justify", false);
        assert!(columns.len() >= 4, "{columns:?}");
        for pair in columns.windows(2) {
            assert!(
                (pair[0].0 - pair[1].0 - 1600).abs() <= 2,
                "칸 {cell} 열 간격 {}",
                pair[0].0 - pair[1].0
            );
        }
    }
}

#[test]
fn a_column_without_spaces_spreads_its_letters() {
    for cell in [false, true] {
        let (columns, _) = columns(cell, WORD, "justify", false);
        assert_column(
            &columns[0],
            &[
                ("가", 0),
                ("나", 1152),
                ("다", 2304),
                ("라", 3468),
                ("마", 4620),
                ("바", 5772),
                ("사", 6936),
            ],
            &format!("칸 {cell} 첫 열"),
        );
        assert_column(columns.last().unwrap(), &[("가", 0), ("나", 996)], "끝 열");
    }
}

#[test]
fn the_other_alignments_place_columns_like_hancom() {
    for cell in [false, true] {
        let (distribute, _) = columns(cell, TEXT, "distribute", false);
        assert_column(
            &distribute[0],
            &[
                ("가", 0),
                ("나", 1128),
                ("다", 2268),
                ("라", 4032),
                ("마", 5160),
                ("바", 6936),
            ],
            "배분",
        );
        // 배분은 문단 끝 열도 벌린다.
        let (distribute, _) = columns(cell, WORD, "distribute", false);
        assert_column(
            distribute.last().unwrap(),
            &[("가", 0), ("나", 6936)],
            "배분 끝 열",
        );
        // 나눔은 빈칸 없는 열을 벌리지 않는다.
        let (split, _) = columns(cell, WORD, "split", false);
        assert_column(
            &split[0],
            &[
                ("가", 0),
                ("나", 996),
                ("다", 2004),
                ("라", 3000),
                ("마", 3996),
                ("바", 5004),
                ("사", 6000),
            ],
            "나눔",
        );
        // 가운데·오른쪽은 열 끝에 매달린 빈칸을 빼고 맞춘다: 셋째 열은 첫 열과 길이가 같다.
        for alignment in ["center", "right"] {
            let (columns, _) = columns(cell, TEXT, alignment, false);
            assert_eq!(columns[2].1[0].0, "하");
            assert!(
                (columns[2].1[0].1 - columns[0].1[0].1).abs() <= 2,
                "{alignment}: {columns:?}"
            );
        }
    }
}

/// 한컴은 벌린 글자 사이에도 밑줄을 한 줄로 긋는다.
#[test]
fn the_underline_runs_through_the_widened_gaps() {
    for cell in [false, true] {
        for text in [TEXT, WORD] {
            let (_, doc) = columns(cell, text, "justify", true);
            fn lines(node: &RenderNode, out: &mut Vec<(i32, i32)>) {
                if let RenderNodeType::Line(line) = &node.node_type {
                    if (line.x1 - line.x2).abs() < 0.01 {
                        out.push((
                            (line.x1 * 75.0).round() as i32,
                            ((line.y2 - line.y1).abs() * 75.0).round() as i32,
                        ));
                    }
                }
                node.children.iter().for_each(|child| lines(child, out));
            }
            let tree = doc.build_page_render_tree(0).unwrap();
            let mut all = Vec::new();
            lines(&tree.root, &mut all);
            // 앞 두 열은 저마다 열 길이만큼 이어진 한 줄이다.
            let whole = all.iter().filter(|l| (l.1 - 7938).abs() <= 40).count();
            assert!(whole >= 2, "칸 {cell}: {all:?}");
        }
    }
}

/// 쪽에 세운 글자마다 (글자 번호, 왼쪽, 위, 폭, 높이) px. 열마다 묶는다.
fn glyph_columns(doc: &HwpDocument) -> Vec<Vec<(usize, f64, f64, f64, f64)>> {
    fn walk(node: &RenderNode, out: &mut Vec<Vec<(usize, f64, f64, f64, f64)>>) {
        if let RenderNodeType::TextRun(run) = &node.node_type {
            if let (true, Some(start)) = (run.is_vertical && !run.text.is_empty(), run.char_start) {
                let b = &node.bbox;
                let glyph = (start, b.x, b.y, b.width, b.height);
                match out
                    .last_mut()
                    .filter(|column| (column[0].1 - b.x).abs() < 0.5)
                {
                    Some(column) => column.push(glyph),
                    None => out.push(vec![glyph]),
                }
            }
        }
        node.children.iter().for_each(|child| walk(child, out));
    }
    let mut out = Vec::new();
    walk(&doc.build_page_render_tree(0).unwrap().root, &mut out);
    out
}

/// 본문에 만든 표나 글상자의 (문단, 컨트롤) 번호.
fn container(doc: &HwpDocument) -> (u32, u32) {
    let paragraphs = &doc.document().sections[0].paragraphs;
    let found = paragraphs.iter().enumerate().find_map(|(para, p)| {
        let control = p.controls.iter().position(|control| {
            matches!(
                control,
                rhwp::model::control::Control::Table(_) | rhwp::model::control::Control::Shape(_)
            )
        })?;
        Some((para as u32, control as u32))
    });
    found.expect("표나 글상자")
}

/// 벌린 글자 사이도 끊기지 않게 고른 열마다 한 상자를 준다.
#[test]
fn a_selection_covers_each_column_with_one_box() {
    for cell in [false, true] {
        for text in [TEXT, WORD, "가나AB 다라 1마 바사아자차카타"] {
            let (_, doc) = columns(cell, text, "justify", false);
            let (para, control) = container(&doc);
            let end = text.chars().count() as u32;
            let rects: serde_json::Value = serde_json::from_str(
                &doc.get_selection_rects_in_cell(0, para, control, 0, 0, 0, 0, end)
                    .unwrap(),
            )
            .unwrap();
            let rects = rects.as_array().unwrap();
            let glyphs = glyph_columns(&doc);
            assert_eq!(rects.len(), glyphs.len(), "칸 {cell}: {rects:?}");
            for (rect, column) in rects.iter().zip(&glyphs) {
                let at = |key: &str| rect[key].as_f64().unwrap();
                let (first, last) = (column[0], column[column.len() - 1]);
                assert!((at("x") - first.1).abs() < 0.2, "칸 {cell}: {rect}");
                assert!((at("y") - first.2).abs() < 0.2, "칸 {cell}: {rect}");
                let bottom = at("y") + at("height");
                assert!(
                    (bottom - last.2 - last.4).abs() < 0.3,
                    "칸 {cell}: {rect} 끝 {last:?}"
                );
            }
        }
    }
}

/// 벌린 글자 사이를 누르면 누른 열의 두 글자 사이로 간다.
fn assert_gap_clicks(doc: &HwpDocument, columns: &[Vec<(usize, f64, f64, f64, f64)>], label: &str) {
    let mut gaps = 0;
    for column in columns {
        for pair in column.windows(2) {
            let (above, below) = (pair[0], pair[1]);
            let gap = below.2 - above.2 - above.4;
            if gap < 0.5 {
                continue;
            }
            gaps += 1;
            for share in [0.2, 0.8] {
                let (x, y) = (above.1 + above.3 / 2.0, above.2 + above.4 + gap * share);
                let hit: serde_json::Value =
                    serde_json::from_str(&doc.hit_test_native(0, x, y).unwrap()).unwrap();
                assert_eq!(
                    hit["charOffset"].as_u64(),
                    Some(below.0 as u64),
                    "{label} ({x:.1}, {y:.1}) {above:?} {below:?}: {hit}"
                );
            }
        }
    }
    assert!(gaps >= 6, "{label}: 벌어진 글자 사이 {gaps}곳");
}

#[test]
fn a_click_between_spread_letters_stays_in_its_column() {
    for cell in [false, true] {
        for (text, alignment) in [(WORD, "justify"), (TEXT, "distribute")] {
            let (_, doc) = columns(cell, text, alignment, false);
            // 칸·상자 안에 다 드는 앞 세 열을 누른다.
            let glyphs = glyph_columns(&doc);
            let shown = &glyphs[..glyphs.len().min(if cell { 2 } else { 3 })];
            assert_gap_clicks(&doc, shown, &format!("칸 {cell} {alignment}"));
        }
    }
    let bytes = std::fs::read("tests/fixtures/vertical_section/lie.hwpx").unwrap();
    let mut doc = HwpDocument::from_bytes(&bytes).unwrap();
    let spacing = r#"{"spacings":[50,50,50,50,50,50,50]}"#;
    doc.apply_char_format_native(0, 0, 0, 10, spacing).unwrap();
    // 세로 본문의 글자 칸은 자간까지 품어 서로 닿으므로 누를 틈이 없다.
    let first = &glyph_columns(&doc)[0];
    assert!(first.len() > 5);
    for pair in first.windows(2) {
        let gap = pair[1].2 - pair[0].2 - pair[0].4;
        assert!(gap.abs() < 0.5, "세로 본문 {pair:?}");
    }
}
