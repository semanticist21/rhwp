//! 중첩 RowBreak 행의 일반 글줄 컷을 상위 조각에도 보존한다.

use super::{CellUnit, LayoutEngine, NestedTableCut, NestedTableUnitCut, ResolvedStyleSet};
use crate::model::table::{Cell, Table};

/// 행 유닛 생산자가 실제로 계상한 호스트 앞·뒤 공간.
/// 자식 컷의 셀 내용과 분리해 같은 값을 예약과 viewport에서 소비한다.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct NestedRowFlowEdges {
    pub before: f64,
    pub after: f64,
}

/// A row can give up only the part of its last line advance shared by all
/// child cells at this cut. A cell already closed before this unit contributes
/// no new extent. Keep the full band if any still-open cell has no new cut.
pub(super) fn shared_closing_line_advance(
    children: &[std::sync::Arc<Vec<CellUnit>>],
    cut: &NestedTableUnitCut,
) -> f64 {
    children
        .iter()
        .zip(&cut.start_cut)
        .zip(&cut.end_cut)
        .filter(|((units, start), _)| **start < units.len())
        .map(|((units, start), end)| {
            if end > start && *end < units.len() {
                units[*end - 1].following_line_advance
            } else {
                0.0
            }
        })
        .reduce(f64::min)
        .unwrap_or(0.0)
}

/// 이 세션의 편집으로 자란 행의 뒤에 놓인 행인가.
///
/// 저장 줄에 되감김이 없는 행은 한/글이 한 쪽에 둔 행이라 통째로 옮긴다. 앞 행이 선언 높이를
/// 넘겨 자라 그 행을 밀어내면 그 기록은 지금 자리의 것이 아니다. 한/글 12.30은 병합 칸에 글을
/// 길게 넣은 뒤 그 아래 행을 쪽의 남은 자리에 이어 놓고 글줄 사이에서 나눈다(통째로 넘기지
/// 않는다). 자란 칸은 편집이 저장 쪽 원점을 풀어 둔다(`reflow_cell_paragraph_by_path_after_edit`).
/// 선언 높이 안에 머문 편집은 뒤 행을 밀지 않으므로 세지 않는다.
pub(super) fn row_follows_edited_row(table: &Table, row: usize) -> bool {
    table
        .cells
        .iter()
        .any(|cell| usize::from(cell.row) < row && grown_by_edit(cell))
}

/// 편집으로 선언 높이를 넘겨 자라 저장 쪽 원점을 푼 칸인가.
pub(super) fn grown_by_edit(cell: &Cell) -> bool {
    cell.paragraphs
        .iter()
        .any(|p| p.cell_lines_edited && p.cell_vpos_reset == Some(false))
}

/// 저장 줄의 되감김이 이어지는 쪽마다 새로 시작한 자리인가.
///
/// 한 행이 쪽을 거듭 넘기면 가운데 조각은 쪽 하나를 채운다. 두 되감김 사이가 `page_floor`보다
/// 짧으면 어느 것이 쪽 경계인지 알 수 없다(#10379의 뒤 문단 되감김과 그 앞 문단 안의 되감김).
/// 저장할 때 쪽의 첫 줄로 적은 되감김(`write_nested_row_page_starts`)은 높이로 가리지 않는다.
pub(super) fn rewinds_fill_pages(cell: &Cell, units: &[CellUnit], page_floor: f64) -> bool {
    let line = |unit: &CellUnit| {
        let paragraph = cell.paragraphs.get(unit.para_idx)?;
        paragraph.line_segs.get(unit.vis_start)
    };
    let origin = |unit: &CellUnit| line(unit).map(|line| line.vertical_pos);
    let mut piece: Option<f64> = None;
    units.iter().enumerate().all(|(index, unit)| {
        let rewinds = index > 0 && origin(unit) < origin(&units[index - 1]);
        let fills = !rewinds
            || line(unit).is_some_and(|line| line.is_first_line_of_page())
            || piece.is_none_or(|height| height >= page_floor);
        if rewinds {
            piece = Some(0.0);
        }
        piece = piece.map(|height| height + unit.height);
        fills
    })
}

/// The parent page has reopened this row inside its child text. Its last
/// visible line stops at its own box, before the advance to the next page.
pub(super) fn continuation_closing_advance(
    units: &[CellUnit],
    start: usize,
    end: usize,
) -> Option<f64> {
    if start == 0 || start >= end || end >= units.len() {
        return None;
    }
    let last = &units[end - 1];
    let same_row = |unit: &CellUnit| {
        last.nested_row.is_some()
            && unit.nested_row == last.nested_row
            && unit.para_idx == last.para_idx
    };
    let next = &units[end];
    (last.following_line_advance > 0.0
        && same_row(&units[start - 1])
        && same_row(&units[start])
        && same_row(next)
        && ((!next.hard_break_before && !next.stored_frame_break_before)
            || (next.page_frame_reset_before && next.stored_frame_break_before)))
        .then_some(last.following_line_advance.min(last.height))
}

impl LayoutEngine {
    /// A projected paragraph-before slot belongs to the next visible child line.
    /// Keep its source index in the cut so the reopened child retains its origin.
    pub(super) fn mixed_child_next_paragraph_spacing(
        &self,
        table: &Table,
        cell: &Cell,
        units: &[CellUnit],
        start: usize,
        end: usize,
        styles: &ResolvedStyleSet,
    ) -> Option<f64> {
        let [prior, spacing, next] = units.get(end.checked_sub(2)?..=end)? else {
            return None;
        };
        if end - 2 < start
            || [prior, spacing, next].iter().any(|unit| {
                unit.para_idx != spacing.para_idx
                    || !unit.mixed_nested_fragment
                    || unit.mixed_nested_recursive
                    || unit.mixed_nested_trailing
            })
            || spacing.mixed_nested_source_para_idx.is_some()
            || spacing.mixed_nested_content_height != 0.0
            || prior.mixed_nested_content_height <= 0.0
            || next.mixed_nested_content_height <= 0.0
        {
            return None;
        }
        let prior_para = prior.mixed_nested_source_para_idx?;
        let next_para = next.mixed_nested_source_para_idx?;
        if next_para != prior_para + 1 {
            return None;
        }
        let child = cell
            .paragraphs
            .get(spacing.para_idx)?
            .controls
            .iter()
            .find_map(|control| match control {
                crate::model::control::Control::Table(child) => Some(child.as_ref()),
                _ => None,
            })?;
        if !self.native_terminal_rowbreak_child_source_cursor_eligible(table, cell, child) {
            return None;
        }
        let source = child.cells.first()?.paragraphs.get(next_para)?;
        let before = styles
            .para_styles
            .get(source.para_shape_id as usize)?
            .spacing_before;
        (before > 0.0 && spacing.height == before).then_some(before)
    }

    /// 같은 자식 글줄 행의 중간에서 열고 닫는 블록 조각. 자식 RowCut이 이미
    /// 마지막 줄의 전진을 제외했으므로 부모는 그 상자와 실제 바깥 여백만 소비한다.
    pub(super) fn continued_plain_child_frame_height(
        &self,
        cell: &Cell,
        units: &[CellUnit],
        start: usize,
        end: usize,
        styles: &ResolvedStyleSet,
        purpose: super::row_physical_band::CutHeight,
    ) -> Option<f64> {
        use crate::model::control::Control;
        use crate::model::shape::TextWrap;
        use crate::renderer::hwpunit_to_px;

        continuation_closing_advance(units, start, end)?;
        let paragraph = cell.paragraphs.get(units[start].para_idx)?;
        let mut children = paragraph
            .controls
            .iter()
            .filter_map(|control| match control {
                Control::Table(child) => Some(child.as_ref()),
                _ => None,
            });
        let child = children.next()?;
        if children.next().is_some()
            || child.common.treat_as_char
            || !child.common.flow_with_text
            || child.common.text_wrap != TextWrap::TopAndBottom
        {
            return None;
        }
        let cut = Self::nested_row_projection_cut(&units[start..end])?;
        let margins = i32::from(child.outer_margin_top) + i32::from(child.outer_margin_bottom);
        Some(
            self.nested_cut_height(child, &cut, styles, purpose) + hwpunit_to_px(margins, self.dpi),
        )
    }

    /// 실제 재귀 글줄 컷 또는 저장 글줄이 없는 호스트의 재조판 행만 재귀 프레임을 연다.
    /// 저장 호스트의 원자 행은 기존 행 조각 경로가 첫 물리 프레임과 문단 범위를 소유한다.
    pub(super) fn nested_row_run_uses_recursive_frame(
        host: &crate::model::paragraph::Paragraph,
        units: &[CellUnit],
    ) -> bool {
        units
            .iter()
            .any(|unit| unit.nested_table_fragment.is_some())
            || (crate::renderer::para_has_no_stored_line_segs(host)
                && !units.is_empty()
                && units.iter().all(|unit| unit.nested_row.is_some()))
    }

    /// 원자 행 사이의 이어받기도 새 자식 표의 바깥 위 프레임을 연다.
    /// 부모 예약과 실제 자식 원점에서 같은 원본 여백을 한 번 소비한다.
    /// 병합 칸 블록 안에서 이어받는 조각은 행 사이가 아니므로 새 프레임을 열지 않는다
    /// (한/글 12.30 인쇄: 블록 조각의 다음 쪽은 바깥 위 여백 없이 이어진다).
    pub(in crate::renderer::layout) fn nested_row_continuation_outer_top(
        &self,
        child: &Table,
        cut: &NestedTableCut,
    ) -> Option<f64> {
        (!child.common.treat_as_char && cut.start_row > 0 && !cut.start_cut_is_block)
            .then(|| crate::renderer::hwpunit_to_px(i32::from(child.outer_margin_top), self.dpi))
    }

    /// 다음 쪽으로 이어지는 자식 표 조각도 그 쪽에서 바깥 아래 프레임을 닫는다
    /// (한/글 12.30 인쇄: inner-table-01 70줄 2·3쪽의 안쪽 표 아래 괘선과 바깥 칸 아래 사이
    /// 3.84px = 바깥 칸 아래 안여백 + 안쪽 표 바깥 아래 여백). 위 여백처럼 병합 칸 블록
    /// 안에서 끊기는 조각은 행 사이가 아니므로 닫지 않는다.
    pub(in crate::renderer::layout) fn nested_row_continued_outer_bottom(
        &self,
        child: &Table,
        cut: &NestedTableCut,
    ) -> Option<f64> {
        (!child.common.treat_as_char && !cut.is_block_split)
            .then(|| crate::renderer::hwpunit_to_px(i32::from(child.outer_margin_bottom), self.dpi))
    }

    /// 재조판 행 유닛(`nested_row_flow_edges`)이 자식 컷의 물리 상자를 예약하는 조각인가.
    /// 그 조각의 바깥 위·아래 여백은 `reflow_recursive_run_extra`가 소유한다.
    pub(super) fn reflow_rows_own_outer_frame(
        host: &crate::model::paragraph::Paragraph,
        run: &[CellUnit],
        selected: &[CellUnit],
    ) -> bool {
        Self::nested_row_run_uses_recursive_frame(host, run)
            && !selected.is_empty()
            && selected
                .iter()
                .all(|unit| unit.nested_row_flow_edges.is_some())
    }

    /// 행 경계에서 이어받는 재조판 자식 표 조각의 바깥 위 띠. 머리 띠
    /// (`nested_continuation_header_height`)는 행 안 컷에서만 그 여백을 열고, 행 경계의 이
    /// 띠는 `reflow_recursive_run_extra`가 `nested_row_continuation_outer_top`으로 예약한다.
    /// 세로 정렬도 같은 띠를 내용으로 세야 칸 안에서 여백의 절반만큼 내려가지 않는다.
    pub(in crate::renderer::layout) fn reflow_row_boundary_outer_top(
        &self,
        cell: &Cell,
        units: &[CellUnit],
        start: usize,
        styles: &ResolvedStyleSet,
    ) -> f64 {
        use crate::model::control::Control;
        let Some(unit) = units.get(start) else {
            return 0.0;
        };
        let Some(row) = unit.nested_row.filter(|&row| row > 0) else {
            return 0.0;
        };
        let same_run =
            |other: &CellUnit| other.para_idx == unit.para_idx && other.nested_row.is_some();
        if !start
            .checked_sub(1)
            .is_some_and(|index| same_run(&units[index]))
            || self.nested_continuation_header_height(cell, units, start, styles) > 0.0
        {
            return 0.0;
        }
        let Some(host) = cell.paragraphs.get(unit.para_idx) else {
            return 0.0;
        };
        let mut children = host.controls.iter().filter_map(|control| match control {
            Control::Table(child) => Some(child.as_ref()),
            _ => None,
        });
        let (Some(child), None) = (children.next(), children.next()) else {
            return 0.0;
        };
        let run_start = units[..start]
            .iter()
            .rposition(|other| !same_run(other))
            .map_or(0, |index| index + 1);
        let run_end = start
            + units[start..]
                .iter()
                .position(|other| !same_run(other))
                .unwrap_or(units.len() - start);
        if !Self::reflow_rows_own_outer_frame(
            host,
            &units[run_start..run_end],
            &units[start..start + 1],
        ) {
            return 0.0;
        }
        let cut = NestedTableCut {
            start_row: row,
            end_row: row + 1,
            start_cut: Vec::new(),
            end_cut: Vec::new(),
            is_block_split: false,
            start_cut_is_block: unit
                .nested_table_fragment
                .as_ref()
                .is_some_and(|fragment| fragment.is_block),
        };
        self.nested_row_continuation_outer_top(child, &cut)
            .unwrap_or(0.0)
    }

    /// 독립 저장 줄로 닫힌 전체 표의 마지막 빈 행 공간을 같은 계산으로 회수한다.
    /// 부분 내용 컷은 선언된 행의 미소비 물리 띠를 소유하므로 이 전체 상자 규칙과 다르다.
    pub(super) fn fit_complete_stored_row_frame(
        &self,
        table: &Table,
        rows: &mut [f64],
    ) -> Option<f64> {
        use crate::model::shape::{TextWrap, VertRelTo};
        use crate::model::table::TablePageBreak;
        let profile = self.profile.get();
        if !(profile.hwp5_stored_pagination_layout() || profile.hwpx_stored_layout())
            || table.common.treat_as_char
            || table.common.text_wrap != TextWrap::TopAndBottom
            || table.common.vert_rel_to != VertRelTo::Para
            || table.layout_page_break() != TablePageBreak::RowBreak
            || self
                .render_normalization
                .borrow()
                .nested_table_has_reflowed_host(table)
        {
            return None;
        }
        let target = crate::renderer::table_row_frame::declared_tail_row_height(
            table,
            rows,
            crate::renderer::hwpunit_to_px(i32::from(table.cell_spacing), self.dpi),
            self.dpi,
        )?;
        let last = rows.last_mut()?;
        let delta = target - *last;
        *last = target;
        Some(delta)
    }

    /// 예약과 배치가 같은 행 유닛에서 같은 자식 커서를 만든다.
    pub(super) fn nested_row_projection_cut(units: &[CellUnit]) -> Option<NestedTableCut> {
        if units.iter().any(|unit| unit.nested_row.is_none()) {
            return None;
        }
        let first = units.first()?;
        let last = units.last()?;
        Some(NestedTableCut {
            start_row: first.nested_row?,
            // 병합 칸 블록 조각은 블록 끝 행까지 소유한다.
            end_row: last
                .nested_table_fragment
                .as_ref()
                .map_or(last.nested_row? + 1, |fragment| fragment.end_row),
            start_cut: first
                .nested_table_fragment
                .as_ref()
                .filter(|fragment| fragment.start_cut.iter().any(|&cut| cut > 0))
                .map(|fragment| fragment.start_cut.clone())
                .unwrap_or_default(),
            end_cut: last
                .nested_table_fragment
                .as_ref()
                .filter(|fragment| !fragment.terminal)
                .map(|fragment| fragment.end_cut.clone())
                .unwrap_or_default(),
            is_block_split: last
                .nested_table_fragment
                .as_ref()
                .is_some_and(|fragment| fragment.is_block),
            start_cut_is_block: first
                .nested_table_fragment
                .as_ref()
                .is_some_and(|fragment| fragment.is_block),
        })
    }

    /// 행의 선언 높이에 글줄이 하나 더 들어갈 빈 자리가 남는가.
    ///
    /// 한/글 12.30은 그런 행이 쪽 바닥에 걸리면 글줄을 모두 그 쪽에 남기고 빈 자리만 다음 쪽으로
    /// 넘긴다. 글줄 사이로 나누면 그와 달라지므로, 편집 뒤에 밀린 행이어도 종전처럼 통째로 둔다.
    pub(super) fn nested_row_has_blank_room(&self, table: &Table, row_cells: &[&Cell]) -> bool {
        row_cells.iter().all(|cell| {
            let Some(last) = cell.paragraphs.last().and_then(|p| p.line_segs.last()) else {
                return true;
            };
            let (_, _, top, bottom) = self.resolve_cell_padding(cell, table);
            let px = |hu: i32| crate::renderer::hwpunit_to_px(hu, self.dpi);
            px(cell.height as i32) - px(last.vertical_pos + last.line_height) - top - bottom
                > px(last.line_height + last.line_spacing)
        })
    }

    pub(super) fn nested_plain_text_row_has_line_cuts(
        &self,
        row_cells: &[&Cell],
        driver_units: &[CellUnit],
        outgrows_page: bool,
        follows_edited_row: bool,
    ) -> bool {
        // 현재 재조판한 글줄의 컷을 부모에 전달한다. 원본 저장 행을 단지 여러 줄이라는
        // 이유로 다시 나누지 않는다. 원본의 명시적 재시작은 별도 source 경로가 소유한다.
        //
        // 선언 높이를 넘어 자란 행이 본문 높이보다도 길면 그 저장 줄은 한/글이 둔 쪽 프레임이
        // 아니다. 한/글은 쪽을 넘는 행을 저장할 때 다음 쪽 첫 줄에서 vpos를 되감고, rhwp가 편집으로
        // 지은 줄에는 되감김이 없다. 그 행을 원자로 두면 다음 쪽 머리에 통째로 놓여 넘친 줄이
        // 쪽 밖으로 잘린다. 한/글 12.30은 쪽 경계에서 "나눔" 표의 그런 행을 글줄 사이에서 나눈다.
        //
        // 다음 쪽에 통째로 들어갈 행도 한/글은 쪽 바닥에서 나눈다. 저장 줄로는 한/글이 한 쪽에 둔
        // 행과 가릴 수 없으므로, 이 세션의 편집이 지은 칸 줄(`cell_lines_edited`)이 있는 행만 그렇게
        // 나눈다. 저장할 때는 그 나눔 자리를 한/글처럼 되감아 적는다(`nested_row_page_starts`).
        // 편집한 행 뒤의 행도 그 편집에 밀려 저장 자리를 떠났으므로 같다(`row_follows_edited_row`).
        // 칸의 단일 단 정의 등 자체 배치 상자가 없는 표식도 같은 글줄을 사용한다.
        driver_units.len() > 1
            && (outgrows_page
                || follows_edited_row
                || driver_units.iter().any(|unit| unit.reflowed_line_slot)
                || row_cells
                    .iter()
                    .any(|cell| cell.paragraphs.iter().any(|p| p.cell_lines_edited)))
            && driver_units
                .iter()
                .all(|unit| unit.nested_row.is_none() && unit.vis_start < unit.vis_end)
            && !row_cells.is_empty()
            && row_cells.iter().all(|cell| {
                !cell.paragraphs.is_empty()
                    && cell
                        .paragraphs
                        .iter()
                        .all(crate::renderer::cell_paragraph_has_only_text_metadata)
            })
    }

    /// 부모 쪽이 같은 자식 글줄 행의 중간에서 다시 열리면 첫 조각은 그 컷에서 새로 시작한다.
    /// 행 유닛은 앞 조각의 끝에서 잰 차이라 앞 줄의 줄간격을 품고 칸 안여백은 빠져 있다.
    /// 저장본은 그 자리를 되감아 적어 첫 조각을 컷 원점에서 재므로(한/글 12.30 인쇄와 같다),
    /// 편집 중 행도 같은 원점 높이로 맞추도록 두 높이의 차이를 돌려준다.
    /// 같은 생산식(`nested_plain_row_unit_height`)으로 만든 유닛인지 확인한 뒤에만 쓴다.
    /// 행의 마지막 줄만 넘어온 조각(`terminal`)도 같다. 그 유닛은 뒤 행과의 칸 간격을 함께
    /// 품으므로 생산식과 대조할 때 그 간격을 뺀다.
    pub(super) fn continued_nested_row_opening_excess(
        &self,
        cell: &Cell,
        units: &[CellUnit],
        start: usize,
        styles: &ResolvedStyleSet,
    ) -> f64 {
        use crate::model::control::Control;
        let (Some(previous), Some(unit)) =
            (start.checked_sub(1).map(|i| &units[i]), units.get(start))
        else {
            return 0.0;
        };
        let (Some(row), Some(fragment), Some(edges)) = (
            unit.nested_row,
            unit.nested_table_fragment.as_ref(),
            unit.nested_row_flow_edges,
        ) else {
            return 0.0;
        };
        if previous.nested_row != Some(row)
            || previous.para_idx != unit.para_idx
            || previous.following_line_advance <= 0.0
            || unit.stored_frame_break_before
            || fragment.is_block
            || fragment.start_cut.iter().all(|&cut| cut == 0)
        {
            return 0.0;
        }
        let Some(paragraph) = cell.paragraphs.get(unit.para_idx) else {
            return 0.0;
        };
        let mut children = paragraph
            .controls
            .iter()
            .filter_map(|control| match control {
                Control::Table(child) => Some(child.as_ref()),
                _ => None,
            });
        let (Some(child), None) = (children.next(), children.next()) else {
            return 0.0;
        };
        let carried = self.nested_plain_row_unit_height(child, (row, 0.0), &[], fragment, styles);
        // 행을 닫는 조각은 뒤 행이 있으면 칸 간격을 더해 만든다(표 끝이면 `edges.after`가 맡는다).
        let row_gap = if fragment.terminal && fragment.end_row < usize::from(child.row_count) {
            crate::renderer::hwpunit_to_px(i32::from(child.cell_spacing), self.dpi)
        } else {
            0.0
        };
        if (unit.height - edges.before - edges.after - row_gap - carried).abs() > 0.1 {
            return 0.0;
        }
        let opened = self.nested_plain_row_unit_height(
            child,
            (row, 0.0),
            &fragment.start_cut,
            fragment,
            styles,
        );
        (carried - opened).max(0.0)
    }

    /// 자식 배치에 전달하는 것과 같은 시작·종료 컷의 물리 상자를 예약한다.
    /// 마지막 유닛을 소비하면 배치도 빈 end_cut으로 행 전체를 닫는다. 이때
    /// 마지막 줄까지의 내용 높이만 쓰면 선언 상자의 남은 띠가 원장에서 사라진다.
    pub(super) fn nested_plain_row_unit_height(
        &self,
        table: &Table,
        row_frame: (usize, f64),
        frame_start: &[usize],
        fragment: &NestedTableUnitCut,
        styles: &ResolvedStyleSet,
    ) -> f64 {
        let (row, whole_height) = row_frame;
        let origin = if frame_start.iter().all(|&cut| cut == 0) {
            &[][..]
        } else {
            frame_start
        };
        let end = if fragment.terminal {
            &[][..]
        } else {
            fragment.end_cut.as_slice()
        };
        let previous = if fragment.start_cut == frame_start {
            0.0
        } else {
            self.row_cut_content_height(table, row, origin, &fragment.start_cut, styles)
        };
        let required = self.row_cut_content_height(table, row, origin, end, styles);
        let required = if origin.is_empty() && fragment.terminal {
            required.max(whole_height)
        } else {
            required
        };
        (required - previous).max(0.0)
    }
}

#[cfg(test)]
mod continuation_outer_top_tests {
    use super::*;

    fn cut(start_row: usize, start_cut_is_block: bool) -> NestedTableCut {
        NestedTableCut {
            start_row,
            end_row: start_row + 1,
            start_cut: vec![3],
            end_cut: Vec::new(),
            is_block_split: start_cut_is_block,
            start_cut_is_block,
        }
    }

    /// 행 사이에서 이어받는 자식 표는 바깥 위 여백을 다시 열고, 병합 칸 블록 안에서
    /// 이어받는 조각은 열지 않는다(한/글 12.30 인쇄에서 블록 조각은 여백 없이 이어진다).
    #[test]
    fn block_continuations_do_not_reopen_the_outer_top_margin() {
        let engine = LayoutEngine::new(96.0);
        let child = Table {
            outer_margin_top: 141,
            ..Table::default()
        };
        assert!(engine
            .nested_row_continuation_outer_top(&child, &cut(2, false))
            .is_some_and(|top| top > 1.8));
        assert_eq!(
            engine.nested_row_continuation_outer_top(&child, &cut(2, true)),
            None
        );
        assert_eq!(
            engine.nested_row_continuation_outer_top(&child, &cut(0, false)),
            None
        );
    }
}
