//! 표 높이(sz)를 정하는 한컴 규칙. 문서에 적힌 정수(HWPUNIT)만 읽고 조판 결과나 앞선 높이는 보지 않는다.
//!
//! 1. 행은 한 줄짜리 칸마다 칸 높이(cellSz)와 칸 내용의 아래 끝 + 위아래 안 여백 가운데 큰 값이다.
//! 2. 합친 칸이 걸친 행보다 크면 모자란 만큼을 마지막 행에 준다. 마지막 행이 위인 칸부터 준다.
//! 3. 표는 행의 합에 칸 간격 × (행 수 + 1)을 더한 값이다.
//! 4. 문단에 붙은 개체는 닻이 놓인 줄의 위 끝 + max(0, 세로 오프셋)에 놓이고, 위아래 바깥 여백까지가 내용이다. 겹침을
//!    허용하지 않는 어울림·자리 차지 개체는 앞선 같은 갈래의 개체와 겹치면 그 아래 끝으로 내려간다.
//!
//! 한컴 2024가 편집 뒤 저장한 표와 저장소 견본의 글자처럼 취급한 표가 이 값으로 닫힌다(2026-12-30 확인).

use super::commands::text_editing::{
    apply_cell_vpos_ladder, cell_block_objects_bottom, next_cell_paragraph_top,
    objects_above_pushed_lines, wrap_cell_around_objects,
};
use super::tac_host_rows::{
    is_page_square, move_block_below, resize_host_line, shift_following, Flow,
};
use super::DocumentCore;
use crate::model::control::Control;
use crate::model::paragraph::{LineSeg, Paragraph};
use crate::model::shape::{Caption, CaptionDirection, ShapeObject};
use crate::model::table::{Cell, Table, TablePageBreak};
use crate::model::Padding;
use crate::renderer::cell_object_box::{outer_margin, ObjectBox};
use crate::renderer::composer::{
    caption_height_px_in_context, inline_control_occupied_size_hwp, reflow_line_segs,
};
use crate::renderer::float_placement::para_float_group_is_side_by_side;
use crate::renderer::layout::control_line_seg_index;
use crate::renderer::layout::table_layout::COMPLETE_ROW_BLANK_TAIL_ABSORB_HU;
use crate::renderer::style_resolver::ResolvedStyleSet;
use crate::renderer::{
    cell_reflowed_vpos_ladder_is_anchored, cell_vpos_ladder_is_intact,
    para_has_no_stored_line_segs, px_to_hwpunit, HWPUNIT_PER_INCH,
};
use std::cell::LazyCell;

/// 규칙으로 정한 행 높이(HWPUNIT).
pub(crate) fn row_heights(table: &Table) -> Vec<i64> {
    rows_of(table, |cell| cell_height(table, cell))
}

fn rows_of(table: &Table, height: impl Fn(&Cell) -> i64) -> Vec<i64> {
    let mut rows = vec![0i64; usize::from(table.row_count)];
    let mut merged = Vec::new();
    for cell in &table.cells {
        let first = usize::from(cell.row);
        let last = first + usize::from(cell.row_span.max(1)) - 1;
        let Some(row) = rows.get_mut(last) else {
            continue;
        };
        let need = height(cell);
        if first == last {
            *row = need.max(*row);
        } else {
            merged.push((last, first, need));
        }
    }
    merged.sort_unstable();
    for (last, first, need) in merged {
        let have = rows[first..=last].iter().sum::<i64>()
            + i64::from(table.cell_spacing) * (last - first) as i64;
        rows[last] += (need - have).max(0);
    }
    rows
}

/// 측정과 그리기가 함께 쓰는 행 높이(px). 규칙이 표에 적힌 높이를 설명하는 표는 규칙의 행을 그대로 그린다. 편집한 표는
/// 쪽을 나누기 앞에서 규칙으로 높이를 정하므로 늘 그렇다. 줄 자리를 모르는 칸이 있거나 높이가 맞지 않으면 None이다.
pub(crate) fn rule_rows_px(table: &Table, dpi: f64) -> Option<Vec<f64>> {
    if !states_heights(table) {
        return None;
    }
    let rows = row_heights(table);
    let height = sum(table, &rows);
    // 쪽에서 잘라 저장한 표에는 첫 조각의 높이만 있다. 다시 열어도 편집한 화면과 같은 행으로 그린다.
    let explained = height.abs_diff(table.common.height.into()) <= 2
        || runs_past_stated_height(table, height);
    let mut text = (table.cells.iter())
        .filter(|cell| cell.text_direction == 0)
        .map(|cell| &cell.paragraphs);
    let known = explained
        && rows.iter().all(|&row| row > 0)
        && holds_whole_tables(table)
        && places_tables_as_drawn(table)
        && text.all(|paragraphs| {
            paragraphs.iter().all(|para| !para.line_segs.is_empty())
                && (cell_vpos_ladder_is_intact(paragraphs)
                    || cell_reflowed_vpos_ladder_is_anchored(paragraphs))
        });
    known.then(|| (rows.iter()).map(|&row| px(row, dpi)).collect())
}

/// 행을 쪽에서 자른 표에는 첫 쪽 조각의 높이만 적혀 있다. 그 높이에 맞추느라 눌린 행을 칸에 적힌 높이로 돌린다. 쪽 끝에
/// 글 없이 남은 1282 이하는 한컴이 버린 자리이므로 눌린 채 둔다. 걸친 칸의 높이가 이미 찬 행은 줄어든 몫을 다음 행이
/// 가졌으므로 돌리지 않는다.
pub(crate) fn release_first_piece_rows(table: &Table, rows: &mut [f64], dpi: f64) {
    if !states_first_piece(table) {
        return;
    }
    let dropped = i64::from(COMPLETE_ROW_BLANK_TAIL_ABSORB_HU);
    let closed: Vec<_> = (table.cells.iter().filter(|cell| cell.row_span > 1))
        .filter_map(|cell| {
            let first = usize::from(cell.row);
            let span = first..first + usize::from(cell.row_span);
            let gaps = i64::from(table.cell_spacing) * i64::from(cell.row_span - 1);
            let have = rows.get(span.clone())?.iter().sum::<f64>() + px(gaps, dpi);
            ((have - px(cell.height.into(), dpi)).abs() <= 0.05).then_some(span)
        })
        .collect();
    for cell in table.cells.iter().filter(|cell| cell.row_span == 1) {
        let (at, height) = (usize::from(cell.row), i64::from(cell.height));
        if closed.iter().any(|span| span.contains(&at)) {
            continue;
        }
        if let Some(row) = rows.get_mut(at) {
            if px(height - dropped, dpi) > *row + 0.05 {
                *row = px(height, dpi);
            }
        }
    }
}

/// 표에 첫 쪽 조각의 높이만 적혀 있는가.
pub(crate) fn states_first_piece(table: &Table) -> bool {
    states_heights(table) && runs_past_stated_height(table, table_height(table))
}

/// 규칙으로 정한 높이가 적힌 높이보다 크면 쪽에서 자른 표다. 칸 높이는 그대로 두고 그림이나 글이 자란 표도 그렇다. 1282
/// 이하는 한컴이 쪽 끝에서 버린 자리다.
fn runs_past_stated_height(table: &Table, height: i64) -> bool {
    !table.common.treat_as_char
        && table.layout_page_break() == TablePageBreak::RowBreak
        && height
            > i64::from(table.common.height) + i64::from(COMPLETE_ROW_BLANK_TAIL_ABSORB_HU)
}

/// 쪽 끝을 넘는 행을 글 아래 빈 자리에서 자르는가. 글로 꽉 찬 행은 줄에서 나뉘고 다음 쪽에는 남은 글의 높이만
/// 놓인다(한컴 2024: 50줄 82682짜리 행은 남은 18903을, 79682짜리 행은 남은 열 줄 15682를 놓는다).
pub(crate) fn cuts_blank_rest_at_page_end(table: &Table, row: usize) -> bool {
    if !states_heights(table)
        || table.common.treat_as_char
        || table.layout_page_break() != TablePageBreak::RowBreak
    {
        return false;
    }
    let cells = || (table.cells.iter()).filter(|cell| usize::from(cell.row) == row);
    let declared = cells().map(|cell| i64::from(cell.height)).max();
    declared > cells().map(|cell| content_height(table, cell)).max()
}

fn px(height: i64, dpi: f64) -> f64 {
    height as f64 * dpi / HWPUNIT_PER_INCH
}

fn states_heights(table: &Table) -> bool {
    !table.common.size_protect && table.cells.iter().all(|cell| cell.height < 0x8000_0000)
}

/// 규칙과 그리기가 한 문단의 표들을 같은 자리에 놓는가. 그리기는 가로 자리가 음수인 표 등을 나란히 놓지 않고 쌓는데,
/// 규칙은 겹치지 않는 표를 나란히 센다. 그런 칸의 행을 규칙으로 그리면 아래에 쌓인 표가 잘린다.
fn places_tables_as_drawn(table: &Table) -> bool {
    table.cells.iter().all(|cell| {
        cell.paragraphs.iter().all(|para| {
            let boxes: Vec<ObjectBox> = (para.controls.iter())
                .filter(|control| matches!(control, Control::Table(_)))
                .filter_map(|control| ObjectBox::new(control, cell.width.into()))
                .filter(|object| object.takes_place)
                .collect();
            let beside = boxes.iter().enumerate().any(|(index, object)| {
                (boxes[index + 1..].iter()).any(|other| object.beside(other.left, other.right))
            });
            !beside || para_float_group_is_side_by_side(para)
        })
    })
}

/// 안쪽 표에 첫 쪽 조각의 높이만 적혀 있으면 그 표를 품은 행의 높이는 알 수 없다.
fn holds_whole_tables(table: &Table) -> bool {
    (table.cells.iter().flat_map(|cell| &cell.paragraphs))
        .flat_map(|para| &para.controls)
        .all(|control| match control {
            Control::Table(inner) => {
                table_height(inner) <= i64::from(inner.common.height) + 2
                    && holds_whole_tables(inner)
            }
            _ => true,
        })
}

/// 규칙으로 정한 표 높이(HWPUNIT).
#[doc(hidden)]
pub fn table_height(table: &Table) -> i64 {
    sum(table, &row_heights(table))
}

fn sum(table: &Table, rows: &[i64]) -> i64 {
    rows.iter().sum::<i64>() + i64::from(table.cell_spacing) * (i64::from(table.row_count) + 1)
}

/// 칸 높이(cellSz)와 내용에 필요한 높이 가운데 큰 값.
pub(crate) fn cell_height(table: &Table, cell: &Cell) -> i64 {
    content_height(table, cell).max(cell.height.into())
}

/// 안 여백까지 내용에 필요한 높이. 세로쓰기 칸의 글줄은 옆으로 늘어서므로 세지 않는다.
fn content_height(table: &Table, cell: &Cell) -> i64 {
    if cell.text_direction != 0 {
        return 0;
    }
    let padding = padding(table, cell);
    content_bottom(
        &cell.paragraphs,
        inner_width(table, cell),
        cuts_cells(table),
        |_, _, _, _| {},
    ) + i64::from(padding.top)
        + i64::from(padding.bottom)
}

/// 칸의 안 여백. 음수 여백도 적힌 대로 센다.
fn padding<'a>(table: &'a Table, cell: &'a Cell) -> &'a Padding {
    if cell.apply_inner_margin {
        &cell.padding
    } else {
        &table.padding
    }
}

fn inner_width(table: &Table, cell: &Cell) -> i64 {
    let padding = padding(table, cell);
    i64::from(cell.width) - i64::from(padding.left) - i64::from(padding.right)
}

/// 칸 높이를 정한 규칙이 개체를 쌓은 자리. 서로 겹쳐 아래로 내려간 개체가 있거나 한 문단에 자리 차지 개체가 여럿인 칸만
/// 낸다. 행 높이를 규칙으로 정한 표([`rule_rows_px`])는 그 개체와 글을 이 자리에 그려야 행 안에 들고 서로 가리지 않는다.
pub(crate) fn stacked_cell(table: &Table, cell: &Cell) -> Option<StackedCell> {
    let (mut stacking, mut moved) = (0, false);
    for para in &cell.paragraphs {
        let objects = || (para.controls.iter()).filter_map(|control| ObjectBox::new(control, 0));
        stacking += objects().filter(|object| object.stacks).count();
        moved |= objects().filter(|object| object.takes_place).count() > 1;
    }
    if stacking < 2 && !moved || cell.text_direction != 0 {
        return None;
    }
    let mut tops = Vec::new();
    let width = inner_width(table, cell);
    let bottom = content_bottom(
        &cell.paragraphs,
        width,
        false,
        |para, control, object, down| {
            moved |= down;
            let margin = outer_margin(&cell.paragraphs[para].controls[control]);
            tops.push((
                para,
                control,
                object.top + margin.map_or(0, |margin| margin[2].into()),
            ));
        },
    );
    moved.then_some(StackedCell { tops, bottom })
}

/// 쌓인 개체의 자리와 내용의 아래 끝(칸 안쪽 위에서 잰 HWPUNIT).
pub(crate) struct StackedCell {
    /// (문단, 컨트롤, 바깥 여백 아래에서 시작하는 개체의 위 끝).
    pub(crate) tops: Vec<(usize, usize, i64)>,
    pub(crate) bottom: i64,
}

/// 칸을 쪽 사이에서 나눌 수 있는 표인가.
fn cuts_cells(table: &Table) -> bool {
    !table.common.treat_as_char && table.layout_page_break() != TablePageBreak::None
}

/// 칸 위에서 잰 내용의 아래 끝. 글줄의 끝과, 문단에 붙어 칸 안에 놓이는 개체 상자의 끝 가운데 가장 아래다. 행을 쪽에서
/// 자르는 표(`cut`)의 칸은 쪽마다 줄 자리를 0에서 다시 세므로 조각의 높이를 더한다. 놓은 개체마다 `placed_at`에 문단,
/// 컨트롤, 상자와 앞 개체에 밀려 내려갔는지를 알린다.
fn content_bottom(
    paragraphs: &[Paragraph],
    width: i64,
    cut: bool,
    mut placed_at: impl FnMut(usize, usize, &ObjectBox, bool),
) -> i64 {
    let (mut before, mut bottom, mut above) = (0, 0, 0);
    let mut last: Option<&LineSeg> = None;
    let mut placed: Vec<ObjectBox> = Vec::new();
    for (para_index, para) in paragraphs.iter().enumerate() {
        let first = para.line_segs.first();
        if first.is_some_and(|first| i64::from(first.vertical_pos) < above) {
            // 줄 자리가 되감기면 다음 쪽에 놓인 조각이다. 앞 쪽 개체와는 겹치지 않는다.
            placed.clear();
        }
        let mut turn_page = |last: Option<&LineSeg>, line: &LineSeg, bottom: &mut i64| {
            if let Some(last) = last.filter(|last| cut && line.vertical_pos < last.vertical_pos) {
                before += line_end(last).max(*bottom);
                *bottom = 0;
            }
        };
        if let Some(first) = first {
            turn_page(last, first, &mut bottom);
        }
        for (index, control) in para.controls.iter().enumerate() {
            let Some(mut object) = ObjectBox::new(control, width) else {
                continue;
            };
            object.move_down(anchor_top(para, index, above, &object));
            let down = object.stack_below(&placed);
            placed_at(para_index, index, &object, down);
            bottom = bottom.max(object.bottom);
            placed.push(object);
        }
        last = None;
        for line in &para.line_segs {
            turn_page(last, line, &mut bottom);
            bottom = bottom.max(i64::from(line.vertical_pos) + i64::from(line.line_height));
            last = Some(line);
        }
        above = last.map_or(above, line_end);
    }
    before + bottom
}

/// 문단의 자리 차지 개체가 끝나는 가장 아래. `above`는 앞 문단의 끝이다.
pub(super) fn block_objects_bottom(para: &Paragraph, above: i64, width: i64) -> Option<i64> {
    let mut placed: Vec<ObjectBox> = Vec::new();
    for (index, control) in para.controls.iter().enumerate() {
        let object = ObjectBox::new(control, width).filter(|object| object.takes_place);
        if let Some(mut object) = object {
            object.move_down(anchor_top(para, index, above, &object));
            object.stack_below(&placed);
            placed.push(object);
        }
    }
    placed.iter().map(|object| object.bottom).max()
}

/// 개체 닻이 놓인 줄의 위 끝. 저장된 줄은 개체가 민 뒤의 자리라 앞 줄의 끝에서 잰다. 첫 줄은 문단 위 간격만큼도 아래에
/// 있을 수 있어 앞 문단의 끝에서 잰다.
fn anchor_top(para: &Paragraph, control: usize, above: i64, object: &ObjectBox) -> i64 {
    let lines = &para.line_segs;
    let same_row = |a: usize, b: usize| lines[a].vertical_pos == lines[b].vertical_pos;
    // 개체 양옆으로 갈라진 줄 조각은 한 줄이다.
    let row_start = |mut line: usize| {
        while line > 0 && same_row(line - 1, line) {
            line -= 1;
        }
        line
    };
    let mut row = row_start(control_line_seg_index(para, control).unwrap_or(0));
    // 어울림 개체가 제 줄을 좁히면 닻 글자가 다음 줄로 밀린다. 개체는 처음 좁힌 줄에 있다.
    while object.square && row > 0 {
        let previous = row_start(row - 1);
        let narrowed = lines[previous..row].iter().all(|line| {
            let left = i64::from(line.column_start);
            object.beside(left, left + i64::from(line.segment_width))
        });
        if !narrowed || lines[previous].vertical_pos > lines[row].vertical_pos {
            break;
        }
        row = previous;
    }
    let above = row
        .checked_sub(1)
        .map_or(above, |last| line_end(&lines[last]));
    (lines.get(row)).map_or(above, |line| above.min(i64::from(line.vertical_pos)))
}

/// 다음 줄이 시작하는 자리.
fn line_end(line: &LineSeg) -> i64 {
    i64::from(line.vertical_pos) + i64::from(line.line_height) + i64::from(line.line_spacing)
}

/// 표 높이를 정할 때 읽는 조판 값.
struct Settle<'a> {
    styles: &'a ResolvedStyleSet,
    dpi: f64,
    hwp3: bool,
}

impl DocumentCore {
    /// 편집한 표의 높이와 그 표가 놓인 줄을 쪽을 나누기 앞에서 한 번 정한다. 안쪽 표부터 정하므로 바깥 표는 정해진
    /// 안쪽 높이를 읽는다. 편집하지 않은 표는 저장된 높이를 둔다.
    #[doc(hidden)]
    pub fn settle_tables(&mut self) {
        let hwp3 = self.document.layout_profile().hwp3_layout();
        for section_idx in 0..self.document.sections.len() {
            if self.dirty_sections.get(section_idx) == Some(&false) {
                continue;
            }
            let dirty = self.dirty_paragraphs.get(section_idx).cloned().flatten();
            let settle = Settle {
                styles: &self.styles,
                dpi: self.dpi,
                hwp3,
            };
            let section = &mut self.document.sections[section_idx];
            let mut master_changed = false;
            for master in &mut section.section_def.master_pages {
                master_changed |= settle.list(&mut master.paragraphs);
            }
            let hosts: Vec<usize> = (0..section.paragraphs.len())
                .filter(|&index| {
                    (dirty.as_ref()).is_none_or(|bits| bits.get(index).copied().unwrap_or(true))
                })
                .filter(|&index| !section.paragraphs[index].controls.is_empty())
                .collect();
            for &index in &hosts {
                for control in &mut section.paragraphs[index].controls {
                    settle.inside(control);
                }
            }
            if master_changed {
                self.sync_section_def_controls_from_section(section_idx);
            }
            for index in hosts {
                for control in 0..self.document.sections[section_idx].paragraphs[index]
                    .controls
                    .len()
                {
                    self.settle_body_table(section_idx, index, control);
                }
            }
        }
    }

    fn settle_body_table(&mut self, section_idx: usize, para_idx: usize, control_idx: usize) {
        let hwp3 = self.document.layout_profile().hwp3_layout();
        let paragraphs = &mut self.document.sections[section_idx].paragraphs;
        let Control::Table(table) = &mut paragraphs[para_idx].controls[control_idx] else {
            return;
        };
        let Some((old, new)) = settlement(table) else {
            return;
        };
        let (inline, square) = (table.common.treat_as_char, is_page_square(&table.common));
        // 저장 줄이 없는 문단은 조판이 표 높이로 줄을 다시 짠다. 아래 저장 줄만 옮긴다.
        let unlined = inline && para_has_no_stored_line_segs(&paragraphs[para_idx]);
        let moved = if square {
            self.shift_below_page_square(section_idx, para_idx, control_idx, old, new)
        } else if unlined {
            Vec::new()
        } else if inline {
            set_height(&mut paragraphs[para_idx], control_idx, new);
            let settle = Settle {
                styles: &self.styles,
                dpi: self.dpi,
                hwp3,
            };
            settle.host_line(paragraphs, para_idx, control_idx, Flow::Body)
        } else {
            move_block_below(paragraphs, para_idx, control_idx, old.into(), new.into())
        };
        set_height(
            &mut self.document.sections[section_idx].paragraphs[para_idx],
            control_idx,
            new,
        );
        if unlined && old != new {
            self.shift_below_unlined_host(section_idx, (para_idx, control_idx), (old, new));
            // 엔진이 만든 줄도 옛 표 높이를 지닌다. 남겨 두면 표를 줄여도 그 줄 높이로 쪽을 나눈다.
            self.reflow_unlined_host(section_idx, para_idx);
        }
        if old == new && moved.is_empty() {
            return;
        }
        self.recompose_paragraph(section_idx, para_idx);
        for index in moved {
            self.mark_paragraph_dirty(section_idx, index);
        }
    }
}

impl Settle<'_> {
    /// 한 문단 목록(칸·글상자·머리말·주석) 안의 표를 정한다. 고친 것이 있으면 참이다.
    fn list(&self, paragraphs: &mut [Paragraph]) -> bool {
        let mut changed = false;
        for index in 0..paragraphs.len() {
            for control in &mut paragraphs[index].controls {
                changed |= self.inside(control);
            }
            for control in 0..paragraphs[index].controls.len() {
                changed |= self.nested_table(paragraphs, index, control);
            }
        }
        changed
    }

    /// 개체가 품은 문단 목록을 정한다.
    fn inside(&self, control: &mut Control) -> bool {
        let caption = |caption: &mut Option<Caption>| {
            (caption.as_mut()).is_some_and(|caption| self.list(&mut caption.paragraphs))
        };
        match control {
            Control::Table(table) => {
                let mut changed = caption(&mut table.caption);
                for index in 0..table.cells.len() {
                    if self.list(&mut table.cells[index].paragraphs) {
                        changed = true;
                        // 안쪽 표를 따라 내려간 글은 옮긴 자리에서 어울림 개체를 다시 비킨다.
                        let metrics = DocumentCore::table_cell_reflow_metrics(table);
                        if let Some(metrics) = metrics.get(index) {
                            let cell = &mut table.cells[index];
                            wrap_cell_around_objects(
                                cell,
                                metrics,
                                self.styles,
                                self.dpi,
                                self.hwp3,
                            );
                        }
                    }
                }
                if table.height_edited() {
                    self.place_lines(table);
                }
                changed
            }
            Control::Shape(shape) => self.shape(shape),
            Control::Picture(picture) => caption(&mut picture.caption),
            Control::Equation(equation) => caption(&mut equation.caption),
            Control::Header(header) => self.list(&mut header.paragraphs),
            Control::Footer(footer) => self.list(&mut footer.paragraphs),
            Control::Footnote(note) => self.list(&mut note.paragraphs),
            Control::Endnote(note) => self.list(&mut note.paragraphs),
            _ => false,
        }
    }

    /// 줄 자리를 모르는 칸의 줄을 놓는다. 문단마다 0에서 다시 센 칸(PDF에서 가져온 표 등)은 이어 놓는다. 나누지 않는
    /// 표에서는 0이 다음 쪽의 시작이 아니라 정하지 않은 자리라, 그대로 두면 내용이 겹쳐 높이가 모자란다. 개체가 든 칸을
    /// 본떠 만든 빈 칸에는 줄이 없으므로 빈 줄을 만든다. 모든 칸이 적힌 높이에 들면 행은 그 높이이므로 원본을 둔다.
    fn place_lines(&self, table: &mut Table) {
        let cut = cuts_cells(table);
        let metrics = LazyCell::new(|| DocumentCore::table_cell_reflow_metrics(table));
        let mut placed: Vec<(usize, Cell)> = Vec::new();
        for (index, cell) in table.cells.iter().enumerate() {
            let lineless = matches!(cell.paragraphs.as_slice(), [para]
                if para.line_segs.is_empty() && para.controls.is_empty() && para.text.is_empty());
            let unplaced = !cut
                && (cell.paragraphs.iter().skip(1))
                    .filter_map(|para| para.line_segs.first())
                    .any(|line| line.vertical_pos == 0);
            if cell.text_direction != 0 || !(lineless || unplaced) {
                continue;
            }
            let mut cell = cell.clone();
            let paragraphs = &mut cell.paragraphs;
            if let (true, Some(metrics)) = (lineless, metrics.get(index)) {
                let para = &mut paragraphs[0];
                let style = self.styles.para_styles.get(usize::from(para.para_shape_id));
                let area = metrics.paragraph_box(style, self.dpi);
                reflow_line_segs(para, area, self.styles, self.dpi);
            }
            let end = paragraphs.len();
            apply_cell_vpos_ladder(paragraphs, 1, end, self.styles, self.dpi, self.hwp3);
            placed.push((index, cell));
        }
        let grows = |cell: &Cell| cell_height(table, cell) > i64::from(cell.height);
        if placed.iter().any(|(_, cell)| grows(cell)) || table.cells.iter().any(grows) {
            for (index, cell) in placed {
                table.cells[index] = cell;
            }
        }
    }

    fn shape(&self, shape: &mut ShapeObject) -> bool {
        let mut changed = false;
        let caption = match shape {
            ShapeObject::Group(group) => {
                for child in &mut group.children {
                    changed |= self.shape(child);
                }
                &mut group.caption
            }
            ShapeObject::Picture(picture) => &mut picture.caption,
            _ => match shape.drawing_mut() {
                Some(drawing) => {
                    if let Some(text_box) = &mut drawing.text_box {
                        changed |= self.list(&mut text_box.paragraphs);
                    }
                    &mut drawing.caption
                }
                None => return changed,
            },
        };
        if let Some(caption) = caption {
            changed |= self.list(&mut caption.paragraphs);
        }
        changed
    }

    fn nested_table(&self, paragraphs: &mut [Paragraph], para: usize, control: usize) -> bool {
        let Control::Table(table) = &mut paragraphs[para].controls[control] else {
            return false;
        };
        let Some((old, new)) = settlement(table) else {
            return false;
        };
        let inline = table.common.treat_as_char;
        // 다음 문단이 앞 줄에 이어지지 않으면(다음 쪽 조각, 자리를 정하지 않은 줄) 옮기지 않는다.
        let follows = (paragraphs
            .get(para + 1)
            .and_then(|next| next.line_segs.first()))
        .zip(paragraphs[para].line_segs.last())
        .is_some_and(|(next, last)| next.vertical_pos >= last.vertical_pos + last.line_height);
        let next_top = (follows.then(|| self.next_top(paragraphs, para))).flatten();
        let pushed = (!inline)
            .then(|| objects_above_pushed_lines(paragraphs, para, self.styles, self.dpi, self.hwp3))
            .flatten();
        if let Some(above) = pushed {
            // 표가 제 문단의 줄을 아래로 밀었으면 그 줄부터 표 아래 끝을 따른다.
            let bottom = |para: &Paragraph| cell_block_objects_bottom(para, above).unwrap_or(0);
            let old_bottom = bottom(&paragraphs[para]);
            set_height(&mut paragraphs[para], control, new);
            let delta = bottom(&paragraphs[para]) - old_bottom;
            let moved = delta != 0
                && !shift_following(paragraphs, (para, 0), None, delta, Flow::Nested).is_empty();
            return old != new || moved;
        }
        set_height(&mut paragraphs[para], control, new);
        let mut moved = if inline {
            self.host_line(paragraphs, para, control, Flow::Nested)
        } else {
            let host = &mut paragraphs[..=para];
            move_block_below(host, para, control, old.into(), new.into())
        };
        if let Some(old_top) = next_top.filter(|_| !inline) {
            let delta = self.next_top(paragraphs, para).unwrap_or(old_top) - old_top;
            if delta != 0 {
                let next = (para + 1, 0);
                moved.extend(shift_following(paragraphs, next, None, delta, Flow::Nested));
            }
        }
        old != new || !moved.is_empty()
    }

    /// `para` 다음 문단이 시작할 자리.
    fn next_top(&self, paragraphs: &[Paragraph], para: usize) -> Option<i32> {
        next_cell_paragraph_top(paragraphs, para, self.styles, self.dpi, self.hwp3)
    }

    /// 표가 놓인 줄을 그 줄의 가장 큰 개체에 맞추고 아래 줄을 옮긴다. 줄이 바뀐 문단들을 돌려준다.
    fn host_line(
        &self,
        paragraphs: &mut [Paragraph],
        para: usize,
        control: usize,
        flow: Flow,
    ) -> Vec<usize> {
        let host = &paragraphs[para];
        let resized = control_line_seg_index(host, control)
            .and_then(|row| Some((row, self.line_height(host, row)?)));
        resized.map_or_else(Vec::new, |(row, height)| {
            resize_host_line(paragraphs, para, row, height, flow)
        })
    }

    /// `row`번째 줄에 놓인 글자와 글자처럼 취급한 개체 가운데 가장 큰 높이.
    fn line_height(&self, para: &Paragraph, row: usize) -> Option<i32> {
        let start = para.line_segs.get(row)?.text_start;
        let end = para.line_segs.get(row + 1).map(|line| line.text_start);
        let shapes = &para.char_shapes;
        let first = shapes
            .iter()
            .rposition(|shape| shape.start_pos <= start)
            .unwrap_or(0);
        let text = (shapes.iter().enumerate())
            .filter(|(index, shape)| {
                *index == first
                    || (shape.start_pos > start && end.is_none_or(|end| shape.start_pos < end))
            })
            .filter_map(|(_, shape)| self.styles.char_styles.get(shape.char_shape_id as usize))
            .map(|style| px_to_hwpunit(style.font_size, self.dpi));
        let objects = (para.controls.iter().enumerate())
            .filter(|&(index, control)| {
                control.is_logical_inline() && control_line_seg_index(para, index) == Some(row)
            })
            .filter_map(|(_, control)| self.object_height(control));
        text.chain(objects).max()
    }

    /// 글자처럼 취급한 개체가 줄에서 차지하는 높이. 표는 높이(sz)와 바깥 여백, 위아래 캡션을 더한다.
    fn object_height(&self, control: &Control) -> Option<i32> {
        let Control::Table(table) = control else {
            return inline_control_occupied_size_hwp(control, self.styles, self.dpi)
                .map(|(_, height)| height);
        };
        let body = i32::try_from(table.common.height).ok()?;
        let caption = |caption: &Caption| {
            let px = caption_height_px_in_context(&table.caption, Some(self.styles), self.dpi);
            let height = px_to_hwpunit(px, self.dpi);
            match caption.direction {
                _ if height <= 0 => body,
                CaptionDirection::Top | CaptionDirection::Bottom => {
                    body + height + i32::from(caption.spacing)
                }
                CaptionDirection::Left | CaptionDirection::Right => body.max(height),
            }
        };
        let margins = i32::from(table.outer_margin_top) + i32::from(table.outer_margin_bottom);
        Some(table.caption.as_ref().map_or(body, caption) + margins)
    }
}

/// 표의 (지금 높이, 정할 높이). 편집하지 않은 표는 None이고, 캡션만 고친 표는 높이가 그대로다.
fn settlement(table: &mut Table) -> Option<(u32, u32)> {
    let old = table.common.height;
    if table.height_edited() {
        return Some((old, u32::try_from(table_height(table)).ok()?));
    }
    let mut caption = (table.caption.iter()).flat_map(|caption| &caption.paragraphs);
    (caption.any(|para| para.cell_lines_edited)).then_some((old, old))
}

fn set_height(para: &mut Paragraph, control: usize, height: u32) {
    if let Some(Control::Table(table)) = para.controls.get_mut(control) {
        table.sync_ctrl_height(height);
    }
}
