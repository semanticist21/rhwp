//! 편집으로 높이가 바뀐 글자처럼 취급 표의 크기와 그 표가 놓인 본문 저장 줄을 맞춘다. 본문을 아래로
//! 미는 쪽·종이 기준 어울림 표(쪽 위 제목 표)도 같은 차이만큼 뒤 줄을 옮긴다.
//!
//! 한컴은 칸 높이(cellSz)는 그대로 두고 표 높이(sz)를 행 내용으로 다시 정한다. 표가 놓인
//! 저장 줄도 같은 차이만큼 키우거나 줄이고, 그 뒤 줄과 뒤 문단의 vpos를 같은 차이만큼
//! 옮긴다. 표 앞 줄(구역·단 정의만 든 줄 등)과 문단 사이 간격은 저장값 그대로 둔다.
//! 저장 줄이 옛 높이로 남으면 그 줄을 쓰는 배치가 표를 거절하고, 다시 열면 뒤 문단이
//! 옛 줄 끝으로 올라붙는다. 높이는 쪽 나누기가 잰 값을 쓰고, 줄을 고치면 쪽을 다시 나눈다.
use std::collections::HashMap;

use crate::document_core::commands::formatting::body_paragraph_box_for_para_shape;
use crate::document_core::DocumentCore;
use crate::model::control::Control;
use crate::model::document::Document;
use crate::model::paragraph::{ColumnBreakType, LineSeg, Paragraph};
use crate::model::shape::{CaptionDirection, CommonObjAttr, TextWrap, VertRelTo};
use crate::model::table::{Table, TablePageBreak};
use crate::renderer::composer::{line_flow_end, paragraph_flow_end, reflow_line_segs};
use crate::renderer::float_placement::{is_new_table_laid_out_by_rows, is_pasted_float};
use crate::renderer::height_measurer::{
    declared_and_object_row_heights, CommandedRows, HeightMeasurer, MeasuredTable,
};
use crate::renderer::layout::{control_line_seg_index, stored_page_square_origin};
use crate::renderer::page_layout::PageLayoutInfo;
use crate::renderer::pagination::PageItem;
use crate::renderer::render_tree::{RenderNode, RenderNodeType};
use crate::renderer::style_resolver::{ResolvedParaStyle, ResolvedStyleSet};
use crate::renderer::{hwpunit_to_px, para_has_no_stored_line_segs, px_to_hwpunit};

/// 저장할 때 쪽 자리를 다시 적을 줄: (구역, (문단, 줄), 적을 자리).
pub(crate) type ShiftedPageEdge = (usize, (usize, usize), EdgePlace);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum EdgePlace {
    /// 앞줄에 잇는다.
    Join,
    /// 쪽 맨 앞에서 그 줄 위까지 놓인 높이. 뒤 줄도 함께 옮긴다.
    Below(i32),
    /// 쪽에 그린 그 줄의 자리. 그 문단에서 뒤 줄까지만 옮긴다.
    Drawn(i32),
}

/// px 왕복 반올림 오차는 높이 변화로 보지 않는다.
const ROUNDING_HU: i64 = 10;

/// 직전 쪽 나누기 측정과 비교할 표: (구역, 문단, 컨트롤, 직전 측정 [높이, 그 안의 캡션 높이] px, 칸 개체가 커진 높이 px [표 높이를
/// 마지막으로 맞춘 뒤, 불러온 뒤], 직전 측정 행 높이 px, 표 명령이 고친 표면 견줄 앞 내용).
pub(crate) type TacHostRowCandidate = (
    usize,
    usize,
    usize,
    [f64; 2],
    [f64; 2],
    Vec<f64>,
    Option<CommandedRows>,
);

/// 표의 줄 수, 칸 수, 행 내용 높이의 합(`DocumentCore::structure_size`).
pub(crate) type TableSize = (u16, u16, i64);

/// 줄·칸을 넣고 지우는 표의 높이(`DocumentCore::follow_structure_height`).
#[derive(Clone, Copy)]
pub(crate) struct StructureHeight {
    first: i64,
    first_size: TableSize,
    last: i64,
    /// 이 명령 뒤 쪽 나누기가 높이를 아직 맞추지 않았다.
    settling: bool,
}

impl DocumentCore {
    /// 이번 쪽 나누기에서 다시 잴, 바뀐 문단의 표와 직전 측정 높이.
    /// 구역 전체를 다시 재는 경우(불러오기 등)는 표 명령이 고쳤다고 표시한 표(`release_row_floor`)만 넣는다.
    /// 일괄 편집이나 각주 번호 갱신이 구역 전체를 다시 짜도 그 표의 높이는 하나씩 한 편집과 같아야 한다.
    pub(crate) fn tac_host_row_candidates(&mut self) -> Vec<TacHostRowCandidate> {
        let mut candidates = Vec::new();
        let session_edited = self.effective_layout_profile().session_edited();
        let measurers = [!session_edited, session_edited]
            .map(|edited| self.table_content_measurer().with_session_edited(edited));
        for (section_idx, dirty) in self.dirty_paragraphs.iter().enumerate() {
            let (Some(section), Some(measured)) = (
                self.document.sections.get(section_idx),
                self.measured_sections.get_mut(section_idx),
            ) else {
                continue;
            };
            // 문단 수가 달라졌으면 직전 측정의 문단 번호가 지금 문단을 가리키지 않는다.
            if measured.fallback_paragraphs.len() != section.paragraphs.len() {
                measured.follow_tables(&section.paragraphs);
            }
            let released: Vec<usize> = (measured.tables.iter())
                .filter(|table| table.row_floor_released)
                .map(|table| table.para_index)
                .collect();
            let edited = |para_idx: usize| match dirty.as_deref() {
                Some(bits) => bits.get(para_idx).copied().unwrap_or(false),
                None => released.contains(&para_idx),
            };
            for (para_idx, para) in section.paragraphs.iter().enumerate() {
                if !edited(para_idx) {
                    continue;
                }
                for (control_idx, control) in para.controls.iter().enumerate() {
                    let Control::Table(table) = control else {
                        continue;
                    };
                    let previous = (measured.tables.iter_mut())
                        .find(|t| (t.para_index, t.control_index) == (para_idx, control_idx));
                    if let Some(previous) = previous {
                        if previous.row_floor_released && previous.session_edited != session_edited
                        {
                            let [then, now] = measurers.each_ref().map(|measurer| {
                                let table = measurer.measure_table(table, 0, 0, &self.styles);
                                table.content_row_heights()
                            });
                            previous.rebase_commanded_rows(&then, &now);
                            previous.session_edited = session_edited;
                        }
                        let objects = |nested_tables| {
                            let Ok(heights) = declared_and_object_row_heights(
                                table,
                                previous.row_heights.len(),
                                self.dpi,
                                nested_tables,
                                &crate::storage::Unbounded,
                            );
                            heights.iter().sum::<f64>()
                        };
                        let loaded = previous.baseline_declared_row_heights.iter().sum::<f64>();
                        candidates.push((
                            section_idx,
                            para_idx,
                            control_idx,
                            [previous.total_height, previous.caption_height],
                            [
                                objects(table.common.treat_as_char) - previous.fitted_object_height,
                                objects(true) - loaded,
                            ],
                            previous.row_heights.clone(),
                            previous
                                .row_floor_released
                                .then(|| previous.commanded_content_rows()),
                        ));
                    }
                }
            }
        }
        candidates
    }

    /// 쪽 나누기가 방금 잰 높이가 직전과 달라진 표의 저장 줄을 맞춘다. 바꾼 것이 있으면 true다.
    /// 쪽 나누기와 같은 측정값을 쓰므로, 다시 쪽을 나누면 저장 줄 경로가 표를 받아들인다.
    pub(crate) fn sync_tac_host_rows(&mut self, candidates: &[TacHostRowCandidate]) -> bool {
        let rounding = hwpunit_to_px(ROUNDING_HU as i32, self.dpi);
        let held = std::mem::take(&mut self.held_table_heights);
        let mut changed = false;
        for &(
            section_idx,
            para_idx,
            control_idx,
            [previous, previous_caption],
            object_growth,
            ref previous_rows,
            ref released,
        ) in candidates
        {
            let Some((mut current, caption, row_shrank, content_shrank)) = self
                .measured_sections
                .get(section_idx)
                .and_then(|section| section.get_measured_table(para_idx, control_idx))
                .map(|table| {
                    // 표 크기가 행을 늘려 합은 그대로여도 내용이 준 행은 낮아진다.
                    let row_shrank = table.row_heights.len() == previous_rows.len()
                        && table
                            .row_heights
                            .iter()
                            .zip(previous_rows)
                            .any(|(now, before)| now + rounding < *before);
                    // 모든 행이 함께 줄면 옛 표 크기가 그만큼 늘려 측정한 행은 낮아지지 않는다.
                    let content_shrank = released.as_ref().map(|rows| {
                        [&rows.last, &rows.floor].map(|rows| table.content_shrank_from(rows))
                    });
                    (
                        table.total_height,
                        table.caption_height,
                        row_shrank,
                        content_shrank,
                    )
                })
            else {
                continue;
            };
            // 크기 조절·셀 높이 명령이 정한 표 높이는 그대로 둔다(경계선 끌기는 표시 높이에 끈 만큼 더한다).
            let fitted = if held.contains(&(section_idx, para_idx, control_idx)) {
                None
            } else {
                self.fit_table_height(
                    section_idx,
                    para_idx,
                    control_idx,
                    object_growth,
                    current + rounding < previous || row_shrank,
                    content_shrank,
                )
            };
            if fitted.is_some() {
                let tables = &mut self.measured_sections[section_idx].tables;
                if let Some(table) = (tables.iter_mut())
                    .find(|t| (t.para_index, t.control_index) == (para_idx, control_idx))
                {
                    table.fitted_object_height += object_growth[0];
                }
            }
            let fitted = fitted.unwrap_or(0.0);
            self.settle_structure_height(section_idx, para_idx, control_idx);
            changed |= fitted != 0.0;
            // 붙여 띄운 표는 표 높이로 늘리지 않고 행으로 잰다.
            if !is_pasted_float(
                &self.document.sections[section_idx].paragraphs[para_idx].controls[control_idx],
            ) {
                current += fitted;
            }
            if (current - previous).abs() <= rounding {
                continue;
            }
            changed |= self.sync_tac_host_row(
                section_idx,
                para_idx,
                control_idx,
                (previous, current),
                [previous_caption, caption],
            );
        }
        changed || self.join_moved_page_starts()
    }

    /// 줄·칸을 넣거나 지운 명령 뒤에 맞춘 높이도 그 명령이 정한 높이로 적는다. 뒤의 다른 편집이 바꾼 높이는 잇지
    /// 않는다.
    fn settle_structure_height(&mut self, section_idx: usize, para_idx: usize, control_idx: usize) {
        let control =
            &self.document.sections[section_idx].paragraphs[para_idx].controls[control_idx];
        let Control::Table(table) = control else {
            return;
        };
        let known =
            (table.common.mark.get()).and_then(|mark| self.structure_heights.get_mut(&mark));
        if let Some(known) = known.filter(|known| known.settling) {
            known.last = i64::from(table.common.height);
            known.settling = false;
        }
    }

    /// 칸을 고친 표의 높이(sz)를 행 내용으로 다시 정한다. 한컴 12.30은 칸 높이는 그대로 두고 표 높이만 행 높이
    /// 합으로 정한다. 글자처럼 취급하지 않은 표는 옛 sz가 크면 모든 행이 늘어난다. 칸 개체가 커지면 옛 sz로 행이
    /// 눌리므로 커진 만큼까지만 키운다(저장할 때부터 눌린 행은 그대로 둔다).
    /// 표 명령이 고친 표면 `command`가 Some([앞 명령 뒤보다, 행별 하한을 정한 때보다] 내용이 줄었는가)이고,
    /// 저장할 높이를 열린 문서에도 바로 적는다.
    /// 바꾼 높이(px)를 돌려준다. 커진 개체에 아직 맞추지 못했으면 None이다.
    fn fit_table_height(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
        [growth, growth_since_load]: [f64; 2],
        shrank: bool,
        command: Option<[bool; 2]>,
    ) -> Option<f64> {
        let session_edited = self.effective_layout_profile().session_edited();
        let Some(Control::Table(table)) = self.document.sections[section_idx].paragraphs[para_idx]
            .controls
            .get(control_idx)
        else {
            return None;
        };
        let split = self.body_table_is_split(section_idx, para_idx, control_idx, table);
        let measurer = self.table_content_measurer();
        let saved = command.filter(|_| !split).and_then(|_| {
            self.table_grown_height_by_path(section_idx, para_idx, &[(control_idx, 0, 0)])
        });
        let current = self
            .measured_sections
            .get_mut(section_idx)?
            .tables
            .iter_mut()
            .find(|table| (table.para_index, table.control_index) == (para_idx, control_idx))?;
        let Control::Table(table) =
            &mut self.document.sections[section_idx].paragraphs[para_idx].controls[control_idx]
        else {
            return None;
        };
        if table.common.height == 0 || is_page_square(&table.common) {
            return None;
        }
        if table.holds_first_page_height() {
            return Some(0.0);
        }
        let spacing = i64::from(table.outer_cell_spacing_hu());
        let rows_hu = |measured: &MeasuredTable| {
            let rows = measured.cumulative_heights.last().copied().unwrap_or(0.0);
            px_to_rounded_hu(rows, self.dpi) + spacing
        };
        let declared = i64::from(table.common.height);
        let drawn = rows_hu(current);
        let fits = (drawn - declared).abs() <= ROUNDING_HU;
        let inline = table.common.treat_as_char;
        // 여러 쪽에 걸친 표의 높이는 첫 쪽에 놓인 조각이다. 행 합이 더 커도 저장할 때 조각만 적는다.
        if split && drawn > declared + ROUNDING_HU {
            return Some(0.0);
        }
        // 옛 표 높이로 늘리지도 불러온 행 배분으로 받치지도 않은, 내용만의 행.
        let content_rows = |table: &mut Table| {
            let stored = std::mem::take(&mut table.common.height);
            let content = measurer.measure_table(table, para_idx, control_idx, &self.styles);
            table.common.height = stored;
            content
        };
        if command.is_some() && !inline {
            // 새 표의 높이는 행 합이다. 저장할 높이는 1이 모자랄 수 있어 묶음 편집과 하나씩 한 편집이 갈리므로 행
            // 합을 바로 쓴다.
            let new = is_new_table_laid_out_by_rows(table);
            let rows = if new {
                Some(drawn)
            } else {
                saved.map(i64::from)
            };
            // 불러온 행 배분이 받친 행까지 더한 높이를 적으면 다음 측정이 그 높이로 행을 늘리고 배분이 다시
            // 받쳐, 명령마다 표가 커진다. 그 표의 높이는 저장할 때만 적는다.
            let height = rows
                .filter(|&height| height > 0 && height != declared)
                .filter(|_| new || rows_hu(&content_rows(table)) + ROUNDING_HU >= drawn);
            if let Some(height) = height {
                table.sync_ctrl_height(height as u32);
                self.mark_paragraph_dirty(section_idx, para_idx);
                self.mark_section_dirty(section_idx);
                return Some(hwpunit_to_px((height - declared) as i32, self.dpi));
            }
            if new {
                return Some(0.0);
            }
        }
        let [content_shrank, floors_shrank] = command.unwrap_or_default();
        let growth = px_to_rounded_hu(growth, self.dpi);
        let most = if growth > ROUNDING_HU {
            drawn.max(declared + growth)
        } else {
            declared
        };
        // 줄어든 행이 없고 불러온 행이 표 높이를 채우며(표 크기로 늘어난 행 포함) 칸 개체도 줄지 않았으면
        // 표 높이가 하한이다. 내용으로 다시 재면 표 크기로 늘어난 불러온 행이 준다.
        let loaded_fill = px_to_rounded_hu(growth_since_load, self.dpi) >= -ROUNDING_HU
            && current.baseline_row_heights.as_ref().is_some_and(|rows| {
                let gaps = current.cell_spacing * rows.len().saturating_sub(1) as f64;
                px_to_rounded_hu(rows.iter().sum::<f64>() + gaps, self.dpi) + spacing + ROUNDING_HU
                    >= declared
            });
        let least = if !inline
            && (shrank || content_shrank || (fits && !loaded_fill))
            && i64::from(table.edited_row_height_sum(&[])) < declared
        {
            0
        } else {
            declared
        };
        // 글자처럼 취급한 표의 높이가 행과 다르면 `sync_tac_host_row`가 그 줄과 함께 정한다.
        if inline && !fits {
            return (growth <= 0).then_some(0.0);
        }
        if least == most {
            return Some(0.0);
        }
        let mut content = content_rows(table);
        if session_edited {
            let cell_spacing = hwpunit_to_px(i32::from(table.cell_spacing), self.dpi);
            // 명령이 줄인 내용만큼 하한도 낮춘다. 옛 표 높이로 늘어난 측정값을 하한으로 두면 덜 줄어든다.
            if floors_shrank && !inline {
                let floors = match current.baseline_row_heights.take() {
                    Some(rows) if rows.len() == content.row_heights.len() => rows,
                    _ => content.row_heights.clone(),
                };
                current.baseline_row_heights = Some(
                    floors
                        .iter()
                        .zip(&content.row_heights)
                        .map(|(floor, height)| floor.min(*height))
                        .collect(),
                );
            }
            HeightMeasurer::floor_rows_to_prev(&mut content, current, cell_spacing);
        }
        let height = rows_hu(&content).clamp(least, most);
        if height <= 0 || (height - declared).abs() <= ROUNDING_HU {
            return Some(0.0);
        }
        table.sync_ctrl_height(height as u32);
        self.mark_paragraph_dirty(section_idx, para_idx);
        self.mark_section_dirty(section_idx);
        Some(hwpunit_to_px((height - declared) as i32, self.dpi))
    }

    /// 본문 표의 줄·칸 수와 행 내용 높이의 합. 칸에 적힌 높이보다 글이 큰 줄도 그 줄의 크기로 치고,
    /// 편집 전후를 견줄 수 있게 언제나 편집한 문서의 규칙으로 잰다. 그 규칙으로 방금 잰 높이가 있으면 `measured`로 준다.
    pub(crate) fn structure_size(
        &mut self,
        host: (usize, usize, usize),
        measured: Option<i64>,
    ) -> Option<TableSize> {
        let content = measured.or_else(|| {
            let measurer = self.table_content_measurer().with_session_edited(true);
            self.path_table_content(host.0, host.1, &[(host.2, 0, 0)], 0, &measurer)
        })?;
        let section = self.document.sections.get(host.0)?;
        match section.paragraphs.get(host.1)?.controls.get(host.2)? {
            Control::Table(table) => Some((table.row_count, table.col_count, content)),
            _ => None,
        }
    }

    /// 줄·칸을 넣거나 지운 본문 표의 높이를 처음 높이와 잇는다. `before`는 편집 전 크기이고, 안쪽 표를 고쳐
    /// 칸 내용만 바뀐 바깥 표면 None이다. 한컴 12.30은 넣은 줄을 지우면 처음 높이로 돌아간다. 편집한 문서의
    /// 측정은 저장 줄을 쓰지 않아 한컴보다 작을 수 있으므로, 돌아온 표를 내용으로 다시 맞추면 처음보다 낮아진다.
    /// 처음 있던 줄을 지우면 표 높이로 늘어난 몫이 사라지므로 붙들지 않는다.
    pub(crate) fn follow_structure_height(
        &mut self,
        host: (usize, usize, usize),
        declared: i64,
        before: Option<TableSize>,
        measured: Option<i64>,
    ) {
        let Some(size) = self.structure_size(host, measured) else {
            return;
        };
        let table = (self.document.sections.get_mut(host.0))
            .and_then(|section| section.paragraphs.get_mut(host.1))
            .and_then(|para| para.controls.get_mut(host.2));
        let Some(Control::Table(table)) = table else {
            return;
        };
        let Some(mark) = table.common.mark.get() else {
            return;
        };
        let mut height = i64::from(table.common.height);
        let known = (self.structure_heights.get(&mark)).filter(|known| known.last == declared);
        let first = known.map_or(declared, |known| known.first);
        let first_size = known.map_or(before.unwrap_or(size), |known| known.first_size);
        // 여러 쪽에 걸친 표의 높이는 첫 쪽 조각이다. 칸이 아직 그보다 길면 내용이 준 만큼 낮추지 않는다.
        let holds_piece = !table.common.treat_as_char
            && table.layout_page_break() != TablePageBreak::None
            && i64::from(table.edited_row_height_sum(&[])) > first + ROUNDING_HU;
        let held = if before.is_none() {
            height > declared || (known.is_some() && (first..=declared).contains(&height))
        } else {
            known.is_some()
                && height < declared
                && size.0 >= first_size.0
                && size.1 >= first_size.1
                && (holds_piece || size.2 + ROUNDING_HU >= first_size.2)
        };
        if held && height < first {
            height = first;
            table.sync_ctrl_height(first as u32);
        }
        if held {
            self.held_table_heights.insert(host);
        }
        self.structure_heights.insert(
            mark,
            StructureHeight {
                first,
                first_size,
                last: height,
                settling: true,
            },
        );
    }

    /// 사용자가 표 높이를 `prior_height`에서 바꾼 만큼 표가 소유한 저장 줄과 뒤 문단을 옮긴다.
    pub(crate) fn sync_resized_tac_host_row(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
        prior_height: u32,
    ) -> bool {
        let Some(Control::Table(table)) = self.document.sections[section_idx].paragraphs[para_idx]
            .controls
            .get(control_idx)
        else {
            return false;
        };
        let caption = self
            .measured_sections
            .get(section_idx)
            .and_then(|section| section.get_measured_table(para_idx, control_idx))
            .map_or(0.0, |measured| measured.caption_height);
        let spacing = match &table.caption {
            Some(table_caption) if caption > 0.0 => i32::from(table_caption.spacing),
            _ => 0,
        };
        let outer = |height: u32| {
            caption + hwpunit_to_px((height as i32).saturating_add(spacing), self.dpi)
        };
        let heights = (outer(prior_height), outer(table.common.height));
        let synced = self.sync_tac_host_row(
            section_idx,
            para_idx,
            control_idx,
            heights,
            [caption, caption],
        );
        // 내용보다 낮게 정한 표는 실제로 줄지 않는다. 다음 쪽 나누기가 새 줄 높이와 견줘 되돌린다.
        if synced {
            let measured = self.measured_sections.get_mut(section_idx);
            for table in measured.into_iter().flat_map(|section| &mut section.tables) {
                if (table.para_index, table.control_index) == (para_idx, control_idx) {
                    table.total_height = heights.1;
                }
            }
        }
        synced
    }

    /// 표 줄을 맞추며 흐름을 옮긴 뒤 저장 줄의 쪽 경계가 지금 쪽 나누기와 어긋난 자리. 한 단짜리
    /// 쪽에서 맨 앞에 놓였는데 앞 쪽에 이어 있거나, 앞 문단과 같은 쪽인데 쪽 맨 앞으로 적혀 있다.
    pub(crate) fn shifted_page_starts(&self) -> Vec<ShiftedPageEdge> {
        let mut starts = self.moved_page_edges(true);
        starts.extend(self.lines_below_pasted_tables());
        starts
    }

    fn moved_page_edges(&self, saving: bool) -> Vec<ShiftedPageEdge> {
        let mut starts = Vec::new();
        for (section_idx, result) in self.pagination.iter().enumerate() {
            let Some(section) = self.document.sections.get(section_idx) else {
                continue;
            };
            let paragraphs = &section.paragraphs;
            let shifted = |index: usize| {
                paragraphs
                    .get(index)
                    .is_some_and(|para| para.stored_flow_shifted)
            };
            for (page_idx, page) in result.pages.iter().enumerate() {
                let [column] = page.column_contents.as_slice() else {
                    continue;
                };
                // 구역 첫 줄이 쪽 맨 앞보다 아래로 적혀 있으면 그만큼 뒤 줄도 아래에 있다. 고친 문서를 다시 열 때
                // 그 자리를 따르면 화면에서 한 쪽에 놓인 내용이 넘친다. 한컴 12.30도 고친 뒤 첫 줄을 0에 적는다.
                if saving
                    && page_idx == 0
                    && self.effective_layout_profile().session_edited()
                    && starts_below_page_top(paragraphs, &column.items)
                {
                    starts.push((section_idx, (0, 0), EdgePlace::Below(0)));
                }
                let at = column.items.first().and_then(|item| match item {
                    // 문단의 앞줄이 앞 쪽에 남았으면 이 쪽은 표가 놓인 줄에서 시작한다.
                    PageItem::Table {
                        para_index,
                        control_index,
                    } if page_idx > 0
                        && (result.pages[page_idx - 1].column_contents.last())
                            .and_then(|column| column.items.last())
                            .is_some_and(|last| last.para_index() == *para_index) =>
                    {
                        let para = paragraphs.get(*para_index)?;
                        // 조판은 표와 저장 줄을 차례로 짝짓는다. 한 줄에 표가 여럿인 문단에 쪽 맨 앞(0)을 적으면
                        // 다시 열 때 다른 표가 새 쪽에서 시작한다.
                        let lines: Vec<_> = (para.controls.iter().enumerate())
                            .filter(|(_, control)| {
                                matches!(control, Control::Table(table) if table.common.treat_as_char)
                            })
                            .map(|(index, _)| control_line_seg_index(para, index))
                            .collect();
                        let line = control_line_seg_index(para, *control_index)?;
                        (lines.windows(2).all(|pair| pair[0] != pair[1]))
                            .then_some((*para_index, line))
                    }
                    item => item_start(item),
                });
                if let Some(at) = at {
                    let edited = saving
                        && at.1 == 0
                        && paragraphs.get(at.0).is_some_and(|p| {
                            p.flowed_stored_origin.is_none()
                                && p.before_edit_top
                                    .zip(p.line_segs.first())
                                    .is_some_and(|(old, line)| old != line.vertical_pos)
                        });
                    if page_idx > 0
                        && (shifted(at.0) || edited)
                        && continues_previous(paragraphs, at).is_some()
                    {
                        starts.push((section_idx, at, EdgePlace::Below(0)));
                    }
                }
                if let Some((next, above)) = (saving && page_idx > 0)
                    .then(|| self.saved_below_unlined_top(section_idx, paragraphs, &column.items))
                    .flatten()
                {
                    starts.push((section_idx, (next, 0), EdgePlace::Below(above)));
                }
                for (index, item) in column.items.iter().enumerate() {
                    let next = item.para_index();
                    // 미주는 본문 문단 번호 밖의 자리를 쓴다.
                    let follows = index > 0
                        && next.checked_sub(1) == Some(column.items[index - 1].para_index());
                    // 사이에 저장 줄이 없는 문단이 있으면 그 위에서 저장 줄이 있는 문단과 견준다.
                    let above = last_saved_above(paragraphs, next).filter(|&above| {
                        shifted(above)
                            && column.items[..index]
                                .iter()
                                .rev()
                                .any(|item| item.para_index() == above)
                    });
                    if follows && above.is_some() && restarts_flow(paragraphs, (next, 0)).is_some()
                    {
                        starts.push((section_idx, (next, 0), EdgePlace::Join));
                    }
                    if shifted(next) {
                        starts.extend(
                            item_inner_lines(item, &paragraphs[next])
                                .filter(|&line| restarts_flow(paragraphs, (next, line)).is_some())
                                .map(|line| (section_idx, (next, line), EdgePlace::Join)),
                        );
                    }
                }
            }
        }
        starts
    }

    /// 저장 줄 없는 문단이 차지하는 높이. 문단 간격은 뺀다.
    fn unlined_height(&self, section_idx: usize, para: &Paragraph) -> i32 {
        let height = |para: &Paragraph| {
            let top = para.line_segs.first().map_or(0, |line| line.vertical_pos);
            paragraph_flow_end(para).map_or(0, |end| end - top)
        };
        // 불러올 때 만든 줄이 옛 높이로 남는 것은 표가 자란 문단뿐이다. 글만 있는 문단은 그 줄을 그대로 쓴다.
        if para.controls.is_empty() && !para.line_segs.is_empty() {
            return height(para);
        }
        height(&self.reflowed_unlined(section_idx, para))
    }

    fn reflowed_unlined(&self, section_idx: usize, para: &Paragraph) -> Paragraph {
        let mut para = para.clone();
        para.line_segs.clear();
        let paragraph_box =
            body_paragraph_box_for_para_shape(self, section_idx, para.para_shape_id, &self.styles);
        reflow_line_segs(&mut para, paragraph_box, &self.styles, self.dpi);
        para
    }

    /// 그 문단 바로 위 흐름의 저장 좌표 끝. 저장 줄이 없는 문단은 좌표가 없으므로 지금 높이를 더한다.
    fn flow_end_above(&self, section_idx: usize, paragraphs: &[Paragraph], index: usize) -> i32 {
        // 불러올 때 엔진이 만든 줄은 표가 자라도 옛 높이라 저장 줄로 보지 않는다.
        let saved = (paragraphs[..index].iter()).rposition(|p| !para_has_no_stored_line_segs(p));
        let end = saved.and_then(|saved| paragraph_flow_end(&paragraphs[saved]));
        let start = saved.map_or(0, |saved| saved + 1);
        self.stack_unlined(section_idx, paragraphs, start..index, end.unwrap_or(0))
    }

    /// `end` 아래에 저장 줄 없는 문단들을 문단 간격과 함께 쌓은 끝.
    fn stack_unlined(
        &self,
        section_idx: usize,
        paragraphs: &[Paragraph],
        unlined: std::ops::Range<usize>,
        end: i32,
    ) -> i32 {
        unlined.fold(end, |end, index| {
            let above = index.checked_sub(1).map_or(0, |above| {
                self.spacing_hu(&paragraphs[above], |s| s.spacing_after)
            });
            end.saturating_add(above + self.spacing_hu(&paragraphs[index], |s| s.spacing_before))
                .saturating_add(self.unlined_height(section_idx, &paragraphs[index]))
        })
    }

    fn spacing_hu(&self, para: &Paragraph, side: fn(&ResolvedParaStyle) -> f64) -> i32 {
        (self.styles.para_styles)
            .get(para.para_shape_id as usize)
            .map_or(0, |style| px_to_hwpunit(side(style), self.dpi).max(0))
    }

    /// 저장 줄 없는 문단으로 시작한 쪽에서 편집으로 옮긴 첫 저장 문단과, 쪽 맨 앞에서 그 문단 위까지 놓인 높이.
    fn saved_below_unlined_top(
        &self,
        section_idx: usize,
        paragraphs: &[Paragraph],
        items: &[PageItem],
    ) -> Option<(usize, i32)> {
        let first = items.first()?;
        let top = first.para_index();
        let next = (items.iter().map(PageItem::para_index)).find(|&index| {
            (paragraphs.get(index)).is_some_and(|para| !para_has_no_stored_line_segs(para))
        })?;
        if next <= top
            || !paragraphs[next].stored_flow_shifted
            || continues_previous(paragraphs, (next, 0)).is_none()
        {
            return None;
        }
        let para = self.reflowed_unlined(section_idx, &paragraphs[top]);
        let line = match first {
            PageItem::Table { control_index, .. } => control_line_seg_index(&para, *control_index)?,
            item => item_start(item)?.1,
        };
        let before = if line == 0 {
            self.spacing_hu(&para, |style| style.spacing_before)
        } else {
            0
        };
        let end = before + paragraph_flow_end(&para)? - para.line_segs.get(line)?.vertical_pos;
        let end = self.stack_unlined(section_idx, paragraphs, top + 1..next, end);
        let after = self.spacing_hu(&paragraphs[next - 1], |style| style.spacing_after);
        Some((next, end.saturating_add(after)))
    }

    /// 붙인 표 아래에 놓인 줄과, 그 쪽 맨 위에서 잰 그린 자리. 편집 중인 줄 자리에는 띄운 표 높이가 들지
    /// 않고 조판이 더한다. 한컴은 표 아래 자리를 표가 끝난 쪽의 맨 위에서 재어 적으므로 저장할 때 그린 자리를 그대로 적는다.
    /// 표에 밀려 쪽 나누기가 달라진 뒤 쪽도 적고, 옛 자리에서 시작하는 쪽을 만나면 멈춘다.
    fn lines_below_pasted_tables(&self) -> Vec<ShiftedPageEdge> {
        let mut starts = Vec::new();
        let mut section_page = 0;
        for (section_idx, result) in self.pagination.iter().enumerate() {
            let first_page = section_page;
            section_page += result.pages.len();
            let Some(section) = self.document.sections.get(section_idx) else {
                continue;
            };
            let paragraphs = &section.paragraphs;
            let pasted_table = |para_idx: usize, control_idx: usize| {
                (paragraphs.get(para_idx))
                    .and_then(|para| para.controls.get(control_idx))
                    .is_some_and(is_pasted_float)
            };
            if crate::renderer::composer::single_column_body_height(paragraphs).is_none() {
                continue;
            }
            let mut pushed = false;
            for (page_idx, page) in result.pages.iter().enumerate() {
                let [column] = page.column_contents.as_slice() else {
                    pushed = false;
                    continue;
                };
                let table = column.items.iter().position(|item| {
                    matches!(item, PageItem::Table { para_index, control_index }
                        | PageItem::PartialTable { para_index, control_index, .. }
                        if pasted_table(*para_index, *control_index))
                });
                if table.is_none() && !pushed {
                    continue;
                }
                let Ok(tree) = self.build_page_render_tree((first_page + page_idx) as u32) else {
                    return starts;
                };
                let mut tops = HashMap::new();
                body_line_tops(&tree.root, section_idx, &mut tops);
                // (줄, 적힌 자리, 적을 자리). 표 바로 아래 줄은 그린 자리에, 그 뒤 줄은 같은 만큼 옮겨 적는다.
                let mut places: Vec<((usize, usize), i32, Option<i32>)> = Vec::new();
                let mut moved: Option<i32> = None;
                for item in &column.items[table.unwrap_or(0)..] {
                    // 앞 쪽에서 이어진 표의 줄은 앞 쪽에서 적었다.
                    if matches!(
                        item,
                        PageItem::PartialTable {
                            is_continuation: true,
                            ..
                        }
                    ) {
                        continue;
                    }
                    let at = (
                        item.para_index(),
                        item_start(item).map_or(0, |start| start.1),
                    );
                    let Some(para) = paragraphs.get(at.0) else {
                        continue;
                    };
                    // 표가 든 문단의 줄은 표 자리를 정한다. 표와 함께 놓인 글의 자리를 적으면 표가 그만큼 더 내려간다.
                    if para.controls.iter().any(is_pasted_float) {
                        moved = None;
                        places.retain(|(_, _, place)| place.is_some());
                        continue;
                    }
                    let Some(line) = para.line_segs.get(at.1) else {
                        continue;
                    };
                    let drawn = (tops.get(&at)).map(|top| {
                        px_to_rounded_hu(top - page.layout.body_area.y, self.dpi) as i32
                    });
                    let follows = moved.map(|moved| line.vertical_pos.saturating_add(moved));
                    // 글자처럼 취급한 표만 든 줄은 그린 줄이 없거나 표의 바깥 여백만큼 어긋난다.
                    let place = match (follows, drawn) {
                        (Some(follows), Some(drawn))
                            if follows.abs_diff(drawn) > px_to_hwpunit(1.0, self.dpi) as u32 =>
                        {
                            Some(drawn)
                        }
                        (Some(follows), _) => Some(follows),
                        (None, drawn) => drawn,
                    };
                    if let (None, Some(place)) = (moved, place) {
                        // 쪽 맨 앞에 그런 줄이 있으면 뒤 줄과 함께 옮긴다.
                        let moved = place - line.vertical_pos;
                        for (_, stored, unplaced) in places.iter_mut().rev() {
                            if unplaced.is_some() {
                                break;
                            }
                            *unplaced = Some(stored.saturating_add(moved));
                        }
                    }
                    moved = place.map(|place| place - line.vertical_pos);
                    places.push((at, line.vertical_pos, place));
                }
                pushed = table.is_some()
                    || places.first().map_or(pushed, |(_, stored, place)| {
                        place.is_some_and(|place| i64::from(stored.abs_diff(place)) > ROUNDING_HU)
                    });
                if pushed {
                    starts.extend(places.into_iter().filter_map(|(at, _, place)| {
                        Some((section_idx, at, EdgePlace::Drawn(place?)))
                    }));
                }
            }
        }
        starts
    }

    /// 저장 줄 없는 문단에서 표 바깥 높이가 `old`에서 `new`로 바뀐 만큼 아래 저장 줄을 옮긴다. 줄이 옛 자리에
    /// 남으면 조판이 그 자리를 믿고 쪽을 넘는 표를 앞 쪽에 둔다.
    fn shift_below_unlined_host(
        &mut self,
        section_idx: usize,
        (para_idx, control_idx): (usize, usize),
        (old, new): (i64, i64),
    ) -> bool {
        let paragraphs = &self.document.sections[section_idx].paragraphs;
        let Some(next) = (para_idx + 1..paragraphs.len())
            .take_while(|&index| paragraphs[index].column_type == ColumnBreakType::None)
            .find(|&index| !para_has_no_stored_line_segs(&paragraphs[index]))
        else {
            return false;
        };
        // 줄 높이는 함께 놓인 표 가운데 가장 큰 표가 정한다. 다시 짠 줄은 표를 행으로 재므로 옛 높이를 돌려주지 않는다.
        let host = self.reflowed_unlined(section_idx, &paragraphs[para_idx]);
        let neighbor = control_line_seg_index(&host, control_idx)
            .and_then(|row| tallest_neighbor(&host, control_idx, row))
            .unwrap_or(0);
        let delta = (new.max(neighbor) - old.max(neighbor)) as i32;
        if delta.unsigned_abs() <= ROUNDING_HU as u32 {
            return false;
        }
        // 위 문단들의 높이는 다시 잰 값이라 저장 자리와 조금 어긋날 수 있다. 쪽 맨 앞에서 되감긴 자리만 가린다.
        let limit = (self.flow_end_above(section_idx, paragraphs, next) - delta) / 2;
        let paragraphs = &mut self.document.sections[section_idx].paragraphs;
        let moved = shift_following(paragraphs, (next, 0), Some(limit), delta, Flow::Body);
        if !moved.is_empty() {
            // 사이에 있는 엔진이 만든 줄도 같은 좌표를 쓴다. 0은 아직 놓지 않은 줄이다.
            for line in (paragraphs[para_idx + 1..next].iter_mut()).flat_map(|p| &mut p.line_segs) {
                if line.vertical_pos > 0 {
                    line.vertical_pos = line.vertical_pos.saturating_add(delta);
                }
            }
        }
        for &index in &moved {
            self.mark_paragraph_dirty(section_idx, index);
        }
        !moved.is_empty()
    }

    /// 저장 사본에서 그 문단부터 지금 쪽 나누기에 맞는 좌표로 적는다. 옛 쪽 경계가 남으면 다시 열 때
    /// 저장 사다리를 따르는 조판이 그 문단을 다른 쪽에 둔다. 새 쪽 원점은 편집 중인 저장 줄에는 적지
    /// 않는다. 적으면 표가 더 자랄 때 그 자리가 강제 쪽 나눔으로 남는다.
    pub(crate) fn write_page_starts(&self, document: &mut Document, starts: &[ShiftedPageEdge]) {
        for &edge in starts {
            if let Some(section) = document.sections.get_mut(edge.0) {
                // 위 흐름의 끝은 앞 문단에 다시 잇는 자리만 쓴다. 문단이 많으면 재는 데 오래 걸린다.
                let above = match edge {
                    (section_idx, (para_idx, 0), EdgePlace::Join) => {
                        self.flow_end_above(section_idx, &section.paragraphs, para_idx)
                    }
                    _ => 0,
                };
                write_page_edge(&mut section.paragraphs, edge, above, &self.styles, self.dpi);
            }
        }
    }

    /// 앞 쪽에 이어 놓이게 된 옛 쪽 첫 문단의 저장 줄을 앞 문단에 잇는다. 쪽 맨 앞 좌표가 남으면 바로
    /// 앞 문단을 쪽의 마지막 문단으로 보고 쪽 아래에 겹쳐 놓는다.
    fn join_moved_page_starts(&mut self) -> bool {
        let mut joined = false;
        for edge in self.moved_page_edges(false) {
            let (section_idx, at, page_start) = edge;
            if page_start != EdgePlace::Join {
                continue;
            }
            let paragraphs = &self.document.sections[section_idx].paragraphs;
            let above = self.flow_end_above(section_idx, paragraphs, at.0);
            let moved = write_page_edge(
                &mut self.document.sections[section_idx].paragraphs,
                edge,
                above,
                &self.styles,
                self.dpi,
            );
            joined |= !moved.is_empty();
            for index in moved {
                self.mark_paragraph_dirty(section_idx, index);
            }
            self.mark_section_dirty(section_idx);
        }
        joined
    }

    /// 한컴은 쪽 위 어울림 표가 자라면 표 높이를 다시 정하고 그 표 바깥 상자 아래에서 시작한 쪽의 줄을
    /// 모두 같은 차이만큼 내린다. 저장 줄이 옛 바닥에 남으면 표 아래에서 시작한 쪽으로 읽지 못해 본문이
    /// 쪽 위로 올라간다.
    fn sync_page_square_table(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
        (previous_px, measured_px): (f64, f64),
    ) -> bool {
        let section = &mut self.document.sections[section_idx];
        let layout = PageLayoutInfo::from_page_def(
            &section.section_def.page_def,
            &Self::find_column_def_for_paragraph(&section.paragraphs, para_idx),
            self.dpi,
        );
        let paragraphs = &mut section.paragraphs;
        let first_vpos =
            |para: &Paragraph| para.line_segs.first().map_or(0, |seg| seg.vertical_pos);
        let opener = (1..=para_idx)
            .rev()
            .find(|&index| {
                paragraphs[index].column_type != ColumnBreakType::None
                    || first_vpos(&paragraphs[index]) < first_vpos(&paragraphs[index - 1])
            })
            .unwrap_or(0);
        let Control::Table(table) = &mut paragraphs[para_idx].controls[control_idx] else {
            return false;
        };
        let (Ok(previous), Ok(content @ 1..)) = (
            u32::try_from(px_to_hwpunit(previous_px, self.dpi)),
            u32::try_from(px_to_hwpunit(measured_px, self.dpi)),
        ) else {
            return false;
        };
        if table.caption.is_some() {
            return false;
        }
        let declared = table.common.height;
        // 저장 줄은 선언 높이의 바닥을 가리킨다. 표 크기를 먼저 고친 편집은 직전 쪽 나누기가 잰 높이다.
        let owned = [declared, previous].into_iter().find_map(|height| {
            if let Control::Table(table) = &mut paragraphs[para_idx].controls[control_idx] {
                table.common.height = height;
            }
            stored_page_square_origin(paragraphs, opener, &layout, self.dpi)
                .filter(|&(owner, control, _)| (owner, control) == (para_idx, control_idx))
                .map(|(_, _, below)| (height, below))
        });
        let Control::Table(table) = &mut paragraphs[para_idx].controls[control_idx] else {
            return false;
        };
        table.common.height = declared;
        let Some((height, below)) = owned.filter(|&(height, _)| height != content) else {
            return false;
        };
        table.sync_ctrl_height(content);
        let delta = content as i32 - height as i32;
        for index in shift_following(paragraphs, (below, 0), None, delta, Flow::Body) {
            self.mark_paragraph_dirty(section_idx, index);
        }
        self.recompose_paragraph(section_idx, para_idx);
        true
    }

    fn sync_tac_host_row(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
        (previous_px, measured_px): (f64, f64),
        captions_px: [f64; 2],
    ) -> bool {
        let Some(para) = self
            .document
            .sections
            .get(section_idx)
            .and_then(|section| section.paragraphs.get(para_idx))
        else {
            return false;
        };
        let Some(Control::Table(table)) = para.controls.get(control_idx) else {
            return false;
        };
        if is_page_square(&table.common) {
            return self.sync_page_square_table(
                section_idx,
                para_idx,
                control_idx,
                (previous_px, measured_px),
            );
        }
        // 붙여 띄운 표의 높이는 줄에 담기지 않는다. 표 높이를 다시 정하고 아래 줄만 옮긴다.
        let floats = is_pasted_float(&para.controls[control_idx]);
        if !(table.common.treat_as_char || floats) || table.common.height == 0 {
            return false;
        }
        // 위·아래 캡션은 표 아래·위에 캡션 높이와 간격만큼 줄을 더 차지한다. 표가 자라도 캡션
        // 몫은 그대로라 표 높이 차이만 줄에 더한다. 왼쪽·오른쪽 캡션 줄은 아직 맞추지 않는다.
        let [previous_caption_hu, caption_hu] = match &table.caption {
            None => [0; 2],
            Some(caption)
                if matches!(
                    caption.direction,
                    CaptionDirection::Top | CaptionDirection::Bottom
                ) =>
            {
                captions_px.map(|px| {
                    if px > 0.0 {
                        i64::from(px_to_hwpunit(px, self.dpi)) + i64::from(caption.spacing)
                    } else {
                        0
                    }
                })
            }
            Some(_) => return false,
        };
        // 저장 줄이 없는 문단(표 크기를 바꾼 뒤 등)은 줄을 맞출 것 없이 표 높이만 다시 정한다. 옛
        // 높이로 저장하면 다시 열 때 표를 그 높이로 눌러 앞 쪽에 끼워 넣는다.
        let content = px_to_rounded_hu(measured_px, self.dpi) - caption_hu;
        // 한 번에 묶은 편집에서 문단을 나누면 줄을 먼저 다시 짜, 줄이 이미 새 행 높이를 담는다.
        let margins = i64::from(table.outer_margin_top) + i64::from(table.outer_margin_bottom);
        let line_fits = !floats
            && (i64::from(table.common.height) - content).abs() > ROUNDING_HU
            && control_line_seg_index(para, control_idx)
                .and_then(|row| para.line_segs.get(row))
                .is_some_and(|seg| {
                    let line_table = i64::from(seg.text_height) - margins - caption_hu;
                    seg.tag & LineSeg::TAG_IMPLEMENTATION_PROPERTY == 0
                        && (line_table - content).abs() <= ROUNDING_HU
                });
        if line_fits || floats || para_has_no_stored_line_segs(para) {
            let Ok(content @ 1..) = u32::try_from(content) else {
                return false;
            };
            let declared = table.common.height;
            // 줄·칸 명령은 표 높이를 먼저 고치므로 직전에 잰 높이가 옛 높이다. 캡션이 자란 몫은 그 줄을 다시 짤 때
            // 이미 옮겼으므로 그때의 캡션을 뺀다.
            let old = if declared == content {
                u32::try_from(px_to_rounded_hu(previous_px, self.dpi) - previous_caption_hu)
                    .unwrap_or(0)
            } else {
                declared
            };
            if let Some(Control::Table(table)) = self.document.sections[section_idx].paragraphs
                [para_idx]
                .controls
                .get_mut(control_idx)
            {
                table.sync_ctrl_height(content);
            }
            let outer = |height: u32| i64::from(height) + margins + caption_hu;
            let moved = !line_fits
                && self.shift_below_unlined_host(
                    section_idx,
                    (para_idx, control_idx),
                    (outer(old), outer(content)),
                );
            if declared == content && !moved {
                return false;
            }
            // 이번 쪽 나누기는 옛 높이로 뒤 문단을 놓았다.
            self.recompose_paragraph(section_idx, para_idx);
            return true;
        }
        // 표 외곽 상자 전체가 그 줄의 글자 높이일 때만 표가 그 저장 줄을 소유한다.
        let Some(row) = control_line_seg_index(para, control_idx) else {
            return false;
        };
        let Some(seg) = para.line_segs.get(row) else {
            return false;
        };
        let declared = i64::from(table.common.height);
        // 줄이 담은 표 높이가 선언 높이와 같아야 한다. 칸 그림 속성 변경처럼 표 크기를 먼저 고친 편집은 선언 높이가 줄보다 앞서 있으므로,
        // 직전 쪽 나누기가 잰 높이를 담은 줄도 그 표의 줄로 본다.
        let old_band = i64::from(seg.text_height);
        let row_table = old_band - margins - caption_hu;
        let previous = i64::from(px_to_hwpunit(previous_px, self.dpi)) - caption_hu;
        // 캡션 높이는 px 왕복 반올림만큼 저장값과 어긋날 수 있다.
        let tolerance = if caption_hu == 0 { 0 } else { ROUNDING_HU };
        // 줄은 함께 놓인 표 가운데 가장 큰 표만큼 높다. 작은 표가 자라 그 표를 넘으면 줄도 자란다.
        let neighbor = tallest_neighbor(para, control_idx, row).filter(|_| caption_hu == 0);
        if seg.tag & LineSeg::TAG_IMPLEMENTATION_PROPERTY != 0
            || ((row_table - declared).abs() > tolerance
                && (row_table - previous).abs() > ROUNDING_HU
                && neighbor != Some(old_band))
        {
            return false;
        }
        let row_content = neighbor.map_or(content, |outer| content.max(outer - margins));
        let paragraphs = &mut self.document.sections[section_idx].paragraphs;
        let shifted = resize_owned_row(
            paragraphs,
            para_idx,
            control_idx,
            row,
            row_table,
            row_content,
            Flow::Body,
        );
        if neighbor.is_some() && (shifted.is_some() || (declared - content).abs() > ROUNDING_HU) {
            // 줄 높이를 다른 표가 정해도 이 표의 높이는 자기 행 내용이다.
            if let (Ok(content @ 1..), Some(Control::Table(table))) = (
                u32::try_from(content),
                paragraphs[para_idx].controls.get_mut(control_idx),
            ) {
                table.sync_ctrl_height(content);
            }
        } else if shifted.is_none() {
            return false;
        }
        let shifted = shifted.unwrap_or_default();
        self.recompose_paragraph(section_idx, para_idx);
        self.mark_paragraph_dirty(section_idx, para_idx);
        for index in shifted {
            self.mark_paragraph_dirty(section_idx, index);
        }
        self.mark_section_dirty(section_idx);
        true
    }
}

/// 잰 행 높이 합(px)을 HWPUNIT으로 되돌린다. 행마다 HWPUNIT에서 바꾼 px를 더한 값이라 버리면 1씩 모자란다.
fn px_to_rounded_hu(px: f64, dpi: f64) -> i64 {
    (px * crate::renderer::HWPUNIT_PER_INCH / dpi).round() as i64
}

/// 그 쪽에 그린 본문 줄 (문단, 줄)의 위끝(px).
fn body_line_tops(node: &RenderNode, section: usize, tops: &mut HashMap<(usize, usize), f64>) {
    match &node.node_type {
        RenderNodeType::TextLine(line) if line.section_index == Some(section) => {
            if let (Some(para), Some(index), None) =
                (line.para_index, line.line_index, &line.caption_owner)
            {
                tops.entry((para, index as usize)).or_insert(node.bbox.y);
            }
        }
        RenderNodeType::Table(_)
        | RenderNodeType::TextBox
        | RenderNodeType::Header
        | RenderNodeType::Footer
        | RenderNodeType::MasterPage
        | RenderNodeType::FootnoteArea => return,
        _ => {}
    }
    for child in &node.children {
        body_line_tops(child, section, tops);
    }
}

/// 본문을 아래로 밀 수 있는 쪽·종이 기준 어울림 개체.
fn is_page_square(common: &CommonObjAttr) -> bool {
    !common.treat_as_char
        && common.text_wrap == TextWrap::Square
        && matches!(common.vert_rel_to, VertRelTo::Page | VertRelTo::Paper)
}

#[derive(Clone, Copy)]
enum Flow {
    Body,
    Nested,
}

/// `from`(문단, 줄)부터 같은 저장 흐름의 vpos를 `delta`만큼 옮기고 옮긴 문단을 돌려준다.
/// 쪽·단 시작으로 vpos가 앞줄보다 작아지는 줄부터는 저장 좌표를 그대로 둔다. 한컴이 쪽 아래에
/// 맞춰 앞 문단에 겹쳐 적은 마지막 문단은 쪽 아래를 떠나므로 앞 문단 끝에 이어 붙인다.
/// 파서가 HWP3 자연 쪽 경계에서 승격한 합성 쪽 나눔(`page_break_synthesized`)은 사용자 나눔이
/// 아니다. 본문이 자라 바로 앞 문단 끝이 본문 바닥을 넘으면 그 경계는 옛 자리이므로 나눔을 풀고
/// 흐름에 잇는다. 두면 넘친 앞 문단 하나만 든 쪽이 생긴다. 한컴은 합성 나눔 없이 다시 흘리고
/// 저장도 합성 나눔을 내보내지 않으므로, 풀지 않으면 화면만 저장본보다 한 쪽 많다.
/// 잇는 경계는 하나다. 그 뒤 경계는 옮긴 내용이 새 쪽에 들어가는지 알 수 없어 그대로 둔다.
fn shift_following(
    paragraphs: &mut [Paragraph],
    from: (usize, usize),
    mut previous_end: Option<i32>,
    mut delta: i32,
    flow: Flow,
) -> Vec<usize> {
    let mut body_bottom = (matches!(flow, Flow::Body) && delta > 0)
        .then(|| crate::renderer::composer::single_column_body_height(paragraphs))
        .flatten();
    let mut shifted = Vec::new();
    let mut previous_first = None;
    for (index, next) in paragraphs.iter_mut().enumerate().skip(from.0) {
        let mut stale_break = false;
        if index > from.0 && next.column_type != ColumnBreakType::None {
            stale_break = next.column_type == ColumnBreakType::Page
                && next.page_break_synthesized
                && body_bottom
                    .zip(previous_end)
                    .is_some_and(|(bottom, end)| end.saturating_add(delta) > bottom);
            if !stale_break {
                break;
            }
            next.column_type = ColumnBreakType::None;
            next.page_break_synthesized = false;
            body_bottom = None;
        }
        let start = if index == from.0 { from.1 } else { 0 };
        let end = paragraph_flow_end(next);
        let Some(first) = next.line_segs.get(start).map(|seg| seg.vertical_pos) else {
            previous_end = end.or(previous_end);
            continue;
        };
        if let Some(end) = previous_end.filter(|&end| first < end) {
            // 쪽 아래에서 겹친 본문만 이어 붙인다. 칸 안에서는 앞 문단 끝보다 작은 자리가 새 흐름이다.
            if !stale_break
                && (matches!(flow, Flow::Nested)
                    || previous_first.is_none_or(|previous| first < previous))
            {
                break;
            }
            delta = delta.saturating_add(end - first);
        }
        previous_first = Some(first);
        previous_end = end;
        let stop = (start + 1..next.line_segs.len())
            .find(|&line| next.line_segs[line].vertical_pos < next.line_segs[line - 1].vertical_pos)
            .unwrap_or(next.line_segs.len());
        next.stored_flow_shifted = true;
        for seg in &mut next.line_segs[start..stop] {
            seg.vertical_pos = seg.vertical_pos.saturating_add(delta);
        }
        // HWPX 저장이 되돌려 쓰는 원본 vpos도 같은 줄만큼 옮긴다.
        if let Some(positions) = next.source_line_seg_vertical_pos.as_mut() {
            for position in positions.iter_mut().take(stop).skip(start) {
                *position = position.saturating_add(delta);
            }
        }
        shifted.push(index);
        if stop < next.line_segs.len() {
            break;
        }
    }
    shifted
}

/// 항목이 시작하는 (문단, 줄).
fn item_start(item: &PageItem) -> Option<(usize, usize)> {
    match item {
        PageItem::FullParagraph { para_index } | PageItem::Table { para_index, .. } => {
            Some((*para_index, 0))
        }
        PageItem::PartialParagraph {
            para_index,
            start_line,
            ..
        } => Some((*para_index, *start_line)),
        _ => None,
    }
}

/// 항목에서 같은 문단의 앞줄에 이어 놓인 줄.
fn item_inner_lines(item: &PageItem, para: &Paragraph) -> std::ops::Range<usize> {
    let count = para.line_segs.len();
    match item {
        PageItem::FullParagraph { .. } => 1..count,
        PageItem::PartialParagraph {
            start_line,
            end_line,
            ..
        } => start_line + 1..(*end_line).min(count),
        _ => 0..0,
    }
}

/// 그 줄부터 지금 쪽 나누기에 맞는 좌표로 적고 옮긴 문단을 돌려준다. 한컴은 쪽 첫 문단의 첫 줄
/// vpos를 그 문단 위 간격으로, 나뉜 문단의 이어진 첫 줄은 0으로, 나머지 줄은 앞줄 끝에 이어 적는다.
fn write_page_edge(
    paragraphs: &mut [Paragraph],
    (_, at, page_start): ShiftedPageEdge,
    above: i32,
    styles: &ResolvedStyleSet,
    dpi: f64,
) -> Vec<usize> {
    if let EdgePlace::Drawn(top) = page_start {
        let Some(para) = paragraphs.get_mut(at.0) else {
            return Vec::new();
        };
        let Some(stored) = para.line_segs.get(at.1).map(|line| line.vertical_pos) else {
            return Vec::new();
        };
        for line in &mut para.line_segs[at.1..] {
            line.vertical_pos += top - stored;
        }
        // HWPX 저장이 되돌려 쓰는 원본 vpos도 같은 줄만큼 옮긴다.
        for position in (para.source_line_seg_vertical_pos.iter_mut().flatten()).skip(at.1) {
            *position += top - stored;
        }
        return vec![at.0];
    }
    let edge = if at == (0, 0) {
        (paragraphs.first())
            .and_then(|para| para.line_segs.first())
            .map(|line| (line.vertical_pos, line.vertical_pos))
    } else if page_start != EdgePlace::Join {
        continues_previous(paragraphs, at)
    } else {
        restarts_flow(paragraphs, at)
            .map(|(first, end)| (first, if at.1 == 0 { above } else { end }))
    };
    let Some((first, previous_end)) = edge else {
        return Vec::new();
    };
    let spacing = |index: usize, side: fn(&ResolvedParaStyle) -> f64| {
        styles
            .para_styles
            .get(paragraphs[index].para_shape_id as usize)
            .filter(|_| at.1 == 0)
            .map_or(0, |style| px_to_hwpunit(side(style), dpi).max(0))
    };
    let before = spacing(at.0, |style| style.spacing_before);
    let (top, limit) = if let EdgePlace::Below(placed) = page_start {
        (placed.saturating_add(before), Some(previous_end))
    } else {
        let after = spacing(at.0.saturating_sub(1), |style| style.spacing_after);
        (previous_end.saturating_add(after + before), None)
    };
    shift_following(paragraphs, at, limit, top.saturating_sub(first), Flow::Body)
}

/// 구역 첫 쪽이 첫 문단으로 시작하고 첫 줄을 아래로 미는 개체가 없는데 그 줄이 쪽 맨 앞에 있지 않은가.
fn starts_below_page_top(paragraphs: &[Paragraph], items: &[PageItem]) -> bool {
    let Some(first) = paragraphs.first() else {
        return false;
    };
    let pushes = |common: &CommonObjAttr| {
        !common.treat_as_char
            && !matches!(
                common.text_wrap,
                TextWrap::BehindText | TextWrap::InFrontOfText
            )
    };
    items.first().map(item_start) == Some(Some((0, 0)))
        && first.line_segs.first().is_some_and(|line| {
            line.vertical_pos > 0 && line.tag & LineSeg::TAG_IMPLEMENTATION_PROPERTY == 0
        })
        && !items.iter().any(|item| {
            paragraphs.get(item.para_index()).is_some_and(|para| {
                para.controls.iter().any(|control| {
                    crate::document_core::queries::hwpctrl_sets::control_common(control)
                        .is_some_and(|common| {
                            pushes(common)
                                && (item.para_index() == 0 || common.vert_rel_to != VertRelTo::Para)
                        })
                })
            })
        })
}

/// 저장 줄이 앞줄 흐름에 이어 있으면 (그 줄 vpos, 앞줄 끝).
fn continues_previous(paragraphs: &[Paragraph], at: (usize, usize)) -> Option<(i32, i32)> {
    let (first, _, previous_end) = stored_line_pair(paragraphs, at)?;
    (first >= previous_end).then_some((first, previous_end))
}

/// 저장 줄이 쪽·단 맨 앞으로 되감겨 있으면 (그 줄 vpos, 앞줄 끝).
fn restarts_flow(paragraphs: &[Paragraph], at: (usize, usize)) -> Option<(i32, i32)> {
    let (first, previous, previous_end) = stored_line_pair(paragraphs, at)?;
    (first < previous).then_some((first, previous_end))
}

/// 그 문단 위에서 가장 가까운, 저장 줄이 있는 문단.
fn last_saved_above(paragraphs: &[Paragraph], index: usize) -> Option<usize> {
    (paragraphs.get(..index)?.iter()).rposition(|para| !para.line_segs.is_empty())
}

/// 한컴이 저장한 그 줄의 시작 위치와 바로 앞줄의 시작·끝 위치.
fn stored_line_pair(
    paragraphs: &[Paragraph],
    (para_idx, line): (usize, usize),
) -> Option<(i32, i32, i32)> {
    let para = paragraphs.get(para_idx)?;
    let first = para.line_segs.get(line)?;
    if first.tag & LineSeg::TAG_IMPLEMENTATION_PROPERTY != 0 {
        return None;
    }
    let (owner, previous) = match line.checked_sub(1) {
        Some(index) => (para, &para.line_segs[index]),
        None => {
            let parent = &paragraphs[last_saved_above(paragraphs, para_idx)?];
            (parent, parent.line_segs.last()?)
        }
    };
    Some((
        first.vertical_pos,
        previous.vertical_pos,
        line_flow_end(previous, owner.controls.is_empty()),
    ))
}

/// 그 줄에 나란히 놓인 다른 글자처럼 취급 표 가운데 가장 큰 바깥 높이(HWPUNIT).
fn tallest_neighbor(para: &Paragraph, control_idx: usize, row: usize) -> Option<i64> {
    (para.controls.iter().enumerate())
        .filter(|&(index, _)| {
            index != control_idx && control_line_seg_index(para, index) == Some(row)
        })
        .filter_map(|(_, control)| match control {
            Control::Table(table) if table.common.treat_as_char && table.caption.is_none() => Some(
                i64::from(table.common.height)
                    + i64::from(table.outer_margin_top)
                    + i64::from(table.outer_margin_bottom),
            ),
            _ => None,
        })
        .max()
}

/// 한 문단 목록(본문·셀·글상자) 안에서 `paragraphs[para_idx]`의 글자처럼 취급 표가
/// `declared`에서 `content`로 높이가 바뀌었을 때, 표가 놓인 저장 줄과 같은 저장 흐름의
/// 뒤 문단 vpos를 같은 차이만큼 옮기고 표 높이를 갱신한다.
/// 바뀐 뒤 문단 번호 목록을 돌려주며, 아무것도 바꾸지 않으면 None이다.
pub(crate) fn move_host_row(
    paragraphs: &mut [Paragraph],
    para_idx: usize,
    control_idx: usize,
    declared: i64,
    content: i64,
) -> Option<Vec<usize>> {
    let para = paragraphs.get(para_idx)?;
    let Some(Control::Table(table)) = para.controls.get(control_idx) else {
        return None;
    };
    if !table.common.treat_as_char
        || table.caption.is_some()
        || table.common.height == 0
        || declared <= 0
    {
        return None;
    }
    // 표 외곽 상자 전체가 그 줄의 글자 높이일 때만 표가 그 저장 줄을 소유한다.
    let row = control_line_seg_index(para, control_idx)?;
    let seg = para.line_segs.get(row)?;
    let old_band =
        declared + i64::from(table.outer_margin_top) + i64::from(table.outer_margin_bottom);
    if seg.tag & LineSeg::TAG_IMPLEMENTATION_PROPERTY != 0 || i64::from(seg.text_height) != old_band
    {
        return None;
    }
    resize_owned_row(
        paragraphs,
        para_idx,
        control_idx,
        row,
        declared,
        content,
        Flow::Nested,
    )
}

/// 본문과 중첩 표의 줄 소유 판정은 다르지만, 높이와 저장 좌표는 같은 방식으로 고친다.
fn resize_owned_row(
    paragraphs: &mut [Paragraph],
    para_idx: usize,
    control_idx: usize,
    row: usize,
    previous: i64,
    content: i64,
    flow: Flow,
) -> Option<Vec<usize>> {
    let delta = i32::try_from(content.checked_sub(previous)?).ok()?;
    let content = u32::try_from(content).ok()?;
    let old_band = paragraphs[para_idx].line_segs[row].text_height;
    let new_band = old_band.checked_add(delta)?;
    if content == 0 || delta.unsigned_abs() <= ROUNDING_HU as u32 || old_band <= 0 || new_band <= 0
    {
        return None;
    }
    // 줄 높이를 고치기 전에 옛 문단 끝을 기준으로 다음 문단의 쪽 경계를 판정한다.
    let limit = paragraphs[para_idx].line_segs[row].vertical_pos;
    let mut moved = shift_following(paragraphs, (para_idx, row + 1), Some(limit), delta, flow);
    moved.retain(|&index| index != para_idx);
    let para = &mut paragraphs[para_idx];
    if let Control::Table(table) = &mut para.controls[control_idx] {
        table.sync_ctrl_height(content);
    }
    for (index, seg) in para.line_segs.iter_mut().enumerate() {
        // 문단 최대 높이를 공유한 줄만 맞춘다. 같은 높이의 다른 표가 소유한 줄은 그대로 둔다.
        if seg.line_height == old_band && (index == row || seg.text_height != old_band) {
            seg.line_height = new_band;
        }
        if index == row {
            seg.text_height = new_band;
            seg.baseline_distance = ((i64::from(seg.baseline_distance) * i64::from(new_band)
                + i64::from(old_band) / 2)
                / i64::from(old_band)) as i32;
        }
    }
    Some(moved)
}

/// 한 문단 목록 안에서 `paragraphs[para_idx]`에 문단 기준으로 붙은 위아래 배치 표
/// (글자처럼 취급 아님)가 `declared`에서 `height`로 높이가 바뀌었을 때, 옛 표 아래 끝보다
/// 아래에 저장된 그 문단의 줄과 같은 저장 흐름의 뒤 문단 vpos를 같은 차이만큼 옮긴다.
/// 표 높이(sz)는 바꾸지 않는다. 옮긴 뒤 문단 번호 목록을 돌려주며, 옮길 것이 없으면 None이다.
pub(crate) fn move_block_below(
    paragraphs: &mut [Paragraph],
    para_idx: usize,
    control_idx: usize,
    declared: i64,
    height: i64,
) -> Option<Vec<usize>> {
    let para = paragraphs.get(para_idx)?;
    let Some(Control::Table(table)) = para.controls.get(control_idx) else {
        return None;
    };
    if table.common.treat_as_char
        || table.common.text_wrap != TextWrap::TopAndBottom
        || table.common.vert_rel_to != VertRelTo::Para
        || declared <= 0
    {
        return None;
    }
    let delta = i32::try_from(height - declared).ok()?;
    if i64::from(delta).abs() <= ROUNDING_HU {
        return None;
    }
    // 표 윗변은 앵커 문단 첫 줄에서 세로 오프셋만큼 내려온 자리다.
    let first = para.line_segs.first()?;
    let old_bottom =
        i64::from(first.vertical_pos) + i64::from(table.common.vertical_offset as i32) + declared;
    let below = |seg: &LineSeg| {
        seg.tag & LineSeg::TAG_IMPLEMENTATION_PROPERTY == 0
            && i64::from(seg.vertical_pos) >= old_bottom
    };
    // 앵커와 같은 흐름에 있는 줄만 옮긴다. 다음 문단을 따로 시작하면 앵커 끝과의 비교가 빠진다.
    let mut row = 0;
    while let Some(seg) = para.line_segs.get(row) {
        if row > 0 && seg.vertical_pos < para.line_segs[row - 1].vertical_pos {
            return None;
        }
        if below(seg) {
            break;
        }
        row += 1;
    }
    let next_below = paragraphs[para_idx + 1..]
        .iter()
        .find_map(|next| next.line_segs.first())
        .is_some_and(below);
    if row == para.line_segs.len() && !next_below {
        return None;
    }
    let end = if next_below {
        paragraphs.len()
    } else {
        para_idx + 1
    };
    let mut moved = shift_following(
        &mut paragraphs[..end],
        (para_idx, row),
        None,
        delta,
        Flow::Nested,
    );
    if moved.is_empty() {
        return None;
    }
    moved.retain(|&index| index != para_idx);
    Some(moved)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(positions: &[i32]) -> Paragraph {
        Paragraph {
            line_segs: positions
                .iter()
                .enumerate()
                .map(|(i, &vertical_pos)| LineSeg {
                    text_start: i as u32 * 8,
                    vertical_pos,
                    text_height: 100,
                    line_height: 100,
                    baseline_distance: 80,
                    ..Default::default()
                })
                .collect(),
            source_line_seg_vertical_pos: Some(positions.to_vec()),
            ..Default::default()
        }
    }

    fn host(positions: &[i32], inline: bool) -> Paragraph {
        let mut para = lines(positions);
        let mut table = Table::default();
        table.common.treat_as_char = inline;
        table.common.height = 100;
        table.common.vert_rel_to = VertRelTo::Para;
        table.common.text_wrap = TextWrap::TopAndBottom;
        para.controls.push(Control::Table(Box::new(table)));
        para
    }

    fn assert_positions(para: &Paragraph, positions: &[i32]) {
        assert_eq!(
            para.line_segs
                .iter()
                .map(|line| line.vertical_pos)
                .collect::<Vec<_>>(),
            positions
        );
        assert_eq!(
            para.source_line_seg_vertical_pos.as_deref(),
            Some(positions)
        );
    }

    #[test]
    fn nested_host_stops_at_rewind_inside_host_and_keeps_other_table_height() {
        let mut paras = [host(&[200, 300, 0], true), lines(&[100])];
        assert_eq!(move_host_row(&mut paras, 0, 0, 100, 150), Some(vec![]));
        assert_positions(&paras[0], &[200, 350, 0]);
        assert_positions(&paras[1], &[100]);
        assert_eq!(paras[0].line_segs[0].baseline_distance, 120);
        assert_eq!(paras[0].line_segs[1].line_height, 100);
        assert!(paras[0].stored_flow_shifted);
    }

    #[test]
    fn nested_host_checks_old_end_and_moves_each_continuation_once() {
        let mut paras = [host(&[100], true), lines(&[200]), lines(&[250])];
        assert_eq!(move_host_row(&mut paras, 0, 0, 100, 150), Some(vec![1]));
        assert_positions(&paras[1], &[250]);
        assert_positions(&paras[2], &[250]);
        assert!(!paras[2].stored_flow_shifted);
        let mut reset = [host(&[100, 0], true), lines(&[100])];
        assert_eq!(move_host_row(&mut reset, 0, 0, 100, 150), Some(vec![]));
        assert_positions(&reset[0], &[100, 0]);
        assert_positions(&reset[1], &[100]);
    }

    #[test]
    fn nested_block_moves_only_rows_below_table_in_same_flow() {
        let mut paras = [host(&[0, 100, 200], false), lines(&[300, 0]), lines(&[100])];
        assert_eq!(move_block_below(&mut paras, 0, 0, 100, 70), Some(vec![1]));
        assert_positions(&paras[0], &[0, 70, 170]);
        assert_positions(&paras[1], &[270, 0]);
        assert_positions(&paras[2], &[100]);
        let mut reset = [host(&[0, 100], false), lines(&[150])];
        assert_eq!(move_block_below(&mut reset, 0, 0, 100, 150), Some(vec![]));
        assert_positions(&reset[1], &[150]);
    }

    #[test]
    fn each_table_finds_its_own_measurement_in_a_copy_at_swapped_addresses() {
        // 스냅샷으로 바꿔 끼운 사본의 표는 방금 지운 문서의 다른 표가 쓰던 메모리에 놓일 수 있다.
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        for rows in [2, 3] {
            core.create_table_native(0, 0, 0, rows, 1).unwrap();
        }
        let places = |core: &DocumentCore| {
            let paragraphs = core.document.sections[0].paragraphs.iter().enumerate();
            paragraphs
                .flat_map(|(para, p)| (0..p.controls.len()).map(move |control| (para, control)))
                .filter(|&(para, control)| {
                    let control = &core.document.sections[0].paragraphs[para].controls[control];
                    matches!(control, Control::Table(_))
                })
                .collect::<Vec<_>>()
        };
        let measured = |core: &DocumentCore| {
            let rows = places(core).into_iter().map(|(para, control)| {
                let table = core.measured_sections[0].get_measured_table(para, control);
                table.map(|table| table.row_heights.len())
            });
            rows.collect::<Vec<_>>()
        };
        assert_eq!(measured(&core), [Some(2), Some(3)]);

        let [first, second] = places(&core)[..] else {
            panic!("표 둘");
        };
        let mut take = |(para, control): (usize, usize)| {
            let controls = &mut core.document.sections[0].paragraphs[para].controls;
            std::mem::replace(&mut controls[control], Control::Table(Box::default()))
        };
        let (Control::Table(mut a), Control::Table(mut b)) = (take(first), take(second)) else {
            panic!("표 둘");
        };
        std::mem::swap(&mut *a, &mut *b);
        for ((para, control), table) in [(first, b), (second, a)] {
            core.document.sections[0].paragraphs[para].controls[control] = Control::Table(table);
        }
        core.measured_sections[0].follow_tables(&core.document.sections[0].paragraphs);
        assert_eq!(measured(&core), [Some(2), Some(3)]);
    }
}
