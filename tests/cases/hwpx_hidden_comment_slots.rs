//! 관계형: 새로 만든 머리말·꼬리말·바탕쪽 문단의 숨은 설명·책갈피는 HWPX 저장 뒤에도 같은 글자 앞에
//! 있고, 옛 rhwp가 숨은 설명 슬롯 없이 줄 시작을 적은 구역 첫 문단 HWPX는 지금 축으로 다시 짠 줄로 연다.
//! 주석 갱신 2026-12-16T12:00:00+09:00. 새 파일.
//! 입력은 메모리에서 공개 편집 API로 만든 문서와, 그 HWPX의 줄 시작만 옛 저장기 값(설명 2개 = 16유닛
//! 앞)으로 바꾼 사본이다. 독립 Print의 실물 px 좌표나 golden을 고정하지 않고 같은 문서의 세션 줄과 견준다.
//!
//! 기준(한/글 규칙): 표지는 저장 형식과 관계없이 제 글자 앞에 있고, 다시 연 문서의 줄은 저장한 문서와 같다.
#![cfg(not(target_arch = "wasm32"))]

use std::io::{Cursor, Read, Write};

use rhwp::document_core::queries::{BookmarkHeaderFooter, BookmarkPlace};
use rhwp::document_core::{DocumentCore, MASTER_PAGE_APPLY_BASE};
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use serde_json::Value;

fn ok(text: &str) -> Value {
    let value: Value = serde_json::from_str(text).unwrap();
    assert_eq!(value["ok"], true, "{value}");
    value
}

fn blank() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core
}

/// 글 사이에 표지를 놓인 글자 자리와 저장 차례대로 끼워 읽는다.
fn snapshot(para: &Paragraph) -> String {
    let positions = para.control_text_positions();
    let chars: Vec<char> = para.text.chars().collect();
    let mut out = String::new();
    for at in 0..=chars.len() {
        for (control, &position) in para.controls.iter().zip(&positions) {
            if position == at {
                out.push_str(match control {
                    Control::Bookmark(_) => "[책갈피]",
                    Control::HiddenComment(_) => "[숨은설명]",
                    _ => "[기타]",
                });
            }
        }
        out.extend(chars.get(at));
    }
    out
}

/// (머리말, 꼬리말, 바탕쪽) 첫 문단.
fn header_footer_master(core: &DocumentCore) -> [String; 3] {
    let section = &core.document().sections[0];
    let first = |is_header: bool| {
        section.paragraphs[0]
            .controls
            .iter()
            .find_map(|control| match control {
                Control::Header(h) if is_header => Some(snapshot(&h.paragraphs[0])),
                Control::Footer(f) if !is_header => Some(snapshot(&f.paragraphs[0])),
                _ => None,
            })
            .unwrap()
    };
    [
        first(true),
        first(false),
        snapshot(&section.section_def.master_pages[0].paragraphs[0]),
    ]
}

#[test]
fn marks_in_new_header_footer_and_master_page_keep_their_places() {
    let mut core = blank();
    core.insert_text_native(0, 0, 0, "body").unwrap();
    ok(&core.create_header_footer_native(0, true, 0).unwrap());
    core.insert_text_in_header_footer_native(0, true, 0, 0, 0, "head")
        .unwrap();
    let header = core.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .position(|control| matches!(control, Control::Header(_)))
        .unwrap();
    for offset in [4, 0] {
        ok(&core
            .insert_hidden_comment_native(0, 0, &[(header, 0, 0)], offset)
            .unwrap());
    }
    ok(&core.create_header_footer_native(0, false, 0).unwrap());
    core.insert_text_in_header_footer_native(0, false, 0, 0, 0, "foot")
        .unwrap();
    core.create_master_page_native(0, "{\"applyTo\":0}")
        .unwrap();
    core.insert_text_in_header_footer_native(0, false, MASTER_PAGE_APPLY_BASE, 0, 0, "page")
        .unwrap();
    for (apply_to, offset, name) in [
        (0, 4, "꼬리끝"),
        (0, 1, "꼬리앞"),
        (MASTER_PAGE_APPLY_BASE, 4, "바탕끝"),
        (MASTER_PAGE_APPLY_BASE, 2, "바탕앞"),
    ] {
        let place = BookmarkPlace {
            section: 0,
            para: 0,
            cell_path: Vec::new(),
            header_footer: Some(BookmarkHeaderFooter {
                is_header: false,
                apply_to,
            }),
        };
        ok(&core.add_bookmark_at_native(&place, offset, name).unwrap());
    }
    let expected = [
        "[숨은설명]head[숨은설명]".to_owned(),
        "f[책갈피]oot[책갈피]".to_owned(),
        "pa[책갈피]ge[책갈피]".to_owned(),
    ];
    assert_eq!(header_footer_master(&core), expected, "세션");
    for (format, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(
            header_footer_master(&reopened),
            expected,
            "{format} 다시 열기"
        );
    }
}

/// 구역 첫 문단의 그린 줄마다 글자 수.
fn first_paragraph_lines(core: &DocumentCore) -> Vec<usize> {
    let layout: Value =
        serde_json::from_str(&core.get_page_text_layout_native(0).unwrap()).unwrap();
    let mut lines: Vec<(f64, usize)> = Vec::new();
    for run in layout["runs"].as_array().unwrap() {
        if run["paraIdx"] != 0 || run.get("cellPath").is_some() {
            continue;
        }
        let y = run["y"].as_f64().unwrap();
        let count = run["text"].as_str().unwrap().chars().count();
        match lines.iter_mut().find(|(at, _)| (at - y).abs() < 0.5) {
            Some((_, total)) => *total += count,
            None => lines.push((y, count)),
        }
    }
    lines.sort_by(|a, b| a.0.total_cmp(&b.0));
    lines.into_iter().map(|(_, count)| count).collect()
}

/// 옛 저장기는 구역·단 정의 슬롯(16유닛)을 숨은 설명 2개로 채우고 줄 시작을 설명 슬롯 없이 적었다.
fn as_old_writer(hwpx: Vec<u8>) -> Vec<u8> {
    let mut src = zip::ZipArchive::new(Cursor::new(hwpx)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..src.len() {
        let mut entry = src.by_index(index).unwrap();
        let name = entry.name().unwrap().into_owned();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        if name == "Contents/section0.xml" {
            let xml = String::from_utf8(data).unwrap();
            let mut parts = xml.split("textpos=\"");
            let mut patched = parts.next().unwrap().to_owned();
            for part in parts {
                let digits = part.find('"').unwrap();
                let pos: u32 = part[..digits].parse().unwrap();
                patched.push_str("textpos=\"");
                patched.push_str(&pos.saturating_sub(16).to_string());
                patched.push_str(&part[digits..]);
            }
            assert_ne!(patched, xml, "줄 시작을 바꾼다");
            data = patched.into_bytes();
        }
        let method = if name == "mimetype" {
            zip::CompressionMethod::Stored
        } else {
            zip::CompressionMethod::Deflated
        };
        out.start_file(
            name.as_str(),
            zip::write::SimpleFileOptions::default().compression_method(method),
        )
        .unwrap();
        out.write_all(&data).unwrap();
    }
    out.finish().unwrap().into_inner()
}

#[test]
fn section_first_paragraph_with_two_hidden_comments_opens_with_its_lines() {
    let mut core = blank();
    let long = "가나다라마바사아자차카타파하".repeat(12);
    core.insert_text_native(0, 0, 0, &long).unwrap();
    for _ in 0..2 {
        ok(&core.insert_hidden_comment_native(0, 0, &[], 0).unwrap());
    }
    let lines = first_paragraph_lines(&core);
    assert!(lines.len() > 2, "{lines:?}");
    assert_eq!(lines.iter().sum::<usize>(), long.chars().count());
    let hwpx = core.export_hwpx_native().unwrap();
    // 지금 저장기가 쓴 파일은 저장한 줄 그대로 연다.
    let current = DocumentCore::from_bytes(&hwpx).unwrap();
    assert_eq!(first_paragraph_lines(&current), lines, "지금 저장기");
    // 옛 저장기 줄 시작은 버리고 다시 짠다.
    let old = DocumentCore::from_bytes(&as_old_writer(hwpx)).unwrap();
    assert_eq!(first_paragraph_lines(&old), lines, "옛 저장기");
}
