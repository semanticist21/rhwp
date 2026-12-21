//! #9248: edited non-distribution ViewText cannot be reused as stale review history.
use rhwp::document_core::DocumentCore;
use rhwp::serializer::ContentLossSubject;
use std::io::Cursor;

#[test]
fn viewtext_edit_reports_history_loss_without_reintroducing_stale_content() {
    let source = include_bytes!("../../samples/issue5169_viewtext_changetracking.hwp");
    let mut core = DocumentCore::from_bytes(source).unwrap();
    let unchanged = core.export_hwp_with_adapter_snapshot_with_report().unwrap();
    assert!(!unchanged
        .content_loss()
        .losses()
        .iter()
        .any(|loss| loss.subject == ContentLossSubject::ReviewHistory));
    assert!(cfb::CompoundFile::open(Cursor::new(unchanged.bytes()))
        .unwrap()
        .exists("/ViewText/Section0"));
    core.insert_text_native(0, 0, 0, "가").unwrap();
    let saved = core.export_hwp_with_adapter_snapshot_with_report().unwrap();
    // 편집한 구역은 변경 추적 이력을 고친 본문으로 다시 써서 ViewText에 싣는다. 낡은 원본 스트림을
    // 되쓰지 않으므로 이력 손실도 없다.
    assert!(!saved
        .content_loss()
        .losses()
        .iter()
        .any(|loss| loss.subject == ContentLossSubject::ReviewHistory));
    assert!(cfb::CompoundFile::open(Cursor::new(saved.bytes()))
        .unwrap()
        .exists("/ViewText/Section0"));
    let reopened = DocumentCore::from_bytes(saved.bytes()).unwrap();
    assert!(reopened.document().sections[0].paragraphs[0]
        .text
        .starts_with('가'));
    let second = reopened
        .export_hwp_with_adapter_snapshot_with_report()
        .unwrap();
    assert!(!second
        .content_loss()
        .losses()
        .iter()
        .any(|loss| loss.subject == ContentLossSubject::ReviewHistory));
}
