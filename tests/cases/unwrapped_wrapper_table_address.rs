//! 표 하나만 든 투명 1×1 표는 펼쳐서 안쪽 표만 그린다. 그래도 바깥 표를 물으면 칸 하나를, 안쪽 표를 물으면
//! 안쪽 칸을 준다. 그린 안쪽 표가 바깥 표의 주소를 달면 칸이 하나뿐인 표에서 둘째 칸을 찾게 된다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use serde_json::{json, Value};

const ROWS: u16 = 2;
const COLUMNS: u16 = 3;

/// 구역 끝에 표를 만들고 그 문단을 준다. 글 뒤에 만들어 표가 제 문단에 0번 컨트롤로 놓인다.
fn table(core: &mut DocumentCore, section: usize, rows: u16, columns: u16) -> usize {
    let last = core.document().sections[section].paragraphs.len() - 1;
    core.insert_text_native(section, last, 0, "표 앞").unwrap();
    let made: Value = serde_json::from_str(
        &core
            .create_table_native(section, last, 3, rows, columns)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(made["controlIdx"], 0);
    made["paraIdx"].as_u64().unwrap() as usize
}

/// `columns`칸 표의 첫 칸에 `rows`×3 표를 넣은 문서와 바깥 표의 문단.
fn nested(columns: u16, rows: u16) -> (DocumentCore, usize) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let source = table(&mut core, 0, rows, COLUMNS);
    let host = table(&mut core, 0, 1, columns);
    core.copy_control_native(0, source, &[], 0).unwrap();
    core.paste_internal_in_cell_native(0, host, 0, 0, 0, 0)
        .unwrap();
    (core, host)
}

fn boxes(core: &DocumentCore, host: usize, path: &[(usize, usize, usize)]) -> Vec<Value> {
    let path: Value = path
        .iter()
        .map(|&(control, cell, para)| {
            json!({"controlIndex": control, "cellIndex": cell, "cellParaIndex": para})
        })
        .collect();
    serde_json::from_str(
        &core
            .get_table_cell_bboxes_by_path_native(0, host, &path.to_string())
            .unwrap(),
    )
    .unwrap()
}

fn on_page(core: &DocumentCore, host: usize, page: u32) -> Vec<Value> {
    serde_json::from_str(
        &core
            .get_table_cell_bboxes_at_page_native(0, host, 0, page)
            .unwrap(),
    )
    .unwrap()
}

fn indexes(cells: &[Value]) -> Vec<u64> {
    cells
        .iter()
        .map(|cell| cell["cellIdx"].as_u64().unwrap())
        .collect()
}

fn edges(cell: &Value) -> [f64; 4] {
    let at = |key: &str| cell[key].as_f64().unwrap();
    [at("x"), at("y"), at("x") + at("w"), at("y") + at("h")]
}

#[test]
fn unwrapped_wrapper_and_its_table_answer_with_their_own_cells() {
    // 두 칸 표는 펼치지 않는 대조군이다.
    for columns in [1, 2] {
        let (core, host) = nested(columns, ROWS);
        let wrapper: Vec<u64> = (0..u64::from(columns)).collect();
        let outer = on_page(&core, host, 0);
        assert_eq!(indexes(&outer), wrapper, "{columns}");
        assert_eq!(boxes(&core, host, &[(0, 0, 0)]), outer, "{columns}");

        let inner = boxes(&core, host, &[(0, 0, 0), (0, 0, 0)]);
        assert_eq!(indexes(&inner), [0, 1, 2, 3, 4, 5], "{columns}");
        let [left, top, _, bottom] = edges(&outer[0]);
        // 두 칸 표에서는 안쪽 표가 칸보다 넓어 오른쪽 칸이 옆 칸에 가린다.
        for cell in inner.iter().filter(|_| columns == 1) {
            // 안쪽 표는 바깥 표와 너비가 같아 칸 안 여백만큼 오른쪽으로 나간다.
            let [x0, y0, x1, y1] = edges(cell);
            assert!(
                left <= x0 && top <= y0 && y1 <= bottom,
                "{columns}: {cell} {}",
                outer[0]
            );
            // 빈 칸을 눌러도 안쪽 칸의 주소를 준다.
            let hit: Value = serde_json::from_str(
                &core
                    .hit_test_native(0, (x0 + x1) / 2.0, (y0 + y1) / 2.0)
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(hit["parentParaIndex"], host, "{columns}: {hit}");
            assert_eq!(hit["cellPath"][0]["cellIndex"], 0, "{columns}: {hit}");
            assert_eq!(
                hit["cellPath"][1]["cellIndex"], cell["cellIdx"],
                "{columns}: {hit}"
            );
        }

        // 쪽 개체 목록에도 두 표가 저마다의 주소로 나온다.
        let layout: Value =
            serde_json::from_str(&core.get_page_control_layout_native(0).unwrap()).unwrap();
        let tables: Vec<_> = layout["controls"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|control| control["type"] == "table")
            .filter(|table| {
                table["parentParaIdx"] == host
                    || (table["paraIdx"] == host && table["cellPath"].is_null())
            })
            .map(|table| {
                (
                    table["colCount"].as_u64().unwrap(),
                    table["cellPath"].as_array().map_or(0, Vec::len),
                )
            })
            .collect();
        assert_eq!(tables, [(u64::from(columns), 0), (3, 1)], "{columns}");
    }
}

#[test]
fn split_wrapper_has_one_cell_on_every_page() {
    // 셀 단위로 나누면(1) 펼쳐서 나누고, 나눔(2)이면 바깥 칸째 나눈다.
    for split in [1, 2] {
        let (mut core, host) = nested(1, 90);
        core.set_table_properties_native(0, host, 0, &format!(r#"{{"pageBreak":{split}}}"#))
            .unwrap();
        let inner = boxes(&core, host, &[(0, 0, 0), (0, 0, 0)]);
        assert_eq!(inner.len(), 90 * usize::from(COLUMNS), "{split}");
        let pages: std::collections::BTreeSet<_> = inner
            .iter()
            .map(|cell| cell["pageIndex"].as_u64().unwrap())
            .collect();
        assert!(pages.len() > 1, "{split}");
        for &page in &pages {
            assert_eq!(indexes(&on_page(&core, host, page as u32)), [0], "{split}");
        }
        let outer = boxes(&core, host, &[(0, 0, 0)]);
        assert_eq!(outer.len(), pages.len(), "{split}");
    }
}

#[test]
fn wrapper_in_a_cell_answers_by_its_path() {
    // 두 칸 표의 첫 칸에 표 하나를 싼 1×1 표를 넣는다.
    let (mut core, wrapper) = nested(1, ROWS);
    let host = table(&mut core, 0, 1, 2);
    core.copy_control_native(0, wrapper, &[], 0).unwrap();
    core.paste_internal_in_cell_native(0, host, 0, 0, 0, 0)
        .unwrap();
    let Control::Table(outer) = &core.document().sections[0].paragraphs[host].controls[0] else {
        panic!("표");
    };
    let paragraph = outer.cells[0]
        .paragraphs
        .iter()
        .position(|paragraph| !paragraph.controls.is_empty())
        .unwrap();
    let to_wrapper = [(0, 0, paragraph), (0, 0, 0)];
    assert_eq!(indexes(&boxes(&core, host, &to_wrapper)), [0]);
    let to_inner = [(0, 0, paragraph), (0, 0, 0), (0, 0, 0)];
    assert_eq!(indexes(&boxes(&core, host, &to_inner)), [0, 1, 2, 3, 4, 5]);
    assert_eq!(indexes(&on_page(&core, host, 0)), [0, 1]);
}

#[test]
fn path_query_stays_in_its_section() {
    // 구역마다 문단 번호를 다시 매긴다. 앞 구역의 같은 번호 표를 주면 뒤 구역 표에 없는 칸을 찾게 된다.
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let host = table(&mut core, 0, 2, COLUMNS);
    let last = core.document().sections[0].paragraphs.len() - 1;
    core.split_section_native(0, last, 0).unwrap();
    assert_eq!(table(&mut core, 1, 1, 1), host);
    let cells = |section: usize| -> Vec<u64> {
        let found = core
            .get_table_cell_bboxes_by_path_native(
                section,
                host,
                r#"[{"controlIndex":0,"cellIndex":0,"cellParaIndex":0}]"#,
            )
            .unwrap();
        indexes(&serde_json::from_str::<Vec<Value>>(&found).unwrap())
    };
    assert_eq!(cells(0), [0, 1, 2, 3, 4, 5]);
    assert_eq!(cells(1), [0]);
}

#[test]
fn unwrapped_table_is_drawn_in_its_place_in_the_text() {
    // 래퍼의 칸은 글 흐름 차례로 그린다. 되살린 래퍼가 안쪽 표의 글 배치를 달면 뒤 문단보다 늦게 그린다.
    let (mut core, host) = nested(1, ROWS);
    core.insert_text_in_cell_by_path(0, host, &[(0, 0, 0), (0, 0, 0)], 0, "안")
        .unwrap();
    let last = core.document().sections[0].paragraphs.len() - 1;
    assert!(last > host);
    core.insert_text_native(0, last, 0, "뒤").unwrap();
    let svg = core.render_page_svg_native(0).unwrap();
    let drawn: String = roxmltree::Document::parse(&svg)
        .unwrap()
        .descendants()
        .filter(|node| node.has_tag_name("text"))
        .filter_map(|node| node.text())
        .collect();
    assert!(drawn.ends_with("안뒤"), "{drawn}");
}

#[test]
fn captioned_table_in_a_cell_answers_with_its_own_cells() {
    // 캡션 글은 안쪽 표의 경로를 달고 바깥 표의 칸에 놓인다. 그 글로 바깥 표를 고르면 안 된다.
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let source = table(&mut core, 0, ROWS, COLUMNS);
    core.set_table_properties_native(0, source, 0, r#"{"hasCaption":true}"#)
        .unwrap();
    let host = table(&mut core, 0, 1, 2);
    core.copy_control_native(0, source, &[], 0).unwrap();
    core.paste_internal_in_cell_native(0, host, 0, 0, 0, 0)
        .unwrap();
    let inner = boxes(&core, host, &[(0, 0, 0), (0, 0, 0)]);
    assert_eq!(indexes(&inner), [0, 1, 2, 3, 4, 5]);
    assert_eq!(indexes(&boxes(&core, host, &[(0, 0, 0)])), [0, 1]);
}
