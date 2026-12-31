//! HTML 표의 열은 자식 개체와 줄 나눔 토큰의 최소 점유 폭을 담는다.
//! 선호 폭이 작은 셀을 paint에서 숨기지 않고 import 단계의 공용 그리드를 넓힌다.

use crate::model::{
    control::Control,
    paragraph::Paragraph,
    table::{Cell, Table},
};
use crate::renderer::{
    composer::{self, BreakToken, ParagraphBox},
    hwpunit_to_px, px_to_hwpunit,
    style_resolver::ResolvedStyleSet,
};

/// 한컴이 높이를 적지 않은 워드·엑셀 줄의 글 위아래에 더하는 여백(141씩).
const OFFICE_ROW_PADDING: u32 = 282;

/// 문단의 가장 좁은 폭과 줄을 바꾸지 않았을 때의 폭.
fn paragraph_widths(
    para: &Paragraph,
    styles: &ResolvedStyleSet,
    dpi: f64,
    nested_floats: bool,
) -> (u32, u32) {
    let style = styles.para_styles.get(para.para_shape_id as usize);
    let chars: Vec<_> = para.text.chars().collect();
    // 재측정 규칙을 만들지 않고 현재 줄 나눔의 동일한 어절·글자 토큰을 소비한다.
    let tokens = composer::tokenize_paragraph(
        &chars,
        &para.char_offsets,
        &para.char_shapes,
        styles,
        style.map_or(0, |s| s.english_break_unit),
        style.map_or(0, |s| s.korean_break_unit),
    );
    let (mut word, mut line, mut longest) = (0.0_f64, 0.0_f64, 0.0_f64);
    for token in tokens {
        match token {
            BreakToken::Text { width, .. } => {
                word = word.max(width);
                line += width;
            }
            BreakToken::Space { width, .. } => line += width,
            BreakToken::Tab { max_font_size, .. } => line += max_font_size * 4.0,
            BreakToken::DiscretionaryHyphen { .. } => {}
            BreakToken::LineBreak { .. } => line = 0.0,
        }
        longest = longest.max(line);
    }
    let margins = style.map_or(0.0, |s| s.margin_left + s.margin_right + s.indent.max(0.0));
    let outer = |width: f64| px_to_hwpunit((width + margins).max(0.0), dpi).max(0) as u32;
    // HTML parser는 중첩 표를 독립 문단으로 만든다. 글과 다른 줄의 개체 폭은
    // 글 폭에 합산하지 않으며 부모 셀이 그 바깥 여백까지 담아야 한다.
    // 떠 있는 개체는 글줄 폭을 쓰지 않으므로 부모 열을 넓히지 않는다. 다른 앱에서 온 칸 속 표는 떠 있어도
    // 그 칸의 내용이라 칸이 담아야 한다.
    let object_width = para
        .controls
        .iter()
        .filter_map(|control| match control {
            Control::Table(table) if table.common.treat_as_char || nested_floats => Some(
                table
                    .get_column_widths()
                    .iter()
                    .copied()
                    .sum::<u32>()
                    .saturating_add(table.grid_cell_spacing_hu(table.col_count))
                    .saturating_add(table.outer_margin_left.max(0) as u32)
                    .saturating_add(table.outer_margin_right.max(0) as u32),
            ),
            Control::Picture(picture) if picture.common.treat_as_char => Some(
                picture
                    .common
                    .width
                    .saturating_add(picture.common.margin.left.max(0) as u32)
                    .saturating_add(picture.common.margin.right.max(0) as u32),
            ),
            _ => None,
        })
        .max()
        .unwrap_or(0);
    (
        outer(word).max(object_width),
        outer(longest).max(object_width),
    )
}

/// 너비를 적지 않은 열(`open`)을 내용에 맞춘다. 줄을 바꾸지 않은 폭이 `rest`에 들어가면 그 폭을, 넘치면 가장 좁은
/// 폭에서 시작해 브라우저의 자동 표처럼 남은 폭을 내용의 차이만큼 나눈다.
pub(super) fn fit_open_columns(
    cells: &[Cell],
    columns: &mut [u32],
    open: &[bool],
    rest: u32,
    table_padding: &crate::model::Padding,
    styles: &ResolvedStyleSet,
    dpi: f64,
) {
    let mut sizes: Vec<(u64, u64)> = vec![(0, 0); columns.len()];
    let mut ordered: Vec<&Cell> = cells.iter().collect();
    ordered.sort_by_key(|cell| cell.col_span);
    for cell in ordered {
        let effective = cell.effective_padding(table_padding);
        // 잰 폭의 반올림과 글꼴의 작은 차이로 마지막 글자가 다음 줄로 가지 않게 1px를 더한다.
        let padding = effective.left.max(0) as u64 + effective.right.max(0) as u64 + 75;
        let (minimum, natural) = cell
            .paragraphs
            .iter()
            .map(|para| paragraph_widths(para, styles, dpi, true))
            .fold((0, 0), |(a, b), (minimum, natural)| {
                (a.max(u64::from(minimum)), b.max(u64::from(natural)))
            });
        let span = usize::from(cell.col)..usize::from(cell.col + cell.col_span.max(1));
        let targets: Vec<usize> = span.clone().filter(|&column| open[column]).collect();
        let fixed: u64 = span
            .filter(|&column| !open[column])
            .map(|column| u64::from(columns[column]))
            .sum();
        let count = targets.len() as u64;
        let held = targets.iter().fold((fixed, fixed), |held, &column| {
            (held.0 + sizes[column].0, held.1 + sizes[column].1)
        });
        for column in targets {
            sizes[column].0 += (minimum + padding).saturating_sub(held.0).div_ceil(count);
            sizes[column].1 += (natural + padding).saturating_sub(held.1).div_ceil(count);
        }
    }
    let minimum: u64 = sizes.iter().map(|size| size.0).sum();
    let natural: u64 = sizes.iter().map(|size| size.1.max(size.0)).sum();
    let spare = u64::from(rest).saturating_sub(minimum);
    let wanted = natural - minimum;
    for ((column, &open), (low, high)) in columns.iter_mut().zip(open).zip(sizes) {
        if open {
            let grow = high.saturating_sub(low);
            let grow = if wanted <= spare {
                grow
            } else {
                grow * spare / wanted
            };
            *column = u32::try_from(low + grow).unwrap_or(u32::MAX).max(1);
        }
    }
}

pub(super) fn reserve_content_widths(
    cells: &mut [Cell],
    columns: &mut [u32],
    table_padding: &crate::model::Padding,
    nested_floats: bool,
    styles: &ResolvedStyleSet,
    dpi: f64,
) {
    // 자식 표는 재귀 import를 마친 상태다. 해당 폭을 아래에서 위로 부모 열에 예약한다.
    for cell in cells.iter() {
        let effective = cell.effective_padding(table_padding);
        let padding = effective.left.max(0) as u32 + effective.right.max(0) as u32;
        let required = cell
            .paragraphs
            .iter()
            .map(|para| paragraph_widths(para, styles, dpi, nested_floats).0)
            .max()
            .unwrap_or(0)
            .saturating_add(padding);
        let start = usize::from(cell.col);
        let end = start + usize::from(cell.col_span.max(1));
        let Some(span) = columns.get_mut(start..end) else {
            continue;
        };
        let deficit = required.saturating_sub(span.iter().sum());
        let count = span.len() as u32;
        for (index, width) in span.iter_mut().enumerate() {
            *width =
                width.saturating_add(deficit / count + u32::from((index as u32) < deficit % count));
        }
    }
    for cell in cells {
        let start = usize::from(cell.col);
        let end = start + usize::from(cell.col_span.max(1));
        let Some(span) = columns.get(start..end) else {
            continue;
        };
        let width = span.iter().sum();
        cell.width = width;
        if let Some(raw) = cell.raw_list_extra.get_mut(..4) {
            raw.copy_from_slice(&width.to_le_bytes());
        }
        let effective = cell.effective_padding(table_padding);
        let inner = composer::cell_inner_text_width(
            hwpunit_to_px(width.min(i32::MAX as u32) as i32, dpi),
            hwpunit_to_px(i32::from(effective.left), dpi),
            hwpunit_to_px(i32::from(effective.right), dpi),
            dpi,
        );
        for para in &mut cell.paragraphs {
            composer::reflow_line_segs(
                para,
                ParagraphBox::content_width_px(inner, dpi),
                styles,
                dpi,
            );
        }
    }
}

/// Import 결과는 저장 LineSeg를 재사용하기 전에 현재 내용의 행 높이를 확정한다.
/// `office_rows`는 높이를 적지 않은 워드·엑셀 줄이고, `minimum_total`은 표에 적은 높이다.
pub(super) fn reserve_content_heights(
    table: &mut Table,
    office_rows: &[bool],
    minimum_total: u32,
    styles: &ResolvedStyleSet,
    dpi: f64,
) {
    // CSS에서 읽은 셀 높이는 최소 높이다. 내용 측정으로 늘리되 원문 치수를 줄이지 않는다.
    let minimum_heights = table.get_row_heights();
    let measured = crate::renderer::height_measurer::HeightMeasurer::new(dpi)
        .with_session_edited(true)
        .measure_table(table, 0, 0, styles);
    // 투명 래퍼 측정은 자식 행을 돌려준다. 부모 셀의 한 행에는 전체 자식 높이를 넣는다.
    let rows = if crate::renderer::height_measurer::transparent_table_wrapper_child(table, styles)
        .is_some()
    {
        vec![
            crate::renderer::height_measurer::unwrapped_table_whole_height(
                table,
                measured.total_height,
                dpi,
                styles,
            ),
        ]
    } else {
        measured.row_heights
    };
    let mut heights: Vec<u32> = rows
        .iter()
        .enumerate()
        .map(|(row, height)| {
            let padding = table
                .cells
                .iter()
                .filter(|cell| usize::from(cell.row) == row && cell.row_span <= 1)
                .map(|cell| {
                    let padding = cell.effective_padding(&table.padding);
                    padding.top.max(0) as u32 + padding.bottom.max(0) as u32
                })
                .max()
                .filter(|_| office_rows.get(row) == Some(&true))
                .unwrap_or(OFFICE_ROW_PADDING);
            // 버리면 11pt 글의 줄이 1250이 아니라 1249가 된다.
            let content = (height * 7200.0 / dpi).round().max(0.0) as u32;
            (content + OFFICE_ROW_PADDING.saturating_sub(padding))
                .max(minimum_heights.get(row).copied().unwrap_or(0))
        })
        .collect();
    // 표에 적은 높이가 줄의 합보다 크면 남는 높이를 줄 높이에 비례해 나눈다.
    let content: u64 = heights.iter().map(|&height| u64::from(height)).sum();
    let target =
        u64::from(minimum_total.saturating_sub(table.grid_cell_spacing_hu(table.row_count)));
    if content > 0 && target > content {
        let (mut consumed, mut assigned) = (0, 0);
        for height in &mut heights {
            consumed += u64::from(*height);
            let end = consumed * target / content;
            *height = (end - assigned) as u32;
            assigned = end;
        }
    }
    for cell in &mut table.cells {
        let start = usize::from(cell.row);
        let end = start + usize::from(cell.row_span.max(1));
        if let Some(rows) = heights.get(start..end) {
            cell.height = rows.iter().sum();
        }
    }
    let gaps = table.grid_cell_spacing_hu(table.row_count);
    table.sync_ctrl_height(heights.iter().sum::<u32>().saturating_add(gaps));
}
