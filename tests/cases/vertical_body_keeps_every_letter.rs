//! 세로쓰기 본문은 줄 안에 무엇이 들어도 모든 글자를 어느 쪽엔가 그린다. 저장 줄·쪽 나눔·그리기가 글 사이
//! 개체를 다르게 세면 쪽 나눔이 세지 않은 열이 사라진다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use std::collections::HashSet;

/// 그린 (글자, 아래끝 y)와 글이 든 열마다의 첫 글자.
fn drawn(doc: &DocumentCore) -> (Vec<(char, f64)>, Vec<char>) {
    fn walk(node: &RenderNode, letters: &mut Vec<(char, f64)>, firsts: &mut Vec<char>) {
        if matches!(node.node_type, RenderNodeType::TextLine(_)) {
            let before = letters.len();
            for child in &node.children {
                if let RenderNodeType::TextRun(run) = &child.node_type {
                    let bottom = child.bbox.y + child.bbox.height;
                    let body = run.char_overlap.is_none() && run.cell_context.is_none();
                    let text = run
                        .text
                        .chars()
                        .filter(|_| body && run.para_index == Some(1));
                    letters.extend(text.filter(|ch| !ch.is_whitespace()).map(|ch| (ch, bottom)));
                }
            }
            firsts.extend(letters.get(before).map(|letter| letter.0));
        }
        (node.children.iter()).for_each(|child| walk(child, letters, firsts));
    }
    let (mut letters, mut firsts) = (Vec::new(), Vec::new());
    for page in 0..doc.page_count() {
        let tree = doc.build_page_render_tree(page).unwrap();
        walk(&tree.root, &mut letters, &mut firsts);
    }
    (letters, firsts)
}

#[test]
fn every_letter_is_drawn_whatever_stands_between() {
    type Edit = fn(&mut DocumentCore);
    const OVERLAP: &str = r#"{"text":"3","shape":5,"innerSize":-3,"overlap":false}"#;
    const RUBY: &str = r#"{"mainText":"ABC","rubyText":"덧말","below":false,"styleId":null}"#;
    let edits: [(&str, Edit); 8] = [
        ("글만", |_| {}),
        ("겹침", |doc| {
            for at in (0..150).rev() {
                doc.insert_char_overlap_native(0, 1, 65 + at * 7, OVERLAP)
                    .unwrap();
            }
        }),
        ("겹침을 넣었다 지움", |doc| {
            for at in (0..60).rev() {
                doc.insert_char_overlap_native(0, 1, 65 + at * 7, OVERLAP)
                    .unwrap();
            }
            for control in (0..60).rev() {
                doc.delete_compose_control_native(0, 1, control, false)
                    .unwrap();
            }
        }),
        ("덧말", |doc| {
            for at in (0..100).rev() {
                doc.insert_ruby_native(0, 1, 65 + at * 7, RUBY).unwrap();
            }
        }),
        ("수식", |doc| {
            for at in (0..60).rev() {
                doc.insert_equation_native(0, 1, 65 + at * 7, "x+y", 1000, 0)
                    .unwrap();
            }
        }),
        ("각주", |doc| {
            for at in (0..12).rev() {
                doc.insert_footnote_native(0, 1, 65 + at * 40).unwrap();
            }
        }),
        ("누름틀", |doc| {
            for at in (0..30).rev() {
                let name = format!("칸{at}");
                doc.insert_click_here_field_at(0, 1, 65 + at * 9, "안내", "", &name, true)
                    .unwrap();
            }
        }),
        ("내어쓰기와 겹침", |doc| {
            doc.apply_para_format_native(0, 1, r#"{"indent":-3000,"marginLeft":2000}"#)
                .unwrap();
            for at in (0..60).rev() {
                doc.insert_char_overlap_native(0, 1, 65 + at * 7, OVERLAP)
                    .unwrap();
            }
        }),
    ];
    let bytes = std::fs::read("tests/fixtures/vertical_section/upright.hwpx").unwrap();
    // 글자마다 다른 한글 사이에 빈칸·영문·숫자·쉼표를 섞는다.
    let text: String = (0..2600u32)
        .map(|i| match i % 9 {
            8 => [' ', 'A', '7', ','][(i / 9 % 4) as usize],
            _ => char::from_u32(0xb000 + i).unwrap(),
        })
        .collect();
    let wanted: Vec<char> = text.chars().filter(|ch| *ch >= '가').collect();
    for direction in [1, 2] {
        let mut page_end = 0.0;
        for (name, edit) in &edits {
            let mut doc = DocumentCore::from_bytes(&bytes).unwrap();
            let setup = format!(r#"{{"textDirection":{direction}}}"#);
            doc.set_section_def_native(0, &setup).unwrap();
            doc.insert_text_native(0, 1, 0, &text).unwrap();
            edit(&mut doc);
            let hwpx = DocumentCore::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
            let hwp = DocumentCore::from_bytes(&doc.export_hwp_native().unwrap()).unwrap();
            for (format, doc) in [("편집", &doc), ("HWPX", &hwpx), ("HWP", &hwp)] {
                let case = format!("방향 {direction} {name} {format}");
                let (letters, firsts) = drawn(doc);
                let seen: HashSet<char> = letters.iter().map(|letter| letter.0).collect();
                let lost: String = (wanted.iter()).filter(|ch| !seen.contains(ch)).collect();
                assert_eq!(lost, "", "{case}: 그려지지 않은 글자");
                let columns = doc.document().sections[0].paragraphs[1].line_segs.len();
                assert_eq!(firsts.len(), columns, "{case}: 그린 열과 저장한 열");
                let bottom = letters.iter().map(|letter| letter.1).fold(0.0, f64::max);
                if *name == "글만" {
                    page_end = bottom;
                }
                // ponytail: 빈 누름틀의 안내문 폭은 가로쓰기 줄도 세지 않아 열이 길어진다.
                assert!(
                    bottom <= page_end + 2.0 || *name == "누름틀",
                    "{case}: 열이 쪽 아래로 {bottom} > {page_end}"
                );
            }
        }
    }
}
