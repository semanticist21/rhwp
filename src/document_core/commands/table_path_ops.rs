//! 셀 경로로 가리킨 표(칸 안의 표·머리말/꼬리말 표)의 구조 편집과 칸 문단 스타일.
//!
//! 평면 API(`insertTableRow`·`mergeTableCells` …)는 `(구역, 문단, 컨트롤)`로 본문 문단의 표만
//! 짚는다. 칸 안 표의 칸에서 부르면 바깥 표가 바뀐다(upstream #8138). 여기의 경로판은 다른
//! `*ByPath` API와 같은 `(control, cell, cell_para)` 사슬을 받고, 마지막 마디의 컨트롤이 고칠
//! 표다. 첫 마디가 머리말·꼬리말(`cell` 0, `cell_para`는 머리말·꼬리말 문단)이어도 된다.
//! 깊이 1 경로는 평면 API에 그대로 맡긴다.

use super::border_paint_structure::StructureEdit;
use crate::document_core::helpers::json_ok_with;
use crate::document_core::tac_host_rows::{move_block_below, move_host_row};
use crate::document_core::{DocumentCore, TableTransposeClipboard};
use crate::error::HwpError;
use crate::model::border_paint::{outside_binding, valid_paint, PaintRef, Resources};
use crate::model::control::Control;
use crate::model::event::DocumentEvent;
use crate::model::paragraph::Paragraph;
use crate::model::table::CellSplitMode;
use crate::model::table::Table;

type CellPath = [(usize, usize, usize)];

/// [#10403] 표 선언 너비 기준 목표를 칸 너비 합 목표로 바꾼다. 선언 너비와 칸 합이 원래 다르면 그 차이를 둔다.
fn width_target(table: &Table, target: u32) -> i64 {
    let declared = i64::from(table.common.width);
    if declared > 0 {
        i64::from(target) - (declared - super::table_scale::widest_row_width(table))
    } else {
        i64::from(target)
    }
}

/// [#10403] 표 선언 높이 기준 목표를 그려진 줄 합 목표로 바꾼다. 선언 높이와 그려진 높이가 원래 다르면 그 차이를
/// 둔다(`with_path_heights` 가 표 높이를 편집 전 높이 + 내용 변화로 적으므로 그래야 표 높이가 목표와 같아진다).
fn height_target(table: &Table, target: u32, drawn_rows: &[i64]) -> i64 {
    let drawn_total: i64 = drawn_rows.iter().sum();
    if table.common.height > 0 && drawn_total > 0 {
        i64::from(target) - (i64::from(table.common.height) - drawn_total)
    } else {
        i64::from(target)
    }
}

/// [#10403] 표 선언 너비를 적는다(HWP 저장용 원본 바이트 포함).
pub(super) fn set_declared_width(table: &mut Table, width: u32) {
    use crate::model::shape::common_obj_offsets;
    table.common.width = width;
    if table.raw_ctrl_data.len() >= common_obj_offsets::WIDTH.end {
        table.raw_ctrl_data[common_obj_offsets::WIDTH].copy_from_slice(&width.to_le_bytes());
    }
}

fn error(message: impl Into<String>) -> HwpError {
    HwpError::RenderError(message.into())
}

/// 복사한 표의 글. 한컴 12.30처럼 표 앞 줄바꿈 뒤에 셀 문단마다 한 줄씩 CRLF로 끝내고, 안쪽 표의 글도 놓인 자리에
/// 같은 꼴로 넣는다. 수식은 한컴도 넣지 않는다.
fn copied_table_text(table: &Table) -> String {
    let mut cells: Vec<_> = table.cells.iter().collect();
    cells.sort_by_key(|cell| (cell.row, cell.col));
    let mut text = String::from("\r\n");
    for paragraph in cells.iter().flat_map(|cell| &cell.paragraphs) {
        let mut chars = paragraph.text.chars();
        let mut from = 0;
        for (control, at) in (paragraph.controls.iter()).zip(paragraph.control_text_positions()) {
            if let Control::Table(inner) = control {
                text.extend(chars.by_ref().take(at.saturating_sub(from)));
                from = from.max(at);
                text.push_str(&copied_table_text(inner));
            }
        }
        text.extend(chars);
        text.push_str("\r\n");
    }
    text
}

/// 문단 `para` 의 `control_idx` 표가 놓인 저장 줄에 다른 글자처럼 취급 개체(수식·각주 등)도 있는가.
fn shares_stored_line(para: &Paragraph, control_idx: usize) -> bool {
    use crate::renderer::layout::control_line_seg_index;
    let Some(row) = control_line_seg_index(para, control_idx) else {
        return false;
    };
    para.controls.iter().enumerate().any(|(index, control)| {
        index != control_idx
            && control.is_logical_inline()
            && control_line_seg_index(para, index) == Some(row)
    })
}

/// 칸을 옮기는 편집(합치기·나누기) 뒤 어느 칸을 다시 짤지.
#[derive(Clone, Copy)]
pub(super) enum Reflow {
    /// 줄·칸 넣기·지우기: 다시 짜지 않는다(평면 API와 같다). 칸을 지우면 그 칸에 걸쳐 좁아진 병합 셀을 나눈 칸처럼,
    /// 칸을 넣으면 그 칸에 걸쳐 넓어진 병합 셀을 다시 짠다(한글 2024).
    Lines(StructureEdit),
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

    /// 줄을 그대로 옮길 때 칸의 폭·높이와 안 여백은 바뀌지 않는다. 표 밖에 따로 그린 선은
    /// 원래 표와 쪽 좌표에 매여 있어 줄과 함께 옮길 수 없다.
    fn check_nested_row_paint(
        &self,
        si: usize,
        pi: usize,
        path: &CellPath,
    ) -> Result<bool, HwpError> {
        let painted = self.check_nested_border_paint(si, pi, path, None)?;
        let table = self.resolve_table_by_path(si, pi, path)?;
        let parent = self.resolve_paragraph_by_path(si, pi, &path[..path.len() - 1])?;
        if parent
            .controls
            .iter()
            .filter_map(PaintRef::from_control)
            .filter_map(outside_binding)
            .any(|v| v.0 == table.common.instance_id)
        {
            return Err(HwpError::RenderError(
                "표 밖에 그린 테두리 그림을 줄과 함께 옮길 수 없습니다".into(),
            ));
        }
        Ok(painted)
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
        let body = parent_para_idx != crate::document_core::MASTER_PAGE_ROOT_PARA;
        let renumber =
            body && matches!(reflow, Reflow::Lines(line) if line.affects_object_numbers(table));
        let renumber_notes =
            body && matches!(reflow, Reflow::Lines(line) if line.affects_note_numbers(table));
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
        if let Some(&Some((declared, _))) = before.first() {
            let host = (section_idx, parent_para_idx, path[0].0);
            self.follow_structure_height(host, declared, None, None);
        }
        if renumber {
            self.refresh_object_numbers(None);
        }
        if renumber_notes {
            self.renumber_notes(section_idx);
        }
        self.finish_path_layout(section_idx, parent_para_idx, path);
        Ok(counts)
    }

    /// `path`의 각 단계 표의 (편집 전 높이, 행 내용 높이). `settle_path_heights`가 편집 뒤에 쓴다.
    pub(super) fn path_heights_before(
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
    pub(super) fn settle_path_heights(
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
    pub(in crate::document_core) fn path_table_content(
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
            if paragraphs
                .get(host_idx)
                .is_some_and(|para| shares_stored_line(para, control_idx))
            {
                None
            } else {
                move_host_row(paragraphs, host_idx, control_idx, declared, height)
            }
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
            let before = self
                .path_host_paragraphs(section_idx, parent_para_idx, path, depth)
                .and_then(|(paragraphs, host_idx)| paragraphs.get(host_idx).cloned());
            self.reflow_cell_paragraph_by_path(section_idx, parent_para_idx, host, host_idx);
            // 표 높이만 바뀌고 호스트 줄이 그대로면 그 줄은 여전히 저장 줄이다. 편집한 줄로 표시하면
            // 바깥 표 전체의 저장 자리가 풀려 표가 한 줄 아래에 그려지고 끝 줄이 칸 밖으로 잘린다.
            if let Some((paragraph, before)) = self
                .path_host_paragraphs(section_idx, parent_para_idx, path, depth)
                .and_then(|(paragraphs, host_idx)| paragraphs.get_mut(host_idx))
                .zip(before)
                .filter(|(paragraph, before)| paragraph.line_segs == before.line_segs)
            {
                *paragraph = before;
            }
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
            Reflow::Lines(StructureEdit::InsertColumn(column, after)) => {
                let inserted = u32::from(column) + u32::from(after);
                (table.cells.iter().enumerate())
                    .filter(|(_, cell)| {
                        let start = u32::from(cell.col);
                        start < inserted && inserted + 1 < start + u32::from(cell.col_span)
                    })
                    .map(|(i, cell)| (i, cell.paragraphs.len()))
                    .collect()
            }
            Reflow::Lines(edit) if !matches!(edit, StructureEdit::DeleteColumn(_)) => Vec::new(),
            Reflow::Cell(row, col) => table
                .cells
                .iter()
                .position(|c| c.row == row && c.col == col)
                .map(|i| vec![(i, table.cells[i].paragraphs.len())])
                .unwrap_or_default(),
            Reflow::Lines(_) | Reflow::Stale => {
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
        // 칸 글이 바뀌었으면 표 높이(sz)도 글을 치거나 지울 때처럼 맞춘다. 옛 높이로 두면 표를 담은 줄과 달라 화면은
        // 표의 위 바깥 여백을 빼고 그리고, 저장은 자란 높이로 적어 다시 열면 표가 내려간다.
        if !cells.is_empty() {
            self.fit_nested_table_by_path(section_idx, parent_para_idx, path, true);
        }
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
        self.recompose_table_host(section_idx, parent_para_idx);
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
        let edit = match (row, delete) {
            (true, false) => StructureEdit::InsertRow(index, after),
            (false, false) => StructureEdit::InsertColumn(index, after),
            (true, true) => StructureEdit::DeleteRow(index),
            (false, true) => StructureEdit::DeleteColumn(index),
        };
        let (rows, cols, _) = self.edit_table_by_path(
            section_idx,
            parent_para_idx,
            path,
            false,
            Reflow::Lines(edit),
            |table| edit.apply(table, |_, _| {}),
        )?;
        self.table_path_event(section_idx, parent_para_idx, path);
        if row && delete {
            self.recalculate_table_formulas_by_path(section_idx, parent_para_idx, path, true)?;
        }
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
        let edit = StructureEdit::Merge(start_row, start_col, end_row, end_col);
        let (_, _, cells) = self.edit_table_by_path(
            section_idx,
            parent_para_idx,
            path,
            true,
            Reflow::Cell(start_row, start_col),
            |table| edit.apply(table, |_, _| {}),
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
        self.split_table_cells_with_mode(
            section_idx,
            parent_para_idx,
            path,
            range,
            n_rows,
            m_cols,
            equal_row_height,
            CellSplitMode::for_dialog(merge_first),
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn split_table_cells_with_mode(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        range: (u16, u16, u16, u16),
        n_rows: u16,
        m_cols: u16,
        equal_row_height: bool,
        mode: CellSplitMode,
    ) -> Result<String, HwpError> {
        let Some(&(control_idx, _, _)) = path.first() else {
            return Err(HwpError::RenderError("경로가 비어있습니다".into()));
        };
        let (start_row, start_col, end_row, end_col) = range;
        let single = start_row == end_row && start_col == end_col;
        if path.len() == 1 {
            return if single {
                self.split_table_cell_with_mode(
                    section_idx,
                    parent_para_idx,
                    control_idx,
                    start_row,
                    start_col,
                    n_rows,
                    m_cols,
                    equal_row_height,
                    mode,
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
        // 다른 칸 내용으로 커진 행은 그려진 행 높이를 나눈다(평면 API와 같다, #9803).
        let split_heights = if single {
            let table = self.resolve_table_by_path(section_idx, parent_para_idx, path)?;
            self.drawn_row_split_heights(
                table,
                start_row,
                start_col,
                n_rows,
                m_cols,
                equal_row_height,
            )
        } else {
            None
        };
        let (_, _, cells) = self.edit_table_by_path(
            section_idx,
            parent_para_idx,
            path,
            n_rows != 1 || m_cols != 1,
            Reflow::Stale,
            |table| {
                if single {
                    table.split_cell_with_mode(
                        start_row,
                        start_col,
                        n_rows,
                        m_cols,
                        equal_row_height,
                        mode,
                    )?;
                    if let Some(heights) = &split_heights {
                        super::table_ops::apply_row_split_heights(
                            table, start_row, start_col, heights,
                        );
                    }
                    Ok(())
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
        if let [(control, cell, index)] = *path {
            if let Some(para) =
                self.get_cell_paragraph_ref(section_idx, parent_para_idx, control, cell, index)
            {
                return Ok(para.style_id as usize);
            }
        }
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
        self.apply_cell_style_by_path_native(section_idx, parent_para_idx, path, style_id)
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
        self.equalize_path_block(section_idx, parent_para_idx, path, block, axis, true)
    }

    /// 원본 격자로 편집할 때는 쪽 배치로 늘어난 여백을 칸 높이로 재지 않는다.
    pub fn equalize_table_cell_sizes_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        block: (u16, u16, u16, u16),
        axis: crate::model::table::CellSizeAxis,
    ) -> Result<String, HwpError> {
        self.equalize_path_block(section_idx, parent_para_idx, path, block, axis, false)
    }

    fn equalize_path_block(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        block: (u16, u16, u16, u16),
        axis: crate::model::table::CellSizeAxis,
        rendered: bool,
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
        let table = self.resolve_table_by_path(section_idx, parent_para_idx, path)?;
        let bounds = match axis {
            CellSizeAxis::Width => table
                .column_bounds()
                // 화면 격자로 맞출 때 행마다 저장한 칸 경계가 어긋나면 그려진 열 격자를 쓴다.
                // 원본 격자로 맞출 때는 격자선 없이 물리 칸 경계로 맞춘다(#9767).
                .or_else(|| {
                    (rendered && !table.equalizes_on_cell_edges())
                        .then(|| self.drawn_column_bounds(table))
                }),
            CellSizeAxis::Height if rendered => {
                Some(self.drawn_row_bounds_by_path(section_idx, parent_para_idx, path)?)
            }
            CellSizeAxis::Height => Some(self.drawn_row_bounds(table, None)),
        };
        let needs = match axis {
            CellSizeAxis::Width => Vec::new(),
            CellSizeAxis::Height => {
                let mut needs = self.block_content_floors(table, block);
                self.count_split_cells_by_pieces(
                    section_idx,
                    parent_para_idx,
                    path,
                    table,
                    bounds.as_deref().unwrap_or_default(),
                    &mut needs,
                )?;
                needs
            }
        };
        let mut changed = table.clone();
        let Some((moved_to, _)) = changed
            .equalize_cell_block_for_edit(axis, block, bounds.as_deref(), &needs)
            .map_err(HwpError::RenderError)?
        else {
            return Ok(super::table_ops::equalize_unchanged(table));
        };
        let painted = self.has_drawn_table_borders(section_idx, parent_para_idx, path)?;
        let (rows, cols, _) = self.edit_table_by_path(
            section_idx,
            parent_para_idx,
            path,
            true,
            Reflow::All,
            |table| {
                if painted {
                    table.equalize_cell_block_for_edit(axis, block, bounds.as_deref(), &needs)?;
                } else {
                    *table = changed;
                }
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
        Ok(super::table_ops::equalize_answer(
            true, rows, cols, &moved_to,
        ))
    }

    pub fn scale_table_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        new_width: Option<u32>,
        new_height: Option<u32>,
    ) -> Result<String, HwpError> {
        use super::table_scale::{scale_heights, scale_widths, widest_row_width};
        const UNCHANGED: &str = "{\"ok\":true,\"changed\":false}";
        if path.is_empty() {
            return Err(error("경로가 비어있습니다"));
        }
        let depth = path.len() - 1;
        let table = self.resolve_table_by_path(section_idx, parent_para_idx, path)?;
        // 보호는 바깥 표가 아닌 실제 조절 대상에서 확인한다. 그대로인 축을 다시
        // 계산하면 내용에 밀린 행의 초과 높이가 칸의 선언 높이에 더해질 수 있다.
        let new_width = new_width.filter(|&w| w != table.common.width);
        let new_height = new_height.filter(|&h| h != table.common.height);
        if table.common.size_protect || (new_width.is_none() && new_height.is_none()) {
            return Ok(UNCHANGED.to_string());
        }
        let measurer = self.table_content_measurer();
        // 끌기 전 그려진 줄 높이(내용에 밀려 선언보다 긴 줄 포함). 측정기는 줄을 표 높이까지 늘려 재므로
        // 표 높이를 0 으로 둔 사본을 잰다(`path_table_content` 와 같은 방식).
        let drawn_rows: Vec<i64> = match new_height {
            Some(_) => {
                let mut probe = table.clone();
                probe.common.height = 0;
                self.measured_rows_hu(&measurer, &probe)
            }
            None => Vec::new(),
        };

        // 문서를 건드리기 전에 사본으로 무변화를 가린다.
        let mut trial = table.clone();
        let width_deltas = new_width.and_then(|target| {
            let target = width_target(&trial, target);
            scale_widths(&mut trial, target)
        });
        let trial_height = new_height.map(|target| height_target(&trial, target, &drawn_rows));
        let height_may_change = trial_height.is_some_and(|target| {
            // 늘리는 쪽은 바닥이 없으니 사본으로 바로 안다. 줄이는 쪽은 바닥을 재야 하므로 바뀐다고 본다.
            let mut probe = trial.clone();
            scale_heights(&mut probe, target, &drawn_rows, &[])
        });
        if width_deltas.is_none() && !height_may_change {
            return Ok(UNCHANGED.to_string());
        }

        let before = self.path_heights_before(section_idx, parent_para_idx, path, &measurer);
        let mut changed = false;
        if let Some(target) = new_width {
            let table = self.resolve_table_mut_by_cell_path(section_idx, parent_para_idx, path)?;
            let declared = i64::from(table.common.width);
            let widest_before = widest_row_width(table);
            if let Some(deltas) = scale_widths(table, width_target(table, target)) {
                changed = true;
                // 표 선언 너비 = 처음 선언 너비 + 가장 넓은 줄의 너비 변화(`apply_cell_resize_updates` 와 같은 규칙).
                let widest_after = widest_row_width(table);
                let width = if declared > 0 {
                    declared + widest_after - widest_before
                } else {
                    widest_after
                };
                set_declared_width(table, width.clamp(1, i64::from(u32::MAX)) as u32);
                let reflow: Vec<(usize, usize)> = deltas
                    .iter()
                    .enumerate()
                    .filter(|(_, &d)| d != 0)
                    .filter_map(|(i, _)| Some((i, table.cells.get(i)?.paragraphs.len())))
                    .collect();
                self.reflow_scaled_table_cells(section_idx, parent_para_idx, path, &reflow);
            }
        }
        if let Some(target) = new_height {
            let table = self.resolve_table_mut_by_cell_path(section_idx, parent_para_idx, path)?;
            let rows_target = height_target(table, target, &drawn_rows);
            let drawn_total: i64 = drawn_rows.iter().sum();
            // 줄일 때만 칸마다 자기 내용 높이(너비를 바꾼 뒤의 줄바꿈 기준)를 잰다.
            let shrinking = rows_target < drawn_total;
            let floors = if shrinking {
                let table = self.resolve_table_by_path(section_idx, parent_para_idx, path)?;
                self.cell_content_floors_hu(&measurer, table)
            } else {
                Vec::new()
            };
            let table = self.resolve_table_mut_by_cell_path(section_idx, parent_para_idx, path)?;
            changed |= scale_heights(table, rows_target, &drawn_rows, &floors);
        }
        if !changed {
            return Ok(UNCHANGED.to_string());
        }
        self.settle_path_heights(section_idx, parent_para_idx, path, &measurer, &before);
        self.document.sections[section_idx].raw_stream = None;
        if depth == 0 {
            self.recompose_section(section_idx);
            self.paginate_if_needed();
        } else {
            self.finish_path_layout(section_idx, parent_para_idx, path);
        }
        Ok("{\"ok\":true,\"changed\":true}".to_string())
    }

    /// `table` 의 줄 높이(HWPUNIT)를 `measurer` 로 잰다.
    fn measured_rows_hu(
        &self,
        measurer: &crate::renderer::height_measurer::HeightMeasurer,
        table: &Table,
    ) -> Vec<i64> {
        measurer
            .measure_table(table, 0, 0, &self.styles)
            .row_heights
            .iter()
            .map(|&px| i64::from(crate::renderer::px_to_hwpunit(px, self.dpi).max(0)))
            .collect()
    }

    /// 칸마다 자기 내용 높이(HWPUNIT) — 칸 하나만 든 1×1 표로 잰다. 표를 칸 수만큼 복제하지 않게 칸 없는
    /// 뼈대를 한 번만 만든다.
    fn cell_content_floors_hu(
        &self,
        measurer: &crate::renderer::height_measurer::HeightMeasurer,
        table: &Table,
    ) -> Vec<i64> {
        let mut skeleton = table.clone();
        skeleton.cells.clear();
        skeleton.row_count = 1;
        skeleton.col_count = 1;
        skeleton.common.height = 0;
        table
            .cells
            .iter()
            .map(|cell| {
                let mut probe = skeleton.clone();
                let mut one = cell.clone();
                one.row = 0;
                one.col = 0;
                one.row_span = 1;
                one.col_span = 1;
                one.height = 0;
                probe.cells = vec![one];
                probe.rebuild_grid();
                probe.rebuild_row_sizes();
                self.measured_rows_hu(measurer, &probe)
                    .first()
                    .copied()
                    .unwrap_or(0)
            })
            .collect()
    }

    /// 너비가 바뀐 칸 문단을 다시 나눈다 — 본문 표는 평면, 표 안의 표는 안쪽 칸 폭 기준 경로판
    /// (`resize_table_cells_by_cell_path_native` 와 같음).
    fn reflow_scaled_table_cells(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &CellPath,
        reflow: &[(usize, usize)],
    ) {
        let Some(&(control_idx, _, _)) = path.last() else {
            return;
        };
        if path.len() == 1 {
            self.reflow_table_cell_paragraphs(section_idx, parent_para_idx, control_idx, reflow);
            return;
        }
        let depth = path.len() - 1;
        let mut inner_path: Vec<(usize, usize, usize)> = path[..depth].to_vec();
        inner_path.push((control_idx, 0, 0));
        for &(cell_idx, para_count) in reflow {
            for cell_para_idx in 0..para_count {
                inner_path[depth] = (control_idx, cell_idx, cell_para_idx);
                self.reflow_cell_paragraph_by_path(
                    section_idx,
                    parent_para_idx,
                    &inner_path,
                    cell_para_idx,
                );
            }
        }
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
        let text = copied_table_text(&block);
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
        self.table_transpose_clipboard = Some(TableTransposeClipboard {
            data,
            resources: None,
        });
        Ok(transpose_json(rows, cols, cols))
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
        let data = self.transposed_cells_to_paste()?;
        let table = self.resolve_table_mut_by_cell_path(section_idx, parent_para_idx, path)?;
        let rows = table.row_count;
        let changed = table.paste_transposed_cells(start_row, start_col, &data)?;
        let target_rows = data.source_cols - (rows - table.row_count);
        self.release_pasted_border_paint(section_idx, parent_para_idx, path, &changed, false)?;
        self.relayout_table_cells_by_path(section_idx, parent_para_idx, path, &changed);
        self.table_path_event(section_idx, parent_para_idx, path);
        Ok(transpose_json(
            data.source_rows,
            data.source_cols,
            target_rows,
        ))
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
        let target_rows = table.row_count;
        self.relayout_table_cells_by_path(section_idx, parent_para_idx, path, &changed);
        self.table_path_event(section_idx, parent_para_idx, path);
        Ok(transpose_json(rows, cols, target_rows))
    }

    /// 경로의 표(칸 안의 표·머리말/꼬리말 표)를 `at_row` 줄에서 둘로 나눈다(`splitTable`의 경로판).
    /// 뒤 표는 표를 담은 칸 문단 목록에서 빈 문단 하나 건너 새 문단에 놓인다. 깊이 1이면 평면 API다.
    /// devel #9146처럼 앞·뒤 표 높이(sz)는 편집 전 높이에 각 표의 행 내용 높이가 달라진 만큼을
    /// 더하고, 그 칸을 품은 표들의 높이를 안쪽에서 바깥쪽으로 맞춘다. 칸에 붙은 테두리 그림도 칸과 함께 옮긴다.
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
        self.check_nested_row_paint(section_idx, parent_para_idx, path)?;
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
        let back_id = self.next_instance_id()?;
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
    /// 칸에 붙은 테두리 그림은 칸과 함께 옮긴다. 반환: `{"ok":true,"rowCount":..}`.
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
        self.check_nested_row_paint(section_idx, parent_para_idx, path)?;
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
        if self.check_nested_row_paint(section_idx, parent_para_idx, &back_path)?
            && front.common.instance_id == 0
        {
            return Err(HwpError::RenderError(
                "앞 표의 테두리 그림 소유 정보를 확인할 수 없습니다".into(),
            ));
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
        let prior = (delta_v != 0
            && crate::renderer::float_placement::is_para_topbottom_float(&table.common))
        .then(|| table.common.clone());
        super::table_ops::shift_table_offset(table, delta_h, delta_v);
        if let Some(prior) = prior {
            // 한컴이 이 표 아래로 민 글줄만 원점으로 돌려 새 위치에서 다시 조판한다.
            // 가로 이동이나 원래 문단 간격에는 손대지 않는다.
            let container = &path[..path.len() - 1];
            let index = container[container.len() - 1].2;
            let paragraphs =
                self.get_cell_paragraphs_mut_by_path(section_idx, parent_para_idx, container)?;
            let old_origin =
                crate::renderer::float_placement::stored_cell_table_pushed_line_origin_hu(
                    paragraphs, index, &prior,
                );
            if let Some(top) = old_origin {
                let para = &mut paragraphs[index];
                if crate::renderer::float_placement::para_has_non_whitespace_text(para) {
                    let advance = para.line_segs[0].vertical_pos.saturating_sub(top);
                    for line in &mut para.line_segs {
                        line.vertical_pos = line.vertical_pos.saturating_sub(advance);
                    }
                }
            }
        }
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
        // 표를 꺼낸 뒤 그 자리에서 나눈다. 앞이 표 앞 글, 뒤가 표 뒤 글이다. 표를 끼울 때처럼 나눠야
        // 표 뒤 글의 책갈피가 그 글을 따라간다(보통 나누기는 책갈피를 앞 문단에 남긴다).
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

/// `target_rows`는 행/열을 바꾼 셀이 차지한 행 수. 합쳐서 셀이 없어진 행을 지워 `source_cols`보다 적을 수 있다.
pub(super) fn transpose_json(source_rows: u16, source_cols: u16, target_rows: u16) -> String {
    json_ok_with(&format!(
        "\"sourceRows\":{},\"sourceCols\":{},\"targetRows\":{},\"targetCols\":{}",
        source_rows, source_cols, target_rows, source_rows
    ))
}
