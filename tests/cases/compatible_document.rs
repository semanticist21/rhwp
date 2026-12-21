//! 호환 문서 설정(한컴 파일 > 호환 문서)을 읽고 바꾸고 두 형식으로 옮기는 계약.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::parser::tags::{
    HWPTAG_COMPATIBLE_DOCUMENT, HWPTAG_LAYOUT_COMPATIBILITY, HWPTAG_TRACKCHANGE,
};
use rhwp::wasm_api::HwpDocument;
use serde_json::{json, Value};

/// 대상마다 한컴이 쓰는 표 56 레이아웃 호환 비트(글자·문단·구역·개체·필드).
const PRESETS: [(&str, [u32; 5]); 4] = [
    ("HWP201X", [0; 5]),
    ("HWP200X", [0x020c, 0x0700, 0x30, 0x13, 1]),
    ("MS_WORD", [0x09e3, 0x00cd_f8ff, 0x4f, 0x07ec, 0]),
    ("Hunmin", [0, 0x31_0001, 0, 0x24, 0]),
];

fn blank() -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc
}

fn compat(doc: &HwpDocument) -> Value {
    serde_json::from_str(&doc.get_compatible_document()).unwrap()
}

fn set(doc: &mut HwpDocument, target: &str) -> bool {
    doc.set_compatible_document_native(target).unwrap()
}

fn reopen(doc: &HwpDocument, hwpx: bool) -> HwpDocument {
    let bytes = if hwpx {
        doc.export_hwpx_native().unwrap()
    } else {
        doc.export_hwp_native().unwrap()
    };
    HwpDocument::from_bytes(&bytes).unwrap()
}

fn header_xml(hwpx: &[u8]) -> String {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(hwpx)).unwrap();
    let mut xml = String::new();
    zip.by_name("Contents/header.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

/// 문서에 실린 표 55·56 레코드 본문.
fn records(doc: &HwpDocument) -> Vec<(u16, u16, Vec<u8>)> {
    doc.document()
        .doc_info
        .extra_records
        .iter()
        .filter(|r| {
            matches!(
                r.tag_id,
                HWPTAG_COMPATIBLE_DOCUMENT | HWPTAG_LAYOUT_COMPATIBILITY
            )
        })
        .map(|r| (r.tag_id, r.level, r.data.clone()))
        .collect()
}

#[test]
fn each_target_survives_both_formats_and_conversion() {
    for hwpx_source in [false, true] {
        for (target, flags) in PRESETS.into_iter().rev() {
            // HWPX 출처는 머리 꼬리를 그대로 옮기므로 그 요소도 바뀌는지 본다.
            let mut doc = reopen(&blank(), hwpx_source);
            assert_eq!(compat(&doc)["target"], "HWP201X");
            assert_eq!(set(&mut doc, target), target != "HWP201X", "{target}");
            let expected = json!({ "target": target, "flags": flags });
            assert_eq!(compat(&doc), expected);
            assert!(!set(&mut doc, target), "같은 대상은 바꾸지 않는다");

            for hwpx in [false, true] {
                let saved = reopen(&doc, hwpx);
                assert_eq!(compat(&saved), expected, "{target} hwpx={hwpx}");
                // 다른 형식으로 한 번 더 옮겨도 남는다.
                assert_eq!(
                    compat(&reopen(&saved, !hwpx)),
                    expected,
                    "{target} hwpx={hwpx} 변환"
                );
            }
            let header = header_xml(&doc.export_hwpx_native().unwrap());
            assert_eq!(header.matches("<hh:compatibleDocument").count(), 1);
            assert!(
                header.contains(&format!(
                    r#"<hh:compatibleDocument targetProgram="{target}">"#
                )),
                "{target} hwpx_source={hwpx_source}"
            );
            let saved = records(&reopen(&doc, false));
            assert_eq!(
                saved,
                [
                    (
                        HWPTAG_COMPATIBLE_DOCUMENT,
                        0,
                        PRESETS
                            .iter()
                            .position(|p| p.0 == target)
                            .map(|i| (i as u32).to_le_bytes().to_vec())
                            .unwrap()
                    ),
                    (
                        HWPTAG_LAYOUT_COMPATIBILITY,
                        1,
                        flags.into_iter().flat_map(u32::to_le_bytes).collect()
                    ),
                ],
                "{target}"
            );
        }
    }
}

/// 요약 정보에 한컴 2024(13.0.0.4225) 저장 표시가 남은 대상별 HWP(#8582 대조본).
const HANCOM: [(&str, &str); 3] = [
    ("HWP201X", "empty-201x.hwp"),
    ("HWP200X", "empty-200x.hwp"),
    ("MS_WORD", "word-flags-charFull.hwp"),
];

fn hancom(name: &str) -> HwpDocument {
    let path = format!("tests/fixtures/issue_8582_review_controls/{name}");
    HwpDocument::from_bytes(&std::fs::read(path).unwrap()).unwrap()
}

#[test]
fn a_changed_target_writes_the_records_hancom_saved_for_it() {
    for (target, name) in HANCOM {
        let flags = PRESETS.iter().find(|p| p.0 == target).unwrap().1;
        let saved = hancom(name);
        assert_eq!(
            compat(&saved),
            json!({ "target": target, "flags": flags }),
            "{name}"
        );
        // 다른 대상의 한컴 파일을 이 대상으로 바꿔 저장하면 한컴이 쓴 레코드와 같다.
        for (other, source) in HANCOM {
            if other == target {
                continue;
            }
            let mut doc = hancom(source);
            assert!(set(&mut doc, target), "{source} → {target}");
            for hwpx in [false, true] {
                let reopened = reopen(&reopen(&doc, hwpx), false);
                assert_eq!(
                    records(&reopened),
                    records(&saved),
                    "{source} → {target} hwpx={hwpx}"
                );
            }
        }
    }
}

/// 표 55·56 레코드가 없는 옛 HWP와, 머리에 호환 요소가 없거나 빈 요소만 있는 HWPX에도 설정을 넣는다.
#[test]
fn a_document_without_the_setting_gets_one() {
    let mut doc = blank();
    doc.document_mut().doc_info.extra_records.retain(|r| {
        !matches!(
            r.tag_id,
            HWPTAG_COMPATIBLE_DOCUMENT | HWPTAG_LAYOUT_COMPATIBILITY
        )
    });
    assert_eq!(compat(&doc)["target"], "HWP201X");
    assert!(set(&mut doc, "MS_WORD"));
    assert_eq!(records(&doc).len(), 2);
    let tags: Vec<u16> = doc
        .document()
        .doc_info
        .extra_records
        .iter()
        .map(|r| r.tag_id)
        .collect();
    let at = tags
        .iter()
        .position(|tag| *tag == HWPTAG_COMPATIBLE_DOCUMENT)
        .unwrap();
    assert_eq!(tags[at + 1], HWPTAG_LAYOUT_COMPATIBILITY);
    // 변경 추적 설정이 있으면 그 바로 앞이고, 없으면 맨 끝이다.
    match tags.iter().position(|tag| *tag == HWPTAG_TRACKCHANGE) {
        Some(track) => assert_eq!(track, at + 2),
        None => assert_eq!(tags.len(), at + 2),
    }
    for hwpx in [false, true] {
        assert_eq!(compat(&reopen(&doc, hwpx))["target"], "MS_WORD");
    }

    const CLOSE: &str = "</hh:compatibleDocument>";
    for shape in ["", r#"<hh:compatibleDocument targetProgram="HWP201X"/>"#] {
        let mut doc = reopen(&blank(), true);
        let tail = doc.document_mut().doc_info.hwpx_head_tail.as_mut().unwrap();
        let start = tail.find("<hh:compatibleDocument").unwrap();
        let end = tail.find(CLOSE).unwrap() + CLOSE.len();
        tail.replace_range(start..end, shape);
        assert!(set(&mut doc, "MS_WORD"), "{shape:?}");
        let header = header_xml(&doc.export_hwpx_native().unwrap());
        assert_eq!(
            header.matches("<hh:compatibleDocument").count(),
            1,
            "{shape:?}"
        );
        assert!(header.contains(r#"<hh:compatibleDocument targetProgram="MS_WORD">"#));
        assert_eq!(compat(&reopen(&doc, true))["target"], "MS_WORD");
    }
}

#[test]
fn unknown_target_is_refused_and_leaves_the_document() {
    let mut doc = blank();
    let before = records(&doc);
    assert!(doc.set_compatible_document_native("MS_EXCEL").is_err());
    assert_eq!(records(&doc), before);
}

/// 오피스 호환 문서는 줄 높이를 글꼴 높이로 잡는다(#8582). 대상을 바꾸면 곧바로 다시 조판하고,
/// 한/글 문서로 돌리면 처음 줄 높이로 돌아온다.
#[test]
fn switching_target_reflows_lines_at_once() {
    let mut doc = blank();
    doc.insert_text_native(0, 0, 0, &"가나다 abc ".repeat(40))
        .unwrap();
    let lines = |doc: &HwpDocument| {
        doc.document().sections[0].paragraphs[0]
            .line_segs
            .iter()
            .map(|seg| (seg.vertical_pos, seg.line_height))
            .collect::<Vec<_>>()
    };
    let hwp = lines(&doc);
    assert!(hwp.len() > 1);
    assert!(set(&mut doc, "MS_WORD"));
    let word = lines(&doc);
    assert!(
        word[0].1 > hwp[0].1 && word[1].0 > hwp[1].0,
        "워드 줄이 더 높다: {hwp:?} → {word:?}"
    );
    // 저장한 파일을 다시 열어도 같은 줄이다.
    assert_eq!(lines(&reopen(&doc, false)), word);
    assert!(set(&mut doc, "HWP201X"));
    assert_eq!(lines(&doc), hwp);
}

/// 쪽에 놓인 글 줄의 위쪽 자리.
fn line_tops(doc: &HwpDocument) -> Vec<i64> {
    let layout: Value = serde_json::from_str(&doc.get_page_text_layout_native(0).unwrap()).unwrap();
    layout["runs"]
        .as_array()
        .unwrap()
        .iter()
        .map(|run| run["y"].as_f64().unwrap().round() as i64)
        .collect()
}

/// 표와 미주가 든 문서. `word`면 글을 넣기 전에 오피스 호환 문서로 만든다.
fn table_and_endnote(word: bool) -> HwpDocument {
    let mut doc = blank();
    if word {
        set(&mut doc, "MS_WORD");
    }
    let text = "가나다 abc ".repeat(12);
    let table: Value =
        serde_json::from_str(&doc.create_table_native(0, 0, 0, 2, 2).unwrap()).unwrap();
    let control = table["controlIdx"].as_u64().unwrap() as usize;
    for cell in 0..4 {
        doc.insert_text_in_cell_native(0, 0, control, cell, 0, 0, &text)
            .unwrap();
    }
    doc.insert_text_native(0, 1, 0, "본문 ").unwrap();
    let note: Value = serde_json::from_str(&doc.insert_endnote_native(0, 1, 2).unwrap()).unwrap();
    let control = note["controlIdx"].as_u64().unwrap() as usize;
    doc.insert_text_in_footnote_native(0, 1, control, 0, 0, &text.repeat(3))
        .unwrap();
    doc
}

/// 줄 높이가 달라지므로 표 줄과 미주 글도 곧바로 새 높이로 놓인다. 처음부터 오피스 호환
/// 문서로 쓴 문서와 같고, 저장한 파일을 다시 열어도 같다.
#[test]
fn switching_target_reflows_tables_and_endnotes() {
    let mut doc = table_and_endnote(false);
    let hwp = line_tops(&doc);
    assert!(set(&mut doc, "MS_WORD"));
    let word = line_tops(&doc);
    assert_ne!(word, hwp);
    assert_eq!(word, line_tops(&table_and_endnote(true)));
    assert_eq!(line_tops(&reopen(&doc, false)), word);
}
