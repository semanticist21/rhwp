//! 각주·미주·표 번호가 든 줄이나 칸을 지우면 표 밖 문단의 번호도 바뀐다. 표를 품은 문단만 다시 짜는
//! 표 명령이 그 문단들까지 새 번호로 그리는지, 문서를 통째로 다시 짠 결과와 견준다.

#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

const AFTER: usize = 3;

/// 첫 줄 첫 칸에 각주·미주와 표가 있고, 표 뒤 문단에도 각주·미주와 표가 있는 문서.
fn document() -> (DocumentCore, usize, usize) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    for index in 0..6 {
        core.insert_text_native(0, index, 0, "본문 글").unwrap();
        core.split_paragraph_native(0, index, 4, None).unwrap();
    }
    core.create_table_native(0, AFTER, 0, 2, 2).unwrap();
    core.create_table_native(0, 0, 0, 3, 3).unwrap();
    let (para, control) = core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(para, paragraph)| {
            let table = |control: &Control| matches!(control, Control::Table(_));
            Some((para, paragraph.controls.iter().position(table)?))
        })
        .unwrap();
    core.insert_text_in_cell_native(0, para, control, 0, 0, 0, "칸 글")
        .unwrap();
    let path = [(control, 0, 0)];
    core.insert_footnote_by_path_native(0, para, &path, 1)
        .unwrap();
    core.insert_endnote_by_path_native(0, para, &path, 1)
        .unwrap();
    // 두 표에 번호가 붙는 캡션을 단다.
    let caption = r#"{"hasCaption":true}"#;
    let later = core.document().sections[0]
        .paragraphs
        .iter()
        .rposition(|paragraph| {
            let table = |control: &Control| matches!(control, Control::Table(_));
            paragraph.controls.iter().any(table)
        })
        .unwrap();
    core.set_table_properties_native(0, para, control, caption)
        .unwrap();
    core.set_table_properties_native(0, later, 0, caption)
        .unwrap();
    let last = core.document().sections[0].paragraphs.len() - 2;
    core.insert_footnote_native(0, last, 2).unwrap();
    core.insert_endnote_native(0, last, 2).unwrap();
    (core, para, control)
}

/// 표 밖 문단에 있는 각주와 미주의 번호.
fn later_notes(core: &DocumentCore) -> Vec<u16> {
    core.document().sections[0]
        .paragraphs
        .iter()
        .flat_map(|paragraph| &paragraph.controls)
        .filter_map(|control| match control {
            Control::Footnote(note) => Some(note.number),
            Control::Endnote(note) => Some(note.number),
            _ => None,
        })
        .collect()
}

fn pages(core: &DocumentCore) -> Vec<String> {
    (0..core.page_count())
        .map(|page| core.build_page_render_tree(page).unwrap().root.to_json())
        .collect()
}

#[test]
fn removing_a_row_or_column_with_notes_redraws_the_later_numbers() {
    type Edit = fn(&mut DocumentCore, usize, usize);
    let edits: [(&str, u16, Edit); 4] = [
        ("줄 지우기", 1, |core, para, control| {
            core.delete_table_row_native(0, para, control, 0).unwrap();
        }),
        ("칸 지우기", 1, |core, para, control| {
            core.delete_table_column_native(0, para, control, 0)
                .unwrap();
        }),
        ("셀 합치기", 2, |core, para, control| {
            core.merge_table_cells_native(0, para, control, 0, 0, 1, 1)
                .unwrap();
        }),
        ("줄 넣기", 2, |core, para, control| {
            core.insert_table_row_native(0, para, control, 0, false)
                .unwrap();
        }),
    ];
    for (name, number, edit) in edits {
        let (mut core, para, control) = document();
        let before = pages(&core);
        edit(&mut core, para, control);
        let drawn = pages(&core);
        assert_ne!(drawn, before, "{name}: 바뀐 것이 없다");
        assert_eq!(later_notes(&core), [number; 2], "{name}: 뒤 주석 번호");
        let whole = core.save_snapshot_native();
        core.restore_snapshot_native(whole).unwrap();
        assert_eq!(drawn, pages(&core), "{name}: 다시 짠 쪽과 다르다");
    }
}

#[test]
fn removing_a_row_or_column_of_a_nested_table_renumbers_the_later_notes() {
    for (name, delete_row) in [("줄 지우기", true), ("칸 지우기", false)] {
        let (mut core, para, control) = document();
        let host = [(control, 4, 0)];
        core.create_table_in_cell_by_path_native(0, para, &host, 0, 2, 2, None, None, true)
            .unwrap();
        let Control::Table(outer) = &core.document().sections[0].paragraphs[para].controls[control]
        else {
            unreachable!()
        };
        let (host_para, inner) = outer.cells[4]
            .paragraphs
            .iter()
            .enumerate()
            .find_map(|(index, paragraph)| {
                let table = |control: &Control| matches!(control, Control::Table(_));
                Some((index, paragraph.controls.iter().position(table)?))
            })
            .unwrap();
        let path = [(control, 4, host_para), (inner, 0, 0)];
        core.insert_footnote_by_path_native(0, para, &path, 0)
            .unwrap();
        core.insert_endnote_by_path_native(0, para, &path, 0)
            .unwrap();
        assert_eq!(later_notes(&core), [3; 2], "{name}: 지우기 전 번호");
        if delete_row {
            core.delete_table_row_by_path_native(0, para, &path, 0)
                .unwrap();
        } else {
            core.delete_table_column_by_path_native(0, para, &path, 0)
                .unwrap();
        }
        assert_eq!(later_notes(&core), [2; 2], "{name}: 뒤 주석 번호");
        let drawn = pages(&core);
        let whole = core.save_snapshot_native();
        core.restore_snapshot_native(whole).unwrap();
        assert_eq!(drawn, pages(&core), "{name}: 다시 짠 쪽과 다르다");
    }
}
