//! 고정형(쪽 수): 통짜 합성 줄 사다리 HWPX에서 글자 모양을 같은 값으로 다시 적용하거나 넣은 글을 지워도, 저장 후 다시 열어도 한컴과 같은 쪽 수를 지킨다.
//! 주석 갱신: 2026-12-11 KST. 기준 쪽 수는 독립 한컴 Print PDF `pdf/hwpx/hwpx-02-2022.pdf`의 5쪽이다.
//! 이 검사는 Visual Sweep 수치를 고정하지 않는다(미측정). 편집 전후 쪽 수만 본다.
//!
//! `samples/hwpx/hwpx-02.hwpx`는 문단마다 같은 튜플의 저장 줄 하나뿐인 생성기 사다리다(#5854). 편집한 문단은
//! 다시 짜여 줄이 여럿이 되는데, 그 한 문단 때문에 구역 전체를 실측 사다리로 읽으면 나머지 합성 줄의 작은 줄
//! 높이를 믿어 5쪽 문서가 6쪽이 됐다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;

fn sample() -> Vec<u8> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("samples/hwpx/hwpx-02.hwpx");
    std::fs::read(path).expect("표본을 읽는다")
}

fn reopened_pages(core: &DocumentCore) -> (u32, u32) {
    let hwpx = DocumentCore::from_bytes(&core.export_hwpx_native().expect("HWPX 저장"))
        .expect("HWPX 저장본을 연다");
    let hwp = DocumentCore::from_bytes(&core.export_hwp_native().expect("HWP 저장"))
        .expect("HWP 저장본을 연다");
    (hwpx.page_count(), hwp.page_count())
}

#[test]
fn same_char_shape_keeps_hancom_page_count() {
    let bytes = sample();
    assert_eq!(
        DocumentCore::from_bytes(&bytes).unwrap().page_count(),
        5,
        "한컴 Print는 5쪽이다"
    );
    for para in [0usize, 5, 90] {
        let mut core = DocumentCore::from_bytes(&bytes).unwrap();
        let paragraph = &core.document().sections[0].paragraphs[para];
        let id = paragraph
            .char_shapes
            .first()
            .map_or(0, |shape| shape.char_shape_id);
        let end = paragraph.text.chars().count().min(1);
        core.set_char_shape_id_native(0, para, 0, end, id)
            .expect("같은 글자 모양을 다시 적용한다");
        assert_eq!(
            core.page_count(),
            5,
            "문단 {para}: 바뀐 것 없는 서식 적용은 쪽 수를 바꾸지 않는다"
        );
        assert_eq!(
            reopened_pages(&core),
            (5, 5),
            "문단 {para}: 저장 후 다시 열어도 5쪽이다"
        );
    }
}

#[test]
fn typed_then_removed_text_keeps_hancom_page_count() {
    let mut core = DocumentCore::from_bytes(&sample()).unwrap();
    core.insert_text_native(0, 5, 0, "무결성")
        .expect("글을 넣는다");
    core.delete_text_native(0, 5, 0, 3)
        .expect("넣은 글을 지운다");
    assert_eq!(core.page_count(), 5, "넣은 글을 지우면 처음처럼 5쪽이다");
    assert_eq!(
        reopened_pages(&core),
        (5, 5),
        "되돌린 문서를 저장해 다시 열어도 5쪽이다"
    );
}
