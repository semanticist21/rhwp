//! 관계형. 번호·개요 문단을 묶음 편집으로 나누거나 있던 글의 번호를 켜고 수준을 바꿔도 줄은 번호 폭을 뺀 너비로 접힌다.
//! 쪽을 나누기 전에는 새 문단의 번호 문자열이 없어, 폭을 모른 채 접으면 뒤에 다른 곳을 고쳐도 틀린 줄이 남는다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::wasm_api::HwpDocument;

type Path = Vec<(usize, usize, usize)>;

/// 글을 넣을 자리. 경로 끝의 문단 번호는 줄마다 바꾼다.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Place {
    Body,
    Cell,
    NestedCell,
    TextBox,
    Footnote,
    Endnote,
    Header,
}

fn control(doc: &HwpDocument, find: impl Fn(&Control) -> bool) -> (usize, usize) {
    doc.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(pi, para)| para.controls.iter().position(&find).map(|ci| (pi, ci)))
        .unwrap()
}

/// 자리의 (문단, 경로)를 만든다. 본문은 빈 경로다.
fn prepare(doc: &mut HwpDocument, place: Place) -> (usize, Path) {
    match place {
        Place::Body => (0, vec![]),
        Place::Cell | Place::NestedCell => {
            doc.create_table_native(0, 0, 0, 1, 2).unwrap();
            let (para, table) = control(doc, |c| matches!(c, Control::Table(_)));
            let mut path = vec![(table, 0, 0)];
            if place == Place::NestedCell {
                doc.create_table_in_cell_by_path_native(0, para, &path, 0, 1, 1, None, None, false)
                    .unwrap();
                let Control::Table(outer) =
                    &doc.document().sections[0].paragraphs[para].controls[table]
                else {
                    unreachable!()
                };
                let (inner_para, inner) = outer.cells[0]
                    .paragraphs
                    .iter()
                    .enumerate()
                    .find_map(|(pi, p)| {
                        p.controls
                            .iter()
                            .position(|c| matches!(c, Control::Table(_)))
                            .map(|ci| (pi, ci))
                    })
                    .unwrap();
                path = vec![(table, 0, inner_para), (inner, 0, 0)];
            }
            (para, path)
        }
        Place::TextBox => {
            doc.create_shape_control_native(
                0,
                0,
                0,
                15000,
                20000,
                0,
                0,
                false,
                "InFrontOfText",
                "textbox",
                false,
                false,
                &[],
            )
            .unwrap();
            let (para, shape) = control(doc, |c| matches!(c, Control::Shape(_)));
            (para, vec![(shape, 0, 0)])
        }
        Place::Footnote => {
            doc.insert_footnote_native(0, 0, 0).unwrap();
            let (para, note) = control(doc, |c| matches!(c, Control::Footnote(_)));
            (para, vec![(note, 0, 0)])
        }
        Place::Endnote => {
            doc.insert_endnote_native(0, 0, 0).unwrap();
            let (para, note) = control(doc, |c| matches!(c, Control::Endnote(_)));
            (para, vec![(note, 0, 0)])
        }
        Place::Header => {
            doc.create_header_footer_native(0, true, 0).unwrap();
            let (para, header) = control(doc, |c| matches!(c, Control::Header(_)));
            (para, vec![(header, 0, 0)])
        }
    }
}

fn paragraphs<'a>(doc: &'a HwpDocument, para: usize, path: &Path) -> &'a [Paragraph] {
    let mut list: &[Paragraph] = &doc.document().sections[0].paragraphs;
    let mut at = para;
    for &(control, cell, next) in path {
        list = match &list[at].controls[control] {
            Control::Table(table) => &table.cells[cell].paragraphs,
            Control::Footnote(note) => &note.paragraphs,
            Control::Endnote(note) => &note.paragraphs,
            Control::Header(header) => &header.paragraphs,
            Control::Shape(shape) => {
                &shape
                    .drawing()
                    .unwrap()
                    .text_box
                    .as_ref()
                    .unwrap()
                    .paragraphs
            }
            other => panic!("{other:?}"),
        };
        at = next;
    }
    list
}

const LINES: usize = 4;

/// 번호나 개요를 준 문단에 긴 줄을 잇달아 친다. 묶음이면 쪽은 끝에 한 번 나눈다.
fn typed(place: Place, head: Head, batch: bool) -> (HwpDocument, usize, Path) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let number = doc.ensure_default_numbering();
    let (para, mut path) = prepare(&mut doc, place);
    give(&mut doc, place, number, para, &path, head);
    if batch {
        doc.begin_batch_native().unwrap();
    }
    let text = "가나다 라마바 사아자 ".repeat(9);
    let len = text.chars().count();
    for line in 0..LINES {
        // 각주·미주 첫 문단의 번호 칸은 엔진이 앞에 둔다.
        match place {
            Place::Body => doc.insert_text_native(0, line, 0, &text).unwrap(),
            Place::Footnote | Place::Endnote => doc
                .insert_text_in_footnote_native(0, para, path[0].0, line, 0, &text)
                .unwrap(),
            Place::Header => doc
                .insert_text_in_header_footer_native(0, true, 0, line, 0, &text)
                .unwrap(),
            _ => {
                path.last_mut().unwrap().2 = line;
                doc.insert_text_in_cell_by_path(0, para, &path, 0, &text)
                    .unwrap()
            }
        };
        if line + 1 == LINES {
            break;
        }
        // 마지막 두 어절을 새 문단으로 넘겨, 나눈 직후의 줄 계산도 함께 본다.
        let at = len - 8;
        match place {
            Place::Body => doc.split_paragraph_native(0, line, at, None).unwrap(),
            Place::Footnote | Place::Endnote => doc
                .split_paragraph_in_footnote_native(0, para, path[0].0, line, at, None)
                .unwrap(),
            Place::Header => doc
                .split_paragraph_in_header_footer_native(0, true, 0, line, at, None)
                .unwrap(),
            _ => doc
                .split_paragraph_in_cell_by_path(0, para, &path, at, None)
                .unwrap(),
        };
    }
    if batch {
        doc.end_batch_native().unwrap();
    }
    if let Some(last) = path.last_mut() {
        last.2 = 0;
    }
    (doc, para, path)
}

fn starts(paragraphs: &[Paragraph]) -> Vec<Vec<u32>> {
    paragraphs
        .iter()
        .map(|para| para.line_segs.iter().map(|line| line.text_start).collect())
        .collect()
}

/// 화면에 그린 줄 조각의 글.
fn drawn(doc: &HwpDocument) -> Vec<String> {
    (0..doc.page_count())
        .flat_map(|page| {
            let layout: serde_json::Value =
                serde_json::from_str(&doc.get_page_text_layout_native(page).unwrap()).unwrap();
            layout["runs"].as_array().unwrap().clone()
        })
        .map(|run| run["text"].as_str().unwrap().to_string())
        .collect()
}

#[test]
fn numbered_paragraphs_split_in_a_batch_fold_like_single_edits() {
    for place in [
        Place::Body,
        Place::Cell,
        Place::NestedCell,
        Place::TextBox,
        Place::Footnote,
        Place::Endnote,
        Place::Header,
    ] {
        for head in [Head::Number(0), Head::Outline(0)] {
            let case = format!("{place:?} {head:?}");
            let (single, para, path) = typed(place, head, false);
            let (batched, _, _) = typed(place, head, true);
            let lines = starts(paragraphs(&batched, para, &path));
            assert_eq!(lines.len(), LINES, "{case}");
            assert!(lines.iter().all(|line| line.len() > 1), "{case}: {lines:?}");
            assert_eq!(lines, starts(paragraphs(&single, para, &path)), "{case}");
            assert_eq!(drawn(&batched), drawn(&single), "{case}");

            let hwp = HwpDocument::from_bytes(&batched.export_hwp_native().unwrap()).unwrap();
            assert_eq!(lines, starts(paragraphs(&hwp, para, &path)), "{case} HWP");
            if matches!(place, Place::Cell | Place::NestedCell) {
                let hwpx = HwpDocument::from_bytes(&batched.export_hwpx_native().unwrap()).unwrap();
                assert_eq!(drawn(&batched), drawn(&hwpx), "{case} HWPX");
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Head {
    Plain,
    Number(u8),
    Outline(u8),
    /// "개요 1" 스타일.
    Style,
}

/// 자리의 첫 문단에 번호·개요·개요 스타일을 준다.
fn give(doc: &mut HwpDocument, place: Place, number: u16, para: usize, path: &Path, head: Head) {
    let (kind, level, id) = match head {
        Head::Plain => return,
        Head::Number(level) => ("Number", level, number),
        Head::Outline(level) => ("Outline", level, 0),
        Head::Style => {
            let style = doc
                .document()
                .doc_info
                .styles
                .iter()
                .position(|style| style.local_name == "개요 1")
                .unwrap();
            match place {
                Place::Body => doc.apply_style_native(0, para, style),
                Place::Header => doc.apply_style_in_header_footer_native(0, true, 0, 0, style),
                _ => doc.apply_cell_style_by_path_native(0, para, path, style),
            }
            .unwrap();
            return;
        }
    };
    let props = format!(r#"{{"headType":"{kind}","paraLevel":{level},"numberingId":{id}}}"#);
    match place {
        Place::Body => doc.apply_para_format_native(0, para, &props),
        Place::Footnote | Place::Endnote => {
            doc.apply_para_format_in_footnote_native(0, para, path[0].0, 0, &props)
        }
        Place::Header => doc.apply_para_format_in_hf_native(0, true, 0, 0, &props),
        _ => doc.apply_para_format_in_cell_by_path(0, para, path, &props),
    }
    .unwrap();
}

/// 있던 글에 번호나 개요를 켜거나 수준을 바꾸거나 개요 스타일을 주면 그 자리에서 번호 폭으로 다시 접는다.
/// 문단 모양을 되돌리면 원래 줄로 돌아온다.
#[test]
fn changing_the_numbers_of_existing_text_refolds_it() {
    // 띄어쓰기가 없어 줄 폭이 한 글자만 줄어도 줄이 달라진다.
    let text = "가나다라마바사아자차".repeat(16);
    let written = |place: Place, head: Head| {
        let mut doc = HwpDocument::create_empty();
        doc.create_blank_document_native().unwrap();
        let number = doc.ensure_default_numbering();
        let (para, path) = prepare(&mut doc, place);
        give(&mut doc, place, number, para, &path, head);
        match place {
            Place::Body => doc.insert_text_native(0, para, 0, &text),
            Place::Footnote | Place::Endnote => {
                doc.insert_text_in_footnote_native(0, para, path[0].0, 0, 0, &text)
            }
            Place::Header => doc.insert_text_in_header_footer_native(0, true, 0, 0, 0, &text),
            _ => doc.insert_text_in_cell_by_path(0, para, &path, 0, &text),
        }
        .unwrap();
        (doc, number, para, path)
    };
    for place in [
        Place::Body,
        Place::Cell,
        Place::NestedCell,
        Place::TextBox,
        Place::Footnote,
        Place::Endnote,
        Place::Header,
    ] {
        let (doc, _, para, path) = written(place, Head::Plain);
        let plain = starts(paragraphs(&doc, para, &path));
        for (before, after) in [
            (Head::Plain, Head::Number(0)),
            (Head::Plain, Head::Outline(0)),
            (Head::Plain, Head::Style),
            (Head::Number(0), Head::Number(4)),
            (Head::Outline(4), Head::Outline(0)),
        ] {
            let (expected, ..) = written(place, after);
            let wanted = starts(paragraphs(&expected, para, &path));
            assert_ne!(wanted, plain, "{place:?} {after:?}");
            for batch in [false, true] {
                let case = format!("{place:?} {before:?} -> {after:?} batch={batch}");
                let (mut doc, number, para, path) = written(place, before);
                let original = starts(paragraphs(&doc, para, &path));
                let shape = paragraphs(&doc, para, &path)[0].para_shape_id;
                if batch {
                    doc.begin_batch_native().unwrap();
                }
                give(&mut doc, place, number, para, &path, after);
                if batch {
                    doc.end_batch_native().unwrap();
                }
                assert_eq!(starts(paragraphs(&doc, para, &path)), wanted, "{case}");
                assert_eq!(drawn(&doc), drawn(&expected), "{case}");
                if matches!(place, Place::Cell | Place::NestedCell) {
                    let hwpx = HwpDocument::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
                    assert_eq!(drawn(&doc), drawn(&hwpx), "{case} HWPX");
                }
                if after == Head::Style {
                    continue;
                }
                if batch {
                    doc.begin_batch_native().unwrap();
                }
                match place {
                    Place::Body => doc.set_para_shape_id_native(0, para, shape),
                    _ => doc.set_cell_para_shape_id_by_path(0, para, &path, shape),
                }
                .unwrap();
                if batch {
                    doc.end_batch_native().unwrap();
                }
                assert_eq!(
                    starts(paragraphs(&doc, para, &path)),
                    original,
                    "{case} 되돌리기"
                );
            }
        }
    }
}
