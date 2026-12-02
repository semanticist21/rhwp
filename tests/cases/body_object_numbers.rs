//! 관계형. 한컴 차례 만들기가 캡션 없는 개체에 쓰는 틀 번호(`body_object_numbers`).
//! 한컴 도움말(차례 만들기 참고): 캡션을 만들지 않은 그림·표·수식은 그 개체의 틀 번호를 차례 내용으로 쓴다.
//! 번호는 캡션 자동 번호와 같은 카운터로 매기고, 셀 안 개체도 번호를 차지하지만 본문 개체만 돌려준다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::model::control::Control;
use rhwp::wasm_api::HwpDocument;

/// 본문 표의 (문단, 컨트롤) 자리들.
fn tables(doc: &HwpDocument) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    for (p, para) in doc.document().sections[0].paragraphs.iter().enumerate() {
        for (c, control) in para.controls.iter().enumerate() {
            if matches!(control, Control::Table(_)) {
                found.push((p, c));
            }
        }
    }
    found
}

#[test]
fn caption_less_body_objects_keep_their_frame_numbers() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "가").unwrap();
    doc.create_table_native(0, 0, 1, 1, 1).unwrap();
    let last = doc.document().sections[0].paragraphs.len() - 1;
    doc.insert_text_native(0, last, 0, "나").unwrap();
    doc.insert_equation_native(0, last, 1, "1 over 2", 1000, 0)
        .unwrap();
    let last = doc.document().sections[0].paragraphs.len() - 1;
    doc.create_table_native(0, last, 0, 1, 1).unwrap();
    let numbers = |doc: &mut HwpDocument| {
        rhwp::parser::body_object_numbers(doc.document_mut())
            .into_iter()
            .map(|o| (o.kind, o.number))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        numbers(&mut doc),
        [("table", 1), ("equation", 1), ("table", 2)]
    );

    // 첫 표 셀 안에 표를 넣으면 그 표가 둘째 번호를 차지해 본문 둘째 표는 3이 된다.
    let (para, control) = tables(&doc)[0];
    doc.create_table_in_cell_by_path_native(0, para, &[(control, 0, 0)], 0, 1, 1, None, None, true)
        .unwrap();
    let found = rhwp::parser::body_object_numbers(doc.document_mut());
    assert_eq!(
        found.iter().map(|o| (o.kind, o.number)).collect::<Vec<_>>(),
        [("table", 1), ("equation", 1), ("table", 3)]
    );
    let body = tables(&doc);
    assert_eq!(
        [
            found[0].para,
            found[0].control,
            found[2].para,
            found[2].control
        ],
        [body[0].0, body[0].1, body[1].0, body[1].1]
    );
}
