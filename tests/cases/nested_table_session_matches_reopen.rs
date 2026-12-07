//! 관계형 회귀: 칸 글이 표 높이를 넘긴 뒤 칸 안에 표를 넣으면, 세션 쪽 나눔이 저장해 다시 연 문서와 같다.
//! 바깥 표 높이(sz)가 만든 값(1282)에 머물러 세션은 칸 안 표를 두 쪽에 나눴고, 저장한 문서(65282)는 다음
//! 쪽에 통째로 두었다. 그래서 Windows에서 두 번째 쪽을 지우면 다른 쪽이 지워졌다.
//! 주석 갱신: 2026-12-07 KST(+09:00).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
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

fn outer_height(doc: &DocumentCore, para: usize, control: usize) -> u32 {
    match &doc.document().sections[0].paragraphs[para].controls[control] {
        Control::Table(table) => table.common.height,
        _ => panic!("표"),
    }
}

#[test]
fn a_table_put_in_a_cell_grown_past_the_table_height_paginates_as_after_reopening() {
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
    assert_eq!(
        outer_height(&doc, para, control),
        outer_height(&reopened, para, control),
        "바깥 표 높이"
    );
    assert_eq!(tables(&doc), tables(&reopened));
}
