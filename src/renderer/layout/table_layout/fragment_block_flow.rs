//! 저장 줄 위치를 쓸 수 없는 병합 칸이나 그 조각에서 자리차지 표와 글줄이 쌓이는 자리.
//!
//! 쪽 경계가 문단 사이를 지난 조각과, 저장할 때 쪽에서 나뉘어 줄 위치가 되감긴 채 지금은 한 쪽에
//! 놓인 칸이 여기에 든다.

use super::{LayoutEngine, ResolvedStyleSet};
use crate::model::control::Control;
use crate::model::paragraph::{LineSeg, Paragraph};
use crate::renderer::composer::{control_is_width_neutral_marker, ComposedParagraph};
use crate::renderer::float_placement::{table_flow_vertical_offset_hu, ReflowBlockCellFlow};
use crate::renderer::hwpunit_to_px;

/// 조각의 첫 문단을 0으로 센 배치. 저장 줄 위치는 저장할 때의 쪽나눔을 따르므로 쓰지 않는다.
pub(in crate::renderer::layout) struct FragmentBlockFlow {
    first_para: usize,
    flow: ReflowBlockCellFlow,
    /// 문단마다 차지하기 시작하는 자리와 표를 가졌는지. 표가 글줄을 밀면 표의 윗변에서 시작한다.
    paragraphs: Vec<(f64, bool)>,
    /// 화면에만 있는 안내문 줄이 뒤 문단을 민 거리.
    guide_shift: f64,
}

impl FragmentBlockFlow {
    pub(in crate::renderer::layout) fn height(&self) -> f64 {
        self.flow.bottom
    }

    /// 앞 문단이 `y`에서 끝난 뒤 이 문단의 첫 글줄이 놓이는 자리.
    pub(in crate::renderer::layout) fn line_top(
        &mut self,
        para_index: usize,
        y: f64,
        text_top: f64,
    ) -> Option<f64> {
        let index = para_index.checked_sub(self.first_para)?;
        let (top, _) = *self.paragraphs.get(index)?;
        if index > 0 && !self.paragraphs[index - 1].1 {
            self.guide_shift = self.guide_shift.max(y - text_top - top);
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
        })
    }
}
