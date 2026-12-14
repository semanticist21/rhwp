//! 방사형 차트 — 값 격자는 범주 수만큼 꼭짓점을 갖는 다각형이고 범주 라벨이 그 둘레에 놓인다.
//!
//! 자리 값은 한컴 12.30 Mac Print(프레임 430×250px, 범주 3~12개 아홉 벌) 실측이다.

use super::cartesian_layout::{radial_scale, FRAME_PAD, TICK_GAP};
use super::*;

/// 범주 라벨 글줄과 꼭짓점 사이 간격.
const LABEL_GAP: f64 = FRAME_PAD * 0.65;
/// 옆 라벨의 글자와 꼭짓점 사이 간격.
const SIDE_GAP: f64 = TICK_GAP;

/// `height` 는 제목 예약 아래에서 프레임 안쪽 여백까지다. 제목 예약에는 세로 값축의 윗 숫자 반 줄이
/// 들어 있어, 위 범주 라벨은 그보다 눈금 간격만큼 올라간다.
pub(super) fn render_radar(
    svg: &mut String,
    chart: &OoxmlChart,
    px: f64,
    py: f64,
    pw: f64,
    ph: f64,
    measure: &dyn Fn(&str, f64, &str) -> f64,
) {
    let count = category_count(chart);
    if count == 0 {
        return;
    }
    let font = label_font_px(chart);
    let line = font * 1.2;
    let family = chart.text_font_family.as_deref().unwrap_or("sans-serif");
    let widest = chart
        .categories
        .iter()
        .map(|s| measure(s, font, family))
        .fold(0.0, f64::max);
    let (top, bottom) = (py - TICK_GAP, py + ph);
    let radius = ((bottom - top) / 2.0 - line - LABEL_GAP)
        .min(pw / 2.0 - widest - SIDE_GAP - FRAME_PAD * 0.6)
        .max(0.0);
    let (cx, cy) = (px + pw / 2.0, (top + bottom) / 2.0);
    let scale = radial_scale(chart, radius);
    let unit = |i: usize| {
        let angle = std::f64::consts::TAU * i as f64 / count as f64;
        (angle.sin(), -angle.cos())
    };
    let at = |i: usize, v: f64| {
        let r = radius * ((v - scale.min) / (scale.max - scale.min).max(1e-9)).clamp(0.0, 1.0);
        let (ux, uy) = unit(i);
        (cx + ux * r, cy + uy * r)
    };

    let value_axis = axis_at(chart, AxisPos::Left);
    let category_axis = axis_at(chart, AxisPos::Bottom);
    let steps = ((scale.max - scale.min) / scale.step).round().max(1.0) as usize;
    let value = |k: usize| scale.min + scale.step * k as f64;
    if value_axis.major_gridlines {
        for k in 1..=steps {
            let ring: Vec<_> = (0..count).map(|i| at(i, value(k))).collect();
            svg.push_str(&format!(
                "<path class=\"hwp-chart-radar-grid\" d=\"{} Z\" fill=\"none\" {}/>\n",
                polyline_path(&ring),
                line_attr(value_axis.grid_line, hancom_default::GRID_STYLE)
            ));
        }
    }
    let spokes: String = (0..count)
        .map(|i| {
            let (x, y) = at(i, scale.max);
            format!(
                "<line class=\"hwp-chart-axis\" x1=\"{cx:.2}\" y1=\"{cy:.2}\" x2=\"{x:.2}\" y2=\"{y:.2}\" {}/>\n",
                line_attr(value_axis.line, hancom_default::GRID_STYLE)
            )
        })
        .collect();
    // 채운 방사형은 면이 격자를 가리고 축선은 면 위로 보인다.
    let filled = chart.radar_style == RadarStyle::Filled;
    if !filled && !value_axis.deleted {
        svg.push_str(&spokes);
    }
    for (si, ser) in chart.series.iter().enumerate() {
        let color = series_color(ser, si);
        let points: Vec<_> = (0..count)
            .map(|i| at(i, ser.values.get(i).copied().unwrap_or(0.0)))
            .collect();
        let paint = if filled {
            format!(
                "fill=\"{color}\" {}",
                line_attr(ser.shape_line, "stroke=\"none\"")
            )
        } else if ser.line_none {
            "fill=\"none\" stroke=\"none\"".to_string()
        } else {
            format!(
                "fill=\"none\" stroke=\"{color}\" stroke-width=\"{:.2}\" stroke-linejoin=\"round\"",
                series_line_px(ser)
            )
        };
        svg.push_str(&format!(
            "<path class=\"hwp-chart-radar\" d=\"{} Z\" {paint}/>\n",
            polyline_path(&points)
        ));
        let marker = series_marker(ser, si).filter(|_| chart.radar_style == RadarStyle::Marker);
        if let Some(marker) = marker {
            for &(x, y) in &points {
                push_line_marker(svg, marker, x, y, &color);
            }
        }
    }
    if filled && !value_axis.deleted {
        svg.push_str(&spokes);
    }

    let mut text = |x: f64, y: f64, anchor: &str, label: &str| {
        svg.push_str(&format!(
            "<text x=\"{x:.2}\" y=\"{:.2}\" font-family=\"inherit\" font-size=\"{font:.2}\" fill=\"{}\" text-anchor=\"{anchor}\">{}</text>\n",
            y + font * 0.35,
            hancom_default::TEXT_COLOR,
            xml_escape(label)
        ));
    };
    if !value_axis.deleted {
        let code = value_axis
            .format_code
            .as_deref()
            .or_else(|| chart.series.first().and_then(|s| s.format_code.as_deref()));
        let decimal = (scale.step - scale.step.round()).abs() > 1e-9;
        for k in 0..=steps {
            let (_, y) = at(0, value(k));
            let label = format_grid_value(value(k), code, false, decimal);
            text(cx - FRAME_PAD * 1.2, y, "end", &label);
        }
    }
    if category_axis.deleted {
        return;
    }
    for (i, label) in chart.categories.iter().enumerate().take(count) {
        let (ux, uy) = unit(i);
        let (x, y) = at(i, scale.max);
        if ux.abs() < 1e-6 {
            text(x, y + uy * (LABEL_GAP + line / 2.0), "middle", label);
        } else {
            // 위쪽 절반은 꼭짓점 높이에, 아래쪽 절반은 꼭짓점 아래 한 줄에 놓는다.
            let y = if uy > 1e-6 { y + font * 0.94 } else { y };
            let (gap, anchor) = if ux > 0.0 {
                (SIDE_GAP, "start")
            } else {
                (-SIDE_GAP, "end")
            };
            text(x + gap, y, anchor, label);
        }
    }
}
