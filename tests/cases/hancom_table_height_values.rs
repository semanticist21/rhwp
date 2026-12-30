//! 표 높이(sz)는 저장된 높이가 내용보다 크든 작든, 글자처럼 취급하든 띄우든 행의 합 하나로 정해진다.
//! 한컴 2024에서 같은 표를 열어 같은 편집을 하고 저장해 얻은 값(HWPUNIT)과 견준다(2026-12-30). 한컴은 여는 순간
//! 높이를 다시 정하지만 엔진은 편집한 표만 정하므로, 연 값은 규칙으로만 본다.
//! 주석 갱신: 2026-12-30 KST(+09:00).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::table_height::table_height;
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::table::Table;

const PNG: [u8; 65] = [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60,
    0x82,
];

/// 칸 두 개짜리 행 `rows`에 표 높이를 `stored`로 적어 HWPX로 저장하고 다시 연 문서와 표의 (문단, 컨트롤).
fn opened(
    rows: &[u32],
    stored: u32,
    inline: bool,
    fill: impl Fn(&mut DocumentCore, usize, usize),
) -> (DocumentCore, usize, usize) {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().expect("새 문서");
    let made = doc
        .create_table_ex_native(0, 0, 0, rows.len() as u16, 2, true, None, Some(rows))
        .expect("표");
    let made: serde_json::Value = serde_json::from_str(&made).expect("표 자리");
    let at = |key: &str| made[key].as_u64().expect("번호") as usize;
    let (para, control) = (at("paraIdx"), at("controlIdx"));
    if !inline {
        doc.set_table_properties_native(0, para, control, r#"{"treatAsChar":false}"#)
            .expect("띄운 표");
    }
    fill(&mut doc, para, control);
    let Control::Table(table) =
        &mut doc.document_mut().sections[0].paragraphs[para].controls[control]
    else {
        unreachable!();
    };
    table.common.height = stored;
    let bytes = doc.export_hwpx_native().expect("HWPX 저장");
    let doc = DocumentCore::from_bytes(&bytes).expect("열기");
    assert_eq!(table_at(&doc, para, control).common.height, stored);
    (doc, para, control)
}

fn table_at(doc: &DocumentCore, para: usize, control: usize) -> &Table {
    match &doc.document().sections[0].paragraphs[para].controls[control] {
        Control::Table(table) => table,
        _ => panic!("표가 아니다"),
    }
}

/// 표 높이와, 글자처럼 취급한 표면 그 줄 높이가 한컴 값이다. 저장해 다시 열어도 같고 칸 높이는 그대로다.
fn assert_height(doc: &DocumentCore, (para, control): (usize, usize), rows: &[u32], height: u32) {
    let hwp = DocumentCore::from_bytes(&doc.export_hwp_native().expect("HWP 저장")).expect("HWP");
    let hwpx =
        DocumentCore::from_bytes(&doc.export_hwpx_native().expect("HWPX 저장")).expect("HWPX");
    for (name, doc) in [("화면", doc), ("HWP", &hwp), ("HWPX", &hwpx)] {
        let table = table_at(doc, para, control);
        assert_eq!(table.common.height, height, "{name} 표 높이");
        for cell in &table.cells {
            assert_eq!(cell.height, rows[usize::from(cell.row)], "{name} 칸 높이");
        }
        if table.common.treat_as_char {
            let margins = i32::from(table.outer_margin_top) + i32::from(table.outer_margin_bottom);
            let host = &doc.document().sections[0].paragraphs[para];
            let line = host.line_segs.iter().map(|line| line.line_height).max();
            assert_eq!(line, Some(height as i32 + margins), "{name} 표가 놓인 줄");
        }
    }
}

#[test]
fn a_table_stored_taller_than_its_rows_takes_the_height_of_its_rows() {
    const ROWS: [u32; 4] = [3200, 1600, 1600, 1600];
    for inline in [true, false] {
        let (mut doc, para, control) = opened(&ROWS, 12000, inline, |_, _, _| {});
        let at = (para, control);
        assert_eq!(table_height(table_at(&doc, para, control)), 8000);
        let enter = |doc: &mut DocumentCore, cell| {
            doc.split_paragraph_in_cell_native(0, para, control, cell, 0, 0, None)
                .expect("Enter");
        };
        let backspace = |doc: &mut DocumentCore, cell| {
            doc.merge_paragraph_in_cell_native(0, para, control, cell, 1)
                .expect("Backspace");
        };
        // 첫 행(3200)에는 두 줄이 들어가고, 둘째 행(1600)은 두 줄이면 2882로 자란다.
        enter(&mut doc, 0);
        assert_height(&doc, at, &ROWS, 8000);
        enter(&mut doc, 2);
        assert_height(&doc, at, &ROWS, 9282);
        backspace(&mut doc, 2);
        assert_height(&doc, at, &ROWS, 8000);
        backspace(&mut doc, 0);
        assert_height(&doc, at, &ROWS, 8000);
    }
}

#[test]
fn a_table_stored_lower_than_its_pictures_takes_the_height_of_its_content() {
    const ROWS: [u32; 3] = [1600; 3];
    let picture = |doc: &mut DocumentCore, path: &[(usize, usize, usize)], para, height| {
        doc.insert_picture_in_cell_native(
            0, para, 0, path, &PNG, 3000, height, 1, 1, "png", "", None, None,
        )
        .expect("칸 안 그림");
        let (control, cell, at) = path[0];
        let path =
            format!(r#"[{{"controlIndex":{control},"cellIndex":{cell},"cellParaIndex":{at}}}]"#);
        doc.set_cell_picture_properties_by_path_native(
            0,
            para,
            &path,
            0,
            r#"{"treatAsChar":true}"#,
        )
        .expect("글자처럼 취급");
        path
    };
    let (mut doc, para, control) = opened(&ROWS, 3000, true, |doc, para, control| {
        picture(doc, &[(control, 2, 0)], para, 4000);
    });
    let at = (para, control);
    assert_eq!(table_height(table_at(&doc, para, control)), 7482);
    let path = picture(&mut doc, &[(control, 1, 0)], para, 5000);
    assert_height(&doc, at, &ROWS, 11164);
    doc.delete_cell_picture_control_by_path_native(0, para, &path, 0)
        .expect("그림 지우기");
    assert_height(&doc, at, &ROWS, 7482);
}
