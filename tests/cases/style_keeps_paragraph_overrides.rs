//! 스타일을 바꾸면 문단이 이전 스타일과 다르게 준 값만 남고 나머지는 새 스타일을 따른다.
//! 기대 값은 한/글 12.30 Mac에서 같은 문단에 "개요 2"를 적용해 저장한 문단 모양이다.

use rhwp::wasm_api::HwpDocument;

/// (정렬, 문단 머리, 수준, 들여쓰기, 왼쪽 여백, 위 간격, 줄 간격) — 길이는 HWPX에 적히는 HWPUNIT이다.
fn shape(doc: &HwpDocument, para: usize) -> (String, String, u8, i32, i32, i32, i32) {
    let document = doc.document();
    let id = document.sections[0].paragraphs[para].para_shape_id;
    let shape = &document.doc_info.para_shapes[id as usize];
    (
        format!("{:?}", shape.alignment),
        format!("{:?}", shape.head_type),
        shape.para_level,
        shape.indent / 2,
        shape.margin_left / 2,
        shape.spacing_before / 2,
        shape.line_spacing,
    )
}

#[test]
fn only_directly_set_paragraph_values_survive_a_style_change() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    for para in 0..3 {
        doc.insert_text_native(0, para, 0, "문단").unwrap();
        doc.split_paragraph_native(0, para, 2, None).unwrap();
    }
    doc.insert_text_native(0, 3, 0, "문단").unwrap();
    for para in [2, 3] {
        doc.apply_style_native(0, para, 2).unwrap();
    }
    doc.apply_para_format_native(0, 0, r#"{"alignment":"center"}"#)
        .unwrap();
    doc.apply_para_format_native(0, 1, r#"{"indent":2000,"spacingBefore":1000}"#)
        .unwrap();
    doc.apply_para_format_native(0, 3, r#"{"alignment":"center","lineSpacing":200}"#)
        .unwrap();

    // 저장했다 다시 열면 스타일과 문단의 모양 번호가 갈라져도 값은 같다.
    let mut reopened = HwpDocument::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
    for (how, doc) in [("편집 중", &mut doc), ("HWPX 재열기", &mut reopened)] {
        for para in 0..4 {
            doc.apply_style_native(0, para, 3).unwrap();
        }
        let outline = |align: &str, indent, before, spacing| {
            (
                align.to_string(),
                "Outline".to_string(),
                1,
                indent,
                2000,
                before,
                spacing,
            )
        };
        assert_eq!(shape(doc, 0), outline("Center", 0, 0, 160), "{how}: 가운데");
        assert_eq!(
            shape(doc, 1),
            outline("Justify", 1000, 500, 160),
            "{how}: 들여쓰기와 위 간격"
        );
        assert_eq!(
            shape(doc, 2),
            outline("Justify", 0, 0, 160),
            "{how}: 개요 1"
        );
        assert_eq!(
            shape(doc, 3),
            outline("Center", 0, 0, 200),
            "{how}: 직접 서식이 있는 개요 1"
        );
    }
}
