//! 계열이 일곱 이상인 차트의 기본 색 — 한컴 12.30 PDF 실측(2026-12-15 맥미니)과 견준다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;

/// 막대 차트에 계열 `count`개(항목 하나, 값은 모두 10)를 넣고 쪽 SVG를 준다.
fn page_with_series(count: usize) -> String {
    chart_page("column", count, &["가"])
}

/// `kind` 차트에 계열 `count`개(항목마다 값 10)를 넣고 쪽 SVG를 준다.
fn chart_page(kind: &str, count: usize, labels: &[&str]) -> String {
    let values = vec![r#""10""#; labels.len()].join(",");
    let series: Vec<String> = (1..=count)
        .map(|i| format!(r#"{{"name":"s{i}","values":[{values}]}}"#))
        .collect();
    // 계열 수를 바꾸므로 structure를 켠다.
    let data = format!(
        r#"{{"structure":true,"labels":{},"series":[{}]}}"#,
        serde_json::to_string(labels).unwrap(),
        series.join(",")
    );
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let result = core.insert_chart_native(0, 0, 0, kind, &data, "").unwrap();
    assert!(result.contains("\"ok\":true"), "{result}");
    core.render_page_svg_native(0).unwrap()
}

fn rgb(hex: &str) -> [i32; 3] {
    let v = u32::from_str_radix(hex, 16).unwrap();
    [
        (v >> 16) as i32 & 255,
        (v >> 8) as i32 & 255,
        v as i32 & 255,
    ]
}

/// SVG에 이 색과 채널마다 2 안쪽으로 같은 채움이 있는가.
fn has_fill(svg: &str, hex: &str) -> bool {
    let want = rgb(hex);
    svg.match_indices("fill=\"#").any(|(at, _)| {
        let got = &svg[at + 7..at + 13];
        got.chars().all(|c| c.is_ascii_hexdigit())
            && rgb(got).iter().zip(want).all(|(a, b)| (a - b).abs() <= 2)
    })
}

#[test]
fn seven_or_more_series_ramp_lightness_like_hancom() {
    // 한컴 12.30이 그린 계열 색(차례대로).
    let cases: [(usize, &[&str]); 3] = [
        (
            8,
            &[
                "2A4CA2", "D95100", "737373", "F2CC00", "34CB90", "9854B8", "496FD0", "FF7826",
            ],
        ),
        (
            13,
            &[
                "2A4CA2", "D45000", "6E6E6E", "E4C000", "30BB85", "8C48AC", "577AD3",
            ],
        ),
        (20, &["2A4CA2", "D95100", "FFE140", "C2CFEF", "FFD7BF"]),
    ];
    for (count, colors) in cases {
        let svg = page_with_series(count);
        for hex in colors {
            assert!(has_fill(&svg, hex), "계열 {count}개 차트에 #{hex}이 없다");
        }
    }
    // 여섯 개까지는 기본 색 그대로다.
    let svg = page_with_series(6);
    assert!(has_fill(&svg, "6183D7") && !has_fill(&svg, "2A4CA2"));
}

#[test]
fn many_series_pie_keeps_a_color_per_slice() {
    // 원형·도넛형은 계열이 일곱 이상이어도 조각마다 기본 색이다(계열 색 하나로 칠하지 않는다).
    for kind in ["pie", "doughnut"] {
        let svg = chart_page(kind, 7, &["가", "나", "다"]);
        for hex in ["6183D7", "FE813B", "B0B0B0"] {
            assert!(has_fill(&svg, hex), "{kind} 조각 #{hex}이 없다");
        }
    }
}
