//! 관계형: 편집 화면과 HWP 다시 열기의 쪽 수가 같고, 넘친 문단과 뒤 합성 쪽 나눔 문단이 같은 쪽이다.
//! 주석 갱신: 2026-12-11 KST.
//! 시각 측정: 미측정. 독립 기준은 같은 편집 저장본을 한컴이 다시 흘린 쪽 수(합성 쪽 나눔을 모름)와,
//! 합성 쪽 나눔을 저장하지 않는 HWP 다시 열기 결과다.
//!
//! HWP3 파서는 저장 당시 자연 쪽 경계를 `column_type=Page` + `page_break_synthesized` 로 승격한다.
//! `hwp3-sample11.hwp` 34쪽은 바닥까지 찬 쪽이고 35쪽 첫 문단(1170)이 이런 합성 나눔이다.
//! 34쪽 위 글자처럼 취급 표(1133 문단)의 칸에 글을 넣어 표가 한 줄 자라면 34쪽 끝 문단(1169)이
//! 다음 쪽으로 넘친다. 합성 나눔을 그대로 두면 1169 하나만 든 쪽이 생겨, 화면이 합성 나눔을
//! 내보내지 않는 HWP 저장본을 다시 연 결과보다 한 쪽 많았다.

#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;

const SAMPLE: &str = "samples/hwp3-sample11.hwp";
/// 34쪽 위 글자처럼 취급 표의 host 문단.
const TABLE_HOST: usize = 1133;
/// 34쪽 끝 문단과 그 뒤 합성 쪽 나눔 문단.
const LAST_ON_PAGE: usize = 1169;
const SYNTH_BREAK: usize = 1170;

/// 문단이 처음 놓인 쪽(0부터).
fn page_of(doc: &DocumentCore, para: usize) -> Option<u32> {
    let needle = format!(" pi={para} ");
    (0..doc.page_count()).find(|&page| {
        doc.dump_page_items(Some(page))
            .lines()
            .any(|line| line.trim_start().starts_with("FullParagraph") && line.contains(&needle))
    })
}

#[test]
fn table_growth_overflow_joins_synthesized_hwp3_page_break() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(SAMPLE);
    let bytes = std::fs::read(path).expect("표본 읽기");
    let mut doc = DocumentCore::from_bytes(&bytes).expect("문서 로드");
    let para = &doc.document().sections[0].paragraphs[SYNTH_BREAK];
    assert!(
        para.page_break_synthesized,
        "전제: 1170 문단은 HWP3 자연 쪽 경계의 합성 나눔"
    );
    assert_ne!(
        page_of(&doc, LAST_ON_PAGE),
        page_of(&doc, SYNTH_BREAK),
        "전제: 편집 전에는 합성 나눔이 쪽 경계"
    );

    doc.insert_text_in_cell_native(0, TABLE_HOST, 0, 0, 0, 0, "무결성")
        .expect("칸 글 넣기");

    let overflowed = page_of(&doc, LAST_ON_PAGE);
    assert!(overflowed.is_some(), "넘친 문단이 쪽에 놓인다");
    assert_eq!(
        page_of(&doc, SYNTH_BREAK),
        overflowed,
        "넘친 문단 뒤 합성 나눔 문단은 같은 쪽에 잇는다"
    );
    let hwp = DocumentCore::from_bytes(&doc.export_hwp_native().unwrap()).unwrap();
    assert_eq!(
        doc.page_count(),
        hwp.page_count(),
        "편집 화면과 HWP 다시 열기의 쪽 수"
    );
}
