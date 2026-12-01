//! 관계형 회귀 — 한컴 도움말처럼 바탕쪽 문단에도 문단·글자 스타일, 덧말·글자 겹치기, 문단 정렬을 준다.
//! 머리말·꼬리말 API(`applyTo = MASTER_PAGE_APPLY_BASE + n`)로 바탕쪽을 짚고, HWP·HWPX로 저장해 다시 열어도
//! 스타일 번호·글자 스타일 참조·덧말 값·문단 차례가 남는지 본다. 입력은 빈 문서에 만든 합성 바탕쪽이다.
//! API 계약 검사라 시각 일치율은 해당하지 않는다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::{ComposeHost, DocumentCore, MASTER_PAGE_APPLY_BASE};
use rhwp::wasm_api::HwpDocument;

const MASTER: u8 = MASTER_PAGE_APPLY_BASE;

/// 문단 "다다" / "가가" / "나나"를 둔 바탕쪽 하나와 본문 "본문". 글자 스타일 "바탕 강조"를 끝에 둔다.
fn master_with_three_paragraphs() -> HwpDocument {
    let mut core = HwpDocument::create_empty();
    core.create_blank_document_native().unwrap();
    assert!(core.create_style(r#"{"name":"바탕 강조","type":1}"#) >= 0);
    core.insert_text_native(0, 0, 0, "본문").unwrap();
    core.create_master_page_native(0, "{\"applyTo\":0}")
        .unwrap();
    core.insert_text_in_header_footer_native(0, false, MASTER, 0, 0, "다다가가나나")
        .unwrap();
    core.split_paragraph_in_header_footer_native(0, false, MASTER, 0, 4, None)
        .unwrap();
    core.split_paragraph_in_header_footer_native(0, false, MASTER, 0, 2, None)
        .unwrap();
    core
}

fn master_paragraph(core: &DocumentCore, para: usize) -> &rhwp::model::paragraph::Paragraph {
    &core.document().sections[0].section_def.master_pages[0].paragraphs[para]
}

fn style_named(core: &DocumentCore, name: &str, kind: u8) -> usize {
    core.document()
        .doc_info
        .styles
        .iter()
        .position(|style| style.local_name == name && style.style_type == kind)
        .unwrap_or_else(|| panic!("{name} 스타일이 없다"))
}

fn host(para: usize) -> ComposeHost<'static> {
    ComposeHost::HeaderFooter {
        sec: 0,
        is_header: false,
        apply_to: MASTER,
        para,
    }
}

/// 바탕쪽 문단의 (글, 문단 스타일, 첫 글자의 글자 스타일, 덧말·겹침 값).
fn summary(core: &DocumentCore) -> Vec<(String, u8, Option<u32>, Vec<String>)> {
    core.document().sections[0].section_def.master_pages[0]
        .paragraphs
        .iter()
        .enumerate()
        .map(|(para, paragraph)| {
            let composes = (0..paragraph.controls.len())
                .filter_map(|index| core.get_compose_control_at(host(para), index).ok())
                .collect();
            (
                paragraph.text.clone(),
                paragraph.style_id,
                paragraph.char_style_id_at(0),
                composes,
            )
        })
        .collect()
}

#[test]
fn master_page_paragraphs_take_styles_compose_controls_and_sorting_through_both_formats() {
    let mut core = master_with_three_paragraphs();
    let outline = style_named(&core, "개요 1", 0);
    let outline_shape = core.document().doc_info.styles[outline].para_shape_id;

    // 문단 스타일: 문단 모양·스타일 번호를 바꾸고 조회 API도 읽는다.
    core.apply_style_in_header_footer_native(0, false, MASTER, 0, outline)
        .unwrap();
    assert_eq!(
        core.get_style_at_in_header_footer_native(0, false, MASTER, 0)
            .unwrap(),
        outline
    );
    assert_eq!(master_paragraph(&core, 0).para_shape_id, outline_shape);

    // 글자 스타일: 모양과 함께 글자별 글자 스타일 참조를 적고, 풀면 문단 스타일 모양으로 돌아간다.
    let char_style = style_named(&core, "바탕 강조", 1) as u32;
    let changed = core
        .set_char_style_range_in_header_footer_native(0, false, MASTER, 1, 0, 2, Some(char_style))
        .unwrap();
    assert!(changed.contains("\"changed\":2"), "{changed}");
    assert_eq!(
        master_paragraph(&core, 1).char_style_id_at(1),
        Some(char_style)
    );
    // 문단 스타일 번호는 글자 스타일로 받지 않는다.
    assert!(core
        .set_char_style_range_in_header_footer_native(0, false, MASTER, 1, 0, 2, Some(0))
        .is_err());
    // 풀면 글자 스타일 참조가 사라지고, 다시 준다.
    core.set_char_style_range_in_header_footer_native(0, false, MASTER, 1, 0, 2, None)
        .unwrap();
    assert_eq!(master_paragraph(&core, 1).char_style_id_at(1), None);
    core.set_char_style_range_in_header_footer_native(0, false, MASTER, 1, 0, 2, Some(char_style))
        .unwrap();

    // 덧말·글자 겹침: 머리말처럼 그 글자 자리 뒤에 놓이고 고치고 지운다.
    core.insert_ruby_at(host(2), 1, r#"{"mainText":"漢字","rubyText":"한자"}"#)
        .unwrap();
    core.insert_char_overlap_at(host(2), 2, r#"{"text":"12","shape":5}"#)
        .unwrap();
    core.set_compose_control_at(
        host(2),
        0,
        r#"{"mainText":"漢字","rubyText":"한자","below":true}"#,
    )
    .unwrap();
    assert!(core
        .get_compose_control_at(host(2), 0)
        .unwrap()
        .contains("\"below\":true"));
    core.delete_compose_control_at(host(2), 1, false).unwrap();
    core.insert_char_overlap_at(host(2), 2, r#"{"text":"12","shape":5}"#)
        .unwrap();
    assert!(core
        .render_page_svg_native(0)
        .unwrap()
        .contains(">한</text>"));

    // 정렬: 가가, 나나(덧말), 다다(개요 1) 차례로 문단을 통째로 옮긴다.
    let before = summary(&core);
    core.reorder_paragraphs_in_header_footer_native(0, false, MASTER, 0, &[1, 2, 0])
        .unwrap();
    let sorted = summary(&core);
    assert_eq!(
        sorted,
        [before[1].clone(), before[2].clone(), before[0].clone()]
    );
    assert!(core
        .reorder_paragraphs_in_header_footer_native(0, false, MASTER, 0, &[0, 0, 1])
        .is_err());
    assert!(core
        .reorder_paragraphs_in_header_footer_native(0, false, MASTER, 2, &[1, 0])
        .is_err());

    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(summary(&reopened), sorted);
        assert!(reopened
            .render_page_svg_native(0)
            .unwrap()
            .contains(">한</text>"));
    }
}

/// HWP에서 읽은 바탕쪽(원본 레코드를 지닌 바탕쪽)에 준 스타일·덧말도 HWP 저장에 남는다.
#[test]
fn styles_and_compose_controls_on_a_master_page_read_from_hwp_are_saved() {
    let core = master_with_three_paragraphs();
    let mut reopened = DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
    let outline = style_named(&reopened, "개요 1", 0);
    reopened
        .apply_style_in_header_footer_native(0, false, MASTER, 2, outline)
        .unwrap();
    reopened
        .insert_ruby_at(host(0), 1, r#"{"mainText":"漢字","rubyText":"한자"}"#)
        .unwrap();
    let saved = DocumentCore::from_bytes(&reopened.export_hwp_native().unwrap()).unwrap();
    assert_eq!(master_paragraph(&saved, 2).style_id as usize, outline);
    assert!(saved
        .get_compose_control_at(host(0), 0)
        .unwrap()
        .contains("한자"));
}
