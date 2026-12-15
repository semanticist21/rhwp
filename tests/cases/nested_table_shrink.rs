//! 관계형: 칸 안 표(깊이 2)의 칸 글을 지우면 칸 안 표와 바깥 표가 처음부터 그만큼만 쓴 표 높이로
//! 줄고, 칸 높이(cellSz)로 정한 높이 아래로는 줄지 않는다. HWP·HWPX 저장 뒤에도 같다.
//! 주석 갱신 2026-12-16T12:00:00+09:00. 새 파일.
//! 입력은 메모리에서 공개 편집 API로 만든 표이며 독립 Print의 실물 px 좌표나 golden을 고정하지 않는다.
//! 같은 문서에서 처음부터 만든 표와 견주므로 시각 raw 측정은 비해당이다.
//!
//! 기준(한/글 규칙): 표 높이(sz)는 칸 높이는 그대로 두고 행 내용으로 다시 정한다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use serde_json::Value;

type Step = (usize, usize, usize);

fn ok(text: &str) -> Value {
    let value: Value = serde_json::from_str(text).unwrap();
    assert_eq!(value["ok"], true, "{value}");
    value
}

fn at(path: &[Step], para: usize) -> Vec<Step> {
    let mut path = path.to_vec();
    path.last_mut().unwrap().2 = para;
    path
}

/// 본문 둘째 문단의 1×1 표 칸에 글자처럼 취급한 1×1 표를 넣는다. 반환: (표 문단, 칸 안 표 칸 경로).
fn nested_table() -> (DocumentCore, usize, Vec<Step>) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "앞").unwrap();
    core.split_paragraph_native(0, 0, 1, None).unwrap();
    let table = ok(&core.create_table_native(0, 1, 0, 1, 1).unwrap());
    let parent = table["paraIdx"].as_u64().unwrap() as usize;
    let mut path = vec![(table["controlIdx"].as_u64().unwrap() as usize, 0, 0)];
    let inner = ok(&core
        .create_table_in_cell_by_path_native(0, parent, &path, 0, 1, 1, None, None, true)
        .unwrap());
    path[0].2 = inner["cellParaIdx"].as_u64().unwrap() as usize;
    path.push((inner["controlIdx"].as_u64().unwrap() as usize, 0, 0));
    (core, parent, path)
}

/// 칸 안 표 칸에 `줄{i}` 문단을 `lines` 차례로 잇는다(`줄0`은 첫 문단에 쓴다).
fn write_lines(
    core: &mut DocumentCore,
    parent: usize,
    path: &[Step],
    lines: std::ops::Range<usize>,
) {
    for i in lines {
        if i > 0 {
            let previous = format!("줄{}", i - 1).chars().count();
            ok(&core
                .split_paragraph_in_cell_by_path(0, parent, &at(path, i - 1), previous, None)
                .unwrap());
        }
        ok(&core
            .insert_text_in_cell_by_path(0, parent, &at(path, i), 0, &format!("줄{i}"))
            .unwrap());
    }
}

/// 바깥 표와 칸 안 표의 그린 칸 높이(px).
fn heights(core: &DocumentCore, parent: usize, path: &[Step]) -> [f64; 2] {
    let height = |json: String| {
        let cells: Value = serde_json::from_str(
            &core
                .get_table_cell_bboxes_by_path_native(0, parent, &json)
                .unwrap(),
        )
        .unwrap();
        cells[0]["h"].as_f64().unwrap()
    };
    let outer = format!("[{{\"controlIndex\":{}}}]", path[0].0);
    let inner = format!(
        "[{{\"controlIndex\":{},\"cellIndex\":{},\"cellParaIndex\":{}}},{{\"controlIndex\":{}}}]",
        path[0].0, path[0].1, path[0].2, path[1].0
    );
    [height(outer), height(inner)]
}

fn assert_close(actual: [f64; 2], expected: [f64; 2], label: &str) {
    assert!(
        actual
            .iter()
            .zip(&expected)
            .all(|(a, e)| (a - e).abs() <= 1.0),
        "{label}: {actual:?} != {expected:?}"
    );
}

/// 지운 직후와 HWP·HWPX로 저장해 다시 연 문서의 표 높이와 쪽 수.
fn assert_saved(
    core: &DocumentCore,
    parent: usize,
    path: &[Step],
    expected: ([f64; 2], u32),
    label: &str,
) {
    assert_close(
        heights(core, parent, path),
        expected.0,
        &format!("{label} 지운 직후"),
    );
    assert_eq!(core.page_count(), expected.1, "{label} 지운 직후 쪽 수");
    for (format, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_close(
            heights(&reopened, parent, path),
            expected.0,
            &format!("{label} {format}"),
        );
        assert_eq!(reopened.page_count(), expected.1, "{label} {format} 쪽 수");
    }
}

/// 20·70 문단을 쓴 칸 안 표에서 4 문단만 남기면 처음부터 4 문단만 쓴 표와 같다(70 문단은 3쪽 → 1쪽).
#[test]
fn deleting_nested_cell_text_shrinks_nested_and_outer_tables() {
    let (mut fresh, parent, path) = nested_table();
    write_lines(&mut fresh, parent, &path, 0..4);
    let expected = (heights(&fresh, parent, &path), fresh.page_count());
    assert_eq!(expected.1, 1);
    for n in [20, 70] {
        for logical in [true, false] {
            let (mut core, parent, path) = nested_table();
            write_lines(&mut core, parent, &path, 0..n);
            let grown = heights(&core, parent, &path);
            assert!(
                grown[1] > expected.0[1] + 100.0,
                "{n} 문단 표가 자란다: {grown:?}"
            );
            let cell = at(&path, 3);
            let deleted = if logical {
                core.delete_range_in_cell_logical_by_path(0, parent, &cell, 3, 2, n - 1, 3)
            } else {
                core.delete_range_in_cell_by_path(0, parent, &cell, 3, 2, n - 1, 3)
            };
            ok(&deleted.unwrap());
            assert_saved(
                &core,
                parent,
                &path,
                expected,
                &format!("{n} 문단 논리 API={logical}"),
            );
        }
    }
}

/// 칸 높이를 키운 칸 안 표는 글을 지워도 그 칸 높이 아래로 줄지 않는다.
#[test]
fn nested_table_does_not_shrink_below_its_cell_height() {
    let (mut core, parent, path) = nested_table();
    write_lines(&mut core, parent, &path, 0..4);
    ok(&core
        .resize_table_cells_by_cell_path_native(
            0,
            parent,
            &path,
            r#"[{"cellIdx":0,"heightDelta":15000}]"#,
        )
        .unwrap());
    let resized = heights(&core, parent, &path);
    let pages = core.page_count();
    write_lines(&mut core, parent, &path, 4..20);
    assert!(heights(&core, parent, &path)[1] > resized[1] + 50.0);
    ok(&core
        .delete_range_in_cell_logical_by_path(0, parent, &at(&path, 3), 3, 2, 19, 3)
        .unwrap());
    assert_saved(&core, parent, &path, (resized, pages), "칸 높이 하한");
}
