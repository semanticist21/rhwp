//! 관계형 — 글자처럼 취급한 개체 뒤 캐럿에 친 글은 개체 뒤에 남는다.
//! 시각 측정: 해당 없음 — 같은 엔진의 글자 자리와 누름틀 범위만 견준다.
//!
//! 한 글자 자리에 `[시작 누름틀(빈)] [사각형] [끝 누름틀(빈)]` 이 맞붙은 문단에서 논리 자리 1(사각형
//! 뒤)에 글을 치면, 예전에는 앞쪽 빈 누름틀이 글을 품어 글이 사각형 앞·시작 누름틀 안에 들어갔다
//! (앱 click-here "본문 경계 개체 교체의 보호 범위(collision, selected-end)"). 이제 글은 사각형
//! 뒤에 들고 그 자리의 빈 끝 누름틀이 품는다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::model::control::Control;
use rhwp::wasm_api::HwpDocument;

fn rectangle_position(doc: &HwpDocument) -> usize {
    let para = &doc.document().sections[0].paragraphs[0];
    let positions: Vec<usize> =
        serde_json::from_str(&doc.get_control_text_positions(0, 0)).unwrap();
    para.controls
        .iter()
        .zip(positions)
        .find(|(ctrl, _)| matches!(ctrl, Control::Shape(_)))
        .map(|(_, pos)| pos)
        .expect("사각형")
}

/// (누름틀 이름, 시작, 끝) 글자 범위.
fn field_ranges(doc: &HwpDocument) -> Vec<(String, usize, usize)> {
    let para = &doc.document().sections[0].paragraphs[0];
    para.field_ranges
        .iter()
        .filter_map(|range| match &para.controls[range.control_idx] {
            Control::Field(field) => Some((
                field.field_name().unwrap_or_default().to_string(),
                range.start_char_idx,
                range.end_char_idx,
            )),
            _ => None,
        })
        .collect()
}

#[test]
fn typing_after_an_inline_object_between_empty_fields_stays_after_it() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "AB tail").unwrap();
    doc.insert_click_here_field_at(0, 0, 2, "끝 안내", "끝 메모", "끝", true)
        .unwrap();
    doc.insert_click_here_field_at(0, 0, 0, "시작 안내", "시작 메모", "시작", true)
        .unwrap();
    doc.create_shape_control_native(
        0,
        0,
        0,
        6000,
        3000,
        0,
        0,
        true,
        "InFrontOfText",
        "rectangle",
        false,
        false,
        &[],
    )
    .unwrap();
    doc.delete_text_native(0, 0, 0, 2).unwrap();
    assert_eq!(doc.document().sections[0].paragraphs[0].text, " tail");
    assert_eq!(rectangle_position(&doc), 0);
    let mut before = field_ranges(&doc);
    before.sort();
    assert_eq!(
        before,
        vec![("끝".to_string(), 0, 0), ("시작".to_string(), 0, 0)]
    );

    // 논리 자리: [사각형](0) | 1 = 사각형 뒤.
    doc.insert_text_logical(0, 0, 1, "전🦦").unwrap();
    assert_eq!(doc.document().sections[0].paragraphs[0].text, "전🦦 tail");
    assert_eq!(rectangle_position(&doc), 0, "사각형은 새 글 앞에 남는다");
    let mut after = field_ranges(&doc);
    after.sort();
    assert_eq!(
        after,
        vec![("끝".to_string(), 0, 2), ("시작".to_string(), 0, 0)],
        "사각형 뒤의 빈 끝 누름틀이 새 글을 품는다"
    );
}
