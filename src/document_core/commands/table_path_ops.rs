//! 셀 경로로 가리킨 표(칸 안의 표·머리말/꼬리말 표)의 구조 편집과 칸 문단 스타일.
//!
//! 평면 API(`insertTableRow`·`mergeTableCells` …)는 `(구역, 문단, 컨트롤)`로 본문 문단의 표만
//! 짚는다. 칸 안 표의 칸에서 부르면 바깥 표가 바뀐다(upstream #8138). 여기의 경로판은 다른
//! `*ByPath` API와 같은 `(control, cell, cell_para)` 사슬을 받고, 마지막 마디의 컨트롤이 고칠
//! 표다. 첫 마디가 머리말·꼬리말(`cell` 0, `cell_para`는 머리말·꼬리말 문단)이어도 된다.
//! 깊이 1 경로는 평면 API에 그대로 맡긴다.

use crate::document_core::helpers::json_ok_with;
use crate::document_core::tac_host_rows::{move_block_below, move_host_row};
use crate::document_core::{DocumentCore, TableTransposeClipboard};
use crate::error::HwpError;
use crate::model::border_paint::{outside_binding, valid_paint, PaintRef, Resources};
use crate::model::control::Control;
use crate::model::event::DocumentEvent;
use crate::model::paragraph::Paragraph;
use crate::model::table::Table;

type CellPath = [(usize, usize, usize)];

/// 개체로 그린 칸 테두리가 있는 안쪽 표를 나누거나 붙일 때의 거절 문구(devel #9146).
pub(super) const DRAWN_BORDERS: &str = "칸 테두리를 개체로 그린 안쪽 표는 아직 고칠 수 없습니다";

/// 칸을 옮기는 편집(합치기·나누기) 뒤 어느 칸을 다시 짤지.
#[derive(Clone, Copy)]
pub(super) enum Reflow {
    /// 줄·칸 넣기·지우기: 남은 칸의 폭이 그대로라 다시 짜지 않는다(평면 API와 같다).
    None,
    /// 합친 칸: 여러 칸의 문단이 한 칸으로 모여 새 폭과 새 사다리가 필요하다.
    Cell(u16, u16),
    /// 나눈 칸: 저장 줄 폭이 칸 폭을 넘는 칸만 다시 짠다(`reflow_stale_cells_after_split`).
    Stale,
    /// 칸 크기를 맞춘 표: 모든 칸을 다시 짠다.
    /// ponytail: 칸 안 표는 작아 모두 다시 짠다. 큰 표가 느리면 넓어진 칸만 받는다.
    All,
}

impl DocumentCore {
    pub fn insert_table_row_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        row_idx: u16,
        below: bool,
    ) -> Result<String, HwpError> {
        self.edit_table_lines_by_path(
            section_idx,
            parent_para_idx,
            path,
            true,
            false,
            row_idx,
            below,
        )
    }

    pub fn insert_table_column_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        col_idx: u16,
        right: bool,
    ) -> Result<String, HwpError> {
        self.edit_table_lines_by_path(
            section_idx,
            parent_para_idx,
            path,
            false,
            false,
            col_idx,
            right,
        )
    }

    pub fn delete_table_row_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        row_idx: u16,
    ) -> Result<String, HwpError> {
        self.edit_table_lines_by_path(
            section_idx,
            parent_para_idx,
            path,
            true,
            true,
            row_idx,
            false,
        )
    }

    pub fn delete_table_column_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        col_idx: u16,
    ) -> Result<String, HwpError> {
        self.edit_table_lines_by_path(
            section_idx,
            parent_para_idx,
            path,
            false,
            true,
            col_idx,
            false,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn merge_table_cells_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        start_row: u16,
        start_col: u16,
        end_row: u16,
        end_col: u16,
    ) -> Result<String, HwpError> {
        self.merge_table_cells_by_path(
            section_idx,
            parent_para_idx,
            path,
            start_row,
            start_col,
            end_row,
            end_col,
        )
    }

    pub fn split_table_cell_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        row: u16,
        col: u16,
    ) -> Result<String, HwpError> {
        if let [(control, _, _)] = *path {
            return self.split_table_cell_native(section_idx, parent_para_idx, control, row, col);
        }
        let (_, _, count) = self.edit_table_by_path(
            section_idx,
            parent_para_idx,
            path,
            true,
            Reflow::Stale,
            |table| table.split_cell(row, col),
        )?;
        self.table_path_event(section_idx, parent_para_idx, path);
        Ok(json_ok_with(&format!("\"cellCount\":{}", count)))
    }

    #[allow(clippy::too_many_arguments)]
    pub fn split_table_cell_into_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        row: u16,
        col: u16,
        n_rows: u16,
        m_cols: u16,
        equal_row_height: bool,
        merge_first: bool,
    ) -> Result<String, HwpError> {
        self.split_table_cells_by_path(
            section_idx,
            parent_para_idx,
            path,
            (row, col, row, col),
            n_rows,
            m_cols,
            equal_row_height,
            merge_first,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn split_table_cells_in_range_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        start_row: u16,
        start_col: u16,
        end_row: u16,
        end_col: u16,
        n_rows: u16,
        m_cols: u16,
        equal_row_height: bool,
    ) -> Result<String, HwpError> {
        self.split_table_cells_by_path(
            section_idx,
            parent_para_idx,
            path,
            (start_row, start_col, end_row, end_col),
            n_rows,
            m_cols,
            equal_row_height,
            false,
        )
    }

    /// 경로가 가리키는 표에서 칸 경계를 블록의 행(열)에서만 옮긴다
    /// (`move_table_cell_edge_native`의 경로판).
    ///
    /// 높이는 안쪽 표를 지금 조판 정책의 측정기로 재어 그린 행 경계를 얻는다. 옮길 수 없으면
    /// 문서를 바꾸지 않고 평면과 같은 무변화 응답을 돌려준다. 바뀐 표와 그 표를 품은 표들의
    /// 높이는 다른 구조 편집과 같이 `with_nested_structure`가 맞춘다.
    #[allow(clippy::too_many_arguments)]
    pub fn move_table_cell_edge_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        cell_idx: usize,
        block: (u16, u16),
        axis: crate::model::table::CellSizeAxis,
        delta: i32,
    ) -> Result<String, HwpError> {
        if let [(control_idx, _, _)] = *path {
            return self.move_table_cell_edge_native(
                section_idx,
                parent_para_idx,
                control_idx,
                cell_idx,
                block,
                axis,
                delta,
            );
        }
        if self.has_drawn_table_borders(section_idx, parent_para_idx, path)? {
            return Err(HwpError::refusal(DRAWN_BORDERS));
        }
        let table = self.resolve_table_by_path(section_idx, parent_para_idx, path)?;
        let rows = match axis {
            crate::model::table::CellSizeAxis::Width => Vec::new(),
            crate::model::table::CellSizeAxis::Height => self.drawn_row_bounds(table, None),
        };
        let Some(plan) = self.plan_cell_edge_move(table, cell_idx, block, axis, delta, rows)?
        else {
            return Ok(super::table_ops::EDGE_UNCHANGED.to_string());
        };
        let measurer = self.table_content_measurer();
        let before = self.path_heights_before(section_idx, parent_para_idx, path, &measurer);
        let answer = self.apply_cell_edge_move(section_idx, parent_para_idx, path, &plan)?;
        self.settle_path_heights(section_idx, parent_para_idx, path, &measurer, &before);
        self.finish_path_layout(section_idx, parent_para_idx, path);
        self.table_path_event(section_idx, parent_para_idx, path);
        Ok(answer)
    }

    pub fn set_cell_properties_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        cell_idx: usize,
        json: &str,
    ) -> Result<String, HwpError> {
        self.set_cell_properties_by_cell_path_native(
            section_idx,
            parent_para_idx,
            path,
            cell_idx,
            json,
        )
    }

    pub fn get_cell_own_properties_by_path_native(
        &self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        cell_idx: usize,
    ) -> Result<String, HwpError> {
        self.get_cell_own_properties_by_cell_path_native(
            section_idx,
            parent_para_idx,
            path,
            cell_idx,
        )
    }

    pub fn apply_cell_border_fill_ids_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        json: &str,
    ) -> Result<String, HwpError> {
        self.apply_cell_border_fill_ids_by_cell_path_native(
            section_idx,
            parent_para_idx,
            path,
            json,
        )
    }

    /// 뒤집기는 일반 테두리만 옮긴다. 셀 안이나 표 밖에 따로 그린 선을 남겨 두면
    /// 다음 편집에서 어느 칸의 선인지 알아내지 못하므로 표를 바꾸기 전에 거절한다.
    pub fn check_table_flip(
        &self,
        si: usize,
        pi: usize,
        path: &[(usize, usize, usize)],
    ) -> Result<(), HwpError> {
        if self.has_drawn_table_borders(si, pi, path)? {
            return Err(HwpError::RenderError(
                "테두리를 그림으로 그린 표는 뒤집거나 돌릴 수 없습니다.".into(),
            ));
        }
        Ok(())
    }

    pub(super) fn has_drawn_table_borders(
        &self,
        si: usize,
        pi: usize,
        path: &CellPath,
    ) -> Result<bool, HwpError> {
        let table = self.resolve_table_by_path(si, pi, path)?;
        let parent = if path.len() == 1 {
            self.path_root(si, pi, path)?.0
        } else {
            self.resolve_paragraph_by_path(si, pi, &path[..path.len() - 1])?
        };
        let inside = table
            .cells
            .iter()
            .flat_map(|cell| &cell.paragraphs)
            .flat_map(|p| &p.controls)
            .filter_map(PaintRef::from_control)
            .any(|paint| paint.common().cell_border_paint.is_some());
        let outside = parent
            .controls
            .iter()
            .filter_map(PaintRef::from_control)
            .filter_map(outside_binding)
            .any(|v| v.0 == table.common.instance_id);
        Ok(inside || outside)
    }

    // 중첩 표에서 소유 관계를 증명할 수 없는 테두리 조각은 편집 전에 거절한다.
    pub(super) fn check_nested_border_paint(
        &self,
        si: usize,
        pi: usize,
        path: &CellPath,
        projected: Option<(usize, &crate::model::table::Cell)>,
    ) -> Result<bool, HwpError> {
        if path.len() == 1 {
            return Ok(false);
        }
        let table = self.resolve_table_by_path(si, pi, path)?;
        let mut resources = Resources::new(&self.document.bin_data_content);
        let mut painted = false;
        let would_lose_owner = || {
            HwpError::RenderError(
                "셀 크기나 여백을 바꾸면 테두리 그림의 소유 셀을 확인할 수 없습니다".into(),
            )
        };
        // 표 밖 그림은 표 전체의 셀 치수에 묶여 있다.
        if projected.is_some() {
            let parent = self.resolve_paragraph_by_path(si, pi, &path[..path.len() - 1])?;
            if parent
                .controls
                .iter()
                .filter_map(PaintRef::from_control)
                .filter_map(outside_binding)
                .any(|v| v.0 == table.common.instance_id)
            {
                return Err(would_lose_owner());
            }
        }
        for (idx, cell) in table.cells.iter().enumerate() {
            for paint in cell
                .paragraphs
                .iter()
                .flat_map(|p| &p.controls)
                .filter_map(PaintRef::from_control)
            {
                if paint.common().cell_border_paint.is_none() {
                    continue;
                }
                painted = true;
                if valid_paint(table.common.instance_id, cell, paint, &mut resources).is_none() {
                    return Err(HwpError::RenderError(
                        "테두리 그림의 소유 셀을 확인할 수 없습니다".into(),
                    ));
                }
                if let Some((_, next)) = projected.filter(|(target, _)| *target == idx) {
                    if valid_paint(table.common.instance_id, next, paint, &mut resources).is_none()
                    {
                        return Err(would_lose_owner());
                    }
                }
            }
        }
        Ok(painted)
    }

    /// 경로의 표를 `edit`로 고치고 다시 짠다. 칸 모양 테두리 원본(PDF 칸 테두리)이 있는 표의
    /// 합치기·나누기는 그 원본을 같은 굵기의 기본 테두리로 바꾼 뒤 고친다.
    fn edit_table_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        topology: bool,
        reflow: Reflow,
        edit: impl FnOnce(&mut Table) -> Result<(), String>,
    ) -> Result<(u16, u16, usize), HwpError> {
        let painted = self.check_nested_border_paint(section_idx, parent_para_idx, path, None)?;
        // 표의 여유 높이는 유지하고 행 내용이 바뀐 만큼만 안쪽에서 바깥쪽으로 반영한다.
        let measurer = self.table_content_measurer();
        // 크기 맞춤 등 표 전체의 치수를 직접 지정한 경우에는 그 값을 보존한다.
        let levels = if matches!(reflow, Reflow::All) {
            0
        } else {
            path.len()
        };
        let before =
            self.path_heights_before(section_idx, parent_para_idx, &path[..levels], &measurer);
        let table = self.resolve_table_mut_by_cell_path(section_idx, parent_para_idx, path)?;
        if painted && topology {
            self.edit_painted_table_by_path(section_idx, parent_para_idx, path, reflow, edit)?;
        } else {
            edit(table).map_err(HwpError::RenderError)?;
        }
        // 안쪽 표가 바뀌면 바깥 표의 행 높이도 바뀌어 한컴이 저장한 바깥 표의 쪽 나눔 자리가
        // 낡는다(본문 표 구조 편집과 같다). 바깥이 본문 표일 때만 적는다 — 글상자·머리말·바탕쪽
        // 안 표는 본문 쪽 나눔 자리를 갖지 않는다.
        if let Some(&(outer_control, _, _)) = path.first() {
            let body_table = self
                .document
                .sections
                .get(section_idx)
                .and_then(|section| section.paragraphs.get(parent_para_idx))
                .and_then(|para| para.controls.get(outer_control))
                .is_some_and(|control| matches!(control, Control::Table(_)));
            if body_table {
                self.mark_table_text_reflowed_after_edit(
                    section_idx,
                    parent_para_idx,
                    outer_control,
                )?;
            }
        }
        let table = self.resolve_table_mut_by_cell_path(section_idx, parent_para_idx, path)?;
        let counts = (table.row_count, table.col_count, table.cells.len());
        let cells = Self::reflow_targets(table, reflow);
        if levels == 0 {
            self.relayout_table_cells_by_path(section_idx, parent_para_idx, path, &cells);
            return Ok(counts);
        }
        self.reflow_cells_by_path(section_idx, parent_para_idx, path, &cells);
        self.settle_path_heights(section_idx, parent_para_idx, path, &measurer, &before);
        self.finish_path_layout(section_idx, parent_para_idx, path);
        Ok(counts)
    }

    /// `path`의 각 단계 표의 (편집 전 높이, 행 내용 높이). `settle_path_heights`가 편집 뒤에 쓴다.
    fn path_heights_before(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        measurer: &crate::renderer::height_measurer::HeightMeasurer,
    ) -> Vec<Option<(i64, i64)>> {
        (0..path.len())
            .map(|depth| {
                let declared = self
                    .resolve_table_by_path(section_idx, parent_para_idx, &path[..=depth])
                    .ok()
                    .map(|table| i64::from(table.common.height))?;
                let content =
                    self.path_table_content(section_idx, parent_para_idx, path, depth, measurer)?;
                Some((declared, content))
            })
            .collect()
    }

    /// `before`(`path_heights_before`) 뒤 행 내용이 바뀐 만큼 `path`의 표 높이와 저장 줄·뒤 문단
    /// vpos를 안쪽에서 바깥쪽으로 옮긴다(devel `with_path_heights`와 같은 규칙).
    fn settle_path_heights(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        measurer: &crate::renderer::height_measurer::HeightMeasurer,
        before: &[Option<(i64, i64)>],
    ) {
        // 안쪽에서 바깥쪽으로: 바깥 표의 행은 그 안에서 바뀐 칸 하나가 바뀐 만큼보다 더
        // 바뀔 수 없다. 측정기가 여러 겹 중첩 칸의 내용을 겹쳐 세는 경우에도 바깥 표가
        // 안쪽 표보다 더 자라거나 줄지 않게, 바로 안쪽 표가 바뀐 양으로 범위를 둔다.
        let mut inner_change: Option<i64> = None;
        for depth in (0..before.len()).rev() {
            let Some((declared, content_before)) = before[depth] else {
                inner_change = None;
                continue;
            };
            let Some(content_after) =
                self.path_table_content(section_idx, parent_para_idx, path, depth, measurer)
            else {
                inner_change = None;
                continue;
            };
            let mut change = content_after - content_before;
            if change.abs() <= 10 {
                change = 0;
            }
            if let Some(inner) = inner_change {
                change = change.clamp(inner.min(0), inner.max(0));
            }
            self.settle_path_table_height(
                section_idx,
                parent_para_idx,
                path,
                depth,
                declared,
                declared + change,
            );
            inner_change = Some(change);
        }
    }

    /// 경로 `depth`번째 표의 행 내용 높이 합(HWPUNIT). 측정기는 행을 표 높이(sz)까지 늘려
    /// 재므로, 내용이 줄어든 것도 보이도록 표 높이를 잠시 0으로 두고 잰다.
    fn path_table_content(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        depth: usize,
        measurer: &crate::renderer::height_measurer::HeightMeasurer,
    ) -> Option<i64> {
        let declared = std::mem::take(
            &mut self
                .path_table_mut(section_idx, parent_para_idx, path, depth)?
                .common
                .height,
        );
        let content = self
            .resolve_table_by_path(section_idx, parent_para_idx, &path[..=depth])
            .ok()
            .map(|table| self.table_content_height(measurer, table));
        if let Some(table) = self.path_table_mut(section_idx, parent_para_idx, path, depth) {
            table.common.height = declared;
        }
        content
    }

    fn path_table_mut(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        depth: usize,
    ) -> Option<&mut Table> {
        let (paragraphs, host_idx) =
            self.path_host_paragraphs(section_idx, parent_para_idx, path, depth)?;
        match paragraphs
            .get_mut(host_idx)?
            .controls
            .get_mut(path[depth].0)?
        {
            Control::Table(table) => Some(table),
            _ => None,
        }
    }

    /// 경로 `depth`번째 표가 놓인 문단 목록(본문·칸·글상자)과 그 안의 문단 번호.
    fn path_host_paragraphs(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        depth: usize,
    ) -> Option<(&mut Vec<Paragraph>, usize)> {
        if depth == 0 {
            let paragraphs = &mut self.document.sections.get_mut(section_idx)?.paragraphs;
            return Some((paragraphs, parent_para_idx));
        }
        let paragraphs = self
            .get_cell_paragraphs_mut_by_path(section_idx, parent_para_idx, &path[..depth])
            .ok()?;
        Some((paragraphs, path[depth - 1].2))
    }

    /// 경로 `depth`번째 표의 높이를 `declared`에서 `height`로 적는다. 글자처럼 취급 표는
    /// 놓인 저장 줄과 같은 컨테이너 뒤 문단 vpos를, 문단 기준 위아래 배치 표는 표 아래
    /// 저장 줄과 뒤 문단 vpos를 같은 차이만큼 옮긴다.
    fn settle_path_table_height(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        depth: usize,
        declared: i64,
        height: i64,
    ) {
        let Ok(height_hu) = u32::try_from(height) else {
            return;
        };
        let Some((paragraphs, host_idx)) =
            self.path_host_paragraphs(section_idx, parent_para_idx, path, depth)
        else {
            return;
        };
        let control_idx = path[depth].0;
        let treat_as_char = matches!(
            paragraphs.get(host_idx).and_then(|para| para.controls.get(control_idx)),
            Some(Control::Table(table)) if table.common.treat_as_char && table.caption.is_none()
        );
        let moved = if treat_as_char {
            move_host_row(paragraphs, host_idx, control_idx, declared, height)
        } else {
            move_block_below(paragraphs, host_idx, control_idx, declared, height)
        };
        if let Some(Control::Table(table)) = paragraphs
            .get_mut(host_idx)
            .and_then(|para| para.controls.get_mut(control_idx))
        {
            if i64::from(table.common.height) != height {
                table.sync_ctrl_height(height_hu);
            }
        }
        if depth > 0 && moved.is_none() {
            let host = &path[..depth];
            self.reflow_cell_paragraph_by_path(section_idx, parent_para_idx, host, host_idx);
            self.recalculate_cell_paragraph_vpos_by_path(
                section_idx,
                parent_para_idx,
                host,
                host_idx,
                None,
            );
        }
    }

    /// `reflow`가 고른 칸(칸 번호, 문단 수).
    pub(super) fn reflow_targets(table: &Table, reflow: Reflow) -> Vec<(usize, usize)> {
        match reflow {
            Reflow::None => Vec::new(),
            Reflow::Cell(row, col) => table
                .cells
                .iter()
                .position(|c| c.row == row && c.col == col)
                .map(|i| vec![(i, table.cells[i].paragraphs.len())])
                .unwrap_or_default(),
            Reflow::Stale => {
                let metrics = Self::table_cell_reflow_metrics(table);
                table
                    .cells
                    .iter()
                    .enumerate()
                    .filter(|(i, cell)| {
                        metrics.get(*i).is_some_and(|frame| {
                            cell.paragraphs
                                .iter()
                                .flat_map(|p| &p.line_segs)
                                .any(|seg| i64::from(seg.segment_width) > i64::from(frame.width))
                        })
                    })
                    .map(|(i, cell)| (i, cell.paragraphs.len()))
                    .collect()
            }
            Reflow::All => table
                .cells
                .iter()
                .enumerate()
                .map(|(i, cell)| (i, cell.paragraphs.len()))
                .collect(),
        }
    }

    /// 경로 표의 `cells`(칸 번호, 문단 수)를 다시 짜고 칸마다 줄 위치를 처음부터 쌓는다.
    pub(super) fn reflow_cells_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        cells: &[(usize, usize)],
    ) {
        let depth = path.len() - 1;
        let control = path[depth].0;
        let mut cell_path = path.to_vec();
        for &(cell, count) in cells {
            for para in 0..count {
                cell_path[depth] = (control, cell, para);
                self.reflow_cell_paragraph_by_path(section_idx, parent_para_idx, &cell_path, para);
            }
            cell_path[depth] = (control, cell, 0);
            self.rebuild_cell_vpos_ladder_by_path(section_idx, parent_para_idx, &cell_path);
        }
    }

    /// 경로 표의 `cells`(칸 번호, 문단 수)를 다시 짜고 칸마다 줄 위치를 처음부터 쌓은 뒤, 표를 담은
    /// 칸 문단과 구역을 다시 조판한다. 깊이 2 이상 경로만 받는다.
    pub(crate) fn relayout_table_cells_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        cells: &[(usize, usize)],
    ) {
        let depth = path.len() - 1;
        self.reflow_cells_by_path(section_idx, parent_para_idx, path, cells);
        // 표를 담은 칸(머리말·꼬리말) 문단의 줄 높이와 뒤 문단 위치도 표 크기를 따른다.
        let container = &path[..depth];
        let host = container[depth - 1].2;
        self.reflow_cell_paragraph_by_path(section_idx, parent_para_idx, container, host);
        self.recalculate_cell_paragraph_vpos_by_path(
            section_idx,
            parent_para_idx,
            container,
            host,
            None,
        );
        self.finish_path_layout(section_idx, parent_para_idx, path);
    }

    fn finish_path_layout(&mut self, section_idx: usize, parent_para_idx: usize, path: &CellPath) {
        self.mark_cell_control_dirty(section_idx, parent_para_idx, path[0].0);
        self.document.sections[section_idx].raw_stream = None;
        self.recompose_section(section_idx);
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();
    }

    pub(super) fn nested_table_properties_changed(
        &mut self,
        section: usize,
        para: usize,
        path: &CellPath,
    ) {
        if path.len() > 1 {
            self.mark_cell_control_dirty(section, para, path[0].0);
            self.table_path_event(section, para, path);
        }
    }

    fn table_path_event(&mut self, section: usize, para: usize, path: &[(usize, usize, usize)]) {
        self.event_log.push(DocumentEvent::CellTextChanged {
            section,
            para,
            ctrl: path[0].0,
            cell: path[0].1,
        });
    }

    /// 경로의 표에 줄(`row`)·칸(`column`)을 넣거나 지운다. `after`는 아래·오른쪽에 넣기다.
    /// 반환: `{"ok":true,"rowCount":..,"colCount":..}` (평면 API와 같다).
    pub fn edit_table_lines_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        row: bool,
        delete: bool,
        index: u16,
        after: bool,
    ) -> Result<String, HwpError> {
        let Some(&(control_idx, _, _)) = path.first() else {
            return Err(HwpError::RenderError("경로가 비어있습니다".into()));
        };
        if path.len() == 1 {
            let (s, p, c) = (section_idx, parent_para_idx, control_idx);
            return match (row, delete) {
                (true, false) => self.insert_table_row_native(s, p, c, index, after),
                (false, false) => self.insert_table_column_native(s, p, c, index, after),
                (true, true) => self.delete_table_row_native(s, p, c, index),
                (false, true) => self.delete_table_column_native(s, p, c, index),
            };
        }
        let (rows, cols, _) = self.edit_table_by_path(
            section_idx,
            parent_para_idx,
            path,
            false,
            Reflow::None,
            |table| match (row, delete) {
                (true, false) => table.insert_row_inheriting(index, after, |_, _| {}),
                (false, false) => table.insert_column_inheriting(index, after, |_, _| {}),
                (true, true) => table.delete_row(index),
                (false, true) => table.delete_column(index),
            },
        )?;
        self.table_path_event(section_idx, parent_para_idx, path);
        Ok(json_ok_with(&format!(
            "\"rowCount\":{},\"colCount\":{}",
            rows, cols
        )))
    }

    /// 경로의 표에서 `(start_row, start_col)`~`(end_row, end_col)` 칸을 합친다.
    /// 반환: `{"ok":true,"cellCount":..}`.
    #[allow(clippy::too_many_arguments)]
    pub fn merge_table_cells_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        start_row: u16,
        start_col: u16,
        end_row: u16,
        end_col: u16,
    ) -> Result<String, HwpError> {
        let Some(&(control_idx, _, _)) = path.first() else {
            return Err(HwpError::RenderError("경로가 비어있습니다".into()));
        };
        if path.len() == 1 {
            return self.merge_table_cells_native(
                section_idx,
                parent_para_idx,
                control_idx,
                start_row,
                start_col,
                end_row,
                end_col,
            );
        }
        let (_, _, cells) = self.edit_table_by_path(
            section_idx,
            parent_para_idx,
            path,
            true,
            Reflow::Cell(start_row, start_col),
            |table| table.merge_cells(start_row, start_col, end_row, end_col),
        )?;
        self.table_path_event(section_idx, parent_para_idx, path);
        Ok(json_ok_with(&format!("\"cellCount\":{}", cells)))
    }

    /// 경로의 표에서 칸 하나(`range`가 한 칸)나 칸 범위를 `n_rows`줄 × `m_cols`칸으로 나눈다.
    /// `merge_first`는 한 칸 나누기에서 병합 칸을 먼저 푼다(`splitTableCellInto`와 같다).
    /// 반환: `{"ok":true,"cellCount":..}`.
    #[allow(clippy::too_many_arguments)]
    pub fn split_table_cells_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        range: (u16, u16, u16, u16),
        n_rows: u16,
        m_cols: u16,
        equal_row_height: bool,
        merge_first: bool,
    ) -> Result<String, HwpError> {
        let Some(&(control_idx, _, _)) = path.first() else {
            return Err(HwpError::RenderError("경로가 비어있습니다".into()));
        };
        let (start_row, start_col, end_row, end_col) = range;
        let single = start_row == end_row && start_col == end_col;
        if path.len() == 1 {
            return if single {
                self.split_table_cell_into_native(
                    section_idx,
                    parent_para_idx,
                    control_idx,
                    start_row,
                    start_col,
                    n_rows,
                    m_cols,
                    equal_row_height,
                    merge_first,
                )
            } else {
                self.split_table_cells_in_range_native(
                    section_idx,
                    parent_para_idx,
                    control_idx,
                    start_row,
                    start_col,
                    end_row,
                    end_col,
                    n_rows,
                    m_cols,
                    equal_row_height,
                )
            };
        }
        let (_, _, cells) = self.edit_table_by_path(
            section_idx,
            parent_para_idx,
            path,
            n_rows != 1 || m_cols != 1,
            Reflow::Stale,
            |table| {
                if single {
                    table.split_cell_into(
                        start_row,
                        start_col,
                        n_rows,
                        m_cols,
                        equal_row_height,
                        merge_first,
                    )
                } else {
                    table.split_cells_in_range(
                        start_row,
                        start_col,
                        end_row,
                        end_col,
                        n_rows,
                        m_cols,
                        equal_row_height,
                    )
                }
            },
        )?;
        self.table_path_event(section_idx, parent_para_idx, path);
        Ok(json_ok_with(&format!("\"cellCount\":{}", cells)))
    }

    /// 경로의 칸(머리말·꼬리말) 문단 스타일 번호.
    pub fn get_cell_style_at_by_path(
        &self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
    ) -> Result<usize, HwpError> {
        Ok(self
            .resolve_paragraph_by_path(section_idx, parent_para_idx, path)?
            .style_id as usize)
    }

    /// 경로의 칸(머리말·꼬리말) 문단에 스타일을 준다. 문단 스타일은 `apply_cell_style_native`처럼
    /// 직접 고친 문단 모양을 지키고 스타일 글자 모양을 바꾸며, 글자 스타일은 문단 글 전체에 준다.
    pub fn apply_cell_style_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        style_id: usize,
    ) -> Result<String, HwpError> {
        let Some(&(control_idx, cell_idx, cell_para_idx)) = path.first() else {
            return Err(HwpError::RenderError("경로가 비어있습니다".into()));
        };
        // 머리말·꼬리말·각주·미주는 셀 번호 API가 받지 않으므로 아래 경로 갈래로 간다.
        if path.len() == 1
            && self
                .get_cell_paragraph_ref(
                    section_idx,
                    parent_para_idx,
                    control_idx,
                    cell_idx,
                    cell_para_idx,
                )
                .is_some()
        {
            return self.apply_cell_style_native(
                section_idx,
                parent_para_idx,
                control_idx,
                cell_idx,
                cell_para_idx,
                style_id,
            );
        }
        let style = self
            .document
            .doc_info
            .styles
            .get(style_id)
            .cloned()
            .ok_or_else(|| HwpError::RenderError(format!("스타일 {} 범위 초과", style_id)))?;
        let char_shape = style.char_shape_id as u32;
        let (current_style, current_shape) = {
            let para = self.resolve_paragraph_by_path(section_idx, parent_para_idx, path)?;
            (para.style_id, para.para_shape_id)
        };
        let old_style = self
            .document
            .doc_info
            .styles
            .get(current_style as usize)
            .cloned();
        if style.style_type == 1 {
            let para = self.get_cell_paragraph_mut_by_path(section_idx, parent_para_idx, path)?;
            para.apply_char_shape_to_entire_text(char_shape);
            let len = para.text.chars().count();
            para.set_char_style_range(0, len, Some(style_id as u32));
            para.invalidate_layout_inputs();
        } else {
            let para_shape = match old_style.as_ref() {
                Some(old) if current_shape != old.para_shape_id => self
                    .style_para_shape_keeping_overrides(style_id, old.para_shape_id, current_shape),
                _ => self.resolve_style_para_shape_id(style_id, current_shape),
            };
            // 문단 모양 번호는 경로판 setter가 바꾸며 다시 짠다(줄 원점·번호 표지 포함).
            self.set_cell_para_shape_id_by_path(section_idx, parent_para_idx, path, para_shape)?;
            let para = self.get_cell_paragraph_mut_by_path(section_idx, parent_para_idx, path)?;
            para.style_id = style_id as u8;
            match old_style {
                Some(old) => para.replace_style_char_shape_preserving_overrides(
                    old.char_shape_id as u32,
                    char_shape,
                ),
                None => para.set_single_char_shape(char_shape),
            }
            para.invalidate_layout_inputs();
        }
        let inner = path[path.len() - 1].2;
        self.reflow_cell_paragraph_by_path(section_idx, parent_para_idx, path, inner);
        self.recalculate_cell_paragraph_vpos_by_path(
            section_idx,
            parent_para_idx,
            path,
            inner,
            None,
        );
        self.mark_cell_control_dirty(section_idx, parent_para_idx, control_idx);
        self.document.sections[section_idx].raw_stream = None;
        self.rebuild_section_deferred_in_batch(section_idx);
        self.event_log.push(DocumentEvent::ParaFormatChanged {
            section: section_idx,
            para: parent_para_idx,
        });
        Ok("{\"ok\":true}".into())
    }

    /// 경로의 칸 블록 너비·높이를 같게 맞춘다(`equalizeTableCellSizes`의 경로판). 깊이 1이면 평면
    /// API다. 칸 안 표의 높이는 그려진 칸 상자(`getTableCellBboxesByPath`)로 잰 줄 높이를 쓴다.
    pub fn equalize_table_cell_sizes_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        block: (u16, u16, u16, u16),
        axis: crate::model::table::CellSizeAxis,
    ) -> Result<String, HwpError> {
        use crate::model::table::CellSizeAxis;
        let Some(&(control_idx, _, _)) = path.first() else {
            return Err(HwpError::RenderError("경로가 비어있습니다".into()));
        };
        if path.len() == 1 {
            return self.equalize_table_cell_sizes_native(
                section_idx,
                parent_para_idx,
                control_idx,
                block,
                axis,
            );
        }
        let bounds = match axis {
            CellSizeAxis::Width => {
                let table = self.resolve_table_by_path(section_idx, parent_para_idx, path)?;
                table
                    .column_bounds()
                    .unwrap_or_else(|| self.drawn_column_bounds(table))
            }
            CellSizeAxis::Height => {
                self.drawn_row_bounds_by_path(section_idx, parent_para_idx, path)?
            }
        };
        let mut moved_to = Vec::new();
        let (rows, cols, _) = self.edit_table_by_path(
            section_idx,
            parent_para_idx,
            path,
            true,
            Reflow::All,
            |table| {
                moved_to = table.equalize_cell_block(axis, block, &bounds)?.0;
                Ok(())
            },
        )?;
        // 재측정이 바깥 표의 직전 행 배분을 하한으로 쓰지 않게 버린다(평면 API와 같다).
        if let Some(measured) = self.measured_sections.get_mut(section_idx) {
            measured
                .tables
                .retain(|t| t.para_index != parent_para_idx || t.control_index != control_idx);
        }
        self.recompose_section(section_idx);
        self.paginate_if_needed();
        self.table_path_event(section_idx, parent_para_idx, path);
        let moved_to: Vec<String> = moved_to.iter().map(usize::to_string).collect();
        Ok(json_ok_with(&format!(
            "\"rowCount\":{},\"colCount\":{},\"cellMap\":[{}]",
            rows,
            cols,
            moved_to.join(",")
        )))
    }

    /// 칸 안 표의 그려진 줄 경계(HWPUNIT, 0부터 누적). 줄마다 그 줄에서 시작하는 칸의 위 끝을 쓴다.
    fn drawn_row_bounds_by_path(
        &self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
    ) -> Result<Vec<i64>, HwpError> {
        let fail = || {
            HwpError::RenderError("표의 행 높이를 재지 못해 셀 높이를 같게 맞출 수 없습니다".into())
        };
        let row_count = usize::from(
            self.resolve_table_by_path(section_idx, parent_para_idx, path)?
                .row_count,
        );
        let path_json = serde_json::to_string(
            &path
                .iter()
                .map(|&(c, i, p)| serde_json::json!({"controlIndex": c, "cellIndex": i, "cellParaIndex": p}))
                .collect::<Vec<_>>(),
        )
        .map_err(|_| fail())?;
        let boxes: Vec<serde_json::Value> = serde_json::from_str(
            &self.get_table_cell_bboxes_by_path_native(section_idx, parent_para_idx, &path_json)?,
        )
        .map_err(|_| fail())?;
        let num = |b: &serde_json::Value, k: &str| b[k].as_f64();
        let page = boxes.first().and_then(|b| b["pageIndex"].as_u64());
        let mut tops = vec![None; row_count];
        let mut bottom = f64::MIN;
        for b in boxes.iter().filter(|b| b["pageIndex"].as_u64() == page) {
            let (Some(row), Some(y), Some(h)) = (b["row"].as_u64(), num(b, "y"), num(b, "h"))
            else {
                return Err(fail());
            };
            let top = tops.get_mut(row as usize).ok_or_else(fail)?;
            *top = Some(top.map_or(y, |t: f64| t.min(y)));
            bottom = bottom.max(y + h);
        }
        let tops: Vec<f64> = tops.into_iter().collect::<Option<_>>().ok_or_else(fail)?;
        let origin = tops[0];
        let to_hu = |px: f64| ((px - origin) * 7200.0 / self.dpi).round() as i64;
        let mut bounds: Vec<i64> = tops.iter().map(|&t| to_hu(t)).collect();
        bounds.push(to_hu(bottom));
        Ok(bounds)
    }

    /// 경로의 표에서 칸 블록만 남긴 표(한컴 셀 블록 복사)를 만든다.
    fn table_cell_block_by_path(
        &self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        (start_row, start_col, end_row, end_col): (u16, u16, u16, u16),
    ) -> Result<Table, HwpError> {
        self.resolve_table_by_path(section_idx, parent_para_idx, path)?
            .cell_block(start_row, start_col, end_row, end_col)
            .map_err(HwpError::RenderError)
    }

    /// 경로 표의 칸 블록을 블록만 남긴 새 표로 내부 클립보드에 복사한다(`copyTableCells`의 경로판).
    /// 반환: `{"ok":true,"text":".."}`.
    pub fn copy_table_cells_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        range: (u16, u16, u16, u16),
    ) -> Result<String, HwpError> {
        let block = self.table_cell_block_by_path(section_idx, parent_para_idx, path, range)?;
        let mut cells: Vec<_> = block.cells.iter().collect();
        cells.sort_by_key(|cell| (cell.row, cell.col));
        // 한컴 12.30처럼 표 앞 줄바꿈 뒤에 셀 문단마다 한 줄씩 CRLF로 끝낸다.
        let mut text = String::from("\r\n");
        for paragraph in cells.iter().flat_map(|cell| &cell.paragraphs) {
            text.push_str(&paragraph.text);
            text.push_str("\r\n");
        }
        // 클립보드 문단(글자 모양·문단 모양·컨트롤 자료)은 표 복사와 같게 만들고 표만 블록으로 바꾼다.
        let depth = path.len() - 1;
        self.copy_control_native(section_idx, parent_para_idx, &path[..depth], path[depth].0)?;
        if let Some(clipboard) = self.clipboard.as_mut() {
            clipboard.paragraphs[0].controls[0] =
                crate::model::control::Control::Table(Box::new(block));
            clipboard.plain_text = text.clone();
        }
        Ok(json_ok_with(&format!(
            "\"text\":\"{}\"",
            crate::document_core::helpers::json_escape(&text)
        )))
    }

    /// 경로 표의 칸 블록을 블록만 남긴 표의 HTML로 내보낸다(`exportTableCellsHtml`의 경로판).
    pub fn export_table_cells_html_by_path(
        &self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        range: (u16, u16, u16, u16),
    ) -> Result<String, HwpError> {
        let block = crate::model::control::Control::Table(Box::new(
            self.table_cell_block_by_path(section_idx, parent_para_idx, path, range)?,
        ));
        let mut html = String::from("<html><body>\n<!--StartFragment-->\n");
        html.push_str(&self.control_to_html(&block, 0));
        html.push_str("<!--EndFragment-->\n</body></html>");
        crate::document_core::html_table_import::validate_html_common(&html)?;
        Ok(html)
    }

    /// 경로 표의 칸 범위를 행/열 바꿈 복사 버퍼에 담는다(`copyTableCellsTransposed`의 경로판).
    pub fn copy_table_cells_transposed_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        (start_row, start_col, end_row, end_col): (u16, u16, u16, u16),
    ) -> Result<String, HwpError> {
        let data = self
            .resolve_table_mut_by_cell_path(section_idx, parent_para_idx, path)?
            .copy_transpose_range(start_row, start_col, end_row, end_col)
            .map_err(HwpError::RenderError)?;
        let (rows, cols) = (data.source_rows, data.source_cols);
        self.table_transpose_clipboard = Some(TableTransposeClipboard { data });
        Ok(transpose_json(rows, cols))
    }

    /// 행/열 바꿈 복사 버퍼를 경로 표의 (`start_row`, `start_col`)부터 붙인다(`pasteTableCellsTransposed`).
    pub fn paste_table_cells_transposed_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        start_row: u16,
        start_col: u16,
    ) -> Result<String, HwpError> {
        let Some(&(control_idx, _, _)) = path.first() else {
            return Err(HwpError::RenderError("경로가 비어있습니다".into()));
        };
        if path.len() == 1 {
            return self.paste_table_cells_transposed_native(
                section_idx,
                parent_para_idx,
                control_idx,
                start_row,
                start_col,
            );
        }
        let data = self
            .table_transpose_clipboard
            .as_ref()
            .ok_or_else(|| HwpError::RenderError("행/열 바꿈 복사 데이터가 없습니다".into()))?
            .data
            .clone();
        let changed = self
            .resolve_table_mut_by_cell_path(section_idx, parent_para_idx, path)?
            .paste_transposed_cells(start_row, start_col, &data)?;
        self.relayout_table_cells_by_path(section_idx, parent_para_idx, path, &changed);
        self.table_path_event(section_idx, parent_para_idx, path);
        Ok(transpose_json(data.source_rows, data.source_cols))
    }

    /// 경로 표 전체의 행과 열을 제자리에서 바꾼다(`transposeTableCellsInPlace`의 경로판).
    pub fn transpose_table_cells_in_place_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
    ) -> Result<String, HwpError> {
        let Some(&(control_idx, _, _)) = path.first() else {
            return Err(HwpError::RenderError("경로가 비어있습니다".into()));
        };
        if path.len() == 1 {
            return self.transpose_table_cells_in_place_native(
                section_idx,
                parent_para_idx,
                control_idx,
            );
        }
        let table = self.resolve_table_mut_by_cell_path(section_idx, parent_para_idx, path)?;
        let (rows, cols) = (table.row_count, table.col_count);
        let changed = table
            .transpose_table_in_place()
            .map_err(HwpError::RenderError)?;
        self.relayout_table_cells_by_path(section_idx, parent_para_idx, path, &changed);
        self.table_path_event(section_idx, parent_para_idx, path);
        Ok(transpose_json(rows, cols))
    }

    /// 경로의 표(칸 안의 표·머리말/꼬리말 표)를 `at_row` 줄에서 둘로 나눈다(`splitTable`의 경로판).
    /// 뒤 표는 표를 담은 칸 문단 목록에서 빈 문단 하나 건너 새 문단에 놓인다. 깊이 1이면 평면 API다.
    /// devel #9146처럼 앞·뒤 표 높이(sz)는 편집 전 높이에 각 표의 행 내용 높이가 달라진 만큼을
    /// 더하고, 그 칸을 품은 표들의 높이를 안쪽에서 바깥쪽으로 맞춘다. 개체로 그린 칸 테두리가 있는
    /// 표는 거절한다.
    /// 반환: `{"ok":true,"frontRows":..,"backCellParaIdx":..,"backParaIdx":..}` — 경로판의 두 번호는
    /// 같은 값으로, 뒤 표가 든 칸 문단 번호다(`backParaIdx`는 앱이 읽는 이름이다).
    pub fn split_table_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        at_row: u16,
    ) -> Result<String, HwpError> {
        let Some(&(control_idx, _, _)) = path.last() else {
            return Err(HwpError::RenderError("경로가 비어있습니다".into()));
        };
        if path.len() == 1 {
            return self.split_table_native(section_idx, parent_para_idx, control_idx, at_row);
        }
        if self.check_nested_border_paint(section_idx, parent_para_idx, path, None)? {
            return Err(HwpError::refusal(DRAWN_BORDERS));
        }
        let depth = path.len() - 1;
        let container = &path[..depth];
        let host = container[depth - 1].2;
        let (para_shape, char_shape) = {
            let para = self.resolve_paragraph_by_path(section_idx, parent_para_idx, container)?;
            (
                para.para_shape_id,
                para.char_shapes.first().map_or(0, |cs| cs.char_shape_id),
            )
        };
        let original = self
            .resolve_table_by_path(section_idx, parent_para_idx, path)?
            .clone();
        let back_id = crate::model::identity::next_instance_id(&self.document)?;
        // 사본을 나눠 거절할 때 문서를 바꾸지 않는다.
        let mut front = original.clone();
        let mut back = super::table_ops::split_table_rows(&mut front, at_row, back_id)?;
        let measurer = self.table_content_measurer();
        let declared = i64::from(original.common.height);
        let whole = self.detached_table_content(&measurer, &original);
        for table in [&mut front, &mut back] {
            let change = self.detached_table_content(&measurer, table) - whole;
            if let Ok(height) = u32::try_from(declared + change) {
                table.sync_ctrl_height(height);
            }
        }
        let before = self.path_heights_before(section_idx, parent_para_idx, container, &measurer);
        self.document.sections[section_idx].raw_stream = None;
        let [mut between, mut back_para] =
            super::table_ops::split_table_paragraphs(para_shape, char_shape, back);
        let paras =
            self.get_cell_paragraphs_mut_by_path(section_idx, parent_para_idx, container)?;
        paras[host].controls[control_idx] = Control::Table(Box::new(front));
        // 끼운 문단의 vpos가 0이면 칸 vpos 재계산이 칸 조각 시작으로 보고 멈추므로 앞 표 문단의
        // vpos에서 잇는다(devel #9146).
        let vpos = paras[host]
            .line_segs
            .first()
            .map_or(0, |line| line.vertical_pos);
        for para in [&mut between, &mut back_para] {
            for line in &mut para.line_segs {
                line.vertical_pos = vpos;
            }
        }
        paras.insert(host + 1, between);
        paras.insert(host + 2, back_para);
        mark_last_paragraph(paras);
        self.reflow_container_by_path(section_idx, parent_para_idx, container, host..host + 3);
        self.settle_path_heights(section_idx, parent_para_idx, container, &measurer, &before);
        self.finish_path_layout(section_idx, parent_para_idx, container);
        self.table_path_event(section_idx, parent_para_idx, path);
        Ok(json_ok_with(&format!(
            "\"frontRows\":{},\"backCellParaIdx\":{},\"backParaIdx\":{}",
            at_row,
            host + 2,
            host + 2
        )))
    }

    /// 경로의 표에 같은 칸 문단 목록의 다음 표를 이어 붙인다(`mergeTableWithNext`의 경로판).
    /// 사이 내용 규칙은 본문과 같다. 깊이 1이면 평면 API다. devel #9146처럼 붙인 표 높이(sz)는 앞
    /// 표 높이에 행 내용이 늘어난 만큼을 더하고 그 칸을 품은 표들을 맞추며, 앞·뒤 표 어느 쪽이든
    /// 개체로 그린 칸 테두리가 있으면 거절한다. 반환: `{"ok":true,"rowCount":..}`.
    pub fn merge_table_with_next_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
    ) -> Result<String, HwpError> {
        let Some(&(control_idx, _, _)) = path.last() else {
            return Err(HwpError::RenderError("경로가 비어있습니다".into()));
        };
        if path.len() == 1 {
            return self.merge_table_with_next_native(section_idx, parent_para_idx, control_idx);
        }
        if self.check_nested_border_paint(section_idx, parent_para_idx, path, None)? {
            return Err(HwpError::refusal(DRAWN_BORDERS));
        }
        let depth = path.len() - 1;
        let container = &path[..depth];
        let host = container[depth - 1].2;
        let front = self
            .resolve_table_by_path(section_idx, parent_para_idx, path)?
            .clone();
        let front_rows = front.row_count;
        let (back_para, back_ctrl, back_rows, back_max_row) = {
            let paras =
                self.get_cell_paragraphs_mut_by_path(section_idx, parent_para_idx, container)?;
            super::table_ops::next_table_to_attach(paras, host, control_idx)?
        };
        let mut back_path = path.to_vec();
        back_path[depth - 1].2 = back_para;
        back_path[depth] = (back_ctrl, 0, 0);
        if self.check_nested_border_paint(section_idx, parent_para_idx, &back_path, None)? {
            return Err(HwpError::refusal(DRAWN_BORDERS));
        }
        if u32::from(front_rows) + u32::from(back_rows.max(back_max_row)) > u32::from(u16::MAX) {
            return Err(HwpError::refusal(
                "붙인 표의 행 수가 최대치(65535)를 넘습니다",
            ));
        }
        let measurer = self.table_content_measurer();
        let declared = i64::from(front.common.height);
        let front_content = self.detached_table_content(&measurer, &front);
        let before = self.path_heights_before(section_idx, parent_para_idx, container, &measurer);
        self.document.sections[section_idx].raw_stream = None;
        let paras =
            self.get_cell_paragraphs_mut_by_path(section_idx, parent_para_idx, container)?;
        // 재배치 출처 키는 뒤 표 Box의 자리라 떼어 내기 전에 잰다.
        let (back_had_caption, back_reflow_key) = match &paras[back_para].controls[back_ctrl] {
            Control::Table(t) => (
                t.caption.is_some(),
                crate::document_core::TableTextReflowKey::from_table(t.as_ref()),
            ),
            _ => unreachable!("표 컨트롤 위치 확인됨"),
        };
        let (back, keep_back) =
            super::table_ops::take_attached_table(paras, host, back_para, back_ctrl);
        mark_last_paragraph(paras);
        self.render_normalization
            .text_reflowed_tables
            .remove(&back_reflow_key);
        let table = self.resolve_table_mut_by_cell_path(section_idx, parent_para_idx, path)?;
        super::table_ops::append_table_rows(table, back, front_rows);
        let merged = table.clone();
        let rows = merged.row_count;
        let change = self.detached_table_content(&measurer, &merged) - front_content;
        if let Ok(height) = u32::try_from(declared + change) {
            self.resolve_table_mut_by_cell_path(section_idx, parent_para_idx, path)?
                .sync_ctrl_height(height);
        }
        self.reflow_attached_caption(section_idx, parent_para_idx, path, back_had_caption)?;
        let relaid = if keep_back { host + 2 } else { host + 1 };
        self.reflow_container_by_path(section_idx, parent_para_idx, container, host..relaid);
        self.settle_path_heights(section_idx, parent_para_idx, container, &measurer, &before);
        self.finish_path_layout(section_idx, parent_para_idx, container);
        self.table_path_event(section_idx, parent_para_idx, path);
        Ok(json_ok_with(&format!("\"rowCount\":{}", rows)))
    }

    /// 경로가 가리키는 표의 행 내용 높이(HWPUNIT). 측정기는 행을 표 높이(sz)까지 늘려
    /// 재므로 표 높이를 0으로 둔 사본을 잰다(`path_table_content`와 같은 방식).
    fn detached_table_content(
        &self,
        measurer: &crate::renderer::height_measurer::HeightMeasurer,
        table: &Table,
    ) -> i64 {
        let mut table = table.clone();
        table.common.height = 0;
        self.table_content_height(measurer, &table)
    }

    /// 경로의 표 위치 오프셋을 옮긴다(`moveTableOffset`의 경로판). 칸 안 표는 칸 문단을 바꿔 가며
    /// 옮기지 않고 오프셋만 고친다. 깊이 1이면 평면 API다. 반환: `{"ok":true}`.
    pub fn move_table_offset_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        delta_h: i32,
        delta_v: i32,
    ) -> Result<String, HwpError> {
        let Some(&(control_idx, _, _)) = path.last() else {
            return Err(HwpError::RenderError("경로가 비어있습니다".into()));
        };
        if path.len() == 1 {
            return self.move_table_offset_native(
                section_idx,
                parent_para_idx,
                control_idx,
                delta_h,
                delta_v,
            );
        }
        let table = self.resolve_table_mut_by_cell_path(section_idx, parent_para_idx, path)?;
        super::table_ops::shift_table_offset(table, delta_h, delta_v);
        self.document.sections[section_idx].raw_stream = None;
        self.relayout_table_cells_by_path(section_idx, parent_para_idx, path, &[]);
        self.table_path_event(section_idx, parent_para_idx, path);
        Ok("{\"ok\":true}".into())
    }

    /// 경로의 표를 `edit`로 고친 뒤 모든 칸을 다시 짠다. 엔진 밖(래퍼 crate의 표 뒤집기)에서 칸 안
    /// 표·머리말/꼬리말 표를 고칠 때 쓴다. 깊이 2 이상 경로만 받는다.
    pub fn edit_nested_table_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        edit: impl FnOnce(&mut Table) -> Result<(), String>,
    ) -> Result<(), HwpError> {
        if path.len() < 2 {
            return Err(HwpError::RenderError("칸 안 표의 경로가 아닙니다".into()));
        }
        self.document.sections[section_idx].raw_stream = None;
        self.edit_table_by_path(section_idx, parent_para_idx, path, false, Reflow::All, edit)?;
        self.table_path_event(section_idx, parent_para_idx, path);
        Ok(())
    }

    /// 한컴 표를 문자열로(표 > 표를 문자열로…). 경로의 표(본문 표·칸 안 표·머리말/꼬리말 표·주석 안 표)
    /// 자리에 줄마다 문단을 하나씩 두고 칸 사이에 `separator`를 넣는다. 셀 문단은 글자 모양·필드·개체를
    /// 지닌 채 옮기고, 줄·문단은 그것을 시작한 셀 문단의 문단 모양을 따른다. 합친 셀은 첫 자리에서 한 번만
    /// 쓰고, 구분자는 앞 칸 끝 글자 모양을 따른다. 표 앞 글이 있으면 첫 줄은 그 문단 모양을 지키고, 표 뒤
    /// 글은 끝 줄에 잇는다.
    /// 반환: `{"ok":true,"paraIdx":<끝 줄 문단>,"charOffset":<끝 줄 글 끝 캐럿 자리>}` — 깊이 1이면 본문
    /// 문단, 아니면 표를 담은 칸(머리말·주석) 문단 번호다.
    pub fn table_to_text_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        separator: &str,
    ) -> Result<String, HwpError> {
        use crate::model::control::Control;
        use crate::model::paragraph::Paragraph;
        let Some(&(control_idx, _, _)) = path.last() else {
            return Err(HwpError::RenderError("경로가 비어있습니다".into()));
        };
        let depth = path.len() - 1;
        let host = if depth == 0 {
            parent_para_idx
        } else {
            path[depth - 1].2
        };
        if self.document.sections.get(section_idx).is_none() {
            return Err(HwpError::RenderError(format!(
                "구역 {} 범위 초과",
                section_idx
            )));
        }
        let paras = if depth == 0 {
            &mut self.document.sections[section_idx].paragraphs
        } else {
            self.get_cell_paragraphs_mut_by_path(section_idx, parent_para_idx, &path[..depth])?
        };
        let para = paras
            .get_mut(host)
            .ok_or_else(|| HwpError::RenderError(format!("문단 {} 범위 초과", host)))?;
        if !matches!(para.controls.get(control_idx), Some(Control::Table(_))) {
            return Err(HwpError::RenderError(
                "지정된 컨트롤이 표가 아닙니다".into(),
            ));
        }
        // 표를 꺼낸 뒤 그 자리에서 나눈다. 앞이 표 앞 글, 뒤가 표 뒤 글이다.
        let at = para.logical_control_positions()[control_idx];
        let Control::Table(table) = para.remove_control(control_idx) else {
            unreachable!("표 컨트롤 위치 확인됨")
        };
        let tail = para.split_at(at);
        let mut head = std::mem::take(para);
        let row_count = table.row_count;
        let mut cells = table.cells;
        cells.sort_by_key(|c| (c.row, c.col));
        let mut lines: Vec<Paragraph> = Vec::new();
        let mut cells = cells.into_iter().peekable();
        for row in 0..row_count {
            // 위에서 합친 셀만 있는 줄도 빈 문단 하나가 된다.
            let mut first_in_row = true;
            while let Some(cell) = cells.next_if(|c| c.row == row) {
                for (p, cell_para) in cell.paragraphs.into_iter().enumerate() {
                    match lines.last_mut() {
                        Some(line) if !first_in_row && p == 0 => {
                            let mut sep = Paragraph::new_empty_like(line);
                            sep.insert_text_at(0, separator);
                            line.merge_from(&sep);
                            line.merge_from(&cell_para);
                        }
                        _ => lines.push(cell_para),
                    }
                    first_in_row = false;
                }
            }
            if first_in_row {
                let template = lines.last().unwrap_or(&head);
                lines.push(Paragraph::new_empty_like(template));
            }
        }
        if lines.is_empty() {
            lines.push(Paragraph::new_empty_like(&head));
        }
        // 첫 줄은 표 앞 글(구역·단 정의 포함)에 잇는다. 표 앞에 글이 없으면 첫 셀 문단의 문단 모양을 쓴다.
        let first = lines.remove(0);
        if at == 0 {
            head.para_shape_id = first.para_shape_id;
            head.style_id = first.style_id;
        }
        head.merge_from(&first);
        lines.insert(0, head);
        let last = lines.last_mut().expect("줄 하나 이상");
        let end = crate::document_core::helpers::logical_paragraph_length(last);
        last.merge_from(&tail);
        let count = lines.len();
        for line in &mut lines {
            line.line_segs.clear();
        }
        paras.splice(host..=host, lines);
        mark_last_paragraph(paras);
        self.document.sections[section_idx].raw_stream = None;
        self.detach_dangling_connectors();
        if depth == 0 {
            for i in host..host + count {
                self.reflow_paragraph(section_idx, i);
            }
            let hwp3 = self.document.layout_profile().hwp3_layout();
            crate::renderer::composer::recalculate_section_vpos(
                &mut self.document.sections[section_idx].paragraphs,
                host,
                Some(host..host + count),
                None,
                &self.styles,
                self.dpi,
                hwp3,
            );
            self.recompose_section(section_idx);
            self.paginate_if_needed();
            self.invalidate_page_tree_cache();
        } else {
            self.relayout_container_by_path(
                section_idx,
                parent_para_idx,
                &path[..depth],
                host..host + count,
            );
        }
        self.event_log.push(DocumentEvent::ParaFormatChanged {
            section: section_idx,
            para: parent_para_idx,
        });
        Ok(json_ok_with(&format!(
            "\"paraIdx\":{},\"charOffset\":{}",
            host + count - 1,
            end
        )))
    }

    /// 칸(머리말·꼬리말) 문단 목록 `container`에서 `paras` 문단을 다시 짜고 그 첫 문단부터 줄 위치를
    /// 다시 쌓은 뒤 구역을 다시 조판한다. 문단을 넣거나 뺀 표 나누기·붙이기가 쓴다.
    fn relayout_container_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        container: &[(usize, usize, usize)],
        paras: std::ops::Range<usize>,
    ) {
        self.reflow_container_by_path(section_idx, parent_para_idx, container, paras);
        self.finish_path_layout(section_idx, parent_para_idx, container);
    }

    /// 칸(머리말·꼬리말) 문단 목록 `container`에서 `paras` 문단을 다시 짜고 그 첫 문단부터 줄 위치를
    /// 다시 쌓는다(조판은 하지 않는다).
    fn reflow_container_by_path(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        container: &[(usize, usize, usize)],
        paras: std::ops::Range<usize>,
    ) {
        let first = paras.start;
        for para in paras {
            self.reflow_cell_paragraph_by_path(section_idx, parent_para_idx, container, para);
        }
        self.recalculate_cell_paragraph_vpos_by_path(
            section_idx,
            parent_para_idx,
            container,
            first,
            None,
        );
    }
}

/// 칸 문단 목록의 끝 표시(char_count MSB)는 마지막 문단에만 둔다.
pub(super) fn mark_last_paragraph(paras: &mut [crate::model::paragraph::Paragraph]) {
    let last = paras.len().saturating_sub(1);
    for (i, p) in paras.iter_mut().enumerate() {
        p.char_count_msb = i == last;
    }
}

fn transpose_json(source_rows: u16, source_cols: u16) -> String {
    json_ok_with(&format!(
        "\"sourceRows\":{},\"sourceCols\":{},\"targetRows\":{},\"targetCols\":{}",
        source_rows, source_cols, source_cols, source_rows
    ))
}
