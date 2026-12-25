//! 표 칸에 친 글을 되돌릴 때 표 밖의 조합 결과를 다시 쓰는 복원이, 문서 전체를 다시 짜는 복원과
//! 같은 문서와 같은 쪽을 만드는지 견준다.

#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

const AT: (usize, usize) = (0, 0);

/// 긴 글 앞에 3×3 표가 있는 문서. 표의 컨트롤 번호와 함께 준다.
fn document() -> (DocumentCore, usize, usize) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    for index in 0..80 {
        let text = format!("{index} 가나다라 마바사 아자차카 타파하 ").repeat(3);
        core.insert_text_native(0, index, 0, &text).unwrap();
        let end = text.chars().count();
        core.split_paragraph_native(0, index, end, None).unwrap();
    }
    core.create_table_native(AT.0, AT.1, 0, 3, 3).unwrap();
    let (para, control) = core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(para, paragraph)| {
            let control = paragraph
                .controls
                .iter()
                .position(|control| matches!(control, Control::Table(_)))?;
            Some((para, control))
        })
        .unwrap();
    core.insert_text_in_cell_native(0, para, control, 4, 0, 0, "처음")
        .unwrap();
    (core, para, control)
}

fn pages(core: &DocumentCore) -> Vec<String> {
    (0..core.page_count())
        .map(|page| core.build_page_render_tree(page).unwrap().root.to_json())
        .collect()
}

fn body(core: &DocumentCore) -> String {
    format!("{:?}", core.document().sections)
}

#[test]
fn undoing_short_cell_typing_defers_pages_and_restores_everything() {
    let (mut core, para, control) = document();
    let (before, before_pages) = (body(&core), pages(&core));
    let undo = core.save_snapshot_native();
    core.insert_text_in_cell_native_deferred_pagination(0, para, control, 4, 0, 2, "글자")
        .unwrap();
    core.flush_deferred_pagination();
    let (after, after_pages) = (body(&core), pages(&core));
    assert_ne!(before_pages, after_pages);

    let redo = core.save_snapshot_native();
    let whole = core
        .restore_cell_typing_snapshot_native(undo, 0, para, control, 4, 0)
        .unwrap();
    assert!(!whole, "줄 높이가 그대로면 쪽 나눔을 미룬다");
    assert_eq!(body(&core), before);
    assert_eq!(pages(&core), before_pages, "쪽을 나누기 전 화면");
    core.flush_deferred_pagination();
    assert_eq!(pages(&core), before_pages, "쪽을 나눈 뒤 화면");

    let whole = core
        .restore_cell_typing_snapshot_native(redo, 0, para, control, 4, 0)
        .unwrap();
    assert!(!whole);
    assert_eq!(body(&core), after);
    assert_eq!(pages(&core), after_pages);
    core.flush_deferred_pagination();
    assert_eq!(pages(&core), after_pages);
}

#[test]
fn undoing_typing_that_grew_the_cell_rebuilds_the_pages() {
    let (mut core, para, control) = document();
    let (before, before_pages) = (body(&core), pages(&core));
    let undo = core.save_snapshot_native();
    core.insert_text_in_cell_native(0, para, control, 4, 0, 2, &"긴 글 ".repeat(60))
        .unwrap();
    let whole = core
        .restore_cell_typing_snapshot_native(undo, 0, para, control, 4, 0)
        .unwrap();
    assert!(whole, "줄 수가 바뀌면 바로 쪽을 나눈다");
    assert_eq!(body(&core), before);
    assert_eq!(pages(&core), before_pages);
}

#[test]
fn a_change_outside_the_table_is_not_reused() {
    let (mut core, para, control) = document();
    let before_pages = pages(&core);
    let undo = core.save_snapshot_native();
    core.insert_text_native(0, para + 5, 0, "표 밖").unwrap();
    let whole = core
        .restore_cell_typing_snapshot_native(undo, 0, para, control, 4, 0)
        .unwrap();
    assert!(whole);
    assert_eq!(pages(&core), before_pages);
}

#[test]
fn a_table_that_outgrew_its_saved_heights_keeps_its_rows_before_the_pages_are_laid_out() {
    let bytes = include_bytes!("../fixtures/semanticist21_next10_review/uneven-height-edited.hwpx");
    let mut core = DocumentCore::from_bytes(bytes).unwrap();
    let control = 2;
    assert!(matches!(
        core.document().sections[0].paragraphs[0].controls[control],
        Control::Table(_)
    ));
    // 다른 칸의 줄 수를 바꿔 저장된 행 높이를 버리게 한다.
    core.insert_text_in_cell_native(0, 0, control, 4, 0, 0, "바")
        .unwrap();
    let long = "긴 글을 넣어서 줄 수를 바꿉니다 ".repeat(3);
    core.insert_text_in_cell_native(0, 0, control, 2, 0, 0, &long)
        .unwrap();
    let before = pages(&core);
    let undo = core.save_snapshot_native();
    core.insert_text_in_cell_native_deferred_pagination(0, 0, control, 4, 0, 0, "마")
        .unwrap();
    core.flush_deferred_pagination();
    let whole = core
        .restore_cell_typing_snapshot_native(undo, 0, 0, control, 4, 0)
        .unwrap();
    assert!(!whole);
    assert_eq!(pages(&core), before, "쪽을 나누기 전 화면");
    core.flush_deferred_pagination();
    assert_eq!(pages(&core), before, "쪽을 나눈 뒤 화면");
}
