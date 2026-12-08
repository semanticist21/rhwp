//! 자동 번호 바로 앞(그 자리표 글자 자리)에 각주를 넣고 저장해 다시 열어도 글과 컨트롤 차례가
//! 그대로인지 본다. 각주가 번호 뒤 차례에 들어가 넣은 8칸이 번호와 자리표 사이에 생기고,
//! 저장본에 공백이 하나 더 생겨 저장 자기 검증이 막았다(#9982 표본).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::DocumentCore;
use std::path::PathBuf;

/// 첫 문단의 글과 (컨트롤 종류, 글자 자리).
fn first_paragraph(core: &DocumentCore) -> (String, Vec<(&'static str, usize)>) {
    let para = &core.document().sections[0].paragraphs[0];
    let positions = para.control_text_positions();
    let kinds = para
        .controls
        .iter()
        .zip(positions)
        .map(|(c, pos)| {
            let kind = match c {
                Control::SectionDef(_) => "secd",
                Control::ColumnDef(_) => "cold",
                Control::AutoNumber(_) => "atno",
                Control::Footnote(_) => "fn",
                Control::Equation(_) => "eqed",
                _ => "?",
            };
            (kind, pos)
        })
        .collect();
    (para.text.clone(), kinds)
}

#[test]
fn footnote_before_autonumber_survives_save() {
    let source = "samples/issue9982/page-number-equation-input.hwpx";
    let bytes =
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(source)).expect(source);
    let mut core = DocumentCore::from_bytes(&bytes).expect("문서 로드");
    let (text, kinds) = first_paragraph(&core);
    assert_eq!(
        kinds[2],
        ("atno", 1),
        "표본 첫 문단의 글자 1은 자동 번호 자리표다: {kinds:?}"
    );

    core.insert_footnote_native(0, 0, 1).expect("각주 넣기");
    let (edited_text, edited) = first_paragraph(&core);
    assert_eq!(edited_text, text, "각주는 글을 바꾸지 않는다");
    assert_eq!(
        edited,
        vec![
            ("secd", 0),
            ("cold", 0),
            ("fn", 1),
            ("atno", 1),
            ("eqed", 2)
        ],
        "각주는 자동 번호 앞에 든다"
    );

    let hwpx = DocumentCore::from_bytes(&core.export_hwpx_native().expect("HWPX 저장"))
        .expect("HWPX 저장본 로드");
    assert_eq!(
        first_paragraph(&hwpx),
        (edited_text.clone(), edited.clone()),
        "HWPX 저장본"
    );
    let hwp = DocumentCore::from_bytes(&core.export_hwp_native().expect("HWP 저장"))
        .expect("HWP 저장본 로드");
    assert_eq!(first_paragraph(&hwp), (edited_text, edited), "HWP 저장본");
}
