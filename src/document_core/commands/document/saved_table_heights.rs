//! 여러 쪽에 걸친 표의 높이(sz)를 저장할 때 첫 쪽에 놓인 조각의 높이로 적는다. 한컴이 적는 값이다. 편집 중인 문서의
//! 표 높이는 내용으로 정한 전체 높이라(`table_height`) 이 값은 저장 사본과 표 속성에만 쓴다.
use crate::document_core::table_height::cell_height;
use crate::document_core::DocumentCore;
use crate::model::control::Control;
use crate::model::document::Document;
use crate::model::table::{Table, TablePageBreak};
use crate::renderer::float_placement::rowbreak_fragment_bottom_inset_hu;
use crate::renderer::height_measurer::HeightMeasurer;
use crate::renderer::pagination::PageItem;
use crate::renderer::render_tree::RenderNodeType;
use crate::renderer::HWPUNIT_PER_INCH;

/// 본문 표 하나의 저장 높이: ((구역, 문단, 컨트롤), 높이).
pub(super) type SavedTableHeight = ((usize, usize, usize), u32);

/// 여러 쪽에 걸치면 첫 쪽 조각의 높이를 적는 표인가. 한컴 12.30은 쪽 경계에서 나누지 않는 표를 다음 쪽에 통째로
/// 두고 전체 높이를 적는다.
fn splits_height(table: &Table) -> bool {
    !table.common.treat_as_char && table.layout_page_break() != TablePageBreak::None
}

impl DocumentCore {
    /// 지금 문서의 조판 정책으로 표 하나의 행 높이를 재는 측정기.
    pub(crate) fn table_content_measurer(&self) -> HeightMeasurer {
        let profile = self.effective_layout_profile();
        HeightMeasurer::new(self.dpi)
            .with_hwp3_variant(profile.hwp3_layout())
            .with_stored_geometry_policy(profile.stored_geometry_policy())
            .with_native_hwp5(profile.hwp5_stored_pagination_layout())
            .with_hwpx_stored_layout(profile.hwpx_stored_layout())
            .with_hwp5_origin_hwpx(profile.hwp5_origin_hwpx())
            .with_render_normalization(std::sync::Arc::clone(&self.render_normalization.overlay))
    }

    /// 저장할 때 높이를 달리 적을 본문 표.
    pub(super) fn saved_table_heights(&self) -> Vec<SavedTableHeight> {
        let mut out = Vec::new();
        for (section, paragraphs) in (self.document.sections.iter().enumerate())
            .map(|(index, section)| (index, &section.paragraphs))
        {
            for (para, paragraph) in paragraphs.iter().enumerate() {
                for control in 0..paragraph.controls.len() {
                    let at = (section, para, control);
                    out.extend(self.saved_table_height(at).map(|height| (at, height)));
                }
            }
        }
        out
    }

    /// 저장할 때 적을 본문 표의 높이. 지금 높이를 그대로 적으면 None이다.
    pub(crate) fn saved_table_height(&self, at: (usize, usize, usize)) -> Option<u32> {
        let paragraph = (self.document.sections.get(at.0)?.paragraphs).get(at.1)?;
        let Control::Table(table) = paragraph.controls.get(at.2)? else {
            return None;
        };
        // 편집하지 않은 표에는 한컴이 적은 높이가 있다. 간격이 있는 표만 위 글이 자라 새로 나뉘면 조각 높이로 적는다.
        let split_when_loaded =
            (table.common.mark.get()).is_some_and(|mark| self.split_when_loaded.contains(&mark));
        if table.loaded_frame.is_some() && (table.cell_spacing <= 0 || split_when_loaded) {
            return None;
        }
        self.first_page_height(at.0, at.1, at.2, table)
            .filter(|&height| height != table.common.height)
    }

    /// 마지막 쪽 나누기에서 여러 쪽에 걸친 본문 표의 표지.
    pub(crate) fn split_body_tables(&self) -> std::collections::HashSet<u64> {
        let mut marks = std::collections::HashSet::new();
        for (section, result) in self.document.sections.iter().zip(&self.pagination) {
            let columns = result.pages.iter().flat_map(|page| &page.column_contents);
            for item in columns.flat_map(|column| &column.items) {
                let PageItem::PartialTable {
                    para_index,
                    control_index,
                    ..
                } = item
                else {
                    continue;
                };
                let control = (section.paragraphs.get(*para_index))
                    .and_then(|para| para.controls.get(*control_index));
                if let Some(Control::Table(table)) = control {
                    marks.extend(table.common.mark.get());
                }
            }
        }
        marks
    }

    /// 여러 쪽에 걸친 본문 표가 시작하는 쪽(문서 전체 번호)과 그 쪽의 마지막 행 다음 번호, 그 행을 잘랐는지. 한 쪽에 놓였으면 None이다.
    fn first_split_page(
        &self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
    ) -> Option<(usize, u16, bool)> {
        let before: usize = (self.pagination.iter().take(section_idx))
            .map(|result| result.pages.len())
            .sum();
        let pages = &self.pagination.get(section_idx)?.pages;
        pages.iter().enumerate().find_map(|(page, contents)| {
            let mut items = (contents.column_contents.iter()).flat_map(|column| &column.items);
            items.find_map(|item| match item {
                PageItem::PartialTable {
                    para_index,
                    control_index,
                    end_row,
                    end_cut,
                    ..
                } if (*para_index, *control_index) == (para_idx, control_idx) => Some((
                    before + page,
                    u16::try_from(*end_row).ok()?,
                    !end_cut.is_empty(),
                )),
                _ => None,
            })
        })
    }

    /// 첫 쪽에 놓인 표 조각의 높이. 한컴은 그 쪽의 줄과 바깥 간격을 더해 적는다. 그린 표 상자에는 괘선 몫이 더 있어
    /// 셀 상자로 잰다.
    fn first_page_height(
        &self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
        table: &Table,
    ) -> Option<u32> {
        // 간격 있는 표에 높이를 적지 않은 칸이 있으면 다시 열 때 조각에 어느 줄까지 놓였는지 알 수 없다.
        if !splits_height(table)
            || (table.cell_spacing > 0 && table.cells.iter().any(|cell| cell.height == 0))
        {
            return None;
        }
        let (page, end_row, cut) = self.first_split_page(section_idx, para_idx, control_idx)?;
        let boxes: Vec<_> = self
            .with_top_level_table(section_idx, para_idx, control_idx, page as u32, |node| {
                (node.children.iter())
                    .filter_map(|child| match &child.node_type {
                        RenderNodeType::TableCell(cell) => Some(((cell.row, cell.col), child.bbox)),
                        _ => None,
                    })
                    .collect()
            })
            .ok()??;
        let cells = (boxes.iter())
            .map(|(_, bbox)| (bbox.y, bbox.y + bbox.height))
            .reduce(|(top, bottom), (y, end)| (top.min(y), bottom.max(end)))?;
        // 간격 있는 표에서 쪽 본문보다 긴 조각은 나누지 못해 넘친 상자다. 한 쪽에 들어가는 높이가 아니므로 적지 않는다.
        let mut pages = self.pagination.iter().flat_map(|result| &result.pages);
        let body = pages.nth(page)?.layout.body_area;
        if table.cell_spacing > 0 && cells.1 - cells.0 > body.height {
            return None;
        }
        let hu = |px: f64| (px * HWPUNIT_PER_INCH / self.dpi).round() as i64;
        let spacing = i64::from(table.outer_cell_spacing_hu());
        let rows = hu(cells.1 - cells.0) + spacing;
        // 쪽 끝에서 자른 조각은 본문 아래에서 바깥 여백과 101(표 크기 조절을 막은 표는 2)을 남기고 닫는다. 한컴 저장본의
        // 자른 조각이 모두 이 값이다(견본 104개, 2024 저장본 59개).
        let room = hu(body.y + body.height - cells.0) + spacing / 2
            - i64::from(table.outer_margin_bottom)
            - i64::from(rowbreak_fragment_bottom_inset_hu(table));
        // 자른 행에 글보다 높게 적힌 칸이 있거나 행 경계에 합친 칸이 걸치면 조각은 쪽 끝까지 찬다.
        let spanned = !cut
            && (table.cells.iter())
                .any(|cell| cell.row < end_row && end_row < cell.row + cell.row_span);
        let cut_row = end_row.checked_sub(1).filter(|_| cut);
        let fills = spanned
            || cut_row.is_some_and(|row| {
                (table.cells.iter())
                    .filter(|cell| cell.row <= row && row < cell.row + cell.row_span)
                    .filter(|cell| cell_height(table, cell) == i64::from(cell.height))
                    .any(|cell| {
                        (boxes.iter())
                            .find(|(at, _)| *at == (cell.row, cell.col))
                            .is_some_and(|(_, bbox)| {
                                hu(bbox.y - cells.0) + i64::from(cell.height) > room
                            })
                    })
            });
        u32::try_from(if fills { room } else { rows.min(room) }).ok()
    }
}

/// 저장 사본의 표 높이를 적는다.
pub(super) fn apply_saved_table_heights(document: &mut Document, heights: &[SavedTableHeight]) {
    for &((section, para, control), height) in heights {
        let paragraph = &mut document.sections[section].paragraphs[para];
        if let Control::Table(table) = &mut paragraph.controls[control] {
            table.sync_ctrl_height(height);
        }
    }
}
