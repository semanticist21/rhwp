//! 여러 쪽에 걸친 칸 안 표를 다시 열어 셀을 줄로 나눈다. 옆 셀이 병합 셀이 되어 두 줄을 한 블록으로 자르는데,
//! 첫 줄의 컷을 블록의 칸 번호로 읽어 패닉하던 것을 지킨다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;

const LETTERS: [char; 4] = ['가', '나', '다', '라'];

fn first_table(paragraphs: &[Paragraph]) -> (usize, usize) {
    paragraphs
        .iter()
        .enumerate()
        .find_map(|(p, paragraph)| {
            (paragraph.controls.iter())
                .position(|c| matches!(c, Control::Table(_)))
                .map(|c| (p, c))
        })
        .expect("표")
}

/// 바깥 표의 문단과, 안쪽 표까지의 경로.
fn inner_path(core: &DocumentCore) -> (usize, [(usize, usize, usize); 2]) {
    let paragraphs = &core.document().sections[0].paragraphs;
    let (host, outer) = first_table(paragraphs);
    let Control::Table(table) = &paragraphs[host].controls[outer] else {
        unreachable!()
    };
    let (para, inner) = first_table(&table.cells[0].paragraphs);
    (host, [(outer, 0, para), (inner, 0, 0)])
}

/// 모든 쪽에 그린 글자 수. 셀마다 다른 글자를 넣었다.
fn drawn(core: &DocumentCore) -> [usize; 4] {
    let text: String = (0..core.page_count())
        .map(|page| core.extract_page_text_native(page).unwrap())
        .collect();
    LETTERS.map(|letter| text.chars().filter(|c| *c == letter).count())
}

#[test]
fn splitting_a_cell_of_a_reopened_tall_nested_table_keeps_every_letter() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.create_table_native(0, 0, 0, 1, 1).unwrap();
    let (host, outer) = first_table(&doc.document().sections[0].paragraphs);
    doc.create_table_in_cell_by_path_native(
        0,
        host,
        &[(outer, 0, 0)],
        0,
        2,
        2,
        Some(&[15000, 15000]),
        Some(&[1282, 1282]),
        false,
    )
    .unwrap();
    let (host, path) = inner_path(&doc);
    // 쪽에서 나뉘도록 두 표 모두 띄운다.
    let floating = r#"{"pageBreak":2,"treatAsChar":false,"textWrap":"TopAndBottom","vertRelTo":"Para","horzRelTo":"Para"}"#;
    for path in [&path[..1], &path] {
        doc.set_table_properties_by_path_native(0, host, path, floating)
            .unwrap();
    }
    for (cell, letter) in LETTERS.iter().enumerate() {
        let text = letter.to_string().repeat(600);
        let at = [path[0], (path[1].0, cell, 0)];
        doc.insert_text_in_cell_by_path(0, host, &at, 0, &text)
            .unwrap();
    }

    let mut doc = DocumentCore::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
    assert_eq!(drawn(&doc), [600; 4]);
    let pages = doc.page_count();
    assert!(pages > 1);
    let snapshot = doc.save_snapshot_native();
    let (host, path) = inner_path(&doc);
    doc.split_table_cells_by_path(0, host, &path, (1, 1, 1, 1), 2, 1, false, false)
        .unwrap();
    assert_eq!(drawn(&doc), [600; 4]);
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(drawn(&reopened), [600; 4]);
    }
    doc.restore_snapshot_native(snapshot).unwrap();
    assert_eq!(drawn(&doc), [600; 4]);
    assert_eq!(doc.page_count(), pages);
}
