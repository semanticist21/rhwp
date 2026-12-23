//! 한 줄의 칸 경계를 거듭 옮겨 다른 줄의 경계를 지나쳐도 표 격자가 유지된다.
//!
//! 첫 끌기로 열을 나눈 뒤 같은 경계를 반대로 끌면 아랫줄 2열 경계가 윗줄 1열 경계보다 왼쪽에
//! 놓였다. 열 번호 차례와 자리 차례가 뒤바뀐 채 남아 셀 너비를 같게 맞추지 못했다
//! ("표 격자 경계가 올바르지 않습니다"). 그 상태로 저장한 문서도 맞출 수 있어야 한다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::table::{CellSizeAxis, Table};

type Path = Vec<(usize, usize, usize)>;

const COL: u32 = 13984;

/// 본문 표나 그 첫 칸 안의 표를 가리키는 경로.
fn find(doc: &DocumentCore, nested: bool) -> (usize, Path) {
    for (para, p) in doc.document().sections[0].paragraphs.iter().enumerate() {
        for (control, c) in p.controls.iter().enumerate() {
            let Control::Table(outer) = c else { continue };
            if !nested {
                return (para, vec![(control, 0, 0)]);
            }
            for (inner_para, p) in outer.cells[0].paragraphs.iter().enumerate() {
                for (inner, c) in p.controls.iter().enumerate() {
                    if matches!(c, Control::Table(_)) {
                        return (para, vec![(control, 0, inner_para), (inner, 0, 0)]);
                    }
                }
            }
        }
    }
    panic!("표가 없습니다")
}

fn table_mut<'a>(doc: &'a mut DocumentCore, nested: bool) -> &'a mut Table {
    let (para, path) = find(doc, nested);
    let Control::Table(outer) =
        &mut doc.document_mut().sections[0].paragraphs[para].controls[path[0].0]
    else {
        panic!("표")
    };
    if !nested {
        return outer;
    }
    let Control::Table(inner) = &mut outer.cells[0].paragraphs[path[0].2].controls[path[1].0]
    else {
        panic!("안쪽 표")
    };
    inner
}

/// (줄, 너비)와 격자 차례.
fn rows(doc: &DocumentCore, nested: bool) -> Vec<Vec<u32>> {
    let (para, path) = find(doc, nested);
    let Control::Table(outer) = &doc.document().sections[0].paragraphs[para].controls[path[0].0]
    else {
        panic!("표")
    };
    let table = if nested {
        let Control::Table(inner) = &outer.cells[0].paragraphs[path[0].2].controls[path[1].0]
        else {
            panic!("안쪽 표")
        };
        inner
    } else {
        outer
    };
    let mut cells: Vec<_> = table.cells.iter().collect();
    cells.sort_by_key(|c| (c.row, c.col));
    let mut rows = vec![Vec::new(); usize::from(table.row_count)];
    for cell in cells {
        rows[usize::from(cell.row)].push(cell.width);
    }
    rows
}

fn ordered(doc: &mut DocumentCore, nested: bool) -> bool {
    table_mut(doc, nested).column_bounds().is_some()
}

fn open(nested: bool) -> DocumentCore {
    if nested {
        let path = format!(
            "{}/tests/fixtures/issue_9146/edge_nested.hwpx",
            env!("CARGO_MANIFEST_DIR")
        );
        return DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    }
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.create_table_ex_native(0, 0, 0, 3, 3, true, Some(&[COL; 3]), None)
        .unwrap();
    doc
}

/// 가운데 줄의 첫 경계를 `delta`만큼 옮긴다(Shift 끌기).
fn drag(doc: &mut DocumentCore, nested: bool, delta: i32) {
    let (para, path) = find(doc, nested);
    let table = table_mut(doc, nested);
    let mut middle: Vec<usize> = (0..table.cells.len())
        .filter(|&i| table.cells[i].row == 1)
        .collect();
    middle.sort_by_key(|&i| table.cells[i].col);
    let json = format!(
        r#"[{{"cellIdx":{},"widthDelta":{delta}}},{{"cellIdx":{},"widthDelta":{}}}]"#,
        middle[0], middle[1], -delta
    );
    doc.resize_table_cells_by_cell_path_native(0, para, &path, &json)
        .unwrap();
}

fn equalize_middle(doc: &mut DocumentCore, nested: bool) -> Result<String, String> {
    let (para, path) = find(doc, nested);
    let last = table_mut(doc, nested).col_count - 1;
    doc.equalize_table_cell_sizes_by_path(0, para, &path, (1, 0, 1, last), CellSizeAxis::Width)
        .map_err(|e| e.to_string())
}

/// 옛 판이 저장한, 열 차례가 뒤바뀐 표. 첫 끌기 뒤 너비만 바꿔 만든다.
fn crossed(nested: bool) -> DocumentCore {
    let mut doc = open(nested);
    drag(&mut doc, nested, 1500);
    let table = table_mut(&mut doc, nested);
    let mut middle: Vec<usize> = (0..table.cells.len())
        .filter(|&i| table.cells[i].row == 1)
        .collect();
    middle.sort_by_key(|&i| table.cells[i].col);
    for (i, delta) in [(middle[0], -3500i64), (middle[1], 3500)] {
        let cell = &mut table.cells[i];
        cell.width = (i64::from(cell.width) + delta) as u32;
        if cell.raw_list_extra.len() >= 4 {
            cell.raw_list_extra[..4].copy_from_slice(&cell.width.to_le_bytes());
        }
    }
    doc
}

fn saved(doc: &DocumentCore) -> [(&'static str, DocumentCore); 2] {
    [
        ("hwp", doc.export_hwp_native().unwrap()),
        ("hwpx", doc.export_hwpx_native().unwrap()),
    ]
    .map(|(name, bytes)| (name, DocumentCore::from_bytes(&bytes).unwrap()))
}

#[test]
fn dragging_one_row_past_another_rows_edge_keeps_the_grid_in_order() {
    for nested in [false, true] {
        let mut doc = open(nested);
        let even = rows(&doc, nested);
        drag(&mut doc, nested, 1500);
        drag(&mut doc, nested, -3500);
        let dragged = rows(&doc, nested);
        assert_eq!(dragged[1][0], even[1][0] - 2000, "중첩={nested}");
        assert_eq!(dragged[1][1], even[1][1] + 2000, "중첩={nested}");
        assert_eq!([&dragged[0], &dragged[2]], [&even[0], &even[2]]);
        assert!(ordered(&mut doc, nested), "중첩={nested}: 열 차례");

        let snapshot = doc.save_snapshot_native();
        equalize_middle(&mut doc, nested).unwrap_or_else(|e| panic!("중첩={nested}: {e}"));
        assert_eq!(rows(&doc, nested), even, "중첩={nested}: 너비 같게");
        for (format, mut reopened) in saved(&doc) {
            assert_eq!(rows(&reopened, nested), even, "중첩={nested} {format}");
            assert!(ordered(&mut reopened, nested), "중첩={nested} {format}");
        }
        doc.restore_snapshot_native(snapshot).unwrap();
        assert_eq!(rows(&doc, nested), dragged, "중첩={nested}: 되돌리기");
    }
}

#[test]
fn documents_saved_with_crossed_columns_can_be_equalized_and_resized() {
    for nested in [false, true] {
        let even = rows(&open(nested), nested);
        let doc = crossed(nested);
        let stored = rows(&doc, nested);
        for (format, mut reopened) in saved(&doc) {
            assert_eq!(rows(&reopened, nested), stored, "중첩={nested} {format}");
            assert!(
                !ordered(&mut reopened, nested),
                "중첩={nested} {format}: 준비"
            );
            let snapshot = reopened.save_snapshot_native();
            equalize_middle(&mut reopened, nested)
                .unwrap_or_else(|e| panic!("중첩={nested} {format}: {e}"));
            assert_eq!(rows(&reopened, nested), even, "중첩={nested} {format}");
            assert!(ordered(&mut reopened, nested), "중첩={nested} {format}");

            // 다시 끌면 뒤바뀐 열 차례도 바로잡고 다른 줄은 그대로 둔다.
            reopened.restore_snapshot_native(snapshot).unwrap();
            assert_eq!(rows(&reopened, nested), stored, "중첩={nested} {format}");
            drag(&mut reopened, nested, 300);
            assert!(
                ordered(&mut reopened, nested),
                "중첩={nested} {format}: 끌기"
            );
            let dragged = rows(&reopened, nested);
            assert_eq!(dragged[1][0], stored[1][0] + 300);
            assert_eq!([&dragged[0], &dragged[2]], [&stored[0], &stored[2]]);
        }
    }
}
