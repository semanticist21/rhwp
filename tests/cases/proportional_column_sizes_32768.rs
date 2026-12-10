//! 관계형 — 비례 단 너비는 본문 폭을 합이 아닌 32768로 나눈 값에 비례한다.
//! 주석 갱신: 2026-12-10 13:02 KST (src/renderer/page_layout.rs 단위 테스트에서 옮김, 8e66fe0322)
//! 시각 측정: 해당 없음 — 단 영역 계산의 비례 관계만 견준다. 한컴 12.30 PDF에서 가로 A4 본문
//! 237mm에 첫 단 254mm로 나온 35000·2268·13000 배치가 근거다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::page::{ColumnDef, PageDef};
use rhwp::renderer::page_layout::PageLayoutInfo;

#[test]
fn proportional_column_sizes_divide_by_32768_like_hancom() {
    let page_def = PageDef {
        width: 59528,
        height: 84188,
        margin_left: 8504,
        margin_right: 8504,
        margin_top: 5669,
        margin_bottom: 4252,
        margin_header: 4252,
        margin_footer: 4252,
        margin_gutter: 0,
        ..Default::default()
    };
    let col_def = ColumnDef {
        column_count: 2,
        widths: vec![35000u16 as i16, 13000],
        gaps: vec![2268, 0],
        proportional_widths: true,
        ..Default::default()
    };
    let layout = PageLayoutInfo::from_page_def_default(&page_def, &col_def);
    let body = &layout.body_area;
    let [col1, col2] = layout.column_areas.as_slice() else {
        panic!("두 단");
    };
    let unit = body.width / 32768.0;
    assert!((col1.width - 35000.0 * unit).abs() < 0.01);
    assert!((col2.x - (body.x + 37268.0 * unit)).abs() < 0.01);
    assert!((col2.width - 13000.0 * unit).abs() < 0.01);
}
