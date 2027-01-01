//! 저장할 때 내용이 넘친 표의 높이(sz)를 실제 행 높이 합으로 적는다.
//!
//! 한컴은 칸 높이(cellSz)는 선언값 그대로 두고 표 높이만 키워 저장한다. 다시 열 때 행 높이는
//! 내용으로 다시 재므로, 넘친 행만 커지고 다른 행은 선언 높이를 지킨다.
//!
//! 새로 만든 표의 높이는 만들 때 글자 크기로 어림한 값이다. 글자가 작아지면 실제 행보다 커지므로
//! 이 표만 줄어든 높이도 적는다.
use crate::document_core::DocumentCore;
use crate::model::control::Control;
use crate::model::document::Document;
use crate::model::paragraph::Paragraph;
use crate::model::table::{Cell, Table, TablePageBreak};
use crate::renderer::float_placement::{is_new_table_laid_out_by_rows, is_para_topbottom_float};
use crate::renderer::height_measurer::{HeightMeasurer, MeasuredTable};
use crate::renderer::pagination::PageItem;
use crate::renderer::render_tree::RenderNodeType;
use crate::renderer::{px_to_hwpunit, HWPUNIT_PER_INCH};

/// px 왕복 반올림 오차는 넘침으로 보지 않는다.
const ROUNDING_HU: u32 = 10;

fn content_height(measured: &MeasuredTable, dpi: f64) -> u32 {
    let rows = measured.cumulative_heights.last().copied().unwrap_or(0.0);
    px_to_hwpunit(rows, dpi).max(0) as u32
}

/// 선언 높이 0은 크기를 정하지 않은 원문 sentinel이다. 내용 높이로 덮지 않는다.
/// 칸 높이(cellSz) 합을 넘지 않은 내용은 넘친 행이 없다는 뜻이다. 한컴은 이때 표 높이를 저장값 그대로
/// 두므로(여러 쪽에 걸친 표는 행 합보다 작은 sz를 적는다) 행 합으로 덮지 않는다.
fn grown(table: &Table, content: u32) -> Option<u32> {
    let declared = table.common.height;
    let rows = table.edited_row_height_sum(&[]);
    (declared > 0
        && !table.holds_first_page_height()
        && content > declared.saturating_add(ROUNDING_HU)
        && content > rows.saturating_add(ROUNDING_HU))
    .then_some(content)
}

/// 저장할 표 높이. 고칠 것이 없으면 `None`.
///
/// 화면이 표 높이를 행의 최소값으로 쓰지 않는 새 표는 행 합을 그대로 적는다. 채운 칸의 줄이
/// HWPX에 실려(#10348) 다시 열 때는 표 높이를 행에 나눠 주므로, 어림값이 남으면 행이 늘어나
/// 쪽 밖으로 나간다. 파일에서 읽은 표의 높이는 한컴 조판값이므로 줄이지 않는다.
fn saved_height(table: &Table, content: u32) -> Option<u32> {
    let declared = table.common.height;
    // 누적 행 높이는 행 사이의 간격까지만 담는다. 표 높이에는 첫 행 위와 마지막 행 아래의 간격도
    // 들어간다(측정의 declared_table_body_height).
    let height = content.saturating_add_signed(table.outer_cell_spacing_hu());
    if is_new_table_laid_out_by_rows(table) {
        // 화소에서 HWPUNIT으로 되돌리며 1이 모자란 경우는 그대로 둔다.
        return (height > declared || height.saturating_add(1) < declared).then_some(height);
    }
    grown(table, height)
}

/// rhwp가 이번 세션에 다시 짠 칸 문단이 있는 표인가. 한컴이 저장한 줄을 그대로 가진 표는 그
/// 높이(sz)가 한컴 조판값이므로 rhwp 측정으로 덮어쓰지 않는다. 본문 표는 이번 편집의 재조판
/// 표시도 본다.
///
/// 파일에서 읽은 상태만으로는 다시 짠 증거가 되지 않는다 — 저장 줄이 없거나 옛 rhwp 줄
/// 표지(bit 31)를 지닌 칸 문단이라도 편집하지 않았으면 원본 높이를 쓴다. 한컴 2020은 이런
/// HWP 를 편집 없이 HWPX 로 저장해도 칸 줄을 새로 쓰지 않고 표 높이를 원본 그대로 둔다
/// (#8996, `samples/80168_regulatory_analysis.hwp` 표 184개 전부). rhwp 측정 높이로 키우면
/// 다시 열 때 그 선언 높이로 표를 통째로 다음 쪽에 넘겨 쪽 수가 157→159 로 갈렸다.
fn has_reflowed_cell_text(table: &Table) -> bool {
    table
        .cells
        .iter()
        .flat_map(|cell| &cell.paragraphs)
        .any(|paragraph| {
            // 빈 문단은 공백 규칙을 남기지 않으므로 칸 편집 표시도 본다(빈 칸에서 누른 Enter).
            // 재조판은 저장 태그를 보존하면서 새 줄·공백 규칙을 함께 발행할 수도 있다.
            // 그 발행 출처를 소비해야 중첩 셀의 정상 저장 태그를 미편집으로 오인하지 않는다.
            paragraph.cell_lines_edited
                || paragraph
                    .layout_space_metrics
                    .iter()
                    .zip(&paragraph.line_segs)
                    .any(|((start, _), line)| *start == line.text_start)
        })
}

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
            .with_session_edited(profile.session_edited())
            .with_render_normalization(std::sync::Arc::clone(&self.render_normalization.overlay))
    }

    /// `measurer`로 잰 `table`의 행 높이 합(HWPUNIT).
    pub(crate) fn table_content_height(&self, measurer: &HeightMeasurer, table: &Table) -> i64 {
        let measured = measurer.measure_table(table, 0, 0, &self.styles);
        i64::from(content_height(&measured, self.dpi))
    }

    pub(super) fn grown_table_heights(&self) -> Vec<Option<u32>> {
        match self.grown_table_heights_with_storage(&crate::storage::Unbounded) {
            Ok(value) => value,
            Err(never) => match never {},
        }
    }

    /// 이번 세션에 다시 짠 칸 문단이 있는 표인가. 문서를 열 때 다시 짠 줄(변경 추적 칸의 보이는
    /// 글 등)은 편집이 아니다 — 편집하지 않은 문서는 원본 표 높이를 쓴다(위 #8996 규칙). 그 줄을
    /// 근거로 키우면 여러 쪽에 걸친 변경 추적 표가 행 높이 합으로 커져 다시 열 때 쪽이 늘었다.
    /// 편집 여부는 그 표의 칸 편집 표시로도 판정한다 — 세션 편집 표시는 봉인한 원본 스트림을
    /// 지운 HWP5에만 서므로, 그것만 보면 HWPX·HWP3·새 문서의 칸 서식·Enter·붙여넣기·누름틀
    /// 채우기로 커진 행이 저장 표 높이에 실리지 않았다.
    fn cell_text_reflowed(&self, table: &Table) -> bool {
        (self.effective_layout_profile().session_edited() || table.has_edited_cell_lines())
            && has_reflowed_cell_text(table)
    }

    /// 이번 세션에 다시 짠 칸 문단이 있는 본문 표인가([`Self::cell_text_reflowed`]).
    fn body_table_reflowed(
        &self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
        table: &Table,
    ) -> bool {
        self.cell_text_reflowed(table)
            || self.table_text_reflowed_path_exists(section_idx, para_idx, control_idx)
    }

    /// 저장할 때 적을 본문 표 하나의 넘친 높이. 넘치지 않았거나 다시 짠 칸이 없으면 None이다.
    pub(crate) fn body_table_grown_height_with_storage<S: crate::storage::Storage>(
        &self,
        section_idx: usize,
        paragraph: &Paragraph,
        para_idx: usize,
        control_idx: usize,
        table: &Table,
        storage: &S,
    ) -> Result<Option<u32>, S::Error> {
        let profile = self.effective_layout_profile();
        let reflowed = self.body_table_reflowed(section_idx, para_idx, control_idx, table);
        let content = self
            .measured_tables
            .get(section_idx)
            .and_then(|tables| {
                tables.iter().find(|m| {
                    m.para_index == para_idx && m.control_index == control_idx
                })
            })
            .filter(|_| reflowed)
            .map(|measured| {
                // 같은 저장 host의 수직 프레임이 유지된 편집은 화면이
                // 수용한 닫힌 끝 행을 저장한다. 원시 셀 최소높이의 합으로
                // 그 여유를 다시 늘리지 않는다. 실제 줄 재배치는 기존 성장
                // 경로가 소유하며, 내용 하한·span·되감김은 공통 helper가 검증한다.
                let closed = if profile.hwp5_stored_pagination_layout()
                    && !self.table_text_reflowed_path_exists(section_idx, para_idx, control_idx)
                    && crate::renderer::float_placement::stored_inline_host_has_separate_float_frame(paragraph, table)
                {
                    crate::renderer::height_measurer::fit_measured_table_declared_tail_to_declared_height_with_storage(
                        measured, table, self.dpi, storage,
                    )?
                } else {
                    None
                };
                Ok::<u32, S::Error>(content_height(closed.as_ref().unwrap_or(measured), self.dpi))
            })
            .transpose()?;
        let split_when_loaded =
            (table.common.mark.get()).is_some_and(|mark| self.split_when_loaded.contains(&mark));
        let height = content.and_then(|value| {
            saved_height(table, value).or_else(|| {
                // 한 쪽에 놓인 표는 행 합보다 작은 높이를 적었어도 첫 쪽 조각이 아니다. 한컴 2024는 고친 칸이
                // 자라면 그만큼 키운 높이를 적는다.
                let height = value.saturating_add_signed(table.outer_cell_spacing_hu());
                (!split_when_loaded
                    && table.common.height > 0
                    && height > table.common.height.saturating_add(ROUNDING_HU)
                    && table.cells.iter().any(Cell::height_edited))
                .then_some(height)
            })
        });
        if !self.body_table_is_split(section_idx, para_idx, control_idx, table) {
            return Ok(height);
        }
        // 붙인 표의 칸에는 글이 든 높이가 적혀 있다(한컴은 위아래 여백만 적는다). 거기에 조각 높이를 함께 적으면 다시 열 때
        // 한컴이 나눈 표로 읽혀 쪽 끝 여유까지 한 줄을 더 받는다. 고치지 않은 표처럼 전체 높이를 적는다.
        if table.pasted_float {
            return Ok(height);
        }
        // 불러온 때부터 여러 쪽에 걸친 표에는 한컴이 적은 조각 높이가 있다. 한컴이 새로 나눈 표에 조각 높이를 적는
        // 것은 자리차지 표에서만 재었으므로 어울림 표 등은 적힌 높이를 그대로 둔다.
        // 간격이 있는 표는 이번에 정한 전체 높이도 조각 높이로 적는다.
        let keeps =
            height.is_none() && (table.cell_spacing <= 0 || table.holds_first_page_height());
        if keeps || split_when_loaded || !is_para_topbottom_float(&table.common) {
            return Ok(None);
        }
        Ok(self
            .first_page_height(section_idx, para_idx, control_idx, table)
            .or(height))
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

    /// 표 높이가 첫 쪽에 놓인 조각의 높이인 본문 표인가. 마지막 쪽 나누기에서 여러 쪽에 걸친 표다.
    pub(crate) fn body_table_is_split(
        &self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
        table: &Table,
    ) -> bool {
        splits_height(table)
            && (self.first_split_page(section_idx, para_idx, control_idx)).is_some()
    }

    /// 여러 쪽에 걸친 본문 표가 시작하는 쪽(문서 전체 번호). 한 쪽에 놓였으면 None이다.
    fn first_split_page(
        &self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
    ) -> Option<usize> {
        let before: usize = (self.pagination.iter().take(section_idx))
            .map(|result| result.pages.len())
            .sum();
        let pages = &self.pagination.get(section_idx)?.pages;
        let page = pages.iter().position(|page| {
            let mut items = page.column_contents.iter().flat_map(|column| &column.items);
            items.any(|item| {
                matches!(item, PageItem::PartialTable { para_index, control_index, .. }
                    if (*para_index, *control_index) == (para_idx, control_idx))
            })
        })?;
        Some(before + page)
    }

    /// 간격이나 크기를 바꾼 표가 여러 쪽에 걸치면 표 높이를 첫 쪽에 놓인 조각으로 적고 쪽을 다시 나눈다. 한컴 2024가
    /// 적는 값이고, 전체 높이로 두면 나뉜 줄을 칸 높이보다 낮게 그려 다시 연 문서와 달라진다. 쪽을 나눈 뒤에 부른다.
    pub(crate) fn settle_first_page_heights(&mut self) {
        let hosts = std::mem::take(&mut self.resized_spaced_tables);
        // 높이를 고쳐 다시 나누면 첫 쪽에 놓이는 줄이 한 번 더 달라질 수 있다.
        for _ in 0..3 {
            let mut changed = false;
            for &host in &hosts {
                changed |= self.settle_first_page_height(host);
            }
            if !changed {
                return;
            }
            self.paginate();
        }
    }

    /// 표 높이를 고쳤으면 true다.
    fn settle_first_page_height(&mut self, host: (usize, usize, usize)) -> bool {
        let (section_idx, para_idx, control_idx) = host;
        let control = (self.document.sections.get(section_idx))
            .and_then(|section| section.paragraphs.get(para_idx))
            .and_then(|paragraph| paragraph.controls.get(control_idx));
        let Some(Control::Table(table)) = control else {
            return false;
        };
        let mark = table.common.mark.get();
        let Some(first_page) = self.first_page_height(section_idx, para_idx, control_idx, table)
        else {
            return false;
        };
        // 불러온 조각의 높이는 더는 맞지 않는다.
        if let Some(mark) = mark {
            self.split_when_loaded.remove(&mark);
        }
        let paragraph = &mut self.document.sections[section_idx].paragraphs[para_idx];
        match paragraph.controls.get_mut(control_idx) {
            Some(Control::Table(table)) if table.common.height != first_page => {
                table.sync_ctrl_height(first_page);
            }
            _ => return false,
        }
        self.held_table_heights.insert(host);
        self.mark_paragraph_dirty(section_idx, para_idx);
        self.mark_section_dirty(section_idx);
        true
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
            || !is_para_topbottom_float(&table.common)
            || (table.cell_spacing > 0 && table.cells.iter().any(|cell| cell.height == 0))
        {
            return None;
        }
        let page = self.first_split_page(section_idx, para_idx, control_idx)?;
        let cells = self
            .with_top_level_table(section_idx, para_idx, control_idx, page as u32, |node| {
                (node.children.iter())
                    .filter(|child| matches!(child.node_type, RenderNodeType::TableCell(_)))
                    .map(|cell| (cell.bbox.y, cell.bbox.y + cell.bbox.height))
                    .reduce(|(top, bottom), (y, end)| (top.min(y), bottom.max(end)))
            })
            .ok()???;
        // 간격 있는 표에서 쪽 본문보다 긴 조각은 나누지 못해 넘친 상자다. 한 쪽에 들어가는 높이가 아니므로 적지 않는다.
        let mut pages = self.pagination.iter().flat_map(|result| &result.pages);
        if table.cell_spacing > 0 && cells.1 - cells.0 > pages.nth(page)?.layout.body_area.height {
            return None;
        }
        let rows = ((cells.1 - cells.0) * HWPUNIT_PER_INCH / self.dpi).round() as i64;
        u32::try_from(rows + i64::from(table.outer_cell_spacing_hu())).ok()
    }

    /// 저장할 때 적을 표 하나의 넘친 높이(`grown_table_heights`와 같은 규칙). 세션은 표 높이(sz)를
    /// 만든 값으로 두고 행을 내용으로 재므로, 표 속성은 이 값을 보여야 다시 연 문서와 같다.
    /// 본문 표와 그 칸에서 내려가는 표만 저장 때 키우므로, 바탕쪽·글상자·캡션을 거치는 경로는 None이다.
    pub(crate) fn table_grown_height_by_path(
        &self,
        section_idx: usize,
        para_idx: usize,
        path: &[(usize, usize, usize)],
    ) -> Option<u32> {
        let (&(body_idx, _, _), _) = path.split_first()?;
        let paragraph = self
            .document
            .sections
            .get(section_idx)?
            .paragraphs
            .get(para_idx)?;
        let Control::Table(body) = paragraph.controls.get(body_idx)? else {
            return None;
        };
        if path.len() == 1 {
            return match self.body_table_grown_height_with_storage(
                section_idx,
                paragraph,
                para_idx,
                body_idx,
                body,
                &crate::storage::Unbounded,
            ) {
                Ok(value) => value,
                Err(never) => match never {},
            };
        }
        let mut reflowed = self.body_table_reflowed(section_idx, para_idx, body_idx, body);
        let mut table = body;
        for window in path.windows(2) {
            let (_, cell_idx, cell_para) = window[0];
            let Control::Table(child) = table
                .cells
                .get(cell_idx)?
                .paragraphs
                .get(cell_para)?
                .controls
                .get(window[1].0)?
            else {
                return None;
            };
            table = child;
            reflowed |= self.cell_text_reflowed(table);
        }
        if !reflowed {
            return None;
        }
        let measured = self
            .table_content_measurer()
            .measure_table(table, 0, 0, &self.styles);
        saved_height(table, content_height(&measured, self.dpi))
    }

    /// 본문은 현재 측정 결과를 재사용한다. 자식 표도 같은 정책으로 재며, 편집한
    /// 내용이 없는 표의 원본 높이를 다시 쓰지 않는다. 셀의 선언 높이는 보존한다.
    pub(super) fn grown_table_heights_with_storage<S: crate::storage::Storage>(
        &self,
        storage: &S,
    ) -> Result<Vec<Option<u32>>, S::Error> {
        let mut out = storage.vec(0)?;
        let measurer = self.table_content_measurer();
        for (section_idx, section) in self.document.sections.iter().enumerate() {
            for (para_idx, paragraph) in section.paragraphs.iter().enumerate() {
                for (control_idx, control) in paragraph.controls.iter().enumerate() {
                    let Control::Table(table) = control else {
                        continue;
                    };
                    let reflowed =
                        self.body_table_reflowed(section_idx, para_idx, control_idx, table);
                    let grown = self.body_table_grown_height_with_storage(
                        section_idx,
                        paragraph,
                        para_idx,
                        control_idx,
                        table,
                        storage,
                    )?;
                    storage.push(&mut out, grown)?;
                    self.push_nested_grown_heights_with_storage(
                        &table.cells,
                        reflowed,
                        &measurer,
                        &mut out,
                        storage,
                    )?;
                }
            }
        }
        Ok(out)
    }

    fn push_nested_grown_heights_with_storage<S: crate::storage::Storage>(
        &self,
        cells: &[crate::model::table::Cell],
        parent_reflowed: bool,
        measurer: &HeightMeasurer,
        out: &mut Vec<Option<u32>>,
        storage: &S,
    ) -> Result<(), S::Error> {
        // 형제 표의 원본 순서와 apply 순서를 보존하는 깊이 우선 순회다.
        for cell in cells {
            for paragraph in &cell.paragraphs {
                for control in &paragraph.controls {
                    let Control::Table(table) = control else {
                        continue;
                    };
                    storage.bytes(0)?;
                    // 한컴이 저장한 줄을 그대로 가진 중첩 표도 그 높이가 한컴 조판값이다.
                    // 바깥 표를 이번에 다시 짰거나 rhwp가 줄을 만든 표만 키운다.
                    let reflowed = parent_reflowed || self.cell_text_reflowed(table);
                    let height = if reflowed {
                        let measured = measurer.measure_table_with_storage(
                            table,
                            0,
                            0,
                            &self.styles,
                            storage,
                        )?;
                        saved_height(table, content_height(&measured, self.dpi))
                    } else {
                        None
                    };
                    storage.push(out, height)?;
                    self.push_nested_grown_heights_with_storage(
                        &table.cells,
                        reflowed,
                        measurer,
                        out,
                        storage,
                    )?;
                }
            }
        }
        Ok(())
    }
}

/// `grown_table_heights`와 같은 순서로 저장 사본의 표 높이를 적는다.
pub(super) fn apply_grown_table_heights(document: &mut Document, heights: &[Option<u32>]) {
    fn walk(paragraphs: &mut [Paragraph], heights: &mut std::slice::Iter<'_, Option<u32>>) {
        for paragraph in paragraphs {
            for control in &mut paragraph.controls {
                let Control::Table(table) = control else {
                    continue;
                };
                if let Some(Some(height)) = heights.next() {
                    table.sync_ctrl_height(*height);
                }
                for cell in &mut table.cells {
                    walk(&mut cell.paragraphs, heights);
                }
            }
        }
    }
    let mut heights = heights.iter();
    for section in &mut document.sections {
        walk(&mut section.paragraphs, &mut heights);
    }
}
