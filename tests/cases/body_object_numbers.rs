//! 관계형. 한컴 차례 만들기가 캡션 없는 개체에 쓰는 틀 번호(`body_object_numbers`).
//! 한컴 도움말(차례 만들기 참고): 캡션을 만들지 않은 그림·표·수식은 그 개체의 틀 번호를 차례 내용으로 쓴다.
//! 번호는 캡션 자동 번호와 같은 카운터로 매긴다. 한컴 12.30은 칸·글상자 안 개체도 차례에 넣는다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::model::control::Control;
use rhwp::wasm_api::HwpDocument;

/// 한컴 12.30은 머리말의 표를 본문의 첫 표보다 앞에 적고 그 표의 틀 번호에 연결한다.
#[test]
fn header_and_footer_objects_keep_their_original_counter_order() {
    for header in [true, false] {
        let mut doc = HwpDocument::create_empty();
        doc.create_blank_document_native().unwrap();
        doc.create_header_footer_native(0, header, 0).unwrap();
        let control = doc.document().sections[0].paragraphs[0]
            .controls
            .iter()
            .position(|c| matches!(c, Control::Header(_) | Control::Footer(_)))
            .unwrap();
        doc.create_table_in_cell_by_path_native(
            0,
            0,
            &[(control, 0, 0)],
            0,
            1,
            1,
            None,
            None,
            true,
        )
        .unwrap();
        doc.insert_text_native(0, 0, 0, "가").unwrap();
        doc.create_table_native(0, 0, 1, 1, 1).unwrap();
        let objects = doc.table_of_contents_objects_native();
        assert_eq!(objects[0]["path"], serde_json::json!([[control, 0, 0]]));
        assert_eq!(objects[0]["number"], 1);
        assert_eq!(objects[1]["path"], serde_json::json!([]));
        assert_eq!(objects[1]["number"], 2);
    }
}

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

    // 첫 표 셀 안에 표를 넣으면 그 표가 둘째 번호를 차지해 본문 둘째 표는 3이 되고, 셀 안 표도 모은다.
    let (para, control) = tables(&doc)[0];
    doc.create_table_in_cell_by_path_native(0, para, &[(control, 0, 0)], 0, 1, 1, None, None, true)
        .unwrap();
    let found = rhwp::parser::body_object_numbers(doc.document_mut());
    assert_eq!(
        found.iter().map(|o| (o.kind, o.number)).collect::<Vec<_>>(),
        [("table", 1), ("table", 2), ("equation", 1), ("table", 3)]
    );
    assert_eq!(
        (found[1].para, &found[1].path[..], found[1].control),
        (para, &[(control, 0, 0)][..], 0)
    );
    let body = tables(&doc);
    assert_eq!(
        [
            found[0].para,
            found[0].control,
            found[3].para,
            found[3].control
        ],
        [body[0].0, body[0].1, body[1].0, body[1].1]
    );
}

/// 한컴 12.30 차례 만들기는 칸·글상자 안 표·그림·수식도 모으고 캡션 글을 번호와 함께 적는다.
#[test]
fn objects_in_cells_come_with_their_caption_text() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.create_table_native(0, 0, 0, 1, 1).unwrap();
    let (para, control) = tables(&doc)[0];
    doc.create_table_in_cell_by_path_native(0, para, &[(control, 0, 0)], 0, 1, 1, None, None, true)
        .unwrap();
    doc.insert_equation_by_path_native(0, para, &[(control, 0, 0)], 1, "a+b", 1000, 0)
        .unwrap();
    doc.set_table_properties_native(
        0,
        para,
        control,
        r#"{"hasCaption":true,"captionDirection":"Bottom"}"#,
    )
    .unwrap();
    let found = doc.table_of_contents_objects_native();
    assert_eq!(found[0]["captionTexts"][0].as_str().unwrap().trim(), "표 1");
    let found: Vec<_> = found
        .as_array()
        .unwrap()
        .iter()
        .map(|object| {
            (
                object["kind"].as_str().unwrap(),
                object["number"].as_u64().unwrap(),
                object["path"].as_array().unwrap().len(),
                object["caption"].as_str().map(str::trim),
            )
        })
        .collect();
    assert_eq!(
        found,
        [
            ("table", 1, 0, Some("표 1")),
            ("table", 2, 1, None),
            ("equation", 1, 1, None)
        ]
    );
}

/// 한컴 2024 그림 차례는 그림 번호를 쓰는 글상자를 "그림 1"로 적고, 번호 종류가 없는 글상자는 적지 않는다.
#[test]
fn text_boxes_that_take_a_picture_number_are_marked() {
    use rhwp::model::shape::ObjectNumberingType;
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    for shape in ["textbox", "rectangle"] {
        let out = doc.create_shape_control_native(
            0,
            0,
            0,
            8000,
            8000,
            0,
            0,
            false,
            "Square",
            shape,
            false,
            false,
            &[],
        );
        out.unwrap();
    }
    // 글상자 하나만 표시한다. 글이 없는 사각형은 한컴에서 재지 않았다.
    let found = doc.table_of_contents_objects_native();
    let marks: Vec<_> = found
        .as_array()
        .unwrap()
        .iter()
        .map(|object| object["numberedBox"] == true)
        .collect();
    assert_eq!(marks.len(), 2);
    assert_ne!(marks[0], marks[1]);
    for control in &mut doc.document_mut().sections[0].paragraphs[0].controls {
        if let Control::Shape(shape) = control {
            shape.common_mut().numbering_type = ObjectNumberingType::None;
        }
    }
    assert_eq!(
        doc.table_of_contents_objects_native(),
        serde_json::json!([])
    );
}
