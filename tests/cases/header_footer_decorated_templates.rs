//! 한글 12.30의 마당은 문단 띠를 위·아래에 따로 놓고, 회색 바탕은 문단 자체에 칠한다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::{model::control::Control, DocumentCore};

#[test]
fn decorated_header_footer_templates_survive_both_formats() {
    for header in [true, false] {
        for template in [11, 16, 21] {
            let mut doc = DocumentCore::new_empty();
            doc.create_blank_document_native().unwrap();
            doc.apply_hf_template_native(0, header, 0, template)
                .unwrap();
            for bytes in [
                doc.export_hwp_native().unwrap(),
                doc.export_hwpx_native().unwrap(),
            ] {
                let reopened = DocumentCore::from_bytes(&bytes).unwrap();
                let document = reopened.document();
                let paragraphs = document.sections[0]
                    .paragraphs
                    .iter()
                    .flat_map(|p| p.controls.iter())
                    .find_map(|ctrl| match ctrl {
                        Control::Header(h) if header => Some(&h.paragraphs),
                        Control::Footer(f) if !header => Some(&f.paragraphs),
                        _ => None,
                    })
                    .unwrap();
                assert!(paragraphs[0]
                    .controls
                    .iter()
                    .any(|c| matches!(c, Control::AutoNumber(_))));
                if template == 21 {
                    let style =
                        &document.doc_info.para_shapes[paragraphs[0].para_shape_id as usize];
                    let fill =
                        &document.doc_info.border_fills[style.border_fill_id as usize - 1].fill;
                    assert_eq!(fill.solid.as_ref().unwrap().background_color, 0xc0c0c0);
                    assert_eq!(style.border_spacing, [283; 4]);
                    continue;
                }
                let band = usize::from(template == 11);
                assert_eq!(paragraphs.len(), band + 1);
                let shape = paragraphs[band]
                    .controls
                    .iter()
                    .find_map(|ctrl| match ctrl {
                        Control::Shape(shape) => Some(shape.common()),
                        _ => None,
                    })
                    .unwrap();
                assert_eq!((shape.width, shape.height), (10_000, 300));
                assert!(!shape.treat_as_char);
                assert!(shape.flow_with_text);
            }
        }
    }
}
