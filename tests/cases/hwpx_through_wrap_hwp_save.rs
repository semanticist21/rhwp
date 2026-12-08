//! HWPX 의 통과(Through) 배치는 HWP5 에 값이 없어 한컴처럼 어울림으로 저장된다(#8282).
//! 통과 개체의 host 줄은 개체 상자 위에 놓이므로, 그 저장 줄을 지닌 어울림 개체는 흐름을
//! 예약하지 않아야 한다. 종전엔 개체 높이만큼 흐름을 예약해 issue2019 서식의 HWP 저장본을
//! 다시 열면 18쪽이 29쪽이 됐다(한컴 12.30은 HWPX·HWP 저장본 모두 18쪽).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::model::shape::TextWrap;
use rhwp::DocumentCore;
use std::path::PathBuf;

fn first_shape_wrap(core: &DocumentCore) -> Option<TextWrap> {
    core.document()
        .sections
        .iter()
        .flat_map(|section| &section.paragraphs)
        .flat_map(|para| &para.controls)
        .find_map(|control| match control {
            Control::Shape(shape) => Some(shape.common().text_wrap),
            _ => None,
        })
}

#[test]
fn through_wrap_hwp_save_reopens_with_the_same_pages() {
    let source = "samples/hwpx/issue2019_floating_form_74312.hwpx";
    let bytes =
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(source)).expect(source);
    let core = DocumentCore::from_bytes(&bytes).expect("문서 로드");
    assert_eq!(first_shape_wrap(&core), Some(TextWrap::Through));

    let hwp = DocumentCore::from_bytes(&core.export_hwp_native().expect("HWP 저장"))
        .expect("HWP 저장본 로드");
    assert_eq!(
        first_shape_wrap(&hwp),
        Some(TextWrap::Square),
        "한컴과 같은 저장값"
    );
    assert_eq!(hwp.page_count(), core.page_count(), "HWP 저장본 쪽 수");
}
