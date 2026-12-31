//! 관계형 — 표를 편집해 뒤 행이 다음 쪽으로 밀리면, 저장본도 편집 화면과 같은 쪽에서 나뉜다.
//! 주석 갱신: 2026-12-12 21:45 KST (직전 변경 74520c927e, 2026-12-10 14:09 KST).
//! 시각 측정: 해당 없음 — 같은 엔진의 편집 화면·저장본·원본 사이 관계만 견준다.
//!
//! byeolpyo1 첫 표의 마지막 행은 여러 쪽에 걸친 긴 글 칸이고, 한컴이 저장한 줄 사다리에
//! 쪽 되감김이 든다. 위쪽을 고쳐 그 행이 밀린 뒤 저장본을 다시 열면 편집 화면과 달리
//! 옛 되감김 자리에서 쪽을 나눠 한 줄만 든 쪽이 생겼다(줄 넣기·셀 합치기는 HWP·HWPX
//! 모두, 셀 글 넣기는 HWPX).

use rhwp::document_core::DocumentCore;

fn assert_reopens_like_live(name: &str, edit: impl FnOnce(&mut DocumentCore)) {
    let bytes = std::fs::read("samples/byeolpyo1.hwp").expect("샘플");
    assert_bytes_reopen_like_live(name, &bytes, edit);
}

fn assert_bytes_reopen_like_live(name: &str, bytes: &[u8], edit: impl FnOnce(&mut DocumentCore)) {
    let mut core = DocumentCore::from_bytes(bytes).expect("열기");
    edit(&mut core);
    let live = core.page_count();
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

#[test]
fn structure_edits_reopen_like_live_in_hwpx_and_after_row_delete() {
    // HWP5에서 온 HWPX 원본은 세션 편집 표시가 서지 않는다. 표의 재흐름 표시로 되감김을 옮긴다.
    let hwp = std::fs::read("samples/byeolpyo1.hwp").expect("샘플");
    let hwpx = DocumentCore::from_bytes(&hwp)
        .expect("열기")
        .export_hwpx_native()
        .expect("HWPX 저장");
    assert_bytes_reopen_like_live("HWPX 줄 넣기", &hwpx, |core| {
        core.insert_table_row_native(0, 0, 2, 1, true)
            .expect("줄 넣기");
    });
    assert_bytes_reopen_like_live("HWPX 셀 합치기", &hwpx, |core| {
        core.merge_table_cells_native(0, 0, 2, 2, 0, 2, 1)
            .expect("셀 합치기");
    });
    assert_reopens_like_live("줄 지우기", |core| {
        core.delete_table_row_native(0, 0, 2, 4).expect("줄 지우기");
    });
}

fn first_table(core: &DocumentCore) -> &rhwp::model::table::Table {
    let rhwp::model::control::Control::Table(table) =
        &core.document().sections[0].paragraphs[0].controls[2]
    else {
        panic!("첫 문단에 표가 없다");
    };
    table
}

#[test]
fn appending_rows_preserves_the_split_in_an_earlier_merged_cell() {
    let bytes = std::fs::read("samples/byeolpyo4.hwp").unwrap();
    let mut core = DocumentCore::from_bytes(&bytes).unwrap();
    core.insert_text_in_cell_native(0, 0, 2, 0, 0, 0, "무결성")
        .unwrap();
    let first_cut = |doc: &DocumentCore| {
        doc.dump_page_items_json(Some(0))[0]["columns"][0]["items"][0]["endCut"].clone()
    };
    let cut = first_cut(&core);
    assert!(cut.as_array().unwrap().len() > 1);
    let rows = first_table(&core).row_count;
    for _ in 0..2 {
        let last = first_table(&core).row_count - 1;
        core.insert_table_row_native(0, 0, 2, last, true).unwrap();
    }
    assert_eq!(first_cut(&core), cut);
    for saved in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&saved).unwrap();
        assert_eq!(first_table(&reopened).row_count, rows + 2);
        assert_eq!(first_cut(&reopened), cut);
        assert_eq!(reopened.page_count(), core.page_count());
    }
}

#[test]
fn deleting_appended_rows_restores_the_original_table_height() {
    for path in ["samples/byeolpyo1.hwp", "samples/byeolpyo4.hwp"] {
        let mut core = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
        let geometry = |doc: &DocumentCore| {
            // 세션 문서의 표 높이는 모든 행의 높이다. 속성과 저장본은 첫 쪽 조각의 높이를 적는다.
            let properties: serde_json::Value =
                serde_json::from_str(&doc.get_table_properties_native(0, 0, 2).unwrap()).unwrap();
            (
                first_table(doc).row_count,
                properties["tableHeight"].as_u64().unwrap(),
            )
        };
        let original = geometry(&core);
        for _ in 0..2 {
            let last = first_table(&core).row_count - 1;
            core.insert_table_row_native(0, 0, 2, last, true).unwrap();
        }
        for _ in 0..2 {
            let last = first_table(&core).row_count - 1;
            core.delete_table_row_native(0, 0, 2, last).unwrap();
        }
        assert_eq!(geometry(&core), original, "{path}");
        for saved in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let reopened = DocumentCore::from_bytes(&saved).unwrap();
            assert_eq!(geometry(&reopened), original, "{path}");
            assert_eq!(reopened.page_count(), core.page_count());
        }
    }
}
