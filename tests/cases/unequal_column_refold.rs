//! 너비가 다른 단으로 옮겨 간 문단은 어떤 편집 뒤에도 그 단 너비로 줄을 접는다. 옛 줄이 남으면 화면의 줄 나눔이 저장한
//! 뒤 다시 연 문서와 다르다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

/// 13408·26844 너비의 두 단에 여러 줄 문단을 채운 문서.
fn two_columns() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.set_column_def_native(0, 2, 0, false, 2268).unwrap();
    for para in &mut core.document_mut().sections[0].paragraphs {
        for control in &mut para.controls {
            if let Control::ColumnDef(def) = control {
                def.widths = vec![13408, 26844];
                def.gaps = vec![2268, 0];
                def.proportional_widths = false;
            }
        }
    }
    let text = "말 ".repeat(20);
    for para in 0..40 {
        if para > 0 {
            core.split_paragraph_native(0, para - 1, 40, None).unwrap();
        }
        core.insert_text_native(0, para, 0, &text).unwrap();
    }
    core
}

/// 놓인 단의 너비로 접히지 않은 줄 (쪽, 문단, 줄 너비).
fn stale_lines(core: &DocumentCore) -> Vec<(u32, u64, i32)> {
    let mut out = Vec::new();
    for page in 0..core.page_count() {
        let layout = core.get_page_text_layout_native(page).unwrap();
        let layout: serde_json::Value = serde_json::from_str(&layout).unwrap();
        let runs = layout["runs"].as_array().unwrap();
        let left = (runs.iter())
            .filter_map(|run| run["x"].as_f64())
            .fold(f64::MAX, f64::min);
        for run in runs {
            let (Some(para), Some(start), Some(x)) = (
                run["paraIdx"].as_u64(),
                run["charStart"].as_u64(),
                run["x"].as_f64(),
            ) else {
                continue;
            };
            let paragraph = &core.document().sections[0].paragraphs[para as usize];
            let Some(&at) = paragraph.char_offsets.get(start as usize) else {
                continue;
            };
            let mut lines = paragraph.line_segs.iter().rev();
            let line = lines.find(|line| line.text_start <= at).unwrap();
            // 넓은 단은 좁은 단(약 179px)과 간격 뒤에서 시작한다.
            if (line.segment_width > 20000) != (x > left + 190.0) {
                out.push((page, para, line.segment_width));
            }
        }
    }
    out
}

#[test]
fn every_edit_folds_lines_again_for_the_column_they_land_in() {
    type Edit<'a> = (&'a str, &'a dyn Fn(&mut DocumentCore));
    let edits: [Edit; 7] = [
        ("그대로", &|_| {}),
        ("문단 간격", &|core| {
            core.apply_para_format_native(0, 1, r#"{"spacingBefore":20000}"#)
                .unwrap();
        }),
        ("글자 크기", &|core| {
            core.apply_char_format_native(0, 1, 0, 40, r#"{"fontSize":3000}"#)
                .unwrap();
        }),
        ("표", &|core| {
            core.create_table_native(0, 1, 0, 12, 1).unwrap();
        }),
        ("위 여백", &|core| {
            core.set_page_def_native(0, r#"{"marginTop":15000}"#)
                .unwrap();
        }),
        ("지우기", &|core| {
            core.delete_range_native(0, 1, 0, 9, 0, None).unwrap();
        }),
        ("붙이기", &|core| {
            core.copy_selection_native(0, 1, 0, 9, 40).unwrap();
            core.paste_internal_native(0, 1, 0).unwrap();
        }),
    ];
    for (name, edit) in edits {
        let mut core = two_columns();
        edit(&mut core);
        assert_eq!(stale_lines(&core), [], "{name}");
    }
}
