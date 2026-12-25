//! 관계형 회귀: `서로 겹침 허용`을 끈 본문 개체는 앞 개체 바로 아래로 비키고, 글은 비킨 자리를 따라 흐른다.
//! `hancom.txt`는 한/글 12.30이 같은 문서를 인쇄한 PDF에서 잰 쪽마다의 개체 왼쪽 위와 줄 시작 자리(pt)다.
//! 같은 쪽을 도형으로 만든 문서와 그림으로 만든 문서를 모두 본다.
//! 여러 쪽에 걸친 문단의 개체도 같은 방법으로 본다.
//! 주석 갱신: 2026-12-15 KST(+09:00).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use serde_json::Value;

const HANCOM: &str = include_str!("../fixtures/float_no_overlap/hancom.txt");
const SPLIT: &str = include_str!("../fixtures/float_split_paragraph/hancom.txt");

/// 짝수 쪽의 안쪽은 오른쪽이므로 왼쪽 도형과는 떨어져 있고 오른쪽 도형만 피한다.
#[test]
fn even_page_inside_object_avoids_the_right_hand_object() {
    for (first, collides) in [("Left", false), ("Right", true)] {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().unwrap();
        doc.insert_text_native(0, 0, 0, "첫 쪽").unwrap();
        doc.insert_page_break_native(0, 0, 3).unwrap();
        for align in [first, "Inside"] {
            let made = doc
                .create_shape_control_native(
                    0,
                    1,
                    0,
                    4200,
                    5000,
                    0,
                    0,
                    false,
                    "Square",
                    "rectangle",
                    false,
                    false,
                    &[],
                )
                .unwrap();
            let index = serde_json::from_str::<Value>(&made).unwrap()["controlIdx"]
                .as_u64()
                .unwrap();
            let props = serde_json::json!({
                "horzAlign":align, "horzRelTo":"Para", "vertRelTo":"Para", "vertAlign":"Top",
                "flowWithText":true, "allowOverlap":false, "restrictInPage":true
            });
            doc.set_shape_properties_native(0, 1, index as usize, &props.to_string())
                .unwrap();
        }
        let (objects, _) = drawn(&doc, 1);
        assert_eq!(objects.len(), 2);
        let [(x1, y1), (x2, y2)] = objects[..] else {
            unreachable!()
        };
        assert_eq!((x1 - x2).abs() < 1.0, collides, "{first}: {objects:?}");
        assert_eq!((y1 - y2).abs() > 1.0, collides, "{first}: {objects:?}");
    }
}

type Point = (f64, f64);

fn points(field: &str) -> Vec<Point> {
    field
        .split_whitespace()
        .map(|pair| {
            let (a, b) = pair.split_once(',').expect("자리");
            (a.parse().expect("수"), b.parse().expect("수"))
        })
        .collect()
}

/// 쪽에 그린 개체의 (왼쪽, 위)와 줄의 (아래, 왼쪽). 단위는 pt.
fn drawn(doc: &DocumentCore, page: u32) -> (Vec<Point>, Vec<Point>) {
    let parse = |json: String| serde_json::from_str::<Value>(&json).expect("JSON");
    let pt = |value: &Value, key: &str| value[key].as_f64().expect(key) * 0.75;
    let layout = parse(doc.get_page_control_layout_native(page).expect("개체 배치"));
    let mut objects: Vec<Point> = layout["controls"]
        .as_array()
        .expect("개체")
        .iter()
        .filter(|control| control["type"] == "image" || control["type"] == "shape")
        .map(|control| (pt(control, "x"), pt(control, "y")))
        .collect();
    objects.sort_by(|a, b| a.partial_cmp(b).expect("자리"));
    let text = parse(doc.get_page_text_layout_native(page).expect("글 배치"));
    let mut rows = Vec::<Point>::new();
    for run in text["runs"].as_array().expect("글") {
        if run["text"]
            .as_str()
            .is_none_or(|text| text.trim().is_empty())
        {
            continue;
        }
        let (bottom, left) = (pt(run, "y") + pt(run, "h"), pt(run, "x"));
        match rows.iter_mut().find(|row| (row.0 - bottom).abs() < 4.0) {
            Some(row) => row.1 = row.1.min(left),
            None => rows.push((bottom, left)),
        }
    }
    rows.sort_by(|a, b| a.partial_cmp(b).expect("자리"));
    (objects, rows)
}

fn check(bytes: &[u8], hancom: &str, how: &str) {
    let doc = DocumentCore::from_bytes(bytes).expect("열기");
    let pages: Vec<_> = hancom.lines().collect();
    assert_eq!(doc.page_count() as usize, pages.len(), "{how} 쪽 수");
    let same = |got: &[Point], want: &[Point], x: f64, y: f64| {
        got.len() == want.len()
            && got
                .iter()
                .zip(want)
                .all(|(got, want)| (got.0 - want.0).abs() <= x && (got.1 - want.1).abs() <= y)
    };
    let failures: Vec<_> = pages
        .iter()
        .enumerate()
        .filter_map(|(page, line)| {
            let mut fields = line.split('|').skip(1).map(points);
            let (objects, rows) = (fields.next().expect("개체"), fields.next().expect("줄"));
            let got = drawn(&doc, page as u32);
            // 한/글은 인쇄한 잉크의 아래끝이라 줄 상자보다 조금 위다.
            (!same(&got.0, &objects, 2.0, 2.0) || !same(&got.1, &rows, 3.0, 4.0)).then(|| {
                format!(
                    "{how} {}쪽\n  한컴 {objects:?} {rows:?}\n  결과 {:?} {:?}",
                    page + 1,
                    got.0,
                    got.1
                )
            })
        })
        .collect();
    assert!(
        failures.is_empty(),
        "{}\n{}",
        failures.len(),
        failures.join("\n")
    );
}

#[test]
fn shapes_that_refuse_overlap_settle_where_hancom_puts_them() {
    check(
        include_bytes!("../fixtures/float_no_overlap/shapes.hwpx"),
        HANCOM,
        "도형",
    );
}

#[test]
fn pictures_that_refuse_overlap_settle_where_hancom_puts_them() {
    check(
        include_bytes!("../fixtures/float_no_overlap/pictures.hwpx"),
        HANCOM,
        "그림",
    );
}

/// 한/글 12.30이 저장한 같은 배치에서 표와 도형 옆 첫 줄은 문단 위끝에서 5694(표 5128 + 위아래 여백 566)에 있다.
#[test]
fn a_shape_settles_below_the_table_anchored_before_it() {
    let doc = DocumentCore::from_bytes(include_bytes!(
        "../fixtures/float_no_overlap/table_then_shape.hwpx"
    ))
    .expect("열기");
    let layout: Value =
        serde_json::from_str(&doc.get_page_control_layout_native(0).expect("개체 배치"))
            .expect("JSON");
    let control = |kind: &str| {
        layout["controls"]
            .as_array()
            .expect("개체")
            .iter()
            .find(|control| control["type"] == kind)
            .unwrap_or_else(|| panic!("{kind}: {layout}"))
    };
    let (table, shape) = (control("table"), control("shape"));
    let number = |control: &Value, key: &str| control[key].as_f64().expect(key) * 75.0;
    let gap = number(shape, "y") - (number(table, "y") - 283.0 + number(table, "h") + 566.0);
    assert!(gap.abs() <= 25.0, "표와 도형 사이 {gap}: {table} {shape}");
}

/// 개체는 앵커 줄이 있는 쪽에 놓이고, 본문 아래 끝을 넘으면 다음 쪽 맨 위에서 같은 문단의 줄을 비키게 한다.
#[test]
fn objects_of_a_paragraph_that_crosses_pages_stay_with_their_anchor_line() {
    check(
        include_bytes!("../fixtures/float_split_paragraph/shapes.hwpx"),
        SPLIT,
        "저장 줄 없음",
    );
    check(
        include_bytes!("../fixtures/float_split_paragraph/saved-by-hancom.hwpx"),
        SPLIT,
        "한/글 저장본",
    );
}

/// 개체만 든 빈 문단의 줄은 개체 위끝에 남고 다음 문단이 개체 아래에서 시작한다(한/글 12.30 저장 줄 1600·7600).
#[test]
fn the_caret_of_an_empty_anchor_paragraph_stays_above_the_next_paragraph() {
    let doc = DocumentCore::from_bytes(include_bytes!("../fixtures/float_no_overlap/shapes.hwpx"))
        .expect("열기");
    let caret = |para: usize| {
        let rect = doc.get_cursor_rect_native(0, para, 0).expect("캐럿");
        let rect: Value = serde_json::from_str(&rect).expect("JSON");
        (
            rect["pageIndex"].as_u64().expect("쪽"),
            rect["y"].as_f64().expect("y"),
        )
    };
    for host in [203, 213, 510] {
        let (above, empty, below) = (caret(host - 1), caret(host), caret(host + 1));
        assert_eq!((above.0, empty.0), (empty.0, below.0), "{host}");
        assert!(
            empty.1 - above.1 < 25.0 && below.1 - empty.1 > 75.0,
            "{host}: {above:?} {empty:?} {below:?}"
        );
    }
}

/// 줄 이동(Home·End·위아래)이 쓰는 줄은 화면에 그린 줄이다. 글을 고친 뒤에도 같다.
#[test]
fn line_lookup_follows_the_drawn_rows_of_a_paragraph_that_crosses_pages() {
    let mut doc = rhwp::wasm_api::HwpDocument::from_bytes(include_bytes!(
        "../fixtures/float_split_paragraph/shapes.hwpx"
    ))
    .expect("열기");
    let parse = |json: String| serde_json::from_str::<Value>(&json).expect("JSON");
    for edited in [false, true] {
        for para in 0..doc.document().sections[0].paragraphs.len() {
            let count = doc.document().sections[0].paragraphs[para]
                .text
                .chars()
                .count();
            if count < 400 {
                continue;
            }
            if edited {
                doc.insert_text_native(0, para, count / 2, "새 글자")
                    .expect("입력");
            }
            let row = |offset: usize| {
                let rect = parse(doc.get_cursor_rect_native(0, para, offset).expect("캐럿"));
                (
                    rect["pageIndex"].as_u64().expect("쪽"),
                    rect["y"].as_f64().expect("y").round() as i64,
                )
            };
            for offset in (3..count).step_by(37) {
                let line = parse(
                    doc.get_line_info(0, para as u32, offset as u32)
                        .expect("줄"),
                );
                let start = line["charStart"].as_u64().expect("줄 시작") as usize;
                // 줄 첫 글자 앞은 앞줄 끝에도 캐럿이 설 수 있다.
                if offset > start {
                    assert_eq!(
                        row(offset),
                        row(start + 1),
                        "편집 {edited} 문단 {para} 자리 {offset}: {line}"
                    );
                }
            }
        }
    }
}

/// 겹침을 허용하지 않은 표와 그림 둘이 함께 다음 쪽으로 넘어가면 문서 순서대로 위아래로 쌓인다.
#[test]
fn pictures_deferred_after_a_table_stack_below_it() {
    use std::io::{Cursor, Read, Write};
    const TABLE: &str = concat!(
        r#"<hp:tbl id="1" zOrder="0" numberingType="TABLE" textWrap="TOP_AND_BOTTOM" textFlow="BOTH_SIDES" "#,
        r#"lock="0" dropcapstyle="None" pageBreak="NONE" repeatHeader="0" rowCnt="1" colCnt="1" "#,
        r#"cellSpacing="0" borderFillIDRef="1" noAdjust="0"><hp:sz width="42000" widthRelTo="ABSOLUTE" "#,
        r#"height="24000" heightRelTo="ABSOLUTE" protect="0"/><hp:pos treatAsChar="0" affectLSpacing="0" "#,
        r#"flowWithText="1" allowOverlap="0" holdAnchorAndSO="0" vertRelTo="PARA" horzRelTo="COLUMN" "#,
        r#"vertAlign="TOP" horzAlign="LEFT" vertOffset="0" horzOffset="0"/>"#,
        r#"<hp:outMargin left="0" right="0" top="0" bottom="0"/><hp:inMargin left="0" right="0" top="0" bottom="0"/>"#,
        r#"<hp:tr><hp:tc name="" header="0" hasMargin="0" protect="0" editable="0" dirty="0" borderFillIDRef="1">"#,
        r#"<hp:subList id="" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="TOP" linkListIDRef="0" "#,
        r#"linkListNextIDRef="0" textWidth="0" textHeight="0" hasTextRef="0" hasNumRef="0"><hp:p id="0" "#,
        r#"paraPrIDRef="0" styleIDRef="0" pageBreak="0" columnBreak="0" merged="0"><hp:run charPrIDRef="0"/>"#,
        r#"</hp:p></hp:subList><hp:cellAddr colAddr="0" rowAddr="0"/><hp:cellSpan colSpan="1" rowSpan="1"/>"#,
        r#"<hp:cellSz width="42000" height="24000"/><hp:cellMargin left="0" right="0" top="0" bottom="0"/>"#,
        r#"</hp:tc></hp:tr></hp:tbl>"#,
    );
    let source = std::fs::read("samples/issue10692/deferred-pictures-two.hwpx").expect("입력");
    let open = |wrap: &str| {
        let mut input = zip::ZipArchive::new(Cursor::new(&source)).unwrap();
        let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for index in 0..input.len() {
            let mut entry = input.by_index(index).unwrap();
            let name = entry.name().unwrap().to_string();
            let mut data = Vec::new();
            entry.read_to_end(&mut data).unwrap();
            if name == "Contents/section0.xml" {
                let xml = String::from_utf8(data).unwrap();
                let host = "<hp:t>Filler line 28</hp:t>";
                assert!(xml.contains(host));
                let mut xml = xml.replace(host, TABLE).replace(
                    r#"numberingType="PICTURE" textWrap="TOP_AND_BOTTOM""#,
                    &format!(r#"numberingType="PICTURE" textWrap="{wrap}""#),
                );
                // 저장 줄은 표를 넣기 전의 배치이므로 지워서 새로 짜게 한다.
                while let Some(start) = xml.find("<hp:linesegarray>") {
                    let end = start + xml[start..].find("</hp:linesegarray>").unwrap();
                    xml.replace_range(start..end + "</hp:linesegarray>".len(), "");
                }
                data = xml.into_bytes();
            }
            output
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            output.write_all(&data).unwrap();
        }
        DocumentCore::from_bytes(&output.finish().unwrap().into_inner()).expect("열기")
    };
    let mut failures = Vec::new();
    for wrap in ["TOP_AND_BOTTOM", "SQUARE"] {
        let doc = open(wrap);
        let layout: Value =
            serde_json::from_str(&doc.get_page_control_layout_native(1).expect("배치")).unwrap();
        let boxes = |kind: &str| -> Vec<(f64, f64)> {
            (layout["controls"].as_array().unwrap().iter())
                .filter(|control| control["type"] == kind)
                .map(|control| {
                    let [y, h] = ["y", "h"].map(|key| control[key].as_f64().unwrap());
                    (y, y + h)
                })
                .collect()
        };
        let (tables, mut pictures) = (boxes("table"), boxes("image"));
        pictures.sort_by(|a, b| a.partial_cmp(b).unwrap());
        let stacked = tables.len() == 1
            && pictures.len() == 2
            && (pictures[0].0 - tables[0].1).abs() < 1.0
            && (pictures[1].0 - pictures[0].1).abs() < 1.0;
        let (_, rows) = drawn(&doc, 1);
        let end = pictures.last().map_or(0.0, |picture| picture.1) * 0.75;
        // 그림 너비가 단 너비와 같으므로 글은 마지막 그림 아래에서 시작한다.
        if !stacked || rows.iter().any(|row| row.0 < end) {
            failures.push(format!(
                "{wrap}: 표 {tables:?} 그림 {pictures:?} 글 {rows:?}"
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}
