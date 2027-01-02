//! 합치기로 셀이 시작하지 않게 된 행과 하나의 셀처럼 적용한 범위(cellzone)의 자리.
//! 한글 2024(13.0.0.4132, Windows)로 같은 편집을 하고 저장한 `tests/fixtures/cell_zones_hancom2024`의
//! 표와 우리 편집 결과를 견주고, 저장 전후가 HWP와 HWPX에서 같은지 본다. 절대 좌표는 고정하지 않는다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::table::Table;
use rhwp::serializer::hwpx::package_check::check_package;
use rhwp::serializer::hwpx::roundtrip::{
    diff_exported_hwpx_documents, hwpx_export_expected_document,
};

const RED: &str = r##"{"fillType":"solid","fillColor":"#cc3344"}"##;
const BLUE: &str = r##"{"fillType":"solid","fillColor":"#3344cc"}"##;
const LINE: &str = r##"{"borderLeft":{"type":1,"width":5,"color":"#118833"},"borderRight":{"type":1,"width":5,"color":"#118833"},"borderTop":{"type":1,"width":5,"color":"#118833"},"borderBottom":{"type":1,"width":5,"color":"#118833"}}"##;
const HP: &str = "http://www.hancom.co.kr/hwpml/2011/paragraph";

type Path = Vec<(usize, usize, usize)>;
/// (시작 행, 시작 열, 끝 행, 끝 열)
type Area = (u16, u16, u16, u16);

fn tables<'a>(paragraphs: &'a [Paragraph], out: &mut Vec<&'a Table>) {
    for control in paragraphs.iter().flat_map(|p| &p.controls) {
        if let Control::Table(table) = control {
            out.push(table);
            for cell in &table.cells {
                tables(&cell.paragraphs, out);
            }
        }
    }
}

/// 표마다 행·열 수, 칸의 자리·병합·크기, 범위의 자리와 실제 모양.
fn shape(core: &DocumentCore) -> String {
    let doc = core.document();
    let mut found = Vec::new();
    for section in &doc.sections {
        tables(&section.paragraphs, &mut found);
    }
    let mut out = String::new();
    for t in found {
        out += &format!("{}x{} {:?}\n", t.row_count, t.col_count, t.row_sizes);
        for c in &t.cells {
            out += &format!(
                "  칸 {:?}\n",
                (c.row, c.col, c.row_span, c.col_span, c.width, c.height)
            );
        }
        for z in &t.zones {
            let look = &doc.doc_info.border_fills[usize::from(z.border_fill_id) - 1];
            out += &format!(
                "  범위 {:?} {:?} {:?}\n",
                (z.start_row, z.start_col, z.end_row, z.end_col),
                look.borders,
                look.fill
            );
        }
    }
    out
}

fn new_table(rows: u16, cols: u16) -> (DocumentCore, usize, Path) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let made: serde_json::Value =
        serde_json::from_str(&core.create_table_native(0, 0, 0, rows, cols).unwrap()).unwrap();
    let para = made["paraIdx"].as_u64().unwrap() as usize;
    let control = made["controlIdx"].as_u64().unwrap() as usize;
    (core, para, vec![(control, 0, 0)])
}

fn table_in_cell(core: &mut DocumentCore, para: usize, cell: &Path, rows: u16, cols: u16) -> Path {
    let made: serde_json::Value = serde_json::from_str(
        &core
            .create_table_in_cell_by_path_native(0, para, cell, 0, rows, cols, None, None, true)
            .unwrap(),
    )
    .unwrap();
    (made["cellPath"].as_array().unwrap().iter())
        .map(|step| {
            let at = |key: &str| step[key].as_u64().unwrap() as usize;
            (at("controlIndex"), at("cellIndex"), at("cellParaIndex"))
        })
        .collect()
}

fn zone(core: &mut DocumentCore, para: usize, path: &Path, a: Area, look: &str) {
    core.set_cell_zone_properties_by_path_native(0, para, path, a.0, a.1, a.2, a.3, look)
        .unwrap();
}

fn merge(core: &mut DocumentCore, para: usize, path: &Path, a: Area) {
    core.merge_table_cells_by_path_native(0, para, path, a.0, a.1, a.2, a.3)
        .unwrap();
}

/// 한컴이 읽는 표준 XML: 모든 행에 셀이 있고 범위는 표 안의 행을 가리킨다.
/// 이전 판의 잘린 범위는 적힌 자리를 그대로 두므로 `zones_end_at_cells`를 끄고 본다.
fn assert_standard_rows(bytes: &[u8], label: &str, zones_end_at_cells: bool) {
    use std::io::Read;
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut xml = String::new();
    archive
        .by_name("Contents/section0.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    let xml = roxmltree::Document::parse(&xml).unwrap();
    for table in xml.descendants().filter(|n| n.has_tag_name((HP, "tbl"))) {
        let count: usize = table.attribute("rowCnt").unwrap().parse().unwrap();
        let rows: Vec<_> = table
            .children()
            .filter(|n| n.has_tag_name((HP, "tr")))
            .collect();
        assert_eq!(rows.len(), count, "{label}: 행 수");
        for (index, row) in rows.iter().enumerate() {
            assert!(
                row.children().any(|n| n.has_tag_name((HP, "tc"))),
                "{label}: {index}번째 행에 셀이 없다"
            );
        }
        let address = |node: roxmltree::Node, row: &str, col: &str| {
            [row, col].map(|name| node.attribute(name).unwrap().to_string())
        };
        let cells: Vec<_> = rows
            .iter()
            .flat_map(|row| row.children())
            .filter_map(|cell| cell.children().find(|n| n.has_tag_name((HP, "cellAddr"))))
            .map(|n| address(n, "rowAddr", "colAddr"))
            .collect();
        let zones = table
            .children()
            .find(|n| zones_end_at_cells && n.has_tag_name((HP, "cellzoneList")));
        for zone in zones.into_iter().flat_map(|n| n.children()) {
            assert!(
                cells.contains(&address(zone, "endRowAddr", "endColAddr")),
                "{label}: 범위의 끝 주소에 셀이 없다"
            );
        }
    }
}

/// 쪽 그림. 높이를 더하는 차례에 따라 끝자리가 1e-13쯤 달라지는 좌표는 소수 여섯 자리로 맞춘다.
fn page_picture(core: &DocumentCore) -> String {
    let svg = core.render_page_svg_native(0).unwrap();
    svg.split_inclusive(|c: char| !(c.is_ascii_digit() || c == '.'))
        .map(|part| {
            let digits = part.trim_end_matches(|c: char| !(c.is_ascii_digit() || c == '.'));
            match digits.parse::<f64>() {
                Ok(number) if digits.contains('.') => {
                    format!("{number:.6}{}", &part[digits.len()..])
                }
                _ => part.to_string(),
            }
        })
        .collect()
}

/// 저장하고 다시 여는 모든 경로에서 표가 같다.
fn assert_saves(core: &DocumentCore, label: &str) {
    assert_saves_with(core, label, true);
}

fn assert_saves_with(core: &DocumentCore, label: &str, zones_end_at_cells: bool) {
    let before = shape(core);
    let page = page_picture(core);
    let hwp = core
        .export_hwp_native()
        .unwrap_or_else(|e| panic!("{label}: HWP {e}"));
    let hwpx = core
        .export_hwpx_native()
        .unwrap_or_else(|e| panic!("{label}: HWPX {e}"));
    assert_eq!(shape(core), before, "{label}: 저장은 문서를 바꾸지 않는다");
    assert_standard_rows(&hwpx, label, zones_end_at_cells);
    let package = check_package(&hwpx, core.document());
    assert!(package.is_ok(), "{label}: {}", package.summary());

    let from_hwp = DocumentCore::from_bytes(&hwp).unwrap();
    let from_hwpx = DocumentCore::from_bytes(&hwpx).unwrap();
    let diff = diff_exported_hwpx_documents(
        &hwpx_export_expected_document(core.document()),
        from_hwpx.document(),
    );
    assert!(diff.is_empty(), "{label}: {diff:?}");
    let hwpx_of_hwp = from_hwp
        .export_hwpx_native()
        .unwrap_or_else(|e| panic!("{label}: HWP를 다시 연 뒤 HWPX {e}"));
    assert_standard_rows(&hwpx_of_hwp, label, zones_end_at_cells);
    let again = from_hwpx.export_hwpx_native().unwrap();
    let hwp_of_hwpx = from_hwpx.export_hwp_native().unwrap();
    for (name, saved) in [
        ("HWP", from_hwp),
        ("HWPX", from_hwpx),
        ("HWP→HWPX", DocumentCore::from_bytes(&hwpx_of_hwp).unwrap()),
        ("HWPX→HWPX", DocumentCore::from_bytes(&again).unwrap()),
        ("HWPX→HWP", DocumentCore::from_bytes(&hwp_of_hwpx).unwrap()),
    ] {
        assert_eq!(shape(&saved), before, "{label}: {name}");
        let drawn = page_picture(&saved);
        let changed: Vec<_> = (page.lines().zip(drawn.lines()))
            .filter(|(before, after)| before != after)
            .take(3)
            .collect();
        assert!(drawn == page, "{label}: {name} 쪽 그림 {changed:#?}");
    }
}

/// 한컴이 저장한 표본을 열어 (문서, 표가 든 문단, 표 경로)를 준다.
fn hancom(name: &str) -> (DocumentCore, usize, Path) {
    let core = open(&format!("{name}.hwpx"));
    let at = core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(para, p)| {
            let control = p
                .controls
                .iter()
                .position(|c| matches!(c, Control::Table(_)))?;
            Some((para, control))
        })
        .unwrap();
    (core, at.0, vec![(at.1, 0, 0)])
}

fn open(file: &str) -> DocumentCore {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/cell_zones_hancom2024")
        .join(file);
    DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap()
}

/// 표의 행·열 수, 칸의 (행, 열, 줄 수, 칸 수, 너비, 높이), 범위.
type Grid = ((u16, u16), Vec<(u16, u16, u16, u16, u32, u32)>, Vec<Area>);

fn grid(core: &DocumentCore) -> Grid {
    let mut found = Vec::new();
    tables(&core.document().sections[0].paragraphs, &mut found);
    let t = found[0];
    (
        (t.row_count, t.col_count),
        t.cells
            .iter()
            .map(|c| (c.row, c.col, c.row_span, c.col_span, c.width, c.height))
            .collect(),
        t.zones
            .iter()
            .map(|z| (z.start_row, z.start_col, z.end_row, z.end_col))
            .collect(),
    )
}

/// 칸의 크기를 뺀 격자.
fn spans(core: &DocumentCore) -> Grid {
    let (size, mut cells, zones) = grid(core);
    for cell in &mut cells {
        (cell.4, cell.5) = (0, 0);
    }
    (size, cells, zones)
}

#[test]
fn a_merge_removes_rows_and_zones_like_hancom() {
    for (before, area, after) in [
        // 첫 행만 칠한 표: 합치면 둘째 행과 범위가 사라진다.
        ("c1-0", (1, 0, 2, 1), "c1-m"),
        ("c2-0", (1, 0, 2, 1), "c2-m"),
        ("c3-0", (1, 0, 2, 1), "c3-m"),
        // 합친 칸과 같은 범위: 남고 끝은 합친 칸의 주소다.
        ("c5-wundo", (1, 0, 2, 1), "c1c-m"),
    ] {
        let (mut core, para, path) = hancom(before);
        let start = grid(&core);
        let undo = core.save_snapshot_native();
        merge(&mut core, para, &path, area);
        assert_eq!(grid(&core), grid(&hancom(after).0), "{before}→{after}");
        assert_saves(&core, after);

        let redo = core.save_snapshot_native();
        core.restore_snapshot_native(undo).unwrap();
        assert_eq!(grid(&core), start, "{before}: 되돌리기");
        core.restore_snapshot_native(redo).unwrap();
        assert_eq!(grid(&core), grid(&hancom(after).0), "{before}: 다시 실행");
    }
}

#[test]
fn a_zone_around_a_merged_cell_keeps_or_goes_like_hancom() {
    for (area, after) in [
        ((1, 0, 2, 1), "c6a-m"),
        ((2, 0, 3, 1), "c6b-m"),
        ((3, 0, 3, 1), "c6d-m"),
        ((3, 1, 4, 1), "c6e-m"),
    ] {
        let (mut core, para, path) = new_table(5, 2);
        zone(&mut core, para, &path, (1, 0, 3, 1), RED);
        merge(&mut core, para, &path, area);
        assert_eq!(spans(&core), spans(&hancom(after).0), "{after}");
        assert_saves(&core, after);
    }
}

/// 영역의 가장자리를 가로질러 합치면 행이 없어지지 않아도 영역이 없어지고, 영역 안에서 합치거나 영역의 행을 지우면
/// 남은 자리에 남는다.
#[test]
fn a_merge_across_the_edge_of_a_zone_drops_it_like_hancom() {
    let low = (2, 0, 3, 1);
    let cases: [(&str, Area, &[Area]); 7] = [
        ("zp-after", low, &[(1, 0, 2, 0), (1, 1, 2, 1), (1, 2, 2, 2)]),
        (
            "zq-after",
            (3, 0, 4, 1),
            &[(1, 0, 3, 0), (1, 1, 3, 1), (1, 2, 3, 2)],
        ),
        ("zw-after", low, &[(1, 0, 2, 2)]),
        ("zr1", low, &[(1, 0, 2, 0)]),
        ("zr2", low, &[(1, 0, 2, 0), (1, 1, 2, 1)]),
        ("zr3", low, &[(3, 0, 4, 0), (3, 1, 4, 1), (3, 2, 4, 2)]),
        (
            "zr4",
            (1, 0, 3, 1),
            &[(1, 0, 2, 0), (1, 1, 2, 1), (1, 2, 2, 2)],
        ),
    ];
    for (after, painted, merged) in cases {
        let (mut core, para, path) = new_table(5, 3);
        zone(&mut core, para, &path, painted, RED);
        for &area in merged {
            merge(&mut core, para, &path, area);
        }
        assert_eq!(spans(&core), spans(&hancom(after).0), "{after}");
        assert_saves(&core, after);
    }
    for (after, row) in [("zd1", 2), ("zd2", 3)] {
        let (mut core, para, path) = new_table(5, 3);
        zone(&mut core, para, &path, low, RED);
        core.delete_table_row_native(0, para, path[0].0, row)
            .unwrap();
        assert_eq!(spans(&core), spans(&hancom(after).0), "{after}");
        assert_saves(&core, after);
    }
}

#[test]
fn splitting_a_merged_cell_grows_a_surviving_zone_like_hancom() {
    for (before, after) in [("c1-0", "c5-split"), ("c5-wundo", "c5-wsplit")] {
        let (mut core, para, path) = hancom(before);
        merge(&mut core, para, &path, (1, 0, 2, 1));
        core.split_table_cell_into_by_path_native(0, para, &path, 1, 0, 2, 2, true, false)
            .unwrap();
        assert_eq!(spans(&core), spans(&hancom(after).0), "{after}");
        assert_saves(&core, after);
    }
}

#[test]
fn inserted_and_deleted_lines_move_zones_like_hancom() {
    // (줄인지, 지우는지, 기준 번호, 뒤에 넣는지)
    let cases = [
        ((true, false, 0, false), "c4-up-r0"),
        ((true, false, 1, false), "c4-up-r1"),
        ((true, false, 1, true), "c4-low-r1"),
        ((true, false, 3, true), "c4-low-r3"),
        ((true, true, 0, false), "c4-del-r0"),
        ((true, true, 1, false), "c4-del-r1"),
        ((true, true, 2, false), "c4-del-r2"),
        ((true, true, 3, false), "c4-del-r3"),
        ((false, false, 1, false), "c4-left-c1"),
        ((false, false, 1, true), "c4-right-c1"),
        ((false, false, 3, true), "c4-right-c3"),
        ((false, true, 1, false), "c4-del-c1"),
        ((false, true, 3, false), "c4-del-c3"),
    ];
    for ((row, delete, index, after), name) in cases {
        let (mut core, para, path) = hancom("c4-0");
        core.edit_table_lines_by_path(0, para, &path, row, delete, index, after)
            .unwrap();
        assert_eq!(grid(&core), grid(&hancom(name).0), "{name}");
        assert_saves(&core, name);
    }
    let (mut core, para, path) = new_table(4, 2);
    zone(&mut core, para, &path, (1, 0, 1, 1), RED);
    core.delete_table_row_native(0, para, path[0].0, 1).unwrap();
    assert_eq!(spans(&core), spans(&hancom("c4-one-del").0));
}

/// 칸을 지워 셀이 시작하지 않게 된 행은 한컴처럼 바로 없어지고, 표 높이는 그대로며, 되돌리면 돌아온다.
#[test]
fn deleting_a_column_removes_rows_left_without_cells_like_hancom() {
    for (before, column, after) in [("c5-0", 0, "c5-del-c0"), ("c6-0", 2, "c6-del-c2")] {
        let (mut core, para, path) = hancom(before);
        let original = grid(&core);
        let height = |core: &DocumentCore| {
            let mut found = Vec::new();
            tables(&core.document().sections[0].paragraphs, &mut found);
            found[0].common.height
        };
        let undo = core.save_snapshot_native();
        core.edit_table_lines_by_path(0, para, &path, false, true, column, false)
            .unwrap();
        let hancom = hancom(after).0;
        assert_eq!(grid(&core), grid(&hancom), "{after}");
        assert_eq!(height(&core), height(&hancom), "{after}");
        assert_saves(&core, after);
        core.restore_snapshot_native(undo).unwrap();
        assert_eq!(grid(&core), original, "{before}: 되돌리기");
    }
}

/// 세로로만 합쳐도 마지막 셀이 사라진 행을 지운다. 셀이 없는 열은 모든 행이 한 셀일 때만 하나로 줄인다.
#[test]
fn only_rows_that_lost_every_cell_are_removed() {
    let (mut core, para, path) = new_table(4, 2);
    let height = grid(&core).1[2].5;
    merge(&mut core, para, &path, (1, 0, 2, 0));
    assert_eq!(grid(&core).0, (4, 2), "옆 칸이 시작하는 행은 남는다");
    merge(&mut core, para, &path, (1, 1, 2, 1));
    let (size, cells, _) = grid(&core);
    assert_eq!(size, (3, 2));
    let merged: Vec<_> = cells.iter().filter(|c| c.0 == 1).collect();
    assert_eq!(merged.len(), 2);
    for cell in merged {
        assert_eq!((cell.2, cell.5), (1, height * 2), "합친 높이");
    }
    merge(&mut core, para, &path, (0, 0, 0, 1));
    merge(&mut core, para, &path, (1, 0, 1, 1));
    merge(&mut core, para, &path, (2, 0, 2, 1));
    assert_eq!(grid(&core).0, (3, 1), "한컴처럼 한 칸짜리 표가 된다");
    assert_saves(&core, "한 칸짜리 표");
    let (mut core, para, path) = new_table(2, 3);
    merge(&mut core, para, &path, (0, 0, 0, 1));
    merge(&mut core, para, &path, (1, 0, 1, 1));
    assert_eq!(grid(&core).0, (2, 2), "셀이 없는 열도 지운다");
    assert_saves(&core, "지운 열");
}

/// 한글 2024(2027-01-02): 너비 3000, 567, 567, 3000인 네 칸의 가운데 두 칸을 모든 줄에서 합치면 세 칸이 되고 표 너비는
/// 그대로다. 한 줄이라도 합치지 않으면 네 칸이다.
#[test]
fn a_column_left_without_cells_goes_like_hancom() {
    for nested in [false, true] {
        let (mut core, para, mut path) = new_table(if nested { 1 } else { 3 }, 4);
        if nested {
            path = table_in_cell(&mut core, para, &path, 3, 4);
        }
        let last = path.len() - 1;
        let inner = |core: &DocumentCore| {
            let mut found = Vec::new();
            tables(&core.document().sections[0].paragraphs, &mut found);
            let t = found[last];
            let cells: Vec<_> = (t.cells.iter())
                .map(|c| (c.row, c.col, c.row_span, c.col_span, c.width))
                .collect();
            let zones: Vec<_> = (t.zones.iter())
                .map(|z| (z.start_row, z.start_col, z.end_row, z.end_col))
                .collect();
            ((t.row_count, t.col_count), cells, zones, t.common.width)
        };
        let widths = [3000, 567, 567, 3000];
        let updates: Vec<_> = (inner(&core).1.iter().enumerate())
            .map(|(index, cell)| {
                let delta = widths[index % 4] - cell.4 as i32;
                serde_json::json!({ "cellIdx": index, "widthDelta": delta })
            })
            .collect();
        let updates = serde_json::json!(updates).to_string();
        core.resize_table_cells_by_cell_path_native(0, para, &path, &updates)
            .unwrap();
        for (cell, text) in [(3, "5"), (7, "6")] {
            path[last].1 = cell;
            core.insert_text_in_cell_by_path(0, para, &path, 0, text)
                .unwrap();
        }
        path[last].1 = 11;
        core.set_table_cell_formula_by_path(0, para, &path, None, "=SUM(A1:D2)", "%g")
            .unwrap();
        path[last].1 = 0;
        zone(&mut core, para, &path, (0, 3, 2, 3), RED);
        zone(&mut core, para, &path, (0, 0, 2, 2), BLUE);
        let before = (core.save_snapshot_native(), shape(&core));
        let width = inner(&core).3;

        merge(&mut core, para, &path, (0, 1, 0, 2));
        merge(&mut core, para, &path, (1, 1, 1, 2));
        assert_eq!(inner(&core).0, (3, 4), "{nested}");
        merge(&mut core, para, &path, (2, 1, 2, 2));
        let cells = (0..3)
            .flat_map(|row| [(row, 0, 3000), (row, 1, 1134), (row, 2, 3000)])
            .map(|(row, col, width)| (row, col, 1, 1, width))
            .collect::<Vec<_>>();
        let zones = vec![(0, 2, 2, 2), (0, 0, 2, 1)];
        assert_eq!(inner(&core), ((3, 3), cells, zones, width), "{nested}");
        for bytes in [core.export_hwp_native(), core.export_hwpx_native()] {
            let reopened = DocumentCore::from_bytes(&bytes.unwrap()).unwrap();
            assert_eq!(shape(&reopened), shape(&core), "{nested}: 다시 열기");
        }
        // 계산식의 글은 줄을 지울 때처럼 그대로다. 남은 칸만 더한다.
        core.recalculate_table_formulas_by_path(0, para, &path, true)
            .unwrap();
        let mut found = Vec::new();
        tables(&core.document().sections[0].paragraphs, &mut found);
        assert_eq!(found[last].cells[8].paragraphs[0].text, "11", "{nested}");

        core.restore_snapshot_native(before.0).unwrap();
        assert_eq!(shape(&core), before.1, "{nested}: 되돌리기");
    }
}

/// 한 줄짜리 셀이 없는 행도 합친 높이에서 빠지지 않는다.
#[test]
fn merging_staggered_cells_keeps_their_height() {
    let (mut core, para, path) = new_table(4, 2);
    let height = grid(&core).1[0].5;
    merge(&mut core, para, &path, (0, 0, 1, 0));
    merge(&mut core, para, &path, (2, 0, 3, 0));
    merge(&mut core, para, &path, (1, 1, 2, 1));
    merge(&mut core, para, &path, (0, 0, 3, 1));
    let (size, cells, _) = grid(&core);
    assert_eq!((size, cells.len()), ((1, 1), 1));
    assert_eq!(cells[0].5, height * 4);
}

#[test]
fn nested_and_repeated_header_tables_merge_the_same_way() {
    let (mut core, para, outer) = new_table(3, 2);
    let inner = table_in_cell(&mut core, para, &outer, 3, 2);
    for path in [&inner, &outer] {
        zone(&mut core, para, path, (1, 0, 2, 1), RED);
        merge(&mut core, para, path, (1, 0, 2, 1));
    }
    let mut found = Vec::new();
    tables(&core.document().sections[0].paragraphs, &mut found);
    for table in found {
        assert_eq!((table.row_count, table.cells.len()), (2, 3));
        let zone = &table.zones[0];
        assert_eq!(
            (zone.start_row, zone.start_col, zone.end_row, zone.end_col),
            (1, 0, 1, 0)
        );
    }
    assert_saves(&core, "칸 안의 표");

    // 제목 줄 둘을 합치면 제목 줄 하나가 쪽마다 되풀이된다.
    let (mut core, para, path) = new_table(80, 2);
    for cell in 0..4 {
        core.set_cell_properties_by_path_native(0, para, &path, cell, r#"{"isHeader":true}"#)
            .unwrap();
    }
    core.set_table_properties_native(0, para, path[0].0, r#"{"repeatHeader":true}"#)
        .unwrap();
    assert!(core.page_count() > 1);
    merge(&mut core, para, &path, (0, 0, 1, 1));
    let mut found = Vec::new();
    tables(&core.document().sections[0].paragraphs, &mut found);
    assert_eq!(found[0].row_count, 79);
    assert_eq!(found[0].leading_header_rows(), vec![0]);
    assert!(core.page_count() > 1);
    assert_saves(&core, "제목 줄");
}

/// 합친 칸을 끝으로 하는 범위는 고른 블록과 같은 자리로 읽히고, 같은 자리에 다시 주면 바뀐다.
#[test]
fn a_zone_ending_at_a_merged_cell_is_found_by_the_selected_block() {
    let (mut core, para, path) = new_table(5, 2);
    zone(&mut core, para, &path, (1, 0, 3, 1), RED);
    merge(&mut core, para, &path, (2, 0, 3, 1));
    assert_eq!(grid(&core).2, [(1, 0, 2, 0)]);
    let read = |core: &DocumentCore| -> serde_json::Value {
        serde_json::from_str(
            &core
                .get_table_properties_native(0, para, path[0].0)
                .unwrap(),
        )
        .unwrap()
    };
    let zones = read(&core)["cellZones"].clone();
    assert_eq!(zones[0]["endRow"], 2);
    assert_eq!(zones[0]["endCol"], 1);
    // 끝 칸보다 오른쪽에서 시작하는 셀도 범위의 모양으로 읽힌다.
    let cell: serde_json::Value = serde_json::from_str(
        &core
            .get_cell_properties_by_cell_path_native(0, para, &path, 3)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(cell["borderFillId"], zones[0]["borderFillId"]);
    zone(&mut core, para, &path, (1, 0, 2, 1), BLUE);
    assert_eq!(grid(&core).2, [(1, 0, 2, 0)]);
    assert_ne!(
        read(&core)["cellZones"][0]["borderFillId"],
        zones[0]["borderFillId"]
    );
}

/// 이미 셀이 없는 행이나 셀이 아닌 끝 주소를 가진 문서도 저장하면 한컴이 읽는 표가 된다.
#[test]
fn documents_that_already_have_empty_rows_are_saved_without_them() {
    fn first_table(core: &mut DocumentCore, para: usize, control: usize) -> &mut Table {
        match &mut core.document_mut().sections[0].paragraphs[para].controls[control] {
            Control::Table(table) => table,
            _ => panic!("표가 아니다"),
        }
    }
    let (mut core, para, path) = new_table(6, 3);
    core.insert_text_in_cell_native(0, para, path[0].0, 5, 0, 0, "합친 칸")
        .unwrap();
    let table = first_table(&mut core, para, path[0].0);
    let height = table.cells[0].height;
    table.merge_cells(1, 0, 3, 2).unwrap();
    // 앞 버전이 남긴 모양: 셀이 없는 행에서 끝나거나 시작하고 끝 주소에 셀이 없다.
    let fill = table.cells[0].border_fill_id;
    for (start_row, end_row) in [(1, 1), (0, 2), (2, 4)] {
        table.zones.push(rhwp::model::table::TableZone {
            start_row,
            start_col: 0,
            end_row,
            end_col: 2,
            border_fill_id: fill,
        });
    }
    let live = shape(&core);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let saved = DocumentCore::from_bytes(&bytes).unwrap();
        let (size, cells, zones) = grid(&saved);
        assert_eq!(size, (4, 3));
        let merged = cells.iter().find(|c| c.0 == 1).unwrap();
        assert_eq!((merged.2, merged.3, merged.5), (1, 3, height * 3));
        // 지운 행에서 끝나던 두 범위는 합친 셀 전체로 번지고, 셀이 없는 행에서 시작한 범위는 한글 2024도 지우므로 없앤다.
        assert_eq!(zones, []);
        let mut found = Vec::new();
        tables(&saved.document().sections[0].paragraphs, &mut found);
        let text: String = (found[0].cells[3].paragraphs.iter())
            .map(|p| p.text.as_str())
            .collect();
        assert_eq!(text, "합친 칸");
        assert_saves(&saved, "정리한 문서");
    }
    assert_eq!(shape(&core), live, "저장은 문서를 바꾸지 않는다");
    let saved = core.export_hwpx_native().unwrap();
    let diff = diff_exported_hwpx_documents(
        &hwpx_export_expected_document(core.document()),
        DocumentCore::from_bytes(&saved).unwrap().document(),
    );
    assert!(diff.is_empty(), "{diff:?}");
}

/// 앞 버전이 저장한 HWP를 열면 셀이 없는 행을 지우고, 고치지 않고 다시 저장해도 남지 않는다.
#[test]
fn an_unedited_hwp_with_an_empty_row_is_not_copied_as_is() {
    let core = open("row-without-cells.hwp");
    let (size, cells, zones) = grid(&core);
    // 범위는 합친 셀의 위 줄에서 끝났다. 그 줄 경계가 없어지므로 한글 2024가 이 파일을 열 때처럼 범위도 없앤다.
    assert_eq!((size, cells.len(), zones), ((2, 2), 3, vec![]));
    assert_saves(&core, "앞 버전 HWP");
}

/// 행·열을 바꾸면 셀이 없던 열이 행이 된다. 그 행도 남기지 않는다.
#[test]
fn transposing_does_not_leave_rows_without_cells() {
    let (core, ..) = new_table(2, 3);
    let mut found = Vec::new();
    tables(&core.document().sections[0].paragraphs, &mut found);
    let mut table = found[0].clone();
    // 편집 명령은 셀이 없어진 열을 지우므로 모델에서 합쳐 그런 열을 남긴다.
    for row in 0..2 {
        table.merge_cells(row, 0, row, 1).unwrap();
    }
    assert_eq!((table.row_count, table.col_count), (2, 3));
    table.transpose_table_in_place().unwrap();
    assert_eq!((table.row_count, table.col_count), (2, 2));
    assert!(table.cells.iter().all(|cell| cell.row_span == 1));
}

/// 여러 곳을 합친 셀 블록을 끼워 넣어도 원래 셀은 그대로이고, 결과의 행 수는 실제로 들어간 줄이다.
#[test]
fn pasting_a_block_with_several_merges_keeps_the_other_cells() {
    // (붙일 표의 행·열, 붙일 자리, 방식, 블록이 들어가는 행)
    for (cols, target_rows, row, mode, start) in [
        (2u16, 4u16, 0u16, "down", 1u16),
        (2, 4, 3, "up", 3),
        (1, 3, 2, "down", 3),
    ] {
        let label = format!("{cols}열 {mode}");
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.create_table_native(0, 0, 0, 7, 3).unwrap();
        core.create_table_native(0, 0, 0, target_rows, cols)
            .unwrap();
        let place = |core: &DocumentCore, rows: u16| {
            let paragraphs = core.document().sections[0].paragraphs.iter().enumerate();
            paragraphs
                .flat_map(|(at, p)| p.controls.iter().enumerate().map(move |(c, x)| (at, c, x)))
                .find_map(|(at, c, control)| match control {
                    Control::Table(table) if table.row_count == rows => Some((at, c)),
                    _ => None,
                })
                .unwrap()
        };
        let (source, target) = (place(&core, 7), place(&core, target_rows));
        let (from, to) = (vec![(source.1, 0, 0)], vec![(target.1, 0, 0)]);
        for index in 0..usize::from(target_rows * cols) {
            core.insert_text_in_cell_native(
                0,
                target.0,
                target.1,
                index,
                0,
                0,
                &format!("T{index}"),
            )
            .unwrap();
        }
        // 셋째 열의 셀이 남아 원본의 행은 지워지지 않는다.
        for top in [0, 2, 4] {
            for col in 0..cols {
                merge(&mut core, source.0, &from, (top, col, top + 1, col));
            }
        }
        core.copy_table_cells_by_path(0, source.0, &from, (0, 0, 5, cols - 1))
            .unwrap();
        let undo = core.save_snapshot_native();
        let pasted: serde_json::Value = serde_json::from_str(
            &core
                .paste_table_cells_by_path(0, target.0, &to, row, 0, mode)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            ["rowCount", "startRow", "rows"].map(|key| pasted[key].as_u64().unwrap()),
            [u64::from(target_rows) + 3, u64::from(start), 3],
            "{label}: {pasted}"
        );
        let Control::Table(table) =
            &core.document().sections[0].paragraphs[target.0].controls[target.1]
        else {
            panic!("표가 아니다");
        };
        assert_eq!(table.row_count, target_rows + 3, "{label}");
        let mut kept: Vec<_> = (table.cells.iter())
            .filter(|c| !(start..start + 3).contains(&c.row))
            .map(|c| (c.row, c.col, c.row_span, c.paragraphs[0].text.clone()))
            .collect();
        kept.sort();
        let want: Vec<_> = (0..target_rows * cols)
            .map(|i| {
                let row = i / cols;
                (
                    row + if row < start { 0 } else { 3 },
                    i % cols,
                    1,
                    format!("T{i}"),
                )
            })
            .collect();
        assert_eq!(kept, want, "{label}");
        core.restore_snapshot_native(undo).unwrap();
        assert_eq!(place(&core, target_rows), target, "{label}: 되돌리기");
    }
}

/// 가로로 여러 곳을 합친 블록도 같다. 줄마다 합친 칸은 지워지고, 결과의 열 수는 실제로 들어간 칸이다.
#[test]
fn pasting_a_block_with_several_column_merges_keeps_the_other_cells() {
    for (col, mode, start) in [(0u16, "right", 1u16), (2, "left", 2)] {
        let (mut core, para, from) = new_table(3, 7);
        // 셋째 줄의 셀이 남아 원본의 열은 지워지지 않는다.
        for row in 0..2 {
            for left in [0, 2, 4] {
                merge(&mut core, para, &from, (row, left, row, left + 1));
            }
        }
        core.copy_table_cells_by_path(0, para, &from, (0, 0, 1, 5))
            .unwrap();
        // 줄마다 세 칸을 합쳐 셀이 15개다. 마지막 셀에 붙일 표를 넣는다.
        let to = table_in_cell(&mut core, para, &vec![(from[0].0, 14, 0)], 2, 3);
        let last = to.len() - 1;
        for index in 0..6 {
            let mut cell = to.clone();
            cell[last].1 = index;
            core.insert_text_in_cell_by_path(0, para, &cell, 0, &format!("T{index}"))
                .unwrap();
        }
        let pasted: serde_json::Value = serde_json::from_str(
            &core
                .paste_table_cells_by_path(0, para, &to, 0, col, mode)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(
            ["rowCount", "colCount", "startCol", "rows", "cols"]
                .map(|key| pasted[key].as_u64().unwrap()),
            [2, 6, u64::from(start), 2, 3],
            "{mode}: {pasted}"
        );
        let mut found = Vec::new();
        tables(&core.document().sections[0].paragraphs, &mut found);
        let kept: Vec<_> = (found[last].cells.iter())
            .filter(|c| !(start..start + 3).contains(&c.col))
            .map(|c| (c.row, c.col, c.col_span, c.paragraphs[0].text.clone()))
            .collect();
        let want: Vec<_> = (0..6u16)
            .map(|i| {
                let col = i % 3;
                let moved = if col < start { 0 } else { 3 };
                (i / 3, col + moved, 1, format!("T{i}"))
            })
            .collect();
        assert_eq!(kept, want, "{mode}");
    }
}

/// 세 줄을 합친 칸 하나를 복사해 표 밖에 붙이면 셀이 없는 두 줄은 처음부터 들어가지 않는다.
#[test]
fn a_copied_merged_cell_becomes_a_one_row_table() {
    let (mut core, para, path) = new_table(3, 2);
    merge(&mut core, para, &path, (0, 0, 2, 0));
    let height = grid(&core).1[0].5;
    core.copy_table_cells_by_path(0, para, &path, (0, 0, 2, 0))
        .unwrap();
    let last = core.document().sections[0].paragraphs.len() - 1;
    let undo = core.save_snapshot_native();
    let before = shape(&core);
    core.paste_internal_native(0, last, 0).unwrap();
    let mut found = Vec::new();
    tables(&core.document().sections[0].paragraphs, &mut found);
    let pasted = found.last().unwrap();
    assert_eq!(found.len(), 2);
    assert_eq!(
        (pasted.row_count, pasted.col_count, pasted.cells.len()),
        (1, 1, 1)
    );
    assert_eq!(
        (pasted.cells[0].row_span, pasted.cells[0].height),
        (1, height)
    );
    assert_saves(&core, "붙인 표");
    core.restore_snapshot_native(undo).unwrap();
    assert_eq!(shape(&core), before, "되돌리기");
}

/// 행·열을 바꿔 붙인 결과의 행 수는 셀이 없는 행을 지우고 남은 줄이다.
#[test]
fn a_transposed_paste_reports_the_rows_it_left() {
    let (mut core, para, path) = new_table(5, 3);
    for row in 0..2 {
        merge(&mut core, para, &path, (row, 0, row, 1));
    }
    core.copy_table_cells_transposed_by_path(0, para, &path, (0, 0, 1, 2))
        .unwrap();
    let whole = core.save_snapshot_native();
    let new = core
        .paste_table_cells_transposed_as_new_table_native(0, 0, 0)
        .unwrap();
    let new: serde_json::Value = serde_json::from_str(&new).unwrap();
    assert_eq!(
        (&new["targetRows"], &new["targetCols"]),
        (&2.into(), &2.into()),
        "{new}"
    );
    core.restore_snapshot_native(whole).unwrap();
    core.edit_table_lines_by_path(0, para, &path, false, true, 2, false)
        .unwrap();
    assert_eq!(grid(&core).0, (5, 2));
    let pasted = core
        .paste_table_cells_transposed_by_path(0, para, &path, 2, 0)
        .unwrap();
    let pasted: serde_json::Value = serde_json::from_str(&pasted).unwrap();
    assert_eq!(
        (&pasted["targetRows"], grid(&core).0),
        (&2.into(), (4, 2)),
        "{pasted}"
    );
}

/// 셀이 없는 행이 있던 문서를 저장하고 다시 열어도 계산식은 같은 셀을 읽는다.
#[test]
fn formulas_read_the_same_cells_after_empty_rows_are_dropped() {
    let (mut core, para, path) = new_table(7, 3);
    let control = path[0].0;
    for (index, text) in [
        (0, "1"),
        (1, "2"),
        (2, "3"),
        (9, "10"),
        (10, "20"),
        (11, "30"),
    ] {
        core.insert_text_in_cell_native(0, para, control, index, 0, 0, text)
            .unwrap();
    }
    let formulas = [
        (16, "=A4+B4", "=A3+B3"),
        (17, "=SUM(A4:C4)", "=SUM(A3:C3)"),
        (18, "=SUM(A1:C5)", "=SUM(A1:C4)"),
        (19, "=A3+B4", "=A65536+B3"),
    ];
    for (index, formula, _) in &formulas {
        core.set_table_cell_formula(0, para, control, *index, formula, "%g,")
            .unwrap();
    }
    // 앞 버전이 남긴 모양: 둘째 줄을 셋째 줄까지 합쳐 셋째 줄에는 셀이 없다.
    match &mut core.document_mut().sections[0].paragraphs[para].controls[control] {
        Control::Table(table) => {
            table.merge_cells(1, 0, 2, 2).unwrap();
        }
        _ => unreachable!(),
    }
    let values = |core: &DocumentCore| -> Vec<String> {
        let mut found = Vec::new();
        tables(&core.document().sections[0].paragraphs, &mut found);
        let cells = found[0].cells.iter().rev().take(5).rev();
        cells.map(|cell| cell.paragraphs[0].text.clone()).collect()
    };
    core.recalculate_table_formulas(0, para, control, true)
        .unwrap();
    let before = values(&core);
    assert_eq!(before, ["30", "60", "66", "잘못된 계산식", ""]);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let mut saved = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(grid(&saved).0, (6, 3));
        let mut found = Vec::new();
        tables(&saved.document().sections[0].paragraphs, &mut found);
        let commands: Vec<String> = (found[0].cells.iter())
            .flat_map(|cell| &cell.paragraphs)
            .flat_map(|p| &p.controls)
            .filter_map(|control| match control {
                Control::Field(field) => Some(field.command.clone()),
                _ => None,
            })
            .collect();
        for (command, (_, _, want)) in commands.iter().zip(&formulas) {
            assert!(command.starts_with(&format!("{want}?")), "{command}");
        }
        assert_eq!(commands.len(), 4);
        saved
            .recalculate_table_formulas(0, para, control, true)
            .unwrap();
        assert_eq!(values(&saved), before);
    }
}

/// 이전 판(7d1355720a)은 셀이 없는 행을 본문에서 빼고 편집하던 행 번호를 따로 적어 HWPX를 저장했다. 그 파일을 열면
/// 행은 빠진 채로, PDF에서 가져온 테두리 그림은 셀의 테두리로 남아 ‘없음’으로 바꾸면 사라진다.
#[test]
fn files_with_the_old_row_record_keep_imported_borders_editable() {
    const RECORD: &str = "META-INF/rhwp-table-row-grids.json";
    const NONE: &str = r##"{"borderLeft":{"type":0,"width":0,"color":"#000000"},"borderRight":{"type":0,"width":0,"color":"#000000"},"borderTop":{"type":0,"width":0,"color":"#000000"},"borderBottom":{"type":0,"width":0,"color":"#000000"}}"##;
    let read = |name: &str| {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/table_row_records")
            .join(name);
        std::fs::read(path).unwrap()
    };
    let has_record = |bytes: &[u8]| {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
        let found = archive.by_name(RECORD).is_ok();
        found
    };
    let owned_in = |cell: &rhwp::model::table::Cell| {
        (cell.paragraphs.iter().flat_map(|p| &p.controls))
            .filter(|control| match control {
                Control::Shape(shape) => shape.common().cell_border_paint.is_some(),
                Control::Picture(picture) => picture.common.cell_border_paint.is_some(),
                _ => false,
            })
            .count()
    };
    // 셀 밖에 그린 바깥 변까지 센 소유 기록의 수.
    let owned = |core: &DocumentCore| {
        rhwp::model::border_paint::encode(core.document())
            .unwrap()
            .map_or(0, |b| u32::from_le_bytes(b[8..12].try_into().unwrap()))
    };
    let state = |core: &DocumentCore| {
        let mut found = Vec::new();
        tables(&core.document().sections[0].paragraphs, &mut found);
        let last = *found.last().unwrap();
        let cells: Vec<_> = last.cells.iter().map(owned_in).collect();
        ((last.row_count, last.col_count), cells, owned(core))
    };
    for (name, size, cells, count) in [
        ("rowspan-merge.hwpx", (1, 2), vec![0, 0], 1),
        ("retained-merge.hwpx", (1, 2), vec![4, 4], 14),
        ("retained-delcol.hwpx", (1, 1), vec![4], 8),
        ("nested-dash-image.hwpx", (1, 2), vec![6, 6], 32),
    ] {
        let bytes = read(name);
        assert!(has_record(&bytes), "{name}");
        let mut core = DocumentCore::from_bytes(&bytes).unwrap();
        let want = (size, cells, count);
        assert_eq!(state(&core), want, "{name}: 열기");
        let saved = core.export_hwpx_native().unwrap();
        assert!(!has_record(&saved), "{name}: 기록을 다시 쓰지 않는다");
        let hwp = core.export_hwp_with_adapter_snapshot().unwrap();
        for bytes in [&saved, &hwp] {
            let again = DocumentCore::from_bytes(bytes).unwrap();
            assert_eq!(state(&again), want, "{name}: 다시 열기");
        }
        // 칸 안 표의 바깥 변은 이전 판도 바꾸지 못한다(표 밖 조각의 소유를 모른다). 소유가 이어지는 것까지만 본다.
        if want.1[0] == 0 || name.starts_with("nested") {
            continue;
        }
        let body = &core.document().sections[0].paragraphs;
        let (para, control) = (body.iter().enumerate())
            .find_map(|(at, p)| {
                let table = |c: &Control| matches!(c, Control::Table(_));
                p.controls.iter().position(table).map(|c| (at, c))
            })
            .unwrap();
        core.set_cell_properties_by_cell_path_native(0, para, &[(control, 0, 0)], 0, NONE)
            .unwrap();
        let hwpx = core.export_hwpx_native().unwrap();
        let hwp = core.export_hwp_with_adapter_snapshot().unwrap();
        assert_eq!(state(&core).1[0], 0, "{name}: 테두리 없음");
        for bytes in [hwpx, hwp] {
            let again = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(state(&again), state(&core), "{name}: 테두리를 없앤 뒤 저장");
        }
    }

    // 계산식은 편집하던 행 번호로 적혀 있다.
    let mut core = DocumentCore::from_bytes(&read("formulas.hwpx")).unwrap();
    let formulas = |core: &DocumentCore| -> Vec<(String, String)> {
        let mut found = Vec::new();
        tables(&core.document().sections[0].paragraphs, &mut found);
        (found[0].cells.iter())
            .flat_map(|cell| &cell.paragraphs)
            .flat_map(|p| p.controls.iter().map(move |control| (control, &p.text)))
            .filter_map(|(control, text)| match control {
                Control::Field(field) => {
                    let formula = field.command.split_once("??").unwrap().0;
                    Some((formula.to_string(), text.clone()))
                }
                _ => None,
            })
            .collect()
    };
    let mut want = [
        ("=A3+B3", "30"),
        ("=SUM(A3:C3)", "60"),
        ("=SUM(A1:C4)", "66"),
        ("=A65536+B3", "20"),
        ("=SUM(A2:B3)", "30"),
    ]
    .map(|(formula, text)| (formula.to_string(), text.to_string()));
    assert_eq!(grid(&core).0, (6, 3));
    assert_eq!(formulas(&core), want);
    let (para, control) = (core.document().sections[0].paragraphs.iter().enumerate())
        .find_map(|(para, p)| {
            let control = p
                .controls
                .iter()
                .position(|c| matches!(c, Control::Table(_)))?;
            Some((para, control))
        })
        .unwrap();
    core.recalculate_table_formulas(0, para, control, true)
        .unwrap();
    want[3].1 = "잘못된 계산식".to_string();
    assert_eq!(formulas(&core), want, "다시 계산");
}

fn old_file(name: &str) -> (DocumentCore, usize, usize) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/table_row_records")
        .join(name);
    let core = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    let at = (core.document().sections[0].paragraphs.iter().enumerate())
        .find_map(|(para, p)| {
            let table = |c: &Control| matches!(c, Control::Table(_));
            p.controls.iter().position(table).map(|c| (para, c))
        })
        .unwrap();
    (core, at.0, at.1)
}

/// 이전 판의 HWP에는 앞 두 줄을 합친 셀 하나 때문에 셀이 없는 줄이 있다. 그 줄과 상관없는 편집을 해도 계산식은
/// 같은 셀을 읽고, 가려진 A2를 하나로 가리킨 식은 그 줄을 지워도 한글 2024처럼 오류다.
#[test]
fn formulas_of_an_old_hwp_survive_unrelated_edits() {
    let formulas = |core: &DocumentCore| {
        let mut found = Vec::new();
        tables(&core.document().sections[0].paragraphs, &mut found);
        (found[0].cells.iter())
            .flat_map(|cell| &cell.paragraphs)
            .flat_map(|p| p.controls.iter().map(move |control| (control, &p.text)))
            .filter_map(|(control, text)| match control {
                Control::Field(field) => {
                    let formula = field.command.split_once("??").unwrap().0;
                    Some((formula.to_string(), text.clone()))
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let want = [
        ("=MIN(A65536,A4)+COUNT(A65536:C65536,B4)", "잘못된 계산식"),
        ("=MAX(A65536)", "잘못된 계산식"),
        ("=A4+B4", "30"),
        ("=PRODUCT(A65536,B4)", "잘못된 계산식"),
    ]
    .map(|(formula, text)| (formula.to_string(), text.to_string()));
    type Edit = fn(&mut DocumentCore, usize, usize);
    let edits: [(&str, Edit); 5] = [
        ("그대로", |_, _, _| {}),
        ("칸 지우기", |core, para, control| {
            core.delete_table_column_native(0, para, control, 2)
                .unwrap();
        }),
        ("아래 줄 합치기", |core, para, control| {
            merge(core, para, &vec![(control, 0, 0)], (1, 0, 1, 2));
        }),
        ("HWP로 저장", |core, _, _| {
            *core = DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
        }),
        ("HWPX로 저장", |core, _, _| {
            *core = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
        }),
    ];
    for (name, edit) in edits {
        let (mut core, para, control) = old_file("old-empty-row-formulas.hwp");
        assert_eq!(grid(&core).0, (6, 3), "{name}");
        edit(&mut core, para, control);
        assert_eq!(grid(&core).0 .0, 6, "{name}");
        core.recalculate_table_formulas(0, para, control, true)
            .unwrap();
        assert_eq!(formulas(&core), want, "{name}");
    }
    // 아래에 줄을 더하고 써도 셀이 없어진 주소는 되살아나지 않는다.
    let (mut core, para, control) = old_file("old-empty-row-formulas.hwp");
    for row in [5, 6] {
        core.insert_table_row_native(0, para, control, row, true)
            .unwrap();
        let cell = grid_cell(&core, row + 1, 0);
        core.insert_text_in_cell_native(0, para, control, cell, 0, 0, "100")
            .unwrap();
    }
    let [hwp, hwpx] = [core.export_hwp_native(), core.export_hwpx_native()]
        .map(|bytes| DocumentCore::from_bytes(&bytes.unwrap()).unwrap());
    for (name, mut core) in [("그대로", core), ("hwp", hwp), ("hwpx", hwpx)] {
        core.recalculate_table_formulas(0, para, control, true)
            .unwrap();
        assert_eq!(formulas(&core), want, "줄을 더한 뒤 {name}");
    }
}

/// 첫 표에서 그 자리에서 시작하는 셀의 번호.
fn grid_cell(core: &DocumentCore, row: u16, col: u16) -> usize {
    let mut found = Vec::new();
    tables(&core.document().sections[0].paragraphs, &mut found);
    (found[0].cells.iter())
        .position(|cell| (cell.row, cell.col) == (row, col))
        .unwrap()
}

fn first_table_texts(core: &DocumentCore) -> Vec<String> {
    let mut found = Vec::new();
    tables(&core.document().sections[0].paragraphs, &mut found);
    (found[0].cells.iter())
        .map(|cell| cell.paragraphs[0].text.clone())
        .collect()
}

/// 셀이 없어졌거나 자기 셀을 참조해 오류인 식도 손으로 고치거나 지운 결과는 식의 값이 그대로면 둔다.
#[test]
fn a_hand_edited_result_of_a_wrong_formula_is_kept() {
    type Edit = fn(&mut DocumentCore, usize, &Path);
    let edits: [(&str, Edit); 3] = [
        ("=SUM(A4)", |core, para, path| {
            core.delete_table_row_native(0, para, path[0].0, 3).unwrap();
        }),
        ("=SUM(A4)", |core, para, path| {
            merge(core, para, path, (2, 0, 3, 0))
        }),
        ("=SUM(C1:C2)", |core, para, path| {
            merge(core, para, path, (0, 1, 0, 2))
        }),
    ];
    for (index, (formula, edit)) in edits.into_iter().enumerate() {
        let (mut core, para, path) = new_table(4, 3);
        let control = path[0].0;
        core.insert_text_in_cell_native(0, para, control, 9, 0, 0, "5")
            .unwrap();
        core.set_table_cell_formula(0, para, control, 1, formula, "%g")
            .unwrap();
        edit(&mut core, para, &path);
        core.recalculate_table_formulas(0, para, control, true)
            .unwrap();
        let wrong = first_table_texts(&core)[1].clone();
        assert_eq!(wrong, "잘못된 계산식", "{index}");
        core.delete_text_in_cell_native(0, para, control, 1, 0, 0, wrong.chars().count())
            .unwrap();
        core.recalculate_table_formulas(0, para, control, true)
            .unwrap();
        assert_eq!(first_table_texts(&core)[1], "", "{index}: 지운 결과");
        core.insert_text_in_cell_native(0, para, control, 1, 0, 0, "777")
            .unwrap();
        for bytes in [
            None,
            Some(core.export_hwp_native()),
            Some(core.export_hwpx_native()),
        ] {
            let mut reopened;
            let core = match bytes {
                Some(bytes) => {
                    reopened = DocumentCore::from_bytes(&bytes.unwrap()).unwrap();
                    &mut reopened
                }
                None => &mut core,
            };
            // 고친 셀, 그 뒤 식과 상관없는 A1.
            for edited in ["고친 셀", "다른 셀"] {
                core.recalculate_table_formulas(0, para, control, true)
                    .unwrap();
                assert_eq!(first_table_texts(core)[1], "777", "{index}: {edited}");
            }
        }
    }
}

/// 범위 안의 덮인 자리는 읽지 않으므로, 덮은 셀을 고쳐도 손으로 고친 결과를 둔다.
#[test]
fn editing_a_cell_over_an_unread_place_keeps_a_hand_edited_result() {
    let (mut core, para, path) = new_table(3, 3);
    let control = path[0].0;
    for (cell, text) in [(1, "5"), (7, "9")] {
        core.insert_text_in_cell_native(0, para, control, cell, 0, 0, text)
            .unwrap();
    }
    core.set_table_cell_formula(0, para, control, 2, "=SUM(B1:B3)", "%g")
        .unwrap();
    merge(&mut core, para, &path, (1, 0, 1, 1));
    core.insert_text_in_cell_native(0, para, control, 2, 0, 1, "777")
        .unwrap();
    let hand = first_table_texts(&core)[2].clone();
    assert_eq!(hand, "17774");
    // A2(B2를 덮은 셀)를 고친 뒤, 식이 읽는 B1을 고친 뒤.
    for (cell, want) in [(3, hand.as_str()), (1, "24")] {
        core.insert_text_in_cell_native(0, para, control, cell, 0, 0, "1")
            .unwrap();
        core.recalculate_table_formulas(0, para, control, true)
            .unwrap();
        assert_eq!(first_table_texts(&core)[2], want, "{cell}");
    }
}

/// 미리 계산한 값은 계산식을 넣었을 때 셀에 쓰는 글과 같다. 한글 2024는 범위에서 없는 셀을 빼고, 없는 셀 하나를 가리킨
/// 식에는 "잘못된 계산식"을 쓴다. 표 밖 셀 하나를 가리킨 식은 둘 다 거절한다.
#[test]
fn a_formula_preview_agrees_with_the_written_result() {
    for (formula, want) in [
        ("=SUM(A1:A99)", Some("5")),
        ("=PRODUCT(A65536:B65536,A1)", Some("5")),
        ("=SUM(A65536:B65536)", Some("0")),
        ("=SUM(A2:A3)", Some("0")),
        ("=SUM(B1:B2)", Some("0")),
        ("=SUM(B2)", Some("잘못된 계산식")),
        ("=A1+B2", Some("잘못된 계산식")),
        ("=SUM(A65536,A1)", None),
        ("=A99+1", None),
    ] {
        let (mut core, para, path) = new_table(3, 3);
        let control = path[0].0;
        core.insert_text_in_cell_native(0, para, control, 0, 0, 0, "5")
            .unwrap();
        merge(&mut core, para, &path, (1, 0, 1, 1));
        let preview = core
            .evaluate_table_formula(0, para, control, 0, 2, formula, false)
            .map(|json| {
                serde_json::from_str::<serde_json::Value>(&json).unwrap()["result"].as_f64()
            });
        let written = core.set_table_cell_formula(0, para, control, 2, formula, "%g");
        assert_eq!(written.is_ok(), want.is_some(), "{formula}");
        let text = first_table_texts(&core)[2].clone();
        assert_eq!(text, want.unwrap_or_default(), "{formula}");
        assert_eq!(preview.ok().flatten(), text.parse().ok(), "{formula}");
    }
}

/// 범위 안의 덮인 자리는 읽지 않으므로, 덮은 셀의 식과 서로 참조하는 것이 아니다. 옛 숫자로 멈추지 않는다.
#[test]
fn a_range_over_a_covered_cell_is_not_a_cycle() {
    let (mut core, para, path) = new_table(2, 3);
    let control = path[0].0;
    for (cell, text) in [(1, "5"), (2, "7")] {
        core.insert_text_in_cell_native(0, para, control, cell, 0, 0, text)
            .unwrap();
    }
    for (cell, formula) in [(3, "=SUM(B1:C1)"), (0, "=A2+1")] {
        core.set_table_cell_formula(0, para, control, cell, formula, "%g")
            .unwrap();
    }
    assert_eq!(first_table_texts(&core), ["13", "5", "7", "12", "", ""]);
    merge(&mut core, para, &path, (0, 0, 0, 1));
    core.recalculate_table_formulas(0, para, control, true)
        .unwrap();
    assert_eq!(first_table_texts(&core), ["8", "7", "7", "", ""]);
}

/// 모든 줄을 가로로 합쳐 한 칸짜리 표가 되면 B열부터는 셀이 없다. 범위는 그 자리를 건너뛰고 셀 하나를 가리킨 식은 오류다.
#[test]
fn formulas_keep_working_after_the_table_becomes_one_column() {
    let (mut core, para, path) = new_table(7, 3);
    let control = path[0].0;
    for (cell, text) in [(0, "1"), (3, "2"), (6, "3")] {
        core.insert_text_in_cell_native(0, para, control, cell, 0, 0, text)
            .unwrap();
    }
    for (cell, formula) in [
        (9, "=SUM(A1:C3)"),
        (12, "=A1+B2"),
        (15, "=SUM(A1:C1)+A2"),
        (18, "=MAX(A2,B2,C2)"),
    ] {
        core.set_table_cell_formula(0, para, control, cell, formula, "%g")
            .unwrap();
    }
    for row in 0..7 {
        merge(&mut core, para, &path, (row, 0, row, 2));
    }
    assert_eq!(grid(&core).0, (7, 1));
    core.insert_text_in_cell_native(0, para, control, 0, 0, 1, "00")
        .unwrap();
    let [hwp, hwpx] = [core.export_hwp_native(), core.export_hwpx_native()]
        .map(|bytes| DocumentCore::from_bytes(&bytes.unwrap()).unwrap());
    let wrong = "잘못된 계산식";
    for (name, mut core) in [("그대로", core), ("hwp", hwp), ("hwpx", hwpx)] {
        core.recalculate_table_formulas(0, para, control, true)
            .unwrap();
        let want = ["100", "2", "3", "105", wrong, "102", wrong];
        assert_eq!(first_table_texts(&core), want, "{name}");
    }
}

/// 이전 판에서 첫 두 줄을 칸마다 합쳐 둘째 줄에 셀이 없다. 자기 셀을 참조하게 된 식과 합친 셀에 가려진 자리를 하나로
/// 가리킨 식은 그 줄을 지워도 오류로 남는다. E1 `=SUM(F2,E3)`가 오류라 F1 `=E1+1`은 순환이 아니고 1이다.
#[test]
fn formulas_of_an_old_hwp_that_refer_back_get_no_number() {
    let (mut core, para, control) = old_file("old-formulas-referring-back.hwp");
    assert_eq!(grid(&core).0, (4, 7));
    // 셋째 줄이던 50과 70을 505와 705로 고친다.
    for cell in [11, 13] {
        core.insert_text_in_cell_native(0, para, control, cell, 0, 2, "5")
            .unwrap();
        core.recalculate_table_formulas(0, para, control, true)
            .unwrap();
    }
    core.recalculate_table_formulas(0, para, control, true)
        .unwrap();
    let mut found = Vec::new();
    tables(&core.document().sections[0].paragraphs, &mut found);
    let texts: Vec<_> = (found[0].cells.iter().take(7))
        .map(|cell| cell.paragraphs[0].text.as_str())
        .collect();
    let wrong = "잘못된 계산식";
    assert_eq!(texts, [wrong, wrong, wrong, wrong, wrong, "1", wrong]);
}

/// 한글 2024는 A4만 받은 여섯 함수가 가리키던 셀이 없으면(행을 지움, 윗셀에 합침, 표 밖 주소) 식의 글은 두고 다시
/// 계산할 때 "잘못된 계산식"을 쓴다. 표본은 한글에서 그렇게 고쳐 저장한 파일이다.
#[test]
fn a_function_whose_only_cell_is_gone_is_an_error_like_hancom() {
    const NAMES: [&str; 6] = ["SUM", "AVG", "COUNT", "PRODUCT", "MIN", "MAX"];
    let check = |core: &mut DocumentCore, para: usize, control: usize, label: &str| {
        core.recalculate_table_formulas(0, para, control, true)
            .unwrap();
        let bytes = core.export_hwp_native().unwrap();
        for core in [&*core, &DocumentCore::from_bytes(&bytes).unwrap()] {
            let mut found = Vec::new();
            tables(&core.document().sections[0].paragraphs, &mut found);
            for cell in &found[0].cells[1..7] {
                assert_eq!(cell.paragraphs[0].text, "잘못된 계산식", "{label}");
            }
        }
    };
    for name in ["f-del", "f-mrg", "f-never"] {
        for ext in ["hwp", "hwpx"] {
            let file = format!("{name}.{ext}");
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("tests/fixtures/formula_missing_cell_hancom2024")
                .join(&file);
            let mut core = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
            let (para, control) = (core.document().sections[0].paragraphs.iter().enumerate())
                .find_map(|(para, p)| {
                    let table = |c: &Control| matches!(c, Control::Table(_));
                    Some((para, p.controls.iter().position(table)?))
                })
                .unwrap();
            check(&mut core, para, control, &file);
        }
    }
    // 같은 편집을 앱에서 한 표. 합친 셀이 두 줄에 걸쳐 A4 행이 남아도 A4에서 시작하는 셀은 없다.
    type Edit = fn(&mut DocumentCore, usize, &Path);
    let edits: [(&str, Edit); 3] = [
        ("행 지우기", |core, para, path| {
            core.delete_table_row_native(0, para, path[0].0, 3).unwrap();
        }),
        ("줄마다 합치기", |core, para, path| {
            for col in 0..7 {
                merge(core, para, path, (2, col, 3, col));
            }
        }),
        ("A칸만 합치기", |core, para, path| {
            merge(core, para, path, (2, 0, 3, 0));
        }),
    ];
    for (label, edit) in edits {
        let (mut core, para, path) = new_table(4, 7);
        let control = path[0].0;
        core.insert_text_in_cell_native(0, para, control, 21, 0, 0, "5")
            .unwrap();
        for (index, name) in NAMES.iter().enumerate() {
            let formula = format!("={name}(A4)");
            core.set_table_cell_formula(0, para, control, index + 1, &formula, "%g")
                .unwrap();
        }
        // A1은 뒤 칸의 결과를 읽는다. 그 칸이 오류가 되면 옛 값으로 남지 않는다.
        core.set_table_cell_formula(0, para, control, 0, "=B1+1", "%g")
            .unwrap();
        edit(&mut core, para, &path);
        check(&mut core, para, control, label);
        let mut found = Vec::new();
        tables(&core.document().sections[0].paragraphs, &mut found);
        assert_eq!(found[0].cells[0].paragraphs[0].text, "1", "{label}");
    }
}

/// 칸을 넣거나 지워 너비가 바뀐 병합 셀의 글은 새 너비로 다시 짠다. 옛 너비의 줄이 남으면 글이 셀을 넘친다.
#[test]
fn a_column_edit_rewraps_the_merged_cell_it_resizes() {
    let (mut core, para, outer) = new_table(2, 1);
    let inner = table_in_cell(&mut core, para, &outer, 2, 3);
    let (mut flat, flat_para, flat_path) = new_table(2, 3);
    for (core, para, path) in [
        (&mut core, para, &inner),
        (&mut flat, flat_para, &flat_path),
    ] {
        merge(core, para, path, (0, 0, 0, 1));
        core.insert_text_in_cell_by_path(0, para, path, 0, &"가나다라 ".repeat(20))
            .unwrap();
        let shape = |core: &DocumentCore| {
            let mut found = Vec::new();
            tables(&core.document().sections[0].paragraphs, &mut found);
            let table = found.into_iter().find(|t| t.col_count > 1).unwrap();
            let lines = table.cells[0].paragraphs[0].line_segs.clone();
            let lines = lines
                .iter()
                .map(|line| line.segment_width as u32)
                .collect::<Vec<_>>();
            (table.common.height, table.cells[0].width, lines)
        };
        // 병합 셀의 가운데에 칸을 넣으면 글이 넓어진 셀에 맞고 표가 낮아진다.
        core.insert_table_column_by_path_native(0, para, path, 0, true)
            .unwrap();
        let wide = shape(core);
        core.delete_table_column_by_path_native(0, para, path, 1)
            .unwrap();
        let narrow = shape(core);
        assert!(
            wide.0 < narrow.0 && wide.2.len() < narrow.2.len(),
            "{wide:?} {narrow:?}"
        );
        core.insert_table_column_by_path_native(0, para, path, 0, true)
            .unwrap();
        assert_eq!(shape(core), wide);
        for _ in 0..2 {
            core.delete_table_column_by_path_native(0, para, path, 1)
                .unwrap();
        }
        let live = shape(core);
        assert!(live.2.iter().all(|&line| line < live.1), "{live:?}");
        for bytes in [core.export_hwp_native(), core.export_hwpx_native()] {
            let reopened = DocumentCore::from_bytes(&bytes.unwrap()).unwrap();
            assert_eq!(shape(&reopened), live);
        }
    }
}

/// 이전 판에서는 범위의 끝 셀을 범위 밖까지 합치면 색이 합친 셀의 가운데에서 끝났다. 열고 저장하거나 다른 줄을 고쳐도
/// 색칠한 자리는 그대로다. 한글 2024는 이런 범위를 열 때 버리므로 한글에서 보이는 모양도 저장 전후가 같다.
#[test]
fn a_zone_cut_by_an_old_merge_keeps_its_place() {
    for name in ["old-cut-zone.hwp", "old-cut-zone.hwpx"] {
        let (mut core, para, control) = old_file(name);
        assert_eq!(grid(&core).0, (5, 3), "{name}");
        assert_eq!(grid(&core).2, [(0, 0, 2, 2)], "{name}");
        assert_saves_with(&core, name, false);
        core.delete_table_row_native(0, para, control, 4).unwrap();
        assert_eq!(grid(&core).2, [(0, 0, 2, 2)], "{name}: 아랫줄 지우기");
        assert_saves_with(&core, name, false);
        core.insert_table_row_native(0, para, control, 0, false)
            .unwrap();
        assert_eq!(grid(&core).2, [(1, 0, 3, 2)], "{name}: 윗줄 넣기");
        assert_saves_with(&core, name, false);
    }
    // 합친 셀(0~3행) 안의 1~3행만 칠했다. 끝은 셀의 끝과 같지만 시작은 셀의 가운데다.
    for name in ["old-zone-inside-merge.hwp", "old-zone-inside-merge.hwpx"] {
        let (core, _, _) = old_file(name);
        assert_eq!(grid(&core).2, [(1, 0, 3, 0)], "{name}");
        assert_saves_with(&core, name, false);
    }
    // 합친 셀(1~2행, 두 칸)의 왼쪽만 칠했다. 빈 2행을 지우면 끝이 합친 셀의 주소와 같아져 셀 전체로 번지므로 없앤다.
    let (core, _, _) = old_file("old-zone-half-merge.hwp");
    assert_eq!((grid(&core).0, grid(&core).2), ((2, 2), vec![]));
    assert_saves(&core, "old-zone-half-merge.hwp");
    // 합친 셀 안의 끝 자리가 지우는 행 사이에 있으면 남은 줄까지 번지므로 없앤다.
    let (core, _, _) = old_file("old-zone-end-between-rows.hwp");
    assert_eq!((grid(&core).0, grid(&core).2), ((4, 2), vec![]));
    assert_saves(&core, "old-zone-end-between-rows.hwp");
    // 셀이 없는 행에서 시작한 영역은 한글 2024가 그리지 않고 저장할 때 지운다.
    for name in [
        "zone-from-empty-row-full.hwp",
        "zone-from-empty-row-left.hwp",
    ] {
        let (core, _, _) = old_file(name);
        assert_eq!((grid(&core).0, grid(&core).2), ((2, 2), vec![]), "{name}");
        assert_saves(&core, name);
    }
}

/// 아무렇게나 겹친 범위와 합치기에서도 셀이 없는 행이 없고, 합친 칸을 품지 못한 범위만 사라지며,
/// 되돌리기·다시 실행과 두 형식의 저장이 같은 표를 준다. 칸마다 다른 글이 칸의 원래 자리를 알려 준다.
#[test]
fn random_merges_keep_the_grid_and_the_zones() {
    let seeds = std::env::var("MERGE_SEEDS").map_or(40, |v| v.parse().unwrap());
    (0..seeds).for_each(random_merges);
}

fn random_merges(seed: u64) {
    use std::collections::BTreeSet;
    type Units = BTreeSet<String>;
    fn table(core: &DocumentCore) -> &Table {
        let mut found = Vec::new();
        tables(&core.document().sections[0].paragraphs, &mut found);
        found[0]
    }
    fn units(table: &Table, a: Area) -> Units {
        (table.cells.iter())
            .filter(|c| (a.0..=a.2).contains(&c.row) && (a.1..=a.3).contains(&c.col))
            .flat_map(|c| c.paragraphs.iter().map(|p| p.text.clone()))
            .collect()
    }
    let mut state = 0x9e37_79b9_7f4a_7c15u64.wrapping_mul(seed + 1);
    let mut below = |limit: u16| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1);
        ((state >> 33) % u64::from(limit)) as u16
    };
    let (rows, cols) = (2 + below(5), 1 + below(5));
    let (mut core, para, path) = new_table(rows, cols);
    for (cell, text) in (0..rows)
        .flat_map(|r| (0..cols).map(move |c| format!("r{r}c{c}")))
        .enumerate()
    {
        core.insert_text_in_cell_native(0, para, path[0].0, cell, 0, 0, &text)
            .unwrap();
    }
    let mut block = |table: &Table| -> Area {
        let (a, b) = (below(table.row_count), below(table.row_count));
        let (c, d) = (below(table.col_count), below(table.col_count));
        (a.min(b), c.min(d), a.max(b), c.max(d))
    };
    let mut expected: Vec<Units> = Vec::new();
    let mut areas: Vec<Area> = Vec::new();
    for look in [RED, BLUE, LINE, RED].iter().take(seed as usize % 5) {
        let area = block(table(&core));
        if !areas.contains(&area) {
            zone(&mut core, para, &path, area, look);
            expected.push(units(table(&core), area));
            areas.push(area);
        }
    }
    let mut history = vec![(core.save_snapshot_native(), shape(&core))];
    for step in 0..4 {
        let mut area = block(table(&core));
        // 걸친 칸을 모두 품을 때까지 넓힌다.
        loop {
            let grown = table(&core)
                .cells
                .iter()
                .filter(|c| {
                    c.row <= area.2
                        && c.row + c.row_span > area.0
                        && c.col <= area.3
                        && c.col + c.col_span > area.1
                })
                .fold(area, |a, c| {
                    (
                        a.0.min(c.row),
                        a.1.min(c.col),
                        a.2.max(c.row + c.row_span - 1),
                        a.3.max(c.col + c.col_span - 1),
                    )
                });
            if grown == area {
                break;
            }
            area = grown;
        }
        let label = format!("표 {seed}, {step}번째 {area:?}");
        let merged = units(table(&core), area);
        let count = table(&core)
            .cells
            .iter()
            .filter(|c| (area.0..=area.2).contains(&c.row) && (area.1..=area.3).contains(&c.col))
            .count();
        if count < 2 {
            continue;
        }
        merge(&mut core, para, &path, area);
        expected.retain(|zone| zone.is_disjoint(&merged) || zone.is_superset(&merged));
        let now = table(&core);
        let all = (0, 0, now.row_count - 1, now.col_count - 1);
        assert_eq!(
            units(now, all).len(),
            usize::from(rows) * usize::from(cols),
            "{label}: 글"
        );
        assert!(
            (0..now.row_count).all(|row| now.cells.iter().any(|c| c.row == row)),
            "{label}: 셀이 없는 행"
        );
        assert!(
            (0..now.col_count).all(|col| now.cells.iter().any(|c| c.col == col)),
            "{label}: 셀이 없는 열"
        );
        let mut covered = BTreeSet::new();
        for cell in &now.cells {
            for row in cell.row..cell.row + cell.row_span {
                for col in cell.col..cell.col + cell.col_span {
                    assert!(covered.insert((row, col)), "{label}: 겹친 칸");
                }
            }
        }
        assert_eq!(
            covered.len(),
            usize::from(now.row_count) * usize::from(now.col_count),
            "{label}: 빈 자리"
        );
        let zones: Vec<Units> = (now.zones.iter())
            .map(|z| {
                let end = (now.cells.iter())
                    .find(|c| (c.row, c.col) == (z.end_row, z.end_col))
                    .unwrap_or_else(|| panic!("{label}: 끝 주소에 셀이 없다"));
                let (row, col) = (z.end_row + end.row_span, z.end_col + end.col_span);
                units(now, (z.start_row, z.start_col, row - 1, col - 1))
            })
            .collect();
        assert_eq!(zones, expected, "{label}: 범위");
        assert_saves(&core, &label);
        history.push((core.save_snapshot_native(), shape(&core)));
    }
    for (snapshot, before) in history.iter().rev().chain(&history) {
        core.restore_snapshot_native(*snapshot).unwrap();
        assert_eq!(&shape(&core), before, "표 {seed}: 되돌리기와 다시 실행");
    }
}

/// 모든 행을 가로로 합쳐 한 칸이 된 표의 행을 다시 합쳐도 표 너비가 그대로다.
#[test]
fn merging_full_width_rows_keeps_the_table_width() {
    let (mut core, para, path) = new_table(3, 3);
    let width = |core: &DocumentCore, row: u16| {
        let mut found = Vec::new();
        tables(&core.document().sections[0].paragraphs, &mut found);
        let cells = found[0].cells.iter().filter(|c| c.row == row);
        cells.map(|c| c.width).sum::<u32>()
    };
    let whole = width(&core, 0);
    for row in 0..3 {
        merge(&mut core, para, &path, (row, 0, row, 2));
    }
    merge(&mut core, para, &path, (1, 0, 2, 0));
    assert_eq!([width(&core, 0), width(&core, 1)], [whole; 2]);
}

/// 표 밖의 범위는 쓰지 않고, 일부만 벗어난 범위는 표 안까지만 쓴다.
#[test]
fn zones_outside_the_table_are_clipped_on_save() {
    let (mut core, para, path) = new_table(3, 2);
    zone(&mut core, para, &path, (1, 0, 2, 1), RED);
    let Control::Table(table) =
        &mut core.document_mut().sections[0].paragraphs[para].controls[path[0].0]
    else {
        panic!()
    };
    let mut outside = table.zones[0].clone();
    table.zones[0].end_row = 9;
    (outside.start_row, outside.end_row) = (3, 4);
    table.zones.push(outside);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let saved = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(grid(&saved).2, [(1, 0, 2, 1)]);
    }
}

/// 셀 안의 표도 행을 지우면 바로 다시 계산한다. 손으로 고친 결과는 그대로 둔다.
#[test]
fn deleting_a_row_of_a_nested_table_recalculates_its_formulas() {
    let (mut core, para, outer) = new_table(1, 1);
    let inner = table_in_cell(&mut core, para, &outer, 3, 2);
    let at = |cell: usize| {
        let mut path = inner.clone();
        path.last_mut().unwrap().1 = cell;
        path
    };
    for (cell, text) in [(0, "1"), (2, "2"), (4, "4")] {
        core.insert_text_in_cell_by_path(0, para, &at(cell), 0, text)
            .unwrap();
    }
    for (cell, formula) in [(1, "=SUM(A1:A3)"), (3, "=SUM(A1:A2)")] {
        core.set_table_cell_formula_by_path(0, para, &at(cell), None, formula, "%g")
            .unwrap();
    }
    core.insert_text_in_cell_by_path(0, para, &at(3), 1, "9")
        .unwrap();
    core.delete_table_row_by_path_native(0, para, &inner, 2)
        .unwrap();
    let mut found = Vec::new();
    tables(&core.document().sections[0].paragraphs, &mut found);
    let table = found.into_iter().find(|t| t.col_count == 2).unwrap();
    let texts: Vec<_> = (table.cells.iter())
        .map(|cell| cell.paragraphs[0].text.as_str())
        .collect();
    assert_eq!(texts, ["1", "3", "2", "39"]);
}
