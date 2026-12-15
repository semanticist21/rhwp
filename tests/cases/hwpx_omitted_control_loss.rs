//! 계약 — HWPX 로 쓰지 못해 뺀 그림은 저장 보고의 내용 손실에 남는다.
//! 시각 측정: 해당 없음 — 저장 보고의 손실 항목만 견준다.
//!
//! 표·그림의 XML 쓰기가 실패하면 직렬화기는 그 개체를 빼고 저장을 이어 가며 stderr 에만
//! 적었다. 앱의 저장 보고는 그 손실을 몰랐다. 이제 개체 종류와 자리(문단 ID·중첩 깊이)만 담은
//! controlOmitted 항목을 남긴다. 문서 글은 담지 않는다.

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::serializer::{ContentLossCode, ContentLossSubject};

/// 1x1 투명 PNG.
const TINY_PNG: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x62, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x2D, 0xB4, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE,
    0x42, 0x60, 0x82,
];

#[test]
fn a_picture_the_writer_cannot_emit_is_reported_as_omitted() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().expect("blank document");
    core.insert_text_native(0, 0, 0, "비밀 글").unwrap();
    core.insert_picture_native(
        0,
        0,
        1,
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
    let clean = core.export_hwpx_native_with_report().expect("HWPX 저장");
    assert!(
        clean
            .content_loss()
            .losses()
            .iter()
            .all(|loss| loss.code != ContentLossCode::ControlOmitted),
        "정상 대조: 그림을 쓸 수 있으면 손실이 없다"
    );

    // BinData 목록 밖 그림은 HWPX 의 binaryItemIDRef 로 쓸 수 없다.
    for paragraph in &mut core.document_mut().sections[0].paragraphs {
        for control in &mut paragraph.controls {
            if let Control::Picture(picture) = control {
                picture.image_attr.bin_data_id = 999;
            }
        }
    }
    let serialized = core
        .export_hwpx_native_with_report()
        .expect("쓰지 못한 그림이 있어도 저장은 이어 간다");
    let omitted: Vec<_> = serialized
        .content_loss()
        .losses()
        .iter()
        .filter(|loss| loss.code == ContentLossCode::ControlOmitted)
        .collect();
    assert_eq!(omitted.len(), 1, "{:?}", serialized.content_loss().losses());
    assert_eq!(omitted[0].subject, ContentLossSubject::Control);
    assert!(
        omitted[0].path.starts_with("hp:pic paragraph=") && omitted[0].path.ends_with(" depth=0"),
        "{}",
        omitted[0].path
    );
    assert!(!omitted[0].path.contains("비밀"), "문서 글을 담지 않는다");
}
