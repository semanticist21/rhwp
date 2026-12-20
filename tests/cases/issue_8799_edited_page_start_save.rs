//! A moved page start must not be followed by its obsolete stored reset.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::wasm_api::HwpDocument;

#[test]
fn formatting_growth_keeps_current_page_membership_after_save() {
    let mut doc =
        HwpDocument::from_bytes(include_bytes!("../../samples/issue8799/f17.hwp")).unwrap();
    let font = doc.find_or_create_font_id("Noto Sans KR");
    let props = serde_json::json!({"fontId":font,"fontSize":1500,"bold":true,"italic":true,"underline":true});
    doc.apply_char_format(0, 2, 0, 56, &props.to_string())
        .unwrap();
    let count = doc.page_count();
    assert_eq!(count, 3);
    for hwpx in [false, true] {
        let mut output = if hwpx {
            doc.export_hwpx().unwrap()
        } else {
            doc.export_hwp().unwrap()
        };
        for _ in 0..2 {
            let reopened = HwpDocument::from_bytes(&output).unwrap();
            assert_eq!(reopened.page_count(), count, "hwpx={hwpx}");
            let layout = reopened.get_page_text_layout_native(1).unwrap();
            assert!(layout.contains("서울창업허브 창동 센터장 귀하"));
            assert!(layout.contains("제품 소개서"));
            output = if hwpx {
                reopened.export_hwpx().unwrap()
            } else {
                reopened.export_hwp().unwrap()
            };
        }
    }
}

// 제목이 두 줄이 되면 바로 아래 표의 문단 위 간격까지 포함해 다음 쪽으로 넘어간다.
#[test]
fn inline_table_keeps_its_page_after_title_split() {
    use rhwp::document_core::DocumentCore;
    for (height, pages) in [(60_600, 1), (62_000, 2)] {
        let mut seed = DocumentCore::new_empty();
        seed.create_blank_document_native().unwrap();
        seed.set_page_def_native(0, r#"{"width":59528,"height":84188,"marginTop":3600,"marginBottom":3600,"marginHeader":3600,"marginFooter":3600}"#).unwrap();
        seed.insert_text_native(0, 0, 0, "A").unwrap();
        seed.apply_char_format_native(0, 0, 0, 1, r#"{"fontSize":1800}"#)
            .unwrap();
        seed.split_paragraph_native(0, 0, 1, None).unwrap();
        seed.create_table_ex_native(0, 1, 0, 1, 1, true, Some(&[18_005]), Some(&[height]))
            .unwrap();
        seed.apply_para_format_native(0, 1, r#"{"spacingBefore":4000}"#)
            .unwrap();
        let original = seed.export_hwp_native().unwrap();
        let mut doc = DocumentCore::from_bytes(&original).unwrap();
        assert_eq!(doc.page_count(), 1);
        doc.split_paragraph_native(0, 0, 1, None).unwrap();
        doc.insert_text_native(0, 1, 0, "B").unwrap();
        let check = |doc: &DocumentCore| {
            assert_eq!(doc.page_count(), pages, "height={height}");
            let layout = doc.get_page_control_layout_native(pages - 1).unwrap();
            let layout: serde_json::Value = serde_json::from_str(&layout).unwrap();
            assert_eq!(layout["controls"][0]["type"], "table");
        };
        check(&doc);
        for saved in [
            doc.export_hwp_native().unwrap(),
            doc.export_hwpx_native().unwrap(),
        ] {
            check(&DocumentCore::from_bytes(&saved).unwrap());
        }
    }
}
