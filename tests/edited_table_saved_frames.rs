//! 표를 편집해 뒤 행이 다음 쪽으로 밀리면, 저장본도 편집 화면과 같은 쪽에서 나뉜다.
//!
//! byeolpyo1 첫 표의 마지막 행은 여러 쪽에 걸친 긴 글 칸이고, 한컴이 저장한 줄 사다리에
//! 쪽 되감김이 든다. 위쪽을 고쳐 그 행이 밀리면 편집 화면은 4쪽인데, 저장본을 다시 열면
//! 옛 되감김 자리에서 쪽을 나눠 한 줄만 든 쪽이 생겼다(줄 넣기·셀 합치기는 HWP·HWPX
//! 모두, 셀 글 넣기는 HWPX).

use rhwp::document_core::DocumentCore;

fn assert_reopens_like_live(name: &str, edit: impl FnOnce(&mut DocumentCore)) {
    let bytes = std::fs::read("samples/byeolpyo1.hwp").expect("샘플");
    let mut core = DocumentCore::from_bytes(&bytes).expect("열기");
    edit(&mut core);
    let live = core.page_count();
    assert_eq!(live, 4, "{name}: 편집 화면");
    for (format, saved) in [
        ("hwp", core.export_hwp_native().expect("HWP 저장")),
        ("hwpx", core.export_hwpx_native().expect("HWPX 저장")),
    ] {
        let reopened = DocumentCore::from_bytes(&saved).expect("다시 열기");
        assert_eq!(reopened.page_count(), live, "{name} {format}");
    }
}

#[test]
fn pushed_split_row_reopens_with_the_live_page_count() {
    assert_reopens_like_live("줄 넣기", |core| {
        core.insert_table_row_native(0, 0, 2, 1, true)
            .expect("줄 넣기");
    });
    assert_reopens_like_live("셀 합치기", |core| {
        core.merge_table_cells_native(0, 0, 2, 2, 0, 2, 1)
            .expect("셀 합치기");
    });
    assert_reopens_like_live("셀 글", |core| {
        core.insert_text_in_cell_native(
            0,
            0,
            2,
            1,
            0,
            0,
            &"가나다라마바사아자차카타파하 ".repeat(6),
        )
        .expect("셀 글");
    });
}

#[test]
fn unedited_split_table_keeps_its_stored_frames() {
    let bytes = std::fs::read("samples/byeolpyo1.hwp").expect("샘플");
    let core = DocumentCore::from_bytes(&bytes).expect("열기");
    let reopened =
        DocumentCore::from_bytes(&core.export_hwp_native().expect("저장")).expect("다시 열기");
    assert_eq!(reopened.page_count(), core.page_count());
}
