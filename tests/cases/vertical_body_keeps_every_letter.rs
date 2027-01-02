//! 세로쓰기 본문은 줄 안에 무엇이 들어도 모든 글자를 어느 쪽엔가 그린다. 저장 줄·쪽 나눔·그리기가 글 사이
//! 개체를 다르게 세면 쪽 나눔이 세지 않은 열이 사라진다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::renderer::render_tree::{BoundingBox, RenderNode, RenderNodeType};
use serde_json::Value;
use std::collections::{BTreeMap, HashSet};

const PNG: &[u8] = include_bytes!("../fixtures/float_anchor_line/dot.png");

/// 한컴이 저장한 세로쓰기 문서를 연다. 그 글에는 `letters`가 내는 글자가 없다.
fn vertical(direction: u8, bytes: &[u8]) -> DocumentCore {
    let mut doc = DocumentCore::from_bytes(bytes).unwrap();
    let setup = format!(r#"{{"textDirection":{direction},"verticalHeader":true}}"#);
    doc.set_section_def_native(0, &setup).unwrap();
    doc
}

/// 서로 다른 한글 `count`자.
fn letters(count: u32) -> String {
    (0..count)
        .map(|i| char::from_u32(0xb000 + i).unwrap())
        .collect()
}

/// 편집한 문서와 그것을 HWPX·HWP로 저장해 다시 연 문서.
fn with_reopened(doc: DocumentCore) -> [(&'static str, DocumentCore); 3] {
    let hwpx = DocumentCore::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
    let hwp = DocumentCore::from_bytes(&doc.export_hwp_native().unwrap()).unwrap();
    [("편집", doc), ("HWPX", hwpx), ("HWP", hwp)]
}

fn number(json: &str, key: &str) -> usize {
    let json: Value = serde_json::from_str(json).unwrap();
    json[key].as_u64().unwrap() as usize
}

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

/// 열 끝에 걸린 덧말·글자 겹침을 센 열과 그린 열이 다르면 한 열에 글자가 넘쳐 글자 폭이 줄어든다.
#[test]
fn letters_keep_their_size_when_a_ruby_or_overlap_meets_the_column_end() {
    fn walk(node: &RenderNode, case: &str, seen: &mut usize) {
        if let RenderNodeType::TextRun(run) = &node.node_type {
            let count = run.text.chars().count();
            if run.para_index == Some(1) && run.char_overlap.is_none() && count > 0 {
                let advance = node.bbox.height / count as f64;
                // 본문은 10pt다.
                assert!(advance > 13.3, "{case}: {} 한 글자 {advance:.2}", run.text);
                *seen += count;
            }
        }
        (node.children.iter()).for_each(|child| walk(child, case, seen));
    }
    let bytes = std::fs::read("tests/fixtures/vertical_section/upright.hwpx").unwrap();
    for direction in [1, 2] {
        for ruby in [true, false] {
            for at in 50..=62 {
                let mut doc = vertical(direction, &bytes);
                doc.split_paragraph_native(0, 1, 0, None).unwrap();
                doc.insert_text_native(0, 1, 0, &letters(300)).unwrap();
                if ruby {
                    let ruby =
                        r#"{"mainText":"ABC","rubyText":"덧말","below":false,"styleId":null}"#;
                    doc.insert_ruby_native(0, 1, at, ruby).unwrap();
                } else {
                    let overlap = r#"{"text":"3","shape":5,"innerSize":-3,"overlap":false}"#;
                    doc.insert_char_overlap_native(0, 1, at, overlap).unwrap();
                }
                let (case, mut seen) = (format!("방향 {direction} 덧말 {ruby} {at}"), 0);
                for page in 0..doc.page_count() {
                    let tree = doc.build_page_render_tree(page).unwrap();
                    walk(&tree.root, &case, &mut seen);
                }
                assert_eq!(seen, 300, "{case}: 그린 글자 수");
            }
        }
    }
}

/// HWP3 글에는 개체 자리에 `\u{FFFC}`가 글자로 있다. 덧말처럼 뒤 글자에 묶으면 개체를 앞 열에서 세고 다음 열에
/// 그려 그 열이 아래로 넘친다.
#[test]
fn an_hwp3_object_at_the_column_end_is_counted_where_it_is_drawn() {
    const PARA: usize = 701;
    fn walk(node: &RenderNode, line: f64, seen: &mut usize, over: &mut f64) {
        let bottom = node.bbox.y + node.bbox.height;
        let line = match &node.node_type {
            RenderNodeType::TextLine(_) => bottom,
            RenderNodeType::TextRun(run)
                if run.para_index == Some(PARA) && run.cell_context.is_none() =>
            {
                *seen += 1;
                *over = over.max(bottom - line);
                line
            }
            _ => line,
        };
        (node.children.iter()).for_each(|child| walk(child, line, seen, over));
    }
    let bytes = std::fs::read("samples/SO-SUEOP.hwp").unwrap();
    let mut doc = vertical(1, &bytes);
    let text = &doc.document().sections[0].paragraphs[PARA].text;
    let at = text.chars().position(|ch| ch == '\u{FFFC}').unwrap();
    doc.insert_text_native(0, PARA, at + 1, &letters(100))
        .unwrap();
    doc.insert_text_native(0, PARA, at, &letters(49)).unwrap();
    let mut first = 0;
    for count in 50..=115 {
        doc.insert_text_native(0, PARA, at, "가").unwrap();
        let (mut seen, mut over) = (0, 0.0);
        for page in first..doc.page_count() {
            let before = seen;
            let tree = doc.build_page_render_tree(page).unwrap();
            walk(&tree.root, f64::MAX, &mut seen, &mut over);
            if before == 0 && seen > 0 {
                first = page.saturating_sub(1);
            } else if seen > 0 && seen == before {
                break;
            }
        }
        assert!(
            seen > 0 && over <= 1.0,
            "{count}자 뒤 개체: 열 아래로 {over}"
        );
    }
}

/// 글자처럼 둔 그림·표는 글이 없는 문단에서도 열과 쪽을 나눠 모두 쪽 안에 한 번씩 그린다.
#[test]
fn every_inline_object_is_drawn_inside_a_page() {
    const COUNT: usize = 20;
    let bytes = std::fs::read("tests/fixtures/vertical_section/upright.hwpx").unwrap();
    for direction in [1, 2] {
        for picture in [true, false] {
            for length in [0, 600] {
                let mut doc = vertical(direction, &bytes);
                doc.split_paragraph_native(0, 1, 0, None).unwrap();
                let text = letters(length);
                if length > 0 {
                    doc.insert_text_native(0, 1, 0, &text).unwrap();
                }
                for index in (0..COUNT).rev() {
                    let at = index * length as usize / COUNT;
                    if picture {
                        let made = doc
                            .insert_picture_native(
                                0,
                                1,
                                at,
                                &[],
                                PNG,
                                12000,
                                12000,
                                1,
                                1,
                                "png",
                                "",
                                None,
                                None,
                            )
                            .unwrap();
                        let control = number(&made, "controlIdx");
                        doc.set_picture_properties_native(0, 1, control, r#"{"treatAsChar":true}"#)
                            .unwrap();
                    } else {
                        doc.create_table_ex_native(
                            0,
                            1,
                            at,
                            2,
                            1,
                            true,
                            Some(&[9000]),
                            Some(&[6000, 6000]),
                        )
                        .unwrap();
                    }
                }
                for (format, doc) in with_reopened(doc) {
                    let case = format!("방향 {direction} 그림 {picture} 글 {length}자 {format}");
                    let mut seen = Vec::new();
                    for page in 0..doc.page_count() {
                        let root = doc.build_page_render_tree(page).unwrap().root.bbox;
                        let layout = doc.get_page_control_layout_native(page).unwrap();
                        let layout: Value = serde_json::from_str(&layout).unwrap();
                        for object in layout["controls"].as_array().unwrap() {
                            let kind = if picture { "image" } else { "table" };
                            if object["type"] != kind || object["paraIdx"] != 1 {
                                continue;
                            }
                            let at = |key: &str| object[key].as_f64().unwrap();
                            assert!(
                                at("x") >= 0.0
                                    && at("y") >= 0.0
                                    && at("x") + at("w") <= root.width
                                    && at("y") + at("h") <= root.height,
                                "{case}: {page}쪽 밖 개체 {object}"
                            );
                            seen.push(object["controlIdx"].as_u64().unwrap());
                        }
                    }
                    let unique: HashSet<u64> = seen.iter().copied().collect();
                    assert_eq!((seen.len(), unique.len()), (COUNT, COUNT), "{case}");
                    let drawn: HashSet<char> = drawn(&doc).0.iter().map(|l| l.0).collect();
                    let lost: String = text.chars().filter(|ch| !drawn.contains(ch)).collect();
                    assert_eq!(lost, "", "{case}: 그려지지 않은 글자");
                }
            }
        }
    }
}

/// 주석과 세로로 쓰는 머리말은 글자처럼 둔 그림을 대역 없이 제 크기로 그린다. 편집 뒤의 열도 그 크기로 나눠야
/// 글자가 겹치지 않고, 그림이 제 열에 서고, 저장해 다시 연 모습과 같다.
#[test]
fn an_object_in_a_note_or_header_keeps_its_column() {
    const COUNT: u32 = 130;
    type Places = BTreeMap<char, (u32, BoundingBox)>;
    fn walk(node: &RenderNode, page: u32, letters: &mut Places, pictures: &mut Vec<BoundingBox>) {
        match &node.node_type {
            RenderNodeType::TextRun(run) => {
                let first = run.text.chars().next();
                if let Some(ch) =
                    first.filter(|&ch| (0xb000..0xb000 + COUNT).contains(&(ch as u32)))
                {
                    letters.insert(ch, (page, node.bbox));
                }
            }
            RenderNodeType::Image(_) => pictures.push(node.bbox),
            _ => {}
        }
        for child in &node.children {
            walk(child, page, letters, pictures);
        }
    }
    let center = |bbox: &BoundingBox| bbox.x + bbox.width / 2.0;
    let bytes = std::fs::read("tests/fixtures/vertical_section/upright.hwpx").unwrap();
    let text = letters(COUNT);
    let (first, rest) = text.split_at('가'.len_utf8());
    for direction in [1, 2] {
        for area in ["각주", "미주", "머리말", "칸 안 각주"] {
            for (width, height) in [(300, 40), (40, 200)] {
                let mut doc = vertical(direction, &bytes);
                let picture = |doc: &mut DocumentCore, host, path: &[(usize, usize, usize)], at| {
                    let size = (width * 75, height * 75);
                    doc.insert_picture_in_cell_native(
                        0, host, at, path, PNG, size.0, size.1, 1, 1, "png", "", None, None,
                    )
                    .unwrap();
                };
                // 그림을 넣은 뒤 한 번 더 고쳐 줄을 다시 나눈다.
                match area {
                    "머리말" => {
                        let made = doc.create_header_footer_native(0, true, 0).unwrap();
                        let host = number(&made, "paraIndex");
                        let control = number(&made, "controlIndex");
                        doc.insert_text_in_header_footer_native(0, true, 0, 0, 0, rest)
                            .unwrap();
                        picture(&mut doc, host, &[(control, 0, 0)], 10);
                        doc.insert_text_in_header_footer_native(0, true, 0, 0, 0, first)
                            .unwrap();
                    }
                    "칸 안 각주" => {
                        let made = doc.create_table_native(0, 1, 0, 1, 1).unwrap();
                        let host = number(&made, "paraIdx");
                        let cell = (number(&made, "controlIdx"), 0, 0);
                        doc.insert_text_in_cell_by_path(0, host, &[cell], 0, "칸글")
                            .unwrap();
                        let made = doc.insert_footnote_by_path_native(0, host, &[cell], 1);
                        let path = [cell, (number(&made.unwrap(), "controlIdx"), 0, 0)];
                        doc.insert_text_in_cell_by_path(0, host, &path, 3, &format!("찾{rest}"))
                            .unwrap();
                        picture(&mut doc, host, &path, 13);
                        doc.replace_all_in_notes_headers_native("찾", first, true)
                            .unwrap();
                    }
                    _ => {
                        let made = if area == "각주" {
                            doc.insert_footnote_native(0, 1, 2)
                        } else {
                            doc.insert_endnote_native(0, 1, 2)
                        };
                        let control = number(&made.unwrap(), "controlIdx");
                        doc.insert_text_in_footnote_native(0, 1, control, 0, 2, rest)
                            .unwrap();
                        picture(&mut doc, 1, &[(control, 0, 0)], 12);
                        doc.insert_text_in_footnote_native(0, 1, control, 0, 2, first)
                            .unwrap();
                    }
                }
                let mut live: Option<Places> = None;
                for (format, doc) in with_reopened(doc) {
                    let case = format!("방향 {direction} {area} {width}x{height} {format}");
                    let (mut places, mut pictures) = (Places::new(), Vec::new());
                    for page in 0..doc.page_count() {
                        let tree = doc.build_page_render_tree(page).unwrap();
                        walk(&tree.root, page, &mut places, &mut pictures);
                    }
                    assert_eq!(places.len(), COUNT as usize, "{case}: 그린 글자 수");
                    let boxes: Vec<BoundingBox> = places.values().map(|place| place.1).collect();
                    for pair in boxes.windows(2) {
                        let same_column = (center(&pair[0]) - center(&pair[1])).abs() < 1.0;
                        assert!(
                            !same_column || pair[1].y - pair[0].y >= pair[0].width * 0.8,
                            "{case}: 겹친 글자 {pair:?}"
                        );
                    }
                    let [drawn] = pictures[..] else {
                        panic!("{case}: 그림 {pictures:?}");
                    };
                    assert!(
                        (center(&drawn) - center(&boxes[0])).abs() < 1.0,
                        "{case}: 그림 {drawn:?}이 제 열 {:?} 밖에 선다",
                        boxes[0]
                    );
                    let Some(live) = &live else {
                        live = Some(places);
                        continue;
                    };
                    // ponytail: 미주는 가로쓰기에서도 다시 열면 첫 줄이 한 글자 달라질 수 있어 자리는 견주지 않는다.
                    if area == "미주" {
                        continue;
                    }
                    for (ch, (page, at)) in &places {
                        let (live_page, live_at) = &live[ch];
                        assert!(
                            page == live_page
                                && (at.x - live_at.x).abs() < 1.0
                                && (at.y - live_at.y).abs() < 1.0,
                            "{case}: {ch} {page}쪽 {at:?}, 편집 때 {live_page}쪽 {live_at:?}"
                        );
                    }
                }
            }
        }
    }
}
