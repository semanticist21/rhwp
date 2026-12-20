//! 계약 — 개체 HTML 내보내기는 자기 산출을 다시 검사하지 않고, 내용이 빈 그림은 빼고 낸다.
//! 시각 측정: 해당 없음 — 내보낸 HTML과 같은 엔진의 붙여넣기 검사만 견준다.
//!
//! 파일을 찾지 못한 연결 그림은 내용이 빈 BinData로 남는다. 예전에는 개체 HTML이 빈
//! `data:` URI를 내고, 내보내기 끝의 자기 검사가 그것을 거절해 복사·잘라내기가 "개체의
//! 배치 정보가 올바르지 않습니다"로 실패했다. 내보낸 HTML이 붙여넣기 검사를 지나는지는
//! 이 테스트가 확인한다.

use rhwp::document_core::DocumentCore;
use rhwp::model::bin_data::BinDataBytes;
use rhwp::model::control::Control;

/// 1x1 투명 PNG.
const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x60, 0x60, 0x60, 0x60,
    0x00, 0x00, 0x00, 0x05, 0x00, 0x01, 0xA5, 0xF6, 0x45, 0x40, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

/// 글 문단 하나에 그림 하나. 그림 문단·컨트롤 번호와 BinData 번호(1부터)를 돌려준다.
fn doc() -> (DocumentCore, usize, usize, u16) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().expect("blank document");
    core.insert_text_native(0, 0, 0, "앞 글 뒤 글").unwrap();
    core.insert_picture_native(
        0,
        0,
        2,
        &[],
        TINY_PNG,
        3000,
        3000,
        1,
        1,
        "png",
        "",
        None,
        None,
    )
    .unwrap();
    let paragraphs = &core.document().sections[0].paragraphs;
    let (para, control, bin) = paragraphs
        .iter()
        .enumerate()
        .find_map(|(para, paragraph)| {
            paragraph
                .controls
                .iter()
                .enumerate()
                .find_map(|(control, item)| match item {
                    Control::Picture(picture) => {
                        Some((para, control, picture.image_attr.bin_data_id))
                    }
                    _ => None,
                })
        })
        .expect("그림");
    (core, para, control, bin)
}

#[test]
fn exported_picture_html_passes_the_paste_check() {
    let (mut core, para, control, _) = doc();
    let html = core
        .export_control_html_native(0, para, &[], control)
        .expect("그림 HTML");
    assert!(html.contains(";base64,"), "그림 내용을 싣는다: {html}");
    let last = core.document().sections[0].paragraphs.len() - 1;
    core.paste_html_native(0, last, 0, &html)
        .unwrap_or_else(|error| {
            panic!("내보낸 그림 HTML이 붙여넣기 검사를 지나지 못했다: {error}")
        });
}

#[test]
fn a_picture_without_content_is_left_out_of_the_html() {
    let (mut core, para, control, bin) = doc();
    core.document_mut().bin_data_content[usize::from(bin) - 1].data =
        BinDataBytes::Loaded(Vec::new());
    core.take_diagnostics();
    let html = core
        .export_control_html_native(0, para, &[], control)
        .unwrap_or_else(|error| panic!("내용이 빈 그림의 복사가 거절되었다: {error}"));
    assert!(!html.contains("<img"), "빈 data URI를 내지 않는다: {html}");
    assert_eq!(
        core.take_diagnostics(),
        vec![format!("export-html-empty-picture bin={bin}")]
    );
}
