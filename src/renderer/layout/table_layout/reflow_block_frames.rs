//! 재조판 호스트가 발행한 점유와 원점을 전체/부분 배치가 함께 소비한다.

use super::{LayoutEngine, ResolvedStyleSet};
use crate::model::paragraph::Paragraph;
use crate::model::table::Table;
use crate::renderer::float_placement::{ReflowBlockCellFlow, ReflowBlockOrigin};
use crate::renderer::hwpunit_to_px;
use crate::renderer::page_layout::LayoutRect;

/// 표를 둔 바깥 문단의 자리.
#[derive(Clone, Copy)]
pub(in crate::renderer::layout) struct TableHostAnchor {
    /// 문단이 놓인 단의 (왼쪽, 폭).
    pub column: (f64, f64),
    /// 문단의 (왼쪽, 오른쪽) 여백.
    pub margins: (f64, f64),
    pub table_y: f64,
    /// 문단 위끝. 앞 쪽에서 이어진 표 조각에는 없다.
    pub para_y: Option<f64>,
}

pub(in crate::renderer::layout) struct ReflowBlockHostScope<'a> {
    slot: &'a std::cell::Cell<Option<TableHostAnchor>>,
}

/// 문서가 바뀌지 않는 한 범위에서 반복되는 전체 측정을 담는다.
#[derive(Default)]
pub(in crate::renderer) struct ScanMeasureCache {
    reflow: std::collections::HashMap<
        (usize, usize),
        Option<std::sync::Arc<crate::renderer::height_measurer::MeasuredTable>>,
    >,
    child_rows: std::collections::HashMap<(usize, usize), Vec<f64>>,
    external_flows: std::collections::HashMap<
        (usize, usize),
        Option<crate::renderer::float_placement::ReflowExternalTableFlow>,
    >,
    cell_paragraphs: std::collections::HashMap<
        (usize, u64, u8, bool),
        std::sync::Arc<crate::renderer::composer::ComposedParagraph>,
    >,
}

fn scan_cache_key(table: &Table) -> (usize, usize) {
    (
        table as *const Table as usize,
        table.cells.as_ptr() as usize,
    )
}

pub(in crate::renderer) struct ReflowMeasurementScope<'a> {
    slot: Option<&'a std::cell::RefCell<Option<ScanMeasureCache>>>,
}

impl Drop for ReflowMeasurementScope<'_> {
    fn drop(&mut self) {
        if let Some(slot) = self.slot {
            slot.borrow_mut().take();
        }
    }
}

impl Drop for ReflowBlockHostScope<'_> {
    fn drop(&mut self) {
        self.slot.set(None);
    }
}

impl LayoutEngine {
    /// 전체 표·중첩 높이 조회가 같은 측정기의 부모 물리 프레임을 소비한다.
    /// 저장 문서 전체에 적용하지 않고 기존 혼합 재조판 호스트가 있는 표만 측정한다.
    pub(in crate::renderer::layout) fn measured_reflow_block_table(
        &self,
        table: &Table,
        styles: &ResolvedStyleSet,
    ) -> Option<std::sync::Arc<crate::renderer::height_measurer::MeasuredTable>> {
        let key = scan_cache_key(table);
        if let Some(measured) = self
            .reflow_measure_cache
            .borrow()
            .as_ref()
            .and_then(|cache| cache.reflow.get(&key))
        {
            return measured.clone();
        }
        let measured = self.measure_reflow_block_table(table, styles);
        self.keep_measurement(table, |cache| {
            cache.reflow.insert(key, measured.clone());
        });
        measured
    }

    /// 켠 캐시에 측정을 넣는다. 병합 칸 조각처럼 배치 중에 만든 사본은 버려진 주소를 다른 사본이
    /// 다시 쓰므로 넣지 않는다. 넣으면 같은 문서가 열 때마다 다르게 그려진다.
    fn keep_measurement<T>(&self, source: &T, insert: impl FnOnce(&mut ScanMeasureCache)) {
        if !self.render_normalization.borrow().owns_source(source) {
            return;
        }
        if let Some(cache) = self.reflow_measure_cache.borrow_mut().as_mut() {
            insert(cache);
        }
    }

    /// 켠 캐시에 든 외부 자식 흐름. 바깥 `None`은 아직 계산하지 않았다는 뜻이다.
    pub(in crate::renderer::layout) fn cached_external_flow(
        &self,
        table: &Table,
    ) -> Option<Option<crate::renderer::float_placement::ReflowExternalTableFlow>> {
        self.reflow_measure_cache
            .borrow()
            .as_ref()
            .and_then(|cache| cache.external_flows.get(&scan_cache_key(table)).copied())
    }

    pub(in crate::renderer::layout) fn cache_external_flow(
        &self,
        table: &Table,
        flow: Option<crate::renderer::float_placement::ReflowExternalTableFlow>,
    ) {
        self.keep_measurement(table, |cache| {
            cache.external_flows.insert(scan_cache_key(table), flow);
        });
    }

    /// 셀 문단의 셀 폭 구성. 쪽마다 컷 끝 간격을 물을 때 긴 문단 전체를 다시 구성하지 않는다.
    pub(in crate::renderer::layout) fn cached_cell_unit_paragraph(
        &self,
        para: &Paragraph,
        text_direction: u8,
        line_wrap_squeeze: bool,
        inner_width: f64,
        styles: &ResolvedStyleSet,
    ) -> std::sync::Arc<crate::renderer::composer::ComposedParagraph> {
        let key = (
            para as *const Paragraph as usize,
            inner_width.to_bits(),
            text_direction,
            line_wrap_squeeze,
        );
        let cached = self
            .reflow_measure_cache
            .borrow()
            .as_ref()
            .and_then(|cache| cache.cell_paragraphs.get(&key).cloned());
        if let Some(comp) = cached {
            return comp;
        }
        let comp = std::sync::Arc::new(self.compose_cell_unit_paragraph(
            para,
            text_direction,
            line_wrap_squeeze,
            inner_width,
            styles,
        ));
        self.keep_measurement(para, |cache| {
            cache
                .cell_paragraphs
                .insert(key, std::sync::Arc::clone(&comp));
        });
        comp
    }

    /// 자식 표 전체의 행 높이(`resolve_row_heights`, 측정 없음·완화 패딩).
    /// 컷 높이를 행마다 물을 때 표 전체를 다시 구성하지 않는다.
    pub(in crate::renderer::layout) fn resolved_child_rows(
        &self,
        child: &Table,
        styles: &ResolvedStyleSet,
    ) -> Vec<f64> {
        let key = scan_cache_key(child);
        let cached = self
            .reflow_measure_cache
            .borrow()
            .as_ref()
            .and_then(|cache| cache.child_rows.get(&key).cloned());
        if let Some(rows) = cached {
            // 계산 경로와 같은 저장 프레임 기록을 남긴다.
            self.remember_stored_frame_rows(child, &rows);
            return rows;
        }
        let rows = self.resolve_row_heights(
            child,
            usize::from(child.col_count),
            usize::from(child.row_count),
            None,
            styles,
            true,
        );
        self.keep_measurement(child, |cache| {
            cache.child_rows.insert(key, rows.clone());
        });
        rows
    }

    /// 문서가 바뀌지 않는 한 번의 조판·배치 동안 같은 표의 전체 측정을 한 번만 한다.
    /// 행·칸마다 부모 표 전체를 다시 재면 표 크기의 제곱으로 느려진다.
    /// 이미 켠 범위 안에서는 바깥 범위가 캐시를 소유한다.
    pub(in crate::renderer) fn reflow_measurement_scope(&self) -> ReflowMeasurementScope<'_> {
        let mut cache = self.reflow_measure_cache.borrow_mut();
        let owner = cache.is_none();
        if owner {
            *cache = Some(Default::default());
        }
        ReflowMeasurementScope {
            slot: owner.then_some(&self.reflow_measure_cache),
        }
    }

    /// 조판기의 일회용 배치기는 버려질 때까지 캐시를 켠다. 조판 중에는 문서가 바뀌지 않는다.
    pub(in crate::renderer) fn keep_reflow_measurements(&self) {
        self.reflow_measure_cache
            .borrow_mut()
            .get_or_insert_with(Default::default);
    }

    fn measure_reflow_block_table(
        &self,
        table: &Table,
        styles: &ResolvedStyleSet,
    ) -> Option<std::sync::Arc<crate::renderer::height_measurer::MeasuredTable>> {
        let profile = self.profile.get();
        let column_spacing = self.section_column_spacing_hu.get();
        // 같은 조판 범위에서 후보 행·병합 셀마다 표 전체를 재측정하지 않는다.
        // 원장은 표와 스타일의 borrow가 끝나면 사라진다.
        if let Some(measured) =
            self.table_row_heights
                .get_reflow_block(table, styles, profile, column_spacing)
        {
            return measured;
        }
        let measured = if !profile.hwp3_layout()
            && table.cells.iter().any(|cell| {
                crate::renderer::float_placement::has_reflow_block_cell_host(&cell.paragraphs)
            }) {
            let measure = self.measure_table_for_row_frames(table, styles);
            measure
                .row_frame_heights
                .is_some()
                .then(|| std::sync::Arc::new(measure))
        } else {
            None
        };
        self.table_row_heights.put_reflow_block(
            table,
            styles,
            profile,
            column_spacing,
            measured.clone(),
        );
        measured
    }

    pub(in crate::renderer::layout) fn measure_table_for_row_frames(
        &self,
        table: &Table,
        styles: &ResolvedStyleSet,
    ) -> crate::renderer::height_measurer::MeasuredTable {
        let profile = self.profile.get();
        let measurer = crate::renderer::height_measurer::HeightMeasurer::new(self.dpi)
            .with_stored_geometry_policy(profile.stored_geometry_policy())
            .with_native_hwp5(profile.hwp5_stored_pagination_layout())
            .with_hwpx_stored_layout(profile.hwpx_stored_layout())
            .with_session_edited(profile.session_edited())
            .with_render_normalization(self.render_normalization_overlay());
        if let Some(spacing) = self.section_column_spacing_hu.get() {
            measurer.set_section_column_spacing_hu(spacing);
        }
        measurer.measure_table(table, 0, 0, styles)
    }

    /// 셀 단위 나눔의 페이지 초과 여부는 호스트 밴드와 부동 자식 프레임을 구분한다.
    /// 부동 자식까지 합친 전체 높이는 예약·배치에서 유지한다. 그 확장만으로 셀 내부
    /// 나눔을 허용하면 한 쪽에 들어가는 호스트에 붙은 자식도 부모 정책과 달리 잘린다.
    pub(in crate::renderer) fn reflow_cellbreak_row_host_band_height(
        &self,
        table: &Table,
        row: usize,
        styles: &ResolvedStyleSet,
    ) -> Option<f64> {
        if table.layout_page_break() != crate::model::table::TablePageBreak::CellBreak {
            return None;
        }
        let cells = self.indexed_row_cut_cell_order(table, row);
        if cells.is_empty() {
            return None;
        }
        let mut height = 0.0_f64;
        for index in cells {
            let cell = &table.cells[index];
            if cell.row_span != 1 {
                return None;
            }
            let flow = self.reflow_block_cell_flow_in_cell(cell, table, styles)?;
            // 제한 없는 자식의 독립 스트림은 이 부모 프레임의 원자 단위가 아니다.
            if flow
                .origins
                .iter()
                .flatten()
                .flatten()
                .any(|o| o.host_relative)
            {
                return None;
            }
            let (_, _, top, bottom) = self.resolve_stored_nested_cell_padding(cell, table, styles);
            height = height.max(flow.host_bottom + top + bottom);
        }
        Some(height)
    }

    /// 셀·투명 래퍼의 재귀 배치가 외부 문단의 원점을 덮어쓰지 않는다.
    pub(in crate::renderer::layout) fn reflow_block_host_scope(
        &self,
        root: bool,
        anchor: TableHostAnchor,
    ) -> Option<ReflowBlockHostScope<'_>> {
        if !root || self.reflow_block_host_anchor.get().is_some() {
            return None;
        }
        self.reflow_block_host_anchor.set(Some(anchor));
        Some(ReflowBlockHostScope {
            slot: &self.reflow_block_host_anchor,
        })
    }

    /// 칸 틀을 벗어난 개체의 왼쪽 위. 표를 둔 바깥 문단과 단을 기준으로 한다.
    pub(in crate::renderer::layout) fn cell_object_host_origin(
        &self,
        common: &crate::model::shape::CommonObjAttr,
        width: f64,
    ) -> Option<(f64, f64)> {
        use crate::model::shape::{HorzAlign, HorzRelTo, VertAlign};
        if !crate::renderer::float_placement::leaves_cell_frame(common)
            || !matches!(common.vert_align, VertAlign::Top | VertAlign::Inside)
        {
            return None;
        }
        let host = self.reflow_block_host_anchor.get()?;
        let (left, frame) = match common.horz_rel_to {
            HorzRelTo::Paper => {
                let paper = self.page_reference_rects().1;
                (paper.x, paper.width)
            }
            HorzRelTo::Page => {
                let body = self.page_reference_rects().0;
                (body.x, body.width)
            }
            HorzRelTo::Column => host.column,
            HorzRelTo::Para => (
                host.column.0 + host.margins.0,
                host.column.1 - host.margins.0 - host.margins.1,
            ),
        };
        let offset = hwpunit_to_px(common.horizontal_offset as i32, self.dpi);
        let x = match crate::renderer::object_alignment::page_horz_align(common.horz_align) {
            HorzAlign::Right | HorzAlign::Outside => left + frame - width - offset,
            HorzAlign::Center => left + (frame - width) / 2.0 + offset,
            _ => left + offset,
        };
        let y = host.para_y? + hwpunit_to_px(common.vertical_offset as i32, self.dpi);
        Some((x, y))
    }

    /// 빈 재조판 호스트의 글자 높이가 아니라 실제 첫 소유 유닛의 컷 높이.
    /// 사전 이월과 부분 배치가 같은 자식 행·여백의 원장을 소비한다.
    pub(in crate::renderer) fn reflow_row_opening_cut_height(
        &self,
        table: &Table,
        row: usize,
        styles: &ResolvedStyleSet,
    ) -> Option<f64> {
        let cells = self.indexed_row_cut_cell_order(table, row);
        if cells.is_empty() {
            return None;
        }
        let mut end_cut = Vec::with_capacity(cells.len());
        for index in cells {
            let cell = &table.cells[index];
            if cell.row_span != 1 {
                return None;
            }
            self.reflow_block_cell_flow_in_cell(cell, table, styles)?;
            end_cut.push(self.cell_units(cell, table, styles).len().min(1));
        }
        Some(self.row_cut_content_height(table, row, &[], &end_cut, styles))
    }

    /// 부모 셀의 흐름 예산은 제한 없는 부동 개체의 가시 viewport가 아니다.
    /// 원본 컷은 보존하고 가시 viewport는 물리 용지 경계를 소비한다.
    pub(in crate::renderer::layout) fn unrestricted_cell_float_area(
        &self,
        fallback: &LayoutRect,
        origin: (Option<f64>, f64),
    ) -> LayoutRect {
        let x = origin.0.unwrap_or(fallback.x);
        let y = origin.1;
        LayoutRect {
            x,
            y,
            width: (self.current_paper_width.get() - x).max(0.0),
            height: (self.current_page_height.get() - y).max(0.0),
        }
    }

    pub(in crate::renderer::layout) fn reflow_block_cell_flow(
        &self,
        paragraphs: &[Paragraph],
        styles: &ResolvedStyleSet,
    ) -> Option<ReflowBlockCellFlow> {
        if self.profile.get().hwp3_layout() {
            return None;
        }
        crate::renderer::float_placement::reflow_block_cell_flow(
            paragraphs,
            styles,
            self.dpi,
            |child| {
                self.reflow_unrestricted_table_flow(child, styles)
                    .map_or_else(
                        || self.nested_table_body_height(child, styles),
                        |flow| flow.effective_height,
                    )
            },
        )
    }

    /// 전체/부분 배치는 측정기가 실제 열·패딩으로 확정한 같은 본문 폭을 소비한다.
    pub(in crate::renderer::layout) fn reflow_block_cell_flow_in_cell(
        &self,
        cell: &crate::model::table::Cell,
        table: &Table,
        styles: &ResolvedStyleSet,
    ) -> Option<ReflowBlockCellFlow> {
        if !cell.paragraphs.iter().enumerate().any(|(pi, para)| {
            (crate::renderer::para_has_no_stored_line_segs(para) && !para.text.is_empty())
                || crate::renderer::float_placement::table_pushing_area_text(&cell.paragraphs, pi)
                    .is_some()
        }) {
            return self.reflow_block_cell_flow(&cell.paragraphs, styles);
        }
        // [#10092] 아래 실제 폭 경로는 이 셀이 재조판 호스트가 아니면 None 을 돌려준다
        // (`reflow_block_cell_flow_in_width` 의 첫 검사). 셀 판정을 표 전체 측정보다 먼저 해,
        // 호스트가 아닌 셀마다 표의 모든 셀을 다시 훑던 O(셀²) 비용을 없앤다. 결과는 같다.
        if !crate::renderer::float_placement::has_reflow_block_cell_host(&cell.paragraphs) {
            return None;
        }
        let measured = self.measured_reflow_block_table(table, styles)?;
        let width = measured
            .cells
            .iter()
            .find(|measured| {
                measured.row == usize::from(cell.row) && measured.col == usize::from(cell.col)
            })?
            .content_width;
        crate::renderer::float_placement::reflow_block_cell_flow_in_width(
            &cell.paragraphs,
            styles,
            self.dpi,
            width,
            self.profile.get().stored_geometry_policy(),
            |child| {
                self.reflow_unrestricted_table_flow(child, styles)
                    .map_or_else(
                        || self.nested_table_body_height(child, styles),
                        |flow| flow.effective_height,
                    )
            },
        )
    }

    /// 이미 조판한 문단은 공통 줄 점유 계산에 그 결과를 직접 넘긴다.
    pub(in crate::renderer::layout) fn reflow_block_cell_flow_composed(
        &self,
        paragraphs: &[Paragraph],
        composed: &[crate::renderer::composer::ComposedParagraph],
        styles: &ResolvedStyleSet,
    ) -> Option<ReflowBlockCellFlow> {
        if self.profile.get().hwp3_layout() {
            return None;
        }
        crate::renderer::float_placement::reflow_block_cell_flow_with_composed(
            paragraphs,
            composed,
            styles,
            self.dpi,
            |child| {
                self.reflow_unrestricted_table_flow(child, styles)
                    .map_or_else(
                        || self.nested_table_body_height(child, styles),
                        |flow| flow.effective_height,
                    )
            },
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(in crate::renderer::layout) fn reflow_block_table_origin(
        &self,
        flow: &ReflowBlockCellFlow,
        paragraph_index: usize,
        control_index: usize,
        table: &Table,
        text_left: f64,
        text_top: f64,
    ) -> Option<(Option<f64>, f64)> {
        let origin = flow
            .origins
            .get(paragraph_index)?
            .get(control_index)?
            .as_ref()?;
        self.resolve_reflow_block_origin(*origin, table, text_left, text_top, true)
    }

    /// 부분 컷이 확정한 본문 원점을 유지하며 같은 참조계로 각 조각을 배치한다.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::renderer::layout) fn reflow_block_fragment_table_origin(
        &self,
        flow: &ReflowBlockCellFlow,
        paragraph_index: usize,
        control_index: usize,
        table: &Table,
        text_left: f64,
        selected_flow_top: f64,
        owns_anchor: bool,
        opens_outer_frame: bool,
    ) -> Option<(Option<f64>, f64)> {
        let mut origin = *flow
            .origins
            .get(paragraph_index)?
            .get(control_index)?
            .as_ref()?;
        if !origin.host_relative {
            origin.top = if opens_outer_frame {
                hwpunit_to_px(i32::from(table.outer_margin_top), self.dpi)
            } else {
                0.0
            };
        } else if !owns_anchor {
            // 같은 부모 프레임에서 이미 소비한 문단 오프셋은 다음 쪽에서 반복하지 않는다.
            origin.top = 0.0;
        }
        self.resolve_reflow_block_origin(
            origin,
            table,
            text_left,
            selected_flow_top,
            opens_outer_frame,
        )
    }

    fn resolve_reflow_block_origin(
        &self,
        origin: ReflowBlockOrigin,
        table: &Table,
        text_left: f64,
        text_top: f64,
        opens_outer_top: bool,
    ) -> Option<(Option<f64>, f64)> {
        let offset = hwpunit_to_px(table.common.horizontal_offset as i32, self.dpi);
        let margin_left = hwpunit_to_px(i32::from(table.outer_margin_left), self.dpi);
        if origin.host_relative {
            let host = self.reflow_block_host_anchor.get()?;
            return Some((
                Some(host.column.0 + host.margins.0 + offset + margin_left),
                host.table_y
                    + origin.top
                    + if opens_outer_top {
                        hwpunit_to_px(i32::from(table.outer_margin_top), self.dpi)
                    } else {
                        0.0
                    },
            ));
        }
        Some((
            Some(text_left + offset + margin_left),
            text_top + origin.top,
        ))
    }
}
