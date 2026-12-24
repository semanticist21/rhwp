//! 캡션 글에 교정 부호나 블록 책갈피를 넣어도 캡션의 줄 나눔이 남는다. 다시 연 문서도 같은 줄 수다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::queries::BookmarkPlace;
use rhwp::model::control::Control;
use rhwp::model::shape::ShapeObject;
use rhwp::wasm_api::HwpDocument;
use serde_json::{json, Value};

const CAPTION: usize = 65534;

/// 너비 9000의 사각형과 세 줄로 나뉘는 아래 캡션. 사각형의 컨트롤 번호를 준다.
fn document() -> (HwpDocument, usize) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "본문").unwrap();
    let made: Value = serde_json::from_str(
        &doc.create_shape_control(
            &json!({"sectionIdx":0,"paraIdx":0,"charOffset":0,"shapeType":"rectangle",
                "width":9000,"height":3000,"horzOffset":30000,"vertOffset":30000})
            .to_string(),
        )
        .unwrap(),
    )
    .unwrap();
    let control = made["controlIdx"].as_u64().unwrap() as usize;
    doc.set_shape_properties_native(
        0,
        0,
        control,
        r#"{"hasCaption":true,"captionDirection":"Bottom","captionSpacing":850}"#,
    )
    .unwrap();
    let end = lines(&doc, control).1;
    doc.insert_text_in_cell_native(
        0,
        0,
        control,
        CAPTION,
        0,
        end,
        "가나다라마바사아자차카타파하가나다라마바사",
    )
    .unwrap();
    (doc, control)
}

/// 캡션 첫 문단의 (줄 수, 글자 수, 줄마다 시작하는 글자 자리)
fn lines(doc: &HwpDocument, control: usize) -> (usize, usize, Vec<u32>) {
    let Control::Shape(shape) = &doc.document().sections[0].paragraphs[0].controls[control] else {
        panic!("도형이 아니다");
    };
    let ShapeObject::Rectangle(rectangle) = shape.as_ref() else {
        panic!("사각형이 아니다");
    };
    let paragraph = &rectangle.drawing.caption.as_ref().expect("캡션").paragraphs[0];
    (
        paragraph.line_segs.len(),
        paragraph.text.chars().count(),
        paragraph
            .line_segs
            .iter()
            .map(|line| line.text_start)
            .collect(),
    )
}

#[test]
fn a_field_in_a_caption_keeps_its_line_breaks() {
    for kind in ["proof", "bookmark"] {
        let (mut doc, control) = document();
        let before = lines(&doc, control);
        assert_eq!(before.0, 3, "{kind}: 캡션은 세 줄이다 {before:?}");
        let place = BookmarkPlace {
            section: 0,
            para: 0,
            cell_path: vec![(control, CAPTION, 0)],
            header_footer: None,
        };
        let start = before.1 - 20;
        if kind == "proof" {
            doc.insert_proof_mark_native(
                &place,
                start,
                0,
                start + 2,
                "LINELINK",
                "$RevisionLineLink;",
            )
            .unwrap()
            .expect("부호를 넣는다");
        } else {
            doc.add_block_bookmark_native(&place, start, 0, start + 2, "자리")
                .unwrap();
        }
        let after = lines(&doc, control);
        assert_eq!(after.0, 3, "{kind}: 넣은 뒤에도 세 줄이다 {after:?}");
        for format in ["hwp", "hwpx"] {
            let bytes = if format == "hwp" {
                doc.export_hwp_native().unwrap()
            } else {
                doc.export_hwpx_native().unwrap()
            };
            let reopened = HwpDocument::from_bytes(&bytes).unwrap();
            let again = lines(&reopened, control);
            assert_eq!(
                again.0, 3,
                "{kind} {format}: 다시 열어도 세 줄이다 {again:?}"
            );
            assert_eq!(again.1, after.1, "{kind} {format}: 글자 수");
        }
    }
}
