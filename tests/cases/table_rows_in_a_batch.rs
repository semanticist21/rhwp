//! 표 정렬처럼 줄을 잇달아 붙이고 지우는 묶음 편집은 하나씩 한 편집과 화면·저장본이 같다.
//! 묶음 안에서는 표를 품은 문단만 다시 짜고 구역은 끝에 한 번 짠다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::wasm_api::HwpDocument;

const ROWS: u16 = 12;

/// 앞뒤에 본문이 있는 표. 칸마다 글이 있고 줄마다 높이가 다르다.
fn document(treat_as_char: bool) -> (HwpDocument, usize, usize) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    for para in 0..40 {
        doc.insert_text_native(0, para, 0, &"본문 글입니다. ".repeat(8))
            .unwrap();
        let end = doc.document().sections[0].paragraphs[para]
            .text
            .chars()
            .count();
        doc.split_paragraph_native(0, para, end, None).unwrap();
    }
    let created: serde_json::Value = serde_json::from_str(
        &doc.create_table_ex_native(0, 5, 0, ROWS, 2, treat_as_char, None, None)
            .unwrap(),
    )
    .unwrap();
    let para = created["paraIdx"].as_u64().unwrap() as usize;
    let control = created["controlIdx"].as_u64().unwrap() as usize;
    for row in 0..ROWS {
        for col in 0..2 {
            let cell = usize::from(row * 2 + col);
            let text = format!("{row}-{col} ").repeat(usize::from(row % 3) * 12 + 1);
            doc.insert_text_in_cell_native(0, para, control, cell, 0, 0, &text)
                .unwrap();
        }
    }
    (doc, para, control)
}

/// 마지막 줄부터 하나씩 맨 위로 옮긴다.
fn reverse_rows(doc: &mut HwpDocument, para: usize, control: usize) {
    for row in 1..ROWS {
        doc.copy_table_cells_native(0, para, control, row, 0, row, 1)
            .unwrap();
        doc.paste_table_cells_native(0, para, control, 0, 0, "up")
            .unwrap();
        doc.delete_table_row_native(0, para, control, row + 1)
            .unwrap();
    }
}

#[test]
fn rows_moved_in_a_batch_match_rows_moved_one_by_one() {
    for treat_as_char in [false, true] {
        let (mut single, para, control) = document(treat_as_char);
        reverse_rows(&mut single, para, control);
        let (mut batched, para, control) = document(treat_as_char);
        batched.begin_batch_native().unwrap();
        reverse_rows(&mut batched, para, control);
        batched.end_batch_native().unwrap();

        assert_eq!(batched.page_count(), single.page_count());
        for page in 0..single.page_count() {
            assert!(
                batched.render_page_svg_native(page).unwrap()
                    == single.render_page_svg_native(page).unwrap(),
                "글자처럼 {treat_as_char}, {page}쪽"
            );
        }
        assert!(batched.export_hwpx().unwrap() == single.export_hwpx().unwrap());
        assert!(batched.export_hwp().unwrap() == single.export_hwp().unwrap());
    }
}

/// 본문의 표가 놓인 (문단, 컨트롤).
fn tables(doc: &HwpDocument) -> Vec<(usize, usize)> {
    let paragraphs = doc.document().sections[0].paragraphs.iter().enumerate();
    paragraphs
        .flat_map(|(para, p)| {
            let controls = p.controls.iter().enumerate();
            controls
                .filter(|(_, control)| matches!(control, Control::Table(_)))
                .map(move |(control, _)| (para, control))
        })
        .collect()
}

/// 표마다 행 높이(px).
fn row_heights(doc: &HwpDocument) -> Vec<Vec<i64>> {
    tables(doc)
        .into_iter()
        .map(|(para, control)| {
            let path = format!(r#"[{{"controlIndex":{control},"cellIndex":0,"cellParaIndex":0}}]"#);
            let json = doc
                .get_table_cell_bboxes_by_path_native(0, para, &path)
                .unwrap();
            let cells: Vec<serde_json::Value> = serde_json::from_str(&json).unwrap();
            cells
                .iter()
                .map(|cell| cell["h"].as_f64().unwrap().round() as i64)
                .collect()
        })
        .collect()
}

/// 글자 크기가 달라 행 높이가 다른 한 칸짜리 표 셋을 담은 파일.
fn three_tables() -> Vec<u8> {
    let mut made = HwpDocument::create_empty();
    made.create_blank_document_native().unwrap();
    made.insert_text_native(0, 0, 0, "끝 문단").unwrap();
    for size in [1500, 2500, 4000] {
        made.create_table_native(0, 0, 0, 3, 1).unwrap();
        let (para, control) = tables(&made)[0];
        for cell in 0..3 {
            made.insert_text_in_cell_native(0, para, control, cell, 0, 0, "글")
                .unwrap();
            let size = format!(r#"{{"fontSize":{size}}}"#);
            made.apply_char_format_in_cell_native(0, para, control, cell, 0, 0, 1, &size)
                .unwrap();
        }
    }
    made.export_hwp().unwrap()
}

#[test]
fn each_table_keeps_its_own_rows_when_others_are_removed_or_moved() {
    let bytes = three_tables();
    let new_table = |doc: &mut HwpDocument| {
        let last = doc.document().sections[0].paragraphs.len() - 1;
        doc.create_table_native(0, last, 0, 3, 1).unwrap();
    };
    let edits: [(&str, &dyn Fn(&mut HwpDocument)); 5] = [
        ("표를 지우고 새 표", &|doc| {
            let (para, control) = tables(doc)[0];
            doc.delete_table_control_native(0, para, control).unwrap();
            new_table(doc);
        }),
        (
            "새 표를 만들고 다른 표를 모두 지우기",
            &|doc| {
                new_table(doc);
                for _ in 0..3 {
                    let (para, control) = tables(doc)[0];
                    doc.delete_table_control_native(0, para, control).unwrap();
                }
            },
        ),
        ("표를 범위로 지우고 새 표", &|doc| {
            let (para, _) = tables(doc)[0];
            doc.delete_range_logical_native(0, para, 0, para + 1, 0)
                .unwrap();
            new_table(doc);
        }),
        ("표를 다음 표와 붙이고 새 표", &|doc| {
            let (para, control) = tables(doc)[0];
            doc.merge_table_with_next_by_path_native(0, para, &[(control, 0, 0)])
                .unwrap();
            new_table(doc);
        }),
        (
            "글자처럼 취급한 표를 다음 표 아래로 옮기기",
            &|doc| {
                let [_, (para, control), (next, _)] = tables(doc)[..] else {
                    panic!("표 셋");
                };
                doc.set_table_properties_native(0, para, control, r#"{"treatAsChar":true}"#)
                    .unwrap();
                doc.move_standalone_table_native(0, para, control, next + 1)
                    .unwrap();
            },
        ),
    ];
    for (name, edit) in edits {
        let mut single = HwpDocument::new(&bytes).unwrap();
        edit(&mut single);
        let mut batched = HwpDocument::new(&bytes).unwrap();
        batched.begin_batch_native().unwrap();
        edit(&mut batched);
        batched.end_batch_native().unwrap();
        let saved = HwpDocument::new(&single.export_hwp().unwrap()).unwrap();

        assert_eq!(row_heights(&single), row_heights(&saved), "{name}: 저장본");
        assert_eq!(row_heights(&batched), row_heights(&single), "{name}: 묶음");
    }
}

#[test]
fn each_table_keeps_its_own_rows_when_typing_is_undone_and_redone() {
    // 스냅샷으로 되돌리면 표가 사본으로 바뀐다. 사본은 앞서 다른 표가 쓰던 메모리에 놓일 수 있다.
    let bytes = three_tables();
    for (rounds, table) in (2..8).flat_map(|rounds| (0..3).map(move |table| (rounds, table))) {
        let mut doc = HwpDocument::new(&bytes).unwrap();
        let rows = row_heights(&doc);
        doc.split_paragraph_native(0, 0, 0, None).unwrap();
        let (para, control) = tables(&doc)[table];
        let typed = doc.save_snapshot_native();
        doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, "가")
            .unwrap();
        let redo = doc.save_snapshot_native();
        for _ in 0..rounds {
            for id in [typed, redo] {
                let laid_out = doc
                    .restore_cell_typing_snapshot_native(id, 0, para, control, 0, 0)
                    .unwrap();
                assert!(!laid_out, "쪽 나눔을 미룬 되돌리기여야 한다");
            }
        }
        doc.merge_paragraph_native(0, 1).unwrap();
        let saved = HwpDocument::new(&doc.export_hwp().unwrap()).unwrap();
        assert_eq!(row_heights(&doc), rows, "{rounds}번, 표 {table}");
        assert_eq!(row_heights(&saved), rows, "저장본 {rounds}번, 표 {table}");
    }
}
