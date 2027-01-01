//! 관계형 — 글자처럼 둔 표와 한 문단에 있는 머리말·꼬리말 그림도 글자처럼 두면 그려진다.
//! 시각 측정: 해당 없음 — 그림이 쪽 개체 배치에 한 번 나오는지만 견준다.
//!
//! 표 전용 painter는 표와 글만 그려, 같은 문단에 넣은 글자처럼 둔 그림이 사라졌다. 앱은 그림을
//! 넣은 뒤 쪽 배치를 다시 읽어 그림이 없으면 넣기를 되돌렸다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use serde_json::Value;

fn drawn(doc: &DocumentCore, kind: &str, ty: &str) -> Vec<Value> {
    let page: Value =
        serde_json::from_str(&doc.get_page_control_layout_native(0).unwrap()).unwrap();
    page["controls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["type"] == ty && c["headerFooter"]["kind"] == kind)
        .cloned()
        .collect()
}

#[test]
fn inline_picture_beside_an_inline_header_table_is_drawn() {
    let png = include_bytes!("../fixtures/float_anchor_line/dot.png");
    for (header, kind) in [(true, "header"), (false, "footer")] {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().unwrap();
        let owner: Value =
            serde_json::from_str(&doc.create_header_footer_native(0, header, 0).unwrap()).unwrap();
        let host = owner["paraIndex"].as_u64().unwrap() as usize;
        let hf = owner["controlIndex"].as_u64().unwrap() as usize;
        let path = [(hf, 0, 0)];
        // 빈 머리말 문단에 만든 글자처럼 취급 표는 그 문단을 차지한다. 그림도 그 문단에 넣는다.
        doc.create_table_in_cell_by_path_native(0, host, &path, 0, 1, 1, Some(&[6000]), None, true)
            .unwrap();
        doc.insert_picture_in_cell_native(
            0, host, 0, &path, png, 2400, 2400, 1, 1, "png", "", None, None,
        )
        .unwrap();
        let paragraph = match &doc.document().sections[0].paragraphs[host].controls[hf] {
            Control::Header(h) => h.paragraphs[0].clone(),
            Control::Footer(f) => f.paragraphs[0].clone(),
            _ => unreachable!(),
        };
        let picture = paragraph
            .controls
            .iter()
            .position(|c| matches!(c, Control::Picture(p) if p.common.treat_as_char))
            .expect("글자처럼 둔 그림");
        assert!(paragraph
            .controls
            .iter()
            .any(|c| matches!(c, Control::Table(t) if t.common.treat_as_char)));

        let check = |doc: &DocumentCore| {
            let images = drawn(doc, kind, "image");
            assert_eq!(images.len(), 1, "{kind}: 그림이 한 번 그려진다: {images:?}");
            assert_eq!(images[0]["headerFooter"]["outerParaIdx"], host);
            assert_eq!(images[0]["headerFooter"]["outerControlIdx"], hf);
            assert_eq!(images[0]["paraIdx"], 0);
            assert_eq!(images[0]["controlIdx"], picture);
            assert_eq!(drawn(doc, kind, "table").len(), 1, "{kind}: 표도 그려진다");
        };
        check(&doc);
        // 저장 줄을 지닌 다시 연 문서도 같은 그림을 그린다.
        for bytes in [
            doc.export_hwp_native().unwrap(),
            doc.export_hwpx_native().unwrap(),
        ] {
            check(&DocumentCore::from_bytes(&bytes).unwrap());
        }
    }
}

/// 떠 있는 그림은 글줄이나 표에 끼지 않으므로 표가 없는 문단에서와 같은 자리에 그린다.
#[test]
fn floating_picture_beside_a_header_table_is_drawn_where_it_would_be_without_the_table() {
    let png = include_bytes!("../fixtures/float_anchor_line/dot.png");
    for (header, kind) in [(true, "header"), (false, "footer")] {
        // 표 없음, 글자처럼 둔 표, 떠 있는 표.
        let places = [None, Some(true), Some(false)].map(|table| {
            let mut doc = DocumentCore::new_empty();
            doc.create_blank_document_native().unwrap();
            let owner: Value =
                serde_json::from_str(&doc.create_header_footer_native(0, header, 0).unwrap())
                    .unwrap();
            let host = owner["paraIndex"].as_u64().unwrap() as usize;
            let hf = owner["controlIndex"].as_u64().unwrap() as usize;
            let path = [(hf, 0, 0)];
            if let Some(inline) = table {
                doc.create_table_in_cell_by_path_native(
                    0,
                    host,
                    &path,
                    0,
                    1,
                    1,
                    Some(&[6000]),
                    None,
                    true,
                )
                .unwrap();
                if !inline {
                    doc.set_table_properties_by_path_native(
                        0,
                        host,
                        &[(hf, 0, 0), (0, 0, 0)],
                        r#"{"treatAsChar":false,"textWrap":"InFrontOfText"}"#,
                    )
                    .unwrap();
                }
            }
            doc.insert_picture_in_cell_native(
                0, host, 0, &path, png, 2400, 2400, 1, 1, "png", "", None, None,
            )
            .unwrap();
            let paragraph = match &doc.document().sections[0].paragraphs[host].controls[hf] {
                Control::Header(h) => &h.paragraphs[0],
                Control::Footer(f) => &f.paragraphs[0],
                _ => unreachable!(),
            };
            let picture = (paragraph.controls.iter())
                .position(|c| matches!(c, Control::Picture(_)))
                .unwrap();
            assert_eq!(
                (paragraph.controls.iter())
                    .filter_map(|c| match c {
                        Control::Table(t) => Some(t.common.treat_as_char),
                        _ => None,
                    })
                    .next(),
                table,
                "{kind}: 시험 전제"
            );
            doc.set_header_footer_picture_properties_native(
                0,
                host,
                hf,
                0,
                picture,
                r#"{"treatAsChar":false,"textWrap":"BehindText","vertRelTo":"Para","horzRelTo":"Para","vertOffset":700,"horzOffset":9000}"#,
            )
            .unwrap();
            let find = |doc: &DocumentCore| {
                let images = drawn(doc, kind, "image");
                assert_eq!(images.len(), 1, "{kind} {table:?}: {images:?}");
                assert_eq!(images[0]["controlIdx"], picture);
                (
                    images[0]["x"].as_f64().unwrap(),
                    images[0]["y"].as_f64().unwrap(),
                )
            };
            let place = find(&doc);
            for bytes in [
                doc.export_hwp_native().unwrap(),
                doc.export_hwpx_native().unwrap(),
            ] {
                assert_eq!(find(&DocumentCore::from_bytes(&bytes).unwrap()), place);
            }
            place
        });
        assert_eq!(places[1], places[0], "{kind}: 글자처럼 둔 표");
        assert_eq!(places[2], places[0], "{kind}: 떠 있는 표");
    }
}
