//! 관계형 회귀: '쪽 영역 안으로 제한'을 끈 문단 기준 칸 개체는 칸이 아니라 표를 둔 바깥 문단을 기준으로 놓인다.
//!
//! `flow-with-text.hwpx`(합성본)의 표 일곱 개는 오른쪽 칸에 제한을 켠 사각형과 끈 사각형(세로 오프셋 1000 HU,
//! 가로 오프셋 8000 HU, 마지막 표는 2000 HU)을 둔다. 한/글 12.30은 끈 사각형을 칸의 세로 정렬·감싸기와 관계없이
//! 표 바깥 여백 상자의 왼쪽 위에서 오프셋만큼 떨어진 자리에 그린다.
//! 주석 갱신: 2026-12-05 KST(+09:00).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use serde_json::Value;

/// 첫 쪽의 (표의 문단, 표 왼쪽 위, 그 칸 사각형들의 왼쪽 위) 목록.
fn tables(doc: &DocumentCore) -> Vec<((f64, f64), Vec<(f64, f64)>)> {
    let json = doc.get_page_control_layout_native(0).expect("배치");
    let layout: Value = serde_json::from_str(&json).expect("JSON");
    let controls = layout["controls"].as_array().expect("개체");
    let at = |control: &Value| {
        (
            control["x"].as_f64().expect("x"),
            control["y"].as_f64().expect("y"),
        )
    };
    let of = |kind: &'static str| controls.iter().filter(move |c| c["type"] == kind);
    of("table")
        .map(|table| {
            let shapes = of("shape").filter(|shape| shape["paraIdx"] == table["paraIdx"]);
            (at(table), shapes.map(at).collect())
        })
        .collect()
}

#[test]
fn an_unrestricted_cell_object_is_placed_from_the_paragraph_that_holds_the_table() {
    let doc = DocumentCore::from_bytes(include_bytes!(
        "../fixtures/cell_object_host_frame/flow-with-text.hwpx"
    ))
    .expect("견본");
    let reopened = |bytes: Vec<u8>| DocumentCore::from_bytes(&bytes).expect("다시 열기");
    let saved = [
        reopened(doc.export_hwp_native().expect("HWP 저장")),
        reopened(doc.export_hwpx_native().expect("HWPX 저장")),
    ];
    for doc in std::iter::once(&doc).chain(&saved) {
        let tables = tables(doc);
        assert_eq!(tables.len(), 7);
        for (index, (table, shapes)) in tables.iter().enumerate() {
            // 표 바깥 여백은 283 HU다.
            let from_host = |offset: (f64, f64)| {
                let want = (
                    table.0 + (offset.0 - 283.0) / 75.0,
                    table.1 + (offset.1 - 283.0) / 75.0,
                );
                shapes
                    .iter()
                    .any(|at| (at.0 - want.0).abs() < 0.3 && (at.1 - want.1).abs() < 0.3)
            };
            let host_x = if index == 6 { 2000.0 } else { 8000.0 };
            // 여섯째 표에는 제한을 켠 사각형만 있다.
            assert_eq!(
                from_host((host_x, 1000.0)),
                index != 5,
                "표 {index}: {table:?} {shapes:?}"
            );
            // 제한을 켠 사각형은 오른쪽 칸(왼쪽 칸 너비 15000 HU) 안에 남는다.
            assert_eq!(
                shapes.iter().any(|at| at.0 > table.0 + 200.0),
                index != 6,
                "표 {index}: {table:?} {shapes:?}"
            );
        }
    }
}
