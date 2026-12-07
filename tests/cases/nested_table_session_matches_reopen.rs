//! 관계형 회귀: 칸 안에 만든 자리 차지 표는 저장해 다시 열어도 세션과 같이 쪽에 나뉜다.
//! 한컴 12.30은 이 문서의 칸 안 표(20줄)를 첫 쪽에 12줄, 다음 쪽에 8줄 둔다. 새 표 문단 줄을 사다리보다
//! 먼저 저장 줄로 바꾸면 세로 자리 0이 저장 쪽 되감김으로 읽혀 그 자리에 남고, 다시 연 문서는 그 문단에서
//! 칸을 다음 쪽으로 넘겨 표를 통째로 옮겼다.
//! 주석 갱신: 2026-12-07 KST(+09:00).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use serde_json::Value;

/// 쪽마다 표 조각 (쪽, 위끝, 높이, 칸 안 표인가). 소수점 아래는 버린다.
fn tables(doc: &DocumentCore) -> Vec<(u32, i64, i64, bool)> {
    let mut out = Vec::new();
    for page in 0..doc.page_count() {
        let layout: Value =
            serde_json::from_str(&doc.get_page_control_layout_native(page).expect("배치"))
                .expect("JSON");
        for control in layout["controls"].as_array().expect("개체") {
            if control["type"] == "table" {
                let px = |key: &str| control[key].as_f64().expect("자리").round() as i64;
                out.push((page, px("y"), px("h"), control.get("cellPath").is_some()));
            }
        }
    }
    out
}

#[test]
fn a_table_made_in_a_long_cell_splits_across_pages_after_reopening() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().expect("새 문서");
    let made: Value =
        serde_json::from_str(&doc.create_table_native(0, 0, 0, 1, 1).expect("표")).expect("JSON");
    let para = made["paraIdx"].as_u64().expect("문단") as usize;
    let control = made["controlIdx"].as_u64().expect("컨트롤") as usize;
    for line in 0..40 {
        if line > 0 {
            doc.split_paragraph_in_cell_native(
                0,
                para,
                control,
                0,
                line - 1,
                format!("바깥 칸 줄 {line}").chars().count(),
                None,
            )
            .expect("Enter");
        }
        doc.insert_text_in_cell_native(
            0,
            para,
            control,
            0,
            line,
            0,
            &format!("바깥 칸 줄 {}", line + 1),
        )
        .expect("글");
    }
    doc.create_table_in_cell_by_path_native(
        0,
        para,
        &[(control, 0, 30)],
        0,
        20,
        1,
        None,
        None,
        false,
    )
    .expect("칸 안 표");

    let reopened =
        DocumentCore::from_bytes(&doc.export_hwp_native().expect("저장")).expect("다시 열기");
    let session = tables(&doc);
    // 한컴처럼 칸 안 표가 두 쪽에 걸친다.
    assert_eq!(
        session
            .iter()
            .filter(|(_, _, _, nested)| *nested)
            .map(|(page, ..)| *page)
            .collect::<Vec<_>>(),
        vec![0, 1],
        "{session:?}"
    );
    // 반올림한 px라 1px 차이는 같은 자리다.
    let reopened = tables(&reopened);
    assert!(
        session.len() == reopened.len()
            && session.iter().zip(&reopened).all(|(a, b)| a.0 == b.0
                && a.3 == b.3
                && (a.1 - b.1).abs() <= 1
                && (a.2 - b.2).abs() <= 1),
        "{session:?} != {reopened:?}"
    );
}
