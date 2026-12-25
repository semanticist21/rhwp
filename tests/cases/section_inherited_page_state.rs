//! 앞 구역을 고치면 고치지 않은 뒤 구역도 이어받는 쪽 번호·머리말을 따라 바꾼다.
//!
//! 고친 구역만 다시 나누면 뒤 구역의 쪽 번호와 홀짝 머리말이 옛 값으로 남아, 화면이 저장 뒤 다시 연 문서와 달랐다.
//! 입력은 빈 문서의 구역을 복제한 합성 문서다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::wasm_api::HwpDocument;

/// 구역 셋, 구역마다 한 쪽. 첫 구역의 홀수 쪽·짝수 쪽 머리말을 뒤 구역이 이어받는다.
fn three_sections() -> HwpDocument {
    let bytes = include_bytes!("../../saved/blank2010.hwp");
    let mut document = rhwp::parse_document(bytes).unwrap();
    let section = document.sections[0].clone();
    document.sections.push(section.clone());
    document.sections.push(section);
    let bytes = rhwp::serializer::hwpx::serialize_hwpx(&document).unwrap();
    let mut doc = HwpDocument::from_bytes(&bytes).unwrap();
    for (apply_to, text) in [(2, "ODD"), (1, "EVEN")] {
        doc.create_header_footer_native(0, true, apply_to).unwrap();
        doc.insert_text_in_header_footer_native(0, true, apply_to, 0, 0, text)
            .unwrap();
    }
    for section in 0..3 {
        doc.insert_text_native(section, 0, 0, "BODY").unwrap();
    }
    doc
}

fn page_numbers(doc: &HwpDocument) -> Vec<u64> {
    (0..doc.page_count())
        .map(|page| {
            let info: serde_json::Value =
                serde_json::from_str(&doc.get_page_info_native(page).unwrap()).unwrap();
            info["pageNumber"].as_u64().unwrap()
        })
        .collect()
}

/// 쪽마다 그려진 글자만 이은 것.
fn page_texts(doc: &HwpDocument) -> Vec<String> {
    (0..doc.page_count())
        .map(|page| {
            let svg = doc.render_page_svg_native(page).unwrap();
            let mut text = String::new();
            for part in svg.split("<text").skip(1) {
                let body = &part[part.find('>').unwrap() + 1..];
                text.push_str(&body[..body.find('<').unwrap()]);
            }
            text.retain(|c| !c.is_whitespace());
            text
        })
        .collect()
}

fn assert_like_reopened(doc: &mut HwpDocument) {
    let reopened = HwpDocument::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
    assert_eq!(page_numbers(doc), page_numbers(&reopened));
    assert_eq!(page_texts(doc), page_texts(&reopened));
}

#[test]
fn later_sections_follow_pages_added_to_an_earlier_section() {
    let mut doc = three_sections();
    assert_eq!(page_numbers(&doc), [1, 2, 3]);
    assert_eq!(page_texts(&doc), ["ODDBODY", "EVENBODY", "ODDBODY"]);

    doc.insert_page_break_native(0, 0, 4).unwrap();
    assert_eq!(page_numbers(&doc), [1, 2, 3, 4]);
    assert_eq!(page_texts(&doc), ["ODDBODY", "EVEN", "ODDBODY", "EVENBODY"]);
    assert_like_reopened(&mut doc);

    // 가운데 구역이 늘면 그 뒤만 밀린다.
    doc.insert_page_break_native(1, 0, 4).unwrap();
    assert_eq!(page_numbers(&doc), [1, 2, 3, 4, 5]);
    assert_like_reopened(&mut doc);

    // 줄어도 따라온다.
    doc.delete_range_native(0, 0, 4, 1, 0, None).unwrap();
    assert_eq!(page_numbers(&doc), [1, 2, 3, 4]);
    assert_like_reopened(&mut doc);
}

#[test]
fn later_sections_keep_inherited_headers_when_their_host_paragraph_moves() {
    let bytes = include_bytes!("../../saved/blank2010.hwp");
    let mut document = rhwp::parse_document(bytes).unwrap();
    let section = document.sections[0].clone();
    document.sections.extend([section.clone(), section]);
    let bytes = rhwp::serializer::hwpx::serialize_hwpx(&document).unwrap();
    let mut doc = HwpDocument::from_bytes(&bytes).unwrap();
    doc.create_header_footer_native(1, true, 0).unwrap();
    doc.insert_text_in_header_footer_native(1, true, 0, 0, 0, "HEAD")
        .unwrap();
    for (section, text) in ["FIRST", "HOST", "LAST"].iter().enumerate() {
        doc.insert_text_native(section, 0, 0, text).unwrap();
    }
    // 앞 구역에 이으면 머리말이 든 문단이 첫 구역의 둘째 문단이 된다.
    doc.merge_section_native(1).unwrap();
    assert_eq!(page_texts(&doc), ["HEADFIRSTHOST", "HEADLAST"]);

    // 그 앞에서 Enter를 눌러 머리말이 든 문단의 번호를 바꾼다.
    doc.split_paragraph_native(0, 0, 5, None).unwrap();
    doc.insert_text_native(0, 1, 0, "NEW").unwrap();
    assert_eq!(page_texts(&doc), ["HEADFIRSTNEWHOST", "HEADLAST"]);
    assert_like_reopened(&mut doc);
}
