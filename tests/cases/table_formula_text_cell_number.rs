//! 고정형. 글이 섞인 칸을 계산식이 읽으면 한컴처럼 그 글의 첫 숫자를 쓴다("약 30개" → 30).
//! 숫자 바로 앞 `-`는 부호, 숫자 사이 `,`는 자리 구분이며, 숫자가 없는 칸은 값이 없다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use serde_json::Value;

#[test]
fn text_cells_contribute_their_first_number() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    let created: Value =
        serde_json::from_str(&doc.create_table_native(0, 0, 0, 1, 6).unwrap()).unwrap();
    let parent = created["paraIdx"].as_u64().unwrap() as usize;
    let control = created["controlIdx"].as_u64().unwrap() as usize;
    for (cell, text) in [
        (0, "약 30개"),
        (1, "합계 -1,200.5원"),
        (2, "3박 4일"),
        (3, "없음"),
        (4, ".5kg"),
    ] {
        doc.insert_text_in_cell_native(0, parent, control, cell, 0, 0, text)
            .unwrap();
    }
    let value = |doc: &mut DocumentCore, formula: &str| {
        let result: Value = serde_json::from_str(
            &doc.evaluate_table_formula(0, parent, control, 0, 5, formula, false)
                .unwrap(),
        )
        .unwrap();
        result["result"].as_f64().unwrap()
    };
    assert_eq!(value(&mut doc, "=A1"), 30.0);
    assert_eq!(value(&mut doc, "=B1"), -1200.5);
    assert_eq!(value(&mut doc, "=C1"), 3.0);
    assert_eq!(value(&mut doc, "=E1"), 0.5);
    assert_eq!(value(&mut doc, "=SUM(A1:E1)"), 30.0 - 1200.5 + 3.0 + 0.5);
}
