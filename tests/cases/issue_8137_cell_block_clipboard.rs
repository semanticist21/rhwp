//! Selection of a rectangular cell block copies cells into the normal clipboard.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use serde_json::Value;

#[test]
fn cell_block_clipboard_preserves_format_and_roundtrips() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let created: Value =
        serde_json::from_str(&core.create_table_native(0, 0, 0, 3, 3).unwrap()).unwrap();
    let para = created["paraIdx"].as_u64().unwrap() as usize;
    let ctrl = created["controlIdx"].as_u64().unwrap() as usize;
    for cell in 0..9 {
        core.insert_text_in_cell_native(0, para, ctrl, cell, 0, 0, &format!("Cell{cell}"))
            .unwrap();
    }
    core.apply_char_format_in_cell_native(0, para, ctrl, 4, 0, 0, 5, r#"{"bold":true}"#)
        .unwrap();
    let path = [(ctrl, 0, 0)];
    let original = core.export_hwp_native().unwrap();
    core.copy_table_cell_range_native(0, para, &path, [1, 1, 2, 2])
        .unwrap();
    assert_eq!(
        core.get_clipboard_text_native(),
        "Cell4\tCell5\nCell7\tCell8"
    );
    let html = core.get_clipboard_html_native();
    assert!(html.contains("<table"));
    assert!(html.contains("Cell4"));
    assert!(!html.contains("Cell0"));
    assert_eq!(core.export_hwp_native().unwrap(), original);
    core.insert_paragraph_native(0, para + 1).unwrap();
    core.paste_control_native(0, para + 1, 0).unwrap();
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        let tables: Vec<_> = reopened.document().sections[0]
            .paragraphs
            .iter()
            .flat_map(|p| &p.controls)
            .filter_map(|control| {
                if let Control::Table(table) = control {
                    Some(table)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(tables.len(), 2);
        let pasted = tables[1];
        assert_eq!((pasted.row_count, pasted.col_count), (2, 2));
        let contents: Vec<_> = pasted
            .cells
            .iter()
            .map(|c| c.paragraphs[0].text.as_str())
            .collect();
        assert_eq!(contents, ["Cell4", "Cell5", "Cell7", "Cell8"]);
        let p = &pasted.cells[0].paragraphs[0];
        let char_shape_id = p.char_shape_id_at(0).unwrap() as usize;
        assert!(reopened.document().doc_info.char_shapes[char_shape_id].bold);
    }
}

#[test]
fn inserting_a_wider_block_lays_the_pages_out_no_more_often() {
    use rhwp::diagnostics::perf_counters::WorkCounters;
    let paste = |size: u16, mode: &str| {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        let created: Value =
            serde_json::from_str(&core.create_table_native(0, 0, 0, 3, 3).unwrap()).unwrap();
        let para = created["paraIdx"].as_u64().unwrap() as usize;
        let ctrl = created["controlIdx"].as_u64().unwrap() as usize;
        for cell in 0..9 {
            core.insert_text_in_cell_native(0, para, ctrl, cell, 0, 0, &format!("Cell{cell}"))
                .unwrap();
        }
        let last = size - 1;
        core.copy_table_cell_range_native(0, para, &[(ctrl, 0, 0)], [0, 0, last, last])
            .unwrap();
        let before = WorkCounters::current();
        core.paste_table_cells_native(0, para, ctrl, 0, 0, mode)
            .unwrap();
        let laid = WorkCounters::current().since(before).typeset_paragraphs;
        let boxes = |core: &DocumentCore| {
            let boxes = core
                .get_table_cell_bboxes_at_page_native(0, para, ctrl, 0)
                .unwrap();
            serde_json::from_str::<Value>(&boxes).unwrap()
        };
        let drawn = boxes(&core);
        assert_eq!(
            drawn.as_array().unwrap().len(),
            match (mode, size) {
                ("overwrite", _) => 9,
                // 블록 마지막 줄(칸)은 표의 남은 줄(칸)까지 병합한다.
                (_, size) => 9 + usize::from(size * size),
            }
        );
        // 붙인 직후의 그림이 모든 쪽을 다시 나눈 그림과 같다.
        core.begin_batch_native().unwrap();
        core.end_batch_native().unwrap();
        assert_eq!(boxes(&core), drawn, "{mode} {size}");
        laid
    };
    for mode in ["overwrite", "left", "right", "up", "down"] {
        let once = paste(1, mode);
        assert!(once > 0);
        assert_eq!(paste(3, mode), once, "{mode}");
    }
}

/// 끼워 붙인 병합 셀은 복사한 셀의 아래쪽·오른쪽 선을 그대로 지닌다. 그 자리에 먼저 끼운 빈칸의 선이 남지 않는다.
/// 한컴 12.30은 병합한 셀 하나를 표의 끝까지 닿는 줄이나 칸 하나로 끼운다.
#[test]
fn a_pasted_merged_cell_keeps_its_own_borders() {
    for (mode, row, col, size) in [("right", 0, 3, (3, 4, 3, 1)), ("down", 3, 0, (4, 3, 1, 3))] {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        let created: Value =
            serde_json::from_str(&core.create_table_native(0, 0, 0, 3, 3).unwrap()).unwrap();
        let para = created["paraIdx"].as_u64().unwrap() as usize;
        let ctrl = created["controlIdx"].as_u64().unwrap() as usize;
        core.merge_table_cells_native(0, para, ctrl, 0, 0, 1, 1)
            .unwrap();
        let line = r##"{"type":8,"width":6,"color":"#000000"}"##;
        let props = format!(r#"{{"borderRight":{line},"borderBottom":{line}}}"#);
        core.set_cell_properties_native(0, para, ctrl, 0, &props)
            .unwrap();
        let border = |core: &DocumentCore, row: u16, col: u16| {
            let Control::Table(table) =
                &core.document().sections[0].paragraphs[para].controls[ctrl]
            else {
                panic!("표가 아닙니다");
            };
            let id = table.cell_at(row, col).unwrap().border_fill_id;
            core.document().doc_info.border_fills[usize::from(id) - 1].borders
        };
        let own = border(&core, 0, 0);
        assert_ne!(own, border(&core, 2, 2));
        core.copy_table_cell_range_native(0, para, &[(ctrl, 0, 0)], [0, 0, 1, 1])
            .unwrap();
        core.paste_table_cells_native(0, para, ctrl, 2, 2, mode)
            .unwrap();
        let Control::Table(table) = &core.document().sections[0].paragraphs[para].controls[ctrl]
        else {
            panic!("표가 아닙니다");
        };
        let cell = table.cell_at(row, col).unwrap();
        let placed = (
            table.row_count,
            table.col_count,
            cell.row_span,
            cell.col_span,
        );
        assert_eq!(placed, size, "{mode}");
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let saved = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(
                [border(&core, row, col), border(&saved, row, col)],
                [own; 2],
                "{mode}"
            );
        }
    }
}

/// 병합 셀로만 덮인 칸이나 줄을 끼워 붙여도 병합 셀은 복사한 크기로 들어간다. 한컴 2024도 7520 두 칸을 합친 셀을
/// 15040으로 끼운다.
#[test]
fn an_inserted_block_keeps_the_size_of_tracks_only_a_merged_cell_covers() {
    for (mode, block) in [("left", [1, 0, 2, 3]), ("up", [0, 1, 3, 2])] {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        let created: Value =
            serde_json::from_str(&core.create_table_native(0, 0, 0, 4, 4).unwrap()).unwrap();
        let para = created["paraIdx"].as_u64().unwrap() as usize;
        let ctrl = created["controlIdx"].as_u64().unwrap() as usize;
        core.merge_table_cells_native(0, para, ctrl, 1, 1, 2, 2)
            .unwrap();
        let merged = |core: &DocumentCore, row: u16, col: u16| {
            let Control::Table(table) =
                &core.document().sections[0].paragraphs[para].controls[ctrl]
            else {
                panic!("표가 아닙니다");
            };
            let cell = table.cell_at(row, col).unwrap();
            let size = if mode == "left" {
                cell.width
            } else {
                cell.height
            };
            ((cell.row_span, cell.col_span), size)
        };
        let (_, own) = merged(&core, 1, 1);
        core.copy_table_cell_range_native(0, para, &[(ctrl, 0, 0)], block)
            .unwrap();
        core.paste_table_cells_native(0, para, ctrl, 0, 0, mode)
            .unwrap();
        // 병합 셀만 있는 줄은 한컴처럼 한 줄로 줄어든다. 칸은 아직 줄이지 않는다.
        let (row, col, spans) = if mode == "left" {
            (0, 1, (4, 2))
        } else {
            (1, 0, (1, 4))
        };
        assert_eq!(merged(&core, row, col), (spans, own), "{mode}");
    }
}
