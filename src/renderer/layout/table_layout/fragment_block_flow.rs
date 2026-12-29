//! 저장 줄 위치를 쓸 수 없는 병합 칸이나 그 조각에서 자리차지 표와 글줄이 쌓이는 자리.
//!
//! 쪽 경계가 지난 칸의 조각과, 저장할 때 쪽에서 나뉘어 줄 위치가 되감긴 채 지금은 한 쪽에
//! 놓인 칸이 여기에 든다.

use super::{LayoutEngine, ResolvedStyleSet};
use crate::model::control::Control;
use crate::model::paragraph::{LineSeg, Paragraph};
use crate::model::table::{Cell, Table};
use crate::renderer::composer::{control_is_width_neutral_marker, ComposedParagraph};
use crate::renderer::float_placement::{table_flow_vertical_offset_hu, ReflowBlockCellFlow};
use crate::renderer::hwpunit_to_px;

/// 조각의 첫 문단을 0으로 센 배치. 저장 줄 위치는 저장할 때의 쪽나눔을 따르므로 쓰지 않는다.
pub(in crate::renderer::layout) struct FragmentBlockFlow {
    first_para: usize,
    flow: ReflowBlockCellFlow,
    /// 문단마다 차지하기 시작하는 자리와 표를 가졌는지. 표가 글줄을 밀면 표의 윗변에서 시작한다.
    paragraphs: Vec<(f64, bool)>,
    /// 화면에만 있는 안내문 줄이 뒤 문단을 민 거리. 칸에 남은 자리만큼만 민다. 행 높이는 인쇄하지
    /// 않는 안내문을 세지 않으므로 더 밀면 실제 글이 칸 밖으로 잘린다.
    guide_shift: f64,
    /// 쪽 경계가 문단 안을 지나지 않았다. 이런 조각은 온전한 칸처럼 제 띠 안에서 정렬한다.
    pub(in crate::renderer::layout) whole_paragraphs: bool,
}

impl FragmentBlockFlow {
    /// 칸 상자에 다 들어갈 때만 다시 쌓는다. 쪽나눔이 상자보다 많은 글을 준 조각을 펴 쌓으면
    /// 상자 밖으로 잘리는 글이 는다.
    pub(in crate::renderer::layout) fn height(&self) -> f64 {
        self.flow.bottom
    }

    /// 앞 문단이 `y`에서 끝난 뒤 이 문단의 첫 글줄이 놓이는 자리. `bottom`은 칸 안쪽 아래다.
    pub(in crate::renderer::layout) fn line_top(
        &mut self,
        para_index: usize,
        y: f64,
        (text_top, bottom): (f64, f64),
    ) -> Option<f64> {
        let index = para_index.checked_sub(self.first_para)?;
        let (top, _) = *self.paragraphs.get(index)?;
        if index > 0 && !self.paragraphs[index - 1].1 {
            let room = (bottom - text_top - self.flow.bottom).max(0.0);
            self.guide_shift = self.guide_shift.max((y - text_top - top).min(room));
        }
        Some(text_top + self.guide_shift + self.flow.paragraph_origins[index])
    }

    /// 이 문단의 표가 세로 오프셋을 재는 자리.
    pub(in crate::renderer::layout) fn table_paragraph_top(
        &self,
        para_index: usize,
        text_top: f64,
    ) -> Option<f64> {
        let index = para_index.checked_sub(self.first_para)?;
        let (top, _) = self.paragraphs.get(index)?;
        Some(text_top + self.guide_shift + top)
    }
}

impl LayoutEngine {
    /// 유닛 컷이 고른 조각. 쪽 경계가 문단 안을 지나면 그 문단은 이 조각이 가진 줄만 센다.
    pub(in crate::renderer::layout) fn fragment_block_flow_in_cut(
        &self,
        cell: &Cell,
        table: &Table,
        (start, end): (usize, usize),
        composed: &[ComposedParagraph],
        styles: &ResolvedStyleSet,
    ) -> Option<FragmentBlockFlow> {
        let units = self.cell_units(cell, table, styles);
        let end = end.min(units.len());
        let owned = units.get(start..end)?;
        let (first, last) = (owned.first()?.para_idx, owned.last()?.para_idx);
        let continued = start > 0 && units[start - 1].para_idx == first;
        let continues = units.get(end).is_some_and(|unit| unit.para_idx == last);
        if !continued
            && !continues
            && (first, last + 1) == (0, cell.paragraphs.len())
            && crate::renderer::cell_vpos_ladder_is_intact(&cell.paragraphs)
        {
            return None;
        }
        let paragraphs = cell.paragraphs.get(first..=last)?;
        // 표를 가진 문단이 나뉘면 표와 글줄 가운데 어느 쪽이 이 조각에 있는지 알 수 없다.
        let hosts_table = |para: &Paragraph| {
            para.controls
                .iter()
                .any(|control| matches!(control, Control::Table(_)))
        };
        if continued && hosts_table(paragraphs.first()?)
            || continues && hosts_table(paragraphs.last()?)
        {
            return None;
        }
        let mut composed = composed.get(first..=last)?.to_vec();
        let ranges = self.cell_line_ranges_from_cut(cell, table, styles, start, end);
        if continues {
            composed.last_mut()?.lines.truncate(ranges[last].1);
        }
        if continued {
            let lines = &mut composed.first_mut()?.lines;
            lines.drain(..ranges[first].0.min(lines.len()));
        }
        let mut flow = self.fragment_block_flow(paragraphs, &composed, first, styles)?;
        flow.whole_paragraphs = !continued && !continues;
        if continued {
            // 앞 간격은 문단이 시작한 조각에 있다.
            let lead = flow.flow.paragraph_origins[0];
            flow.flow.bottom -= lead;
            for (origin, (top, _)) in flow
                .flow
                .paragraph_origins
                .iter_mut()
                .zip(&mut flow.paragraphs)
            {
                *origin -= lead;
                *top -= lead;
            }
        }
        Some(flow)
    }

    /// 문단 기준 자리차지 표를 가진 조각만 다시 쌓는다. 표는 문단 맨 위에 놓이고, 같은 문단의
    /// 글은 표 아래에서 시작하며, 빈 앵커 줄은 표가 흡수한다.
    pub(in crate::renderer::layout) fn fragment_block_flow(
        &self,
        paragraphs: &[Paragraph],
        composed: &[ComposedParagraph],
        first_para: usize,
        styles: &ResolvedStyleSet,
    ) -> Option<FragmentBlockFlow> {
        let is_table = |control: &Control| matches!(control, Control::Table(_));
        if !paragraphs.iter().any(|p| p.controls.iter().any(is_table)) {
            return None;
        }
        let mut stacked = paragraphs.to_vec();
        for para in &mut stacked {
            // 누름틀 같은 표식은 글줄 안에 있고 따로 자리를 차지하지 않는다.
            if para.controls.iter().all(control_is_width_neutral_marker) {
                para.controls.clear();
            }
            for line in &mut para.line_segs {
                line.tag |= LineSeg::TAG_IMPLEMENTATION_PROPERTY;
            }
        }
        let flow = self.reflow_block_cell_flow_composed(&stacked, composed, styles)?;
        if flow.external_bottom.is_some() {
            return None;
        }
        let paragraphs = paragraphs
            .iter()
            .enumerate()
            .map(|(index, para)| {
                let line = flow.paragraph_origins[index];
                let table_top = para
                    .controls
                    .iter()
                    .zip(&flow.origins[index])
                    .filter_map(|(control, origin)| match (control, origin) {
                        (Control::Table(table), Some(origin)) => Some(
                            origin.top
                                - hwpunit_to_px(
                                    i32::from(table.outer_margin_top)
                                        + table_flow_vertical_offset_hu(&table.common),
                                    self.dpi,
                                ),
                        ),
                        _ => None,
                    })
                    .reduce(f64::min);
                (
                    table_top.map_or(line, |top| top.min(line)),
                    table_top.is_some(),
                )
            })
            .collect();
        Some(FragmentBlockFlow {
            first_para,
            flow,
            paragraphs,
            guide_shift: 0.0,
            whole_paragraphs: true,
        })
    }
}
