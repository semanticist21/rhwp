//! 관계형 회귀: 셀 내용 증가 전후 표 윗변·뒤 표·다음 쪽 내용과 저장 재열기의 일관성. 비교 문서 간 관계를 검사한다.
//! 주석 갱신: 2026-11-06T08:25:01+09:00 (Asia/Seoul).
//! 직전 파일 변경: 5172f2d55c73b2ed33d4d3657d81e769bc9004c2, 작성 2026-11-06T08:13:58+09:00, 커밋 2026-11-06T08:13:58+09:00.
//! 측정일: 2026-11-06 KST. 제품 source 86709ac16711820e61baa3b87e2c4ddaac23573e.
//! Print 프로필·96 DPI·PDFium·색상 경계 보정 전 2px raw. 독립 PDF와 전체 쪽수가 같다.
//! 대응 실문서·API 저장본의 전쪽 결과이며 입력 개입·합성 분기의 전수 시각 측정으로 주장하지 않는다.
//! footnote-01.hwp (8572-original-footnote-hwp): 전 6쪽, Native 최저 100.0%, fresh WASM 최저 99.99572%.
//! fix-typed.hwp (8572-fix-typed-hwp-2022): 전 7쪽, Native 최저 100.0%, fresh WASM 최저 99.99572%.
//! actual-api-cell-typed.hwpx (api-8572-cell-typed-hwpx): 전 7쪽, Native 최저 100.0%, fresh WASM 최저 100.0%.
//! 원본·PDF SHA, 명령·원본별 전쪽 TSV·정밀 raw·대표 PNG:
//! mydocs/pr/assets/semanticist21_20261105/validation-r6/README.md 및 measurements.md.
//! 원본 형식 계약:
//! 관계형: 칸 글이 늘어난 글자처럼 취급 표는 제자리에서 아래로 자라고, 뒤 표는 그만큼 내려가며, 저장·다시 열기 뒤에도 같다.
//! 주석 갱신: 2026-11-04 16:10 KST(+09:00).
//! 측정: 2026-11-04 한/글 12.30(Mac)에서 `samples/footnote-01.hwp` 제목 표 둘째 문단 앞에 "표안한글"을 넣었다.
//! 한/글은 제목 표 윗변을 그대로 두고 표를 한 줄만큼 아래로 키웠으며, 제목 표와 다음 개요 표 사이 빈 자리도
//! 그대로 두었다(같은 편집을 한 rhwp 저장본을 한/글로 열어도 같다). 한/글이 저장한 파일은 표 sz 6942→8362,
//! 표 줄(둘째 줄) lh·th 7508→8928, 첫 줄 lh 7508→8928(th 1600 유지), 뒤 문단 vpos 14028→15448이었다.
//! 수정 전 rhwp는 편집 직후 제목 표를 첫 줄 자리(2560HU 위)로 올리고 개요 표를 그대로 두었으며, 저장본을
//! 다시 열면 개요 표가 58.7px 올라와 제목 표와 겹쳤다.
//! 쪽 나눔: 원본은 한/글에서 6쪽이고 1쪽이 "- 3D 프린터로…" 문단(문단 10)과 각주 둘로 끝난다. 편집 뒤에는
//! 그 문단이 각주 위에 들어가지 않아 한/글이 2쪽 맨 위로 넘기고 7쪽이 된다(rhwp 저장본을 한/글로 열어도
//! "3/7쪽"으로 같다). 한/글 저장본은 그 문단 첫 줄 vpos를 300(문단 위 간격)으로 적는다. 수정 전 rhwp는 편집
//! 화면이 7쪽인데 저장본을 다시 열면 6쪽이었다(옮긴 vpos가 앞 쪽에 이어 있어 저장 사다리를 따르는 조판이
//! 그 문단을 1쪽에 남겼다). 쪽·픽셀 좌표는 고정하지 않는다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

const SAMPLE: &str = "samples/footnote-01.hwp";
const TYPED: &str = "표안한글";
const TOLERANCE: f64 = 0.5;

/// 쪽 1의 제목 표(문단 0)와 개요 표(문단 1)의 (윗변, 아랫변).
#[derive(Debug, Clone, Copy)]
struct Tables {
    title: (f64, f64),
    outline: (f64, f64),
}

fn collect(node: &RenderNode, out: &mut Vec<(usize, f64, f64)>) {
    if let RenderNodeType::Table(table) = &node.node_type {
        if table.cell_context.is_none() {
            if let Some(para) = table.para_index {
                out.push((para, node.bbox.y, node.bbox.y + node.bbox.height));
            }
        }
    }
    for child in &node.children {
        collect(child, out);
    }
}

fn tables(doc: &DocumentCore) -> Tables {
    let tree = doc.build_page_render_tree(0).expect("쪽 1 렌더 트리");
    let mut found = Vec::new();
    collect(&tree.root, &mut found);
    let find = |para: usize| {
        found
            .iter()
            .find(|(owner, _, _)| *owner == para)
            .map(|(_, top, bottom)| (*top, *bottom))
            .unwrap_or_else(|| panic!("쪽 1에 문단 {para}의 표가 없다: {found:?}"))
    };
    Tables {
        title: find(0),
        outline: find(1),
    }
}

fn title_control(doc: &DocumentCore) -> usize {
    doc.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .position(|control| matches!(control, Control::Table(_)))
        .expect("제목 표")
}

fn close(actual: f64, expected: f64, what: &str) {
    assert!(
        (actual - expected).abs() <= TOLERANCE,
        "{what}: {actual:.2} != {expected:.2}"
    );
}

fn assert_same(actual: Tables, expected: Tables, what: &str) {
    close(
        actual.title.0,
        expected.title.0,
        &format!("{what} 제목 표 윗변"),
    );
    close(
        actual.title.1,
        expected.title.1,
        &format!("{what} 제목 표 아랫변"),
    );
    close(
        actual.outline.0,
        expected.outline.0,
        &format!("{what} 개요 표 윗변"),
    );
}

fn open(bytes: &[u8]) -> DocumentCore {
    DocumentCore::from_bytes(bytes).expect("문서 열기")
}

#[test]
fn grown_title_table_keeps_its_top_and_pushes_the_next_table_across_save() {
    let mut doc = open(&std::fs::read(SAMPLE).expect("견본"));
    let before = tables(&doc);
    let gap = before.outline.0 - before.title.1;
    assert!(gap > 10.0, "견본의 두 표 사이에 빈 자리가 있다: {before:?}");

    let control = title_control(&doc);
    doc.insert_text_in_cell_native(0, 0, control, 0, 1, 0, TYPED)
        .expect("제목 표 칸에 입력");
    let typed = tables(&doc);

    // 한/글처럼 윗변은 그대로, 아래로만 자란다.
    close(typed.title.0, before.title.0, "입력 뒤 제목 표 윗변");
    assert!(
        typed.title.1 > before.title.1 + 10.0,
        "칸에 한 줄이 늘어 표가 자란다: {before:?} -> {typed:?}"
    );
    // 뒤 표는 자란 만큼 내려가 빈 자리를 지킨다.
    close(typed.outline.0 - typed.title.1, gap, "입력 뒤 두 표 사이");

    // 저장한 파일을 다시 열어도 같은 자리다.
    let hwp = open(&doc.export_hwp_native().expect("HWP 저장"));
    assert_same(tables(&hwp), typed, "HWP 다시 열기");
    let hwpx = open(&doc.export_hwpx_native().expect("HWPX 저장"));
    assert_same(tables(&hwpx), typed, "HWPX 다시 열기");

    // 넣은 글을 지우면 처음 자리로 돌아온다.
    doc.delete_text_in_cell_native(0, 0, control, 0, 1, 0, TYPED.chars().count())
        .expect("넣은 글 지우기");
    assert_same(tables(&doc), before, "지운 뒤");
    let restored = open(&doc.export_hwp_native().expect("지운 뒤 저장"));
    assert_same(tables(&restored), before, "지운 뒤 다시 열기");
}

#[test]
fn saved_host_row_holds_the_table_it_draws() {
    let mut doc = open(&std::fs::read(SAMPLE).expect("견본"));
    let control = title_control(&doc);
    let rows = |doc: &DocumentCore| doc.document().sections[0].paragraphs[0].line_segs.clone();
    let next_gap = |doc: &DocumentCore| {
        let paragraphs = &doc.document().sections[0].paragraphs;
        let row = paragraphs[0].line_segs.last().expect("표 줄");
        let next = paragraphs[1].line_segs.first().expect("뒤 문단 첫 줄");
        next.vertical_pos - (row.vertical_pos + row.text_height + row.line_spacing)
    };
    let before = rows(&doc);
    let gap = next_gap(&doc);
    doc.insert_text_in_cell_native(0, 0, control, 0, 1, 0, TYPED)
        .expect("제목 표 칸에 입력");

    let saved = open(&doc.export_hwp_native().expect("HWP 저장"));
    let Some(Control::Table(table)) = saved.document().sections[0].paragraphs[0]
        .controls
        .get(control)
    else {
        panic!("저장본의 제목 표");
    };
    let margins = f64::from(table.outer_margin_top) + f64::from(table.outer_margin_bottom);
    let after = rows(&saved);
    let row = after.last().expect("표 줄");
    // 표가 놓인 저장 줄은 다시 연 문서가 그린 표와 바깥 여백을 담는다.
    let drawn = tables(&saved).title;
    let dpi = 96.0;
    close(
        f64::from(row.text_height) * dpi / 7200.0,
        drawn.1 - drawn.0 + margins * dpi / 7200.0,
        "표 줄 높이와 그린 표 외곽",
    );
    // 표 앞 줄은 다시 짜지 않는다.
    assert_eq!(after.len(), before.len(), "저장 줄 수");
    assert_eq!(after[0].vertical_pos, before[0].vertical_pos, "첫 줄 위치");
    assert_eq!(after[0].text_height, before[0].text_height, "첫 줄 높이");
    assert_eq!(
        row.vertical_pos,
        before.last().unwrap().vertical_pos,
        "표 줄 위치"
    );
    // 표 줄 끝에서 뒤 문단까지의 저장 간격도 그대로다.
    assert_eq!(next_gap(&saved), gap, "표 줄 끝과 뒤 문단 사이");
}

/// 쪽마다 그 쪽에서 시작하거나 이어지는 본문 문단 번호.
fn page_paragraphs(doc: &DocumentCore) -> Vec<Vec<usize>> {
    let pages = doc.dump_page_items_json(None);
    pages
        .as_array()
        .expect("쪽 목록")
        .iter()
        .map(|page| {
            let mut paras: Vec<usize> = page["columns"]
                .as_array()
                .into_iter()
                .flatten()
                .flat_map(|column| column["items"].as_array().into_iter().flatten())
                .filter_map(|item| item["paraIndex"].as_u64())
                .map(|index| index as usize)
                .collect();
            paras.dedup();
            paras
        })
        .collect()
}

fn page_of(pages: &[Vec<usize>], para: usize) -> usize {
    pages
        .iter()
        .position(|paras| paras.contains(&para))
        .unwrap_or_else(|| panic!("문단 {para}이 어느 쪽에도 없다: {pages:?}"))
}

/// 편집이 옮긴 흐름은 첫 명시적 쪽 나눔 앞까지다.
fn first_page_break(doc: &DocumentCore) -> usize {
    doc.document().sections[0]
        .paragraphs
        .iter()
        .position(|para| para.column_type == rhwp::model::paragraph::ColumnBreakType::Page)
        .expect("명시적 쪽 나눔")
}

fn assert_same_pages(actual: &DocumentCore, expected: &[Vec<usize>], limit: usize, what: &str) {
    let pages = page_paragraphs(actual);
    assert_eq!(pages.len(), expected.len(), "{what} 쪽 수: {pages:?}");
    for para in 0..limit {
        assert_eq!(
            page_of(&pages, para),
            page_of(expected, para),
            "{what} 문단 {para}의 쪽"
        );
    }
}

#[test]
fn page_that_takes_the_pushed_paragraph_survives_save() {
    let mut doc = open(&std::fs::read(SAMPLE).expect("견본"));
    let original = page_paragraphs(&doc);
    let limit = first_page_break(&doc);
    let last = limit - 1;
    assert_eq!(
        page_of(&original, last),
        page_of(&original, last - 1),
        "견본에서는 문단 {last}이 앞 문단과 같은 쪽에 있다"
    );

    let control = title_control(&doc);
    doc.insert_text_in_cell_native(0, 0, control, 0, 1, 0, TYPED)
        .expect("제목 표 칸에 입력");
    let typed = page_paragraphs(&doc);
    // 한/글처럼 마지막 문단이 각주 위에 들어가지 않아 다음 쪽 맨 위로 간다.
    assert_eq!(
        page_of(&typed, last),
        page_of(&typed, last - 1) + 1,
        "편집 뒤 문단 {last}은 다음 쪽으로: {typed:?}"
    );
    assert_eq!(typed.len(), original.len() + 1, "편집 뒤 쪽 수: {typed:?}");

    // 저장본은 그 쪽 시작을 저장 줄에 담아 다시 열어도 같은 쪽에 둔다.
    let hwp = open(&doc.export_hwp_native().expect("HWP 저장"));
    assert_same_pages(&hwp, &typed, limit, "HWP 다시 열기");
    let hwpx = open(&doc.export_hwpx_native().expect("HWPX 저장"));
    assert_same_pages(&hwpx, &typed, limit, "HWPX 다시 열기");
    let paragraphs = &hwp.document().sections[0].paragraphs;
    let previous_end = paragraphs[last - 1]
        .line_segs
        .last()
        .map(|row| row.vertical_pos + row.line_height + row.line_spacing)
        .expect("앞 문단 줄");
    assert!(
        paragraphs[last].line_segs[0].vertical_pos < previous_end,
        "저장본의 문단 {last} 첫 줄은 새 쪽 원점에서 다시 시작한다"
    );

    // 편집 중 저장 줄은 앞 쪽에 이어 둔다. 쪽 원점은 저장본에만 적는다.
    let live = &doc.document().sections[0].paragraphs;
    assert!(
        live[last].line_segs[0].vertical_pos
            >= live[last - 1]
                .line_segs
                .last()
                .map(|row| row.vertical_pos + row.line_height + row.line_spacing)
                .expect("앞 문단 줄"),
        "편집 중 문단 {last} 저장 줄은 앞 문단에 이어 있다"
    );

    // 글을 지우면 그 문단이 앞 쪽으로 돌아오고 저장해도 같다.
    doc.delete_text_in_cell_native(0, 0, control, 0, 1, 0, TYPED.chars().count())
        .expect("넣은 글 지우기");
    assert_same_pages(&doc, &original, limit, "지운 뒤");
    let restored = open(&doc.export_hwp_native().expect("지운 뒤 저장"));
    assert_same_pages(&restored, &original, limit, "지운 뒤 다시 열기");
}

/// 표의 칸 배치.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Shape {
    Plain,
    /// 첫 열의 위 두 행을 합친다.
    Merged,
    /// 한 칸짜리 표 안에 둔다.
    Nested,
}

/// 저장된 표 높이와 행 합의 관계.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stored {
    /// 표 높이가 행 합과 같다.
    Same,
    /// 조금 낮고 행에 여유가 있다. 열 때 여유가 있는 행을 눌러 그린다.
    Squeezed,
    /// 조금 낮은데 행이 내용으로 꽉 찼다. 열 때 누르지 않는다.
    Snug,
    /// 내용이 표 높이의 1.5배를 넘는다. 열 때 누르지 않는다.
    Overfull,
    /// 행이 꽉 찼고 그 사이만큼 낮다. 열 때 모든 행을 내용보다 낮게 눌러 글이 잘린다.
    Clipped,
}

/// 다시 연 글자처럼 취급 표(3행 2열) 하나와 그 자리.
struct InlineTable {
    doc: DocumentCore,
    /// 표가 든 칸까지의 경로. 본문 표는 비어 있다.
    outer: Vec<(usize, usize, usize)>,
    control: usize,
    /// 누르지 않은 행으로 그린 칸.
    full: Vec<CellBox>,
    /// 표 높이가 그린 행의 합과 같다. 아니면 다시 열 때 뒤 문단이 그린 표 아래로 간다.
    settled: bool,
}

/// (칸 번호, 행, 합친 행 수, 높이)
type CellBox = (usize, u64, u64, f64);
/// 칸들, 뒤 문단의 윗변, 표 높이.
type State = (Vec<CellBox>, f64, u32);

const PNG: &[u8] = include_bytes!("../../assets/logo/logo-32.png");
/// 행을 내용으로 꽉 채우는 줄 수.
const FILLED: usize = 8;

impl InlineTable {
    fn new(shape: Shape, stored: Stored, hwpx: bool) -> Self {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().unwrap();
        doc.insert_text_native(0, 0, 0, "앞뒤").unwrap();
        doc.split_paragraph_native(0, 0, 1, None).unwrap();
        let (widths, heights) = ([15000, 15000], [4000; 3]);
        let mut outer = vec![];
        if shape == Shape::Nested {
            doc.create_table_ex_native(0, 0, 1, 1, 1, true, Some(&[36000]), None)
                .unwrap();
            outer.push((title_control(&doc), 0, 0));
            doc.create_table_in_cell_by_path_native(
                0,
                0,
                &outer,
                0,
                3,
                2,
                Some(&widths),
                Some(&heights),
                true,
            )
            .unwrap();
        } else {
            doc.create_table_ex_native(0, 0, 1, 3, 2, true, Some(&widths), Some(&heights))
                .unwrap();
        }
        let control = if outer.is_empty() {
            title_control(&doc)
        } else {
            0
        };
        if shape == Shape::Merged {
            doc.merge_table_cells_native(0, 0, control, 0, 0, 1, 0)
                .unwrap();
        }
        let mut made = Self {
            doc,
            outer,
            control,
            full: vec![],
            settled: !matches!(stored, Stored::Snug | Stored::Overfull),
        };
        if !matches!(stored, Stored::Same | Stored::Squeezed) {
            for cell in 0..made.table().cells.len() {
                // 합친 칸은 두 행을 함께 채운다.
                let lines = FILLED * usize::from(made.table().cells[cell].row_span);
                made.add_lines(cell, 0..lines);
            }
        }
        made.doc = open(&made.doc.export_hwpx_native().unwrap());
        made.full = made.boxes(&made.doc);
        let height = made.saved_height();
        let shortage = match stored {
            Stored::Same => 0,
            Stored::Squeezed => 1000,
            Stored::Snug => 1800,
            Stored::Overfull => height - height * 10 / 17,
            Stored::Clipped => height - height * 10 / 13,
        };
        made.lower(shortage);
        made.doc = if hwpx {
            open(&made.doc.export_hwpx_native().unwrap())
        } else {
            open(&made.doc.export_hwp_native().unwrap())
        };
        assert_eq!(
            made.saved_height(),
            height - shortage,
            "{shape:?} {stored:?}"
        );
        made
    }

    /// 표 높이와 그 표가 놓인 줄, 뒤 문단을 함께 낮춘다.
    fn lower(&mut self, shortage: u32) {
        let height = self.saved_height();
        let shift = shortage as i32;
        let paragraphs = &mut self.doc.document_mut().sections[0].paragraphs;
        let host = match self.outer.first() {
            Some(&(control, cell, at)) => {
                let Control::Table(outer) = &mut paragraphs[0].controls[control] else {
                    unreachable!()
                };
                &mut outer.cells[cell].paragraphs[at]
            }
            None => {
                for line in &mut paragraphs[1].line_segs {
                    line.vertical_pos -= shift;
                }
                &mut paragraphs[0]
            }
        };
        let Control::Table(table) = &mut host.controls[self.control] else {
            unreachable!()
        };
        table.common.height = height - shortage;
        for line in &mut host.line_segs {
            if line.text_height >= height as i32 {
                line.line_height -= shift;
                line.text_height -= shift;
            }
        }
    }

    fn table(&self) -> &rhwp::model::table::Table {
        let mut para = &self.doc.document().sections[0].paragraphs[0];
        for &(control, cell, at) in &self.outer {
            let Control::Table(table) = &para.controls[control] else {
                panic!("바깥 표")
            };
            para = &table.cells[cell].paragraphs[at];
        }
        let Control::Table(table) = &para.controls[self.control] else {
            panic!("표")
        };
        table
    }

    fn saved_height(&self) -> u32 {
        self.table().common.height
    }

    fn path(&self, cell: usize, para: usize) -> Vec<(usize, usize, usize)> {
        let mut path = self.outer.clone();
        path.push((self.control, cell, para));
        path
    }

    fn insert(&mut self, cell: usize, para: usize, text: &str) {
        let path = self.path(cell, para);
        self.doc
            .insert_text_in_cell_by_path(0, 0, &path, 0, text)
            .unwrap();
    }

    fn delete(&mut self, cell: usize, para: usize, count: usize) {
        let path = self.path(cell, para);
        self.doc
            .delete_text_in_cell_by_path(0, 0, &path, 0, count)
            .unwrap();
    }

    /// `줄` 하나짜리 문단을 `range`의 자리에 차례로 만든다.
    fn add_lines(&mut self, cell: usize, range: std::ops::Range<usize>) {
        for line in range {
            if line > 0 {
                let previous = self.path(cell, line - 1);
                let end = self.table().cells[cell].paragraphs[line - 1]
                    .text
                    .chars()
                    .count();
                self.doc
                    .split_paragraph_in_cell_by_path(0, 0, &previous, end, None)
                    .unwrap();
            }
            self.insert(cell, line, "줄");
        }
    }

    fn remove_lines(&mut self, cell: usize, range: std::ops::Range<usize>) {
        for line in range.rev() {
            self.delete(cell, line, 1);
            if line > 0 {
                let path = self.path(cell, line);
                self.doc
                    .merge_paragraph_in_cell_by_path(0, 0, &path)
                    .unwrap();
            }
        }
    }

    fn boxes(&self, doc: &DocumentCore) -> Vec<CellBox> {
        let path: Vec<_> = self
            .path(0, 0)
            .into_iter()
            .map(|(control, cell, para)| {
                serde_json::json!({"controlIndex": control, "cellIndex": cell, "cellParaIndex": para})
            })
            .collect();
        let json = doc
            .get_table_cell_bboxes_by_path_native(0, 0, &serde_json::to_string(&path).unwrap())
            .unwrap();
        let cells: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap();
        cells
            .iter()
            .map(|cell| {
                (
                    cell["cellIdx"].as_u64().unwrap() as usize,
                    cell["row"].as_u64().unwrap(),
                    cell["rowSpan"].as_u64().unwrap(),
                    cell["h"].as_f64().unwrap(),
                )
            })
            .collect()
    }

    fn state(&self) -> State {
        fn top(node: &RenderNode) -> Option<f64> {
            match &node.node_type {
                RenderNodeType::TextRun(run) if run.text.contains('뒤') => Some(node.bbox.y),
                _ => node.children.iter().rev().find_map(top),
            }
        }
        let tree = self.doc.build_page_render_tree(0).unwrap();
        (
            self.boxes(&self.doc),
            top(&tree.root).unwrap(),
            self.saved_height(),
        )
    }

    /// 칸 높이가 `want`이고, 두 형식으로 저장해 다시 열어도 칸과 뒤 문단이 지금과 같다.
    fn check(&self, want: &[CellBox], case: &str) {
        same(&self.boxes(&self.doc), want, case);
        let now = self.state();
        for (format, bytes) in [
            ("HWP", self.doc.export_hwp_native().unwrap()),
            ("HWPX", self.doc.export_hwpx_native().unwrap()),
        ] {
            let case = format!("{case} {format} 다시 열기");
            let opened = Self {
                doc: open(&bytes),
                outer: self.outer.clone(),
                control: self.control,
                full: vec![],
                settled: true,
            };
            let (boxes, next, _) = opened.state();
            same(&boxes, want, &case);
            if self.settled {
                close(next, now.1, &format!("{case} 뒤 문단"));
            }
        }
    }
}

fn same(now: &[CellBox], want: &[CellBox], case: &str) {
    assert_eq!(now.len(), want.len(), "{case}");
    for (now, want) in now.iter().zip(want) {
        close(now.3, want.3, &format!("{case} 칸 {}", want.0));
    }
}

/// 표 높이와 행 합이 다른 글자처럼 취급 표의 칸을 고칠 때 지켜야 할 것.
///
/// | 편집 | 고친 행 | 나머지 행 | 뒤 문단 |
/// |---|---|---|---|
/// | 줄이 늘지 않는 글자 | 그대로 | 그대로 | 그대로 |
/// | 줄 늘리기 | 내용만큼 자란다 | 그대로 | 자란 만큼 내려간다 |
/// | 늘린 줄 거꾸로 지우기 | 열었을 때 | 그대로 | 열었을 때 |
/// | 그림 넣기 | 그림과 칸 여백 | 그대로 | 자란 만큼 내려간다 |
/// | 스냅샷으로 되돌리기 | 그때 | 그때 | 그때 |
/// | 다른 문단의 변경 결정 | 그대로 | 그대로 | 그대로 |
/// | 두 형식으로 저장해 다시 열기 | 그대로 | 그대로 | 그대로 |
///
/// 열 때 내용보다 낮게 눌린 표([`Stored::Clipped`])만 다르다. 칸 높이로 적을 수 없는 높이이므로 처음 고칠 때
/// 모든 행이 내용만큼 자라고, 그 뒤로는 표와 같다.
fn editing_changes_only_the_row_that_grows(shape: Shape, kinds: &[Stored]) {
    let mut wrong = Vec::new();
    for (&stored, cell, hwpx) in kinds.iter().flat_map(|stored| {
        [(0, true), (0, false), (3, true), (3, false)].map(|(cell, hwpx)| (stored, cell, hwpx))
    }) {
        // 병합 칸을 내용보다 낮게 누른 HWP는 고친 뒤에도 눌러 그릴 때 키운 끝 행을 하한으로 둔다.
        if (shape, stored, hwpx) == (Shape::Merged, Stored::Clipped, false) {
            continue;
        }
        let case = format!("{shape:?} {stored:?} 칸 {cell} HWPX {hwpx}");
        let caught = std::panic::catch_unwind(|| edit_every_way(shape, stored, cell, hwpx, &case));
        if let Err(error) = caught {
            let text = error.downcast_ref::<String>().cloned();
            wrong.push(text.unwrap_or(case));
        }
    }
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}

const STORED: [Stored; 5] = [
    Stored::Same,
    Stored::Squeezed,
    Stored::Snug,
    Stored::Overfull,
    Stored::Clipped,
];

#[test]
fn editing_a_cell_of_an_inline_table_changes_only_the_row_that_grows() {
    editing_changes_only_the_row_that_grows(Shape::Plain, &STORED);
}

#[test]
fn editing_a_cell_of_an_inline_table_with_merged_cells_changes_only_the_row_that_grows() {
    editing_changes_only_the_row_that_grows(Shape::Merged, &STORED);
}

/// 칸 안 표는 눌러 그리지 않는다.
#[test]
fn editing_a_cell_of_a_nested_inline_table_changes_only_the_row_that_grows() {
    editing_changes_only_the_row_that_grows(Shape::Nested, &STORED[..2]);
}

fn edit_every_way(shape: Shape, stored: Stored, cell: usize, hwpx: bool, case: &str) {
    const MORE: usize = 7;
    let mut table = InlineTable::new(shape, stored, hwpx);
    let opened = table.state();
    let lowered = opened
        .0
        .iter()
        .zip(&table.full)
        .any(|(now, full)| now.3 + 1.0 < full.3);
    let squeezes = shape != Shape::Nested && matches!(stored, Stored::Squeezed | Stored::Clipped);
    assert_eq!(
        lowered, squeezes,
        "{case} 열었을 때: {:?} {:?}",
        opened.0, table.full
    );
    let kept = if stored == Stored::Clipped {
        table.full.clone()
    } else {
        opened.0.clone()
    };
    let start = table.doc.save_snapshot_native();

    // 줄이 늘지 않는 글자.
    table.insert(cell, 0, "줄");
    table.check(&kept, &format!("{case} 한 글자"));
    match stored {
        // 칸 안 표는 처음 고칠 때 표 높이가 그린 행의 합이 되고, 바깥 칸이 그만큼 자라 표를 담는다.
        Stored::Squeezed if shape == Shape::Nested => assert_eq!(table.saved_height(), 12000),
        Stored::Clipped => {}
        _ => {
            close(
                table.state().1,
                opened.1,
                &format!("{case} 한 글자 뒤 문단"),
            );
            assert_eq!(table.saved_height(), opened.2, "{case} 한 글자 표 높이");
        }
    }
    let typed = table.doc.save_snapshot_native();
    table.doc.restore_snapshot_native(typed).unwrap();
    table.check(&kept, &format!("{case} 글자를 넣은 스냅샷"));
    table.delete(cell, 0, 1);
    table.check(&kept, &format!("{case} 글자를 지운 뒤"));

    // 줄을 늘린다.
    let own = *kept.iter().find(|c| c.0 == cell).unwrap();
    let last_row = own.1 + own.2 - 1;
    let lines = table.table().cells[cell].paragraphs.len();
    let first = if table.table().cells[cell].paragraphs[0].text.is_empty() {
        0
    } else {
        lines
    };
    let before = table.state();
    table.add_lines(cell, first..first + MORE);
    let grown = table.boxes(&table.doc);
    let added = grown.iter().find(|c| c.0 == cell).unwrap().3 - own.3;
    assert!(added > 30.0, "{case}: {kept:?} -> {grown:?}");
    // 끝 행이 자라면 그 행에 걸친 칸이 모두 같은 만큼 자란다.
    let mut want = kept.clone();
    for each in &mut want {
        if (each.1..each.1 + each.2).contains(&last_row) {
            each.3 += added;
        }
    }
    let settled = std::mem::replace(&mut table.settled, true);
    table.check(&want, &format!("{case} 줄을 늘린 뒤"));
    if settled {
        let moved = table.state().1 - before.1;
        close(moved, added, &format!("{case} 뒤 문단이 내려간 만큼"));
    }
    let grew = table.doc.save_snapshot_native();

    // 거꾸로 지운다.
    table.remove_lines(cell, first..first + MORE);
    table.check(&kept, &format!("{case} 줄을 지운 뒤"));
    if settled {
        let next = table.state().1;
        close(next, before.1, &format!("{case} 줄을 지운 뒤 문단"));
    }

    // 되돌리거나 다른 문단의 변경 기록을 결정하면 문서를 통째로 다시 조판한다.
    table.doc.restore_snapshot_native(grew).unwrap();
    table.check(&want, &format!("{case} 늘린 스냅샷"));
    table
        .doc
        .record_text_edit(0, 1, &[], 0, 0, "새", "나", "2026-12-23T00:00:00Z", true)
        .unwrap();
    table.doc.decide_text_change(1, true).unwrap();
    table.check(&want, &format!("{case} 변경을 결정한 뒤"));
    // HWP는 통째로 다시 조판한 때의 행을 하한으로 두어, 그 뒤에 지운 줄만큼 줄지 않는다.
    if hwpx {
        table.remove_lines(cell, first..first + MORE);
        table.check(&kept, &format!("{case} 되돌린 뒤 줄을 지운 뒤"));
    }

    // 그림 하나를 글자처럼 넣는다.
    if stored == Stored::Squeezed || stored == Stored::Same {
        table.doc.restore_snapshot_native(typed).unwrap();
        table.add_picture(cell, 9000);
        let boxes = table.boxes(&table.doc);
        let drawn = boxes.iter().find(|c| c.0 == cell).unwrap().3;
        assert!(
            (120.0..150.0).contains(&drawn),
            "{case} 그림을 넣은 칸 {drawn}"
        );
        let added = drawn - own.3;
        let mut want = kept.clone();
        for each in &mut want {
            if (each.1..each.1 + each.2).contains(&last_row) {
                each.3 += added;
            }
        }
        table.check(&want, &format!("{case} 그림을 넣은 뒤"));
    }

    // 처음 스냅샷으로 되돌리면 열었을 때와 같다.
    table.settled = settled;
    table.doc.restore_snapshot_native(start).unwrap();
    table.check(&opened.0, &format!("{case} 되돌린 뒤"));
    close(table.state().1, opened.1, &format!("{case} 되돌린 뒤 문단"));
    assert_eq!(table.saved_height(), opened.2, "{case} 되돌린 표 높이");
}

/// 칸을 고치는 길이 달라도, 눌러 그린 표의 행은 줄이 늘지 않는 편집에서 그대로다.
#[test]
fn every_way_to_edit_a_cell_keeps_the_rows_of_a_squeezed_table() {
    type Edit = fn(&mut DocumentCore, usize) -> Result<String, rhwp::error::HwpError>;
    let edits: [(&str, Edit); 9] = [
        ("글자", |d, c| {
            d.insert_text_in_cell_native(0, 0, c, 3, 0, 0, "줄")
        }),
        ("빈 줄에서 Enter", |d, c| {
            d.split_paragraph_in_cell_native(0, 0, c, 3, 0, 0, None)
        }),
        ("경로로 Enter", |d, c| {
            d.split_paragraph_in_cell_by_path(0, 0, &[(c, 3, 0)], 0, None)
        }),
        ("붙이기", |d, c| {
            d.copy_selection_native(0, 1, 0, 1, 1)?;
            d.paste_internal_in_cell_native(0, 0, c, 3, 0, 0)
        }),
        ("HTML 붙이기", |d, c| {
            d.paste_html_in_cell_native(0, 0, c, 3, 0, 0, "<p>줄</p>")
        }),
        ("글자 모양", |d, c| {
            d.apply_char_format_in_cell_native(0, 0, c, 3, 0, 0, 0, r#"{"bold":true}"#)
        }),
        ("문단 모양", |d, c| {
            d.apply_para_format_in_cell_native(0, 0, c, 3, 0, r#"{"alignment":"right"}"#)
        }),
        ("작은 그림", |d, c| {
            let path = [(c, 3, 0)];
            d.insert_picture_in_cell_native(
                0, 0, 0, &path, PNG, 900, 900, 32, 32, "png", "", None, None,
            )
        }),
        ("변경 기록", |d, c| {
            let (author, date) = ("나", "2026-12-23T00:00:00Z");
            d.record_text_edit(0, 0, &[(c, 3, 0)], 0, 0, "줄", author, date, true)
                .map(|_| String::new())
        }),
    ];
    let mut wrong = Vec::new();
    for (name, edit) in edits {
        for hwpx in [true, false] {
            let mut table = InlineTable::new(Shape::Plain, Stored::Squeezed, hwpx);
            let opened = table.state();
            edit(&mut table.doc, table.control).unwrap_or_else(|e| panic!("{name}: {e}"));
            let case = format!("{name} HWPX {hwpx}");
            let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                table.check(&opened.0, &case);
                close(table.state().1, opened.1, &format!("{case} 뒤 문단"));
            }));
            if let Err(error) = caught {
                wrong.push(error.downcast_ref::<String>().cloned().unwrap_or(case));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// 한 문단에 나란히 둔 두 표 가운데 앞 표를 지워도 뒤 표의 행은 그대로다. 뒤 표가 앞 표의 번호를 잇는다.
#[test]
fn deleting_a_table_leaves_the_rows_of_the_next_one() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "앞").unwrap();
    for heights in [[4000, 9000, 4000], [9000, 4000, 4000]] {
        doc.create_table_ex_native(0, 0, 0, 3, 1, true, Some(&[9000]), Some(&heights))
            .unwrap();
    }
    let tables = |doc: &DocumentCore| -> Vec<usize> {
        let controls = &doc.document().sections[0].paragraphs[0].controls;
        (controls.iter().enumerate())
            .filter_map(|(at, c)| matches!(c, Control::Table(_)).then_some(at))
            .collect()
    };
    assert_eq!(tables(&doc).len(), 2);
    for control in &mut doc.document_mut().sections[0].paragraphs[0].controls {
        if let Control::Table(table) = control {
            table.common.height -= 1000;
        }
    }
    let rows = |doc: &DocumentCore, control: usize| {
        let table = InlineTable {
            doc: DocumentCore::new_empty(),
            outer: vec![],
            control,
            full: vec![],
            settled: true,
        };
        table.boxes(doc)
    };
    for bytes in [
        doc.export_hwpx_native().unwrap(),
        doc.export_hwp_native().unwrap(),
    ] {
        let mut doc = open(&bytes);
        let at = tables(&doc);
        let first = rows(&doc, at[1]);
        doc.delete_table_control_native(0, 0, at[0]).unwrap();
        let hwpx = bytes.starts_with(b"PK");
        if hwpx {
            same(&rows(&doc, tables(&doc)[0]), &first, "지운 뒤");
        }
        let left = rows(&doc, tables(&doc)[0]);
        doc.insert_text_in_cell_native(0, 0, tables(&doc)[0], 0, 0, 0, "줄")
            .unwrap();
        same(&rows(&doc, tables(&doc)[0]), &left, "지우고 글자를 넣은 뒤");
    }
}

impl InlineTable {
    fn add_picture(&mut self, cell: usize, height: u32) {
        let path = self.path(cell, 0);
        let before = self.table().cells[cell].paragraphs[0].controls.len();
        self.doc
            .insert_picture_in_cell_native(
                0, 0, 0, &path, PNG, height, height, 32, 32, "png", "", None, None,
            )
            .unwrap();
        let controls = &self.table().cells[cell].paragraphs[0].controls;
        assert_eq!(controls.len(), before + 1);
        let at = (controls.iter())
            .position(|c| matches!(c, Control::Picture(_)))
            .unwrap();
        let json: Vec<_> = (path.iter())
            .map(|(control, cell, para)| {
                serde_json::json!({"controlIndex": control, "cellIndex": cell, "cellParaIndex": para})
            })
            .collect();
        self.doc
            .set_cell_picture_properties_by_path_native(
                0,
                0,
                &serde_json::to_string(&json).unwrap(),
                at,
                r#"{"treatAsChar":true}"#,
            )
            .unwrap();
    }
}
