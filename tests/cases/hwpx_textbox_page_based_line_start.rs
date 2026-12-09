//! 글상자 안 저장 줄의 시작(cs)과 폭(sw)이 상자 폭을 넘으면 그 상자의 줄 프레임이 아니다.
//! issue2019 서식은 글상자 줄 cs에 용지 기준 x(9335HU = 32.9mm)를 적어, 상자 x에 cs를 또 더하면
//! 글이 오른쪽으로 두 배 밀리고 오른쪽 단 글상자의 글은 용지 밖으로 나갔다. 한컴 12.30 PDF는
//! 같은 줄을 32.9mm(상자 왼끝)에 쓰고, cs를 0으로 바꿔도 같은 자리에 쓴다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::DocumentCore;
use std::path::PathBuf;

fn glyph_x(svg: &str) -> Vec<(f64, String)> {
    let doc = roxmltree::Document::parse(svg).expect("SVG XML");
    doc.descendants()
        .filter(|n| n.has_tag_name("text"))
        .filter_map(|n| {
            let text = n.text()?.trim();
            if text.is_empty() {
                return None;
            }
            Some((n.attribute("x")?.parse().ok()?, text.to_string()))
        })
        .collect()
}

#[test]
fn textbox_lines_ignore_page_based_stored_starts() {
    let source = "samples/hwpx/issue2019_floating_form_74312.hwpx";
    let bytes =
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(source)).expect(source);
    let core = DocumentCore::from_bytes(&bytes).expect("문서 로드");
    let mm = |px: f64| px * 25.4 / 96.0;
    // 한컴 12쪽: '7. 의결권 있는 발행주식 총수'가 32.9mm, 오른쪽 단 '7. --- 발행주식 또는'도 용지 안.
    let glyphs = glyph_x(&core.render_page_svg_native(11).expect("SVG"));
    let (x, _) = glyphs
        .iter()
        .find(|(_, t)| t == "의")
        .expect("'의결권'의 첫 글자");
    let seven = glyphs
        .iter()
        .filter(|(gx, t)| t == "7" && *gx < *x)
        .map(|(gx, _)| *gx)
        .fold(f64::NAN, f64::max);
    assert!(
        (mm(seven) - 32.9).abs() < 0.5,
        "한컴과 같은 줄 시작: {:.1}mm",
        mm(seven)
    );
    assert!(
        glyphs
            .iter()
            .filter(|(gx, t)| t == "7" && mm(*gx) > 105.0 && mm(*gx) < 209.9)
            .count()
            >= 1,
        "오른쪽 단의 '7.'도 용지 안에 그린다"
    );
}
