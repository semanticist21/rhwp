//! 머리말·꼬리말 한 문단의 그림·도형·수식이 배치를 바꿔도 같은 편집 주소로 한 번씩 그려진다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use serde_json::{json, Value};

#[test]
fn header_footer_picture_and_shape_keep_their_addresses_across_inline_changes() {
    let png = include_bytes!("../fixtures/float_anchor_line/dot.png");
    for (header, kind) in [(true, "header"), (false, "footer")] {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().unwrap();
        let owner: Value =
            serde_json::from_str(&doc.create_header_footer_native(0, header, 0).unwrap()).unwrap();
        let host = owner["paraIndex"].as_u64().unwrap() as usize;
        let hf = owner["controlIndex"].as_u64().unwrap() as usize;
        let path = [(hf, 0, 0)];
        let addr = json!([{"controlIndex":hf, "cellIndex":0, "cellParaIndex":0}]).to_string();
        doc.insert_text_in_header_footer_native(0, header, 0, 0, 0, "가나다라")
            .unwrap();
        doc.create_shape_control_by_path_native(
            0,
            host,
            &path,
            1,
            (3000, 2000),
            (10000, 0),
            false,
            "InFrontOfText",
            "rectangle",
            (false, false),
            &[],
            None,
        )
        .unwrap();
        doc.insert_picture_in_cell_native(
            0, host, 2, &path, png, 2400, 2400, 1, 1, "png", "", None, None,
        )
        .unwrap();
        doc.insert_equation_by_path_native(0, host, &path, 3, "x=1", 1000, 0)
            .unwrap();

        let check = |doc: &DocumentCore| {
            let page: Value =
                serde_json::from_str(&doc.get_page_control_layout_native(0).unwrap()).unwrap();
            let controls = page["controls"].as_array().unwrap();
            let mut xs = [0.0; 3];
            for (i, ty) in ["shape", "image", "equation"].into_iter().enumerate() {
                let mut found = controls
                    .iter()
                    .filter(|c| c["type"] == ty && c["headerFooter"]["kind"] == kind);
                let c = found
                    .next()
                    .unwrap_or_else(|| panic!("{kind} {ty} 누락: {controls:?}"));
                assert!(found.next().is_none(), "{kind} {ty} 중복");
                assert_eq!(c["secIdx"], 0);
                assert_eq!(c["headerFooter"]["outerParaIdx"], host);
                assert_eq!(c["headerFooter"]["outerControlIdx"], hf);
                assert_eq!(c["paraIdx"], 0);
                assert_eq!(c["controlIdx"], i);
                xs[i] = c["x"].as_f64().unwrap();
            }
            xs
        };
        let original = check(&doc);
        // 인라인 수식이 남아 있어도 글 뒤로 보낸 그림은 따로 그린다.
        doc.set_header_footer_picture_properties_native(
            0,
            host,
            hf,
            0,
            1,
            r#"{"treatAsChar":false,"textWrap":"BehindText"}"#,
        )
        .unwrap();
        let floating = check(&doc);
        assert!(
            floating[2] < original[2],
            "수식이 그림 자리만큼 왼쪽으로 이동한다"
        );
        doc.set_header_footer_picture_properties_native(
            0,
            host,
            hf,
            0,
            1,
            r#"{"treatAsChar":true,"textWrap":"TopAndBottom"}"#,
        )
        .unwrap();
        // 도형은 이전 부동 위치 대신 그림 앞 글줄의 자리에 놓인다.
        doc.set_cell_shape_properties_by_path_native(
            0,
            host,
            &addr,
            0,
            r#"{"treatAsChar":true,"textWrap":"TopAndBottom"}"#,
        )
        .unwrap();
        let [shape, image, equation] = check(&doc);
        assert!(shape < image && image < equation);
    }
}

#[test]
fn header_and_footer_caption_pictures_at_the_same_path_are_independent() {
    let png = include_bytes!("../fixtures/float_anchor_line/dot.png");
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "가").unwrap();
    let check = |doc: &DocumentCore| {
        let page: Value =
            serde_json::from_str(&doc.get_page_control_layout_native(0).unwrap()).unwrap();
        for kind in ["header", "footer"] {
            let count = page["controls"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|c| {
                    c["type"] == "image"
                        && c["headerFooter"]["kind"] == kind
                        && c["cellPath"].is_array()
                        && c["controlIdx"] == 0
                })
                .count();
            assert_eq!(count, 1, "{kind}: {page}");
        }
    };
    for header in [true, false] {
        let owner: Value =
            serde_json::from_str(&doc.create_header_footer_native(0, header, 0).unwrap()).unwrap();
        let host = owner["paraIndex"].as_u64().unwrap() as usize;
        let hf = owner["controlIndex"].as_u64().unwrap() as usize;
        doc.insert_picture_in_cell_native(
            0,
            host,
            0,
            &[(hf, 0, 0)],
            png,
            3000,
            1800,
            32,
            32,
            "png",
            "",
            None,
            None,
        )
        .unwrap();
        doc.set_header_footer_picture_properties_native(
            0,
            host,
            hf,
            0,
            0,
            r#"{"hasCaption":true,"captionDirection":"Bottom"}"#,
        )
        .unwrap();
        // '그림 '과 자동 번호를 지워 그림만 든 글줄을 만든다.
        let caption = [(hf, 0, 0), (0, 0, 0)];
        doc.delete_range_in_cell_by_path(0, host, &caption, 0, 0, 0, 4)
            .unwrap();
        doc.insert_picture_in_cell_native(
            0, host, 0, &caption, png, 1200, 1200, 32, 32, "png", "", None, None,
        )
        .unwrap();
        if !header {
            check(&doc);
            let path = json!([
                {"controlIndex":hf,"cellIndex":0,"cellParaIndex":0},
                {"controlIndex":0,"cellIndex":0,"cellParaIndex":0}
            ]);
            doc.set_cell_picture_properties_by_path_native(
                0,
                host,
                &path.to_string(),
                0,
                r#"{"treatAsChar":false,"textWrap":"Square"}"#,
            )
            .unwrap();
        }
    }
    check(&doc);
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        check(&DocumentCore::from_bytes(&bytes).unwrap());
    }
}
