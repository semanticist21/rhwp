//! 표를 고친 뒤 화면의 쪽 수, 표 높이, 글이 HWP와 HWPX로 저장했다 다시 연 문서와 같고 줄거나 사라지지 않는지
//! 본다. 표 높이는 한컴 12.30이 같은 편집 뒤 저장한 값과 견준다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::LineSeg;
use rhwp::model::table::{Cell, Table};
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

type At = (usize, usize, usize);

fn open(path: &str) -> DocumentCore {
    let bytes = std::fs::read(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap();
    DocumentCore::from_bytes(&bytes).unwrap()
}

fn table(core: &DocumentCore, (section, para, control): At) -> &Table {
    match &core.document().sections[section].paragraphs[para].controls[control] {
        Control::Table(table) => table,
        _ => panic!("표가 아닙니다"),
    }
}

/// 칸이 둘 이상인 첫 표.
fn first_table(core: &DocumentCore) -> At {
    for (section, body) in core.document().sections.iter().enumerate() {
        for (para, host) in body.paragraphs.iter().enumerate() {
            for (control, item) in host.controls.iter().enumerate() {
                if matches!(item, Control::Table(table) if table.cells.len() > 1) {
                    return (section, para, control);
                }
            }
        }
    }
    panic!("표가 없습니다");
}

/// 화면, HWP 저장본, HWPX 저장본에서 읽은 값.
fn everywhere<T>(core: &DocumentCore, read: impl Fn(&DocumentCore) -> T) -> [T; 3] {
    [
        read(core),
        read(&DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap()),
        read(&DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap()),
    ]
}

#[test]
fn a_table_split_over_pages_keeps_the_height_of_its_first_page() {
    // 한컴은 쪽을 넘는 표의 높이로 첫 쪽에 놓인 조각만 적고, 칸을 넣어도 그대로 둔다.
    for (path, at, height) in [
        (
            "samples/issue8501/child_product_safety_rule.hwp",
            (1, 28, 0),
            11529,
        ),
        (
            "samples/hwpx/21761835_jeonjik_exemption_table.hwpx",
            (0, 4, 0),
            61523,
        ),
        // 칸 높이도 조각만큼만 적힌 표.
        (
            "samples/issue6854/70833-electrical-safety-rule-regulatory-analysis.hwp",
            (0, 15, 0),
            69863,
        ),
        (
            "samples/issue9272/trade-remedy-decree-table-tail-empty-lines.hwpx",
            (0, 31, 0),
            65758,
        ),
    ] {
        let heights = |core: &DocumentCore| everywhere(core, |core| table(core, at).common.height);
        let (section, para, control) = at;
        let mut core = open(path);
        core.insert_table_column_native(section, para, control, 0, true)
            .unwrap();
        assert_eq!(heights(&core), [height; 3], "{path} 칸 넣기");
        let mut core = open(path);
        core.insert_text_in_cell_native(section, para, control, 0, 0, 0, "가")
            .unwrap();
        assert_eq!(heights(&core), [height; 3], "{path} 글자 넣기");
        core.apply_char_format_in_cell_native(
            section,
            para,
            control,
            0,
            0,
            0,
            1,
            r#"{"fontSize":800}"#,
        )
        .unwrap();
        assert_eq!(heights(&core), [height; 3], "{path} 글자 크기");
        let mut core = open(path);
        core.insert_table_row_native(section, para, control, 0, true)
            .unwrap();
        core.delete_table_row_native(section, para, control, 1)
            .unwrap();
        assert_eq!(heights(&core), [height; 3], "{path} 줄 넣고 지우기");
    }
}

fn runs(core: &DocumentCore, page: u32) -> Vec<serde_json::Value> {
    let layout = core.get_page_text_layout_native(page).unwrap();
    let layout: serde_json::Value = serde_json::from_str(&layout).unwrap();
    layout["runs"].as_array().unwrap().clone()
}

/// 표에 그린 글자 수와 문서에 든 글자 수. 칸 안의 표, 빈칸, 종이 아래로 나간 글은 세지 않고, 되풀이한 머리
/// 행만 한 번 센다. 다른 칸의 글을 두 번 그리면 그린 수가 더 많다.
fn drawn_and_written(core: &DocumentCore, at: At) -> (usize, usize) {
    let count = |text: &str| text.chars().filter(|c| !c.is_whitespace()).count();
    let mut drawn = 0;
    let mut headers = std::collections::HashSet::new();
    for page in 0..core.page_count() {
        let info: serde_json::Value =
            serde_json::from_str(&core.get_page_info_native(page).unwrap()).unwrap();
        for run in runs(core, page) {
            if run["parentParaIdx"] == at.1
                && run["controlIdx"] == at.2
                && run["cellPath"].as_array().unwrap().len() == 1
                && run["y"].as_f64() < info["height"].as_f64()
            {
                let cell = run["cellPath"][0]["cellIndex"].as_u64().unwrap() as usize;
                let place = (run["cellPath"].to_string(), run["charStart"].to_string());
                if !table(core, at).cells[cell].is_header || headers.insert(place) {
                    drawn += count(run["text"].as_str().unwrap());
                }
            }
        }
    }
    let written = (table(core, at).cells.iter())
        .flat_map(|cell| &cell.paragraphs)
        .map(|para| count(&para.text))
        .sum();
    (drawn, written)
}

#[test]
fn a_merged_cell_ending_on_a_split_row_shows_all_its_text() {
    let path = "tests/fixtures/issue6935/18179365_high_voltage_collision.hwp";
    let at = (0, 0, 2);
    let check = |core: &DocumentCore, edit: &str| {
        for (drawn, written) in everywhere(core, |core| drawn_and_written(core, at)) {
            assert_eq!(drawn, written, "{edit}");
        }
    };
    let mut core = open(path);
    core.insert_table_row_native(0, 0, 2, 0, true).unwrap();
    check(&core, "줄 넣기");
    for size in [800, 3000] {
        let mut core = open(path);
        for para in 0..table(&core, at).cells[11].paragraphs.len() {
            let end = table(&core, at).cells[11].paragraphs[para]
                .text
                .chars()
                .count();
            let format = format!(r#"{{"fontSize":{size}}}"#);
            core.apply_char_format_in_cell_native(0, 0, 2, 11, para, 0, end, &format)
                .unwrap();
        }
        check(&core, &format!("글자 크기 {size}"));
    }
}

#[test]
fn a_picture_taller_than_the_page_does_not_stop_a_merged_cell() {
    // 되풀이하는 머리 행을 뺀 자리보다 큰 그림이 여러 쪽에 걸친 병합 칸에 있다. 화면은 같은 줄을 끝없이
    // 다시 열었고, 다시 연 문서는 남은 글을 한 쪽 아래로 밀어 냈다.
    let mut core = open("samples/issue10187/pps_design_eval_guideline_comparison.hwp");
    let at = first_table(&core);
    let loaded = drawn_and_written(&core, at);
    core.insert_table_row_native(at.0, at.1, at.2, 0, true)
        .unwrap();
    assert_eq!(
        everywhere(&core, |core| drawn_and_written(core, at)),
        [loaded; 3]
    );
    // 한컴은 47쪽이다. 병합 칸이 옆 행이 끝날 때까지 그림을 미루고 옛 쪽 맨 앞이 저장본에 남아 59·67·67쪽이었다.
    let pages = everywhere(&core, DocumentCore::page_count);
    assert!(pages.iter().all(|&count| count <= 51), "{pages:?}");
    // 쪽보다 큰 하위 표의 끝 줄 "- 삭제"도 바깥 칸에서 잘리지 않는다.
    let cut = everywhere(&core, |core| {
        (17..30)
            .flat_map(|page| {
                let tree = core.build_page_render_tree(page).unwrap();
                texts_with_outer_cell_bottom(&tree.root, None)
            })
            .filter(|(text, bottom, cell)| text.contains("삭제") && *bottom > cell + 1.0)
            .collect::<Vec<_>>()
    });
    assert_eq!(cut, [vec![], vec![], vec![]]);
}

#[test]
#[ignore = "한컴 2024는 41쪽, 우리는 화면 45쪽에 다시 열면 53쪽이다. 쪽 나눔 재설계에서 고친다"]
fn splitting_a_cell_into_rows_moves_the_pages_after_it() {
    // 한컴 2024는 머리 줄이 550 높아져 쪽마다 한 줄을 넘기고 41쪽이다. 화면은 옛 쪽 자리에서 다시 끊어 54쪽이었다.
    let mut core = open("samples/issue10187/pps_design_eval_guideline_comparison.hwp");
    let at = first_table(&core);
    core.split_table_cell_into_native(at.0, at.1, at.2, 0, 0, 2, 2, false, true)
        .unwrap();
    assert_eq!(everywhere(&core, DocumentCore::page_count), [41; 3]);
}

#[test]
#[ignore = "한컴 2024는 39쪽, 우리는 화면 41쪽에 다시 열면 39쪽이다. 쪽 나눔 재설계에서 고친다"]
fn a_column_put_into_a_split_table_keeps_the_page_starts() {
    let mut core = open("samples/issue10187/pps_design_eval_guideline_comparison.hwp");
    let at = first_table(&core);
    core.insert_table_column_native(at.0, at.1, at.2, 0, true)
        .unwrap();
    assert_eq!(everywhere(&core, DocumentCore::page_count), [39; 3]);
}

#[test]
#[ignore = "화면이 38쪽이고 26쪽의 117줄이 종이 아래에 그려진다. 병합 전에도 같은 줄이 그랬다. 쪽 나눔 재설계에서 고친다"]
fn an_edit_that_moves_no_line_keeps_the_page_starts() {
    // 화면이 첫 쪽의 가장 짧은 칸에 맞춰 옆 칸의 끝 줄을 넘겨, 뒤 쪽이 모두 어긋나 글자 하나만 넣어도 40쪽이었다.
    let mut core = open("samples/issue10187/pps_design_eval_guideline_comparison.hwp");
    core.insert_text_native(0, 1, 0, "가").unwrap();
    assert_eq!(everywhere(&core, DocumentCore::page_count), [39; 3]);
}

/// 표 안의 글마다 (글, 글의 아랫변, 가장 바깥 칸의 아랫변).
fn texts_with_outer_cell_bottom(node: &RenderNode, cell: Option<f64>) -> Vec<(String, f64, f64)> {
    let bottom = node.bbox.y + node.bbox.height;
    let (cell, own) = match &node.node_type {
        RenderNodeType::TableCell(_) => (cell.or(Some(bottom)), None),
        RenderNodeType::TextRun(run) => (cell, cell.map(|cell| (run.text.clone(), bottom, cell))),
        _ => (cell, None),
    };
    (own.into_iter())
        .chain((node.children.iter()).flat_map(|child| texts_with_outer_cell_bottom(child, cell)))
        .collect()
}

#[test]
fn a_paragraph_that_does_not_fit_after_a_pushed_page_moves_on() {
    // 줄을 넣어 밀린 쪽의 끝에서 덜 센 줄간격이 쌓여, 제목이 본문 아래에 그려졌다.
    let mut core = open("samples/hwp3-sample16-hwp5.hwp");
    let at = first_table(&core);
    core.insert_table_row_native(at.0, at.1, at.2, 0, true)
        .unwrap();
    let page = |core: &DocumentCore| {
        (0..core.page_count()).find(|&page| {
            (runs(core, page).iter())
                .any(|run| run["paraIdx"] == 192 && run["parentParaIdx"].is_null())
        })
    };
    assert_eq!(everywhere(&core, page), [Some(7); 3]);
}

#[test]
fn rows_put_into_a_split_table_save_the_height_of_its_new_first_page() {
    // 한컴 12.30은 이 문서에 줄을 하나, 둘, 넷 넣어도 표 높이를 68317로 적는다. 우리는 넣은 줄을 모두 더해
    // 134299, 200600, 333200으로 적었다. 조각의 높이는 화소에서 되돌린 값이라 조금 다르다.
    for rows in [1, 2, 4] {
        let mut core = open("samples/task2097/rowbreak_midpage_declared_fits.hwpx");
        let at = first_table(&core);
        for _ in 0..rows {
            core.insert_table_row_native(at.0, at.1, at.2, 0, false)
                .unwrap();
        }
        let [_, saved @ ..] = everywhere(&core, |core| table(core, at).common.height);
        assert!(
            saved.iter().all(|height| height.abs_diff(68317) <= 75),
            "{rows} {saved:?}"
        );
    }
    // 넣은 줄을 되돌리면 처음 저장본과 같다.
    let mut core = open("samples/task2097/rowbreak_midpage_declared_fits.hwpx");
    let at = first_table(&core);
    let before = core.export_hwp_native().unwrap();
    let snapshot = core.save_snapshot_native();
    core.insert_table_row_native(at.0, at.1, at.2, 0, true)
        .unwrap();
    core.restore_snapshot_native(snapshot).unwrap();
    assert!(core.export_hwp_native().unwrap() == before, "되돌림");
    // 덧셈으로 적은 높이로 다시 열면 여섯째 쪽의 줄 하나가 밀려 한 쪽이 늘었다.
    let mut core = open("samples/table-final-blank-page/final-blank-after-table.hwpx");
    let at = first_table(&core);
    core.insert_table_row_native(at.0, at.1, at.2, 0, true)
        .unwrap();
    assert_eq!(everywhere(&core, DocumentCore::page_count), [9; 3]);
}

/// 모든 표 칸(칸 안의 표까지)에 그린 글자 수와 문서에 든 글자 수. 빈칸과 종이 아래로 나간 글은 세지 않는다.
fn table_text_drawn_and_written(core: &DocumentCore) -> (usize, usize) {
    fn written(paragraphs: &[rhwp::model::paragraph::Paragraph]) -> usize {
        (paragraphs.iter().flat_map(|para| &para.controls))
            .filter_map(|control| match control {
                Control::Table(table) => Some(table),
                _ => None,
            })
            .flat_map(|table| &table.cells)
            .map(|cell| {
                let own = (cell.paragraphs.iter())
                    .flat_map(|para| para.text.chars())
                    .filter(|c| !c.is_whitespace())
                    .count();
                own + written(&cell.paragraphs)
            })
            .sum()
    }
    let mut drawn = 0;
    for page in 0..core.page_count() {
        let info: serde_json::Value =
            serde_json::from_str(&core.get_page_info_native(page).unwrap()).unwrap();
        drawn += (runs(core, page).iter())
            .filter(|run| run["cellPath"].is_array() && run["y"].as_f64() < info["height"].as_f64())
            .flat_map(|run| run["text"].as_str().unwrap().chars())
            .filter(|c| !c.is_whitespace())
            .count();
    }
    let sections = &core.document().sections;
    (drawn, sections.iter().map(|s| written(&s.paragraphs)).sum())
}

#[test]
fn an_edit_in_one_table_keeps_all_text_of_the_tables_after_it() {
    // 앞 표를 고쳐 쪽이 밀리면 뒤 표에 든 한 행 자식 표의 줄이 화면이나 저장본에서 사라졌다.
    let edits: [(&str, fn(&mut DocumentCore, At, usize)); 5] = [
        ("글자", |core, (s, p, c), cell| {
            core.insert_text_in_cell_native(s, p, c, cell, 0, 0, "가")
                .unwrap();
        }),
        ("줄 셋 넣기", |core, (s, p, c), _| {
            for _ in 0..3 {
                core.insert_table_row_native(s, p, c, 0, false).unwrap();
            }
        }),
        ("엔터 다섯", |core, (s, p, c), cell| {
            for _ in 0..5 {
                core.split_paragraph_in_cell_native(s, p, c, cell, 0, 0, None)
                    .unwrap();
            }
        }),
        ("긴 글", |core, (s, p, c), cell| {
            core.insert_text_in_cell_native(s, p, c, cell, 0, 0, &"가나다라마바사 ".repeat(80))
                .unwrap();
        }),
        ("가운데 줄 지우기", |core, (s, p, c), _| {
            core.delete_table_row_native(s, p, c, 11).unwrap();
        }),
    ];
    for (name, edit) in edits {
        let mut core = open("samples/issue10914/one-cell-row-list-table.hwp");
        let at = first_table(&core);
        let cell = table(&core, at).cells.len() / 2;
        edit(&mut core, at, cell);
        for (drawn, written) in everywhere(&core, table_text_drawn_and_written) {
            assert_eq!(drawn, written, "{name}");
        }
    }
}

/// 표 0:123의 한 줄 표가 놓인 쪽(1부터). 두 쪽에 나뉜 표는 쪽이 둘이다.
fn one_row_child_pages(core: &DocumentCore) -> Vec<Vec<u32>> {
    let mut pages = std::collections::BTreeMap::<u64, Vec<u32>>::new();
    for page in 0..core.page_count() {
        for run in runs(core, page) {
            let Some(path) = run["cellPath"].as_array().filter(|path| path.len() > 1) else {
                continue;
            };
            if run["parentParaIdx"] == 123 && !run["text"].as_str().unwrap().trim().is_empty() {
                let on = pages
                    .entry(path[0]["cellParaIndex"].as_u64().unwrap())
                    .or_default();
                if on.last() != Some(&(page + 1)) {
                    on.push(page + 1);
                }
            }
        }
    }
    pages.into_values().collect()
}

#[test]
fn one_row_children_after_an_edited_table_sit_on_the_pages_hancom_gives_them() {
    // 한컴 2024(13.0.0.4132)에서 표 0:118을 고친 화면과 두 저장본의 값. 셋이 같고 모두 10쪽이다.
    // (쪽, 그 쪽에 글이 있는 첫 표, 마지막 표)와, 쪽 끝에 놓여 우리가 아직 다른 쪽에 두는 표. 한컴은 쪽 끝의 한 행 표를
    // 줄 사이에서 나누고 우리는 파일이 나눈 표만 나눈다. 쪽 나눔 재설계에서 고친다.
    type Case = (
        &'static str,
        fn(&mut DocumentCore),
        &'static [(u32, usize, usize)],
        &'static [usize],
    );
    let cases: [Case; 2] = [
        (
            "첫 줄 위에 줄 셋",
            |core| {
                for _ in 0..3 {
                    core.insert_table_row_native(0, 118, 0, 0, false).unwrap();
                }
            },
            &[
                (6, 0, 18),
                (7, 18, 38),
                (8, 38, 56),
                (9, 57, 75),
                (10, 76, 84),
            ],
            &[18, 37, 38, 56],
        ),
        (
            "열두째 줄 지우기",
            |core| {
                core.delete_table_row_native(0, 118, 0, 11).unwrap();
            },
            &[
                (5, 0, 1),
                (6, 2, 19),
                (7, 19, 39),
                (8, 39, 57),
                (9, 58, 76),
                (10, 77, 84),
            ],
            &[1, 19, 77],
        ),
    ];
    for (name, edit, hancom, known) in cases {
        let mut core = open("samples/issue10914/one-cell-row-list-table.hwp");
        edit(&mut core);
        assert_eq!(everywhere(&core, DocumentCore::page_count), [10; 3]);
        for pages in everywhere(&core, one_row_child_pages) {
            assert_eq!(pages.len(), 85, "{name}");
            for (row, ours) in pages.iter().enumerate() {
                let theirs: Vec<u32> = (hancom.iter())
                    .filter(|&&(_, first, last)| (first..=last).contains(&row))
                    .map(|&(page, ..)| page)
                    .collect();
                assert!(
                    *ours == theirs || known.contains(&row),
                    "{name}: 표 {row} {ours:?}, 한컴 {theirs:?}"
                );
            }
        }
    }
}

#[test]
fn an_old_page_start_in_a_one_row_child_does_not_cut_a_moved_page() {
    // 앞 표에 줄을 넣어 쪽이 밀려도 한 행 자식 표에 적힌 옛 쪽 맨 앞이 남아, 다시 열면 그 줄에서 쪽을 끊었다.
    let mut core = open("samples/issue10914/one-cell-row-list-table.hwp");
    let at = first_table(&core);
    core.insert_table_row_native(at.0, at.1, at.2, 0, true)
        .unwrap();
    assert_eq!(everywhere(&core, DocumentCore::page_count), [10; 3]);
}

#[test]
fn a_small_edit_does_not_push_the_last_line_of_a_page_out() {
    // 나뉜 표 바로 뒤 문단의 앞 간격을 화면에서만 다시 더해, 뒤 문단이 다음 쪽으로 밀리고 그 쪽의 마지막 줄이 또
    // 밀려났다. 저장본은 14쪽 그대로다.
    let path = "samples/issue10224/industrial_safety_education_guide.hwp";
    let mut core = open(path);
    core.insert_text_native(0, 1, 0, "가나").unwrap();
    assert_eq!(everywhere(&core, DocumentCore::page_count), [14; 3], "글");
    let mut core = open(path);
    let at = first_table(&core);
    core.insert_table_column_native(at.0, at.1, at.2, 0, true)
        .unwrap();
    assert_eq!(everywhere(&core, DocumentCore::page_count), [14; 3], "칸");
    // 마지막 문단이 본문 아래로 4.6px 나가는 쪽. 다시 연 문서처럼 끝 줄을 다음 쪽에 둔다.
    let mut core = open("samples/HWP5-nopassword-123456.hwp");
    core.insert_table_row_native(0, 25, 0, 0, true).unwrap();
    assert_eq!(everywhere(&core, DocumentCore::page_count), [25; 3], "줄");
}

#[test]
fn deleting_an_inserted_row_takes_back_the_page_it_added() {
    let mut core = open("samples/issue6896/156564340-ip-dispute-mediation.hwpx");
    let pages = core.page_count();
    core.insert_table_row_native(0, 0, 3, 0, true).unwrap();
    core.delete_table_row_native(0, 0, 3, 1).unwrap();
    assert_eq!(everywhere(&core, DocumentCore::page_count), [pages; 3]);
}

/// 그 쪽에 그린 첫 문단의 표들.
fn tables_on(core: &DocumentCore, page: u32) -> Vec<u64> {
    let layout = core.get_page_control_layout_native(page).unwrap();
    let layout: serde_json::Value = serde_json::from_str(&layout).unwrap();
    (layout["controls"].as_array().unwrap().iter())
        .filter(|control| control["type"] == "table" && control["paraIdx"] == 0)
        .map(|control| control["controlIdx"].as_u64().unwrap())
        .collect()
}

#[test]
fn tables_sharing_a_line_stay_on_one_page_when_saved() {
    // 한 줄에 글자처럼 놓은 표가 여럿인 문단에 쪽 맨 앞을 적으면 다시 열 때 표마다 새 쪽에서 시작했다.
    // 표 셋이 첫 줄에, 하나가 둘째 줄에 놓인 문서.
    // 줄마다 그 줄에서 가장 큰 표의 높이를 한 번만 차지한다.
    let path = "samples/issue6565/four-inline-tables.hwpx";
    let mut core = open(path);
    core.insert_table_row_native(0, 0, 2, 0, true).unwrap();
    assert_eq!(everywhere(&core, DocumentCore::page_count), [1; 3]);

    // 둘째 줄의 표가 한 쪽보다 커지면 그 표만 다음 쪽으로 간다. 한컴 12.30도 2쪽이다.
    let mut core = open(path);
    core.insert_table_row_native(0, 0, 5, 0, true).unwrap();
    let pages = everywhere(&core, |core| {
        (0..core.page_count())
            .map(|page| tables_on(core, page))
            .collect::<Vec<_>>()
    });
    assert_eq!(pages, [(); 3].map(|_| vec![vec![2, 3, 4], vec![5]]));

    // 표가 두 줄에 둘씩 놓이고 둘째 줄은 첫 쪽에 들어가지 않는 문서.
    let mut made = DocumentCore::new_empty();
    made.create_blank_document_native().unwrap();
    made.insert_text_native(0, 0, 0, "뒤 문단").unwrap();
    made.split_paragraph_native(0, 0, 0, None).unwrap();
    for _ in 0..4 {
        made.create_table_ex_native(0, 0, 0, 12, 2, true, Some(&[9000, 9000]), None)
            .unwrap();
    }
    for _ in 0..24 {
        made.split_paragraph_native(0, 0, 0, None).unwrap();
    }
    let mut core = DocumentCore::from_bytes(&made.export_hwpx_native().unwrap()).unwrap();
    let controls = &core.document().sections[0].paragraphs[24].controls;
    let first = (controls.iter())
        .position(|control| matches!(control, Control::Table(_)))
        .unwrap();
    core.insert_table_row_native(0, 24, first, 0, true).unwrap();
    assert_eq!(everywhere(&core, DocumentCore::page_count), [2; 3]);
}

#[test]
fn a_command_that_changes_no_content_keeps_a_row_split_over_pages() {
    // 불러온 문서와 편집한 문서는 저장 줄을 달리 재므로 같은 칸의 내용 높이가 다르다.
    let path = "samples/issue8472/cell_picture_row_split.hwp";
    let mut core = open(path);
    let pages = core.page_count();
    core.set_cell_properties_native(0, 6, 0, 0, r#"{"fieldName":"이름"}"#)
        .unwrap();
    assert_eq!(everywhere(&core, DocumentCore::page_count), [pages; 3]);
    let mut core = open(path);
    core.insert_table_column_native(0, 6, 0, 0, true).unwrap();
    assert_eq!(everywhere(&core, DocumentCore::page_count), [pages; 3]);
}

#[test]
fn deleting_an_inserted_row_gives_back_the_stored_height() {
    // 한컴도 25590에서 26690으로 늘었다가 25590으로 돌아오고 두 쪽을 지킨다.
    let path = "samples/task2279/36410902_gyeoljae.hwpx";
    let outer = (0, 3, 0);
    let heights = |core: &DocumentCore| {
        everywhere(core, |core| {
            let table = table(core, outer);
            let Control::Table(inner) = &table.cells[0].paragraphs[0].controls[0] else {
                panic!("안쪽 표가 아닙니다");
            };
            (core.page_count(), table.common.height, inner.common.height)
        })
    };
    let loaded = heights(&open(path));
    assert_eq!(loaded, [(2, 28991, 25590); 3]);

    let mut core = open(path);
    let inner = vec![(0, 0, 0), (0, 0, 0)];
    core.insert_table_row_by_path_native(0, 3, &inner, 12, true)
        .unwrap();
    for (pages, outer, inner) in heights(&core) {
        assert_eq!(pages, 2);
        assert_eq!(outer - 28991, inner - 25590, "바깥 표도 넣은 줄만큼 는다");
    }
    core.delete_table_row_by_path_native(0, 3, &inner, 13)
        .unwrap();
    assert_eq!(heights(&core), loaded, "안쪽 표");

    let mut core = open(path);
    core.insert_table_row_native(0, 3, 0, 0, true).unwrap();
    core.delete_table_row_native(0, 3, 0, 1).unwrap();
    assert_eq!(heights(&core), loaded, "바깥 표");
}

#[test]
fn deleting_a_row_made_tall_by_text_does_not_stretch_the_rest() {
    // 칸에 적힌 높이보다 글이 큰 줄을 지우면, 줄을 먼저 넣었어도 남은 줄은 제 높이를 지킨다.
    let height = |core: &DocumentCore| {
        let hosts = &core.document().sections[0].paragraphs;
        let tables = hosts.iter().flat_map(|para| &para.controls);
        tables
            .filter_map(|control| match control {
                Control::Table(table) => Some(table.common.height),
                _ => None,
            })
            .next()
            .unwrap()
    };
    let mut made = DocumentCore::new_empty();
    made.create_blank_document_native().unwrap();
    made.insert_text_native(0, 0, 0, "뒤 문단").unwrap();
    made.split_paragraph_native(0, 0, 0, None).unwrap();
    made.create_table_ex_native(0, 0, 0, 3, 2, false, Some(&[18000, 18000]), None)
        .unwrap();
    let place = |core: &DocumentCore| {
        let mut hosts = core.document().sections[0].paragraphs.iter().enumerate();
        hosts
            .find_map(|(para, host)| {
                let control =
                    (host.controls.iter()).position(|c| matches!(c, Control::Table(_)))?;
                Some((para, control))
            })
            .unwrap()
    };
    let (para, control) = place(&made);
    for line in 0..12 {
        made.insert_text_in_cell_native(0, para, control, 2, line, 0, "글줄")
            .unwrap();
        if line < 11 {
            made.split_paragraph_in_cell_native(0, para, control, 2, line, 2, None)
                .unwrap();
        }
    }
    let saved = made.export_hwp_native().unwrap();
    let mut plain = DocumentCore::from_bytes(&saved).unwrap();
    let (para, control) = place(&plain);
    plain.delete_table_row_native(0, para, control, 1).unwrap();
    plain
        .insert_table_row_native(0, para, control, 0, true)
        .unwrap();
    let expected = height(&plain);
    for (inserted, typed) in [(1, false), (1, true), (2, false)] {
        let mut core = DocumentCore::from_bytes(&saved).unwrap();
        core.insert_table_row_native(0, para, control, inserted, true)
            .unwrap();
        if typed {
            core.insert_text_in_cell_native(0, para, control, 4, 0, 0, "새 줄")
                .unwrap();
        }
        core.delete_table_row_native(0, para, control, 1).unwrap();
        assert_eq!(
            everywhere(&core, height),
            [expected; 3],
            "{inserted} {typed}"
        );
    }
    // 칸 높이를 조금 넘친 줄. 넘친 몫이 표 높이에 아직 없어도 남은 칸 높이의 합보다 낮아지지 않는다.
    let at = (0, 3, 0);
    let mut core =
        open("mydocs/pr/assets/pr8340-maintainer-20261101/inputs/nested-same-line-before-line.hwp");
    core.insert_table_row_native(at.0, at.1, at.2, 1, true)
        .unwrap();
    core.delete_table_row_native(at.0, at.1, at.2, 1).unwrap();
    let heights = everywhere(&core, |core| table(core, at).common.height);
    assert_eq!(heights, [4800; 3]);
}

#[test]
fn a_table_grown_over_pages_opens_split_again() {
    // 한컴은 나누지 않는 표에는 전체 높이를, 나누는 표에는 첫 쪽에 놓인 조각의 높이를 적는다. 자라기 전 높이가
    // 남으면 다시 열 때 한 쪽에 들어가는 표로 본다.
    let text = "좁은 칸에 붙인 긴 글 ".repeat(60);
    let mut core = open("samples/issue8560/21138757-agenda-cover-form.hwp");
    let at = (0, 6, 0);
    let narrow = (table(&core, at).cells.iter().enumerate())
        .min_by_key(|(_, cell)| cell.width)
        .unwrap()
        .0;
    core.insert_text_in_cell_native(at.0, at.1, at.2, narrow, 0, 0, &text)
        .unwrap();
    let pages = core.page_count();
    assert!(pages > 1);
    let read = everywhere(&core, |core| {
        (core.page_count(), table(core, at).common.height)
    });
    println!("나누지 않음 {read:?}");
    assert_eq!(read.map(|(pages, _)| pages), [pages; 3]);
    assert!(read[1].1 > 100_000 && read[1] == read[2]);

    let mut made = DocumentCore::new_empty();
    made.create_blank_document_native().unwrap();
    made.insert_text_native(0, 0, 0, "뒤 문단").unwrap();
    made.split_paragraph_native(0, 0, 0, None).unwrap();
    made.create_table_ex_native(0, 0, 0, 3, 3, false, Some(&[18000, 4000, 18000]), None)
        .unwrap();
    let (para, control) = (made.document().sections[0].paragraphs.iter().enumerate())
        .find_map(|(para, host)| {
            let control = (host.controls.iter()).position(|c| matches!(c, Control::Table(_)))?;
            Some((para, control))
        })
        .unwrap();
    let at = (0, para, control);
    for page_break in [1, 2] {
        let mut made = DocumentCore::from_bytes(&made.export_hwp_native().unwrap()).unwrap();
        made.set_table_properties_native(
            0,
            para,
            control,
            &format!(r#"{{"pageBreak":{page_break}}}"#),
        )
        .unwrap();
        let mut core = DocumentCore::from_bytes(&made.export_hwp_native().unwrap()).unwrap();
        core.insert_text_in_cell_native(0, para, control, 4, 0, 0, &text)
            .unwrap();
        let pages = core.page_count();
        assert!(pages > 1);
        let read = everywhere(&core, |core| {
            (core.page_count(), table(core, at).common.height)
        });
        println!("나눔 {page_break} {read:?}");
        assert_eq!(read.map(|(pages, _)| pages), [pages; 3], "{page_break}");
        assert_eq!(read[1], read[2], "{page_break}");
        if page_break == 2 {
            assert!((40_000..76_000).contains(&read[1].1), "{read:?}");
        }
    }

    // 열 때부터 나뉜 표에서 글이 넘쳐 길던 줄을 지워도 칸이 아직 조각보다 길면 조각의 높이가 남는다.
    let swapped = |path, at: (usize, usize, usize), row| {
        let mut core = open(path);
        core.insert_table_row_native(at.0, at.1, at.2, row, true)
            .unwrap();
        core.delete_table_row_native(at.0, at.1, at.2, row).unwrap();
        everywhere(&core, |core| {
            (core.page_count(), table(core, at).common.height)
        })
    };
    let read = swapped("samples/hwpx_sample2.hwpx", (0, 4, 0), 1);
    assert_eq!(read, [(read[0].0, 55_190); 3]);
    // 빈 줄의 칸 높이로 길어진 표에 조각 높이를 적으면 다시 열 때 그 칸이 낮아져 쪽이 준다.
    let path = "samples/issue7206/press_release_split_cell_nested_table_no_scripts.hwp";
    let read = swapped(path, (0, 5, 0), 1);
    assert_eq!(read.map(|(pages, _)| pages), [read[0].0; 3]);
}

#[test]
fn a_cell_paragraph_without_stored_lines_is_not_a_page_break() {
    // 저장 줄이 없는 문단에 만들어 준 0을 쪽 맨 앞으로 보면 뒤 줄이 그만큼 아래로 밀려 저장된다.
    let path = "samples/issue8995/reflowed_cell_tac_after_spaces.hwpx";
    let generated = |line: &LineSeg| line.tag & LineSeg::TAG_IMPLEMENTATION_PROPERTY != 0;
    let stored = |cell: &Cell| -> Vec<i32> {
        let lines = cell.paragraphs.iter().flat_map(|para| &para.line_segs);
        lines
            .filter(|line| !generated(line))
            .map(|line| line.vertical_pos)
            .collect()
    };
    let at = (0, 0, 3);
    let core = open(path);
    let place = (table(&core, at).cells.iter())
        .position(|cell| {
            let paragraphs = &cell.paragraphs;
            paragraphs.iter().any(|p| p.line_segs.iter().any(generated)) && stored(cell).len() > 4
        })
        .unwrap();
    let loaded = stored(&table(&core, at).cells[place]);
    let old_break = (table(&core, at).cells[place].paragraphs.iter())
        .position(|para| para.line_segs.iter().any(generated))
        .unwrap()
        + 1;
    // 첫 번째는 그대로, 두 번째는 만들어 준 줄 바로 뒤에 진짜 옛 쪽 경계가 있는 칸이다.
    for broken in [false, true] {
        let mut core = open(path);
        if broken {
            let host = &mut core.document_mut().sections[at.0].paragraphs[at.1];
            let Control::Table(table) = &mut host.controls[at.2] else {
                panic!("표가 아닙니다");
            };
            let paragraphs = &mut table.cells[place].paragraphs;
            let top = paragraphs[old_break].line_segs[0].vertical_pos;
            for line in (paragraphs[old_break..].iter_mut()).flat_map(|p| &mut p.line_segs) {
                if !generated(line) {
                    line.vertical_pos -= top;
                }
            }
        }
        core.insert_text_in_cell_native(at.0, at.1, at.2, 0, 0, 0, "가")
            .unwrap();
        let saved = DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
        let lines = stored(&table(&saved, at).cells[place]);
        if broken {
            // 줄 간격은 그대로이고, 옛 경계 자리만 앞 내용의 높이로 잇는다.
            assert!(lines.windows(2).all(|pair| pair[0] < pair[1]), "{lines:?}");
            let moved = lines.last().unwrap() - loaded.last().unwrap();
            assert!(moved.abs() < 2000, "{lines:?}");
        } else {
            assert_eq!(lines, loaded);
        }
    }
}

#[test]
fn a_row_added_below_a_blank_top_stays_on_the_first_page() {
    // 첫 줄이 쪽 맨 앞보다 아래로 적힌 문서. 한컴은 줄을 넣으면 첫 줄을 쪽 맨 앞에 두고 한 쪽을 지킨다.
    for (para, control) in [(2, 0), (5, 0), (7, 0)] {
        let mut core = open("tests/fixtures/pr7491_edited_indent/prefix-blank-break.hwp");
        core.insert_table_row_native(0, para, control, 0, true)
            .unwrap();
        assert_eq!(
            everywhere(&core, DocumentCore::page_count),
            [1; 3],
            "문단 {para}"
        );
    }
}

#[test]
fn a_table_before_a_blank_line_follows_its_page_when_rows_push_it_on() {
    // 표 뒤 공백 줄의 저장 자리는 앞쪽에서 이어진 좌표다. 새 쪽에서도 그대로 쓰면 표가 한 쪽 더 밀린다.
    let mut core = open("samples/hwpx/2025년 1분기 해외직접투자 보도자료f.hwpx");
    for _ in 0..3 {
        core.insert_table_row_native(0, 0, 3, 0, true).unwrap();
    }
    let [live, hwp, hwpx] = everywhere(&core, |core| core.page_count());
    assert_eq!((live, live), (hwp, hwpx));
}

#[test]
fn a_cell_no_longer_split_over_pages_is_not_split_again_on_reopening() {
    // 한컴이 저장한 칸 줄에는 옛 쪽 경계가 있다. 고친 뒤 그 칸이 한 쪽에 놓이면 저장본도 그래야 한다.
    let mut core = open("samples/issue6028/2307287_construction_machinery_spec.hwp");
    core.insert_table_row_native(0, 3, 0, 0, true).unwrap();
    assert_eq!(everywhere(&core, |core| core.page_count()), [4; 3]);

    let mut core = open("samples/issue9479/cell_tac_negative_line_spacing.hwp");
    let count = table(&core, (0, 4, 0)).cells[0].paragraphs.len();
    for para in 0..count {
        let end = table(&core, (0, 4, 0)).cells[0].paragraphs[para]
            .text
            .chars()
            .count();
        if end > 0 {
            core.apply_char_format_in_cell_native(0, 4, 0, 0, para, 0, end, r#"{"fontSize":800}"#)
                .unwrap();
        }
    }
    assert_eq!(everywhere(&core, |core| core.page_count()), [2; 3]);
}

#[test]
fn a_text_box_pushed_to_the_next_page_leaves_no_page_without_text() {
    // 줄을 넣어 표가 자라면 뒤따르는 글상자가 다음 쪽으로 간다. 앞쪽에서 잰 자리를 새 쪽에 쓰면 글 없는 쪽이 생겼다.
    for rows in [2, 3] {
        let mut core = open("samples/issue5756/156732409_superscript_advance.hwp");
        for _ in 0..rows {
            core.insert_table_row_native(0, 18, 0, 0, true).unwrap();
        }
        let letters = everywhere(&core, |core| {
            (0..core.page_count())
                .map(|page| {
                    let layout = core.get_page_text_layout_native(page).unwrap();
                    let layout: serde_json::Value = serde_json::from_str(&layout).unwrap();
                    (layout["runs"].as_array().unwrap().iter())
                        .any(|run| !run["text"].as_str().unwrap().trim().is_empty())
                })
                .collect::<Vec<_>>()
        });
        assert_eq!(letters, [(); 3].map(|_| vec![true; 4]), "{rows}줄");
    }
}
