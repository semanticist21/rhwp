//! HWP3 하이퍼링크를 HWP로 저장해 다시 열어도 같은 자리에 하이퍼링크가 남는지 본다.
//! HWP5 쓰기가 HWP3 하이퍼링크 자리에 짝 레코드 없는 개체 문자만 남겨 목차 네 곳의 링크를
//! 잃었고, 저장 자기 검증이 그 저장을 막았다(hwp3-sample16).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::{Control, FieldType};
use rhwp::DocumentCore;
use std::path::PathBuf;

/// 본문 문단마다 하이퍼링크의 (문단, 글자 자리, 필드 번호).
fn links(core: &DocumentCore) -> Vec<(usize, usize, Option<u32>)> {
    let mut out = Vec::new();
    for (p, para) in core
        .document()
        .sections
        .iter()
        .flat_map(|s| &s.paragraphs)
        .enumerate()
    {
        let positions = para.control_text_positions();
        for (c, ctrl) in para.controls.iter().enumerate() {
            match ctrl {
                Control::Hyperlink(_) => out.push((p, positions[c], None)),
                Control::Field(f) if f.field_type == FieldType::Hyperlink => {
                    out.push((p, positions[c], Some(f.field_id)))
                }
                _ => {}
            }
        }
    }
    out
}

#[test]
fn hwp3_hyperlinks_survive_hwp_save() {
    let source = "samples/hwp3-sample16.hwp";
    let bytes =
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(source)).expect(source);
    let core = DocumentCore::from_bytes(&bytes).expect("문서 로드");
    let at = |l: &[(usize, usize, Option<u32>)]| -> Vec<(usize, usize)> {
        l.iter().map(|&(p, c, _)| (p, c)).collect()
    };
    let before = links(&core);
    assert_eq!(before.len(), 4, "표본의 목차 하이퍼링크: {before:?}");

    let hwp = DocumentCore::from_bytes(&core.export_hwp_native().expect("HWP 저장"))
        .expect("HWP 저장본 로드");
    let saved = links(&hwp);
    assert_eq!(at(&saved), at(&before), "HWP 저장본의 하이퍼링크 자리");
    let mut ids: Vec<_> = saved
        .iter()
        .map(|l| l.2.expect("하이퍼링크 필드"))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(
        ids.len(),
        saved.len(),
        "필드 번호가 겹치지 않는다: {saved:?}"
    );
    assert_eq!(
        hwp.document().sections[0].paragraphs[27].text,
        core.document().sections[0].paragraphs[27]
            .text
            .replace('\u{FFFC}', ""),
        "글은 자리표만 빠진다"
    );

    // 다시 HWP로 저장해도 그대로다.
    let again = DocumentCore::from_bytes(&hwp.export_hwp_native().expect("HWP 다시 저장"))
        .expect("다시 저장본 로드");
    assert_eq!(links(&again), saved, "HWP 다시 저장본");
}
