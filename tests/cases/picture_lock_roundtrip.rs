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
