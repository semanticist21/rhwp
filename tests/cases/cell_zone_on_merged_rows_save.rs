//! 여러 셀을 하나의 셀처럼 칠하거나 테두리를 준 범위(cellzone)가, 합친 칸 안에서 시작하거나 끝나도
//! HWPX로 저장한다. 표준 XML에는 셀이 없는 행을 쓰지 않고(한컴이 열지 못한다), 다시 열면 칸·크기·
//! 병합과 범위의 자리·배경·테두리가 HWP와 HWPX에서 모두 같다.
//! 관계형 검사: 실제 편집 명령으로 만든 표의 저장 전후를 견주며 절대 좌표를 고정하지 않는다.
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

fn zone(core: &mut DocumentCore, para: usize, path: &Path, a: Area, look: &str) {
    core.set_cell_zone_properties_by_path_native(0, para, path, a.0, a.1, a.2, a.3, look)
        .unwrap();
}

fn merge(core: &mut DocumentCore, para: usize, path: &Path, a: Area) {
    core.merge_table_cells_by_path_native(0, para, path, a.0, a.1, a.2, a.3)
        .unwrap();
}

/// 한컴이 읽는 표준 XML: 모든 행에 셀이 있고 범위는 표 안의 행을 가리킨다.
fn assert_standard_rows(bytes: &[u8], label: &str) {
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
        let zones = table
            .children()
            .find(|n| n.has_tag_name((HP, "cellzoneList")));
        for zone in zones.into_iter().flat_map(|n| n.children()) {
            let end: usize = zone.attribute("endRowAddr").unwrap().parse().unwrap();
            assert!(end < count, "{label}: 범위가 표 밖을 가리킨다");
        }
    }
}

/// 저장하고 다시 여는 모든 경로에서 표가 같다.
fn assert_saves(core: &DocumentCore, label: &str) {
    let before = shape(core);
    let page = core.render_page_svg_native(0).unwrap();
    let hwp = core
        .export_hwp_native()
        .unwrap_or_else(|e| panic!("{label}: HWP {e}"));
    let hwpx = core
        .export_hwpx_native()
        .unwrap_or_else(|e| panic!("{label}: HWPX {e}"));
    assert_eq!(shape(core), before, "{label}: 저장은 문서를 바꾸지 않는다");
    assert_standard_rows(&hwpx, label);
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
    assert_standard_rows(&hwpx_of_hwp, label);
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
        assert_eq!(
            saved.render_page_svg_native(0).unwrap(),
            page,
            "{label}: {name} 쪽 그림"
        );
    }
}

#[test]
fn zones_that_start_or_end_inside_merged_rows_are_saved() {
    type Case = (
        &'static str,
        (u16, u16),
        &'static [(Area, &'static str)],
        &'static [Area],
    );
    let cases: &[Case] = &[
        (
            "첫 행 배경",
            (3, 2),
            &[((1, 0, 1, 1), RED)],
            &[(1, 0, 2, 1)],
        ),
        (
            "첫 행 테두리",
            (3, 2),
            &[((1, 0, 1, 1), LINE)],
            &[(1, 0, 2, 1)],
        ),
        ("둘째 행", (3, 2), &[((2, 0, 2, 1), RED)], &[(1, 0, 2, 1)]),
        (
            "가운데 행",
            (4, 2),
            &[((2, 0, 2, 1), LINE)],
            &[(1, 0, 3, 1)],
        ),
        (
            "위에서 걸침",
            (4, 2),
            &[((0, 0, 1, 1), RED)],
            &[(1, 0, 2, 1)],
        ),
        (
            "아래에서 걸침",
            (4, 2),
            &[((2, 0, 3, 1), RED)],
            &[(1, 0, 2, 1)],
        ),
        (
            "한 칸 범위",
            (3, 2),
            &[((1, 0, 1, 0), RED)],
            &[(1, 0, 2, 1)],
        ),
        (
            "오른쪽 한 칸",
            (3, 2),
            &[((1, 1, 1, 1), RED)],
            &[(1, 0, 2, 1)],
        ),
        ("한 열 표", (3, 1), &[((1, 0, 1, 0), RED)], &[(1, 0, 2, 0)]),
        (
            "두 범위",
            (3, 2),
            &[((1, 0, 1, 1), RED), ((2, 0, 2, 1), BLUE)],
            &[(1, 0, 2, 1)],
        ),
        (
            "겹친 범위",
            (5, 2),
            &[
                ((0, 0, 1, 1), RED),
                ((1, 0, 3, 1), LINE),
                ((4, 0, 4, 1), BLUE),
            ],
            &[(1, 0, 2, 1), (3, 0, 4, 1)],
        ),
        (
            "칸마다 세로로 합침",
            (4, 2),
            &[((1, 0, 1, 1), RED)],
            &[(1, 0, 3, 0), (1, 1, 3, 1)],
        ),
        (
            "셀 없는 행과 열",
            (4, 4),
            &[((1, 1, 1, 1), RED), ((0, 0, 3, 1), LINE)],
            &[(1, 0, 2, 3), (0, 1, 0, 2), (3, 1, 3, 2)],
        ),
        // 범위의 경계가 셀 경계와 맞는 표는 예전처럼 저장한다.
        (
            "합친 칸 전체",
            (3, 2),
            &[((1, 0, 2, 1), RED)],
            &[(1, 0, 2, 1)],
        ),
        ("세로 범위", (3, 3), &[((0, 0, 2, 0), RED)], &[(1, 0, 2, 2)]),
    ];
    for (label, (rows, cols), zones, merges) in cases {
        let (mut core, para, path) = new_table(*rows, *cols);
        for (area, look) in *zones {
            zone(&mut core, para, &path, *area, look);
        }
        for area in *merges {
            merge(&mut core, para, &path, *area);
        }
        assert_saves(&core, label);
    }
}

#[test]
fn a_nested_table_keeps_its_zone_on_merged_rows() {
    let (mut core, para, outer) = new_table(3, 2);
    let made: serde_json::Value = serde_json::from_str(
        &core
            .create_table_in_cell_by_path_native(0, para, &outer, 0, 3, 2, None, None, true)
            .unwrap(),
    )
    .unwrap();
    let inner: Path = made["cellPath"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| {
            let at = |key: &str| step[key].as_u64().unwrap() as usize;
            (at("controlIndex"), at("cellIndex"), at("cellParaIndex"))
        })
        .collect();
    for path in [&inner, &outer] {
        zone(&mut core, para, path, (1, 0, 1, 1), RED);
        merge(&mut core, para, path, (1, 0, 2, 1));
    }
    assert_saves(&core, "칸 안의 표");
}

#[test]
fn undoing_the_merge_and_splitting_again_stay_savable() {
    let (mut core, para, path) = new_table(3, 2);
    zone(&mut core, para, &path, (1, 0, 1, 1), RED);
    let snapshot = core.save_snapshot_native();
    let before = shape(&core);
    merge(&mut core, para, &path, (1, 0, 2, 1));
    let merged = core.save_snapshot_native();
    core.restore_snapshot_native(snapshot).unwrap();
    assert_eq!(shape(&core), before);
    assert_saves(&core, "되돌리기");
    core.restore_snapshot_native(merged).unwrap();
    assert_saves(&core, "다시 실행");

    // 다시 연 문서에서 합친 칸을 나누면 저장 전과 같은 격자에서 나뉜다.
    let mut reopened = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    for document in [&mut core, &mut reopened] {
        document
            .split_table_cell_native(0, para, path[0].0, 1, 0)
            .unwrap();
    }
    assert_eq!(shape(&reopened), shape(&core));
    assert_saves(&reopened, "나누기");
}

/// 표준 XML과 맞지 않는 원래 행 기록은 쓰지 않고, 표준 표와 범위를 그대로 연다.
#[test]
fn zone_rows_that_do_not_match_the_table_are_ignored() {
    use std::io::{Read, Write};
    const RECORD: &str = "META-INF/rhwp-table-row-grids.json";
    let (mut core, para, path) = new_table(4, 2);
    zone(&mut core, para, &path, (2, 0, 2, 1), RED);
    merge(&mut core, para, &path, (1, 0, 3, 1));
    let saved = core.export_hwpx_native().unwrap();
    let with_rows = |rows: serde_json::Value| {
        let mut source = zip::ZipArchive::new(std::io::Cursor::new(&saved)).unwrap();
        let mut target = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
        for index in 0..source.len() {
            let mut part = source.by_index(index).unwrap();
            let name = part.name().unwrap().into_owned();
            let mut bytes = Vec::new();
            part.read_to_end(&mut bytes).unwrap();
            if name == RECORD {
                let mut json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
                assert_eq!(json["records"][0]["zone_rows"], serde_json::json!([[2, 2]]));
                json["records"][0]["zone_rows"] = rows.clone();
                bytes = serde_json::to_vec(&json).unwrap();
            }
            let options =
                zip::write::SimpleFileOptions::default().compression_method(part.compression());
            target.start_file(&name, options).unwrap();
            target.write_all(&bytes).unwrap();
        }
        DocumentCore::from_bytes(&target.finish().unwrap().into_inner()).unwrap()
    };
    assert_eq!(shape(&with_rows(serde_json::json!([[2, 2]]))), shape(&core));
    for rows in [
        serde_json::json!([[0, 2]]),
        serde_json::json!([[2, 4]]),
        serde_json::json!([[2, 65535]]),
        serde_json::json!([[2, 2], [2, 2]]),
    ] {
        let opened = with_rows(rows);
        let mut found = Vec::new();
        tables(&opened.document().sections[0].paragraphs, &mut found);
        assert_eq!((found[0].row_count, found[0].cells.len()), (2, 3));
        let zone = &found[0].zones[0];
        assert_eq!((zone.start_row, zone.end_row), (1, 1));
    }
}

/// 행을 지운 뒤 표 밖을 가리키게 된 범위가 있어도 저장이 막히지 않고, 범위는 원래 행을 지킨다.
#[test]
fn a_zone_left_past_the_last_row_does_not_block_the_save() {
    let (mut core, para, path) = new_table(4, 2);
    zone(&mut core, para, &path, (3, 0, 3, 1), RED);
    core.delete_table_row_native(0, para, path[0].0, 3).unwrap();
    merge(&mut core, para, &path, (1, 0, 2, 1));
    let saved = core.export_hwpx_native().unwrap();
    assert_eq!(
        shape(&DocumentCore::from_bytes(&saved).unwrap()),
        shape(&core)
    );
}

/// 다른 프로그램이 합친 칸까지 넓혀 그릴 범위만 알린다. 원래 자리와 같으면 알리지 않는다.
#[test]
fn only_a_zone_that_grows_over_a_merged_cell_is_reported() {
    let cases: [(&str, Area, &[Area], bool); 4] = [
        ("넓어짐", (1, 0, 1, 1), &[(1, 0, 2, 1)], true),
        ("합친 칸 전체", (1, 0, 2, 1), &[(1, 0, 2, 1)], false),
        (
            "끝 칸이 합친 칸",
            (1, 0, 1, 1),
            &[(1, 0, 2, 0), (1, 1, 2, 1)],
            false,
        ),
        ("범위 밖에서 합침", (0, 0, 0, 1), &[(1, 0, 2, 1)], false),
    ];
    for (label, area, merges, reported) in cases {
        let (mut core, para, path) = new_table(3, 2);
        zone(&mut core, para, &path, area, RED);
        for merged in merges {
            merge(&mut core, para, &path, *merged);
        }
        let saved = core.export_hwpx_native_with_report().unwrap();
        let found = (saved.content_loss().losses().iter())
            .any(|loss| loss.path.starts_with("합친 칸의 셀 영역: rhwp 왕복 보존"));
        assert_eq!(found, reported, "{label}");
    }
}
