//! 쪽 끝까지 찬 문서의 앞쪽 편집이 내용을 밀어도, 다음 쪽 맨 위였던 문단의 낡은 vpos 0 으로
//! 거의 빈 쪽을 만들지 않고 편집 화면과 저장본의 쪽 수가 같다.
//!
//! para-unit-01은 2쪽이고 둘째 쪽에 여유가 크다. 맨 위에서 Enter를 두 번 치면 3쪽이 되며
//! 둘째 쪽에 앞 문단 꼬리 몇 줄만 남았고, 첫 빈 문단에 240자를 치면 화면은 3쪽인데 저장본을
//! 다시 열면 2쪽이었다(편집 세션만 낡은 저장 경계 판정을 껐다).

use rhwp::document_core::DocumentCore;

fn assert_pages_kept(core: &mut DocumentCore, original: u32, case: &str) {
    let live = core.page_count();
    assert_eq!(
        live, original,
        "{case}: 둘째 쪽 여유 안의 편집은 쪽을 늘리지 않는다"
    );
    for (format, saved) in [
        ("hwpx", core.export_hwpx_native().expect("HWPX 저장")),
        ("hwp", core.export_hwp_native().expect("HWP 저장")),
    ] {
        let reopened = DocumentCore::from_bytes(&saved).expect("다시 열기");
        assert_eq!(reopened.page_count(), live, "{case} {format}");
    }
}

#[test]
fn edits_that_push_content_keep_live_and_saved_pages() {
    let bytes = std::fs::read("samples/para-unit-01.hwp").expect("샘플");
    let original = DocumentCore::from_bytes(&bytes).expect("열기").page_count();

    let mut core = DocumentCore::from_bytes(&bytes).expect("열기");
    core.split_paragraph_native(0, 2, 0, None).expect("Enter");
    core.split_paragraph_native(0, 2, 0, None).expect("Enter");
    assert_pages_kept(&mut core, original, "Enter 두 번");

    let mut core = DocumentCore::from_bytes(&bytes).expect("열기");
    core.insert_text_native(0, 1, 0, &"가나다라마바사아".repeat(30))
        .expect("글자 넣기");
    assert_pages_kept(&mut core, original, "240자 입력");
}
