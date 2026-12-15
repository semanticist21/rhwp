//! 관계형. 칸 안의 표와 머리말 표의 표 나누기·표 붙이기·표 옮기기를 셀 경로로 한다(한컴 표 나누기·붙이기
//! 도움말에는 칸 안 표의 제한이 없다). 기준: 경로의 표만 둘로 나뉘거나 다시 하나가 되고 바깥 표는 그대로이며,
//! HWP·HWPX 저장 뒤에도 남는다. 칸 안 표를 옮기면 그린 표도 옮긴 오프셋만큼 옮겨진다.
//! 주석 갱신 2026-12-11 20:36 KST (직전 파일 변경 628e956ddc, 2026-12-11 12:01:12 +0900).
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

/// `path` 표의 첫 칸 상자 (x, y, 높이) px.
fn first_cell_box(d: &DocumentCore, para: usize, path: &str) -> (f64, f64, f64) {
    let boxes = d.get_table_cell_bboxes_by_path_native(0, para, path);
    let boxes: Vec<serde_json::Value> = serde_json::from_str(&boxes.unwrap()).unwrap();
    let first = boxes.iter().find(|b| b["cellIdx"] == 0).unwrap();
    let px = |key: &str| first[key].as_f64().unwrap();
    (px("x"), px("y"), px("h"))
}

/// 본문 표를 복사해 1×2 표의 가운데 정렬 첫 칸에 붙인, 글자처럼 취급하지 않는 4×2 중첩 표를
/// 나눴다 붙인 뒤 옮긴다. 세로 오프셋은 칸 내용을 그만큼 키우므로 행도 같이 자라 그린 표는
/// 옮긴 오프셋(300·600 HU = 4·8 px)만큼 옮겨진다. 행 높이 측정이 이 오프셋을 빼면 정렬만
/// 자란 내용을 보고 표가 절반(4 px)만 내려가고, 크게 옮기면 뒤 문단의 표가 칸 아래에서 잘렸다.
#[test]
fn pasted_nested_table_moves_by_its_offset_after_split_and_attach() {
    let mut d = DocumentCore::new_empty();
    d.create_blank_document_native().unwrap();
    d.insert_text_native(0, 0, 0, "머리").unwrap();
    d.split_paragraph_native(0, 0, 2, None).unwrap();
    d.create_table_native(0, 1, 0, 4, 2).unwrap();
    d.insert_text_in_cell_native(0, 1, 0, 0, 0, 0, "안쪽")
        .unwrap();
    d.create_table_native(0, 2, 0, 1, 2).unwrap();
    // 붙일 표를 바깥 칸 폭에 맞게 줄인다(앱 표본과 같은 줄임).
    let shrink: Vec<_> = (0..8)
        .map(|i| serde_json::json!({"cellIdx": i, "widthDelta": -11281 - i % 2}))
        .collect();
    let shrink = serde_json::to_string(&shrink).unwrap();
    d.resize_table_cells_by_cell_path_native(0, 1, &[(0, 0, 0)], &shrink)
        .unwrap();
    // 논리 축에서 표만 든 문단의 0은 개체 앞 경계라 끝 문단 표가 빠진다. 글자 자리 복사로 두 표를 담는다.
    d.copy_selection_native(0, 1, 0, 2, 0).unwrap();
    d.paste_internal_in_cell_native(0, 2, 0, 0, 0, 0).unwrap();
    let para = 2;
    let path = [(0, 0, 0), (0, 0, 0)];
    assert_eq!(table_rows(container(&d, para, &path[..1])), [4, 1]);
    let back = [(0, 0, 0), (0, 4, 0)];
    d.split_table_by_path_native(0, para, &back, 2).unwrap();
    d.merge_table_with_next_by_path_native(0, para, &path)
        .unwrap();
    assert_eq!(table_rows(container(&d, para, &path[..1])), [4, 1]);
    let common = |d: &DocumentCore| {
        container(d, para, &path[..1])
            .iter()
            .flat_map(|p| &p.controls)
            .find_map(|c| match c {
                Control::Table(t) => Some((t.common.treat_as_char, t.common.vertical_offset)),
                _ => None,
            })
            .unwrap()
    };
    let (treat_as_char, start) = common(&d);
    assert!(!treat_as_char, "글자처럼 취급하지 않는 표");
    let moved = r#"[{"controlIndex":0,"cellIndex":0,"cellParaIndex":0},{"controlIndex":0}]"#;
    // 같은 칸 다음 문단에 붙은 1×2 표와 바깥 표.
    let next = r#"[{"controlIndex":0,"cellIndex":0,"cellParaIndex":1},{"controlIndex":0}]"#;
    let outer = r#"[{"controlIndex":0}]"#;
    let before = first_cell_box(&d, para, moved);
    let next_before = first_cell_box(&d, para, next);
    d.move_table_offset_by_path(0, para, &path, 300, 600)
        .unwrap();
    let after = first_cell_box(&d, para, moved);
    assert_eq!(common(&d).1 as i32 - start as i32, 600, "세로 오프셋");
    let (dx, dy) = (after.0 - before.0, after.1 - before.1);
    assert!((dx - 4.0).abs() < 0.5, "가로 4px: {before:?} → {after:?}");
    assert!((dy - 8.0).abs() < 0.5, "세로 8px: {before:?} → {after:?}");
    // 크게 옮겨도 행이 자라 뒤 표는 온전한 높이로 바깥 칸 안에 남는다.
    d.move_table_offset_by_path(0, para, &path, 0, 2400)
        .unwrap();
    let far = first_cell_box(&d, para, moved);
    assert!(
        (far.1 - before.1 - 40.0).abs() < 0.5,
        "세로 40px: {before:?} → {far:?}"
    );
    let next_far = first_cell_box(&d, para, next);
    let outer_far = first_cell_box(&d, para, outer);
    assert!(
        (next_far.2 - next_before.2).abs() < 0.5,
        "뒤 표 높이: {next_before:?} → {next_far:?}"
    );
    assert!(
        next_far.1 + next_far.2 <= outer_far.1 + outer_far.2 + 0.5,
        "뒤 표가 바깥 칸 안: {next_far:?} / {outer_far:?}"
    );
}
