//! 원고지 구역의 칸·각주 글과 개체·여백이 든 문단도 한/글처럼 칸에 놓인다.
//! 기대값은 같은 문서를 한/글 12.30 Mac에서 다시 조판해 저장한 줄(`linesegarray`)이다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use serde_json::{json, Value};

const FIXTURE: &str = "tests/fixtures/wonggoji/hancom-mac-200-b5.hwp";
const PITCH: i32 = 3968;

fn parse(result: String) -> Value {
    serde_json::from_str(&result).unwrap()
}

fn at(value: &Value, key: &str) -> usize {
    value[key].as_u64().unwrap() as usize
}

fn syllables(count: usize) -> String {
    "가나다라마바사아자차카타파하"
        .chars()
        .cycle()
        .take(count)
        .collect()
}

/// 200자 원고지 서식 끝에 빈 문단을 덧붙이고 그 문단 번호를 준다.
fn manuscript() -> (DocumentCore, usize) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(FIXTURE);
    let mut doc = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    let last = doc.document().sections[0].paragraphs.len() - 1;
    let end = doc.document().sections[0].paragraphs[last]
        .text
        .chars()
        .count();
    doc.split_paragraph_native(0, last, end, None).unwrap();
    (doc, last + 1)
}

fn starts(para: &Paragraph) -> Vec<u32> {
    para.line_segs.iter().map(|line| line.text_start).collect()
}

fn body(doc: &DocumentCore, para: usize) -> &Paragraph {
    &doc.document().sections[0].paragraphs[para]
}

/// 저장했다 연 두 형식.
fn reopened(doc: &DocumentCore) -> [DocumentCore; 2] {
    [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ]
    .map(|bytes| DocumentCore::from_bytes(&bytes).unwrap())
}

#[test]
fn cell_and_note_text_fill_the_cells_of_the_grid() {
    let (mut doc, para) = manuscript();
    let made = parse(doc.create_table_native(0, para, 0, 5, 2).unwrap());
    let (host, control) = (at(&made, "paraIdx"), at(&made, "controlIdx"));
    doc.insert_text_in_cell_native(0, host, control, 0, 0, 0, "칸 안의 글은 어떻게 나뉘나")
        .unwrap();
    doc.insert_text_native(0, 0, 0, "본문").unwrap();
    let made = parse(doc.insert_endnote_native(0, 0, 1).unwrap());
    let endnote = at(&made, "controlIdx");
    doc.insert_text_in_footnote_native(0, 0, endnote, 0, 2, &syllables(30))
        .unwrap();
    let made = parse(doc.insert_footnote_native(0, 0, 2).unwrap());
    let note = at(&made, "controlIdx");
    doc.insert_text_in_footnote_native(0, 0, note, 0, 2, &syllables(30))
        .unwrap();
    let cell = |doc: &DocumentCore| match &body(doc, host).controls[control] {
        Control::Table(table) => table.cells[0].paragraphs[0].clone(),
        other => panic!("{other:?}"),
    };
    let footnote = |doc: &DocumentCore, note: usize| match &body(doc, 0).controls[note] {
        Control::Footnote(note) => note.paragraphs[0].clone(),
        Control::Endnote(note) => note.paragraphs[0].clone(),
        other => panic!("{other:?}"),
    };
    let check = |doc: &DocumentCore| {
        for (para, breaks) in [
            (cell(doc), vec![0, 5, 10]),
            (footnote(doc, note), vec![0, 27]),
            (footnote(doc, endnote), vec![0, 27]),
        ] {
            assert_eq!(starts(&para), breaks);
            for (row, line) in para.line_segs.iter().enumerate() {
                assert_eq!(
                    (line.vertical_pos, line.line_height, line.line_spacing),
                    (row as i32 * PITCH, PITCH, 0)
                );
            }
        }
    };
    check(&doc);
    reopened(&doc).iter().for_each(check);
}

#[test]
fn margins_and_indents_take_whole_cells() {
    // (왼쪽 여백, 첫 줄 들여쓰기, 오른쪽 여백) → 줄 시작. 문단 모양 값은 HWP처럼 두 배로 적는다.
    for ((left, indent, right), breaks) in [
        ((500, 1920, 0), vec![0, 18, 37]),
        ((3000, 0, 0), vec![0, 19, 38]),
        ((3000, -2000, 0), vec![0, 19, 37, 55]),
        ((6000, -2000, 0), vec![0, 18, 35, 52]),
        ((0, -2000, 0), vec![0, 20, 39]),
        ((0, 0, 500), vec![0, 19, 38]),
        ((1000, 0, 1000), vec![0, 18, 36, 54]),
        ((0, 6000, 2000), vec![0, 17, 36, 55]),
    ] {
        let (mut doc, para) = manuscript();
        doc.insert_text_native(0, para, 0, &syllables(56)).unwrap();
        let format = json!({"marginLeft": left, "indent": indent, "marginRight": right});
        doc.apply_para_format_native(0, para, &format.to_string())
            .unwrap();
        assert_eq!(starts(body(&doc, para)), breaks, "{left} {indent} {right}");
        for doc in reopened(&doc) {
            assert_eq!(starts(body(&doc, para)), breaks, "{left} {indent} {right}");
        }
    }
}

#[test]
fn inline_pictures_take_whole_cells_and_rows() {
    let png = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/assets/logo/logo-16.png"
    ))
    .unwrap();
    // (너비, 높이) → 줄 시작과 첫 줄 높이
    for ((width, height), breaks, line_height) in [
        ((1000, 1000), vec![0, 26], 1920),
        ((4000, 2500), vec![0, 25], 2500),
        ((5000, 5000), vec![0, 25], 5000),
    ] {
        let (mut doc, para) = manuscript();
        doc.insert_text_native(0, para, 0, &syllables(30)).unwrap();
        let made = parse(
            doc.insert_picture_native(
                0,
                para,
                3,
                &[],
                &png,
                width,
                height,
                128,
                128,
                "png",
                "",
                None,
                None,
            )
            .unwrap(),
        );
        doc.set_picture_properties_native(
            0,
            para,
            at(&made, "controlIdx"),
            &json!({"treatAsChar": true}).to_string(),
        )
        .unwrap();
        let saved = reopened(&doc);
        for doc in [&doc, &saved[0], &saved[1]] {
            let lines = &body(doc, para).line_segs;
            assert_eq!(starts(body(doc, para)), breaks);
            assert_eq!(lines[0].line_height, line_height);
            let pitch = lines[1].vertical_pos - lines[0].vertical_pos;
            assert_eq!(pitch, (line_height + PITCH - 1) / PITCH * PITCH);
        }
    }
}
