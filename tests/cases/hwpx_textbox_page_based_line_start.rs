//! issue2019 서식은 글상자 줄의 시작(cs)과 세로 위치(vpos)를 용지 기준 좌표로 적는다.
//! 상자 위치에 그 값을 또 더하면 글이 오른쪽·아래로 두 배 밀리고 오른쪽 단 글은 용지 밖으로
//! 나갔다. 한컴 12.30 PDF는 문단 여백(상자 왼끝)과 상자 위끝에서 쓴다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::DocumentCore;
use std::path::PathBuf;

/// (x mm, y mm, 글자)
fn glyphs(core: &DocumentCore, page: u32) -> Vec<(f64, f64, String)> {
    let svg = core.render_page_svg_native(page).expect("SVG");
    let doc = roxmltree::Document::parse(&svg).expect("SVG XML");
    let mm = |v: &str| v.parse::<f64>().ok().map(|px| px * 25.4 / 96.0);
    doc.descendants()
        .filter(|n| n.has_tag_name("text"))
        .filter_map(|n| {
            let text = n.text()?.trim();
            if text.is_empty() {
                return None;
            }
            Some((
                mm(n.attribute("x")?)?,
                mm(n.attribute("y")?)?,
                text.to_string(),
            ))
        })
        .collect()
}

/// `first` 바로 뒤에 같은 줄의 `next`가 오는 첫 글자 위치.
fn pair(glyphs: &[(f64, f64, String)], first: &str, next: &str) -> (f64, f64) {
    glyphs
        .iter()
        .filter(|(_, _, t)| t == first)
        .find(|(x, y, _)| {
            glyphs
                .iter()
                .filter(|(gx, gy, _)| (gy - y).abs() < 0.5 && gx > x)
                .min_by(|a, b| a.0.total_cmp(&b.0))
                .is_some_and(|(_, _, t)| t == next)
        })
        .map(|(x, y, _)| (*x, *y))
        .unwrap_or_else(|| panic!("'{first}{next}'"))
}

#[test]
fn textbox_lines_ignore_page_based_stored_positions() {
    let source = "samples/hwpx/issue2019_floating_form_74312.hwpx";
    let bytes =
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(source)).expect(source);
    let core = DocumentCore::from_bytes(&bytes).expect("문서 로드");

    // 12쪽: 상자보다 넓어지는 저장 시작. 한컴은 '7. 의결권'을 32.9mm에, 오른쪽 단도 용지 안에.
    let page12 = glyphs(&core, 11);
    let (x, _) = pair(&page12, "의", "결");
    assert!((x - 38.1).abs() < 1.5, "한컴과 같은 줄 시작: {x:.1}mm");
    assert!(
        page12
            .iter()
            .any(|(x, _, t)| t == "7" && *x > 105.0 && *x < 209.9),
        "오른쪽 단의 '7.'도 용지 안에 그린다"
    );

    // 13쪽: 상자가 쪽 8770HU에 있고 첫 줄 vpos도 8770. 한컴 첫 줄 기준선 35.2mm.
    let (x, y) = pair(&glyphs(&core, 12), "⑤", "제");
    assert!(
        (x - 32.9).abs() < 0.5 && (y - 35.2).abs() < 1.0,
        "13쪽 첫 줄: {x:.1}, {y:.1}mm"
    );

    // 15쪽: 상자 안에 드는 저장 시작(cs 9335 + sw 8326 < 상자 24085)도 한컴은 상자 왼끝에 쓴다.
    let (x, _) = pair(&glyphs(&core, 14), "년", "을");
    assert!((x - 32.9).abs() < 0.5, "'년을 말한다.' 줄 시작: {x:.1}mm");
}
