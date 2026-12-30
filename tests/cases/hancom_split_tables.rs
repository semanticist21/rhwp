//! 쪽에 걸친 표를 한컴 2024와 같은 자리에서 자른다.
//!
//! `split_tables_hancom2024.tsv`는 한컴 2024에서 열어 잰 126경우다. 쪽나눔이 `나눔`(CELL)인 표의 행은 쪽 끝(본문 아래 −
//! 바깥 아래 여백 − 101)까지 채우고 나머지를 다음 쪽에 제 높이로 놓는다. 글 없는 나머지가 1282 이하이면 버린다. `셀 단위로
//! 나눔`(TABLE)은 행을 자르지 않고, `나누지 않음`과 글자처럼 취급한 표는 통째로 옮긴다. 저장 높이는 첫 조각의 높이다.

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::document::Document;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use std::collections::BTreeMap;
use std::io::{Cursor, Read, Write};

const CASES: &str = include_str!("../fixtures/split_tables_hancom2024.tsv");
const BASE: &[u8] = include_bytes!("../fixtures/split_table_hancom2024.hwpx");

struct Case<'a> {
    name: &'a str,
    page_break: &'a str,
    inline: &'a str,
    wrap: &'a str,
    height: u32,
    outer: u32,
    inner: u32,
    align: &'a str,
    font: u32,
    /// 행 높이와 첫 칸의 문단 수.
    rows: Vec<(u32, u32)>,
    pages: u32,
    /// 쪽마다 놓인 조각의 높이. 한컴이 찍은 PDF에서 재어 0.1%쯤 작다.
    pieces: BTreeMap<u32, f64>,
    saved: u32,
    /// 표 뒤 글의 (쪽, 본문 위에서 잰 자리).
    after: (u32, f64),
}

impl<'a> Case<'a> {
    fn parse(line: &'a str) -> Self {
        let field: Vec<&str> = line.split('\t').collect();
        let number = |text: &str| text.parse::<u32>().expect("수");
        let place = |text: &str| {
            let (page, at) = text.split_once(':').expect("쪽:값");
            (number(page) - 1, f64::from(number(at)))
        };
        Self {
            name: field[0],
            page_break: field[1],
            inline: field[2],
            wrap: field[3],
            height: number(field[4]),
            outer: number(field[5]),
            inner: number(field[6]),
            align: field[7],
            font: number(field[8]),
            rows: (field[9].split(' '))
                .map(|row| row.split_once('x').expect("높이x문단"))
                .map(|(height, paragraphs)| (number(height), number(paragraphs)))
                .collect(),
            pages: number(field[10]),
            pieces: field[11].split(' ').map(place).collect(),
            saved: number(field[12]),
            after: place(field[13]),
        }
    }

    fn cell(&self, row: usize, col: usize) -> String {
        let (height, lines) = self.rows[row];
        let texts: Vec<String> = match (col, lines) {
            (0, 2..) => (1..=lines).map(|line| format!("L{line:02}")).collect(),
            _ => vec![format!("{}{}", ["A", "B"][col], row + 1)],
        };
        let paragraphs: String = (texts.iter())
            .map(|text| format!(r#"<hp:p id="0" paraPrIDRef="0" styleIDRef="0" pageBreak="0" columnBreak="0" merged="0"><hp:run charPrIDRef="0"><hp:t>{text}</hp:t></hp:run></hp:p>"#))
            .collect();
        let (align, inner) = (self.align, self.inner);
        format!(
            r#"<hp:tc name="" header="0" hasMargin="0" protect="0" editable="0" dirty="0" borderFillIDRef="3"><hp:subList id="" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="{align}" linkListIDRef="0" linkListNextIDRef="0" textWidth="0" textHeight="0" hasTextRef="0" hasNumRef="0">{paragraphs}</hp:subList><hp:cellAddr colAddr="{col}" rowAddr="{row}"/><hp:cellSpan colSpan="1" rowSpan="1"/><hp:cellSz width="16020" height="{height}"/><hp:cellMargin left="510" right="510" top="{inner}" bottom="{inner}"/></hp:tc>"#
        )
    }

    /// 한컴에 연 문서와 같은 HWPX.
    fn document(&self) -> Vec<u8> {
        let rows: String = (0..self.rows.len())
            .map(|row| format!("<hp:tr>{}{}</hp:tr>", self.cell(row, 0), self.cell(row, 1)))
            .collect();
        let (outer, inner) = (self.outer, self.inner);
        let table = format!(
            r#"textWrap="{}" textFlow="BOTH_SIDES" lock="0" dropcapstyle="None" pageBreak="{}" repeatHeader="1" rowCnt="{}" colCnt="2" cellSpacing="0" borderFillIDRef="3" noAdjust="0"><hp:sz width="32040" widthRelTo="ABSOLUTE" height="{}" heightRelTo="ABSOLUTE" protect="0"/><hp:pos treatAsChar="{}" affectLSpacing="0" flowWithText="1" allowOverlap="0" holdAnchorAndSO="0" vertRelTo="PARA" horzRelTo="COLUMN" vertAlign="TOP" horzAlign="LEFT" vertOffset="0" horzOffset="0"/><hp:outMargin left="{outer}" right="{outer}" top="{outer}" bottom="{outer}"/><hp:inMargin left="510" right="510" top="{inner}" bottom="{inner}"/>{rows}</hp:tbl>"#,
            self.wrap,
            self.page_break,
            self.rows.len(),
            self.height,
            self.inline,
        );
        let mut source = zip::ZipArchive::new(Cursor::new(BASE)).expect("바탕 문서");
        let mut target = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for index in 0..source.len() {
            let mut entry = source.by_index(index).expect("파일");
            let name = entry.name().expect("이름").into_owned();
            let mut bytes = Vec::new();
            entry.read_to_end(&mut bytes).expect("읽기");
            if name == "Contents/section0.xml" {
                let mut xml = String::from_utf8(bytes).expect("UTF-8");
                let start = xml.find("textWrap=").expect("표");
                let end = xml.find("</hp:tbl>").expect("표 끝") + "</hp:tbl>".len();
                xml.replace_range(start..end, &table);
                bytes = xml.into_bytes();
            } else if name == "Contents/header.xml" {
                let xml = String::from_utf8(bytes).expect("UTF-8");
                let size = format!(r#"<hh:charPr id="0" height="{}""#, self.font * 100);
                bytes = xml
                    .replace(r#"<hh:charPr id="0" height="1000""#, &size)
                    .into_bytes();
            }
            target
                .start_file::<_, ()>(name, zip::write::FileOptions::default())
                .expect("쓰기");
            target.write_all(&bytes).expect("쓰기");
        }
        target.finish().expect("마침").into_inner()
    }

    /// 한컴 값과 다른 점.
    fn differences(&self, doc: &DocumentCore) -> Vec<String> {
        let mut seen = Seen::default();
        for page in 0..doc.page_count() {
            let tree = doc.build_page_render_tree(page).expect("쪽");
            seen.read(&tree.root, page);
        }
        let mut out = Vec::new();
        if doc.page_count() != self.pages {
            out.push(format!("{}쪽, 한컴 {}쪽", doc.page_count(), self.pages));
        }
        let pieces: BTreeMap<u32, f64> = (seen.boxes.iter())
            .map(|(&page, &(top, bottom))| (page, (bottom - top) * 75.0))
            .collect();
        let near = pieces.len() == self.pieces.len()
            && (pieces.iter().zip(&self.pieces)).all(|((page, height), (at, printed))| {
                page == at && (height - printed / 0.9989).abs() <= 20.0
            });
        if !near {
            out.push(format!("조각 {pieces:?}, 한컴 {:?}", self.pieces));
        }
        // 한컴 PDF는 쪽 위에 놓인 글을 18로 적는다.
        let after = (seen.after.0, (seen.after.1 - seen.top) * 75.0 + 18.0);
        // 한컴은 쪽에 걸친 어울림 표 옆에도 뒤 글을 둔다. 조판은 아직 표 아래에 둔다.
        if self.wrap != "SQUARE"
            && (after.0 != self.after.0 || (after.1 - self.after.1).abs() > 120.0)
        {
            out.push(format!("뒤 글 {after:?}, 한컴 {:?}", self.after));
        }
        out
    }
}

/// 그림 트리에서 읽은 표 조각과 앞뒤 글의 자리(px).
#[derive(Default)]
struct Seen {
    boxes: BTreeMap<u32, (f64, f64)>,
    top: f64,
    after: (u32, f64),
}

impl Seen {
    fn read(&mut self, node: &RenderNode, page: u32) {
        let (top, bottom) = (node.bbox.y, node.bbox.y + node.bbox.height);
        match &node.node_type {
            RenderNodeType::TableCell(_) => {
                let piece = self.boxes.entry(page).or_insert((top, bottom));
                *piece = (piece.0.min(top), piece.1.max(bottom));
            }
            RenderNodeType::TextRun(run) if run.text == "TOP" => self.top = top,
            RenderNodeType::TextRun(run) if run.text == "AFTER" => self.after = (page, top),
            _ => {}
        }
        for child in &node.children {
            self.read(child, page);
        }
    }
}

/// 파일에 적힌 표 높이.
fn written_height(bytes: &[u8]) -> u32 {
    table_height(&rhwp::parser::parse_document(bytes).expect("저장본"))
}

fn table_height(document: &Document) -> u32 {
    (document.sections[0].paragraphs.iter())
        .flat_map(|para| &para.controls)
        .find_map(|control| match control {
            Control::Table(table) => Some(table.common.height),
            _ => None,
        })
        .expect("표")
}

#[test]
fn tables_split_over_pages_where_hancom_splits_them() {
    let (mut failures, mut count) = (Vec::new(), 0);
    for case in CASES.lines().map(Case::parse) {
        count += 1;
        let source = case.document();
        let mut doc = DocumentCore::from_bytes(&source).expect("열기");
        let mut check = |state: &str, doc: &DocumentCore, saved: Option<u32>| {
            let mut found = case.differences(doc);
            // 행 높이가 그대로인 표는 적힌 높이를 두고, 높이가 달라진 표는 첫 조각의 높이를 적는다.
            let expected = if case.name.ends_with("-enter") {
                case.saved
            } else {
                case.height
            };
            if let Some(saved) = saved.filter(|&saved| saved != expected) {
                found.push(format!("저장 높이 {saved}, 한컴 {expected}"));
            }
            if !found.is_empty() {
                failures.push(format!("{} {state}: {}", case.name, found.join("; ")));
            }
        };
        if case.name.ends_with("-enter") {
            doc.split_paragraph_in_cell_native(0, 1, 0, 0, 0, 2, None)
                .expect("Enter");
        } else {
            check("열기", &doc, None);
            assert_eq!(
                written_height(&doc.export_hwpx_native().expect("HWPX")),
                case.height,
                "{}: 고치지 않은 표는 적힌 높이를 둔다",
                case.name
            );
            doc.insert_text_in_cell_native(0, 1, 0, 1, 0, 0, "가")
                .expect("글 넣기");
        }
        check("편집", &doc, None);
        for (state, bytes) in [
            ("HWP", doc.export_hwp_native().expect("HWP")),
            ("HWPX", doc.export_hwpx_native().expect("HWPX")),
        ] {
            let opened = DocumentCore::from_bytes(&bytes).expect("다시 열기");
            assert_eq!(
                table_height(opened.document()),
                table_height(doc.document()),
                "{} {state}: 첫 조각의 높이로 적은 표도 열면 전체 높이로 돌아온다",
                case.name
            );
            check(state, &opened, Some(written_height(&bytes)));
        }
    }
    assert_eq!(count, 126);
    assert!(
        failures.is_empty(),
        "{}개\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// 1482짜리 줄 70개 표를 한컴에서 고쳐 저장한 높이(2026-12-30 측정). 자리 차지와 어울림이 같다.
#[test]
fn row_edits_keep_the_height_of_the_first_page_piece() {
    type Edit = fn(&mut DocumentCore);
    const ENTERS: usize = 5;
    let edits: [(&str, Edit, u32); 7] = [
        (
            "2행 아래 넣기",
            |doc| drop(doc.insert_table_row_native(0, 1, 0, 1, true).unwrap()),
            63726,
        ),
        (
            "60행 아래 넣기",
            |doc| drop(doc.insert_table_row_native(0, 1, 0, 59, true).unwrap()),
            63726,
        ),
        (
            "2행 지우기",
            |doc| drop(doc.delete_table_row_native(0, 1, 0, 1).unwrap()),
            63726,
        ),
        (
            "60행 지우기",
            |doc| drop(doc.delete_table_row_native(0, 1, 0, 59).unwrap()),
            63726,
        ),
        (
            "30행 지우기",
            |doc| (0..30).for_each(|_| drop(doc.delete_table_row_native(0, 1, 0, 1).unwrap())),
            59280,
        ),
        ("3행 Enter", |doc| enter(doc, 2 * 2, ENTERS), 62634),
        ("61행 Enter", |doc| enter(doc, 60 * 2, ENTERS), 63726),
    ];
    fn enter(doc: &mut DocumentCore, cell: usize, times: usize) {
        for _ in 0..times {
            doc.split_paragraph_in_cell_native(0, 1, 0, cell, 0, 0, None)
                .unwrap();
        }
    }
    let pieces = |doc: &DocumentCore| {
        let mut seen = Seen::default();
        for page in 0..doc.page_count() {
            seen.read(&doc.build_page_render_tree(page).unwrap().root, page);
        }
        (seen.boxes, seen.after)
    };
    for wrap in ["TOP_AND_BOTTOM", "SQUARE"] {
        let source = Case {
            wrap,
            height: 63726,
            rows: vec![(1482, 1); 70],
            ..Case::parse(CASES.lines().next().unwrap())
        }
        .document();
        for (name, edit, height) in edits {
            let mut doc = DocumentCore::from_bytes(&source).unwrap();
            edit(&mut doc);
            for (format, bytes) in [
                ("HWP", doc.export_hwp_native().unwrap()),
                ("HWPX", doc.export_hwpx_native().unwrap()),
            ] {
                assert_eq!(written_height(&bytes), height, "{wrap} {name} {format}");
                let opened = DocumentCore::from_bytes(&bytes).unwrap();
                assert_eq!(pieces(&opened), pieces(&doc), "{wrap} {name} {format}");
            }
        }
    }
}
