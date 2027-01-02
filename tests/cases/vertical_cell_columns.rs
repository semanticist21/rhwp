//! 세로쓰기 표 칸은 칸 높이로 열을 나눈다. 기대 값은 한/글 12.30 Mac이 같은 문서를 저장한 줄이다.

use rhwp::model::control::Control;
use rhwp::wasm_api::HwpDocument;

/// 높이 `height`의 세로쓰기(`direction`) 한 칸 표에 `text`를 넣은 문서와 표의 (문단, 컨트롤) 번호.
fn vertical_cell(
    text: &str,
    direction: u8,
    char_units: bool,
    height: u32,
) -> (HwpDocument, usize, usize) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let made: serde_json::Value =
        serde_json::from_str(&doc.create_table_native(0, 0, 0, 1, 2).unwrap()).unwrap();
    let para = made["paraIdx"].as_u64().unwrap() as usize;
    let control = made["controlIdx"].as_u64().unwrap() as usize;
    doc.set_cell_properties_native(
        0,
        para,
        control,
        0,
        &format!(r#"{{"textDirection":{direction},"height":{height}}}"#),
    )
    .unwrap();
    let units = if char_units { (1, 2) } else { (0, 0) };
    doc.apply_para_format_in_cell_native(
        0,
        para,
        control,
        0,
        0,
        &format!(
            r#"{{"koreanBreakUnit":{},"englishBreakUnit":{}}}"#,
            units.0, units.1
        ),
    )
    .unwrap();
    doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, text)
        .unwrap();
    (doc, para, control)
}

/// 첫 칸의 열마다 든 글과 열 길이.
fn columns(doc: &HwpDocument, para: usize, control: usize) -> (Vec<String>, i32) {
    let Control::Table(table) = &doc.document().sections[0].paragraphs[para].controls[control]
    else {
        panic!("표");
    };
    let cell_para = &table.cells[0].paragraphs[0];
    let text: Vec<char> = cell_para.text.chars().collect();
    let mut starts: Vec<usize> = cell_para
        .line_segs
        .iter()
        .map(|line| line.text_start as usize)
        .collect();
    starts.push(text.len());
    (
        starts
            .windows(2)
            .map(|pair| text[pair[0]..pair[1]].iter().collect())
            .collect(),
        cell_para.line_segs[0].segment_width,
    )
}

fn row_height(doc: &HwpDocument, para: usize, control: usize) -> f64 {
    let bbox: serde_json::Value =
        serde_json::from_str(&doc.get_table_bbox(0, para as u32, control as u32).unwrap()).unwrap();
    bbox["height"].as_f64().unwrap() * 75.0
}

#[test]
fn columns_follow_the_cell_height_and_keep_words() {
    let hangul = "가나다 라마바사 아자차카타 파하 가나다라마바사아자차카 나다";
    let mixed = "ab cdefg hijkl 한글abc 가나 mnopqrstuvwxyz 다";
    let marks = "가나다, 라마바사아. (자차카) 타파하가나다라「마바」사";
    for (text, direction, char_units, expected) in [
        (
            hangul,
            1,
            false,
            vec![
                "가나다 라마바사 ",
                "아자차카타 파하 ",
                "가나다라마바사아",
                "자차카 나다",
            ],
        ),
        (
            mixed,
            1,
            false,
            vec!["ab cdefg hijkl ", "한글abc 가나 ", "mnopqrstuvwxyz ", "다"],
        ),
        (
            mixed,
            2,
            false,
            vec![
                "ab cdefg ",
                "hijkl ",
                "한글abc 가나 ",
                "mnopqrst",
                "uvwxyz 다",
            ],
        ),
        (
            mixed,
            2,
            true,
            vec![
                "ab cdefg ",
                "hijkl 한글a",
                "bc 가나 mno",
                "pqrstuvw",
                "xyz 다",
            ],
        ),
        (
            marks,
            1,
            true,
            vec![
                "가나다, 라마바사",
                "아. (자차카) 타파",
                "하가나다라「마바」",
                "사",
            ],
        ),
        (
            marks,
            2,
            false,
            vec![
                "가나다, ",
                "라마바사아. ",
                "(자차카) ",
                "타파하가나다라「마",
                "바」사",
            ],
        ),
    ] {
        let (doc, para, control) = vertical_cell(text, direction, char_units, 9000);
        let (got, length) = columns(&doc, para, control);
        assert_eq!(got, expected, "방향 {direction} 글자 단위 {char_units}");
        assert_eq!(length, 8716, "열 길이");
        assert!((row_height(&doc, para, control) - 9000.0).abs() < 40.0);
    }
}

#[test]
fn columns_refold_when_the_cell_height_changes_and_survive_reopening() {
    let text = "가나다라마바사아자차카타파하";
    let (mut doc, para, control) = vertical_cell(text, 1, true, 9000);
    assert_eq!(
        columns(&doc, para, control).0,
        ["가나다라마바사아", "자차카타파하"]
    );
    doc.set_cell_properties_native(0, para, control, 0, r#"{"height":5000}"#)
        .unwrap();
    assert_eq!(
        columns(&doc, para, control).0,
        ["가나다라", "마바사아", "자차카타", "파하"]
    );
    doc.resize_table_cells(
        0,
        para as u32,
        control as u32,
        r#"[{"cellIdx":0,"heightDelta":4000}]"#,
    )
    .unwrap();
    assert_eq!(
        columns(&doc, para, control).0,
        ["가나다라마바사아", "자차카타파하"]
    );
    for (how, bytes) in [
        ("HWP", doc.export_hwp_native().unwrap()),
        ("HWPX", doc.export_hwpx_native().unwrap()),
    ] {
        let reopened = HwpDocument::from_bytes(&bytes).unwrap();
        assert_eq!(
            columns(&reopened, para, control).0,
            ["가나다라마바사아", "자차카타파하"],
            "{how}"
        );
    }
}

/// 눕힌 영문은 가로로 쓸 때의 글자 폭만큼 나아간다.
#[test]
fn sideways_letters_advance_by_their_glyph_width() {
    for (letter, direction, expected) in [("i", 1, 30), ("m", 1, 9), ("A", 1, 12), ("i", 2, 8)] {
        let (doc, para, control) = vertical_cell(&letter.repeat(40), direction, true, 9000);
        let (got, _) = columns(&doc, para, control);
        assert_eq!(
            got[0].chars().count(),
            expected,
            "{letter} 방향 {direction}"
        );
    }
}

/// 한컴 12.30에서 줄 정보 없이 열어 다시 조판한 두 세로쓰기 방향의 열 시작 위치다.
#[test]
fn vertical_punctuation_keeps_hancom_breaks() {
    for direction in [1, 2] {
        for (pattern, count) in [
            (",", 6),
            (".", 6),
            ("。", 6),
            ("，", 6),
            ("(", 25),
            (")", 25),
            ("「", 15),
            ("」", 15),
            (":", 25),
            ("-", 15),
            (",(", 11),
            (",가", 7),
            ("가(", 11),
            ("!", if direction == 1 { 25 } else { 6 }),
        ] {
            let text = pattern.repeat(40);
            let (doc, para, control) = vertical_cell(&text, direction, true, 9000);
            let (got, _) = columns(&doc, para, control);
            assert_eq!(got[0].chars().count(), count, "{pattern} 방향 {direction}");
            assert_eq!(got.concat(), text);
        }
    }
}

/// 낮은 칸은 열 길이를 1440으로 나누고, 열 길이가 행을 늘리지 않는다.
#[test]
fn vertical_columns_never_grow_their_row() {
    let (doc, para, control) = vertical_cell("가나다라", 1, true, 1282);
    let (got, length) = columns(&doc, para, control);
    assert_eq!((got.len(), length), (4, 1440));
    assert!(
        (row_height(&doc, para, control) - 1282.0).abs() < 40.0,
        "{}",
        row_height(&doc, para, control)
    );
}

#[test]
fn text_layout_identifies_vertical_reading_direction_without_affecting_body_runs() {
    let (doc, _, _) = vertical_cell("漢字", 1, true, 9000);
    let layout: serde_json::Value =
        serde_json::from_str(&doc.get_page_text_layout_native(0).unwrap()).unwrap();
    let runs = layout["runs"].as_array().unwrap();
    let cell = runs.iter().find(|run| run["text"] == "漢").unwrap();
    assert_eq!(cell["vertical"], true);
    assert!(cell.get("textMatrix").is_none());
    assert!(runs
        .iter()
        .filter(|r| r.get("cellPath").is_none())
        .all(|r| r.get("vertical").is_none()));
}

/// 칸이 모두 세로쓰기인 낮은 행은 첫 줄의 글자가 들어갈 만큼 늘고 글이 보인다. 기대값은 한컴 12.30(Mac)
/// PDF에서 읽은 행 높이다(2027-01-02, 선 자리 1284·2280·780, 눈금 12). 둘째 문단의 큰 글자는 행을
/// 늘리지 않고, 빈 칸도 빈 글자만큼 는다.
#[test]
fn a_row_of_vertical_cells_is_as_tall_as_its_first_letters_like_hancom() {
    for (first, second, direction, expected) in [
        (Some(1000), None, 1, 1282.0),
        (Some(1000), None, 2, 1282.0),
        (Some(2000), None, 1, 2282.0),
        (Some(500), None, 1, 782.0),
        (Some(1000), Some(2000), 1, 1282.0),
        (Some(2000), Some(1000), 1, 2282.0),
        (None, None, 1, 1282.0),
    ] {
        let mut doc = HwpDocument::create_empty();
        doc.create_blank_document_native().unwrap();
        let made: serde_json::Value =
            serde_json::from_str(&doc.create_table_native(0, 0, 0, 1, 2).unwrap()).unwrap();
        let para = made["paraIdx"].as_u64().unwrap() as usize;
        let control = made["controlIdx"].as_u64().unwrap() as usize;
        for cell in 0..2 {
            let props = format!(r#"{{"textDirection":{direction},"height":282}}"#);
            doc.set_cell_properties_native(0, para, control, cell, &props)
                .unwrap();
            if second.is_some() {
                doc.split_paragraph_in_cell_native(0, para, control, cell, 0, 0, None)
                    .unwrap();
            }
            for (at, size) in [first, second].into_iter().enumerate() {
                let Some(size) = size else { continue };
                doc.insert_text_in_cell_native(0, para, control, cell, at, 0, "가나")
                    .unwrap();
                let font = format!(r#"{{"fontSize":{size}}}"#);
                doc.apply_char_format_in_cell_native(0, para, control, cell, at, 0, 2, &font)
                    .unwrap();
            }
        }
        let label = format!("{first:?} {second:?} 방향 {direction}");
        let saved = HwpDocument::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
        for (form, doc) in [("친 문서", &doc), ("저장본", &saved)] {
            let height = row_height(doc, para, control);
            assert!((height - expected).abs() < 40.0, "{label} {form}: {height}");
            let layout = doc.get_page_text_layout_native(0).unwrap();
            let layout: serde_json::Value = serde_json::from_str(&layout).unwrap();
            let runs = layout["runs"].as_array().unwrap();
            let drawn = runs.iter().filter(|run| run["text"] == "가").count();
            assert!(
                drawn >= if first.is_some() { 2 } else { 0 },
                "{label} {form}"
            );
        }
    }
}
