//! 표 높이 규칙(`table_height`)을 저장소의 모든 HWPX 견본에 돌린다. 글자처럼 취급한 표의 저장 높이(sz)와 2HU 넘게 다른
//! 표는 원장에 적은 것뿐이어야 한다. 원장의 표는 줄 정보가 비었거나(80168) 손으로 만들거나 고친 견본, 단위를 바꾸며
//! 몇 HU가 어긋난 문서, 합친 칸만 걸친 행을 100 이상으로 적던 한컴 2022까지의 저장본이다. 띄운 표는 쪽에 걸치면 첫 쪽
//! 조각의 높이를 적으므로 견주지 않는다.
//!
//! 원장 다시 만들기: `RHWP_TABLE_HEIGHT_DUMP=tests/fixtures/table_height_rule_samples.tsv`를 주고 이 테스트를 돌린다.
//! 주석 갱신: 2026-12-30 KST(+09:00).
#![cfg(not(target_arch = "wasm32"))]

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use rhwp::document_core::table_height::table_height;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::shape::ShapeObject;
use rhwp::model::table::Table;

const BASELINE: &str = include_str!("../fixtures/table_height_rule_samples.tsv");

fn tables<'a>(paragraphs: &'a [Paragraph], out: &mut Vec<&'a Table>) {
    for control in paragraphs.iter().flat_map(|para| &para.controls) {
        match control {
            Control::Table(table) => {
                out.push(table);
                for cell in &table.cells {
                    tables(&cell.paragraphs, out);
                }
                if let Some(caption) = &table.caption {
                    tables(&caption.paragraphs, out);
                }
            }
            Control::Shape(shape) => in_shape(shape, out),
            Control::Header(header) => tables(&header.paragraphs, out),
            Control::Footer(footer) => tables(&footer.paragraphs, out),
            Control::Footnote(note) => tables(&note.paragraphs, out),
            Control::Endnote(note) => tables(&note.paragraphs, out),
            _ => {}
        }
    }
}

fn in_shape<'a>(shape: &'a ShapeObject, out: &mut Vec<&'a Table>) {
    if let ShapeObject::Group(group) = shape {
        for child in &group.children {
            in_shape(child, out);
        }
    }
    let text_box = shape
        .drawing()
        .and_then(|drawing| drawing.text_box.as_ref());
    if let Some(text_box) = text_box {
        tables(&text_box.paragraphs, out);
    }
}

fn samples(folder: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).expect("견본 폴더") {
        let path = entry.expect("견본").path();
        if path.is_dir() {
            samples(&path, out);
        } else if path.extension().is_some_and(|kind| kind == "hwpx") {
            out.push(path);
        }
    }
}

/// 규칙과 다른 표: 경로, 문서 안 순서, 저장 높이, 규칙 높이. 둘째 값은 견준 표의 수다.
fn differences(root: &Path, path: &Path) -> (String, usize) {
    let bytes = std::fs::read(path).expect("견본 읽기");
    // 열리지 않는 견본은 여는 테스트가 따로 본다.
    let Ok(document) = rhwp::parser::parse_document(&bytes) else {
        return Default::default();
    };
    let mut all = Vec::new();
    for section in &document.sections {
        tables(&section.paragraphs, &mut all);
    }
    let lined = |table: &Table| {
        let mut paragraphs = table.cells.iter().flat_map(|cell| &cell.paragraphs);
        paragraphs.all(|para| !para.line_segs.is_empty())
    };
    let name = path.strip_prefix(root).expect("견본 경로");
    let name = name.to_string_lossy().replace('\\', "/");
    let mut out = String::new();
    let mut compared = 0;
    for (index, table) in all.into_iter().enumerate() {
        if !table.common.treat_as_char || !lined(table) {
            continue;
        }
        compared += 1;
        let (stored, rule) = (i64::from(table.common.height), table_height(table));
        if (stored - rule).abs() > 2 {
            out += &format!("{name}\t{index}\t{stored}\t{rule}\n");
        }
    }
    (out, compared)
}

#[test]
fn inline_tables_in_the_samples_hold_the_height_of_their_rows() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples");
    let mut paths = Vec::new();
    samples(&root, &mut paths);
    paths.sort();
    let next = AtomicUsize::new(0);
    let found = Mutex::new(vec![String::new(); paths.len()]);
    let compared = AtomicUsize::new(0);
    std::thread::scope(|scope| {
        for _ in 0..std::thread::available_parallelism().map_or(4, usize::from) {
            scope.spawn(|| loop {
                let index = next.fetch_add(1, Ordering::Relaxed);
                let Some(path) = paths.get(index) else {
                    return;
                };
                let (lines, count) = differences(&root, path);
                compared.fetch_add(count, Ordering::Relaxed);
                found.lock().expect("결과")[index] = lines;
            });
        }
    });
    let found = found.into_inner().expect("결과").concat();
    if let Ok(path) = std::env::var("RHWP_TABLE_HEIGHT_DUMP") {
        std::fs::write(path, &found).expect("원장 쓰기");
    }
    let compared = compared.into_inner();
    assert!(compared > 5000, "견준 표가 너무 적다: {compared}");
    let news: Vec<&str> = (found.lines())
        .filter(|line| !BASELINE.lines().any(|known| known == *line))
        .collect();
    assert!(
        news.is_empty(),
        "표 {compared}개 가운데:\n{}",
        news.join("\n")
    );
    assert_eq!(found, BASELINE, "이제 규칙과 같은 표는 원장에서 뺀다");
}
