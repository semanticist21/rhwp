//! 한글로 저장한 문서에서 칸의 글자 크기나 여백을 줄이면 행이 다시 낮아지는지 본다. 글을 칠 때 다른
//! 행을 지키는 불러온 행 배분이 서식 변경까지 막으면, 다시 열기 전에는 행이 큰 채로 남는다.

#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

/// 가운데 칸 글이 40pt인 3×3 표를 HWP로 저장하고 다시 연 문서와 표 자리.
fn reopened(inline: bool) -> (DocumentCore, usize, usize) {
    reopened_as(inline, false)
}

fn reopened_as(inline: bool, hwpx: bool) -> (DocumentCore, usize, usize) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.create_table_native(0, 0, 0, 3, 3).unwrap();
    let at = |core: &DocumentCore| {
        core.document().sections[0]
            .paragraphs
            .iter()
            .enumerate()
            .find_map(|(para, paragraph)| {
                let tables = |control: &Control| matches!(control, Control::Table(_));
                Some((para, paragraph.controls.iter().position(tables)?))
            })
            .unwrap()
    };
    let (para, control) = at(&core);
    if inline {
        core.set_table_properties_native(0, para, control, r#"{"treatAsChar":true}"#)
            .unwrap();
    }
    core.insert_text_in_cell_native(0, para, control, 4, 0, 0, "큰 글")
        .unwrap();
    core.apply_char_format_in_cell_native(0, para, control, 4, 0, 0, 3, r#"{"fontSize":4000}"#)
        .unwrap();
    let saved = if hwpx {
        core.export_hwpx_native().unwrap()
    } else {
        core.export_hwp_native().unwrap()
    };
    let core = DocumentCore::from_bytes(&saved).unwrap();
    let (para, control) = at(&core);
    (core, para, control)
}

/// 가운데 행의 그린 높이.
fn row(core: &DocumentCore, para: usize, control: usize) -> f64 {
    let json = core
        .get_table_cell_bboxes_by_path_native(
            0,
            para,
            &format!(r#"[{{"controlIndex":{control},"cellIndex":0,"cellParaIndex":0}}]"#),
        )
        .unwrap();
    let cells: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap();
    cells[4]["h"].as_f64().unwrap()
}

#[test]
fn a_row_gets_lower_when_its_text_gets_smaller() {
    for inline in [false, true] {
        let (mut core, para, control) = reopened(inline);
        let tall = row(&core, para, control);
        core.apply_char_format_in_cell_native(0, para, control, 4, 0, 0, 3, r#"{"fontSize":1000}"#)
            .unwrap();
        let low = row(&core, para, control);
        assert!(low < tall * 0.6, "글자처럼={inline}: {tall} → {low}");
    }
}

#[test]
fn a_row_gets_lower_when_its_cell_margin_gets_smaller() {
    let margin =
        |hu: i32| format!(r#"{{"applyInnerMargin":true,"paddingTop":{hu},"paddingBottom":{hu}}}"#);
    for inline in [false, true] {
        let (core, para, control) = reopened(inline);
        let mut core = core;
        let before = row(&core, para, control);
        core.set_cell_properties_native(0, para, control, 4, &margin(3000))
            .unwrap();
        let tall = row(&core, para, control);
        assert!(tall > before + 50.0, "글자처럼={inline}: {before} → {tall}");
        core.set_cell_properties_native(0, para, control, 4, &margin(141))
            .unwrap();
        let back = row(&core, para, control);
        assert!(
            (back - before).abs() < 1.0,
            "글자처럼={inline}: {before} → {tall} → {back}"
        );
    }
}

#[test]
fn a_row_grown_by_typing_returns_after_a_command_on_another_cell() {
    // 글로 커진 행의 높이가 다른 칸 명령 뒤에 새 하한이 되면, 글을 지워도 행이 큰 채로 남는다.
    type Command = fn(&mut DocumentCore, usize, usize);
    let commands: [(&str, Command); 3] = [
        ("필드 이름", |core, para, control| {
            core.set_cell_properties_native(0, para, control, 8, r#"{"fieldName":"x"}"#)
                .unwrap();
        }),
        ("글자 크기", |core, para, control| {
            core.insert_text_in_cell_native(0, para, control, 8, 0, 0, "글")
                .unwrap();
            core.apply_char_format_in_cell_native(
                0,
                para,
                control,
                8,
                0,
                0,
                1,
                r#"{"fontSize":900}"#,
            )
            .unwrap();
        }),
        ("칸 합치기", |core, para, control| {
            core.merge_table_cells_native(0, para, control, 2, 0, 2, 1)
                .unwrap();
        }),
    ];
    for inline in [false, true] {
        for (name, command) in commands {
            let (mut core, para, control) = reopened(inline);
            let before = row(&core, para, control);
            for _ in 0..4 {
                core.split_paragraph_in_cell_native(0, para, control, 4, 0, 0, None)
                    .unwrap();
            }
            let grown = row(&core, para, control);
            assert!(grown > before + 50.0, "{name} 글자처럼={inline}");
            command(&mut core, para, control);
            for _ in 0..4 {
                core.merge_paragraph_in_cell_native(0, para, control, 4, 1)
                    .unwrap();
            }
            let back = row(&core, para, control);
            assert!(
                (back - before).abs() < 1.0,
                "{name} 글자처럼={inline}: {before} → {grown} → {back}"
            );
        }
    }
}

#[test]
fn a_batch_and_note_renumbering_shrink_the_table_like_a_single_command() {
    // 구역 전체를 다시 짜는 명령이 섞여도, 큰 글이 있던 열을 지운 표는 하나씩 지웠을 때와 높이가 같다.
    let height = |core: &DocumentCore, para: usize, control: usize| {
        let Control::Table(table) = &core.document().sections[0].paragraphs[para].controls[control]
        else {
            panic!("표가 아니다");
        };
        (table.common.height, row(core, para, control).round())
    };
    for (inline, hwpx) in [(false, true), (true, true), (true, false)] {
        let case = format!("글자처럼={inline} hwpx={hwpx}");
        let (mut single, para, control) = reopened_as(inline, hwpx);
        let before = height(&single, para, control);
        single
            .delete_table_column_native(0, para, control, 1)
            .unwrap();
        let expected = height(&single, para, control);
        assert!(expected.0 < before.0, "{case}: {before:?} → {expected:?}");

        let (mut batch, ..) = reopened_as(inline, hwpx);
        let last = batch.document().sections[0].paragraphs.len() - 1;
        batch.begin_batch_native().unwrap();
        batch
            .delete_table_column_native(0, para, control, 1)
            .unwrap();
        batch
            .apply_para_format_native(0, last, r#"{"alignment":"center"}"#)
            .unwrap();
        batch.end_batch_native().unwrap();
        assert_eq!(height(&batch, para, control), expected, "{case} 일괄 편집");

        let (mut notes, ..) = reopened_as(inline, hwpx);
        notes.insert_text_native(0, last, 0, "본문").unwrap();
        notes.insert_footnote_native(0, last, 1).unwrap();
        notes
            .insert_footnote_by_path_native(0, para, &[(control, 4, 0)], 1)
            .unwrap();
        notes
            .delete_table_column_native(0, para, control, 1)
            .unwrap();
        assert_eq!(height(&notes, para, control), expected, "{case} 각주 번호");
    }
}

#[test]
fn a_reopened_floating_table_shrinks_to_its_content_at_once() {
    // 떠 있는 표는 옛 표 높이로 늘어난 채 측정된다. 그 높이를 하한으로 삼으면 덜 줄고, 다음 명령이나 다시
    // 열기에서 또 줄어든다. 모든 칸에 글이 있는 표로 형식마다 같은 높이에 이르는지 본다.
    type Command = fn(&mut DocumentCore, usize, usize);
    let smaller: Command = |core, para, control| {
        core.apply_char_format_in_cell_native(0, para, control, 4, 0, 0, 3, r#"{"fontSize":1000}"#)
            .unwrap();
    };
    let without_column: Command = |core, para, control| {
        core.delete_table_column_native(0, para, control, 1)
            .unwrap();
    };
    let heights = |core: &DocumentCore, para: usize, control: usize| {
        let Control::Table(table) = &core.document().sections[0].paragraphs[para].controls[control]
        else {
            panic!("표가 아니다");
        };
        (table.common.height, row(core, para, control).round())
    };
    for (name, command) in [("글자 크기", smaller), ("열 지우기", without_column)] {
        let mut results = Vec::new();
        for (inline, hwpx) in [(true, false), (true, true), (false, true), (false, false)] {
            let case = format!("{name} 글자처럼={inline} hwpx={hwpx}");
            let (mut core, para, control) = reopened_as(inline, hwpx);
            for cell in [0, 1, 2, 3, 5, 6, 7, 8] {
                core.insert_text_in_cell_native(0, para, control, cell, 0, 0, "칸글")
                    .unwrap();
            }
            let saved = if hwpx {
                core.export_hwpx_native().unwrap()
            } else {
                core.export_hwp_native().unwrap()
            };
            let mut core = DocumentCore::from_bytes(&saved).unwrap();
            command(&mut core, para, control);
            let live = heights(&core, para, control);
            let id = core.save_snapshot_native();
            core.restore_snapshot_native(id).unwrap();
            assert_eq!(heights(&core, para, control), live, "{case} 다시 짜기");
            core.set_cell_properties_native(0, para, control, 0, r#"{"fieldName":"x"}"#)
                .unwrap();
            assert_eq!(heights(&core, para, control), live, "{case} 다음 명령");
            results.push((case, live));
        }
        for (case, live) in &results {
            assert_eq!(live.1, results[0].1 .1, "{case}: {results:?}");
        }
    }
}

/// 칸 `cell`에 `lines`줄을 더 만들거나(`grow`) 도로 지운다.
fn type_lines(core: &mut DocumentCore, para: usize, control: usize, cell: usize, grow: bool) {
    for line in 0..3 {
        if grow {
            core.split_paragraph_in_cell_native(0, para, control, cell, line, 0, None)
                .unwrap();
        } else {
            core.merge_paragraph_in_cell_native(0, para, control, cell, 3 - line)
                .unwrap();
        }
    }
}

fn row_heights(core: &DocumentCore, para: usize, control: usize) -> Vec<f64> {
    let path = format!(r#"[{{"controlIndex":{control},"cellIndex":0,"cellParaIndex":0}}]"#);
    let json = core
        .get_table_cell_bboxes_by_path_native(0, para, &path)
        .unwrap();
    let cells: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap();
    (cells.iter())
        .step_by(3)
        .map(|cell| cell["h"].as_f64().unwrap())
        .collect()
}

fn assert_rows(core: &DocumentCore, para: usize, control: usize, want: &[f64], context: &str) {
    let got = row_heights(core, para, control);
    assert!(
        got.len() == want.len() && got.iter().zip(want).all(|(a, b)| (a - b).abs() < 1.0),
        "{context}: {want:?} → {got:?}"
    );
}

/// 스냅샷으로 되돌리거나 다시 실행한 뒤에도, 글을 쳐서 커진 행은 그 글을 지우면 불러온 높이로 돌아온다.
#[test]
fn a_restored_snapshot_keeps_the_loaded_row_heights() {
    for hwpx in [false, true] {
        for redo in [false, true] {
            let context = format!("HWPX={hwpx} 다시 실행={redo}");
            let (mut core, para, control) = reopened_as(false, hwpx);
            let loaded = row_heights(&core, para, control);
            type_lines(&mut core, para, control, 3, true);
            let tall = row_heights(&core, para, control);
            assert!(tall[1] > loaded[1] - 1.0, "{context}");
            let before = core.save_snapshot_native();
            core.insert_text_in_cell_native(0, para, control, 0, 0, 0, "가")
                .unwrap();
            let after = core.save_snapshot_native();
            core.restore_snapshot_native(before).unwrap();
            assert_rows(&core, para, control, &tall, &context);
            if redo {
                core.restore_snapshot_native(after).unwrap();
            }
            type_lines(&mut core, para, control, 3, false);
            assert_rows(&core, para, control, &loaded, &context);
            for bytes in [
                core.export_hwp_native().unwrap(),
                core.export_hwpx_native().unwrap(),
            ] {
                let saved = DocumentCore::from_bytes(&bytes).unwrap();
                assert_rows(&saved, para, control, &loaded, &format!("{context} 저장"));
            }
        }
    }
}

/// 묶음 편집 가운데 뜬 스냅샷도 표마다 불러온 높이를 지킨다. 그 묶음에서 새로 넣은 표는 지운 표의 높이를 잇지 않는다.
#[test]
fn a_snapshot_taken_inside_a_batch_keeps_each_tables_loaded_rows() {
    type Step = fn(&mut DocumentCore, usize, usize);
    let cases: [(&str, Step, bool); 5] = [
        (
            "다른 칸 입력",
            |core, para, control| {
                core.insert_text_in_cell_native(0, para, control, 0, 0, 0, "가")
                    .unwrap();
            },
            false,
        ),
        (
            "앞 문단 나누기",
            |core, para, _| {
                core.split_paragraph_native(0, para, 0, None).unwrap();
            },
            false,
        ),
        (
            "뒤에 새 표",
            |core, _, _| {
                let last = core.document().sections[0].paragraphs.len() - 1;
                core.create_table_native(0, last, 0, 3, 3).unwrap();
            },
            false,
        ),
        (
            "표 문단을 지우고 새 표",
            |core, para, _| {
                core.delete_paragraph_native(0, para).unwrap();
                core.create_table_native(0, para, 0, 3, 3).unwrap();
            },
            true,
        ),
        (
            "표만 지우고 새 표",
            |core, para, control| {
                core.delete_table_control_native(0, para, control).unwrap();
                core.create_table_native(0, para, 0, 3, 3).unwrap();
            },
            true,
        ),
    ];
    let find = |core: &DocumentCore| {
        (core.document().sections[0].paragraphs.iter().enumerate())
            .find_map(|(para, p)| {
                let table = |control: &Control| matches!(control, Control::Table(_));
                Some((para, p.controls.iter().position(table)?))
            })
            .unwrap()
    };
    let mut failures = Vec::new();
    for (name, step, recreated) in cases {
        for hwpx in [false, true] {
            let (mut core, para, control) = reopened_as(false, hwpx);
            let end = core.document().sections[0].paragraphs.len() - 1;
            core.split_paragraph_native(0, end, 0, None).unwrap();
            let mut want = row_heights(&core, para, control);
            type_lines(&mut core, para, control, 3, true);
            core.begin_batch_native().unwrap();
            step(&mut core, para, control);
            let id = core.save_snapshot_native();
            core.end_batch_native().unwrap();
            let (para, control) = find(&core);
            if recreated {
                // 새 표의 행은 모두 빈 행 높이다. 되돌리지 않고 묶음을 마쳐도 그렇다.
                want = vec![want[0]; 3];
                let live = row_heights(&core, para, control);
                if (live.iter().zip(&want)).any(|(a, b)| (a - b).abs() >= 1.0) {
                    failures.push(format!("{name} HWPX={hwpx} 묶음 뒤: {want:?} → {live:?}"));
                }
            }
            core.restore_snapshot_native(id).unwrap();
            if !recreated {
                type_lines(&mut core, para, control, 3, false);
            }
            let got = row_heights(&core, para, control);
            if (got.iter().zip(&want)).any(|(a, b)| (a - b).abs() >= 1.0) {
                failures.push(format!("{name} HWPX={hwpx}: {want:?} → {got:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// 스냅샷과 지금 문서의 표나 구역 수가 달라도 불러온 높이는 제 표만 따라간다.
#[test]
fn loaded_row_heights_follow_their_own_table_through_a_restore() {
    // (이름, 스냅샷 뒤에 하는 편집)
    type Step = fn(&mut DocumentCore, usize);
    let cases: [(&str, Step); 3] = [
        ("앞에 표 넣기", |core, para| {
            core.split_paragraph_native(0, para, 0, None).unwrap();
            core.create_table_native(0, para, 0, 3, 3).unwrap();
        }),
        ("표 지우기", |core, para| {
            core.delete_paragraph_native(0, para).unwrap();
        }),
        ("구역 넣기", |core, para| {
            let last = core.document().sections[0].paragraphs.len() - 1;
            assert!(last > para);
            core.split_section_native(0, last, 0).unwrap();
        }),
    ];
    let mut failures = Vec::new();
    for (name, step) in cases {
        for redo in [false, true] {
            let (mut core, para, control) = reopened_as(false, false);
            let end = core.document().sections[0].paragraphs.len() - 1;
            core.split_paragraph_native(0, end, 0, None).unwrap();
            let loaded = row_heights(&core, para, control);
            type_lines(&mut core, para, control, 3, true);
            let before = core.save_snapshot_native();
            step(&mut core, para);
            let after = core.save_snapshot_native();
            core.restore_snapshot_native(before).unwrap();
            if redo {
                core.restore_snapshot_native(after).unwrap();
                core.restore_snapshot_native(before).unwrap();
            }
            type_lines(&mut core, para, control, 3, false);
            let got = row_heights(&core, para, control);
            if (got.iter().zip(&loaded)).any(|(a, b)| (a - b).abs() >= 1.0) {
                failures.push(format!("{name} 다시 실행={redo}: {loaded:?} → {got:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// 구역을 나누고 합치거나 벌로 늘리거나, 지운 문단을 조각으로 되돌린 뒤에도 표는 불러온 행 높이를 지킨다.
#[test]
fn rebuilding_the_layout_keeps_the_loaded_row_heights() {
    type Step = fn(&mut DocumentCore, usize);
    let cases: [(&str, Step); 4] = [
        ("구역 나누고 합치기", |core, para| {
            core.split_section_native(0, para, 0).unwrap();
            core.merge_section_native(1).unwrap();
        }),
        ("구역 늘리기", |core, _| {
            core.repeat_sections_native(2, None).unwrap();
        }),
        ("지운 문단 되돌리기", |core, _| {
            let last = core.document().sections[0].paragraphs.len() - 1;
            core.split_paragraph_native(0, last, 0, None).unwrap();
            let fragment = core.capture_delete_range_native(0, last, last + 1).unwrap();
            core.delete_range_native(0, last, 0, last + 1, 0, None)
                .unwrap();
            core.restore_delete_fragment_native(fragment).unwrap();
        }),
        ("새 번호로 시작", |core, _| {
            let last = core.document().sections[0].paragraphs.len() - 1;
            core.apply_para_format_native(0, last, r#"{"headType":"Outline","paraLevel":0}"#)
                .unwrap();
            core.set_numbering_restart_native(0, last, 2, 3).unwrap();
        }),
    ];
    let mut failures = Vec::new();
    for (name, step) in cases {
        let (mut core, para, control) = reopened_as(false, false);
        let end = core.document().sections[0].paragraphs.len() - 1;
        core.split_paragraph_native(0, end, 0, None).unwrap();
        let loaded = row_heights(&core, para, control);
        type_lines(&mut core, para, control, 3, true);
        step(&mut core, para);
        let sections = &core.document().sections;
        let (para, control) = (sections[0].paragraphs.iter().enumerate())
            .find_map(|(para, p)| {
                let table = |control: &Control| matches!(control, Control::Table(_));
                Some((para, p.controls.iter().position(table)?))
            })
            .unwrap();
        type_lines(&mut core, para, control, 3, false);
        let got = row_heights(&core, para, control);
        if (got.iter().zip(&loaded)).any(|(a, b)| (a - b).abs() >= 1.0) {
            failures.push(format!("{name}: {loaded:?} → {got:?}"));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// 모든 칸에 글이 있고 첫 칸만 40pt인 3×3 표를 저장하고 다시 연 문서.
fn filled(inline: bool, hwpx: bool) -> DocumentCore {
    let (mut core, para, control) = reopened_as(inline, hwpx);
    for cell in [0, 1, 2, 3, 5, 6, 7, 8] {
        core.insert_text_in_cell_native(0, para, control, cell, 0, 0, "칸글")
            .unwrap();
    }
    let last = core.document().sections[0].paragraphs.len() - 1;
    core.insert_text_native(0, last, 0, "뒤 글").unwrap();
    let saved = if hwpx {
        core.export_hwpx_native().unwrap()
    } else {
        core.export_hwp_native().unwrap()
    };
    DocumentCore::from_bytes(&saved).unwrap()
}

fn first_table(core: &DocumentCore) -> (usize, usize) {
    core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(para, paragraph)| {
            let table = |control: &Control| matches!(control, Control::Table(_));
            Some((para, paragraph.controls.iter().position(table)?))
        })
        .unwrap()
}

/// 표 높이(sz)와 행마다 그린 높이.
fn sizes(core: &DocumentCore) -> (u32, Vec<i64>) {
    let (para, control) = first_table(core);
    let Control::Table(table) = &core.document().sections[0].paragraphs[para].controls[control]
    else {
        unreachable!()
    };
    let json = core
        .get_table_cell_bboxes_by_path_native(
            0,
            para,
            &format!(r#"[{{"controlIndex":{control},"cellIndex":0,"cellParaIndex":0}}]"#),
        )
        .unwrap();
    let cells: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap();
    let rows = cells
        .iter()
        .step_by(usize::from(table.col_count))
        .map(|cell| cell["h"].as_f64().unwrap().round() as i64)
        .collect();
    (table.common.height, rows)
}

#[test]
fn a_batch_that_moves_the_table_to_another_paragraph_still_fits_its_height() {
    // 표 앞에서 문단을 나누거나 앞 문단에 합치면 표가 다른 문단으로 간다. 측정값이 따라가지 않으면 표 높이가
    // 그대로였다.
    type Step = fn(&mut DocumentCore);
    let smaller: Step = |core| {
        let (para, control) = first_table(core);
        core.apply_char_format_in_cell_native(0, para, control, 4, 0, 0, 3, r#"{"fontSize":1000}"#)
            .unwrap();
    };
    let longer: Step = |core| {
        let (para, control) = first_table(core);
        core.insert_text_in_cell_native(0, para, control, 8, 0, 0, &"긴 글 ".repeat(40))
            .unwrap();
    };
    let split: Step = |core| {
        core.split_paragraph_native(0, first_table(core).0, 0, None)
            .unwrap();
    };
    let merge: Step = |core| {
        core.merge_paragraph_native(0, first_table(core).0).unwrap();
    };
    let page_break: Step = |core| {
        core.insert_page_break_native(0, first_table(core).0, 0)
            .unwrap();
    };
    let below = |core: &DocumentCore| {
        let last = core.document().sections[0].paragraphs.len() - 1;
        let json = core.get_cursor_rect_native(0, last, 0).unwrap();
        let rect: serde_json::Value = serde_json::from_str(&json).unwrap();
        (
            rect["pageIndex"].as_u64().unwrap(),
            rect["y"].as_f64().unwrap().round() as i64,
        )
    };
    for hwpx in [false, true] {
        let cases: [(&str, &[Step]); 8] = [
            ("나누기, 작은 글자", &[split, smaller]),
            ("작은 글자, 나누기", &[smaller, split]),
            ("나누기, 긴 글", &[split, longer]),
            ("긴 글, 나누기", &[longer, split]),
            ("쪽 나누기, 작은 글자", &[page_break, smaller]),
            ("작은 글자, 쪽 나누기", &[smaller, page_break]),
            ("나누고 합치기, 작은 글자", &[split, merge, smaller]),
            ("작은 글자, 나누고 합치기", &[smaller, split, merge]),
        ];
        for (name, steps) in cases {
            let mut single = filled(true, hwpx);
            let mut batch = filled(true, hwpx);
            let before = sizes(&single);
            batch.begin_batch_native().unwrap();
            for step in steps {
                step(&mut single);
                step(&mut batch);
            }
            batch.end_batch_native().unwrap();
            let expected = (sizes(&single), below(&single));
            assert_ne!(expected.0, before, "{name} hwpx={hwpx}");
            assert_eq!(
                (sizes(&batch), below(&batch)),
                expected,
                "{name} hwpx={hwpx}"
            );
        }
    }
}

#[test]
fn a_command_shrinks_rows_whose_text_was_deleted_and_laid_out_before() {
    // 글을 지우고 쪽을 나눈 뒤의 명령은 직전 측정과 견주면 줄어든 내용을 모른다. 바로 이어진 명령과 같아야 한다.
    // 한/글 12.30 Mac은 저장된 표 높이가 행보다 커도 행을 내용 높이로 그린다. 저장한 표 높이가 행과 같아야
    // 다시 열어도 행이 늘어나지 않는다.
    const ROW: u32 = 1000 + 141 * 2;
    for (inline, hwpx) in [(false, false), (false, true), (true, false), (true, true)] {
        let case = format!("글자처럼={inline} hwpx={hwpx}");
        let mut long = filled(inline, hwpx);
        let (para, control) = first_table(&long);
        long.apply_char_format_in_cell_native(0, para, control, 4, 0, 0, 3, r#"{"fontSize":1000}"#)
            .unwrap();
        long.insert_text_in_cell_native(0, para, control, 4, 0, 3, &"긴글".repeat(60))
            .unwrap();
        let saved = if hwpx {
            long.export_hwpx_native().unwrap()
        } else {
            long.export_hwp_native().unwrap()
        };
        let [mut laid_out, at_once, restored] =
            [(true, false), (false, false), (true, true)].map(|(laid_out, restored)| {
                let mut core = DocumentCore::from_bytes(&saved).unwrap();
                let (para, control) = first_table(&core);
                assert!(sizes(&core).1[1] > 100, "{case}: 긴 글이 든 행");
                core.delete_text_in_cell_native_deferred_pagination(0, para, control, 4, 0, 3, 120)
                    .unwrap();
                if laid_out {
                    core.flush_deferred_pagination();
                }
                if restored {
                    let id = core.save_snapshot_native();
                    core.restore_snapshot_native(id).unwrap();
                }
                core.set_cell_properties_native(0, para, control, 0, r#"{"fieldName":"x"}"#)
                    .unwrap();
                core
            });
        let assert_content = |core: &DocumentCore, when: &str| {
            let (height, rows) = sizes(core);
            assert_eq!(rows, [17, 17, 17], "{case} {when}");
            assert!(height.abs_diff(3 * ROW) <= 10, "{case} {when}: {height}");
        };
        assert_content(&at_once, "바로 명령");
        assert_content(&laid_out, "쪽을 나눈 뒤 명령");
        assert_content(&restored, "스냅샷으로 되돌린 뒤 명령");
        for (format, saved) in [
            ("hwp", laid_out.export_hwp_native().unwrap()),
            ("hwpx", laid_out.export_hwpx_native().unwrap()),
        ] {
            assert_content(&DocumentCore::from_bytes(&saved).unwrap(), format);
        }
        let id = laid_out.save_snapshot_native();
        laid_out.restore_snapshot_native(id).unwrap();
        assert_content(&laid_out, "다시 짜기");
    }
}

/// 표 높이(sz)를 행 내용보다 `extra`(HWPUNIT)만큼 크게 저장한 떠 있는 3×3 HWP 표.
fn stretched(extra: u32) -> DocumentCore {
    let reopen =
        |core: &DocumentCore| DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
    let mut core = filled(false, false);
    let (para, control) = first_table(&core);
    core.apply_char_format_in_cell_native(0, para, control, 4, 0, 0, 3, r#"{"fontSize":1000}"#)
        .unwrap();
    let mut core = reopen(&core);
    let Control::Table(table) =
        &mut core.document_mut().sections[0].paragraphs[para].controls[control]
    else {
        unreachable!()
    };
    table.common.height += extra;
    let height = table.common.height.to_le_bytes();
    table.raw_ctrl_data[16..20].copy_from_slice(&height);
    reopen(&core)
}

fn name_first_cell(core: &mut DocumentCore) {
    let (para, control) = first_table(core);
    core.set_cell_properties_native(0, para, control, 0, r#"{"fieldName":"x"}"#)
        .unwrap();
}

#[test]
fn deleting_text_added_after_opening_keeps_the_rows_as_opened() {
    // 연 뒤에 넣은 글을 지운 것은 불러온 내용이 준 것이 아니다. 사이에 명령이 있었어도 행이 불러온 높이로 돌아온다.
    let mut core = stretched(6000);
    let (para, control) = first_table(&core);
    let opened = sizes(&core);
    assert_eq!(opened.1, [44, 44, 44], "표 높이로 늘어난 행");
    core.insert_text_in_cell_native(0, para, control, 4, 0, 3, &"긴글".repeat(60))
        .unwrap();
    name_first_cell(&mut core);
    core.delete_text_in_cell_native(0, para, control, 4, 0, 3, 120)
        .unwrap();
    name_first_cell(&mut core);
    assert_eq!(sizes(&core), opened);
    let saved = DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
    assert_eq!(sizes(&saved), opened, "다시 연 문서");
}

#[test]
fn repeated_commands_after_typing_do_not_grow_a_stretched_table() {
    // 행을 바꾸지 않는 명령은 몇 번을 실행해도 표를 키우지 않는다.
    for extra in [600, 2000, 6000] {
        let mut core = stretched(extra);
        let (para, control) = first_table(&core);
        core.insert_text_in_cell_native(0, para, control, 4, 0, 3, &"긴글".repeat(60))
            .unwrap();
        let typed = sizes(&core).1;
        for time in 1..=3 {
            name_first_cell(&mut core);
            assert_eq!(sizes(&core).1, typed, "{extra}만큼 큰 표, 명령 {time}번");
        }
    }
}
