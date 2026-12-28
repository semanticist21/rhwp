//! 글자 없는 문단에서 글자처럼 취급 표 여럿이 한 줄을 함께 쓰는 배치.
//!
//! 표를 차례대로 줄 하나씩에 짝지으면 한 줄의 둘째 표가 다음 줄에 있는 다른 표의 높이를 받는다.
//! 줄 높이가 그 줄에서 가장 큰 표 상자와 같을 때만 저장 줄의 소속을 따른다. 표가 입력으로 자라 저장
//! 줄보다 커졌으면 그 줄은 가장 큰 표만큼 높다. 한 문단에서 두 방식을 섞으면 표가 겹치거나 쪽이 늘므로
//! 표가 하나인 줄도 여기서 놓는다. 옆에 어울림 개체가 있으면 문단의 모든 표를 종전 경로로 놓는다.

use super::StoredTacControlPlacement;
use crate::model::control::Control;
use crate::model::paragraph::Paragraph;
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
            if tables()
                .map(outer_height)
                .max()
                .is_none_or(|height| (height - i64::from(line.line_height)).abs() > 10)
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
                hwpunit_to_px(para.line_segs[line].line_height, dpi),
                f64::max,
            )
    }

    /// 첫 줄과 그 아래 줄 간격의 높이(px).
    pub(in crate::renderer::typeset) fn first_line_advance(
        &self,
        para: &Paragraph,
        dpi: f64,
    ) -> f64 {
        let line = self.0[0].1;
        self.line_height(para, line, dpi) + hwpunit_to_px(para.line_segs[line].line_spacing, dpi)
    }

    /// 표 하나의 자리. `top`은 줄의 위 끝이고 `origin`은 이 단에서 문단이 시작한 흐름 위치다.
    pub(in crate::renderer::typeset) fn placement(
        &self,
        para: &Paragraph,
        control: usize,
        (origin, top): (f64, f64),
        spacing_after: f64,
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
        let pen = super::owned_row::stored_row_horizontal_pen(
            para,
            owner,
            width_until(usize::MAX),
            width_until(control),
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
        let line_height = self.line_height(para, owner, dpi);
        let last = self.0.last().is_some_and(|row| row.1 == owner);
        let end = top
            + line_height
            + hwpunit_to_px(line.line_spacing, dpi)
            + if last { spacing_after } else { 0.0 };
        Some(StoredTacControlPlacement {
            control_index: control,
            inline: InlineBoxPlacement {
                x: 0.0,
                y: top + (line_height - height) * ascent,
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
