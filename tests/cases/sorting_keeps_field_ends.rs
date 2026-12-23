//! 구역 첫 문단을 뒤로 옮겨 구역 정의를 떼어도 누름틀·메모·책갈피의 끝과 옆 조판 부호의 차례는 그대로다.
use std::io::{Cursor, Read};

use quick_xml::events::Event;
use quick_xml::Reader;
use rhwp::document_core::queries::BookmarkPlace;
use rhwp::document_core::DocumentCore;

/// 본문 맨 위 문단마다 글과 조판 부호가 놓인 차례. 구역·단 정의와 개체 안쪽은 뺀다.
fn order(core: &DocumentCore) -> Vec<String> {
    let bytes = core.export_hwpx_native().unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut xml = String::new();
    zip.by_name("Contents/section0.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    let mut reader = Reader::from_str(&xml);
    let mut out = Vec::new();
    let mut stack: Vec<String> = Vec::new();
    loop {
        let event = reader.read_event().unwrap();
        let mut seen = |name: &str, depth: usize, stack: &[String]| {
            if depth == 1 && name == "p" {
                out.push(String::new());
            }
            let inside = |at: usize, wanted: &str| stack.get(at).is_some_and(|s| s == wanted);
            // 구역 > 문단 > 런 > (조판 부호 > ) 개체
            let direct = depth == 3 && !["secPr", "ctrl", "t"].contains(&name);
            let control = depth == 4 && inside(3, "ctrl") && name != "colPr";
            if direct || control {
                out.last_mut().unwrap().push_str(&format!("<{name}>"));
            }
        };
        match event {
            Event::Start(e) => {
                let name = e.local_name().as_ref().to_string();
                seen(&name, stack.len(), &stack);
                stack.push(name);
            }
            Event::Empty(e) => seen(e.local_name().as_ref(), stack.len(), &stack),
            Event::End(_) => {
                stack.pop();
            }
            Event::Text(text) if stack.len() == 4 && stack[3] == "t" => {
                out.last_mut().unwrap().push_str(text.as_ref());
            }
            Event::Eof => break,
            _ => {}
        }
    }
    out
}

type Put = fn(&mut DocumentCore, usize);

fn body() -> BookmarkPlace {
    BookmarkPlace {
        section: 0,
        para: 0,
        cell_path: vec![],
        header_footer: None,
    }
}

const FIELDS: [(&str, Put); 4] = [
    ("누름틀", |core, at| {
        core.insert_click_here_field_at(0, 0, at, "이름", "", "이름", true)
            .unwrap();
    }),
    ("메모", |core, at| {
        core.insert_memo_json_native(0, 0, 0, at, r#"{"author":"저자","text":"메모"}"#)
            .unwrap();
    }),
    ("블록 책갈피", |core, at| {
        core.add_block_bookmark_native(&body(), 0, 0, at, "구간")
            .unwrap();
    }),
    ("책갈피", |core, at| {
        core.add_bookmark_native(0, 0, at, "자리").unwrap();
    }),
];

const CONTROLS: [(&str, Put); 6] = [
    ("각주", |core, at| {
        core.insert_footnote_native(0, 0, at).unwrap();
    }),
    ("미주", |core, at| {
        core.insert_endnote_native(0, 0, at).unwrap();
    }),
    ("도형", |core, at| {
        core.create_shape_control_native(
            0,
            0,
            at,
            9000,
            6000,
            0,
            0,
            false,
            "InFrontOfText",
            "rectangle",
            false,
            false,
            &[],
        )
        .unwrap();
    }),
    ("수식", |core, at| {
        core.insert_equation_native(0, 0, at, "x", 1000, 0).unwrap();
    }),
    ("머리말", |core, _| {
        core.create_header_footer_native(0, true, 0).unwrap();
    }),
    ("새 번호", |core, at| {
        core.insert_new_number_native(0, 0, at, 7).unwrap();
    }),
];

#[test]
fn moving_the_first_paragraph_of_a_section_keeps_its_field_ends() {
    let mut wrong = Vec::new();
    for text in ["", "가나"] {
        let length = text.chars().count();
        for (field, put_field) in FIELDS {
            for (control, put_control) in CONTROLS {
                for field_first in [true, false] {
                    for source in 0..3 {
                        if text.is_empty() && ["메모", "블록 책갈피"].contains(&field) {
                            continue;
                        }
                        for at in [length, 0] {
                            let mut core = DocumentCore::new_empty();
                            core.create_blank_document_native().unwrap();
                            core.insert_text_native(0, 0, 0, text).unwrap();
                            core.split_paragraph_native(0, 0, length, None).unwrap();
                            core.insert_text_native(0, 1, 0, "다라").unwrap();
                            let label =
                                format!("{text:?} {field} {control} {field_first} {source} {at}");
                            if field_first {
                                put_field(&mut core, length);
                                put_control(&mut core, at);
                            } else {
                                put_control(&mut core, at);
                                put_field(&mut core, length);
                            }
                            if source > 0 {
                                let bytes = match source {
                                    1 => core.export_hwp_native(),
                                    _ => core.export_hwpx_native(),
                                };
                                core = DocumentCore::from_bytes(&bytes.unwrap()).unwrap();
                            }
                            let before = order(&core);
                            core.reorder_paragraphs_by_path_native(0, 0, &[], 0, &[1, 0])
                                .unwrap();
                            let after = order(&core);
                            if after != [before[1].clone(), before[0].clone()] {
                                wrong.push(format!("{label}: {before:?} -> {after:?}"));
                            }
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}
