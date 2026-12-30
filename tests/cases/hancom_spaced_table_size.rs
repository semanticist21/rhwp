//! 한컴 한글 2024(13.0.0.4132)는 셀 간격 s인 표의 크기를 칸 너비 합 + (칸 수 + 1) × s, 줄 높이 합 + (줄 수 + 1) × s로 적는다.
//! 기준 파일은 9000 × 3000 셀 4줄 3칸 표를 한컴에서 만들고, 파일 이름의 편집을 한 뒤 HWP와 HWPX로 저장한 것이다.
//! 같은 편집을 엔진에서 하고 저장하기 전과 HWP·HWPX로 저장해 다시 연 뒤의 표 크기를 한컴이 적은 크기와 견준다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::table::Table;

type Edit = fn(&mut DocumentCore, usize, usize);

fn sample(name: &str) -> DocumentCore {
    let path = format!(
        "{}/tests/fixtures/hancom_spaced_table/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    DocumentCore::from_bytes(&std::fs::read(&path).expect(&path)).expect(&path)
}

fn table(core: &DocumentCore) -> (usize, usize, &Table) {
    core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(para, paragraph)| {
            paragraph
                .controls
                .iter()
                .enumerate()
                .find_map(|(index, control)| match control {
                    Control::Table(table) => Some((para, index, &**table)),
                    _ => None,
                })
        })
        .expect("표")
}

/// 표 속성 창이 보이는 크기. 여러 쪽에 걸친 표는 저장할 값, 곧 첫 쪽 조각의 높이를 보인다.
fn size(core: &DocumentCore) -> (u32, u32) {
    let (para, control, _) = table(core);
    let shown = core.get_table_properties_native(0, para, control).unwrap();
    let shown: serde_json::Value = serde_json::from_str(&shown).unwrap();
    let at = |key: &str| shown[key].as_u64().unwrap() as u32;
    (at("tableWidth"), at("tableHeight"))
}

fn cells(core: &DocumentCore) -> Vec<(u32, u32)> {
    let table = table(core).2;
    table.cells.iter().map(|c| (c.width, c.height)).collect()
}

fn saved(core: &DocumentCore) -> [DocumentCore; 2] {
    [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ]
    .map(|bytes| DocumentCore::from_bytes(&bytes).unwrap())
}

fn spacing(core: &mut DocumentCore, para: usize, control: usize, spacing: i16) {
    core.set_table_properties_native(0, para, control, &format!(r#"{{"cellSpacing":{spacing}}}"#))
        .unwrap();
}

/// (편집 전 파일, 한컴이 같은 편집을 하고 저장한 파일, 편집)
const EDITS: &[(&str, &str, Edit)] = &[
    ("1-s0", "1-s850", |c, p, i| spacing(c, p, i, 850)),
    ("1-s850", "1-s0", |c, p, i| spacing(c, p, i, 0)),
    ("2-merge-s0", "2-merge-then-s850", |c, p, i| {
        spacing(c, p, i, 850)
    }),
    ("2-merge-then-s850", "2-merge-s850-s0", |c, p, i| {
        spacing(c, p, i, 0)
    }),
    ("1-s850", "2-s850-then-merge", |c, p, i| {
        c.merge_table_cells_native(0, p, i, 0, 0, 1, 0).unwrap();
        c.merge_table_cells_native(0, p, i, 3, 1, 3, 2).unwrap();
    }),
    ("2-s850-then-merge", "2-s850-merge-s0", |c, p, i| {
        spacing(c, p, i, 0)
    }),
    ("1-s850", "4-row-added", |c, p, i| {
        c.insert_table_row_native(0, p, i, 3, true).unwrap();
    }),
    ("4-row-added", "4-col-added", |c, p, i| {
        c.insert_table_column_native(0, p, i, 2, true).unwrap();
    }),
    ("4-col-added", "4-row-deleted", |c, p, i| {
        c.delete_table_row_native(0, p, i, 4).unwrap();
    }),
    ("4-row-deleted", "4-back-to-0", |c, p, i| {
        spacing(c, p, i, 0)
    }),
    ("4-row-deleted", "1-s850", |c, p, i| {
        c.delete_table_column_native(0, p, i, 3).unwrap();
    }),
    ("7-typed-s0", "7-typed-s850", |c, p, i| {
        spacing(c, p, i, 850)
    }),
    ("7-typed-s850", "7-typed-s850-to-400", |c, p, i| {
        spacing(c, p, i, 400)
    }),
    // 칸마다 두 줄을 합치면 한컴은 셀이 없어진 줄을 지운다. 간격은 남은 줄 수를 따르고 합친 셀은 그대로다.
    ("8-rows-s0", "8-merged-s0", |c, p, i| {
        for col in 0..3 {
            c.merge_table_cells_native(0, p, i, 1, col, 2, col).unwrap();
        }
    }),
    ("8-merged-s0", "8-merged-s850", |c, p, i| {
        spacing(c, p, i, 850)
    }),
    ("8-merged-s850", "8-merged-s283", |c, p, i| {
        spacing(c, p, i, 283)
    }),
    ("8-merged-s283", "8-merged-s0", |c, p, i| {
        spacing(c, p, i, 0)
    }),
    // 합친 셀에 여덟 줄을 넣어 내용이 셀보다 높다.
    ("8-tall-s0", "8-tall-s850", |c, p, i| spacing(c, p, i, 850)),
    ("8-tall-s850", "8-tall-s283", |c, p, i| {
        spacing(c, p, i, 283)
    }),
    ("8-tall-s283", "8-tall-s0", |c, p, i| spacing(c, p, i, 0)),
];

#[test]
fn edited_spaced_table_is_saved_at_the_size_hancom_writes() {
    let mut wrong = Vec::new();
    for &(from, to, edit) in EDITS {
        for ext in ["hwp", "hwpx"] {
            let mut core = sample(&format!("{from}.{ext}"));
            let (para, control, _) = table(&core);
            edit(&mut core, para, control);
            let hancom = sample(&format!("{to}.{ext}"));
            let [hwp, hwpx] = saved(&core);
            for (kind, reopened) in [("저장 전", core), ("hwp", hwp), ("hwpx", hwpx)] {
                if (size(&reopened), cells(&reopened)) != (size(&hancom), cells(&hancom)) {
                    wrong.push(format!(
                        "{from}.{ext} -> {to}, {kind}: {:?}, 한컴 {:?}\n  {:?}\n  {:?}",
                        size(&reopened),
                        size(&hancom),
                        cells(&reopened),
                        cells(&hancom)
                    ));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

#[test]
fn full_width_merged_rows_keep_their_width_when_spacing_changes() {
    // 모든 줄이 한 셀이면 칸 너비를 병합 셀에서 구한다. 간격을 바꾼 뒤 저장해도 셀 너비와 그 안의 줄이 어긋나지 않는다.
    let mut core = sample("8-rows-s0.hwp");
    let (para, control, _) = table(&core);
    spacing(&mut core, para, control, 850);
    for row in 0..4 {
        core.merge_table_cells_native(0, para, control, row, 0, row, 2)
            .unwrap();
    }
    for value in [283, 850, 0, 283] {
        spacing(&mut core, para, control, value);
        for reopened in saved(&core) {
            assert_eq!(size(&reopened), size(&core), "{value}");
            assert_eq!(cells(&reopened), cells(&core), "{value}");
        }
    }
}

#[test]
fn split_table_is_saved_at_the_height_of_its_first_page() {
    // 여러 쪽에 걸친 표는 첫 쪽에 놓인 줄과 그 줄 수 + 1개의 간격만 적는다.
    for ext in ["hwp", "hwpx"] {
        for (from, to, value) in [
            ("6-long-tac0-s0", "6-long-tac0-s850", 850),
            ("6-long-tac0-s850", "6-long-tac0-s0", 0),
        ] {
            let mut core = sample(&format!("{from}.{ext}"));
            let (para, control, _) = table(&core);
            spacing(&mut core, para, control, value);
            let hancom = size(&sample(&format!("{to}.{ext}")));
            // 저장하기 전에도 같은 높이여야 연 문서와 다시 연 문서가 같은 자리에서 나뉜다.
            assert_eq!(size(&core), hancom, "{from}.{ext} -> {to}");
            for reopened in saved(&core) {
                assert_eq!(size(&reopened), hancom, "{from}.{ext} -> {to}");
                assert_eq!(reopened.page_count(), core.page_count());
            }
        }
        // 줄 수를 바꿔도 첫 쪽에 놓이는 줄 수는 그대로다.
        for edit in [
            (|c, p, i| {
                c.insert_table_row_native(0, p, i, 0, true).unwrap();
            }) as Edit,
            |c, p, i| {
                c.delete_table_row_native(0, p, i, 0).unwrap();
            },
        ] {
            let mut core = sample(&format!("6-long-tac0-s850.{ext}"));
            let before = size(&core);
            let (para, control, _) = table(&core);
            edit(&mut core, para, control);
            for reopened in saved(&core) {
                assert_eq!(size(&reopened), before, "{ext}");
            }
        }
    }
}

#[test]
fn tall_last_row_keeps_its_pages() {
    // 첫 쪽 조각의 높이만 적은 표에서 여러 쪽에 걸친 마지막 행을 그 높이에 맞춰 줄이지 않는다.
    for ext in ["hwp", "hwpx"] {
        let mut core = sample(&format!("6-long-tac0-s0.{ext}"));
        let (para, control, shown) = table(&core);
        let (rows, columns) = (shown.row_count, usize::from(shown.col_count));
        for row in (2..rows).rev() {
            core.delete_table_row_native(0, para, control, row).unwrap();
        }
        for cell in columns..2 * columns {
            core.set_cell_properties_native(0, para, control, cell, r#"{"height":400000}"#)
                .unwrap();
        }
        let pages = core.page_count();
        assert!(pages > 5, "{ext}: {pages}");
        spacing(&mut core, para, control, 850);
        assert!(core.page_count() >= pages, "{ext}");
        for reopened in saved(&core) {
            assert_eq!(reopened.page_count(), core.page_count(), "{ext}");
        }
    }
}

#[test]
fn row_without_stated_height_keeps_its_pages() {
    // 높이를 적지 않은 칸이 있는 표는 첫 쪽 조각만 적으면 다시 열 때 다음 쪽의 빈 줄을 잃는다.
    let path = format!(
        "{}/samples/issue7206/press_release_split_cell_nested_table_no_scripts.hwp",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut core = DocumentCore::from_bytes(&std::fs::read(&path).expect(&path)).expect(&path);
    let (para, control) = (5, 0);
    spacing(&mut core, para, control, 400);
    // 내용이 있던 줄을 지워 여러 쪽에 걸친 빈 줄만 남긴다.
    core.insert_table_row_native(0, para, control, 1, true)
        .unwrap();
    core.delete_table_row_native(0, para, control, 1).unwrap();
    let pages = core.page_count();
    assert!(pages > 10, "{pages}");
    for reopened in saved(&core) {
        assert_eq!(reopened.page_count(), pages);
    }
}

/// 쪽마다 놓인 칸의 (쪽, 위, 아래).
fn drawn_pieces(core: &DocumentCore, para: usize, control: usize) -> Vec<(u64, f64, f64)> {
    let path = format!(r#"[{{"controlIndex":{control},"cellIndex":0,"cellParaIndex":0}}]"#);
    let boxes: serde_json::Value = serde_json::from_str(
        &core
            .get_table_cell_bboxes_by_path_native(0, para, &path)
            .unwrap(),
    )
    .unwrap();
    let mut pieces: Vec<(u64, f64, f64)> = Vec::new();
    for cell in boxes.as_array().unwrap() {
        let page = cell["pageIndex"].as_u64().unwrap();
        let top = cell["y"].as_f64().unwrap();
        let bottom = top + cell["h"].as_f64().unwrap();
        match pieces.iter_mut().find(|piece| piece.0 == page) {
            Some(piece) => *piece = (page, piece.1.min(top), piece.2.max(bottom)),
            None => pieces.push((page, top, bottom)),
        }
    }
    pieces
}

#[test]
fn editing_a_split_table_updates_its_first_page_height() {
    let edited = |edit: &str, ext: &str| {
        let mut core = sample(&format!("6-long-tac0-s850.{ext}"));
        let (para, control, _) = table(&core);
        if edit == "줄 넣기" {
            core.insert_table_row_native(0, para, control, 2, true)
                .unwrap();
            return core;
        }
        for _ in 0..12 {
            let text = "가나다라마바사 ";
            if edit == "미룬 입력" {
                core.insert_text_in_cell_native_deferred_pagination(
                    0, para, control, 0, 0, 0, text,
                )
                .unwrap();
                core.flush_deferred_pagination();
            } else {
                core.insert_text_in_cell_native(0, para, control, 0, 0, 0, text)
                    .unwrap();
            }
        }
        core
    };
    for ext in ["hwp", "hwpx"] {
        let before = size(&sample(&format!("6-long-tac0-s850.{ext}")));
        for edit in ["입력", "미룬 입력", "줄 넣기"] {
            let core = edited(edit, ext);
            let (para, control, _) = table(&core);
            let pieces = drawn_pieces(&core, para, control);
            if edit != "줄 넣기" {
                assert_ne!(size(&core), before, "{ext} {edit}");
            }
            // 첫 쪽에 놓인 줄에 위아래 바깥 간격을 더한 높이다.
            let first = (pieces[0].2 - pieces[0].1) * 75.0 + 2.0 * 850.0;
            assert!(
                (f64::from(size(&core).1) - first).abs() < 20.0,
                "{ext} {edit}: {:?} {first}",
                size(&core)
            );
            for reopened in saved(&core) {
                assert_eq!(size(&reopened), size(&core), "{ext} {edit}");
                assert_eq!(
                    drawn_pieces(&reopened, para, control),
                    pieces,
                    "{ext} {edit}"
                );
            }
        }
    }
}

/// 칸 글이 저장한 높이를 넘는 글자처럼 취급 표는 행을 표 높이에 맞춰 줄인다. 행 사이 간격은 줄지 않는다. 간격까지
/// 줄인 셈으로 재면 쪽을 나눌 때마다 표가 자라고, 그때마다 쪽을 다시 나눠 WASM 스택이 넘쳤다.
#[test]
fn narrowed_inline_table_keeps_its_rows_whatever_the_spacing() {
    const ROWS: usize = 4;
    let made = |width: u32| {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.create_table_ex_native(0, 0, 0, ROWS as u16, 1, true, Some(&[width]), None)
            .unwrap();
        let (para, control, _) = table(&core);
        for cell in 0..ROWS {
            let text = "가나다라마바사아 ".repeat(30);
            core.insert_text_in_cell_native(0, para, control, cell, 0, 0, &text)
                .unwrap();
        }
        core
    };
    let opened = made(40000).export_hwpx_native().unwrap();
    let (para, control, _) = table(&made(40000));
    let narrowed = |gap: i16| {
        let mut core = DocumentCore::from_bytes(&opened).unwrap();
        if gap > 0 {
            spacing(&mut core, para, control, gap);
        }
        let cells: Vec<String> = (0..ROWS)
            .map(|cell| format!(r#"{{"cellIdx":{cell},"widthDelta":-4000,"heightDelta":0}}"#))
            .collect();
        core.resize_table_cells_by_cell_path_native(
            0,
            para,
            &[(control, 0, 0)],
            &format!("[{}]", cells.join(",")),
        )
        .unwrap();
        (size(&core).1, drawn_pieces(&core, para, control))
    };
    let (plain, _) = narrowed(0);
    // 처음부터 그 너비로 만든 표처럼 늘어난 줄을 모두 담는다.
    let whole = saved(&made(36000)).map(|core| size(&core).1);
    assert!(
        whole.iter().all(|height| height.abs_diff(plain) <= 4),
        "{plain} {whole:?}"
    );
    for gap in [75, 150, 300, 850] {
        let gaps = gap as u32 * (ROWS as u32 + 1);
        let (height, drawn) = narrowed(gap);
        assert!(
            height.abs_diff(plain + gaps) <= 4,
            "{gap}: {height} {plain}"
        );
        assert_eq!(drawn.len(), 1);
        // 그린 표도 저장한 높이와 같다. 첫 줄 위와 끝 줄 아래 간격은 칸 밖이다.
        let rows = (drawn[0].2 - drawn[0].1) * 75.0 + 2.0 * f64::from(gap);
        assert!(
            (rows - f64::from(height)).abs() <= 20.0,
            "{gap}: {rows} {height}"
        );
    }
}

/// 여러 쪽에 걸친 간격 있는 표에 글자를 하나씩 친다. 첫 쪽에 놓이는 줄이 칠 때마다 오가지 않고, 저장해 다시 연
/// 문서와 같으며, 되돌리면 처음 높이로 돌아온다. 글꼴에 따라 줄 수가 다르므로 크기를 바꿔 가며 나뉜 표만 본다.
#[test]
#[ignore = "다시 연 문서는 새 문서보다 쪽을 1.3px 낮게 쓴다. 쪽 높이를 하나로 맞추면 켠다"]
fn typing_in_a_split_table_keeps_its_lines_on_their_pages() {
    const KEYS: usize = 6;
    let state = |core: &DocumentCore, para: usize, control: usize| {
        (size(core).1, drawn_pieces(core, para, control))
    };
    let mut split = 0;
    let mut wrong = Vec::new();
    for (rows, chars, gap) in [2u16, 3, 5].into_iter().flat_map(|rows| {
        [330, 390, 450, 510, 570, 640]
            .into_iter()
            .flat_map(move |chars| [75, 850].map(|gap| (rows, chars, gap)))
    }) {
        let mut made = DocumentCore::new_empty();
        made.create_blank_document_native().unwrap();
        made.create_table_ex_native(0, 0, 0, rows, 2, false, None, None)
            .unwrap();
        let (para, control, _) = table(&made);
        let text: String = "가나다라마바사 ".chars().cycle().take(chars).collect();
        for cell in 0..usize::from(rows) * 2 {
            made.insert_text_in_cell_native(0, para, control, cell, 0, 0, &text)
                .unwrap();
        }
        made.set_table_properties_native(
            0,
            para,
            control,
            &format!(r#"{{"cellSpacing":{gap},"pageBreak":2}}"#),
        )
        .unwrap();
        let opened = made.export_hwpx_native().unwrap();
        for deferred in [false, true] {
            let name = format!("{rows}x2 {chars}자 간격 {gap} 미룸 {deferred}");
            let mut core = DocumentCore::from_bytes(&opened).unwrap();
            let mut states = vec![state(&core, para, control)];
            if states[0].1.len() < 2 {
                continue;
            }
            split += 1;
            let before = core.save_snapshot_native();
            for key in 0..KEYS {
                if deferred {
                    core.insert_text_in_cell_native_deferred_pagination(
                        0, para, control, 1, 0, key, "가",
                    )
                    .unwrap();
                    core.flush_deferred_pagination();
                } else {
                    core.insert_text_in_cell_native(0, para, control, 1, 0, key, "가")
                        .unwrap();
                }
                states.push(state(&core, para, control));
            }
            if (states.windows(3)).any(|turn| turn[0] == turn[2] && turn[0] != turn[1]) {
                wrong.push(format!("{name}: 오간다 {states:?}"));
            }
            for reopened in saved(&core) {
                let reopened = state(&reopened, para, control);
                if reopened != states[KEYS] {
                    wrong.push(format!(
                        "{name}: 다시 열면 {reopened:?}, 편집 {:?}",
                        states[KEYS]
                    ));
                }
            }
            // 글자를 하나씩 지우는 것은 되돌리기가 아니다. 다시 연 문서는 새 문서보다 쪽을 1.3px 낮게 쓰므로, 새 문서가
            // 꽉 채워 저장한 줄은 칸을 다시 짜면 다음 쪽으로 간다.
            if !core
                .restore_cell_typing_snapshot_native(before, 0, para, control, 1, 0)
                .unwrap()
            {
                core.flush_deferred_pagination();
            }
            let undone = state(&core, para, control);
            if undone != states[0] {
                wrong.push(format!("{name}: 되돌리면 {undone:?}, 처음 {:?}", states[0]));
            }
        }
    }
    assert!(split >= 40, "나뉜 표 {split}");
    assert!(wrong.is_empty(), "{split}개 중\n{}", wrong.join("\n"));
}
