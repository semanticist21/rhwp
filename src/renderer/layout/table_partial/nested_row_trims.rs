//! 조각이 닫은 뒤 다음 조각으로 넘기는 중첩 표 끝 행의 줄인 몫과 병합 칸 컷.

use super::{block_cut_index, cell_cut_window, rowspan_block_range, start_cut_covers_cell};
use crate::model::{control::Control, paragraph::Paragraph, table::Table};
use crate::renderer::{
    float_placement::nested_table_is_overlay,
    hwpunit_to_px,
    layout::table_layout::NestedTableCut,
    layout::LayoutEngine,
    pagination::{NestedRowTrim, StraddleCellCarry},
    style_resolver::ResolvedStyleSet,
};

/// 바깥 표 조각의 컷.
#[derive(Clone, Copy)]
pub(crate) struct FragmentCut<'a> {
    pub(crate) start_row: usize,
    pub(crate) end_row: usize,
    pub(crate) start_cut: &'a [usize],
    pub(crate) start_cut_is_block: bool,
    pub(crate) end_cut: &'a [usize],
    pub(crate) is_block_split: bool,
}

/// 바깥 칸 컷이 지나는 중첩 표와 이번 조각이 가진 행 창.
struct NestedChildWindow<'a> {
    cell_index: usize,
    para_index: usize,
    child: &'a Table,
    /// 바깥 칸의 유닛 창.
    units: (usize, usize),
    /// 바깥 칸이 다음 조각으로 이어진다.
    continues: bool,
    rows: (usize, usize),
    /// 중첩 표 위끝에서 바깥 칸 안쪽 아래까지의 거리.
    frame_bottom: f64,
}

/// 문단의 하나뿐인 중첩 표. 표가 둘 이상이면 행 번호로 어느 표인지 가릴 수 없다.
fn child_table(para: &Paragraph) -> Option<&Table> {
    let mut tables = para.controls.iter().filter_map(|control| match control {
        Control::Table(child) => Some(child.as_ref()),
        _ => None,
    });
    tables.next().filter(|_| tables.next().is_none())
}

impl LayoutEngine {
    fn nested_child_windows<'a>(
        &self,
        table: &'a Table,
        cut: FragmentCut<'_>,
        cell_box: &dyn Fn(usize, usize) -> f64,
        wanted: fn(&Table) -> bool,
        styles: &ResolvedStyleSet,
    ) -> Vec<NestedChildWindow<'a>> {
        let wanted_child = |para: &'a Paragraph| child_table(para).filter(|child| wanted(child));
        let FragmentCut {
            start_row,
            end_row,
            start_cut,
            start_cut_is_block,
            end_cut,
            is_block_split,
        } = cut;
        let mut windows = Vec::new();
        if end_row <= start_row || (start_cut.is_empty() && end_cut.is_empty()) {
            return windows;
        }
        let split_start_block = (start_cut_is_block && !start_cut.is_empty())
            .then(|| rowspan_block_range(table, start_row));
        let split_end_block = (is_block_split && !end_cut.is_empty())
            .then(|| rowspan_block_range(table, end_row - 1));
        for (cell_index, cell) in table.cells.iter().enumerate() {
            if cell
                .paragraphs
                .iter()
                .all(|para| wanted_child(para).is_none())
            {
                continue;
            }
            let cell_row = usize::from(cell.row);
            let cell_end_row = cell_row + usize::from(cell.row_span.max(1));
            let ends_here = if is_block_split {
                split_end_block.is_some_and(|(s, e)| cell_row < e && cell_end_row > s)
            } else {
                !end_cut.is_empty() && cell.row_span == 1 && cell_row + 1 == end_row
            };
            let starts_here = start_cut_covers_cell(
                cell_row,
                cell_end_row,
                start_row,
                start_cut,
                start_cut_is_block,
                split_start_block,
            );
            if !ends_here && !starts_here {
                continue;
            }
            let units = self.cell_units(cell, table, styles);
            let (first, end) = cell_cut_window(
                table,
                cell,
                start_cut_is_block,
                is_block_split,
                starts_here,
                split_start_block,
                ends_here,
                split_end_block,
                start_cut,
                end_cut,
                Some(units.len()),
                start_row,
                end_row - 1,
            );
            if end <= first {
                continue;
            }
            for (para_index, para) in cell.paragraphs.iter().enumerate() {
                let Some(child) = wanted_child(para) else {
                    continue;
                };
                let Some(rows) = self
                    .nested_row_range_from_cut_units(cell, table, styles, first, end, para_index)
                else {
                    continue;
                };
                if nested_table_is_overlay(child) {
                    continue;
                }
                let lead: f64 = units[first..end]
                    .iter()
                    .take_while(|unit| unit.para_idx != para_index || unit.nested_row.is_none())
                    .map(|unit| unit.height)
                    .sum();
                let (_, _, pad_top, pad_bottom) =
                    self.resolve_stored_nested_cell_padding(cell, table, styles);
                let frame_bottom = cell_box(cell_row.max(start_row), cell_end_row.min(end_row))
                    - pad_top
                    - pad_bottom
                    - lead
                    - hwpunit_to_px(i32::from(child.outer_margin_top), self.dpi);
                windows.push(NestedChildWindow {
                    cell_index,
                    para_index,
                    child,
                    units: (first, end),
                    continues: end < units.len(),
                    rows,
                    frame_bottom,
                });
            }
        }
        windows
    }

    fn nested_child_row_heights(&self, child: &Table, styles: &ResolvedStyleSet) -> Vec<f64> {
        self.resolve_row_heights(
            child,
            usize::from(child.col_count),
            usize::from(child.row_count),
            None,
            styles,
            true,
        )
    }

    /// 수용한 조각의 컷에서 칸마다 중첩 표 행 창을 읽어 쪽 프레임이 줄인 몫을 낸다.
    ///
    /// `cell_box` 는 칸이 이번 조각에서 차지한 물리 상자 높이다. 배치와 같은
    /// [`LayoutEngine::nested_row_page_band`] 를 써서 예약과 그리기가 한 값을 본다.
    pub(crate) fn nested_row_trims_after_fragment(
        &self,
        table: &Table,
        cut: FragmentCut<'_>,
        cell_box: &dyn Fn(usize, usize) -> f64,
        incoming: &[NestedRowTrim],
        styles: &ResolvedStyleSet,
    ) -> Vec<NestedRowTrim> {
        if cut.end_cut.is_empty() {
            return Vec::new();
        }
        let mut trims = Vec::new();
        for window in self.nested_child_windows(table, cut, cell_box, |_| true, styles) {
            let (child, (row_lo, row_hi)) = (window.child, window.rows);
            if !window.continues || row_hi >= usize::from(child.row_count) {
                continue;
            }
            let band = self.nested_row_page_band(
                child,
                &self.nested_child_row_heights(child, styles),
                row_lo,
                row_hi,
                self.resolved_nested_header_height(child, row_lo, styles),
                Some(window.frame_bottom),
                Self::incoming_nested_row_trim(
                    incoming,
                    window.cell_index,
                    window.para_index,
                    row_lo,
                ),
                styles,
            );
            if band.trim > 0.0 {
                trims.push(NestedRowTrim {
                    cell_index: window.cell_index,
                    para_index: window.para_index,
                    child_row: row_hi - 1,
                    trim: band.trim,
                    spans: Vec::new(),
                });
            }
        }
        trims
    }

    /// 이번 조각의 중첩 표마다 쪽 경계에 걸친 병합 칸이 갖는 유닛 창.
    ///
    /// 앞 조각이 멈춘 유닛에서 시작하므로 병합 칸의 내용은 한 조각에만 놓인다. 조각마다 행
    /// 높이로 다시 어림하면 앞 조각의 끝과 다음 조각의 시작이 어긋나 내용을 두 번 그리거나
    /// 빠뜨린다. `page_box` 는 칸이 이번 쪽에서 쓸 수 있는 높이다.
    pub(crate) fn nested_span_cuts_in_fragment(
        &self,
        table: &Table,
        cut: FragmentCut<'_>,
        page_box: &dyn Fn(usize, usize) -> f64,
        incoming: &[NestedRowTrim],
        styles: &ResolvedStyleSet,
    ) -> Vec<NestedRowTrim> {
        let mut cuts = Vec::new();
        let has_span = |child: &Table| child.cells.iter().any(|cell| cell.row_span > 1);
        for window in self.nested_child_windows(table, cut, page_box, has_span, styles) {
            let (child, (row_lo, row_hi)) = (window.child, window.rows);
            let child_cut = self
                .nested_table_split_from_cut_units(
                    &table.cells[window.cell_index],
                    table,
                    styles,
                    window.units.0,
                    window.units.1,
                    window.para_index,
                )
                .and_then(|split| split.recursive_cut);
            let (start_cut, end_cut): (&[usize], &[usize]) = match &child_cut {
                // 블록 컷은 병합 칸의 유닛도 자기 자리에 적는다. 다음 조각이 행 경계에서 시작하면
                // 그 컷을 받지 못하므로 이어지는 병합 칸의 몫만 넘긴다.
                Some(cut) if cut.is_block_split || cut.start_cut_is_block => {
                    let spans = Self::block_cut_spans(child, cut, row_hi);
                    if !spans.is_empty() {
                        cuts.push(NestedRowTrim {
                            cell_index: window.cell_index,
                            para_index: window.para_index,
                            child_row: row_hi - 1,
                            trim: 0.0,
                            spans,
                        });
                    }
                    continue;
                }
                Some(cut) => (&cut.start_cut, &cut.end_cut),
                None => (&[], &[]),
            };
            let carried = incoming
                .iter()
                .find(|before| {
                    before.cell_index == window.cell_index
                        && before.para_index == window.para_index
                        && (before.child_row == row_lo || before.child_row + 1 == row_lo)
                        && !before.spans.is_empty()
                })
                .map(|before| {
                    Self::straddle_page_bands_after_fragment(
                        child,
                        &before.spans,
                        row_lo,
                        0.0,
                        false,
                    )
                })
                .unwrap_or_default();
            let rows = self.nested_child_row_heights(child, styles);
            let mut spans = self.accepted_straddle_fragment_units(
                child,
                &rows,
                row_lo,
                row_hi,
                start_cut,
                end_cut,
                row_lo > 0 || !start_cut.is_empty(),
                None,
                None,
                &[],
                &carried,
                styles,
            );
            // 이번 조각에서 시작하고 끝나는 병합 칸은 나뉘지 않는다.
            spans.retain(|span| {
                let cell = &child.cells[span.cell_index];
                let row = usize::from(cell.row);
                let end = row + usize::from(cell.row_span);
                row < row_lo
                    || (row == row_lo && !start_cut.is_empty())
                    || end > row_hi
                    || (end == row_hi && !end_cut.is_empty())
            });
            let spacing = hwpunit_to_px(i32::from(child.cell_spacing), self.dpi);
            // 조각 inset은 닫는 선의 자리다. 내용은 그 선이 아니라 칸 안쪽 아래까지 놓인다.
            let page_bottom = window.frame_bottom
                - hwpunit_to_px(i32::from(child.outer_margin_bottom), self.dpi)
                - self.resolved_nested_header_height(child, row_lo, styles);
            for span in &mut spans {
                // 중첩 표의 행 높이는 이 원장을 쓰지 않는다. 유닛 창만 넘긴다.
                span.accepted_physical_height = None;
                span.accepted_before_fragment = None;
                let cell = &child.cells[span.cell_index];
                let row = usize::from(cell.row);
                let Some((0, end)) = span.fragment_cut.filter(|_| row >= row_lo && row < row_hi)
                else {
                    continue;
                };
                let top: f64 = rows[row_lo..row]
                    .iter()
                    .map(|height| height + spacing)
                    .sum();
                if let Some(origin) = self
                    .page_origin_within(cell, child, styles, page_bottom - top)
                    .filter(|origin| end < *origin)
                {
                    span.fragment_cut = Some((0, origin));
                }
            }
            if !spans.is_empty() {
                cuts.push(NestedRowTrim {
                    cell_index: window.cell_index,
                    para_index: window.para_index,
                    child_row: row_hi - 1,
                    trim: 0.0,
                    spans,
                });
            }
        }
        cuts
    }

    /// 끝 블록 컷이 `row_hi` 아래로 이어지는 병합 칸에 준 유닛 창.
    fn block_cut_spans(
        child: &Table,
        cut: &NestedTableCut,
        row_hi: usize,
    ) -> Vec<StraddleCellCarry> {
        if !cut.is_block_split || cut.end_row == 0 {
            return Vec::new();
        }
        let (first, last) = rowspan_block_range(child, cut.end_row - 1);
        child
            .cells
            .iter()
            .enumerate()
            .filter(|(_, cell)| {
                let row = usize::from(cell.row);
                cell.row_span > 1 && row < row_hi && row + usize::from(cell.row_span) > row_hi
            })
            .filter_map(|(cell_index, cell)| {
                let slot = block_cut_index(child, first, last, cell)?;
                Some(StraddleCellCarry {
                    cell_index,
                    physical_height: 0.0,
                    owns_blank_band: false,
                    accepted_physical_height: None,
                    accepted_before_fragment: None,
                    next_unit: None,
                    fragment_cut: Some((0, *cut.end_cut.get(slot)?)),
                })
            })
            .collect()
    }

    /// 이번 조각이 정한 중첩 표 병합 칸의 유닛 창.
    pub(crate) fn nested_span_cuts(
        cuts: &[NestedRowTrim],
        cell_index: usize,
        para_index: usize,
        end_row: usize,
    ) -> &[StraddleCellCarry] {
        cuts.iter()
            .rfind(|cut| {
                cut.cell_index == cell_index
                    && cut.para_index == para_index
                    && cut.child_row + 1 == end_row
                    && !cut.spans.is_empty()
            })
            .map_or(&[], |cut| cut.spans.as_slice())
    }

    /// 행 경계로만 나눈 중첩 표에서 병합 칸을 정해진 유닛 창대로 그리는 방법.
    ///
    /// 창이 문단 사이에서 갈리면 칸마다 그 문단 범위를 넘긴다. 문단 안에서 갈리면 행 범위
    /// 배치로는 그릴 수 없어 유닛 컷으로 그린다.
    pub(crate) fn nested_span_drawing(
        &self,
        child: &Table,
        rows: (usize, usize),
        spans: &[StraddleCellCarry],
        styles: &ResolvedStyleSet,
    ) -> (Vec<(usize, (usize, usize))>, Option<NestedTableCut>) {
        let mut paragraphs = Vec::new();
        for span in spans {
            let cell = &child.cells[span.cell_index];
            let units = self.cell_units(cell, child, styles);
            let (start, end) = span.fragment_cut.unwrap_or((0, units.len()));
            let origin = Self::stored_page_origin(&units);
            if (start, end) == (0, units.len())
                && usize::from(cell.row) >= rows.0
                && origin.is_none()
            {
                continue;
            }
            let between_paragraphs = |unit: usize| {
                unit == 0 || unit >= units.len() || units[unit].para_idx != units[unit - 1].para_idx
            };
            if !between_paragraphs(start) || !between_paragraphs(end) {
                let cut = NestedTableCut {
                    start_row: rows.0,
                    end_row: rows.1,
                    start_cut: Vec::new(),
                    end_cut: Vec::new(),
                    is_block_split: false,
                    start_cut_is_block: false,
                };
                return (Vec::new(), Some(cut));
            }
            let paragraph = |unit: usize| match unit {
                0 => 0,
                unit => units
                    .get(unit)
                    .map_or(cell.paragraphs.len(), |unit| unit.para_idx),
            };
            paragraphs.push((span.cell_index, (paragraph(start), paragraph(end))));
        }
        (paragraphs, None)
    }
}
