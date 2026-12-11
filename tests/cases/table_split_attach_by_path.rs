//! 관계형. 칸 안의 표와 머리말 표의 표 나누기·표 붙이기·표 옮기기를 셀 경로로 한다(한컴 표 나누기·붙이기
//! 도움말에는 칸 안 표의 제한이 없다). 기준: 경로의 표만 둘로 나뉘거나 다시 하나가 되고 바깥 표는 그대로이며,
//! HWP·HWPX 저장 뒤에도 남는다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;

type Path = Vec<(usize, usize, usize)>;

fn path_of(json: &str) -> Path {
    let v: serde_json::Value = serde_json::from_str(json).unwrap();
    v["cellPath"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let n = |k: &str| e[k].as_u64().unwrap() as usize;
            (n("controlIndex"), n("cellIndex"), n("cellParaIndex"))
        })
        .collect()
}

/// 경로의 앞 마디들이 가리키는 칸(머리말) 문단 목록.
fn container<'a>(
    core: &'a DocumentCore,
    para: usize,
    outer: &[(usize, usize, usize)],
) -> &'a [Paragraph] {
    let mut p = &core.document().sections[0].paragraphs[para];
    let mut list: &[Paragraph] = &[];
    for (i, &(ctrl, cell, cell_para)) in outer.iter().enumerate() {
        let c = &p.controls[ctrl];
        list = match c {
            Control::Table(t) => &t.cells[cell].paragraphs,
            Control::Header(_) | Control::Footer(_) => c.header_footer_paragraphs().unwrap(),
            _ => panic!("경로 마디"),
        };
        if i + 1 < outer.len() {
            p = &list[cell_para];
        }
    }
    list
}

/// 칸 문단 목록에 든 표마다 줄 수.
fn table_rows(list: &[Paragraph]) -> Vec<u16> {
    list.iter()
        .flat_map(|p| &p.controls)
        .filter_map(|c| match c {
            Control::Table(t) => Some(t.row_count),
            _ => None,
        })
        .collect()
}

fn first_table(core: &DocumentCore) -> (usize, usize) {
    core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(pi, p)| {
            p.controls
                .iter()
                .position(|c| matches!(c, Control::Table(_)))
                .map(|ci| (pi, ci))
        })
        .unwrap()
}

/// 1×1 본문 표의 칸에 4×2 표를 만든다. (본문 표 문단, 안쪽 표 첫 칸 경로)
fn nested(treat_as_char: bool) -> (DocumentCore, usize, Path) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.create_table_native(0, 0, 0, 1, 1).unwrap();
    let (para, ctrl) = first_table(&core);
    let made = core
        .create_table_in_cell_by_path_native(
            0,
            para,
            &[(ctrl, 0, 0)],
            0,
            4,
            2,
            None,
            None,
            treat_as_char,
        )
        .unwrap();
    (core, para, path_of(&made))
}

/// 머리말에 4×2 표를 만든다. (머리말을 가진 본문 문단, 머리말 표 첫 칸 경로)
fn header() -> (DocumentCore, usize, Path) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let hf: serde_json::Value =
        serde_json::from_str(&core.create_header_footer_native(0, true, 0).unwrap()).unwrap();
    let (pi, ci) = (
        hf["paraIndex"].as_u64().unwrap() as usize,
        hf["controlIndex"].as_u64().unwrap() as usize,
    );
    let made = core
        .create_table_in_cell_by_path_native(0, pi, &[(ci, 0, 0)], 0, 4, 2, None, None, true)
        .unwrap();
    (core, pi, path_of(&made))
}

fn reopened(core: &DocumentCore) -> Vec<(&'static str, DocumentCore)> {
    [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ]
    .into_iter()
    .map(|(name, bytes)| (name, DocumentCore::from_bytes(&bytes).unwrap()))
    .collect()
}

fn split_then_attach(mut core: DocumentCore, para: usize, path: Path) {
    let outer = &path[..path.len() - 1];
    let body_tables = |core: &DocumentCore| table_rows(&core.document().sections[0].paragraphs);
    let body_before = body_tables(&core);
    assert_eq!(table_rows(container(&core, para, outer)), [4]);

    let r = core.split_table_by_path_native(0, para, &path, 1).unwrap();
    let v: serde_json::Value = serde_json::from_str(&r).unwrap();
    let host = outer[outer.len() - 1].2;
    assert_eq!(v["backParaIdx"].as_u64().unwrap() as usize, host + 2, "{r}");
    let list = container(&core, para, outer);
    assert_eq!(table_rows(list), [1, 3], "앞 표 1줄, 뒤 표 3줄");
    assert!(list[host + 1].controls.is_empty(), "두 표 사이에 빈 문단");
    assert_eq!(
        list.iter().filter(|p| p.char_count_msb).count(),
        1,
        "끝 표시는 마지막 문단에만"
    );
    assert!(list.last().unwrap().char_count_msb);
    assert_eq!(body_tables(&core), body_before, "바깥 표는 그대로");
    for (name, doc) in reopened(&core) {
        assert_eq!(
            table_rows(container(&doc, para, outer)),
            [1, 3],
            "{name} 다시 열기"
        );
    }

    let r = core
        .merge_table_with_next_by_path_native(0, para, &path)
        .unwrap();
    assert!(r.contains("\"rowCount\":4"), "{r}");
    let list = container(&core, para, outer);
    assert_eq!(table_rows(list), [4], "다시 한 표");
    assert_eq!(list.len(), host + 2, "사이 문단과 뒤 표 문단이 빠진다");
    assert_eq!(body_tables(&core), body_before, "바깥 표는 그대로");
    for (name, doc) in reopened(&core) {
        assert_eq!(
            table_rows(container(&doc, para, outer)),
            [4],
            "{name} 붙인 뒤"
        );
    }
}

#[test]
fn nested_table_split_and_attach_by_path() {
    let (core, para, path) = nested(true);
    split_then_attach(core, para, path);
}

#[test]
fn header_table_split_and_attach_by_path() {
    let (core, para, path) = header();
    split_then_attach(core, para, path);
}

#[test]
fn nested_table_split_refuses_first_row_and_keeps_document() {
    let (mut core, para, path) = nested(true);
    let before = core.export_hwp_native().unwrap();
    assert!(core.split_table_by_path_native(0, para, &path, 0).is_err());
    assert!(
        core.merge_table_with_next_by_path_native(0, para, &path)
            .is_err(),
        "붙일 표 없음"
    );
    assert_eq!(core.export_hwp_native().unwrap(), before);
}

#[test]
fn nested_table_offset_moves_by_path() {
    let (mut core, para, path) = nested(false);
    let offsets = |core: &DocumentCore| {
        let list = container(core, para, &path[..1]);
        list.iter()
            .flat_map(|p| &p.controls)
            .find_map(|c| match c {
                Control::Table(t) => Some((
                    t.common.horizontal_offset as i32,
                    t.common.vertical_offset as i32,
                )),
                _ => None,
            })
            .unwrap()
    };
    let (h, v) = offsets(&core);
    core.move_table_offset_by_path(0, para, &path, 300, -200)
        .unwrap();
    assert_eq!(offsets(&core), (h + 300, v - 200));
    for (name, doc) in reopened(&core) {
        assert_eq!(offsets(&doc), (h + 300, v - 200), "{name} 다시 열기");
    }
}

#[test]
fn nested_table_rewrite_by_path_relayouts_and_saves() {
    let (mut core, para, path) = nested(true);
    core.edit_nested_table_by_path(0, para, &path, |table| {
        table.cells.swap(0, 1);
        let (a, b) = (table.cells[0].col, table.cells[1].col);
        table.cells[0].col = b;
        table.cells[1].col = a;
        table.cells.sort_by_key(|c| (c.row, c.col));
        table.rebuild_grid();
        Ok(())
    })
    .unwrap();
    assert!(core
        .edit_nested_table_by_path(0, para, &path[..1], |_| Ok(()))
        .is_err());
    for (name, doc) in reopened(&core) {
        assert_eq!(table_rows(container(&doc, para, &path[..1])), [4], "{name}");
    }
}
