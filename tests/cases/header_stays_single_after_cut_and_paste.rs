//! 구역 첫 문단의 글을 오려 다시 붙여도 머리말과 꼬리말은 한 벌이다. 다른 구역에 붙이면 그 구역에도 넘어간다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

fn blank(lines: &[&str]) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            let end = lines[index - 1].chars().count();
            core.split_paragraph_native(0, index - 1, end, None)
                .unwrap();
        }
        core.insert_text_native(0, index, 0, line).unwrap();
    }
    core
}

fn reopened(core: &DocumentCore) -> [(&'static str, DocumentCore); 2] {
    [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ]
    .map(|(name, bytes)| (name, DocumentCore::from_bytes(&bytes).unwrap()))
}

#[test]
fn text_cut_beside_a_header_and_pasted_back_does_not_double_it() {
    let count = |core: &DocumentCore| {
        let mut count = [0, 0];
        for control in (core.document().sections[0].paragraphs.iter()).flat_map(|p| &p.controls) {
            match control {
                Control::Header(_) => count[0] += 1,
                Control::Footer(_) => count[1] += 1,
                _ => {}
            }
        }
        count
    };
    let texts = |core: &DocumentCore| -> Vec<String> {
        (core.document().sections[0].paragraphs.iter())
            .map(|p| p.text.clone())
            .collect()
    };
    for (start, end) in [
        ((0, 0), (0, 3)),
        ((0, 0), (0, 2)),
        ((0, 1), (0, 3)),
        ((0, 0), (1, 1)),
        ((0, 1), (1, 2)),
    ] {
        let mut core = blank(&["가나다", "라마"]);
        core.create_header_footer_native(0, true, 0).unwrap();
        core.create_header_footer_native(0, false, 0).unwrap();
        core.copy_selection_logical_native(0, start.0, start.1, end.0, end.1)
            .unwrap();
        let fragment = DocumentCore::from_bytes(&core.export_clipboard_native().unwrap()).unwrap();
        core.delete_range_logical_native(0, start.0, start.1, end.0, end.1)
            .unwrap();
        core.paste_internal_native(0, start.0, start.1).unwrap();
        let case = format!("{start:?}부터 {end:?}까지");
        assert_eq!(texts(&core), ["가나다", "라마"], "{case}");
        assert_eq!(count(&core), [1, 1], "{case}, 화면");
        for (format, doc) in reopened(&core) {
            assert_eq!(texts(&doc), ["가나다", "라마"], "{case}, {format}");
            assert_eq!(count(&doc), [1, 1], "{case}, {format}");
        }
        // 다른 문서에는 조각에 든 만큼 한 벌만 넘어간다.
        let mut other = blank(&["앞뒤"]);
        other.import_clipboard_native(fragment.document()).unwrap();
        other.paste_internal_native(0, 0, 1).unwrap();
        assert!(count(&other).iter().all(|&count| count <= 1), "{case}");
    }
}

#[test]
fn a_header_arrives_in_a_section_that_lacks_it() {
    // 구역마다 머리말의 (적용 쪽, 글)
    let headers = |core: &DocumentCore| -> Vec<Vec<(u8, String)>> {
        (core.document().sections.iter())
            .map(|section| {
                (section.paragraphs.iter())
                    .flat_map(|p| &p.controls)
                    .filter_map(|control| match control {
                        Control::Header(header) => {
                            Some((header.apply_to as u8, header.paragraphs[0].text.clone()))
                        }
                        _ => None,
                    })
                    .collect()
            })
            .collect()
    };
    let header = |apply_to: u8, text: &str| (apply_to, text.to_string());
    // 둘째 구역의 머리말이 없거나, 글이 다르거나, 적용 쪽이 다르다.
    for own in [None, Some((0, "둘째")), Some((1, "첫째"))] {
        let mut core = blank(&["가나다", "라마", "바사"]);
        core.split_section_native(0, 1, 2).unwrap();
        core.create_header_footer_native(0, true, 0).unwrap();
        core.insert_text_in_header_footer_native(0, true, 0, 0, 0, "첫째")
            .unwrap();
        let mut second = Vec::new();
        if let Some((apply_to, text)) = own {
            core.create_header_footer_native(1, true, apply_to).unwrap();
            core.insert_text_in_header_footer_native(1, true, apply_to, 0, 0, text)
                .unwrap();
            second.push(header(apply_to, text));
        }
        assert_eq!(headers(&core), [vec![header(0, "첫째")], second.clone()]);
        core.copy_selection_logical_native(0, 0, 0, 0, 3).unwrap();
        let last = core.document().sections[1].paragraphs.len() - 1;
        core.paste_internal_native(1, last, 1).unwrap();
        second.push(header(0, "첫째"));
        second.sort();
        let check = |doc: &DocumentCore, name: &str| {
            let mut got = headers(doc);
            got[1].sort();
            assert_eq!(got[0], [header(0, "첫째")], "{own:?}, {name}");
            assert_eq!(got[1], second, "{own:?}, {name}");
        };
        check(&core, "화면");
        for (format, doc) in reopened(&core) {
            check(&doc, format);
        }
        // 이제 둘째 구역에도 있으므로 다시 붙이면 늘지 않는다.
        core.paste_internal_native(1, last, 1).unwrap();
        check(&core, "다시 붙이기");
    }
}
