//! 관계형. 줄·칸 끼워 넣기로 붙인 셀 블록은 옆 줄이 통째로 병합된 줄(합계 줄 등)이어도 복사한 칸 그대로 들어간다.
//! 끼운 줄은 한컴처럼 옆 줄의 병합을 물려받는데, 그 병합이 남아 붙인 글을 한 칸에 몰아넣거나
//! `셀 (r,c) span (1,3)이 병합 범위를 벗어납니다` 오류로 끼우다 만 줄을 남겼다. 원래 병합은 그대로 둔다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::table::Table;

/// (줄, 칸, 줄 병합, 칸 병합, 글)
type Cells = Vec<(u16, u16, u16, u16, String)>;

fn table(core: &DocumentCore) -> (usize, usize, &Table) {
    core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(p, para)| {
            para.controls
                .iter()
                .enumerate()
                .find_map(|(c, control)| match control {
                    Control::Table(table) => Some((p, c, &**table)),
                    _ => None,
                })
        })
        .unwrap()
}

fn cells(core: &DocumentCore) -> Cells {
    let mut out: Cells = table(core)
        .2
        .cells
        .iter()
        .map(|c| {
            (
                c.row,
                c.col,
                c.row_span,
                c.col_span,
                c.paragraphs[0].text.clone(),
            )
        })
        .collect();
    out.sort();
    out
}

/// 3×3 표의 가운데 줄(`rows`) 또는 가운데 칸을 하나로 병합한다.
fn merged_middle(rows: bool) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.create_table_native(0, 0, 0, 3, 3).unwrap();
    let (para, control, _) = table(&core);
    for cell in 0..9 {
        let text = format!("{}{}", ["가", "나", "다"][cell / 3], cell % 3 + 1);
        if (rows && cell / 3 == 1) || (!rows && cell % 3 == 1) {
            continue;
        }
        core.insert_text_in_cell_native(0, para, control, cell, 0, 0, &text)
            .unwrap();
    }
    let (r0, c0, r1, c1) = if rows { (1, 0, 1, 2) } else { (0, 1, 2, 1) };
    core.merge_table_cells_native(0, para, control, r0, c0, r1, c1)
        .unwrap();
    core
}

#[test]
fn block_inserted_beside_a_merged_line_keeps_its_own_cells() {
    for (mode, rows) in [
        ("up", true),
        ("down", true),
        ("left", false),
        ("right", false),
    ] {
        let mut core = merged_middle(rows);
        let (para, control, _) = table(&core);
        // 첫 줄(칸)을 복사해 병합한 가운데 줄(칸) 옆에 끼운다.
        let (r1, c1) = if rows { (0, 2) } else { (2, 0) };
        core.copy_table_cells_native(0, para, control, 0, 0, r1, c1)
            .unwrap();
        let before = cells(&core);
        // 스냅샷이 글자·개체에 자리 표지를 준 뒤 끼운다. 끼운 셀은 복사한 셀의 표지를 지니지 않는다.
        core.save_snapshot_native();
        core.paste_table_cells_native(0, para, control, rows.into(), (!rows).into(), mode)
            .unwrap_or_else(|e| panic!("{mode}: {e}"));
        core.check_position_marks_native()
            .unwrap_or_else(|e| panic!("{mode}: {e}"));

        // 끼운 자리 뒤의 원래 셀은 한 줄(칸)씩 밀리고, 끼운 줄에는 복사한 셀이 그대로 있다.
        let at = if matches!(mode, "up" | "left") { 1 } else { 2 };
        let mut expected: Cells = before
            .iter()
            .cloned()
            .map(|(r, c, rs, cs, text)| {
                if rows && r >= at {
                    (r + 1, c, rs, cs, text)
                } else if !rows && c >= at {
                    (r, c + 1, rs, cs, text)
                } else {
                    (r, c, rs, cs, text)
                }
            })
            .collect();
        expected.extend(before.iter().filter_map(|(r, c, rs, cs, text)| {
            let copied = if rows { *r == 0 } else { *c == 0 };
            copied.then(|| {
                if rows {
                    (at, *c, *rs, *cs, text.clone())
                } else {
                    (*r, at, *rs, *cs, text.clone())
                }
            })
        }));
        expected.sort();
        assert_eq!(cells(&core), expected, "{mode}");
        for (format, bytes) in [
            ("HWP", core.export_hwp_native().unwrap()),
            ("HWPX", core.export_hwpx_native().unwrap()),
        ] {
            let reopened = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(cells(&reopened), expected, "{mode} {format}");
        }
    }
}

/// 병합한 줄 자체를 끼우면 블록의 병합이 그대로 다시 생긴다. 여러 줄도 끼운다.
#[test]
fn merged_blocks_are_inserted_with_their_own_merges() {
    let mut core = merged_middle(true);
    let (para, control, _) = table(&core);
    core.copy_table_cells_native(0, para, control, 0, 0, 1, 2)
        .unwrap();
    core.paste_table_cells_native(0, para, control, 1, 0, "down")
        .unwrap();
    let shape: Vec<_> = cells(&core)
        .into_iter()
        .map(|(r, c, rs, cs, _)| (r, c, rs, cs))
        .collect();
    let single = |r| (0..3).map(move |c| (r, c, 1, 1));
    let expected: Vec<_> = single(0)
        .chain([(1, 0, 1, 3)])
        .chain(single(2))
        .chain([(3, 0, 1, 3)])
        .chain(single(4))
        .collect();
    assert_eq!(shape, expected);
}
