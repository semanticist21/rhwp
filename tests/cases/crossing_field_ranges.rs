//! 범위가 서로 엇갈린 메모와 누름틀, 메모와 메모가 저장하고 다시 열어도 자기 끝을 지키는지 본다.
//! 한컴 12.30은 앞 문단에서 시작한 메모를 다음 문단의 누름틀 안에서 끝낸 문서를 그대로 저장한다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::{Control, FieldType};
use rhwp::wasm_api::HwpDocument;
use std::io::{Cursor, Read, Write};

/// 본문 문단들을 `paragraphs`의 `hp:run` 내용으로 바꾼 문서를 연다.
fn open(paragraphs: &[String]) -> DocumentCore {
    let mut blank = HwpDocument::create_empty();
    blank.create_blank_document_native().unwrap();
    blank.insert_text_native(0, 0, 0, "자리").unwrap();
    let bytes = blank.export_hwpx_native().unwrap();
    let mut input = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..input.len() {
        let mut entry = input.by_index(i).unwrap();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        let name = entry.name().expect("HWPX ZIP 엔트리 이름").to_string();
        if name == "Contents/section0.xml" {
            let xml = String::from_utf8(data).unwrap();
            let (head, tail) = xml.split_once("<hp:t>자리</hp:t>").expect("본문 글");
            let rest = paragraphs[1..]
                .iter()
                .map(|run| {
                    format!(
                        r#"<hp:p id="0" paraPrIDRef="0" styleIDRef="0"><hp:run charPrIDRef="0">{run}</hp:run></hp:p>"#
                    )
                })
                .collect::<String>();
            let end = tail.rfind("</hs:sec>").expect("구역 끝");
            data = format!("{head}{}{}{rest}</hs:sec>", paragraphs[0], &tail[..end]).into_bytes();
        }
        let options =
            zip::write::SimpleFileOptions::default().compression_method(entry.compression());
        output.start_file(name, options).unwrap();
        output.write_all(&data).unwrap();
    }
    DocumentCore::from_bytes(&output.finish().unwrap().into_inner()).unwrap()
}

fn text(text: &str) -> String {
    format!("<hp:t>{text}</hp:t>")
}

fn memo(id: u32, number: u32) -> String {
    format!(
        r#"<hp:ctrl><hp:fieldBegin id="{id}" type="MEMO" name="" editable="1" dirty="1" zorder="{number}" fieldid="623209829"><hp:parameters cnt="3" name=""><hp:integerParam name="Prop">0</hp:integerParam><hp:stringParam name="Command">MEMO/65535/{number}/993049840/31299460/시험/\;;</hp:stringParam><hp:integerParam name="Number">{number}</hp:integerParam></hp:parameters><hp:subList id="" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="TOP"><hp:p id="0" paraPrIDRef="0" styleIDRef="0"><hp:run charPrIDRef="0"><hp:t>메모{number}</hp:t></hp:run></hp:p></hp:subList></hp:fieldBegin></hp:ctrl>"#
    )
}

fn click_here(id: u32) -> String {
    format!(
        r#"<hp:ctrl><hp:fieldBegin id="{id}" type="CLICK_HERE" name="F1" editable="1" dirty="1" zorder="-1" fieldid="627272811"><hp:parameters cnt="2" name=""><hp:integerParam name="Prop">9</hp:integerParam><hp:stringParam name="Command" xml:space="preserve">Clickhere:set:47:Direction:wstring:3:안내문 HelpState:wstring:2:메모  </hp:stringParam></hp:parameters></hp:fieldBegin></hp:ctrl>"#
    )
}

fn end(id: u32) -> String {
    format!(r#"<hp:ctrl><hp:fieldEnd beginIDRef="{id}" fieldid="0"/></hp:ctrl>"#)
}

/// 필드마다 (이름, 시작 문단과 글자, 끝 문단과 글자). 끝을 잃은 필드는 실패한다.
fn ranges(core: &DocumentCore) -> Vec<(String, (usize, usize), (usize, usize))> {
    let paragraphs = &core.document().sections[0].paragraphs;
    let mut found = Vec::new();
    for (index, para) in paragraphs.iter().enumerate() {
        for (control, field) in para.controls.iter().enumerate() {
            let Control::Field(field) = field else {
                continue;
            };
            let name = match field.field_type {
                FieldType::ClickHere => "누름틀".to_string(),
                _ => field.memo_paragraphs[0].text.clone(),
            };
            let same = (para.field_ranges.iter()).find(|range| range.control_idx == control);
            let (start, end) = if let Some(range) = same {
                (range.start_char_idx, (index, range.end_char_idx))
            } else {
                let end = (paragraphs.iter().enumerate().skip(index + 1))
                    .find_map(|(at, para)| {
                        (para.orphan_field_ends.iter())
                            .find(|end| end.begin_id_ref == field.field_id)
                            .map(|end| (at, end.char_idx))
                    })
                    .unwrap_or_else(|| panic!("{name}의 끝이 없다"));
                (para.control_text_positions()[control], end)
            };
            found.push((name, (index, start), end));
        }
    }
    found
}

fn check(paragraphs: &[String], expected: &[(&str, (usize, usize), (usize, usize))]) {
    let expected: Vec<_> = (expected.iter())
        .map(|&(name, start, end)| (name.to_string(), start, end))
        .collect();
    let opened = open(paragraphs);
    assert_eq!(ranges(&opened), expected, "연 문서");
    let hwp = DocumentCore::from_bytes(&opened.export_hwp_native().unwrap()).unwrap();
    assert_eq!(ranges(&hwp), expected, "HWP로 저장");
    let hwpx = DocumentCore::from_bytes(&opened.export_hwpx_native().unwrap()).unwrap();
    assert_eq!(ranges(&hwpx), expected, "HWPX로 저장");
    let crossed = DocumentCore::from_bytes(&hwp.export_hwpx_native().unwrap()).unwrap();
    assert_eq!(ranges(&crossed), expected, "HWP를 HWPX로 저장");
}

#[test]
fn a_memo_from_the_previous_paragraph_ends_inside_a_click_here() {
    check(
        &[
            text("ABCD") + &memo(11, 1) + &text("EFGH"),
            [
                text("abcd"),
                click_here(12),
                text("efg"),
                end(11),
                text("hij"),
                end(12),
                text("klmnop"),
            ]
            .concat(),
        ],
        &[("메모1", (0, 4), (1, 7)), ("누름틀", (1, 4), (1, 10))],
    );
}

#[test]
fn a_click_here_from_the_previous_paragraph_ends_inside_a_memo() {
    check(
        &[
            text("ABCD") + &click_here(12) + &text("EFGH"),
            [
                text("ab"),
                memo(11, 1),
                text("cd"),
                end(12),
                text("ef"),
                end(11),
            ]
            .concat(),
        ],
        &[("누름틀", (0, 4), (1, 4)), ("메모1", (1, 2), (1, 6))],
    );
}

#[test]
fn two_memos_that_cross_keep_their_own_ends() {
    let (first, second) = (memo(11, 1), memo(12, 2));
    // 한 문단 안.
    check(
        &[[
            text("가"),
            first.clone(),
            text("나"),
            second.clone(),
            text("다"),
            end(11),
            text("라"),
            end(12),
        ]
        .concat()],
        &[("메모1", (0, 1), (0, 3)), ("메모2", (0, 2), (0, 4))],
    );
    // 앞 메모가 다음 문단의 메모 안에서 끝난다.
    check(
        &[
            text("가") + &first + &text("나"),
            [
                text("다"),
                second.clone(),
                text("라"),
                end(11),
                text("마"),
                end(12),
            ]
            .concat(),
        ],
        &[("메모1", (0, 1), (1, 2)), ("메모2", (1, 1), (1, 3))],
    );
    // 두 메모가 다음 문단에서 시작한 차례대로 끝난다.
    check(
        &[
            [text("가"), first, text("나"), second].concat(),
            [text("다"), end(11), text("라"), end(12)].concat(),
        ],
        &[("메모1", (0, 1), (1, 1)), ("메모2", (0, 2), (1, 2))],
    );
}
