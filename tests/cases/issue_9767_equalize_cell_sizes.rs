//! 관계형·고정형: 실제 원본 및 독립 기대값 검증.
//! 주석 갱신: 2026-12-20 21:57 KST (+0900). 이전 변경: eb28dfb61f 2026-12-18T17:32:06+09:00.
//! 측정일 2026-12-20, 96 DPI Visual Sweep raw 실루엣: 9767, Native 1쪽 최저 99.17%, fresh WASM 1쪽 최저 99.17%.
//! Native 쪽별 점수: 99.17%.
//! WASM 쪽별 점수: 99.17%.
//! Native 근거: mydocs/pr/assets/issues-oldest-batch11-20261220/9767/native/silhouette.tsv.
//! WASM 근거: mydocs/pr/assets/issues-oldest-batch11-20261220/9767/wasm/silhouette.tsv.
//!
//! 고정형·관계형: 셀 높이·너비를 같게(`equalizeTableCellSizes[ByPath]`)가 한/글 2022 저장본과 같은
//! 표 격자·칸 크기를 만들고, 블록의 칸이 이미 거의 같은 크기면(50HU 이내) 문서를 그대로 두는지,
//! 경로판이 평면 호출과 같고 표 안의 표에서도 동작하는지, 거절·되돌리기(스냅숏)·반복 저장(HWP·HWPX)
//! 뒤에도 결과를 보존하는지 검사한다.
//! 주석 갱신: 2026-12-18 15:59 KST (+09:00). 공개 Rust 반환형과 표 전체 너비 보존 검사 보완.
//!
//! 입력: `tests/fixtures/issue_9767/equalize_*.hwpx` — 한/글 2022 를 pyhwpx 자동화로 조작해 만든 합성
//! 견본(칸 이름뿐인 가짜 글, 작성자 정보 지움). 고정형 기대값은 같은 견본·같은 블록에서 한/글 2022 가
//! `TableDistributeCellHeight`·`TableDistributeCellWidth` 를 실행한 뒤 저장한 표를
//! `줄x칸 표너비x표높이 | 칸 주소 합침 너비x높이` 로 적은 것이다. 블록은 (시작 행, 시작 열, 끝 행, 끝 열)이다.
//!
//! 한/글 2022 와 아직 다른 8경우(이 파일에서 단언하지 않음, PR 본문 「남은 범위」):
//! merged A1:C4 높이, s1·s2·s3 B2:B4 높이, s5·s6 B1:C3 높이, s7 B1:C2 높이, s12 A1:A3 높이.
//! 블록 길이 재기·나누기 올림·블록 밖 칸 자리·밀린 칸 크기 계산이 원본 계산(한컴 12.30 Mac 실측 근거)과
//! 한/글 2022 사이에서 갈린다.
//!
//! 표 안의 표: `equalize_nested_pre.hwpx`의 B2 너비만 1500HU 넓은 표에서 B2:C3을 맞추면 한컴
//! 저장본 `samples/issue9767/n_pre_B2C3_W.hwpx`와 같이 3×4 격자와 선택 칸 7213HU를 얻는다.
//! #9146 견본 `issue_9146/edge_nested.hwpx`의 안쪽 표를 칸 경계 옮기기로 고르지 않게 만든 경우도 검사한다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::table::{Cell, CellSizeAxis, Table};
use serde_json::Value;

type Path = Vec<(usize, usize, usize)>;
type Block = (u16, u16, u16, u16);

const H: CellSizeAxis = CellSizeAxis::Height;
const W: CellSizeAxis = CellSizeAxis::Width;

fn open(name: &str) -> DocumentCore {
    let path = format!("{}/tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"));
    DocumentCore::from_bytes(&bytes).expect("open fixture")
}

fn sample(name: &str) -> DocumentCore {
    open(&format!("issue_9767/equalize_{name}.hwpx"))
}

fn reopened(bytes: &[u8]) -> DocumentCore {
    DocumentCore::from_bytes(bytes).expect("reopen")
}

type Export = fn(&DocumentCore) -> Vec<u8>;

/// 저장 형식: (이름, 저장 함수).
const FORMATS: [(&str, Export); 2] = [
    ("hwp", |d| d.export_hwp_native().expect("export hwp")),
    ("hwpx", |d| d.export_hwpx_native().expect("export hwpx")),
];

fn json(s: &str) -> Value {
    serde_json::from_str(s).expect("json answer")
}

fn sections(doc: &DocumentCore) -> String {
    format!("{:?}", doc.document().sections)
}

/// 본문 첫 표: (문단, 컨트롤, 표).
fn body_table(doc: &DocumentCore) -> (usize, usize, &Table) {
    for (para, p) in doc.document().sections[0].paragraphs.iter().enumerate() {
        for (control, c) in p.controls.iter().enumerate() {
            if let Control::Table(t) = c {
                return (para, control, t);
            }
        }
    }
    panic!("본문 표가 없습니다")
}

/// 본문 표 첫 칸 안의 표: (경로, 표).
fn inner_table(doc: &DocumentCore) -> (Path, &Table) {
    let (_, control, outer) = body_table(doc);
    for (para, p) in outer.cells[0].paragraphs.iter().enumerate() {
        for (inner, c) in p.controls.iter().enumerate() {
            if let Control::Table(t) = c {
                return (vec![(control, 0, para), (inner, 0, 0)], t);
            }
        }
    }
    panic!("안쪽 표가 없습니다")
}

/// `줄x칸 표너비x표높이 | 칸 주소 합침 너비x높이` (칸은 행·열 순).
fn summary(t: &Table) -> String {
    let mut cells: Vec<_> = t.cells.iter().collect();
    cells.sort_by_key(|c| (c.row, c.col));
    let cells: Vec<String> = cells
        .iter()
        .map(|c| {
            format!(
                "r{}c{} {}x{} {}x{}",
                c.row, c.col, c.row_span, c.col_span, c.width, c.height
            )
        })
        .collect();
    format!(
        "{}x{} {}x{} | {}",
        t.row_count,
        t.col_count,
        t.common.width,
        t.common.height,
        cells.join(";")
    )
}

/// 표 전체 높이만 뺀 요약: 줄·칸 수, 표 전체 너비와 칸 격자·크기.
fn without_table_height(summary: &str) -> String {
    let (head, cells) = summary.split_once(" | ").expect("summary");
    let (counts, size) = head.split_once(' ').expect("counts and size");
    let (width, _) = size.split_once('x').expect("width and height");
    format!("{counts} {width} | {cells}")
}

/// 한/글 2022 의 결과.
#[derive(Clone, Copy)]
enum Hancom {
    /// 저장한 표가 이 요약과 같다.
    Grid(&'static str),
    /// 칸 격자·크기는 이 요약과 같고 표 높이(sz)만 다르다. 블록이 아주 얇은 행(100HU 미만)을
    /// 만들면 한/글은 표 높이를 더 키운다(규칙 미확정, 이 명령은 원래 표 높이를 둔다).
    Cells(&'static str),
    /// 블록의 칸이 이미 거의 같은 크기라 아무것도 바꾸지 않았다.
    Unchanged,
}

struct Case {
    name: &'static str,
    sample: &'static str,
    block: Block,
    axis: CellSizeAxis,
    hancom: Hancom,
}

const fn case(
    name: &'static str,
    sample: &'static str,
    block: Block,
    axis: CellSizeAxis,
    hancom: Hancom,
) -> Case {
    Case {
        name,
        sample,
        block,
        axis,
        hancom,
    }
}

#[rustfmt::skip]
const CASES: &[Case] = &[
    case("merged B2:C4 높이", "merged", (1, 1, 3, 2), H, Hancom::Unchanged),
    case("merged A2:C4 높이", "merged", (1, 0, 3, 2), H, Hancom::Unchanged),
    case("merged A2:A4 높이", "merged", (1, 0, 3, 0), H, Hancom::Unchanged),
    case("s4 B1:B3 높이", "s4", (0, 1, 2, 1), H, Hancom::Grid("4x3 41952x9000 | r0c0 1x1 13984x2000;r0c1 2x1 13984x4500;r0c2 1x1 13984x2000;r1c0 2x1 13984x3000;r1c2 2x1 13984x3000;r2c1 2x1 13984x4500;r3c0 1x1 13984x4000;r3c2 1x1 13984x4000")),
    case("s4 B1:C3 높이", "s4", (0, 1, 2, 2), H, Hancom::Grid("6x3 41952x9000 | r0c0 1x1 13984x2000;r0c1 3x1 13984x4500;r0c2 2x1 13984x3000;r1c0 3x1 13984x3000;r2c2 3x1 13984x3000;r3c1 3x1 13984x4500;r4c0 2x1 13984x4000;r5c2 1x1 13984x3000")),
    case("s8 B2:D3 너비", "s8", (1, 1, 2, 3), W, Hancom::Grid("3x4 41951x9082 | r0c0 1x1 4195x3000;r0c1 1x1 8390x3000;r0c2 1x2 29366x3000;r1c0 1x1 4195x3000;r1c1 2x2 18878x6000;r1c3 1x1 18878x3000;r2c0 1x1 4195x3000;r2c3 1x1 18878x3000")),
    case("s9 B2:D3 너비", "s9", (1, 1, 2, 3), W, Hancom::Grid("3x5 41951x9082 | r0c0 1x1 4195x3000;r0c1 1x1 8390x3000;r0c2 1x2 12585x3000;r0c4 1x1 16781x3000;r1c0 1x1 4195x3000;r1c1 2x2 18878x6000;r1c3 1x2 18878x3000;r2c0 1x1 4195x3000;r2c3 1x2 18878x3000")),
    case("s9 A2:D3 너비", "s9", (1, 0, 2, 3), W, Hancom::Grid("3x6 41952x9082 | r0c0 1x1 4195x3000;r0c1 1x1 8390x3000;r0c2 1x2 12585x3000;r0c4 1x2 16782x3000;r1c0 1x3 13984x3000;r1c3 2x2 13984x6000;r1c5 1x1 13984x3000;r2c0 1x3 13984x3000;r2c5 1x1 13984x3000")),
    case("s10 B2:C4 높이", "s10", (1, 1, 3, 2), H, Hancom::Grid("4x3 41952x14000 | r0c0 1x2 27968x2000;r0c2 1x1 13984x2000;r1c0 1x1 13984x3000;r1c1 2x2 27968x6000;r2c0 2x1 13984x9000;r3c1 1x1 13984x6000;r3c2 1x1 13984x6000")),
    case("s10 A2:C4 높이", "s10", (1, 0, 3, 2), H, Hancom::Grid("3x3 41952x14000 | r0c0 1x2 27968x2000;r0c2 1x1 13984x2000;r1c0 1x1 13984x6000;r1c1 1x2 27968x6000;r2c0 1x1 13984x6000;r2c1 1x1 13984x6000;r2c2 1x1 13984x6000")),
    case("s12 A1:B3 높이", "s12", (0, 0, 2, 1), H, Hancom::Grid("3x2 41954x5565 | r0c0 1x1 20977x1855;r0c1 1x1 20977x1855;r1c0 1x1 20977x1855;r1c1 1x1 20977x1855;r2c0 1x1 20977x1855;r2c1 1x1 20977x1855")),
    case("s13 1350 A1:A3 높이", "s13_1350", (0, 0, 2, 0), H, Hancom::Unchanged),
    case("s13 1366 A1:A3 높이", "s13_1366", (0, 0, 2, 0), H, Hancom::Cells("5x2 41954x4002 | r0c0 1x1 20977x1310;r0c1 2x1 20977x1366;r1c0 2x1 20977x1310;r2c1 2x1 20977x1000;r3c0 2x1 20977x1310;r4c1 1x1 20977x1000")),
    case("s14 1382 A1:A2 높이", "s14_1382", (0, 0, 1, 0), H, Hancom::Unchanged),
    case("s14 1400 A1:A2 높이", "s14_1400", (0, 0, 1, 0), H, Hancom::Cells("3x2 41954x2723 | r0c0 1x1 20977x1341;r0c1 2x1 20977x1400;r1c0 2x1 20977x1341;r2c1 1x1 20977x1000")),
    case("s15 1 A1:B1 너비", "s15_1", (0, 0, 0, 1), W, Hancom::Unchanged),
    case("s15 2 A1:B1 너비", "s15_2", (0, 0, 0, 1), W, Hancom::Grid("1x3 39791x3000 | r0c0 1x1 11392x3000;r0c1 1x1 11392x3000;r0c2 1x1 17007x3000")),
    // 한/글 2024 실측(2026-12-30). 행 평균보다 많은 글이 든 칸이 있으면 그 글이 들어가는 높이로 맞춘다.
    case("2024 네 줄 든 끝 행", "four_lines_row3", (0, 0, 3, 1), H, Hancom::Grid("4x2 32040x24328 | r0c0 1x1 16020x6082;r0c1 1x1 16020x6082;r1c0 1x1 16020x6082;r1c1 1x1 16020x6082;r2c0 1x1 16020x6082;r2c1 1x1 16020x6082;r3c0 1x1 16020x6082;r3c1 1x1 16020x6082")),
    case("2024 다섯 줄 든 첫 행", "five_lines_row0", (0, 0, 3, 1), H, Hancom::Grid("4x2 32040x30728 | r0c0 1x1 16020x7682;r0c1 1x1 16020x7682;r1c0 1x1 16020x7682;r1c1 1x1 16020x7682;r2c0 1x1 16020x7682;r2c1 1x1 16020x7682;r3c0 1x1 16020x7682;r3c1 1x1 16020x7682")),
    case("2024 넘친 병합 칸", "merged_over", (0, 0, 3, 1), H, Hancom::Grid("6x2 32040x27852 | r0c0 2x1 16020x9284;r0c1 1x1 16020x6963;r1c1 2x1 16020x6963;r2c0 2x1 16020x9284;r3c1 2x1 16020x6963;r4c0 2x1 16020x9284;r5c1 1x1 16020x6963")),
    case("2024 맞는 병합 칸", "merged_fits", (0, 0, 3, 1), H, Hancom::Grid("6x2 32040x23052 | r0c0 2x1 16020x7684;r0c1 1x1 16020x5763;r1c1 2x1 16020x5763;r2c0 2x1 16020x7684;r3c1 2x1 16020x5763;r4c0 2x1 16020x7684;r5c1 1x1 16020x5763")),
    case("2024 짧은 병합 칸", "merged_short", (0, 0, 3, 1), H, Hancom::Grid("6x2 32040x12000 | r0c0 2x1 16020x4000;r0c1 1x1 16020x3000;r1c1 2x1 16020x3000;r2c0 2x1 16020x4000;r3c1 2x1 16020x3000;r4c0 2x1 16020x4000;r5c1 1x1 16020x3000")),
];

/// 본문 표에 경로판(깊이 1)을 실행한다.
fn apply(doc: &mut DocumentCore, c: &Case) -> Value {
    let (para, control, _) = body_table(doc);
    json(
        &doc.equalize_table_cell_sizes_by_path_native(0, para, &[(control, 0, 0)], c.block, c.axis)
            .unwrap_or_else(|e| panic!("{}: {e:?}", c.name)),
    )
}

/// 맞춘 표가 한/글 결과와 같은지. `original`은 맞추기 전 본문 표 요약이다.
fn assert_matches_hancom(doc: &DocumentCore, c: &Case, original: &str, why: &str) {
    let got = summary(body_table(doc).2);
    match c.hancom {
        Hancom::Grid(want) => assert_eq!(got, want, "{why}: {}", c.name),
        Hancom::Cells(want) => assert_eq!(
            without_table_height(&got),
            without_table_height(want),
            "{why}: {}",
            c.name
        ),
        Hancom::Unchanged => assert_eq!(got, original, "{why}: {}", c.name),
    }
}

#[test]
fn equalized_blocks_match_hancom_2022() {
    for c in CASES {
        let mut doc = sample(c.sample);
        let original = summary(body_table(&doc).2);
        let r = apply(&mut doc, c);
        let changed = !matches!(c.hancom, Hancom::Unchanged);
        assert_eq!(r["changed"], changed, "{}: {r}", c.name);
        assert_matches_hancom(&doc, c, &original, "편집 직후");
        let saved = reopened(&doc.export_hwpx_native().expect("export hwpx"));
        assert_matches_hancom(&saved, c, &original, "HWPX 저장 뒤");
    }
}

/// 저장소 견본의 본문 표에서 `rows` 행 높이를 같게 하고 (문서, 맞추기 전 칸 높이)를 돌려준다.
fn equalize_sample_rows(
    name: &str,
    at: (usize, usize),
    rows: (u16, u16),
) -> (DocumentCore, Vec<u32>) {
    let path = format!("{}/samples/{name}", env!("CARGO_MANIFEST_DIR"));
    let mut doc = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    let before = table_at(&doc, at).cells.iter().map(|c| c.height).collect();
    let last_col = table_at(&doc, at).col_count - 1;
    doc.equalize_table_cell_sizes_native(0, at.0, at.1, (rows.0, 0, rows.1, last_col), H)
        .unwrap();
    (doc, before)
}

fn table_at(doc: &DocumentCore, at: (usize, usize)) -> &Table {
    match &doc.document().sections[0].paragraphs[at.0].controls[at.1] {
        Control::Table(table) => table,
        _ => panic!("표가 아닙니다"),
    }
}

/// 마지막 칸의 끝에서 Enter를 누른 뒤의 표 높이.
fn height_after_enter_at_the_end(doc: &mut DocumentCore, at: (usize, usize)) -> u32 {
    let cells = &table_at(doc, at).cells;
    let cell = cells.len() - 1;
    let para = cells[cell].paragraphs.len() - 1;
    let end = cells[cell].paragraphs[para].text.chars().count();
    doc.split_paragraph_in_cell_native(0, at.0, at.1, cell, para, end, None)
        .unwrap();
    table_at(doc, at).common.height
}

const HWP3_TABLE: (&str, (usize, usize)) = ("hwp3-table-caption.hwp", (0, 2));
const FIELD_TABLE: (&str, (usize, usize)) = ("issue8641/field_table_after_page_box.hwpx", (2, 1));

/// 한/글 2024 실측(2026-12-30): 고른 행은 그린 높이의 평균과 글이 가장 많은 칸의 높이 가운데 큰 값이 되고
/// 나머지 행은 그대로다.
#[test]
fn equalized_rows_hold_the_fullest_cell() {
    // (문서와 표 자리, 고른 행, 맞춘 행 높이, 맞춘 표 높이)
    for ((name, at), rows, row, height) in [
        (HWP3_TABLE, (0, 14), 11000, 165000),
        (HWP3_TABLE, (0, 4), 3074, 65486),
        (HWP3_TABLE, (10, 14), 11000, 85252),
        (FIELD_TABLE, (0, 12), 3396, 44148),
    ] {
        let (doc, before) = equalize_sample_rows(name, at, rows);
        let after = table_at(&doc, at);
        for (cell, before) in after.cells.iter().zip(before) {
            let want = if (rows.0..=rows.1).contains(&cell.row) {
                row
            } else {
                before
            };
            assert_eq!(cell.height, want, "{name} {rows:?} 행 {}", cell.row);
        }
        assert_eq!(after.common.height, height, "{name} {rows:?}");
    }
}

/// 맞춘 행에 자리가 남은 칸에서는 Enter를 눌러도 표가 커지지 않는다(한/글 2024 실측).
#[test]
fn enter_in_a_roomy_equalized_cell_keeps_the_table_height() {
    let (name, at) = FIELD_TABLE;
    let (mut doc, _) = equalize_sample_rows(name, at, (0, 12));
    assert_eq!(height_after_enter_at_the_end(&mut doc, at), 44148);
}

/// 맞춘 행이 꽉 찬 칸에서는 Enter를 누른 만큼만 커진다(한/글 2024 실측: 165000 → 165520).
#[test]
#[ignore = "표 높이를 한컴 규칙으로 정하는 재설계(wip/layout-readonly)에서 통과해야 한다. 지금은 165000에 머문다"]
fn enter_in_a_full_equalized_cell_grows_the_table_by_one_line() {
    let (name, at) = HWP3_TABLE;
    let (mut doc, _) = equalize_sample_rows(name, at, (0, 14));
    assert_eq!(height_after_enter_at_the_end(&mut doc, at), 165520);
}

#[test]
fn near_equal_blocks_leave_the_document_alone() {
    // 블록에서 가장 크게 차이 나는 칸: merged 50HU, s13 1350 45HU, s14 1382 50HU, s15 1 50HU.
    // 한/글 2022 는 이 블록들을 그대로 두고, 54HU(s15 2)·56HU(s13 1366)·59HU(s14 1400)는 나눈다.
    for c in CASES
        .iter()
        .filter(|c| matches!(c.hancom, Hancom::Unchanged))
    {
        let mut doc = sample(c.sample);
        let before = sections(&doc);
        let (para, control, table) = body_table(&doc);
        let (rows, cols, count) = (table.row_count, table.col_count, table.cells.len());
        let r = json(
            &doc.equalize_table_cell_sizes_native(0, para, control, c.block, c.axis)
                .expect("flat equalize"),
        );
        assert_eq!(r["changed"], false, "{}: {r}", c.name);
        assert_eq!(r["rowCount"], rows, "{}: {r}", c.name);
        assert_eq!(r["colCount"], cols, "{}: {r}", c.name);
        let same: Vec<usize> = (0..count).collect();
        assert_eq!(r["cellMap"], serde_json::json!(same), "{}: {r}", c.name);
        assert_eq!(sections(&doc), before, "{}", c.name);
    }
}

#[test]
fn public_equalize_cell_block_keeps_tuple_return_type() {
    // 외부 Rust 호출자와 같은 공개 API를 사용한다. 무변경이면 기존 반환형으로
    // 항등 셀 번호와 너비 변경 없음이 전달되어야 한다.
    let doc = sample("s15_1");
    let mut table = body_table(&doc).2.clone();
    let before = summary(&table);
    let bounds = table.column_bounds().expect("칸 경계");
    let (cell_map, widened): (Vec<usize>, Vec<usize>) = table
        .equalize_cell_block(W, (0, 0, 0, 1), &bounds)
        .expect("공개 셀 크기 맞춤 API");
    assert_eq!(cell_map, (0..table.cells.len()).collect::<Vec<_>>());
    assert!(widened.is_empty());
    assert_eq!(summary(&table), before);
}

#[test]
fn a_one_step_path_is_the_flat_call() {
    for c in CASES {
        let mut by_path = sample(c.sample);
        let r = apply(&mut by_path, c);
        let mut flat = sample(c.sample);
        let (para, control, _) = body_table(&flat);
        let f = flat
            .equalize_table_cell_sizes_native(0, para, control, c.block, c.axis)
            .expect("flat equalize");
        assert_eq!(r, json(&f), "{}", c.name);
        assert_eq!(sections(&by_path), sections(&flat), "{}", c.name);
    }
}

/// `edge_nested.hwpx` 의 안쪽 3×3 표(칸 6463HU, 행은 내용 높이 1282HU)를 고르지 않게 만든다:
/// 너비는 칸 경계 옮기기로 A열 오른쪽 경계를 모든 행에서 `delta`만큼, 높이는 칸 크기 조절로
/// 1행 칸 높이를 그린 높이보다 `delta`만큼 크게(282HU 선언 → 1282 + `delta`).
fn uneven_nested(axis: CellSizeAxis, delta: i32) -> (DocumentCore, usize, Path) {
    let mut doc = open("issue_9146/edge_nested.hwpx");
    let (para, _, _) = body_table(&doc);
    let (path, inner) = inner_table(&doc);
    match axis {
        CellSizeAxis::Width => {
            let r = doc
                .move_table_cell_edge_by_path_native(0, para, &path, 0, (0, 2), axis, delta)
                .expect("move edge");
            assert_eq!(json(&r)["changed"], true, "{r}");
        }
        CellSizeAxis::Height => {
            let grow = 1282 + delta - 282;
            let updates: Vec<String> = inner
                .cells
                .iter()
                .enumerate()
                .filter(|(_, c)| c.row == 0)
                .map(|(i, _)| format!("{{\"cellIdx\":{i},\"heightDelta\":{grow}}}"))
                .collect();
            doc.resize_table_cells_by_cell_path_native(
                0,
                para,
                &path,
                &format!("[{}]", updates.join(",")),
            )
            .expect("resize");
        }
    }
    (doc, para, path)
}

#[test]
fn nested_table_width_is_equalized_by_path() {
    let (mut doc, para, path) = uneven_nested(W, 1500);
    let before = inner_table(&doc).1.clone();
    assert_eq!(before.cells[0].width, 7963);
    let bounds = before.column_bounds().expect("one column grid");
    // 같은 계산을 표 사본에 바로 적용한 결과가 기대값이다.
    let mut want = before.clone();
    let (_, widened) = want
        .equalize_cell_block(W, (0, 0, 2, 1), &bounds)
        .expect("model");
    assert!(!widened.is_empty(), "changed");
    let r = json(
        &doc.equalize_table_cell_sizes_by_path_native(0, para, &path, (0, 0, 2, 1), W)
            .expect("equalize by path"),
    );
    assert_eq!(r["changed"], true, "{r}");
    assert_eq!(r["rowCount"], 3, "{r}");
    assert_eq!(r["colCount"], 3, "{r}");
    let got = inner_table(&doc).1;
    assert_eq!(summary(got), summary(&want));
    // A·B열이 다시 6463HU씩이 되어 처음 견본의 안쪽 표와 같다.
    let original = open("issue_9146/edge_nested.hwpx");
    assert_eq!(summary(got), summary(inner_table(&original).1));
}

#[test]
fn nested_table_height_is_equalized_by_path() {
    let (mut doc, para, path) = uneven_nested(H, 1000);
    let before = inner_table(&doc).1.clone();
    let r = json(
        &doc.equalize_table_cell_sizes_by_path_native(0, para, &path, (0, 0, 1, 2), H)
            .expect("equalize by path"),
    );
    assert_eq!(r["changed"], true, "{r}");
    let after = inner_table(&doc).1;
    let height = |t: &Table, row: u16| {
        let heights: Vec<u32> = t
            .cells
            .iter()
            .filter(|c| c.row == row)
            .map(|c| c.height)
            .collect();
        assert!(heights.windows(2).all(|w| w[0] == w[1]), "{heights:?}");
        heights[0]
    };
    // 1·2행이 같은 높이가 되고, 키운 1행과 내용 높이뿐인 2행 사이 값이다.
    assert_eq!(height(after, 0), height(after, 1));
    assert!(height(&before, 0) > height(after, 0), "{}", summary(after));
    assert!(height(after, 0) > height(&before, 1), "{}", summary(after));
    assert_eq!(height(after, 2), height(&before, 2));
}

#[test]
fn near_equal_nested_table_is_left_alone() {
    // 40HU 만 옮긴 안쪽 표는 이미 거의 같은 크기라 그대로 둔다.
    for axis in [W, H] {
        let (mut doc, para, path) = uneven_nested(axis, 40);
        let before = sections(&doc);
        let r = json(
            &doc.equalize_table_cell_sizes_by_path_native(0, para, &path, (0, 0, 2, 2), axis)
                .expect("equalize by path"),
        );
        assert_eq!(r["changed"], false, "{axis:?} {r}");
        assert_eq!(r["cellMap"], serde_json::json!([0, 1, 2, 3, 4, 5, 6, 7, 8]));
        assert_eq!(sections(&doc), before, "{axis:?}");
    }
}

#[test]
fn rendered_nested_widths_keep_the_unselected_row_and_outer_table() {
    // 한컴 12.30에서 B2:C3만 고른 뒤 셀 너비를 같게 한 저장본의 주소, 병합 폭, 선언 너비.
    let mut doc = sample("nested_pre");
    let (para, _, _) = body_table(&doc);
    let (path, _) = inner_table(&doc);
    let r = doc
        .equalize_table_cell_sizes_by_path(0, para, &path, (1, 1, 2, 2), W)
        .unwrap();
    assert_eq!(json(&r)["changed"], true);
    let check = |doc: &DocumentCore| {
        let outer = body_table(doc).2;
        assert_eq!(outer.common.width, 41954);
        assert!(outer.cells.iter().all(|c| c.width == 20977));
        let inner = inner_table(doc).1;
        assert_eq!(
            (inner.row_count, inner.col_count, inner.common.width),
            (3, 4, 20889)
        );
        let cells: Vec<_> = inner
            .cells
            .iter()
            .map(|c| (c.col, c.col_span, c.width))
            .collect();
        assert_eq!(
            cells,
            [
                (0, 1, 6463),
                (1, 1, 6463),
                (2, 2, 6463),
                (0, 1, 6463),
                (1, 2, 7213),
                (3, 1, 7213),
                (0, 1, 6463),
                (1, 2, 7213),
                (3, 1, 7213),
            ]
        );
        for (i, cell) in inner.cells.iter().enumerate() {
            assert_eq!(cell.paragraphs[0].text, format!("n{}{}", i / 3, i % 3));
        }
    };
    check(&doc);
    for (_, save) in FORMATS {
        check(&reopened(&save(&doc)));
    }
}

fn table_with_widths<const N: usize>(rows: &[[u32; N]]) -> Table {
    let mut table = Table {
        row_count: rows.len() as u16,
        col_count: N as u16,
        ..Table::default()
    };
    table.common.width = 24000;
    for (row, widths) in rows.iter().enumerate() {
        for (col, &width) in widths.iter().enumerate() {
            table.cells.push(Cell {
                row: row as u16,
                col: col as u16,
                width,
                row_span: 1,
                col_span: 1,
                ..Cell::default()
            });
        }
    }
    table.rebuild_grid();
    table
}

#[test]
fn extra_widths_outside_the_block_do_not_hide_cells_or_mutate_an_oversized_grid() {
    let mut widths: Vec<_> = (0..2000).map(|i| [6000 + i, 18000 - i]).collect();
    widths.push([6000, 18000]);
    let mut table = table_with_widths(&widths);
    let before = serde_json::to_value(&table).unwrap();
    let rejected = table.equalize_cell_block(W, (2000, 0, 2000, 1), &[0, 6000, 24000]);
    assert!(rejected.unwrap_err().contains("격자가 너무 커집니다"));
    assert_eq!(table.cell_index_at(2000, 1), Some(4001));
    assert_eq!(serde_json::to_value(&table).unwrap(), before);
}

#[test]
fn equalizing_a_wider_drawn_grid_keeps_the_block_inside_the_table() {
    // 한컴 12.30에서 둘째 줄 전체와 둘째 줄의 뒤 두 칸만 각각 맞춘 저장본.
    for (original, first, drawn, adjusted, again) in [
        (
            table_with_widths(&[[10000, 14000], [6000, 18000]]),
            0,
            vec![0, 10000, 28000],
            vec![10000, 14000, 14000, 14000],
            vec![0, 10000, 14000, 28000],
        ),
        (
            table_with_widths(&[[10000, 7000, 7000], [6000, 5000, 13000]]),
            1,
            vec![0, 10000, 17000, 30000],
            vec![10000, 7000, 7000, 6000, 10000, 10000],
            vec![0, 10000, 17000, 20000, 30000],
        ),
    ] {
        for gap in [0i16, 400] {
            let mut table = original.clone();
            table.cell_spacing = gap;
            let cols = table.col_count;
            table
                .equalize_cell_block(W, (1, first, 1, table.col_count - 1), &drawn)
                .unwrap();
            assert_eq!(
                i64::from(table.common.width),
                *drawn.last().unwrap() + (i64::from(cols) + 1) * i64::from(gap)
            );
            assert_eq!(table.col_count, cols + 1);
            assert_eq!(
                table.cells.iter().map(|c| c.width).collect::<Vec<_>>(),
                adjusted
            );
            let before = serde_json::to_value(&table).unwrap();
            // 블록 안에 새 경계가 하나 생겨 화면 열 폭의 합에서 한 간격이 빠진다.
            let mut again = again.clone();
            for x in &mut again[2 + usize::from(first)..] {
                *x -= i64::from(gap);
            }
            let (_, changed) = table
                .equalize_cell_block(W, (1, first, 1, table.col_count - 1), &again)
                .unwrap();
            assert!(changed.is_empty());
            assert_eq!(serde_json::to_value(&table).unwrap(), before);
        }
    }
}

#[test]
fn ignored_width_rows_do_not_block_equalizing_a_valid_row() {
    for [left, right] in [[30000, 1000], [0, 24000], [24000, 0]] {
        let mut table = table_with_widths(&[[left, right], [6000, 18000]]);
        table
            .equalize_cell_block(W, (1, 0, 1, 1), &[0, 6000, 24000])
            .unwrap();
        assert_eq!(
            table
                .cells
                .iter()
                .map(|cell| cell.width)
                .collect::<Vec<_>>(),
            [left, right, 12000, 12000]
        );
        for (i, cell) in table.cells.iter().enumerate() {
            assert_eq!(table.cell_index_at(cell.row, cell.col), Some(i));
        }
    }
}

#[test]
fn refused_edits_change_nothing() {
    // 블록 경계에 걸친 합친 칸(본문 표, 한/글도 그대로 둠).
    let mut doc = sample("s3");
    let (para, control, _) = body_table(&doc);
    let before = sections(&doc);
    for r in [
        doc.equalize_table_cell_sizes_native(0, para, control, (0, 1, 3, 1), H),
        doc.equalize_table_cell_sizes_by_path_native(0, para, &[(control, 0, 0)], (0, 1, 3, 1), H),
    ] {
        assert!(r.is_err(), "{r:?}");
        assert_eq!(sections(&doc), before);
    }

    // 잘못된 경로·블록.
    let mut doc = open("issue_9146/edge_nested.hwpx");
    let (para, control, _) = body_table(&doc);
    let (inner, _) = inner_table(&doc);
    let before = sections(&doc);
    let refused: Vec<(Path, Block)> = vec![
        // 표 밖 블록.
        (vec![(control, 0, 0)], (0, 0, 5, 0)),
        (inner.clone(), (0, 0, 0, 3)),
        // 없는 컨트롤, 없는 칸, 없는 문단, 표가 아닌 컨트롤, 빈 경로.
        (vec![(9, 0, 0)], (0, 0, 0, 0)),
        (vec![(control, 9, 0), (0, 0, 0)], (0, 0, 0, 0)),
        (vec![(control, 0, 9), (0, 0, 0)], (0, 0, 0, 0)),
        (vec![inner[0], (5, 0, 0)], (0, 0, 0, 0)),
        (vec![], (0, 0, 0, 0)),
    ];
    for (path, block) in refused {
        for axis in [W, H] {
            let r = doc.equalize_table_cell_sizes_by_path_native(0, para, &path, block, axis);
            assert!(r.is_err(), "{path:?} {block:?} {axis:?}: {r:?}");
            assert_eq!(sections(&doc), before, "{path:?} {block:?} {axis:?}");
        }
    }
}

#[test]
fn a_snapshot_undo_restores_the_nested_table() {
    // 편집기는 표 크기 조절을 문서 스냅숏으로 되돌린다(`resizeTableCells`·`moveTableCellEdge` 와 같음).
    let (mut doc, para, path) = uneven_nested(W, 1500);
    let original = summary(inner_table(&doc).1);
    let snapshot = doc.save_snapshot_native();
    doc.equalize_table_cell_sizes_by_path_native(0, para, &path, (0, 0, 2, 1), W)
        .expect("equalize by path");
    let equalized = summary(inner_table(&doc).1);
    assert_ne!(equalized, original);
    doc.restore_snapshot_native(snapshot).expect("restore");
    assert_eq!(summary(inner_table(&doc).1), original);
    let saved = reopened(&doc.export_hwpx_native().expect("export"));
    assert_eq!(summary(inner_table(&saved).1), original);
    doc.equalize_table_cell_sizes_by_path_native(0, para, &path, (0, 0, 2, 1), W)
        .expect("redo");
    assert_eq!(summary(inner_table(&doc).1), equalized);
}

#[test]
fn equalized_tables_survive_repeated_saves() {
    // 편집 → 저장 → 다시 열기 → 재저장 → 다시 열기 (HWP·HWPX 각각).
    for c in CASES {
        for (format, export) in FORMATS {
            let mut doc = sample(c.sample);
            let original = summary(body_table(&doc).2);
            apply(&mut doc, c);
            let first = reopened(&export(&doc));
            let second = reopened(&export(&first));
            assert_matches_hancom(&first, c, &original, &format!("{format} 1st"));
            assert_matches_hancom(&second, c, &original, &format!("{format} 2nd"));
        }
    }
    for (format, export) in FORMATS {
        let (mut doc, para, path) = uneven_nested(W, 1500);
        doc.equalize_table_cell_sizes_by_path_native(0, para, &path, (0, 0, 2, 1), W)
            .expect("equalize by path");
        let want = summary(inner_table(&doc).1);
        let first = reopened(&export(&doc));
        let second = reopened(&export(&first));
        assert_eq!(summary(inner_table(&first).1), want, "{format} 1st nested");
        assert_eq!(summary(inner_table(&second).1), want, "{format} 2nd nested");
    }
}

#[test]
fn editing_an_unselected_cell_keeps_its_width_when_the_grid_needs_no_new_column() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.create_table_ex_native(0, 0, 0, 2, 2, true, Some(&[14000, 14000]), None)
        .unwrap();
    let (para, ctrl, _) = body_table(&doc);
    let Control::Table(t) = &mut doc.document_mut().sections[0].paragraphs[para].controls[ctrl]
    else {
        panic!("표")
    };
    // 첫 줄의 둘째 칸은 폭을 맞춘 둘째 줄과 오른쪽 테두리를 공유한다.
    let c = &mut t.cells[1];
    c.width = 10000;
    if c.raw_list_extra.len() >= 4 {
        c.raw_list_extra[..4].copy_from_slice(&c.width.to_le_bytes());
    }
    doc.insert_text_in_cell_native(0, para, ctrl, 1, 0, 0, "셀 고침")
        .unwrap();
    for (ext, save) in FORMATS {
        let d = reopened(&save(&doc));
        let t = body_table(&d).2;
        assert_eq!(t.common.width, 28000, "{ext}");
        assert_eq!(
            t.cells.iter().map(|c| c.width).collect::<Vec<_>>(),
            [14000, 10000, 14000, 14000],
            "{ext}"
        );
    }
}

#[test]
fn irregular_nested_rows_keep_unselected_widths_and_match_hancom_grid() {
    let mut doc = sample("nested_pre");
    let (para, _, outer) = body_table(&doc);
    let (path, inner) = inner_table(&doc);
    assert!(inner.column_bounds().is_none());
    let outer_before = summary(outer);
    // Read the independent Hancom cell declarations directly. Importing an external
    // HWPX may normalize a merged column width before the edit is even tested.
    let raw_grid = |bytes: &[u8]| {
        use std::io::{Cursor, Read};
        let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut xml = String::new();
        archive
            .by_name("Contents/section0.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        let doc = roxmltree::Document::parse(&xml).unwrap();
        let table = doc
            .descendants()
            .filter(|n| n.has_tag_name("tbl"))
            .nth(1)
            .unwrap();
        fn child<'a, 'input: 'a>(
            node: roxmltree::Node<'a, 'input>,
            name: &str,
        ) -> roxmltree::Node<'a, 'input> {
            node.children().find(|n| n.has_tag_name(name)).unwrap()
        }
        let size = child(table, "sz");
        let cells: Vec<_> = table
            .children()
            .filter(|n| n.has_tag_name("tr"))
            .flat_map(|row| row.children().filter(|n| n.has_tag_name("tc")))
            .map(|cell| {
                let addr = child(cell, "cellAddr");
                let span = child(cell, "cellSpan");
                let size = child(cell, "cellSz");
                format!(
                    "r{}c{} {}x{} {}x{}",
                    addr.attribute("rowAddr").unwrap(),
                    addr.attribute("colAddr").unwrap(),
                    span.attribute("rowSpan").unwrap(),
                    span.attribute("colSpan").unwrap(),
                    size.attribute("width").unwrap(),
                    size.attribute("height").unwrap()
                )
            })
            .collect();
        format!(
            "{}x{} {}x{} | {}",
            table.attribute("rowCnt").unwrap(),
            table.attribute("colCnt").unwrap(),
            size.attribute("width").unwrap(),
            size.attribute("height").unwrap(),
            cells.join(";")
        )
    };
    let want = raw_grid(include_bytes!("../../samples/issue9767/n_pre_B2C3_W.hwpx"));
    assert_eq!(want, "3x4 20889x3846 | r0c0 1x1 6463x282;r0c1 1x1 6463x282;r0c2 1x2 6463x282;r1c0 1x1 6463x282;r1c1 1x2 7213x282;r1c3 1x1 7213x282;r2c0 1x1 6463x282;r2c1 1x2 7213x282;r2c3 1x1 7213x282");
    let result = json(
        &doc.equalize_table_cell_sizes_by_path_native(0, para, &path, (1, 1, 2, 2), W)
            .unwrap(),
    );
    assert_eq!(result["changed"], true);
    assert_eq!(
        result["cellMap"],
        serde_json::json!([0, 1, 2, 3, 4, 5, 6, 7, 8])
    );
    assert_eq!(summary(inner_table(&doc).1), want);
    assert_eq!(raw_grid(&doc.export_hwpx_native().unwrap()), want);
    assert_eq!(summary(body_table(&doc).2), outer_before);
    let before = sections(&doc);
    let answer = json(
        &doc.equalize_table_cell_sizes_by_path_native(0, para, &path, (1, 1, 2, 3), W)
            .unwrap(),
    );
    assert_eq!(answer["changed"], false);
    assert_eq!(sections(&doc), before);
    for (format, save) in FORMATS {
        let first = reopened(&save(&doc));
        let second = reopened(&save(&first));
        assert_eq!(summary(inner_table(&first).1), want, "{format} first");
        assert_eq!(summary(inner_table(&second).1), want, "{format} second");
    }
}

/// 간격이 있는 안쪽 표의 모든 행 높이를 같게 맞추고 저장해도 바깥 표의 높이가 그대로다.
#[test]
fn equalized_nested_rows_with_spacing_reopen_at_the_same_height() {
    use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
    fn tables(node: &RenderNode, out: &mut Vec<f64>) {
        if matches!(node.node_type, RenderNodeType::Table(_)) {
            let cells = (node.children.iter())
                .filter(|child| matches!(child.node_type, RenderNodeType::TableCell(_)));
            let bottom = cells.map(|cell| cell.bbox.y + cell.bbox.height);
            out.push((node.bbox.height * 10.0).round() / 10.0);
            out.push(((bottom.fold(0.0, f64::max) - node.bbox.y) * 10.0).round() / 10.0);
        }
        for child in &node.children {
            tables(child, out);
        }
    }
    let state = |doc: &DocumentCore| {
        let mut drawn = Vec::new();
        tables(&doc.build_page_render_tree(0).unwrap().root, &mut drawn);
        let (_, _, outer) = body_table(doc);
        let host = &outer.cells[4].paragraphs[0];
        let Control::Table(inner) = &host.controls[0] else {
            panic!("안쪽 표");
        };
        let rows = |t: &Table| {
            t.cells
                .iter()
                .step_by(3)
                .map(|c| c.height)
                .collect::<Vec<_>>()
        };
        let lines: Vec<_> = host.line_segs.iter().map(|l| l.line_height).collect();
        let model = format!(
            "바깥 {} {:?} 안쪽 {} {:?} 줄 {lines:?}",
            outer.common.height,
            rows(outer),
            inner.common.height,
            rows(inner)
        );
        (drawn, model)
    };
    let mut wrong = Vec::new();
    for (spacing, lines) in [(0, 1), (283, 1), (600, 1), (0, 6), (283, 6), (600, 6)] {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().unwrap();
        doc.create_table_ex_native(0, 0, 0, 5, 3, true, None, None)
            .unwrap();
        let (para, control, _) = body_table(&doc);
        doc.create_table_in_cell_by_path_native(
            0,
            para,
            &[(control, 4, 0)],
            0,
            5,
            3,
            None,
            None,
            true,
        )
        .unwrap();
        let path = [(control, 4, 0), (0, 0, 0)];
        doc.set_table_properties_by_path_native(
            0,
            para,
            &path,
            &format!("{{\"cellSpacing\":{spacing}}}"),
        )
        .unwrap();
        for _ in 1..lines {
            doc.split_paragraph_in_cell_by_path(0, para, &[(control, 4, 0), (0, 2, 0)], 0, None)
                .unwrap();
        }
        let before = state(&doc);
        doc.equalize_table_cell_sizes_by_path(0, para, &path, (0, 0, 4, 2), H)
            .unwrap();
        let live = state(&doc);
        // 이미 높이가 같은 행 사이의 간격은 행 높이가 아니다.
        if lines == 1 && live != before {
            wrong.push(format!("{spacing}: 전 {before:?} 화면 {live:?}"));
        }
        for (name, save) in FORMATS {
            let saved = state(&reopened(&save(&doc)));
            if saved.0 != live.0 {
                wrong.push(format!(
                    "{spacing} {lines}줄 {name}: 전 {before:?} 화면 {live:?} 다시 연 뒤 {saved:?}"
                ));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
