//! 세로쓰기 본문의 자간. `printed.tsv`는 한/글 12.30 Mac이 `lie`(영문 눕힘)·`upright`(영문 세움)·`long`(긴 문단)을
//! 열어 인쇄한 PDF의 열마다 (문서, 열 가운데 x, 한글, 글자마다 위끝 y)이고(2026-12-24, HWPUNIT),
//! `*-hancom.hwpx`는 그때 저장한 문서다. 이름만 있는 문서에는 줄 정보가 없어서 열을 우리가 나눈다.
//!
//! 글은 10pt, 자간은 5·20·50·-10·-30·-50%, 문단 정렬은 왼쪽·양쪽·오른쪽·배분·나눔이다. 자간은 글자·빈칸·영문이
//! 나아가는 길이에 비율로 들고, 열을 나누거나 끝에 맞출 때 열의 끝 글자 뒤에 드는 몫은 세지 않는다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

/// (열 가운데 x, 한글, 글자마다 위끝 y)
type Column = (i32, String, Vec<i32>);

fn printed(name: &str) -> Vec<Column> {
    let table = include_str!("../fixtures/vertical_body_spacing/printed.tsv");
    let rows = table
        .lines()
        .map(|line| line.split('\t').collect::<Vec<_>>());
    rows.filter(|row| row[0] == name)
        .map(|row| {
            let tops = row[3].split(',').map(|y| y.parse().unwrap()).collect();
            (row[1].parse().unwrap(), row[2].to_string(), tops)
        })
        .collect()
}

fn drawn(doc: &DocumentCore) -> Vec<Column> {
    fn walk(node: &RenderNode, out: &mut Vec<Column>) {
        let hu = |px: f64| (px * 75.0).round() as i32;
        if matches!(node.node_type, RenderNodeType::TextLine(_)) {
            let mut column = Column::default();
            for child in &node.children {
                if let RenderNodeType::TextRun(run) = &child.node_type {
                    if run.text.chars().any(|ch| ('가'..='힣').contains(&ch)) {
                        column.0 = hu(child.bbox.x + child.bbox.width / 2.0);
                        column.1.push_str(&run.text);
                        column.2.push(hu(child.bbox.y));
                    }
                }
            }
            if !column.1.is_empty() {
                out.push(column);
            }
        }
        node.children.iter().for_each(|child| walk(child, out));
    }
    let mut out = Vec::new();
    walk(&doc.build_page_render_tree(0).unwrap().root, &mut out);
    out
}

#[test]
fn body_letters_stand_where_hancom_prints_them() {
    for name in ["lie", "upright", "long"] {
        let expected = printed(name);
        for saved in ["", "-hancom"] {
            let path = format!("tests/fixtures/vertical_body_spacing/{name}{saved}.hwpx");
            let hwpx = DocumentCore::from_bytes(&std::fs::read(&path).unwrap()).unwrap();
            let hwp = DocumentCore::from_bytes(&hwpx.export_hwp_native().unwrap()).unwrap();
            for (format, doc) in [("HWPX", hwpx), ("HWP", hwp)] {
                let columns = drawn(&doc);
                let texts = |columns: &[Column]| -> Vec<String> {
                    columns.iter().map(|column| column.1.clone()).collect()
                };
                assert_eq!(texts(&columns), texts(&expected), "{path} {format}");
                for (got, want) in columns.iter().zip(&expected) {
                    assert!(
                        (got.0 - want.0).abs() <= 40
                            && got.2.iter().zip(&want.2).all(|(a, b)| (a - b).abs() <= 40),
                        "{path} {format}\n그린 열 {got:?}\n한컴 열 {want:?}"
                    );
                }
            }
        }
    }
}

/// 본문의 위·아래 첨자는 줄인 크기(10pt에서 약 640HU), “ ” … · 는 한 글자 폭만큼 나아간다(한/글 12.30 Mac 인쇄).
#[test]
fn scripts_and_full_width_marks_advance_as_hancom_prints_them() {
    let bytes = std::fs::read("tests/fixtures/vertical_section/lie.hwpx").unwrap();
    for direction in [1, 2] {
        let mut doc = DocumentCore::from_bytes(&bytes).unwrap();
        let setup = format!(r#"{{"textDirection":{direction}}}"#);
        doc.set_section_def_native(0, &setup).unwrap();
        let text = "가나다“라”마…바·사";
        doc.insert_text_native(0, 1, 0, text).unwrap();
        for (at, script) in [(1, "superscript"), (2, "subscript")] {
            doc.apply_char_format_native(0, 1, at, at + 1, &format!(r#"{{"{script}":true}}"#))
                .unwrap();
        }
        let top = |at: usize| {
            let caret = doc.get_cursor_rect_native(0, 1, at).unwrap();
            let caret: serde_json::Value = serde_json::from_str(&caret).unwrap();
            caret["y"].as_f64().unwrap() * 75.0
        };
        for (at, ch) in text.chars().enumerate() {
            let expected = if matches!(at, 1 | 2) { 640.0 } else { 1000.0 };
            let advance = top(at + 1) - top(at);
            assert!(
                (advance - expected).abs() <= 40.0,
                "방향 {direction} {ch}: {advance}"
            );
        }
    }
}
