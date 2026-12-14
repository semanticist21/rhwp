//! 관계형 회귀: `서로 겹침 허용`을 끈 본문 개체는 앞 개체 바로 아래로 비키고, 글은 비킨 자리를 따라 흐른다.
//! `hancom.txt`는 한/글 12.30이 같은 문서를 인쇄한 PDF에서 잰 쪽마다의 개체 왼쪽 위와 줄 시작 자리(pt)다.
//! 같은 쪽을 도형으로 만든 문서와 그림으로 만든 문서를 모두 본다.
//! 주석 갱신: 2026-12-15 KST(+09:00).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use serde_json::Value;

const HANCOM: &str = include_str!("../fixtures/float_no_overlap/hancom.txt");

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

fn check(bytes: &[u8], how: &str) {
    let doc = DocumentCore::from_bytes(bytes).expect("열기");
    let pages: Vec<_> = HANCOM.lines().collect();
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
        "도형",
    );
}

#[test]
fn pictures_that_refuse_overlap_settle_where_hancom_puts_them() {
    check(
        include_bytes!("../fixtures/float_no_overlap/pictures.hwpx"),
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
