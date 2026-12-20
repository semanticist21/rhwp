//! 그림과 그리기 개체의 하이퍼링크는 글자를 넣거나 개체를 바꾸지 않고 두 저장 형식을 오간다.
use rhwp::document_core::hyperlink::{HyperlinkDestination, HyperlinkTarget};
use rhwp::document_core::DocumentCore;
use rhwp::model::hyperlink::HwpLink;
const PNG: &[u8] = &[
    137, 80, 78, 71, 13, 10, 26, 10, 0, 0, 0, 13, 73, 72, 68, 82, 0, 0, 0, 1, 0, 0, 0, 1, 8, 4, 0,
    0, 0, 181, 28, 12, 2, 0, 0, 0, 11, 73, 68, 65, 84, 120, 218, 99, 252, 255, 31, 0, 3, 3, 2, 0,
    239, 191, 151, 217, 0, 0, 0, 0, 73, 69, 78, 68, 174, 66, 96, 130,
];

fn reopen(doc: &DocumentCore, hwpx: bool) -> DocumentCore {
    let bytes = if hwpx {
        doc.export_hwpx_native()
    } else {
        doc.export_hwp_with_adapter_snapshot()
    }
    .unwrap();
    DocumentCore::from_bytes(&bytes).unwrap()
}

#[test]
fn object_hyperlink_and_tooltip_round_trip() {
    let uri = "https://example.com/a?x=3&y=4#k";
    let tooltip = "도움말 : A|B;C & 그림";
    for kind in ["picture", "rectangle", "textbox", "line", "ellipse"] {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().unwrap();
        let info = if kind == "picture" {
            doc.insert_picture_native(
                0,
                0,
                0,
                &[],
                PNG,
                7500,
                4500,
                1,
                1,
                "png",
                "대체 설명",
                None,
                None,
            )
        } else {
            doc.create_shape_control_native(
                0,
                0,
                0,
                7500,
                4500,
                0,
                0,
                false,
                "InFrontOfText",
                kind,
                false,
                false,
                &[],
            )
        }
        .unwrap();
        let object: serde_json::Value = serde_json::from_str(&info).unwrap();
        let target = HyperlinkTarget::body(0, object["paraIdx"].as_u64().unwrap() as usize);
        let control = object["controlIdx"].as_u64().unwrap() as usize;
        // 원본 스트림을 가진 HWP를 고친 뒤 저장해도 변경이 사라지지 않아야 한다.
        let mut doc = reopen(&doc, false);
        assert!(doc.document().sections[0].raw_stream.is_some());
        doc.set_object_hyperlink_native(
            &target,
            control,
            Some(&HyperlinkDestination::Uri { uri: uri.into() }),
            tooltip,
        )
        .unwrap();
        assert!(doc.document().sections[0].raw_stream.is_none());
        assert!(doc.hyperlinks_native(&target).unwrap().is_empty());
        for hwpx in [false, true] {
            let first = reopen(&doc, hwpx);
            let mut second = reopen(&first, !hwpx);
            for opened in [&first, &second] {
                let link = opened
                    .object_hyperlink_native(&target, control)
                    .unwrap()
                    .unwrap();
                assert_eq!(link["uri"], uri, "{kind} {hwpx}");
                assert_eq!(link["tooltip"], tooltip, "{kind} {hwpx}");
            }
            second
                .set_object_hyperlink_native(
                    &target,
                    control,
                    Some(&HyperlinkDestination::Document {
                        hwp: HwpLink::default(),
                        at: None,
                    }),
                    "맨 위",
                )
                .unwrap();
            let mut edited = reopen(&second, hwpx);
            let changed = edited
                .object_hyperlink_native(&target, control)
                .unwrap()
                .unwrap();
            assert_eq!(changed["uri"], "");
            assert_eq!(changed["hwp"]["targetType"], 0);
            assert_eq!(changed["tooltip"], "맨 위");
            edited
                .set_object_hyperlink_native(&target, control, None, "")
                .unwrap();
            for format in [false, true] {
                assert_eq!(
                    reopen(&edited, format)
                        .object_hyperlink_native(&target, control)
                        .unwrap(),
                    None
                );
            }
        }
    }
}

#[test]
fn text_hyperlink_tooltip_changes_without_changing_address() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "링크").unwrap();
    let t = HyperlinkTarget::body(0, 0);
    let uri = "https://example.com/test?a=1&x=2";
    let mut doc = reopen(&doc, false);
    let dest = HyperlinkDestination::Uri { uri: uri.into() };
    let id = doc
        .insert_described_hyperlink_native(&t, 0, 2, &dest, "", false)
        .unwrap();
    assert!(doc.document().sections[0].raw_stream.is_none());
    let mut doc = reopen(&doc, false);
    assert!(doc.document().sections[0].raw_stream.is_some());
    let label = "설명 | ; : &#";
    doc.update_described_hyperlink_native(&t, id, &dest, Some(label))
        .unwrap();
    assert!(doc.document().sections[0].raw_stream.is_none());
    for hwpx in [false, true] {
        let mut opened = reopen(&doc, hwpx);
        let link = opened.hyperlinks_native(&t).unwrap().remove(0);
        assert_eq!(link.uri, uri);
        assert_eq!(link.tooltip.as_deref(), Some(label));
        opened
            .update_described_hyperlink_native(&t, link.field_id, &dest, Some(""))
            .unwrap();
        let link = reopen(&opened, !hwpx)
            .hyperlinks_native(&t)
            .unwrap()
            .remove(0);
        assert_eq!(link.uri, uri);
        assert!(link.tooltip.is_none());
    }
}

#[test]
fn change_link_text_inside_a_field_without_losing_its_boundaries() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_click_here_field_at(0, 0, 0, "입력", "help", "name", true)
        .unwrap();
    doc.set_field_value_by_name("name", "ABCD").unwrap();
    let target = HyperlinkTarget::body(0, 0);
    let id = doc
        .insert_hyperlink_native(&target, 1, 3, "https://example.org")
        .unwrap();
    doc.replace_hyperlink_text_native(&target, id, "새 링크")
        .unwrap();
    for hwpx in [false, true] {
        let reopened = reopen(&doc, hwpx);
        let p = &reopened.document().sections[0].paragraphs[0];
        assert_eq!(p.text, "A새 링크D");
        assert_eq!(p.field_ranges.len(), 2);
        let value: serde_json::Value =
            serde_json::from_str(&reopened.get_field_value_by_name("name").unwrap()).unwrap();
        assert_eq!(value["value"], p.text);
        assert_eq!(
            reopened.hyperlinks_native(&target).unwrap()[0].text,
            "새 링크"
        );
    }
}
