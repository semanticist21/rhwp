//! 글자 없는 문단에서 글자처럼 취급 표 여럿이 한 줄을 함께 쓰는 배치.
//!
//! 표를 차례대로 줄 하나씩에 짝지으면 한 줄의 둘째 표가 다음 줄에 있는 다른 표의 높이를 받는다.
//! 줄 높이가 그 줄에서 가장 큰 표 상자와 같을 때만 저장 줄의 소속을 따른다. 표가 입력으로 자라 저장
//! 줄보다 커졌으면 그 줄은 가장 큰 표만큼 높다. 한 문단에서 두 방식을 섞으면 표가 겹치거나 쪽이 늘므로
//! 표가 하나인 줄도 여기서 놓는다. 어울림 개체를 비킨 줄은 저장 줄의 시작과 폭이 이미 그 옆을 가리킨다.

use super::StoredTacControlPlacement;
use crate::model::control::Control;
use crate::model::paragraph::{LineSeg, Paragraph};
use crate::model::table::Table;
use crate::renderer::composer::inline_picture_ascent_ratio;
use crate::renderer::float_placement::InlineBoxPlacement;
use crate::renderer::height_measurer::MeasuredTable;
use crate::renderer::hwpunit_to_px;
use crate::renderer::layout::control_line_seg_index;
use crate::renderer::style_resolver::ResolvedStyleSet;

/// (컨트롤, 그 표의 줄, 바깥 여백을 더한 표 높이 px)
pub(in crate::renderer::typeset) struct SharedRows(Vec<(usize, usize, f64)>);

fn outer_height(table: &Table) -> i64 {
    i64::from(table.common.height)
        + i64::from(table.outer_margin_top)
        + i64::from(table.outer_margin_bottom)
}

fn outer_width(table: &Table) -> i64 {
    i64::from(table.common.width)
        + i64::from(table.outer_margin_left)
        + i64::from(table.outer_margin_right)
}

fn table_at(para: &Paragraph, control: usize) -> Option<&Table> {
    match para.controls.get(control)? {
        Control::Table(table) => Some(table),
        _ => None,
    }
}

/// 문서를 열 때 우리가 만든 줄은 표가 자라도 높이를 따라 고치지 않으므로 높이를 믿지 않는다.
fn stored_height(line: &LineSeg) -> Option<i32> {
    (line.tag & LineSeg::TAG_IMPLEMENTATION_PROPERTY == 0).then_some(line.line_height)
}

/// 줄을 놓는 단의 폭·높이와 문단 아래 간격, 이 쪽에서 글을 옆으로 비키게 하는 개체의 세로 구간(단 상대 px).
pub(in crate::renderer::typeset) struct RowColumn {
    pub width: f64,
    pub height: f64,
    pub spacing_after: f64,
    pub side_wraps: Vec<std::ops::Range<f64>>,
}

impl SharedRows {
    /// 표 둘 이상이 함께 쓰는 줄이 있고 모든 표 줄의 높이와 폭이 맞는 문단이면 표마다의 줄이다.
    /// `measured`는 이 문단의 표를 지금 내용으로 잰 높이다.
    pub(in crate::renderer::typeset) fn of(
        para: &Paragraph,
        para_idx: usize,
        measured: &[MeasuredTable],
        dpi: f64,
    ) -> Option<Self> {
        if !para.text.is_empty() || para.stored_text_partition_is_dirty() {
            return None;
        }
        let mut rows = Vec::new();
        for (index, control) in para.controls.iter().enumerate() {
            match control {
                Control::Table(table)
                    if table.common.treat_as_char
                        && table.caption.is_none()
                        && !super::table_has_notes(table) =>
                {
                    let line = control_line_seg_index(para, index)?;
                    let grown = measured
                        .iter()
                        .find(|entry| entry.para_index == para_idx && entry.control_index == index)?
                        .total_height
                        - hwpunit_to_px(table.common.height as i32, dpi);
                    let height = hwpunit_to_px(outer_height(table) as i32, dpi) + grown.max(0.0);
                    rows.push((index, line, height));
                }
                Control::SectionDef(_)
                | Control::ColumnDef(_)
                | Control::Header(_)
                | Control::Footer(_)
                | Control::PageNumberPos(_)
                | Control::PageHide(_) => {}
                _ => return None,
            }
        }
        let mut shared = false;
        for group in rows.chunk_by(|left, right| left.1 == right.1) {
            let line = para.line_segs.get(group[0].1)?;
            let tables = || group.iter().filter_map(|row| table_at(para, row.0));
            // 표 높이를 px로 재고 되돌리며 생긴 오차는 같은 높이로 본다.
            let tallest = tables().map(outer_height).max()?;
            if stored_height(line).is_some_and(|height| (tallest - i64::from(height)).abs() > 10)
                || (group.len() > 1
                    && tables().map(outer_width).sum::<i64>() > i64::from(line.segment_width))
            {
                return None;
            }
            shared |= group.len() > 1;
        }
        shared.then_some(Self(rows))
    }

    pub(in crate::renderer::typeset) fn line(&self, control: usize) -> Option<usize> {
        let row = self.0.iter().find(|row| row.0 == control)?;
        Some(row.1)
    }

    /// 그 줄에서 앞서 놓은 표가 없는가.
    pub(in crate::renderer::typeset) fn opens_line(&self, control: usize) -> bool {
        let line = self.line(control);
        self.0
            .iter()
            .find(|row| Some(row.1) == line)
            .is_some_and(|row| row.0 == control)
    }

    /// 그 줄의 높이(px). 지금 내용으로 잰 표가 저장 줄보다 크면 그 표의 높이다.
    pub(in crate::renderer::typeset) fn line_height(
        &self,
        para: &Paragraph,
        line: usize,
        dpi: f64,
    ) -> f64 {
        (self.0.iter())
            .filter(|row| row.1 == line)
            .map(|row| row.2)
            .fold(
                stored_height(&para.line_segs[line])
                    .map_or(0.0, |height| hwpunit_to_px(height, dpi)),
                f64::max,
            )
    }

    /// 표 하나의 자리. `top`은 줄의 위 끝이고 `origin`은 이 단에서 문단이 시작한 흐름 위치다.
    pub(in crate::renderer::typeset) fn placement(
        &self,
        para: &Paragraph,
        control: usize,
        (origin, top): (f64, f64),
        column: &RowColumn,
        styles: &ResolvedStyleSet,
        dpi: f64,
    ) -> Option<StoredTacControlPlacement> {
        let owner = self.line(control)?;
        let group = || self.0.iter().filter(|row| row.1 == owner);
        let px = |hu: i64| hwpunit_to_px(hu as i32, dpi);
        let line = para.line_segs.get(owner)?;
        let width_until = |end: usize| -> f64 {
            group()
                .filter(|row| row.0 < end)
                .filter_map(|row| table_at(para, row.0))
                .map(|table| px(outer_width(table)))
                .sum()
        };
        let line_height = self.line_height(para, owner, dpi);
        let style = styles.para_styles.get(para.para_shape_id as usize)?;
        let mut lane = (
            hwpunit_to_px(line.column_start, dpi),
            hwpunit_to_px(line.segment_width, dpi),
        );
        // 우리가 만든 줄은 문서를 열 때의 자리에서 그림 옆으로 비켰다. 표가 자라 그림 아래나 다음 쪽으로
        // 간 줄은 비킬 것이 없으므로 단의 처음부터 쓴다.
        if stored_height(line).is_none()
            && lane.0 > style.margin_left + 1.0
            && !(column.side_wraps.iter())
                .any(|wrap| wrap.start < top + line_height && top < wrap.end)
        {
            lane = (
                style.margin_left,
                column.width - style.margin_left - style.margin_right,
            );
        }
        let pen = super::owned_row::row_horizontal_pen(
            para,
            owner,
            lane,
            (width_until(usize::MAX), width_until(control)),
            styles,
            dpi,
        )?;
        // 키가 다른 표는 문단의 세로 정렬 기준선에 맞춘다.
        let ascent = styles
            .para_styles
            .get(para.para_shape_id as usize)
            .map_or(0.85, |style| {
                inline_picture_ascent_ratio(style.vertical_alignment)
            });
        let height = self.0.iter().find(|row| row.0 == control)?.2;
        // 표 하나가 쪽보다 커지면 줄 끝은 쪽 밖에 있다. 옆 표는 쪽에 보이는 만큼의 줄에 맞춘다.
        let visible = line_height.min(column.height - top);
        let last = self.0.last().is_some_and(|row| row.1 == owner);
        let end = top
            + line_height
            + hwpunit_to_px(line.line_spacing, dpi)
            + if last { column.spacing_after } else { 0.0 };
        Some(StoredTacControlPlacement {
            control_index: control,
            inline: InlineBoxPlacement {
                x: 0.0,
                y: top + (visible - height).max(0.0) * ascent,
                clearance: 0.0,
                resolved_x: false,
                advance_end: Some(end),
                stored_horizontal_pen: Some(pen),
                flow_origin: Some(origin),
                stored_column_frame: None,
            },
            end,
            rebase_line_origin: false,
            stored_page_origin: None,
        })
    }
}
