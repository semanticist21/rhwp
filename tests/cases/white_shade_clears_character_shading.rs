//! 음영 색을 흰색으로 적용하면 음영 없음으로 저장한다.
//!
//! 속성 JSON은 음영 없음을 `#ffffff`로 내준다. 복사한 글자 모양을 붙이거나 음영을 지우며 그 값을
//! 되돌려 적용할 때 흰색이 그대로 저장되면, 한/글 12.30은 문단·셀 배경 위 글자 뒤에 흰 상자를
//! 칠한다(2026-12-22 Mac 인쇄본: 그러데이션·그림 문단 배경에 모양을 붙인 문단).
use rhwp::document_core::DocumentCore;
use rhwp::model::color::NONE;

fn shade(core: &DocumentCore, offset: usize) -> u32 {
    let id = core.document().sections[0].paragraphs[0]
        .char_shape_id_at(offset)
        .expect("글자 모양");
    core.document().doc_info.char_shapes[id as usize].shade_color
}

#[test]
fn white_shade_is_saved_as_no_shade() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "음영 확인").unwrap();
    assert_eq!(shade(&core, 0), NONE, "새 문서의 글자는 음영이 없다");

    core.apply_char_format_native(0, 0, 0, 2, r##"{"shadeColor":"#ffff00"}"##)
        .unwrap();
    assert_eq!(shade(&core, 0), 0x0000_FFFF, "노란 음영은 그대로 둔다");

    core.apply_char_format_native(0, 0, 0, 2, r##"{"shadeColor":"#ffffff"}"##)
        .unwrap();
    assert_eq!(shade(&core, 0), NONE, "흰색 음영은 음영 없음이다");

    for (label, bytes) in [
        ("HWP", core.export_hwp_native().expect("HWP 저장")),
        ("HWPX", core.export_hwpx_native().expect("HWPX 저장")),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).expect("다시 열기");
        assert_eq!(shade(&reopened, 0), NONE, "{label} 저장본도 음영이 없다");
    }
}
