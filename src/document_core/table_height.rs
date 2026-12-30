//! 표 높이(sz)를 정하는 한컴 규칙. 문서에 적힌 정수(HWPUNIT)만 읽고 조판 결과나 앞선 높이는 보지 않는다.
//!
//! 1. 행은 한 줄짜리 칸마다 칸 높이(cellSz)와 칸 내용의 아래 끝 + 위아래 안 여백 가운데 큰 값이다.
//! 2. 합친 칸이 걸친 행보다 크면 모자란 만큼을 마지막 행에 준다. 마지막 행이 위인 칸부터 준다.
//! 3. 표는 행의 합에 칸 간격 × (행 수 + 1)을 더한 값이다.
//! 4. 문단에 붙은 개체는 닻이 놓인 줄의 위 끝 + max(0, 세로 오프셋)에 놓이고, 위아래 바깥 여백까지가 내용이다. 겹침을
//!    허용하지 않는 어울림·자리 차지 개체는 앞선 같은 갈래의 개체와 겹치면 그 아래 끝으로 내려간다.
//!
//! 한컴 2024가 편집 뒤 저장한 표와 저장소 견본의 글자처럼 취급한 표가 이 값으로 닫힌다(2026-12-30 확인).

use super::commands::text_editing::wrap_cell_around_objects;
use super::tac_host_rows::{is_page_square, move_block_below, resize_host_line, Flow};
use super::DocumentCore;
use crate::model::control::Control;
use crate::model::paragraph::{LineSeg, Paragraph};
use crate::model::shape::{
    Caption, CaptionDirection, CommonObjAttr, HorzAlign, ShapeObject, TextWrap, VertAlign,
    VertRelTo,
};
use crate::model::table::{Cell, Table};
use crate::renderer::composer::{caption_height_px_in_context, inline_control_occupied_size_hwp};
use crate::renderer::layout::control_line_seg_index;
use crate::renderer::style_resolver::ResolvedStyleSet;
use crate::renderer::{para_has_no_stored_line_segs, px_to_hwpunit};

/// 규칙으로 정한 행 높이(HWPUNIT).
pub(crate) fn row_heights(table: &Table) -> Vec<i64> {
    let mut rows = vec![0i64; usize::from(table.row_count)];
    let mut merged = Vec::new();
    for cell in &table.cells {
        let first = usize::from(cell.row);
        let last = first + usize::from(cell.row_span.max(1)) - 1;
        let Some(row) = rows.get_mut(last) else {
            continue;
        };
        let need = cell_height(table, cell);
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

/// 규칙으로 정한 표 높이(HWPUNIT).
#[doc(hidden)]
pub fn table_height(table: &Table) -> i64 {
    row_heights(table).iter().sum::<i64>()
        + i64::from(table.cell_spacing) * (i64::from(table.row_count) + 1)
}

/// 칸 높이(cellSz)와 내용에 필요한 높이 가운데 큰 값. 세로쓰기 칸의 글줄은 옆으로 늘어서므로 칸 높이만 센다.
fn cell_height(table: &Table, cell: &Cell) -> i64 {
    let declared = i64::from(cell.height);
    if cell.text_direction != 0 {
        return declared;
    }
    // 음수 여백도 적힌 대로 센다.
    let padding = if cell.apply_inner_margin {
        &cell.padding
    } else {
        &table.padding
    };
    let width = i64::from(cell.width) - i64::from(padding.left) - i64::from(padding.right);
    let need = content_bottom(&cell.paragraphs, width)
        + i64::from(padding.top)
        + i64::from(padding.bottom);
    declared.max(need)
}

/// 칸 위에서 잰 내용의 아래 끝. 글줄의 끝과, 문단에 붙어 칸 안에 놓이는 개체 상자의 끝 가운데 가장 아래다.
fn content_bottom(paragraphs: &[Paragraph], width: i64) -> i64 {
    let (mut bottom, mut above) = (0, 0);
    let mut placed: Vec<ObjectBox> = Vec::new();
    for para in paragraphs {
        let first = para.line_segs.first().map(|line| line.vertical_pos);
        if first.is_some_and(|first| i64::from(first) < above) {
            // 줄 자리가 되감기면 다음 쪽에 놓인 조각이다. 앞 쪽 개체와는 겹치지 않는다.
            placed.clear();
        }
        for (index, control) in para.controls.iter().enumerate() {
            let Some(mut object) = ObjectBox::new(control, width) else {
                continue;
            };
            object.move_down(anchor_top(para, index, above, &object));
            if object.stacks {
                placed.sort_by_key(|earlier| earlier.top);
                for earlier in &placed {
                    if object.overlaps(earlier) {
                        object.move_down(earlier.bottom - object.top);
                    }
                }
            }
            bottom = bottom.max(object.bottom);
            if object.stacks {
                placed.push(object);
            }
        }
        for line in &para.line_segs {
            bottom = bottom.max(i64::from(line.vertical_pos) + i64::from(line.line_height));
        }
        above = para.line_segs.last().map_or(above, line_end);
    }
    bottom
}

/// 칸 안쪽 왼쪽 위에서 잰 개체 상자(바깥 여백 포함).
struct ObjectBox {
    left: i64,
    right: i64,
    top: i64,
    bottom: i64,
    /// 어울림. 글줄이 개체를 비켜 접힌다.
    square: bool,
    /// 앞서 놓인 같은 갈래의 개체와 겹치면 그 아래로 내려간다.
    stacks: bool,
}

impl ObjectBox {
    /// 칸 높이에 드는 개체의 상자. 글 앞·뒤로 놓은 개체도 든다. `쪽 영역 안으로 제한`을 끈 개체와 쪽·종이에 붙은
    /// 개체는 칸을 벗어나므로 들지 않는다. 세로 자리는 닻 줄에서 잰 값이고 줄 위로는 올라가지 않는다.
    /// ponytail: 가로 자리는 기준과 관계없이 칸 안쪽에서 잰다. 문단 왼쪽 여백이 다른 두 개체의 겹침만 달라진다.
    fn new(control: &Control, width: i64) -> Option<Self> {
        let common = common(control)?;
        if common.treat_as_char || !common.flow_with_text || common.vert_rel_to != VertRelTo::Para {
            return None;
        }
        let margin = outer_margin(control)?;
        let [margin_left, margin_right, margin_top, margin_bottom] = margin.map(i64::from);
        let box_width = i64::from(common.width) + margin_left + margin_right;
        let offset = i64::from(common.horizontal_offset as i32);
        let left = match common.horz_align.on_page(0) {
            HorzAlign::Right => width - box_width - offset,
            HorzAlign::Center => (width - box_width) / 2 + offset,
            _ => offset,
        };
        let top = match common.vert_align {
            VertAlign::Top => i64::from(common.vertical_offset as i32).max(0),
            _ => 0,
        };
        let square = common.text_wrap == TextWrap::Square;
        Some(Self {
            left,
            right: left + box_width,
            top,
            bottom: top + margin_top + i64::from(common.height) + margin_bottom,
            square,
            stacks: !common.allow_overlap && (square || common.text_wrap == TextWrap::TopAndBottom),
        })
    }

    fn move_down(&mut self, by: i64) {
        self.top += by;
        self.bottom += by;
    }

    fn beside(&self, left: i64, right: i64) -> bool {
        self.right <= left || right <= self.left
    }

    fn overlaps(&self, other: &Self) -> bool {
        !self.beside(other.left, other.right) && self.top < other.bottom && other.top < self.bottom
    }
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

/// 개체의 바깥 여백(왼쪽, 오른쪽, 위, 아래). 표는 제 자리에 적는다.
fn outer_margin(control: &Control) -> Option<[i16; 4]> {
    if let Control::Table(table) = control {
        return Some([
            table.outer_margin_left,
            table.outer_margin_right,
            table.outer_margin_top,
            table.outer_margin_bottom,
        ]);
    }
    let margin = &common(control)?.margin;
    Some([margin.left, margin.right, margin.top, margin.bottom])
}

fn common(control: &Control) -> Option<&CommonObjAttr> {
    match control {
        Control::Table(table) => Some(&table.common),
        Control::Shape(shape) => Some(shape.common()),
        Control::Picture(picture) => Some(&picture.common),
        Control::Equation(equation) => Some(&equation.common),
        Control::Form(form) => Some(&form.common),
        _ => None,
    }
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
        // 불러오는 동안에는 편집한 표가 없다.
        if self.render_normalization.loaded_frames.is_none() {
            return;
        }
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
            if dirty.is_none() {
                for master in &mut section.section_def.master_pages {
                    settle.list(&mut master.paragraphs);
                }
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
        set_height(&mut paragraphs[para], control, new);
        let moved = if inline {
            self.host_line(paragraphs, para, control, Flow::Nested)
        } else {
            move_block_below(paragraphs, para, control, old.into(), new.into())
        };
        old != new || !moved.is_empty()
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
