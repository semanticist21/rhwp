//! 본문 그림의 개체 보호(잠금)는 HWPX·HWP 저장과 다시 열기에서 그대로 남는다.
//!
//! 잠금 토글이 쓰는 값과 HWPX 저장기가 읽는 값이 달라, 잠근 그림을 HWPX로 저장하면 풀리고
//! HWPX에서 연 잠긴 그림은 HWP로 저장하거나 잠금을 풀어도 상태가 어긋났다.

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

const HWPX: &[u8] = include_bytes!("../../samples/hwpx/math-001.hwpx");

/// 본문 첫 그림의 (본문 문단 번호, 컨트롤 번호, 잠금 여부).
fn first_picture(core: &DocumentCore) -> (usize, usize, bool) {
    let mut base = 0;
    for section in &core.document().sections {
        for (pi, para) in section.paragraphs.iter().enumerate() {
            for (ci, control) in para.controls.iter().enumerate() {
                if let Control::Picture(picture) = control {
                    return (base + pi, ci, picture.common.locked);
                }
            }
        }
        base += section.paragraphs.len();
    }
    panic!("본문 그림이 없다");
}

fn reopen(bytes: &[u8]) -> DocumentCore {
    DocumentCore::from_bytes(bytes).expect("저장본을 다시 연다")
}

#[test]
fn locked_body_picture_survives_hwpx_and_hwp_save() {
    let mut core = DocumentCore::from_bytes(HWPX).unwrap();
    let (para, control, locked) = first_picture(&core);
    assert!(!locked, "표본 그림은 잠기지 않은 상태로 시작한다");
    core.set_control_lock(Some(para), Some(control), true)
        .unwrap();
    assert!(first_picture(&core).2);

    let hwpx = core.export_hwpx_native().unwrap();
    let from_hwpx = reopen(&hwpx);
    assert!(first_picture(&from_hwpx).2, "HWPX 저장 뒤에도 잠겨 있다");

    // HWPX에서 읽은 잠금은 HWP 저장의 개체 보호 비트로 이어진다.
    let hwp = from_hwpx.export_hwp_native().unwrap();
    assert!(first_picture(&reopen(&hwp)).2, "HWP 저장 뒤에도 잠겨 있다");
}

#[test]
fn unlocking_a_picture_read_from_hwpx_is_saved() {
    let mut core = DocumentCore::from_bytes(HWPX).unwrap();
    let (para, control, _) = first_picture(&core);
    core.set_control_lock(Some(para), Some(control), true)
        .unwrap();
    let mut locked = reopen(&core.export_hwpx_native().unwrap());

    // HWPX에서 잠긴 채 연 그림을 풀면 화면과 저장본 모두 풀린다.
    locked
        .set_control_lock(Some(para), Some(control), false)
        .unwrap();
    assert!(!first_picture(&locked).2);
    assert!(!first_picture(&reopen(&locked.export_hwpx_native().unwrap())).2);
    assert!(!first_picture(&reopen(&locked.export_hwp_native().unwrap())).2);
}

/// 본문 첫 표·그림의 (컨트롤 번호, 잠금 여부).
fn first_object(core: &DocumentCore, table: bool) -> (usize, bool) {
    core.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .enumerate()
        .find_map(|(ci, control)| match control {
            Control::Table(t) if table => Some((ci, t.common.locked)),
            Control::Picture(p) if !table => Some((ci, p.common.locked)),
            _ => None,
        })
        .expect("본문 첫 문단의 개체")
}

/// 새 문서에서 만들어 잠근 표·그림도 HWP·HWPX 저장 뒤 잠겨 있다.
///
/// 새로 만든 표는 원본 CTRL_HEADER 바이트를 들고 있어, 잠금 토글이 바꾼 `common` 대신 그
/// 바이트가 HWP에 실려 잠금이 풀렸다.
#[test]
fn objects_created_in_the_session_keep_their_lock() {
    const PNG: &[u8] = include_bytes!("../fixtures/issue665/img/second.png");
    for table in [true, false] {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        if table {
            core.create_table_native(0, 0, 0, 2, 2).unwrap();
        } else {
            core.insert_picture_native(
                0,
                0,
                0,
                &[],
                PNG,
                7200,
                7200,
                64,
                64,
                "png",
                "",
                None,
                None,
            )
            .unwrap();
        }
        let (control, locked) = first_object(&core, table);
        assert!(!locked);
        core.set_control_lock(Some(0), Some(control), true).unwrap();
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            assert!(first_object(&reopen(&bytes), table).1, "표={table}");
        }
        // 다시 풀면 저장본도 풀린다.
        core.set_control_lock(Some(0), Some(control), false)
            .unwrap();
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            assert!(!first_object(&reopen(&bytes), table).1, "표={table}");
        }
    }
}
