//! 관계형: 영문 글꼴 표가 없는 HWPX의 영문 글꼴이 HWP 저장·재열기 뒤에도 같은지 견준다.
//! 주석 갱신: 2026-12-10 20:40 KST
//! 시각 측정 없음 — 화면 좌표·쪽수를 고정하지 않고 저장 전후 글자 속성의 언어별 글꼴만 견준다.
//! 입력: `samples/task2093/saved_single_line_spacing_after.hwpx` (글꼴 표가 HANGUL 하나뿐인 합성 저장본).
//! 영문 슬롯이 비면 HWPX는 한컴 Print가 쓰는 한컴바탕으로 그리지만(`missing_latin_default`),
//! HWP로 저장한 뒤에는 그 규칙이 없어 영문이 한글 글꼴(함초롬바탕)로 바뀌었다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::wasm_api::HwpDocument;
use serde_json::Value;

fn families(doc: &HwpDocument) -> Value {
    let props: Value = serde_json::from_str(&doc.get_char_properties_at(0, 0, 0).unwrap()).unwrap();
    props["fontFamilies"].clone()
}

#[test]
fn hwp_save_keeps_latin_font_of_hwpx_without_latin_table() {
    let bytes = std::fs::read("samples/task2093/saved_single_line_spacing_after.hwpx").unwrap();
    let source = HwpDocument::from_bytes(&bytes).unwrap();
    let expected = families(&source);
    assert_eq!(
        expected[1], "한컴바탕",
        "원본 영문 슬롯의 기본 글꼴: {expected}"
    );

    let hwp = HwpDocument::from_bytes(&source.export_hwp().unwrap()).unwrap();
    assert_eq!(families(&hwp), expected, "HWP 저장 뒤 언어별 글꼴");

    // HWPX 저장은 빈 표를 그대로 두고 컨테이너 규칙으로 같은 글꼴을 쓴다.
    let hwpx = HwpDocument::from_bytes(&source.export_hwpx().unwrap()).unwrap();
    assert_eq!(families(&hwpx), expected, "HWPX 저장 뒤 언어별 글꼴");
    assert_eq!(hwp.page_count(), source.page_count(), "HWP 저장 뒤 쪽 수");
}
