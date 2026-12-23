//! 한글로 저장한 문서에서 칸의 글자 크기나 여백을 줄이면 행이 다시 낮아지는지 본다. 글을 칠 때 다른
//! 행을 지키는 불러온 행 배분이 서식 변경까지 막으면, 다시 열기 전에는 행이 큰 채로 남는다.

#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

/// 가운데 칸 글이 40pt인 3×3 표를 HWP로 저장하고 다시 연 문서와 표 자리.
fn reopened(inline: bool) -> (DocumentCore, usize, usize) {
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
    let saved = core.export_hwp_native().unwrap();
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
