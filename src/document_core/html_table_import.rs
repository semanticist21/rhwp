//! HTML 표 파싱 + BorderFill 생성 + 이미지 파싱 관련 native 메서드

use super::helpers::*;
use crate::document_core::DocumentCore;
use crate::model::control::{Control, Equation};
use crate::model::paragraph::Paragraph;
use crate::model::shape::common_obj_offsets;

// 명시한 한 칸 치수는 유지하고, 병합 칸의 부족분만 미지정 칸부터 나눈다.
fn html_table_tracks(
    count: usize,
    dimensions: &[(usize, usize, Option<u32>)],
    default: u32,
) -> Result<Vec<u32>, crate::error::HwpError> {
    let invalid =
        || crate::error::HwpError::RenderError("표의 치수가 올바르지 않습니다".to_string());
    for &(start, span, _) in dimensions {
        if span == 0 || start.checked_add(span).is_none_or(|end| end > count) {
            return Err(invalid());
        }
    }
    let mut tracks = vec![0u32; count];
    let mut fixed = vec![false; count];
    let mut covered = vec![false; count];
    for &(start, span, dimension) in dimensions {
        if let Some(dimension) = dimension {
            covered[start..start + span].fill(true);
            if span == 1 {
                tracks[start] = tracks[start].max(dimension);
                fixed[start] = true;
            }
        }
    }
    for (track, covered) in tracks.iter_mut().zip(covered) {
        if !covered {
            *track = default;
        }
    }
    let mut spans: Vec<_> = dimensions
        .iter()
        .filter(|(_, span, dimension)| *span > 1 && dimension.is_some())
        .collect();
    spans.sort_by_key(|(start, span, _)| (*span, *start));
    for &&(start, span, dimension) in &spans {
        let minimum = u64::from(dimension.unwrap());
        let current: u64 = tracks[start..start + span]
            .iter()
            .map(|&h| u64::from(h))
            .sum();
        if current >= minimum {
            continue;
        }
        let mut flexible: Vec<_> = (start..start + span).filter(|&i| !fixed[i]).collect();
        if flexible.is_empty() {
            flexible.extend(start..start + span);
        }
        let remaining = minimum - current;
        let count = flexible.len() as u64;
        for (index, track) in flexible.into_iter().enumerate() {
            let previous = remaining * index as u64 / count;
            let next = remaining * (index as u64 + 1) / count;
            tracks[track] = tracks[track]
                .checked_add((next - previous) as u32)
                .ok_or_else(invalid)?;
        }
    }
    Ok(tracks)
}

// 미지정·잘못된 치수와 명시한 0을 구별한다. 큰 여백도 저장 범위까지 살려 공간 부족 검사를 유지한다.
fn html_margin_hu(value: &str) -> Option<i16> {
    let value = value.trim();
    let number = ["pt", "px", "cm", "mm", "in"]
        .iter()
        .find_map(|unit| value.strip_suffix(unit))
        .unwrap_or(value)
        .trim()
        .parse::<f64>()
        .ok()?;
    let hu = (parse_single_dimension_pt(value) * 100.0).round();
    (number.is_finite() && number >= 0.0 && hu.is_finite())
        .then_some(hu.min(f64::from(i16::MAX)) as i16)
}

fn html_dimension(pt: f64) -> Option<u32> {
    let hu = (pt * 100.0).round();
    (pt.is_finite() && pt > 0.0 && hu.is_finite() && hu <= f64::from(u32::MAX))
        .then_some((hu as u32).max(1))
}

fn html_percent(value: &str) -> Option<f64> {
    value.trim().strip_suffix('%')?.trim().parse().ok()
}

fn html_padding(css: &str, defaults: [i16; 4]) -> (crate::model::Padding, bool) {
    let mut values = defaults;
    let mut explicit = false;
    if let Some(value) = parse_css_value(css, "padding") {
        if let Some(parts) = value
            .split_whitespace()
            .map(html_margin_hu)
            .collect::<Option<Vec<_>>>()
        {
            let parsed = match parts.as_slice() {
                [all] => Some([*all; 4]),
                [vertical, horizontal] => Some([*horizontal, *horizontal, *vertical, *vertical]),
                [top, horizontal, bottom] => Some([*horizontal, *horizontal, *top, *bottom]),
                [top, right, bottom, left] => Some([*left, *right, *top, *bottom]),
                _ => None,
            };
            if let Some(parsed) = parsed {
                values = parsed;
                explicit = true;
            }
        }
    }
    for (index, name) in [
        "padding-left",
        "padding-right",
        "padding-top",
        "padding-bottom",
    ]
    .iter()
    .enumerate()
    {
        if let Some(value) = parse_css_value(css, name).and_then(|value| html_margin_hu(&value)) {
            values[index] = value;
            explicit = true;
        }
    }
    let [left, right, top, bottom] = values;
    (
        crate::model::Padding {
            left,
            right,
            top,
            bottom,
        },
        explicit,
    )
}

// 원문 메타데이터도 고정된 네 필드와 저장 타입 범위 안에서만 읽는다.
fn html_stored_padding(tag: &str, attribute: &str) -> Option<crate::model::Padding> {
    let value = extract_html_attr(tag, attribute)?;
    if value.len() > 27 {
        return None;
    }
    let values = value
        .split(',')
        .map(str::parse::<i16>)
        .collect::<Result<Vec<_>, _>>()
        .ok()?;
    let [left, right, top, bottom] = <[i16; 4]>::try_from(values).ok()?;
    Some(crate::model::Padding {
        left,
        right,
        top,
        bottom,
    })
}

fn html_stored_borders(tag: &str) -> Option<[crate::model::style::BorderLine; 4]> {
    let value = extract_html_attr(tag, "data-rhwp-borders")?;
    if value.len() > 67 {
        return None;
    }
    value
        .split(';')
        .map(|part| {
            let values = part
                .split(',')
                .map(str::parse::<u32>)
                .collect::<Result<Vec<_>, _>>()
                .ok()?;
            let [kind, width, color] = <[u32; 3]>::try_from(values).ok()?;
            if kind > 17 || width > 15 {
                return None;
            }
            Some(crate::model::style::BorderLine {
                line_type: u8_to_border_line_type(kind as u8),
                width: width as u8,
                color,
            })
        })
        .collect::<Option<Vec<_>>>()?
        .try_into()
        .ok()
}

/// 워드·엑셀이 만든 HTML인지. 한컴 2024는 `<html>`이 Office 이름 공간과 워드나 엑셀 이름 공간을 함께 적었을 때만
/// 그 앱의 표로 읽고, ProgId나 Generator 메타는 보지 않는다.
pub(crate) fn is_office_html(html: &str) -> bool {
    let Some((at, _)) = find_open_tag(html, 0, &["html"]) else {
        return false;
    };
    let tag = html[at..].split('>').next().unwrap_or("");
    let declares = |name: &str| tag.contains(&format!("urn:schemas-microsoft-com:office:{name}"));
    declares("office") && (declares("word") || declares("excel"))
}

impl DocumentCore {
    pub(crate) fn parse_table_html(
        &mut self,
        paragraphs: &mut Vec<Paragraph>,
        table_html: &str,
        width: u32,
    ) -> Result<(), crate::error::HwpError> {
        self.parse_table_html_at_depth(paragraphs, table_html, width, 0, None)
    }

    pub(crate) fn parse_table_html_at_depth(
        &mut self,
        paragraphs: &mut Vec<Paragraph>,
        table_html: &str,
        width: u32,
        depth: u32,
        parent_para_shape_id: Option<u16>,
    ) -> Result<(), crate::error::HwpError> {
        use crate::model::control::Control;
        use crate::model::table::{Cell, Table, TablePageBreak};

        let table_tag = &table_html[..table_html.find('>').map_or(0, |end| end + 1)];
        let exact_geometry =
            extract_html_attr(table_tag, "data-rhwp-geometry").as_deref() == Some("exact");
        let html_common = parse_html_common(table_tag)?;
        let floating = html_common
            .as_ref()
            .is_some_and(|common| !common.treat_as_char);
        // 앱에서 복사한 표는 원래 치수와 표시를 싣고 온다. 나머지는 웹 페이지·워드·엑셀에서 온 표다.
        let foreign = !exact_geometry && html_common.is_none();
        // 한컴 2024는 여백을 적지 않은 칸에 사방 1px(75)을 준다. 표의 cellpadding과 표에 적은 padding은 읽지 않는다.
        let cell_padding = |css: &str| {
            if foreign {
                (html_padding(css, [75; 4]).0, true)
            } else {
                html_padding(css, [141; 4])
            }
        };
        let common_outer = html_common
            .as_ref()
            .map(|common| parse_floating_outer_margin(table_tag, common.margin))
            .transpose()?;

        // --- 1. HTML 파싱: 행/셀 구조 추출 ---
        struct ParsedCell {
            col_span: u16,
            row_span: u16,
            width_pt: f64,
            width_percent: Option<f64>,
            height_pt: f64,
            padding: crate::model::Padding,
            apply_inner_margin: bool,
            border_widths_pt: [f64; 4], // left, right, top, bottom
            border_colors: [u32; 4],    // BGR
            border_styles: [u8; 4],     // 0=none, 1=solid, 2=dashed, 3=dotted, 4=double
            stored_borders: Option<[crate::model::style::BorderLine; 4]>,
            background_color: Option<u32>, // BGR
            content_html: String,
            is_header: bool,
            vertical_align: u8, // 0=top, 1=center, 2=bottom
        }

        let mut parsed_rows: Vec<Vec<ParsedCell>> = Vec::new();
        let mut declared_rows: Vec<(usize, usize, Option<u32>)> = Vec::new();
        // 치수는 CSS가 먼저이고, 없으면 속성(화소)이다. 백분율 높이는 읽지 않는다.
        let height_of = |tag: &str, css: &str| {
            let pt = parse_css_dimension_pt(css, "height");
            if pt > 0.0 || !foreign {
                pt
            } else {
                parse_html_attr_f64(tag, "height").map_or(0.0, |px| px * 0.75)
            }
        };
        let mut theads = Vec::new();
        if foreign {
            let mut from = 0;
            while let Some((at, _)) = find_open_tag(table_html, from, &["thead"]) {
                from = find_closing_tag(table_html, at, "thead");
                theads.push(at..from);
            }
        }

        // `<table border="1">` 은 CSS 없이도 칸마다 1px 실선을 그린다 (HTML 표 속성).
        // 칸의 `border` CSS 가 있으면 그 값이 이긴다.
        let attr_border_pt = match parse_html_attr_f64(table_html, "border") {
            Some(width) if width > 0.0 => 0.75,
            _ => 0.0,
        };

        let mut pos = 0;
        while let Some((tr_abs, _)) = find_open_tag(table_html, pos, &["tr"]) {
            let tr_end = find_closing_tag(table_html, tr_abs, "tr");
            let tr_inner = &table_html[tr_abs..tr_end.min(table_html.len())];
            let tr_tag = &tr_inner[..tr_inner.find('>').map_or(0, |end| end + 1)];
            if foreign {
                let css = parse_inline_style(tr_tag).to_lowercase();
                declared_rows.push((
                    parsed_rows.len(),
                    1,
                    html_dimension(height_of(tr_tag, &css)),
                ));
            }

            let mut row_cells: Vec<ParsedCell> = Vec::new();

            // <td>와 <th>를 출현 순서대로 처리
            let mut td_pos = 0;
            while let Some((cell_abs, tag_name)) = find_open_tag(tr_inner, td_pos, &["td", "th"]) {
                // <td ...> 태그에서 속성 추출
                if let Some(gt) = tr_inner[cell_abs..].find('>') {
                    let tag_str = &tr_inner[cell_abs..cell_abs + gt + 1];

                    // colspan / rowspan 파싱
                    let col_span = parse_html_attr_u16(tag_str, "colspan").unwrap_or(1).max(1);
                    let row_span = parse_html_attr_u16(tag_str, "rowspan").unwrap_or(1).max(1);

                    // 인라인 style 파싱
                    let css = parse_inline_style(tag_str);
                    let css_lower = css.to_lowercase();

                    // 크기 파싱
                    let width_pt = parse_css_dimension_pt(&css_lower, "width");
                    let width_percent = parse_css_value(&css_lower, "width")
                        .as_deref()
                        .or(html_attribute(tag_str, "width", false))
                        .and_then(html_percent)
                        .filter(|percent| foreign && *percent > 0.0);
                    let height_pt = height_of(tag_str, &css_lower);

                    // 패딩 파싱
                    let (mut padding, mut apply_inner_margin) = cell_padding(&css_lower);
                    if exact_geometry {
                        let stored = html_stored_padding(tag_str, "data-rhwp-cell-padding");
                        let flag = extract_html_attr(tag_str, "data-rhwp-inner-margin");
                        if let (Some(stored), Some(flag @ ("0" | "1"))) = (stored, flag.as_deref())
                        {
                            padding = stored;
                            apply_inner_margin = flag == "1";
                        }
                    }

                    // 테두리 파싱 (left, right, top, bottom)
                    let mut border_widths_pt = [attr_border_pt; 4];
                    let mut border_colors = [0u32; 4]; // black
                    let mut border_styles = [1u8; 4]; // solid default

                    // 축약형 border 먼저
                    if let Some(bval) = parse_css_value(&css_lower, "border") {
                        let (w, c, s) = parse_css_border_shorthand(&bval);
                        for i in 0..4 {
                            border_widths_pt[i] = w;
                            border_colors[i] = c;
                            border_styles[i] = s;
                        }
                    }
                    // 개별 방향 오버라이드
                    let sides = ["border-left", "border-right", "border-top", "border-bottom"];
                    for (i, side) in sides.iter().enumerate() {
                        if let Some(bval) = parse_css_value(&css_lower, side) {
                            let (w, c, s) = parse_css_border_shorthand(&bval);
                            border_widths_pt[i] = w;
                            border_colors[i] = c;
                            border_styles[i] = s;
                        }
                    }

                    // 배경색
                    let background_color = parse_css_value(&css_lower, "background-color")
                        .or_else(|| parse_css_value(&css_lower, "background"))
                        .and_then(|v| css_color_to_hwp_bgr(&v));

                    // 수직 정렬 (0=미지정, 1=center, 2=bottom, 3=명시적 top)
                    let vertical_align =
                        match parse_css_value(&css_lower, "vertical-align").as_deref() {
                            Some("middle") | Some("center") => 1u8,
                            Some("bottom") => 2u8,
                            Some("top") => 3u8, // 명시적 top
                            _ => 0u8,           // 미지정 → Center (HWP 기본)
                        };

                    // 셀 내용 HTML 추출 — 셀 안에 같은 태그 이름의 중첩 표(예:
                    // 우리 clipboard export 가 내보내는 중첩 <table>도 셀에
                    // <td>를 쓴다)가 있으면 얕은 find 는 안쪽 셀의 닫는 태그에서
                    // 먼저 멈춰 바깥 셀 내용을 잘라먹는다(#4413 왕복 검증 중
                    // 발견). <tr> 경계 탐색에 이미 쓰는 깊이 추적 헬퍼를 그대로
                    // 재사용해 같은 태그 이름의 중첩을 건너뛴다.
                    let content_start = cell_abs + gt + 1;
                    let close_tag = format!("</{}>", tag_name);
                    let cell_close = find_closing_tag(tr_inner, cell_abs, tag_name);
                    // 닫는 태그 없이 끊긴 칸은 끝까지가 글이다. 태그가 있을 때만 그 길이를 뺀다.
                    let body = &tr_inner[content_start..cell_close];
                    let content_html = body
                        .len()
                        .checked_sub(close_tag.len())
                        .filter(|&at| {
                            let tail = &body.as_bytes()[at..];
                            tail.eq_ignore_ascii_case(close_tag.as_bytes())
                                || tail.eq_ignore_ascii_case(b"</tr>")
                        })
                        .map_or(body, |at| &body[..at])
                        .to_string();

                    row_cells.push(ParsedCell {
                        col_span,
                        row_span,
                        width_pt,
                        width_percent,
                        height_pt,
                        padding,
                        apply_inner_margin,
                        border_widths_pt,
                        border_colors,
                        border_styles,
                        stored_borders: if exact_geometry {
                            html_stored_borders(tag_str)
                        } else {
                            None
                        },
                        background_color,
                        content_html,
                        is_header: tag_name == "th",
                        vertical_align,
                    });

                    td_pos = cell_close;
                } else {
                    break;
                }
            }

            // 제목 줄은 <thead>에 들었거나 모든 칸이 <th>인 줄이다. 줄 머리 칸만 <th>인 줄은 본문이다.
            if foreign {
                let header = theads.iter().any(|thead| thead.contains(&tr_abs))
                    || row_cells.iter().all(|cell| cell.is_header);
                for cell in &mut row_cells {
                    cell.is_header = header;
                }
            }
            // rowspan이 덮은 빈 행도 뒤 행의 주소를 차지한다.
            parsed_rows.push(row_cells);
            pos = tr_end;
        }

        if parsed_rows.iter().all(Vec::is_empty) {
            return Ok(());
        }
        // 본문 줄이 없으면 쪽마다 되풀이할 제목 줄도 없다.
        if foreign && parsed_rows.iter().flatten().all(|cell| cell.is_header) {
            for cell in parsed_rows.iter_mut().flatten() {
                cell.is_header = false;
            }
        }
        if html_common.is_some()
            && parsed_rows.iter().flatten().any(|cell| {
                [cell.width_pt, cell.height_pt].into_iter().any(|pt| {
                    !pt.is_finite() || pt < 0.0 || (pt * 100.0).round() > f64::from(i32::MAX)
                })
            })
        {
            return Err(crate::error::HwpError::RenderError(
                "표 셀의 치수가 너무 큽니다".into(),
            ));
        }

        // --- 2. 그리드 정규화: 실제 col 인덱스 계산 ---
        let invalid_grid =
            || crate::error::HwpError::RenderError("표의 행이나 열이 너무 많습니다".to_string());
        let row_count = u16::try_from(parsed_rows.len()).map_err(|_| invalid_grid())?;
        // 행×열 배열 대신 열마다 마지막 점유 행만 보관한다.
        let mut occupied_until: Vec<usize> = Vec::new();

        struct CellPos {
            row: u16,
            col: u16,
            col_span: u16,
            row_span: u16,
            parsed_row: usize,
            parsed_col: usize,
        }

        let mut cell_positions: Vec<CellPos> = Vec::new();
        let mut actual_col_count: u16 = 0;

        for (ri, row) in parsed_rows.iter().enumerate() {
            let mut col_cursor: usize = 0;
            for (ci, cell) in row.iter().enumerate() {
                // 브라우저처럼 마지막 행을 넘는 rowspan 은 자른다. 없는 행을 남기면 저장하지 못한다.
                let row_span = cell.row_span.min(row_count - ri as u16);
                let end_row = ri + usize::from(row_span);
                let end_col = loop {
                    let end = col_cursor + usize::from(cell.col_span);
                    u16::try_from(end).map_err(|_| invalid_grid())?;
                    if let Some(occupied) = (col_cursor..end)
                        .find(|&col| occupied_until.get(col).is_some_and(|&until| until > ri))
                    {
                        col_cursor = occupied + 1;
                    } else {
                        break end;
                    }
                };
                let col = col_cursor as u16;
                occupied_until.resize(occupied_until.len().max(end_col), 0);
                occupied_until[col_cursor..end_col].fill(end_row);

                cell_positions.push(CellPos {
                    row: ri as u16,
                    col,
                    col_span: cell.col_span,
                    row_span,
                    parsed_row: ri,
                    parsed_col: ci,
                });

                actual_col_count = actual_col_count.max(end_col as u16);
                col_cursor = end_col;
            }
        }

        let col_count = actual_col_count.max(1);
        if usize::from(row_count) * usize::from(col_count)
            > crate::model::table::MAX_TABLE_GRID_CELLS
        {
            return Err(invalid_grid());
        }

        // 칸이 모자란 자리는 한컴처럼 빈 칸으로 채운다. 빈 자리가 남은 HWPX 는 한컴 2024 가 열다가 꺼진다.
        // 격자가 크거나 적힌 행과 칸보다 훨씬 넓으면 이어진 자리를 한 칸으로 채워 칸 수가 불어나지 않게 한다.
        // 작은 표를 거듭 붙인 HTML 도 이 비례 안에 있다.
        let written = usize::from(row_count) + cell_positions.len();
        let single = usize::from(row_count) * usize::from(col_count) <= (written * 8).min(2000);
        // 큰 rowspan 사이의 자리는 행마다 따로 채워진다. 작은 HTML 이 칸 수십만 개로 불어나 멈추지 않게 막는다.
        let max_blanks = 2000 + written;
        let (blank_padding, blank_inner_margin) = cell_padding("");
        let mut covered_until = vec![0usize; usize::from(col_count)];
        let mut placed = 0;
        let placed_len = cell_positions.len();
        for ri in 0..usize::from(row_count) {
            while placed < placed_len && usize::from(cell_positions[placed].row) == ri {
                let cp = &cell_positions[placed];
                covered_until[usize::from(cp.col)..usize::from(cp.col + cp.col_span)]
                    .fill(ri + usize::from(cp.row_span));
                placed += 1;
            }
            let mut col = 0;
            while col < covered_until.len() {
                if covered_until[col] > ri {
                    col += 1;
                    continue;
                }
                let mut end = col + 1;
                while !single && end < covered_until.len() && covered_until[end] <= ri {
                    end += 1;
                }
                if cell_positions.len() - placed_len >= max_blanks {
                    return Err(invalid_grid());
                }
                let col_span = (end - col) as u16;
                cell_positions.push(CellPos {
                    row: ri as u16,
                    col: col as u16,
                    col_span,
                    row_span: 1,
                    parsed_row: ri,
                    parsed_col: parsed_rows[ri].len(),
                });
                parsed_rows[ri].push(ParsedCell {
                    col_span,
                    row_span: 1,
                    width_pt: 0.0,
                    width_percent: None,
                    height_pt: 0.0,
                    padding: blank_padding.clone(),
                    apply_inner_margin: blank_inner_margin,
                    border_widths_pt: [attr_border_pt; 4],
                    border_colors: [0; 4],
                    border_styles: [1; 4],
                    stored_borders: None,
                    background_color: None,
                    content_html: String::new(),
                    is_header: false,
                    vertical_align: 0,
                });
                col = end;
            }
        }

        // 표 문단은 바깥 문단 모양이 있으면 그것을, 없으면 기본 문단 모양(0)을 쓴다.
        // 그 여백만큼 표 폭을 줄인다.
        let table_para_shape_id = parent_para_shape_id.unwrap_or(0);

        // --- 3. 셀 크기 계산 ---
        // 한컴 2024·12.30은 다른 앱에서 온 표를 글상자·머리말·꼬리말에서도 문단에 띄우고 바깥 여백 0.5mm를 준다.
        // 앱에서 복사한 표(exact)는 아래에서 원래 배치와 여백을 되살리고, 배치를 싣지 않은 옛 사본은 글자처럼 둔다.
        let inline = self.html_tables_inline || !foreign;
        let outer_margin: i16 = if inline { 283 } else { 141 };
        let outer_width = common_outer
            .map(|margin| i64::from(margin.left.max(0)) + i64::from(margin.right.max(0)))
            .unwrap_or(0)
            .max(i64::from(outer_margin) * 2);
        // 저장값의 단위 비트(#7816 홀수=글자)는 해소된 문단 스타일이 이미 반영한다.
        // 가져오기가 방금 만든 문단 모양도 포함하도록 지금 문서로 해소한다.
        let paragraph_margin = self
            .resolve_render_styles()
            .para_styles
            .get(table_para_shape_id as usize)
            .map(|style| {
                i64::from(crate::renderer::px_to_hwpunit(
                    style.margin_left + style.margin_right + style.indent.max(0.0),
                    self.dpi,
                ))
            })
            .unwrap_or(0);
        // 떠 있는 표는 글줄 너비를 소비하지 않는다. 유효한 원문 배치 정보에만 적용한다.
        let available_width =
            if let Some(common) = html_common.as_ref().filter(|common| !common.treat_as_char) {
                let cells_width = parsed_rows
                    .iter()
                    .map(|row| {
                        row.iter()
                            .filter_map(|cell| {
                                let value = (cell.width_pt * 100.0).round();
                                (value.is_finite() && value > 0.0 && value <= f64::from(i32::MAX))
                                    .then_some(value as u64)
                            })
                            .sum::<u64>()
                    })
                    .max()
                    .unwrap_or(0)
                    .min(i32::MAX as u64) as u32;
                i64::from(width.max(common.width).max(cells_width))
            } else {
                width as i64 - paragraph_margin - outer_width
            };
        // 한컴 12.30은 남은 폭이 없어도 표를 거절하지 않는다. 열마다 최소 폭에서 시작해 내용 폭만큼 넓혀 본문 밖으로 넘긴다.
        let available_width = available_width.max(i64::from(col_count)) as u32;
        // 높이를 적지 않은 줄은 내용에 맞춘다(아래 reserve_content_heights).
        let default_row_height: u32 = if foreign { 282 } else { 1000 };

        let tag = &table_html[..table_html.find('>').map_or(0, |end| end + 1)];
        let css = parse_inline_style(tag).to_lowercase();
        // 일반 CSS는 최소 치수다. 원문 기하를 명시한 복사 조각만 셀별 저장 치수를 그대로 읽는다.
        // 한컴 2024는 width 속성을 화소(400 → 30000)나 본문 폭의 비율(50% → 21260)로 읽는다.
        let requested_width = match parse_css_value(&css, "width") {
            None if !exact_geometry => html_attribute(tag, "width", false)
                .and_then(html_percent)
                .map(|percent| f64::from(width) * percent / 100.0)
                .or_else(|| parse_html_attr_f64(tag, "width").map(|px| px * 75.0))
                .unwrap_or(0.0),
            value => value
                .as_deref()
                .and_then(html_percent)
                .map(|percent| available_width as f64 * percent / 100.0)
                .unwrap_or_else(|| parse_css_dimension_pt(&css, "width") * 100.0),
        };

        let dimension = html_dimension;
        // 병합 칸도 미지정 열의 기준 폭을 제공한다. 전체 병합 표에는 한 열짜리 셀이 없다.
        let widths: Vec<_> = cell_positions
            .iter()
            .map(|cp| {
                let pc = &parsed_rows[cp.parsed_row][cp.parsed_col];
                (
                    usize::from(cp.col),
                    usize::from(cp.col_span),
                    // 칸의 비율은 한컴 2024처럼 표 너비가 있을 때만 쓴다(본문 폭 표의 30% → 12756).
                    dimension(match pc.width_percent {
                        Some(percent) if requested_width > 0.0 => {
                            requested_width * percent / 10000.0
                        }
                        _ => pc.width_pt,
                    }),
                )
            })
            .collect();
        // 한컴 12.30은 폭을 준 열을 그대로 두고 폭이 없는 열을 내용 폭까지 줄인다(400pt+빈 열 → 40000+675).
        // 폭이 없는 열은 남은 폭만 나눠 갖고, 남은 폭이 없으면 아래 내용 폭 예약이 넓힌다.
        let declared_tracks = html_table_tracks(usize::from(col_count), &widths, 0)?;
        let open_tracks = declared_tracks.iter().filter(|&&width| width == 0).count() as u64;
        let rest = u64::from(available_width)
            .saturating_sub(declared_tracks.iter().map(|&width| u64::from(width)).sum());
        let default_col_width = (available_width / u32::from(col_count))
            .min(
                rest.checked_div(open_tracks)
                    .unwrap_or(u64::MAX)
                    .min(u64::from(u32::MAX)) as u32,
            )
            .max(1);
        let base_col_widths =
            html_table_tracks(usize::from(col_count), &widths, default_col_width)?;
        let mut col_widths = base_col_widths.clone();

        let total: u64 = col_widths.iter().map(|&width| u64::from(width)).sum();
        if total == 0 {
            return Err(crate::error::HwpError::RenderError(
                "표의 너비가 올바르지 않습니다".to_string(),
            ));
        }
        let declared_width = dimension(parse_css_dimension_pt(&css, "width"));
        // 클립보드의 원문 표시만으로 치수를 신뢰하지 않는다. rowspan 칸을 포함한 각 행이 선언 폭 안에 있어야 한다.
        let exact_width = if floating {
            true
        } else if exact_geometry {
            let mut row_widths = vec![0u64; usize::from(row_count)];
            // 채운 빈 칸은 원문에 없던 칸이라 선언 폭을 넘는지 볼 때 세지 않는다.
            for (cp, &(_, _, own_width)) in cell_positions.iter().zip(&widths).take(placed_len) {
                let cell_width = own_width.map_or_else(
                    || {
                        base_col_widths[usize::from(cp.col)..usize::from(cp.col + cp.col_span)]
                            .iter()
                            .map(|&width| u64::from(width))
                            .sum()
                    },
                    u64::from,
                );
                for row in cp.row..cp.row + cp.row_span {
                    row_widths[usize::from(row)] += cell_width;
                }
            }
            declared_width.is_some_and(|width| {
                row_widths
                    .into_iter()
                    .all(|row_width| row_width <= u64::from(width))
            })
        } else {
            false
        };

        let heights: Vec<_> = cell_positions
            .iter()
            .map(|cp| {
                let pc = &parsed_rows[cp.parsed_row][cp.parsed_col];
                (
                    usize::from(cp.row),
                    usize::from(cp.row_span),
                    dimension(pc.height_pt),
                )
            })
            .chain(declared_rows)
            .collect();
        let row_heights = html_table_tracks(usize::from(row_count), &heights, default_row_height)?;
        let computed_height: u64 = row_heights.iter().map(|&height| u64::from(height)).sum();
        // 표 전체 높이에는 셀 합보다 큰 원래 여유가 있을 수 있다. 셀 치수는 늘리지 않는다.
        let declared_height = dimension(height_of(tag, &css));
        let total_height = match (exact_geometry, declared_height) {
            (true, Some(height)) => height,
            _ => u32::try_from(computed_height)
                .map_err(|_| {
                    crate::error::HwpError::RenderError("표의 높이가 너무 큽니다".to_string())
                })?
                .max(declared_height.unwrap_or(0)),
        };

        // HTML <table> CSS에서 표 패딩 파싱
        let table_style =
            parse_inline_style(&table_html[..table_html.find('>').map_or(0, |end| end + 1)])
                .to_lowercase();
        let table_padding = if exact_geometry {
            html_stored_padding(table_tag, "data-rhwp-table-padding")
        } else {
            None
        }
        .unwrap_or_else(|| html_padding(&table_style, [510, 510, 141, 141]).0);
        // 한컴 2024는 cellspacing 속성만 칸 간격으로 읽고(6 → 450) CSS border-spacing과 border-collapse는
        // 버린다. 브라우저가 복사한 표마다 border-spacing이 실리므로, 이를 읽으면 테두리 없는 표에도 바깥 틀이 생긴다.
        let html_spacing = parse_html_attr_f64(table_tag, "cellspacing")
            .filter(|px| px.is_finite() && *px >= 0.0)
            .map_or(0, |px| (px * 75.0).round().min(f64::from(i16::MAX)) as i16);
        let cell_spacing = if exact_geometry {
            extract_html_attr(table_tag, "data-rhwp-cell-spacing")
                .and_then(|value| value.parse::<i16>().ok())
        } else {
            None
        }
        .unwrap_or(html_spacing);

        // --- 4. BorderFill 생성 및 Cell 구조체 조립 ---
        let mut cells: Vec<Cell> = Vec::new();
        let mut has_header_row = false;

        // 한컴은 cellspacing이 있는 HTML 표를 붙일 때도 표 크기에 간격을 넣어 적는다(간격 450인 2×2 표: 1050 → 2400).
        let column_gaps = u32::try_from(cell_spacing)
            .unwrap_or(0)
            .saturating_mul(u32::from(col_count) + 1);
        // 한컴 12.30은 선언한 표·셀 폭을 본문 폭으로 줄이지 않고 그대로 넘겨 붙인다(900pt → 90000).
        let target = if !floating && requested_width.is_finite() && requested_width > 0.0 {
            // 원문 치수를 실은 HTML의 너비에는 간격이 들어 있어 칸은 간격을 뺀 나머지를 나눠 갖는다. 다른 앱의 표는
            // 한컴 2024처럼 준 너비의 바깥에 간격을 더한다(폭 400, 간격 10 → 30000 + 750×3).
            let gaps = if exact_geometry { column_gaps } else { 0 };
            (requested_width.round().min(f64::from(u32::MAX)) as u64).saturating_sub(gaps.into())
        } else {
            total
        };
        let target = u32::try_from(target)
            .ok()
            .filter(|&width| width <= i32::MAX as u32)
            .ok_or_else(|| crate::error::HwpError::RenderError("표의 너비가 너무 큽니다".into()))?
            .max(u32::from(col_count));
        // 최종 폭으로 셀·저장 바이트·줄 폭을 함께 만들어 저장 후에도 같은 너비를 쓴다.
        if total != u64::from(target) {
            let mut consumed = 0;
            let mut assigned = 0;
            for width in &mut col_widths {
                consumed += u64::from(*width);
                let end = (u128::from(consumed) * u128::from(target - u32::from(col_count))
                    / u128::from(total)) as u64;
                *width = (end - assigned) as u32 + 1;
                assigned = end;
            }
        }

        for cp in &cell_positions {
            let pc = &parsed_rows[cp.parsed_row][cp.parsed_col];

            // 셀 폭/높이 (병합 고려)
            let mut cell_width: u32 = (cp.col..cp.col + cp.col_span)
                .map(|c| {
                    col_widths
                        .get(c as usize)
                        .copied()
                        .unwrap_or(default_col_width)
                })
                .sum();
            if exact_width {
                if let Some(own_width) = dimension(pc.width_pt) {
                    cell_width = own_width;
                }
            }
            let row_height: u64 = (cp.row..cp.row + cp.row_span)
                .map(|r| {
                    row_heights
                        .get(r as usize)
                        .copied()
                        .map(u64::from)
                        .unwrap_or(u64::from(default_row_height))
                })
                .sum();
            let cell_height = match dimension(pc.height_pt).filter(|_| exact_geometry) {
                Some(height) => height,
                None => u32::try_from(row_height).map_err(|_| {
                    crate::error::HwpError::RenderError("셀의 높이가 너무 큽니다".to_string())
                })?,
            };

            // BorderFill 생성/재사용
            let border_fill_id = self.create_border_fill_from_css(
                &pc.border_widths_pt,
                &pc.border_colors,
                &pc.border_styles,
                pc.background_color,
                pc.stored_borders,
            );

            // 패딩 (pt → HWPUNIT16, CSS 미지정 시 기본 1.4mm ≈ 397 HWPUNIT)
            let padding = pc.padding.clone();
            let axis = |own: i16, inherited: i16| {
                if pc.apply_inner_margin && own >= 0 {
                    own as u32
                } else {
                    inherited.max(0) as u32
                }
            };
            let horizontal_padding =
                axis(padding.left, table_padding.left) + axis(padding.right, table_padding.right);

            // 태그 밖 출력 공백만 있으면 빈 셀이다. 실제 문단 안 공백과
            // 그림·중첩 표는 평문 추출로 판단하지 않고 파싱 결과를 보존한다.
            let cell_paragraphs = if pc.content_html.trim().is_empty() {
                vec![Paragraph::new_empty()]
            } else {
                let parsed = self.parse_html_to_paragraphs_at_depth(
                    &pc.content_html,
                    depth + 1,
                    cell_width.saturating_sub(horizontal_padding),
                )?;
                if parsed.is_empty() {
                    vec![Paragraph::new_empty()]
                } else {
                    parsed
                }
            };

            // 셀 문단 보정: char_count_msb, char_count, raw_header_extra, line_segs
            let mut cell_paragraphs = cell_paragraphs;
            for cp_para in &mut cell_paragraphs {
                cp_para.char_count_msb = true; // 셀 문단은 항상 MSB 설정
                                               // char_count에 문단끝 마커(+1) 포함
                let text_chars = cp_para.text.chars().count() as u32;
                // 컨트롤(그림·중첩 표)은 확장 제어문자 8 코드유닛을 차지한다.
                // 그 자리를 빼먹으면 저장 때 컨트롤이 통째로 사라진다(셀 안 그림 실측).
                let control_units = cp_para.controls.len() as u32 * 8;
                cp_para.char_count = text_chars + control_units + 1;

                // [#4275] CSS 에서 만든 para_shape_id 를 보존한다. 종전에는 무조건 0 으로
                // 덮어 정렬·줄간격이 교차 문서 HTML 붙여넣기에서 사라졌다.

                // DIFF-2: char_shapes가 비어있으면 기본 CharShapeRef 추가
                // 모든 셀 문단은 최소 1개의 명시적 CharShapeRef를 가져야 함
                if cp_para.char_shapes.is_empty() {
                    let base_cs_id = if !self.document.doc_info.char_shapes.is_empty() {
                        0u32
                    } else {
                        0u32
                    };
                    cp_para
                        .char_shapes
                        .push(crate::model::paragraph::CharShapeRef {
                            start_pos: 0,
                            char_shape_id: base_cs_id,
                        });
                }

                // raw_header_extra에 instance_id = 0x80000000 설정
                if cp_para.raw_header_extra.len() >= 10 {
                    cp_para.raw_header_extra[6..10].copy_from_slice(&0x80000000u32.to_le_bytes());
                } else {
                    let mut rhe = vec![0u8; 10];
                    let n_cs = cp_para.char_shapes.len() as u16;
                    rhe[0..2].copy_from_slice(&n_cs.to_le_bytes());
                    // [2..4] n_range_tags = 0
                    let n_ls = cp_para.line_segs.len().max(1) as u16;
                    rhe[4..6].copy_from_slice(&n_ls.to_le_bytes());
                    rhe[6..10].copy_from_slice(&0x80000000u32.to_le_bytes());
                    cp_para.raw_header_extra = rhe;
                }

                // line_segs: 폰트 크기 기반 높이 계산
                let font_size = cp_para
                    .char_shapes
                    .first()
                    .and_then(|cs| {
                        self.document
                            .doc_info
                            .char_shapes
                            .get(cs.char_shape_id as usize)
                    })
                    .map(|cs| cs.base_size.max(400))
                    .unwrap_or(1000);
                let line_h = font_size;
                let text_h = font_size;
                let baseline = (font_size as f64 * 0.85) as i32;
                let spacing = (font_size as f64 * 0.6) as i32;
                // seg_width: 셀 폭에서 좌우 패딩을 뺀 텍스트 영역 폭
                let seg_w = cell_width.saturating_sub(horizontal_padding) as i32;
                // tag(flags): bit 17(first segment) + bit 18(last segment).
                let line_tag: u32 = crate::model::paragraph::LineSeg::TAG_SINGLE_SEGMENT_LINE;

                if cp_para.line_segs.is_empty() {
                    cp_para.line_segs.push(crate::model::paragraph::LineSeg {
                        text_start: 0,
                        line_height: line_h,
                        text_height: text_h,
                        baseline_distance: baseline,
                        line_spacing: spacing,
                        segment_width: seg_w,
                        tag: line_tag,
                        ..Default::default()
                    });
                } else {
                    for ls in &mut cp_para.line_segs {
                        if ls.line_height < font_size {
                            ls.line_height = line_h;
                            ls.text_height = text_h;
                            ls.baseline_distance = baseline;
                            ls.line_spacing = spacing;
                        }
                        if ls.segment_width == 0 {
                            ls.segment_width = seg_w;
                        }
                        if ls.tag == 0 {
                            ls.tag = line_tag;
                        }
                    }
                }
            }

            if pc.is_header {
                has_header_row = true;
            }

            // list_header_width_ref: is_header면 bit 2 설정
            let lh_width_ref: u16 = if pc.is_header { 0x04 } else { 0 };

            // vertical_align → VerticalAlign enum
            // CSS에서 지정하지 않으면 기본값 Center (정상 HWP 파일 패턴)
            let v_align = match pc.vertical_align {
                0 => crate::model::table::VerticalAlign::Center, // CSS 미지정 → Center (HWP 기본)
                1 => crate::model::table::VerticalAlign::Center,
                2 => crate::model::table::VerticalAlign::Bottom,
                3 => crate::model::table::VerticalAlign::Top, // 명시적 top
                _ => crate::model::table::VerticalAlign::Center,
            };

            // raw_list_extra: 13바이트 (첫 4바이트 = 셀 폭 u32, 나머지 0)
            // 정상 파일에서 raw_list_extra[0..4] = cell_width (u32)
            let mut raw_list_extra = vec![0u8; 13];
            raw_list_extra[0..4].copy_from_slice(&cell_width.to_le_bytes());

            let mut cell = Cell {
                col: cp.col,
                row: cp.row,
                col_span: cp.col_span,
                row_span: cp.row_span,
                width: cell_width,
                height: cell_height,
                padding,
                border_fill_id,
                paragraphs: cell_paragraphs,
                is_header: pc.is_header,
                list_header_width_ref: lh_width_ref,
                vertical_align: v_align,
                raw_list_extra,
                ..Default::default()
            };
            cell.set_apply_inner_margin(pc.apply_inner_margin);
            cells.push(cell);
        }

        // 너비를 적지 않은 표는 브라우저처럼 열을 내용에 맞추되 글이 놓일 폭을 넘기지 않고 줄을 바꾼다.
        // 한컴 2024도 내용에 맞추지만 긴 글을 한 줄로 두어 종이 밖으로 넘긴다.
        if foreign && requested_width.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
            let open: Vec<bool> = declared_tracks.iter().map(|&width| width == 0).collect();
            super::html_table_width::fit_open_columns(
                &cells,
                &mut col_widths,
                &open,
                u32::try_from(rest).unwrap_or(u32::MAX),
                &table_padding,
                &self.resolve_render_styles(),
                self.dpi,
            );
        }

        // 한 셀의 선호 폭보다 자식 표/줄 나눔 토큰이 넓으면 부모 열이 그 점유를
        // 예약한다. 1인치 바닥값으로 자식을 부풀리거나 paint에서 잘라내지 않는다.
        // 원문 치수를 실은 HTML은 그 치수를 그대로 쓴다.
        if !exact_geometry {
            super::html_table_width::reserve_content_widths(
                &mut cells,
                &mut col_widths,
                &table_padding,
                foreign,
                &self.resolve_render_styles(),
                self.dpi,
            );
        }

        // 행 우선 순서로 정렬
        cells.sort_by(|a, b| a.row.cmp(&b.row).then(a.col.cmp(&b.col)));

        // --- 5. Table 구조체 조립 ---
        let total_width = column_gaps.saturating_add(col_widths.iter().sum());

        // raw_ctrl_data: CommonObjAttr 전체 (attr 포함, parse_common_obj_attr 정합)
        // [0..4] attr, [4..8] vertical_offset, [8..12] horizontal_offset,
        // [12..16] width, [16..20] height, [20..24] z_order,
        // [24..26] margin.left, [26..28] margin.right,
        // [28..30] margin.top, [30..32] margin.bottom,
        // [32..36] instance_id, [36..38] desc_len(=0)
        let mut raw_ctrl_data = vec![0u8; 38]; // 32(base) + 2(desc_len) + 4(extra)
        raw_ctrl_data[common_obj_offsets::WIDTH].copy_from_slice(&total_width.to_le_bytes());
        raw_ctrl_data[common_obj_offsets::HEIGHT].copy_from_slice(&total_height.to_le_bytes());
        // 바깥 여백 (left, right, top, bottom)
        raw_ctrl_data[common_obj_offsets::MARGIN_LEFT].copy_from_slice(&outer_margin.to_le_bytes());
        raw_ctrl_data[common_obj_offsets::MARGIN_RIGHT]
            .copy_from_slice(&outer_margin.to_le_bytes());
        raw_ctrl_data[common_obj_offsets::MARGIN_TOP].copy_from_slice(&outer_margin.to_le_bytes());
        raw_ctrl_data[common_obj_offsets::MARGIN_BOTTOM]
            .copy_from_slice(&outer_margin.to_le_bytes());
        // [32..36] instance_id — 공용 할당기로 받은 고유 개체 id.
        //
        // [#7231] 종전에는 행·열 수와 셀 수·전체 폭·높이로 만든 해시를 썼다. 크기가 같은
        // 표끼리 같은 값이 나오고, `common.instance_id` 는 0 으로 남아 HWPX `<hp:tbl id>`
        // 가 `"0"` 이 됐다. `model/identity.rs` 의 주석이 그 함정을 적어 뒀다 —
        // *"dimensions, clock time and wrapping hashes cannot establish uniqueness"*.
        //
        // 이 함수는 HTML 하나에 표가 여러 개면 **반복 호출**되고, 만든 표는 아직
        // `self.document` 에 들어가지 않은 `paragraphs` 에 쌓인다. 그래서 문서의 사용
        // 집합에 이번 붙여넣기 분(`paragraph_ids`)까지 더해 예약한다.
        let instance_id: u32 = {
            let mut used = crate::model::identity::used_instance_ids(&self.document);
            used.extend(crate::model::identity::paragraph_ids(paragraphs));
            crate::model::identity::Allocator { used, next: 1 }
                .id()
                .unwrap_or(0)
        };
        raw_ctrl_data[common_obj_offsets::INSTANCE_ID].copy_from_slice(&instance_id.to_le_bytes());
        // [36..38] desc_len = 0

        // row_sizes: 각 행의 셀 수
        let row_sizes: Vec<i16> = (0..row_count)
            .map(|r| cells.iter().filter(|c| c.row == r).count() as i16)
            .collect();

        let table_border_fill_id = self.plain_table_border_fill_id();

        // raw_table_record_attr: 정상 파일 패턴 기반 (DIFF-5 수정)
        // bit 1: 셀 분리 금지 (항상 설정), bit 2: repeat_header
        // bit 26: 추가 레이아웃 속성
        // 정상 HWP 파일에서 모든 표는 bit 1 (셀 분리 금지) 이 항상 설정됨
        let tbl_rec_attr: u32 = 0x04000006; // bit 1(셀분리금지) + bit 2 + bit 26

        let mut table = Table {
            attr: 0,
            row_count,
            col_count,
            cell_spacing,
            padding: table_padding,
            row_sizes,
            border_fill_id: table_border_fill_id,
            zones: Vec::new(),
            cells,
            cell_grid: Vec::new(),
            // 쪽 경계에서 나눔(HWPX CELL). 표가 쪽보다 길어도 뒷줄이 다음 쪽으로 이어진다.
            page_break: if inline {
                TablePageBreak::None
            } else {
                TablePageBreak::RowBreak
            },
            repeat_header: !inline || has_header_row,
            caption: None,
            // 띄운 표는 세로 기준을 비워 두면 종이 위끝에 놓인다. 문단 기준을 적고, 아래에서 이 값으로 HWP 헤더
            // 비트를 만들어 두 형식이 같은 배치를 읽는다. 글자 취급 표는 종전 기준을 지킨다.
            common: crate::model::shape::CommonObjAttr {
                treat_as_char: inline,
                flow_with_text: !inline,
                numbering_type: crate::model::shape::ObjectNumberingType::Table,
                margin: crate::model::Padding {
                    left: outer_margin,
                    right: outer_margin,
                    top: outer_margin,
                    bottom: outer_margin,
                },
                text_wrap: crate::model::shape::TextWrap::TopAndBottom,
                vert_rel_to: if inline {
                    crate::model::shape::VertRelTo::Page
                } else {
                    crate::model::shape::VertRelTo::Para
                },
                horz_rel_to: crate::model::shape::HorzRelTo::Para,
                vert_align: crate::model::shape::VertAlign::Top,
                horz_align: crate::model::shape::HorzAlign::Left,
                width: total_width,
                height: total_height,
                // [#7231] IR 과 raw 가 같은 값을 갖는다 — HWPX 저장기는 이 필드를,
                // HWP5 쪽은 `raw_ctrl_data` 를 읽는다.
                instance_id,
                ..Default::default()
            },
            outer_margin_left: outer_margin,
            outer_margin_right: outer_margin,
            outer_margin_top: outer_margin,
            outer_margin_bottom: outer_margin,
            raw_ctrl_data,
            raw_ctrl_seal: None,
            raw_table_record_attr: tbl_rec_attr,
            raw_table_record_extra: vec![0u8; 2], // 표준 추가 2바이트
            layout_page_break_cache: Default::default(),
            loaded_frame: None,
            label: None,
        };
        // 새 표의 공개 배치 값과 HWP 헤더 비트를 맞춰 두 형식에서 같은 값을 읽는다.
        let flags = crate::serializer::control::pack_common_attr_bits(&table.common);
        table.attr = flags;
        table.common.attr = flags;
        table.raw_ctrl_data[common_obj_offsets::FLAGS].copy_from_slice(&flags.to_le_bytes());
        if let Some(mut common) = html_common {
            // 앱에서 복사한 표는 원래 배치와 쪽 나눔을 지킨다.
            (table.page_break, table.repeat_header) =
                html_page_break(table_tag).unwrap_or((TablePageBreak::None, has_header_row));
            common.ctrl_id = HTML_COMMON_CTRL_MARKER;
            if common.treat_as_char {
                common.width = total_width;
                common.height = total_height;
            }
            common.instance_id = instance_id;
            table.attr = common.attr;
            let margin = common_outer.unwrap_or(common.margin);
            table.outer_margin_left = margin.left;
            table.outer_margin_right = margin.right;
            table.outer_margin_top = margin.top;
            table.outer_margin_bottom = margin.bottom;
            // 원문 공통 속성에서 현재 직렬화기가 저장 헤더를 합성하게 한다.
            table.raw_ctrl_data.clear();
            table.raw_ctrl_seal = None;
            table.common = common;
        }
        table.rebuild_grid();
        // 저장할 때 지울, 셀이 없는 행은 붙일 때부터 두지 않아 화면과 저장한 표가 같다.
        table.remove_rows_without_cells(0..row_count);
        // 재조판의 공통 행 측정을 저장 크기로 확정한다. 중첩 표의 직접 paint와
        // 상위 표 측정이 같은 행 상자를 소비하도록 HWP/HWPX 크기도 함께 갱신한다.
        if !exact_geometry {
            // 선언한 줄은 그 높이가 최소다. 워드·엑셀의 나머지 줄은 칸 여백과 상관없이 글에 표 안쪽 여백(위아래 141)을 더한다.
            let office_rows: Vec<bool> = {
                let mut open = vec![foreign && self.html_office; usize::from(row_count)];
                for &(start, span, height) in &heights {
                    if height.is_some() {
                        open[start..start + span].fill(false);
                    }
                }
                open
            };
            super::html_table_width::reserve_content_heights(
                &mut table,
                &office_rows,
                declared_height.filter(|_| foreign).unwrap_or(0),
                &self.resolve_render_styles(),
                self.dpi,
            );
        }
        let total_height = table.common.height;

        // --- 6. Table Control을 포함하는 Paragraph 생성 ---
        // 제어문자는 text에 포함하지 않음 (serialize_para_text가 controls에서 생성)
        let default_char_shape_id = if !self.document.doc_info.char_shapes.is_empty() {
            0u32
        } else {
            self.document
                .doc_info
                .char_shapes
                .push(crate::model::style::CharShape::default());
            0
        };

        // raw_header_extra: [0..2] n_char_shapes, [2..4] n_range_tags, [4..6] n_line_segs, [6..10] instance_id
        // 정상 파일에서 표 문단의 instance_id = 0x80000000
        let mut table_raw_header_extra = vec![0u8; 10];
        table_raw_header_extra[0..2].copy_from_slice(&1u16.to_le_bytes()); // n_char_shapes=1
                                                                           // [2..4] n_range_tags=0, [4..6] n_line_segs는 실제 줄을 만들 때 설정한다.
                                                                           // [6..10] instance_id=0x80000000
        table_raw_header_extra[6..10].copy_from_slice(&0x80000000u32.to_le_bytes());

        let mut table_para = Paragraph {
            text: String::new(),
            char_count: 9, // 확장 제어문자(8 code units) + 문단끝(1 code unit)
            control_mask: 0x00000800, // DrawTableObject (bit 11)
            char_offsets: vec![],
            char_shapes: vec![crate::model::paragraph::CharShapeRef {
                start_pos: 0,
                char_shape_id: default_char_shape_id,
            }],
            line_segs: Vec::new(),
            // 표 문단은 style 없는 붙인 문단처럼 기본 문단 모양(0)을 쓴다. 다른 문단의 모양을
            // 빌리면(빈 문서의 1번은 왼쪽 여백 15pt 인 "본문") HTML 에 없는 여백만큼 표가 밀려
            // 본문 오른쪽 끝을 넘는다.
            para_shape_id: table_para_shape_id,
            style_id: 0,
            controls: vec![Control::Table(Box::new(table))],
            ctrl_data_records: vec![None],
            has_para_text: true,
            raw_header_extra: table_raw_header_extra,
            // 표 문단 자체의 MSB는 false (기존 HWP 문서 패턴)
            // FIX-1은 빈 문서 케이스에만 해당, 내용이 있는 문서에서는 false
            // 셀 내부 문단의 MSB는 true (셀 보정 코드에서 설정)
            char_count_msb: false,
            ..Default::default()
        };
        // 빈 블록 표는 글줄 대신 표 포맷 상자가 바깥 여백과 점유 끝을 소유한다.
        // 임시 글줄을 만들면 HWPX가 합성 줄을 생략한 뒤 서로 다른 배치 경로를 탄다.
        let Control::Table(table) = &table_para.controls[0] else {
            unreachable!()
        };
        if !crate::renderer::float_placement::reflow_empty_table_host(&table_para, table) {
            table_para.line_segs.push(crate::model::paragraph::LineSeg {
                text_start: 0,
                line_height: total_height.min(i32::MAX as u32) as i32,
                text_height: total_height.min(i32::MAX as u32) as i32,
                baseline_distance: (total_height as f64 * 0.85).min(i32::MAX as f64) as i32,
                line_spacing: 600,
                segment_width: total_width.min(i32::MAX as u32) as i32,
                // HTML에서 만든 호스트 줄은 원문 저장 사다리의 좌표 증거가 아니다.
                tag: crate::model::paragraph::LineSeg::TAG_SINGLE_SEGMENT_LINE
                    | crate::model::paragraph::LineSeg::TAG_IMPLEMENTATION_PROPERTY,
                ..Default::default()
            });
            table_para.raw_header_extra[4..6].copy_from_slice(&1u16.to_le_bytes());
        }

        paragraphs.push(table_para);
        Ok(())
    }

    /// CSS 테두리/배경 정보로 BorderFill을 생성하고 DocInfo에 등록한다.
    /// 동일한 BorderFill이 이미 있으면 기존 ID를 반환한다.
    pub(crate) fn create_border_fill_from_css(
        &mut self,
        border_widths_pt: &[f64; 4],
        border_colors: &[u32; 4],
        border_styles: &[u8; 4],
        background_color: Option<u32>,
        stored_borders: Option<[crate::model::style::BorderLine; 4]>,
    ) -> u16 {
        use crate::model::style::{
            BorderFill, BorderLine, BorderLineType, CenterLine, DiagonalLine, Fill, FillType,
            SolidFill,
        };

        let mut borders = [BorderLine::default(); 4];
        for i in 0..4 {
            if border_widths_pt[i] > 0.01 {
                borders[i] = BorderLine {
                    line_type: match border_styles[i] {
                        0 => BorderLineType::None,
                        1 => BorderLineType::Solid,
                        2 => BorderLineType::Dash,
                        3 => BorderLineType::Dot,
                        4 => BorderLineType::Double,
                        _ => BorderLineType::Solid,
                    },
                    width: css_border_width_to_hwp(border_widths_pt[i]),
                    color: border_colors[i],
                };
            } else {
                borders[i] = BorderLine {
                    line_type: BorderLineType::None,
                    width: 0,
                    color: 0,
                };
            }
        }
        if let Some(stored) = stored_borders {
            borders = stored;
        }

        let fill = if let Some(bg) = background_color {
            Fill {
                fill_type: FillType::Solid,
                solid: Some(SolidFill {
                    background_color: bg,
                    pattern_color: 0,
                    pattern_type: -1_i32, // 무늬 없음
                }),
                ..Default::default()
            }
        } else {
            Fill::default()
        };

        let bf = BorderFill {
            raw_data: None,
            attr: 0,
            borders,
            diagonal: DiagonalLine::default(),
            center_line: CenterLine::None,
            fill,
            three_d: false,
            break_cell_separate_line: false,
        };

        // 기존 BorderFill에서 동일한 항목 검색
        for (i, existing) in self.document.doc_info.border_fills.iter().enumerate() {
            if border_fills_equal(existing, &bf) {
                return (i + 1) as u16; // border_fill_id는 1-based
            }
        }

        // 새로 추가
        self.document.doc_info.border_fills.push(bf);
        self.document.doc_info.raw_stream_dirty = true;
        self.rebuild_resolved_styles();
        self.document.doc_info.border_fills.len() as u16
    }

    /// JSON에서 border/fill 속성을 파싱하여 BorderFill을 생성/재사용한다.
    /// 프론트엔드 글자 테두리/배경 대화상자에서 호출된다.
    pub(crate) fn create_border_fill_from_json(&mut self, json: &str) -> u16 {
        use crate::model::style::{
            BorderFill, BorderLine, CenterLine, DiagonalLine, Fill, FillType, SolidFill,
        };

        fn json_diag_bits(json: &str, key: &str) -> Option<u16> {
            json_i32(json, key)
                .map(|v| (v as u16) & 0x07)
                .or_else(|| json_bool(json, key).map(|v| if v { 0b010 } else { 0 }))
        }

        fn json_center_line(json: &str) -> Option<CenterLine> {
            json_str(json, "centerLine").map(|value| {
                let normalized = value.trim().to_ascii_uppercase();
                match normalized.as_str() {
                    "VERTICAL" | "HORIZONTAL_BAR" => CenterLine::Vertical,
                    "HORIZONTAL" | "VERTICAL_BAR" => CenterLine::Horizontal,
                    "CROSS" => CenterLine::Cross,
                    _ => CenterLine::None,
                }
            })
        }

        let mut bf = json_u32(json, "borderFillId")
            .and_then(|id| {
                if id == 0 {
                    None
                } else {
                    self.document
                        .doc_info
                        .border_fills
                        .get((id - 1) as usize)
                        .cloned()
                }
            })
            .unwrap_or(BorderFill {
                raw_data: None,
                attr: 0,
                borders: [BorderLine::default(); 4],
                diagonal: DiagonalLine::default(),
                center_line: CenterLine::None,
                fill: Fill::default(),
                three_d: false,
                break_cell_separate_line: false,
            });
        bf.raw_data = None;

        // 4방향 테두리 파싱
        let dir_keys = ["borderLeft", "borderRight", "borderTop", "borderBottom"];
        for (i, key) in dir_keys.iter().enumerate() {
            if let Some(obj_str) = json_object(json, key) {
                let type_val = json_u8(&obj_str, "type").unwrap_or(0);
                bf.borders[i].line_type = u8_to_border_line_type(type_val);
                bf.borders[i].width = json_u8(&obj_str, "width").unwrap_or(0);
                bf.borders[i].color = json_color(&obj_str, "color").unwrap_or(0);
            }
        }

        // 그러데이션·그림 채우기: 세부 값(`gradient…`·`imageBinDataId`)이 오면 새로 만든다. 종류만 오면
        // (조회한 값을 그대로 다시 쓰는 호출) 기준 정의의 채우기를 둔다.
        let created = match json_str(json, "fillType").as_deref() {
            Some("gradient") if json.contains("\"gradientType\"") => {
                use crate::model::style::GradientFill;
                let colors = vec![
                    json_color(json, "gradientStartColor").unwrap_or(0xFFFFFF),
                    json_color(json, "gradientEndColor").unwrap_or(0),
                ];
                let value = |key: &str, default: i32| json_i32(json, key).unwrap_or(default);
                Some(Fill {
                    fill_type: FillType::Gradient,
                    gradient: Some(GradientFill {
                        gradient_type: value("gradientType", 1).clamp(1, 4) as i16,
                        angle: value("gradientAngle", 0) as i16,
                        center_x: value("gradientCenterX", 0).clamp(0, 100) as i16,
                        center_y: value("gradientCenterY", 0).clamp(0, 100) as i16,
                        blur: value("gradientBlur", 0).clamp(0, 255) as i16,
                        step_center: value("gradientStepCenter", 50).clamp(0, 100) as u8,
                        positions: Vec::new(),
                        colors,
                    }),
                    ..Default::default()
                })
            }
            Some("image") => {
                crate::document_core::helpers::image_fill_from_json(json).map(|image| Fill {
                    fill_type: FillType::Image,
                    image: Some(image),
                    ..Default::default()
                })
            }
            _ => None,
        };
        // 조회한 값을 그대로 다시 쓰면(조회는 처음·끝 색과 대표 값만 알린다) 기존 채우기를 둔다.
        if let Some(fill) = created {
            let same = bf.fill.fill_type == fill.fill_type
                && crate::document_core::helpers::fill_detail_json(&bf.fill)
                    == crate::document_core::helpers::fill_detail_json(&fill);
            if !same {
                bf.fill = fill;
            }
        }
        if let Some(fill_type_str) = json_str(json, "fillType")
            .filter(|fill_type| !matches!(fill_type.as_str(), "gradient" | "image"))
        {
            bf.fill = if fill_type_str == "solid" {
                // 부분 편집은 기존 색상/무늬를 보존한다. 새 단색의 무늬 없음은 -1이며,
                // HWP에서 읽은 가로 무늬 0을 무늬 없음으로 바꾸면 안 된다 (#8733).
                let existing = bf.fill.solid;
                let bg = json_color(json, "fillColor")
                    .unwrap_or_else(|| existing.map_or(0xFFFFFF, |fill| fill.background_color));
                let pat_c = json_color(json, "patternColor")
                    .unwrap_or_else(|| existing.map_or(0, |fill| fill.pattern_color));
                let pat_t = json_i32(json, "patternType")
                    .unwrap_or_else(|| existing.map_or(-1, |fill| fill.pattern_type));
                Fill {
                    fill_type: FillType::Solid,
                    solid: Some(SolidFill {
                        background_color: bg,
                        pattern_color: pat_c,
                        pattern_type: pat_t,
                    }),
                    ..Default::default()
                }
            } else {
                Fill::default()
            };
        }

        let has_diagonal_json = json.contains("\"diagonalLine\"")
            || json.contains("\"diagonalSlash\"")
            || json.contains("\"diagonalBackSlash\"")
            || json.contains("\"diagonalWidth\"")
            || json.contains("\"diagonalColor\"")
            || json.contains("\"centerLine\"");
        if has_diagonal_json {
            let slash_bits_json = json_diag_bits(json, "diagonalSlash");
            let backslash_bits_json = json_diag_bits(json, "diagonalBackSlash");
            let center_line_json = json_center_line(json);
            let mut slash_bits = slash_bits_json.unwrap_or(((bf.attr >> 2) & 0x07) as u16);
            let mut backslash_bits = backslash_bits_json.unwrap_or(((bf.attr >> 5) & 0x07) as u16);
            let explicit_diagonal_bits = slash_bits_json.is_some() || backslash_bits_json.is_some();
            let previous_attr = bf.attr;
            let previous_center_line = bf.center_line;
            if let Some(center_line) = center_line_json {
                bf.center_line = center_line;
            }
            bf.diagonal.diagonal_type =
                json_u8(json, "diagonalLine").unwrap_or(bf.diagonal.diagonal_type);
            bf.diagonal.width = json_u8(json, "diagonalWidth").unwrap_or(bf.diagonal.width);
            bf.diagonal.color = json_color(json, "diagonalColor").unwrap_or(bf.diagonal.color);

            if bf.center_line != CenterLine::None
                && (center_line_json.is_some() || !explicit_diagonal_bits)
            {
                slash_bits = 0;
                backslash_bits = 0;
            } else if slash_bits != 0 || backslash_bits != 0 {
                bf.center_line = CenterLine::None;
            }

            // 모양이 그대로인(없던 것도 포함) 대각선은 꺾임(빗금 8, 반대 빗금 9와 예전 값 10)과 뒤집힘(11, 12) 비트를
            // 지킨다. 중심선도 같은 비트를 쓰므로 앞뒤 어느 쪽에 중심선이 있으면 다시 쓴다(#9955).
            let mut kept_shape_bits = 0;
            // 중심선 필드가 비어도 원본 속성의 비트 13이 중심선이면 8~12는 중심선 비트다.
            if previous_center_line == CenterLine::None
                && CenterLine::from_hwp_attr(previous_attr) == CenterLine::None
                && bf.center_line == CenterLine::None
            {
                if slash_bits == (previous_attr >> 2) & 0x07 {
                    kept_shape_bits |= previous_attr & ((1 << 8) | (1 << 11));
                }
                if backslash_bits == (previous_attr >> 5) & 0x07 {
                    kept_shape_bits |= previous_attr & ((1 << 9) | (1 << 10) | (1 << 12));
                }
            }
            bf.attr &= !((0x07 << 2)
                | (0x07 << 5)
                | (0x03 << 8)
                | (1 << 10)
                | (1 << 11)
                | (1 << 12)
                | (1 << 13));
            bf.attr |= (slash_bits & 0x07) << 2;
            bf.attr |= (backslash_bits & 0x07) << 5;
            bf.attr |= kept_shape_bits;
            bf.attr |= bf.center_line.hwp_attr_bits();
        }

        // 기존 BorderFill에서 동일한 항목 검색
        for (i, existing) in self.document.doc_info.border_fills.iter().enumerate() {
            if border_fills_equal(existing, &bf) {
                return (i + 1) as u16;
            }
        }

        // 새로 추가
        self.document.doc_info.border_fills.push(bf);
        self.document.doc_info.raw_stream_dirty = true;
        self.rebuild_resolved_styles();
        self.document.doc_info.border_fills.len() as u16
    }

    /// <img> 태그를 파싱하여 이미지 데이터를 문서에 추가한다.
    /// (base64 data URI만 지원)
    pub(crate) fn parse_img_html(&mut self, paragraphs: &mut Vec<Paragraph>, img_tag: &str) {
        let Some(src) = html_img_src(img_tag) else {
            return;
        };

        let Some(control) = self.html_image_control(img_tag, src) else {
            return;
        };
        let common = match &control {
            Control::Equation(eq) => &eq.common,
            Control::Picture(pic) => &pic.common,
            _ => return,
        };
        let (w_hu, h_hu) = (common.width, common.height);

        // 종전에는 본문 텍스트를 "[이미지]" 로 두고 Picture 컨트롤만 붙여
        // 저장·렌더 어느 쪽도 그림을 보지 못했다(HWPX 에 <hp:pic> 없음, 화면엔 글자 "[이미지]").
        // 표 문단(parse_table_html)과 같은 규약으로 만든다 —
        // 본문 없음 + 확장 제어문자 자리(char_count 9) + control_mask bit11 + 글자처럼 취급(인라인).
        let mut para = Paragraph::default();
        // 그림이 든 문단의 정렬(가운데 등)은 <img> 로 옮겨 실어 온다 —
        // 스튜디오가 문단 밖으로 올리면서 style 을 복사한다. 없으면 기본 문단서식.
        let img_style = extract_html_attr(img_tag, "style").unwrap_or_default();
        para.para_shape_id = if img_style.is_empty() {
            0
        } else {
            self.css_to_para_shape_id(&img_style)
        };
        para.text = String::new();
        para.char_count = 9; // 확장 제어문자(8 code units) + 문단끝(1)
        para.control_mask = 0x00000800;
        para.char_offsets = vec![];
        para.has_para_text = true;
        if self.document.doc_info.char_shapes.is_empty() {
            self.document
                .doc_info
                .char_shapes
                .push(crate::model::style::CharShape::default());
        }
        para.char_shapes = vec![crate::model::paragraph::CharShapeRef {
            start_pos: 0,
            char_shape_id: 0,
        }];
        para.line_segs = vec![crate::model::paragraph::LineSeg {
            text_start: 0,
            line_height: h_hu.min(i32::MAX as u32) as i32,
            text_height: h_hu.min(i32::MAX as u32) as i32,
            baseline_distance: (h_hu as f64 * 0.85).min(i32::MAX as f64) as i32,
            line_spacing: 600,
            segment_width: w_hu.min(i32::MAX as u32) as i32,
            tag: crate::model::paragraph::LineSeg::TAG_SINGLE_SEGMENT_LINE,
            ..Default::default()
        }];
        para.controls.push(control);
        para.ctrl_data_records = vec![None];

        paragraphs.push(para);
    }

    /// 앱이 수식 미리 보기를 넣은 그림은 수식으로 복원한다. 그림 파일에서 수식 코드를 읽지는 않는다.
    pub(crate) fn html_image_control(&mut self, tag: &str, src: &str) -> Option<Control> {
        let Some(value) = extract_html_attr(tag, "data-rhwp-equation") else {
            return self
                .html_data_img_picture(tag, src)
                .map(|picture| Control::Picture(Box::new(picture)));
        };
        use base64::Engine;
        if value.len() > MAX_HTML_COMMON_BYTES.div_ceil(3) * 4 {
            return None;
        }
        let mut common = parse_html_common(tag).ok()??;
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(value)
            .ok()?;
        let data: HtmlEquation = serde_json::from_slice(&bytes).ok()?;
        if data.font_size > i32::MAX as u32
            || [&data.script, &data.font_name, &data.version_info]
                .iter()
                .any(|text| text.encode_utf16().count() > u16::MAX as usize || text.contains('\0'))
        {
            return None;
        }
        common.ctrl_id = HTML_COMMON_CTRL_MARKER;
        Some(Control::Equation(Box::new(Equation {
            common,
            script: data.script,
            font_name: data.font_name,
            version_info: data.version_info,
            font_size: data.font_size,
            color: data.color,
            baseline: data.baseline,
            attr: data.attr,
            eqedit: data.eqedit,
            unknown: data.unknown,
            ..Equation::default()
        })))
    }

    /// `data:` URI `<img>` 를 글자처럼 취급하는 그림 컨트롤로 만든다.
    /// 그림 데이터는 문서에 등록한다. 디코드할 수 없으면 None.
    pub(crate) fn html_data_img_picture(
        &mut self,
        img_tag: &str,
        src: &str,
    ) -> Option<crate::model::image::Picture> {
        let decoded = decode_html_data_image(src)?;

        let extension = crate::renderer::image_resolver::import_image_extension(&decoded)?;
        let new_bin_id = self.register_embedded_bin_data(&decoded, extension);

        // width/height 추출
        let width = parse_html_attr_f64(img_tag, "width").unwrap_or(200.0);
        let height = parse_html_attr_f64(img_tag, "height").unwrap_or(150.0);

        // px → HWPUNIT
        // 상위 HTML 읽기가 메타데이터를 검증한 뒤에만 이 그림 생성 경로를 호출한다.
        let html_common = parse_html_common(img_tag).ok().flatten();
        let w_hu = html_common.as_ref().map_or_else(
            || crate::renderer::px_to_hwpunit(width, self.dpi) as u32,
            |common| common.width,
        );
        let h_hu = html_common.as_ref().map_or_else(
            || crate::renderer::px_to_hwpunit(height, self.dpi) as u32,
            |common| common.height,
        );

        // Picture 컨트롤 — insert_picture_native 와 같은 절대 크기 기준, 인라인(글자처럼 취급).
        let mut pic = crate::model::image::Picture::default();
        pic.image_attr.bin_data_id = new_bin_id;
        pic.common.ctrl_id = 0x67736F20; // 'gso '
        pic.common.attr = 0x01 | (4 << 15) | (2 << 18); // treat_as_char + 폭·높이 절대값
        pic.common.treat_as_char = true;
        pic.common.text_wrap = crate::model::shape::TextWrap::TopAndBottom;
        pic.common.width = w_hu;
        pic.common.height = h_hu;
        pic.common.vertical_offset = 0;
        pic.common.horizontal_offset = 0;
        pic.common.z_order = 1;
        // 한글이 내보낸 문서와 같은 배치 기준(문단 기준·글자처럼 취급·본문 흐름 따라감).
        pic.common.vert_rel_to = crate::model::shape::VertRelTo::Para;
        pic.common.horz_rel_to = crate::model::shape::HorzRelTo::Para;
        pic.common.flow_with_text = true;
        if let Some(mut common) = html_common {
            common.ctrl_id = HTML_COMMON_CTRL_MARKER;
            pic.common = common;
        }
        let (nat_w, nat_h) =
            image_pixel_size(&decoded).unwrap_or((width.max(1.0) as u32, height.max(1.0) as u32));
        let pic =
            crate::model::image::Picture::from_embedded_image(pic.common, new_bin_id, nat_w, nat_h);
        Some(pic)
    }
}

/// 실제 src 속성만 읽고 data-src나 설명 속 문자열은 건너뛴다.
pub(crate) fn html_img_src(img_tag: &str) -> Option<&str> {
    html_attribute(img_tag, "src", false)
}

fn decode_html_data_image(src: &str) -> Option<Vec<u8>> {
    let after_data = src.strip_prefix("data:")?;
    let base64_str = &after_data[after_data.find(',')? + 1..];
    let limit = crate::model::bin_data::MAX_BIN_DATA_BYTES;
    if base64_str.len() > limit.div_ceil(3) * 4 {
        return None;
    }
    use base64::Engine;
    let decoded = base64::engine::general_purpose::STANDARD
        .decode(base64_str)
        .ok()?;
    (!decoded.is_empty() && decoded.len() <= limit).then_some(decoded)
}

// 수식의 편집 가능한 값만 담는다. 문서 내부의 ID·원본 레코드·다른 문단은 받지 않는다.
#[derive(serde::Serialize, serde::Deserialize)]
struct HtmlEquation {
    script: String,
    font_name: String,
    version_info: String,
    font_size: u32,
    color: u32,
    baseline: i16,
    attr: u32,
    eqedit: u32,
    unknown: u16,
}

pub(crate) fn equation_html_attr(eq: &Equation) -> String {
    use base64::Engine;
    let data = HtmlEquation {
        script: eq.script.clone(),
        font_name: eq.font_name.clone(),
        version_info: eq.version_info.clone(),
        font_size: eq.font_size,
        color: eq.color,
        baseline: eq.baseline,
        attr: eq.attr,
        eqedit: eq.eqedit,
        unknown: eq.unknown,
    };
    let bytes = serde_json::to_vec(&data).expect("수식 내용을 JSON으로 기록한다");
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

const FLOATING_COMMON_ATTR: &str = "data-rhwp-common-v1";
const INLINE_COMMON_ATTR: &str = "data-rhwp-common-v2";
// 분리된 HTML 파싱 결과에서만 쓰고 문서에 넣기 전에 실제 개체 종류로 복원한다.
pub(crate) const HTML_COMMON_CTRL_MARKER: u32 = u32::MAX;
const MAX_HTML_COMMON_BYTES: usize = 1_048_576;

pub(super) fn invalid_html_common() -> crate::error::HwpError {
    crate::error::HwpError::RenderError("개체의 배치 정보가 올바르지 않습니다".into())
}

pub(crate) fn common_html_attr(common: &crate::model::shape::CommonObjAttr) -> String {
    let attribute = if common.treat_as_char {
        INLINE_COMMON_ATTR
    } else {
        FLOATING_COMMON_ATTR
    };
    use base64::Engine;
    let mut common = common.clone();
    // 개체 종류와 번호는 붙이는 문서가 정한다. 배치 값만 복사한다.
    common.ctrl_id = 0;
    common.instance_id = 0;
    let bytes = serde_json::to_vec(&common).expect("개체 배치 정보를 JSON으로 기록한다");
    format!(
        " {attribute}=\"{}\"",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    )
}

fn html_common_attribute(tag: &str) -> Result<Option<(&str, bool)>, crate::error::HwpError> {
    if !tag.to_ascii_lowercase().contains("data-rhwp-common-") {
        return Ok(None);
    }
    let mut rest = tag.trim_start_matches('<');
    let name_end = rest
        .find(|c: char| c.is_ascii_whitespace() || c == '>')
        .unwrap_or(rest.len());
    rest = &rest[name_end..];
    let mut found = None;
    loop {
        rest = rest.trim_start_matches(|c: char| c.is_ascii_whitespace());
        if rest.is_empty() || rest.starts_with('>') || rest.starts_with("/>") {
            return Ok(found);
        }
        let end = rest
            .find(|c: char| c.is_ascii_whitespace() || c == '=' || c == '>')
            .unwrap_or(rest.len());
        let name = &rest[..end];
        if name.is_empty() {
            return Err(invalid_html_common());
        }
        let metadata = name.to_ascii_lowercase().starts_with("data-rhwp-common-");
        let inline = name.eq_ignore_ascii_case(INLINE_COMMON_ATTR);
        if metadata
            && ((!inline && !name.eq_ignore_ascii_case(FLOATING_COMMON_ATTR)) || found.is_some())
        {
            return Err(invalid_html_common());
        }
        rest = rest[end..].trim_start_matches(|c: char| c.is_ascii_whitespace());
        if let Some(value) = rest.strip_prefix('=') {
            rest = value.trim_start_matches(|c: char| c.is_ascii_whitespace());
            let quote = rest.chars().next().filter(|c| matches!(c, '\'' | '"'));
            let value = if let Some(quote) = quote {
                rest = &rest[1..];
                let Some(end) = rest.find(quote) else {
                    return if metadata {
                        Err(invalid_html_common())
                    } else {
                        Ok(found)
                    };
                };
                let value = &rest[..end];
                rest = &rest[end + 1..];
                value
            } else {
                let end = rest
                    .find(|c: char| c.is_ascii_whitespace() || c == '>')
                    .unwrap_or(rest.len());
                let value = &rest[..end];
                rest = &rest[end..];
                value
            };
            if metadata {
                found = Some((value, inline));
            }
        } else if metadata {
            return Err(invalid_html_common());
        }
    }
}

pub(crate) fn parse_html_common(
    tag: &str,
) -> Result<Option<crate::model::shape::CommonObjAttr>, crate::error::HwpError> {
    let Some((encoded, inline)) = html_common_attribute(tag)? else {
        return Ok(None);
    };
    if encoded.len() > MAX_HTML_COMMON_BYTES.div_ceil(3) * 4 {
        return Err(invalid_html_common());
    }
    use base64::Engine;
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(encoded)
        .map_err(|_| invalid_html_common())?;
    if bytes.len() > MAX_HTML_COMMON_BYTES {
        return Err(invalid_html_common());
    }
    let common: crate::model::shape::CommonObjAttr =
        serde_json::from_slice(&bytes).map_err(|_| invalid_html_common())?;
    if common.treat_as_char != inline
        || common.ctrl_id != 0
        || common.instance_id != 0
        || common.width > i32::MAX as u32
        || common.height > i32::MAX as u32
        || common.description.encode_utf16().count() > u16::MAX as usize
        || matches!(
            common.height_criterion,
            crate::model::shape::SizeCriterion::Column | crate::model::shape::SizeCriterion::Para
        )
    {
        return Err(invalid_html_common());
    }
    Ok(Some(common))
}

pub(crate) fn validate_html_common(html: &str) -> Result<usize, crate::error::HwpError> {
    let mut metadata_count = 0;
    let mut rest = html;
    while let Some(start) = rest.find('<') {
        rest = &rest[start..];
        if rest.starts_with("<!--") {
            let Some(end) = rest.find("-->") else {
                break;
            };
            rest = &rest[end + 3..];
            continue;
        }
        let mut quote = None;
        let end = rest.char_indices().find_map(|(index, c)| {
            if quote == Some(c) {
                quote = None;
            } else if quote.is_none() && matches!(c, '\'' | '"') {
                quote = Some(c);
            } else if quote.is_none() && c == '>' {
                return Some(index);
            }
            None
        });
        let Some(end) = end else {
            // 닫히지 않은 배치 속성을 일반 그림으로 해석해 일부만 붙이지 않는다.
            if rest.to_ascii_lowercase().contains("data-rhwp-common-") {
                return Err(invalid_html_common());
            }
            break;
        };
        let tag = &rest[..=end];
        let lower = tag.to_ascii_lowercase();
        if opens_tag(&lower, "img") || opens_tag(&lower, "table") {
            if let Some(common) = parse_html_common(tag)? {
                if opens_tag(&lower, "table") {
                    parse_floating_outer_margin(tag, common.margin)?;
                } else {
                    html_img_src(tag)
                        .and_then(decode_html_data_image)
                        .ok_or_else(invalid_html_common)?;
                }
                metadata_count += 1;
            } else if extract_html_attr(tag, "data-rhwp-equation").is_some() {
                return Err(invalid_html_common());
            }
        }
        rest = &rest[end + 1..];
    }
    Ok(metadata_count)
}

fn parse_floating_outer_margin(
    tag: &str,
    fallback: crate::model::Padding,
) -> Result<crate::model::Padding, crate::error::HwpError> {
    let Some(value) = extract_html_attr(tag, "data-rhwp-outer-margin") else {
        return Ok(fallback);
    };
    let values: Vec<i16> = value
        .split(',')
        .map(str::parse)
        .collect::<Result<_, _>>()
        .map_err(|_| invalid_html_common())?;
    let [left, right, top, bottom] = values.as_slice() else {
        return Err(invalid_html_common());
    };
    Ok(crate::model::Padding {
        left: *left,
        right: *right,
        top: *top,
        bottom: *bottom,
    })
}

/// 복사한 표에 실은 쪽 나눔과 제목 줄 반복
pub(crate) fn page_break_html_attr(table: &crate::model::table::Table) -> String {
    use crate::model::table::TablePageBreak;
    format!(
        " data-rhwp-page-break=\"{},{}\"",
        match table.page_break {
            TablePageBreak::None => 0,
            TablePageBreak::CellBreak => 1,
            TablePageBreak::RowBreak => 2,
        },
        u8::from(table.repeat_header)
    )
}

fn html_page_break(tag: &str) -> Option<(crate::model::table::TablePageBreak, bool)> {
    use crate::model::table::TablePageBreak;
    let value = extract_html_attr(tag, "data-rhwp-page-break")?;
    let (page_break, repeat) = value.split_once(',')?;
    let page_break = match page_break {
        "0" => TablePageBreak::None,
        "1" => TablePageBreak::CellBreak,
        "2" => TablePageBreak::RowBreak,
        _ => return None,
    };
    Some((page_break, repeat == "1"))
}

/// 태그에서 속성 문자열을 그대로 뽑는다(따옴표 양쪽 지원).
pub(crate) fn extract_html_attr(tag: &str, attr: &str) -> Option<String> {
    html_quoted_attribute(tag, attr).map(str::to_owned)
}

/// PNG·JPEG·BMP·GIF 헤더에서 원본 픽셀 크기를 읽는다.
/// 그림 `crop`·`img_dim` 은 **원본 픽셀 좌표계**라서 표시 크기로 채우면 그림이 잘린다.
pub(crate) fn image_pixel_size(data: &[u8]) -> Option<(u32, u32)> {
    if data.len() > 24 && data[..8] == [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a] {
        let w = u32::from_be_bytes([data[16], data[17], data[18], data[19]]);
        let h = u32::from_be_bytes([data[20], data[21], data[22], data[23]]);
        return Some((w, h));
    }
    if data.len() > 26 && data[0] == b'B' && data[1] == b'M' {
        let w = i32::from_le_bytes([data[18], data[19], data[20], data[21]]).unsigned_abs();
        let h = i32::from_le_bytes([data[22], data[23], data[24], data[25]]).unsigned_abs();
        return Some((w, h));
    }
    if data.len() > 10 && &data[..3] == b"GIF" {
        let w = u16::from_le_bytes([data[6], data[7]]) as u32;
        let h = u16::from_le_bytes([data[8], data[9]]) as u32;
        return Some((w, h));
    }
    if data.len() > 4 && data[0] == 0xFF && data[1] == 0xD8 {
        let mut i = 2usize;
        while i + 9 < data.len() {
            if data[i] != 0xFF {
                i += 1;
                continue;
            }
            let marker = data[i + 1];
            let len = u16::from_be_bytes([data[i + 2], data[i + 3]]) as usize;
            if (0xC0..=0xCF).contains(&marker) && marker != 0xC4 && marker != 0xC8 && marker != 0xCC
            {
                let h = u16::from_be_bytes([data[i + 5], data[i + 6]]) as u32;
                let w = u16::from_be_bytes([data[i + 7], data[i + 8]]) as u32;
                return Some((w, h));
            }
            i += 2 + len;
        }
    }
    None
}

/// #4413: clipboard export가 셀 안 중첩 표를 `<table>`로 내보내도, import 쪽이 셀
/// 내용(`<td>...</td>`) 경계를 얕은(비-깊이추적) `find`로 잘라내면 안쪽 표에서
/// 잘못 멈춰 왕복이 깨진다. `<tr>` 경계 탐색에 이미 쓰는 `find_closing_tag` 깊이
/// 추적을 셀 경계에도 재사용해 중첩 `<td>`를 올바르게 건너뛰는지 검증한다.
#[cfg(test)]
mod nested_table_cell_boundary_tests {
    use crate::document_core::DocumentCore;
    use crate::model::control::Control;
    use crate::model::paragraph::Paragraph;

    /// red→green: 바깥 셀 안에 중첩 `<table>`이 있는 HTML을 파싱하면, 바깥 셀은
    /// "OUTER" 텍스트 문단과 중첩 `Control::Table`(안쪽 셀 텍스트 "INNER") 문단을
    /// 모두 포함해야 한다. 수정 전에는 셀 내용 추출이 안쪽 `</td>`에서 먼저 멈춰
    /// 바깥 셀 내용이 잘리고(중첩 표가 통째로 사라지거나 파싱이 깨졌다).
    #[test]
    fn nested_table_in_cell_round_trips_through_import() {
        let mut core = DocumentCore::new_empty();
        core.document
            .doc_info
            .char_shapes
            .push(crate::model::style::CharShape::default());
        core.document
            .doc_info
            .para_shapes
            .push(crate::model::style::ParaShape::default());
        core.document
            .doc_info
            .border_fills
            .push(crate::model::style::BorderFill::default());

        let html =
            r#"<table><tr><td>OUTER<table><tr><td>INNER</td></tr></table></td></tr></table>"#;
        let mut paragraphs: Vec<Paragraph> = Vec::new();
        core.parse_table_html(&mut paragraphs, html, 42520)
            .expect("table");

        assert_eq!(paragraphs.len(), 1, "표 문단 1개가 나와야 함");
        let outer_table = match &paragraphs[0].controls.first() {
            Some(Control::Table(t)) => t.as_ref(),
            other => panic!("Table 컨트롤이어야 함, 실제: {other:?}"),
        };
        assert_eq!(outer_table.cells.len(), 1, "바깥 표는 셀 1개");

        let outer_cell_paragraphs = &outer_table.cells[0].paragraphs;
        let has_outer_text = outer_cell_paragraphs
            .iter()
            .any(|p| p.text.contains("OUTER"));
        assert!(
            has_outer_text,
            "바깥 셀 텍스트 'OUTER'가 살아있어야 함. 실제 문단들: {outer_cell_paragraphs:?}"
        );

        let inner_table = outer_cell_paragraphs.iter().find_map(|p| {
            p.controls.iter().find_map(|c| match c {
                Control::Table(t) => Some(t.as_ref()),
                _ => None,
            })
        });
        let inner_table = inner_table.unwrap_or_else(|| {
            panic!(
                "바깥 셀 문단 중 하나에 중첩 Control::Table이 있어야 함. 실제 문단들: {outer_cell_paragraphs:?}"
            )
        });
        assert_eq!(inner_table.cells.len(), 1, "안쪽 표는 셀 1개");
        assert!(
            inner_table.cells[0]
                .paragraphs
                .iter()
                .any(|p| p.text.contains("INNER")),
            "안쪽 셀 텍스트 'INNER'가 살아있어야 함. 실제: {:?}",
            inner_table.cells[0].paragraphs
        );
    }
}
