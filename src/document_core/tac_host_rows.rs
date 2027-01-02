//! 편집으로 높이가 바뀐 표 아래 저장 줄을 옮기고, 쪽이 바뀐 줄의 저장 좌표를 맞춘다. 표 높이와 표가 놓인 줄의
//! 높이는 `table_height`가 쪽을 나누기 앞에서 정한다.
//!
//! 한컴은 표가 놓인 저장 줄도 표와 같은 차이만큼 키우거나 줄이고, 그 뒤 줄과 뒤 문단의 vpos를 같은 차이만큼 옮긴다.
//! 표 앞 줄(구역·단 정의만 든 줄 등)과 문단 사이 간격은 저장값 그대로 둔다. 저장 줄이 옛 자리에 남으면 그 줄을 쓰는
//! 배치가 표를 거절하고, 다시 열면 뒤 문단이 옛 줄 끝으로 올라붙는다.
use crate::document_core::commands::formatting::body_paragraph_box_for_para_shape;
use crate::document_core::DocumentCore;
use crate::model::control::Control;
use crate::model::document::Document;
use crate::model::paragraph::{ColumnBreakType, LineSeg, Paragraph};
use crate::model::shape::{CommonObjAttr, TextWrap, VertRelTo};
use crate::renderer::composer::{line_flow_end, paragraph_flow_end, reflow_line_segs};
use crate::renderer::layout::{control_line_seg_index, stored_page_square_origin};
use crate::renderer::page_layout::PageLayoutInfo;
use crate::renderer::pagination::PageItem;
use crate::renderer::style_resolver::{ResolvedParaStyle, ResolvedStyleSet};
use crate::renderer::{para_has_no_stored_line_segs, px_to_hwpunit};

/// 저장할 때 쪽 자리를 다시 적을 줄: (구역, (문단, 줄), 쪽 맨 앞에서 그 줄 위까지 놓인 높이). 높이가 없으면 앞줄에 잇는다.
pub(crate) type ShiftedPageEdge = (usize, (usize, usize), Option<i32>);

impl DocumentCore {
    /// 표 줄을 맞추며 흐름을 옮긴 뒤 저장 줄의 쪽 경계가 지금 쪽 나누기와 어긋난 자리. 한 단짜리
    /// 쪽에서 맨 앞에 놓였는데 앞 쪽에 이어 있거나, 앞 문단과 같은 쪽인데 쪽 맨 앞으로 적혀 있다.
    pub(crate) fn shifted_page_starts(&self) -> Vec<ShiftedPageEdge> {
        self.moved_page_edges(true)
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
                    starts.push((section_idx, (0, 0), Some(0)));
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
                        starts.push((section_idx, at, Some(0)));
                    }
                }
                if let Some((next, above)) = (saving && page_idx > 0)
                    .then(|| self.saved_below_unlined_top(section_idx, paragraphs, &column.items))
                    .flatten()
                {
                    starts.push((section_idx, (next, 0), Some(above)));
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
                        starts.push((section_idx, (next, 0), None));
                    }
                    if shifted(next) {
                        starts.extend(
                            item_inner_lines(item, &paragraphs[next])
                                .filter(|&line| restarts_flow(paragraphs, (next, line)).is_some())
                                .map(|line| (section_idx, (next, line), None)),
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

    /// 엔진이 만든 줄을 지금 개체 높이로 다시 짠다. 문단의 첫 줄 자리는 그대로 둔다.
    pub(super) fn reflow_unlined_host(&mut self, section_idx: usize, para_idx: usize) {
        let para = &self.document.sections[section_idx].paragraphs[para_idx];
        let Some(top) = para.line_segs.first().map(|line| line.vertical_pos) else {
            return;
        };
        let mut lines = self.reflowed_unlined(section_idx, para).line_segs;
        let moved = top - lines.first().map_or(top, |line| line.vertical_pos);
        for line in &mut lines {
            line.vertical_pos = line.vertical_pos.saturating_add(moved);
        }
        self.document.sections[section_idx].paragraphs[para_idx].replace_line_segs(lines);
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

    /// 저장 줄 없는 문단에서 표 높이가 `old`에서 `new`로 바뀐 만큼 아래 저장 줄을 옮긴다. 줄이 옛 자리에
    /// 남으면 조판이 그 자리를 믿고 쪽을 넘는 표를 앞 쪽에 둔다.
    pub(super) fn shift_below_unlined_host(
        &mut self,
        section_idx: usize,
        (para_idx, control_idx): (usize, usize),
        (old, new): (u32, u32),
    ) {
        let paragraphs = &self.document.sections[section_idx].paragraphs;
        let Some(next) = (para_idx + 1..paragraphs.len())
            .take_while(|&index| paragraphs[index].column_type == ColumnBreakType::None)
            .find(|&index| !para_has_no_stored_line_segs(&paragraphs[index]))
        else {
            return;
        };
        // 줄 높이는 함께 놓인 표 가운데 가장 큰 표가 정한다. 다시 짠 줄은 표를 행으로 재므로 옛 높이를 돌려주지 않는다.
        let host = self.reflowed_unlined(section_idx, &paragraphs[para_idx]);
        let Control::Table(table) = &host.controls[control_idx] else {
            return;
        };
        let margins = i64::from(table.outer_margin_top) + i64::from(table.outer_margin_bottom);
        let neighbor = control_line_seg_index(&host, control_idx)
            .and_then(|row| tallest_neighbor(&host, control_idx, row))
            .unwrap_or(0);
        let outer = |height: u32| (i64::from(height) + margins).max(neighbor);
        let delta = (outer(new) - outer(old)) as i32;
        if delta == 0 {
            return;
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
    }

    /// 저장 사본에서 그 문단부터 지금 쪽 나누기에 맞는 좌표로 적는다. 옛 쪽 경계가 남으면 다시 열 때
    /// 저장 사다리를 따르는 조판이 그 문단을 다른 쪽에 둔다. 새 쪽 원점은 편집 중인 저장 줄에는 적지
    /// 않는다. 적으면 표가 더 자랄 때 그 자리가 강제 쪽 나눔으로 남는다.
    pub(crate) fn write_page_starts(&self, document: &mut Document, starts: &[ShiftedPageEdge]) {
        for &edge in starts {
            if let Some(section) = document.sections.get_mut(edge.0) {
                // 위 흐름의 끝은 앞 문단에 다시 잇는 자리만 쓴다. 문단이 많으면 재는 데 오래 걸린다.
                let above = match edge {
                    (section_idx, (para_idx, 0), None) => {
                        self.flow_end_above(section_idx, &section.paragraphs, para_idx)
                    }
                    _ => 0,
                };
                write_page_edge(&mut section.paragraphs, edge, above, &self.styles, self.dpi);
            }
        }
    }

    /// 앞 쪽에 이어 놓이게 된 옛 쪽 첫 문단의 저장 줄을 앞 문단에 잇는다. 쪽 맨 앞 좌표가 남으면 바로
    /// 앞 문단을 쪽의 마지막 문단으로 보고 쪽 아래에 겹쳐 놓는다. 이은 첫 구역을 돌려준다.
    pub(crate) fn join_moved_page_starts(&mut self) -> Option<usize> {
        let mut joined = None;
        for edge in self.moved_page_edges(false) {
            let (section_idx, at, page_start) = edge;
            if page_start.is_some() {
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
            if !moved.is_empty() {
                joined = joined.or(Some(section_idx));
            }
            for index in moved {
                self.mark_paragraph_dirty(section_idx, index);
            }
            self.mark_section_dirty(section_idx);
        }
        joined
    }

    /// 한컴은 쪽 위 어울림 표가 자라면 그 표 바깥 상자 아래에서 시작한 쪽의 줄을 모두 같은 차이만큼 내린다. 저장 줄이 옛 바닥에 남으면 표 아래에서 시작한 쪽으로 읽지 못해 본문이
    /// 쪽 위로 올라간다.
    pub(super) fn shift_below_page_square(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
        old: u32,
        new: u32,
    ) -> Vec<usize> {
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
        // 저장 줄은 옛 높이의 바닥을 가리킨다.
        let below = stored_page_square_origin(paragraphs, opener, &layout, self.dpi)
            .filter(|&(owner, control, _)| (owner, control) == (para_idx, control_idx));
        let Some((_, _, below)) = below.filter(|_| old != new) else {
            return Vec::new();
        };
        let delta = new as i32 - old as i32;
        shift_following(paragraphs, (below, 0), None, delta, Flow::Body)
    }
}

/// 본문을 아래로 밀 수 있는 쪽·종이 기준 어울림 개체.
pub(super) fn is_page_square(common: &CommonObjAttr) -> bool {
    !common.treat_as_char
        && common.text_wrap == TextWrap::Square
        && matches!(common.vert_rel_to, VertRelTo::Page | VertRelTo::Paper)
}

#[derive(Clone, Copy)]
pub(super) enum Flow {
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
pub(super) fn shift_following(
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
    let edge = if at == (0, 0) {
        (paragraphs.first())
            .and_then(|para| para.line_segs.first())
            .map(|line| (line.vertical_pos, line.vertical_pos))
    } else if page_start.is_some() {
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
    let (top, limit) = if let Some(placed) = page_start {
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

/// 표가 놓인 `row`번째 줄의 높이를 `height`로 고치고 같은 저장 흐름의 뒤 줄을 그 차이만큼 옮긴다. 줄이 바뀐 문단
/// 번호를 돌려준다.
pub(super) fn resize_host_line(
    paragraphs: &mut [Paragraph],
    para_idx: usize,
    row: usize,
    height: i32,
    flow: Flow,
) -> Vec<usize> {
    let line = &paragraphs[para_idx].line_segs[row];
    let old = line.text_height;
    if height == old || height <= 0 || old <= 0 {
        return Vec::new();
    }
    // 줄 높이를 고치기 전에 옛 문단 끝을 기준으로 다음 문단의 쪽 경계를 판정한다.
    let limit = line.vertical_pos;
    let from = (para_idx, row + 1);
    let mut moved = shift_following(paragraphs, from, Some(limit), height - old, flow);
    moved.retain(|&index| index != para_idx);
    for (index, line) in paragraphs[para_idx].line_segs.iter_mut().enumerate() {
        // 문단 최대 높이를 공유한 줄만 맞춘다. 같은 높이의 다른 표가 소유한 줄은 그대로 둔다.
        if line.line_height == old && (index == row || line.text_height != old) {
            line.line_height = height;
        }
        if index == row {
            line.text_height = height;
            line.baseline_distance = ((i64::from(line.baseline_distance) * i64::from(height)
                + i64::from(old) / 2)
                / i64::from(old)) as i32;
        }
    }
    moved.insert(0, para_idx);
    moved
}

/// 한 문단 목록 안에서 `paragraphs[para_idx]`에 문단 기준으로 붙은 위아래 배치 표
/// (글자처럼 취급 아님)가 `declared`에서 `height`로 높이가 바뀌었을 때, 옛 표 아래 끝보다
/// 아래에 저장된 그 문단의 줄과 같은 저장 흐름의 뒤 문단 vpos를 같은 차이만큼 옮긴다.
/// 표 높이(sz)는 바꾸지 않는다. 옮긴 문단 번호를 돌려준다.
pub(super) fn move_block_below(
    paragraphs: &mut [Paragraph],
    para_idx: usize,
    control_idx: usize,
    declared: i64,
    height: i64,
) -> Vec<usize> {
    let para = &paragraphs[para_idx];
    let Some(Control::Table(table)) = para.controls.get(control_idx) else {
        return Vec::new();
    };
    if table.common.treat_as_char
        || table.common.text_wrap != TextWrap::TopAndBottom
        || table.common.vert_rel_to != VertRelTo::Para
        || declared <= 0
    {
        return Vec::new();
    }
    let delta = (height - declared) as i32;
    if delta == 0 {
        return Vec::new();
    }
    // 표 윗변은 앵커 문단 첫 줄에서 세로 오프셋만큼 내려온 자리다.
    let Some(first) = para.line_segs.first() else {
        return Vec::new();
    };
    let old_bottom =
        i64::from(first.vertical_pos) + i64::from(table.common.vertical_offset as i32) + declared;
    let below = |seg: &LineSeg| i64::from(seg.vertical_pos) >= old_bottom;
    // 앵커와 같은 흐름에 있는 줄만 옮긴다. 다음 문단을 따로 시작하면 앵커 끝과의 비교가 빠진다.
    let mut row = 0;
    while let Some(seg) = para.line_segs.get(row) {
        if row > 0 && seg.vertical_pos < para.line_segs[row - 1].vertical_pos {
            return Vec::new();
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
        return Vec::new();
    }
    let end = if next_below {
        paragraphs.len()
    } else {
        para_idx + 1
    };
    shift_following(
        &mut paragraphs[..end],
        (para_idx, row),
        None,
        delta,
        Flow::Nested,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::table::Table;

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
        assert_eq!(resize_host_line(&mut paras, 0, 0, 150, Flow::Nested), [0]);
        assert_positions(&paras[0], &[200, 350, 0]);
        assert_positions(&paras[1], &[100]);
        assert_eq!(paras[0].line_segs[0].baseline_distance, 120);
        assert_eq!(paras[0].line_segs[1].line_height, 100);
        assert!(paras[0].stored_flow_shifted);
    }

    #[test]
    fn nested_host_checks_old_end_and_moves_each_continuation_once() {
        let mut paras = [host(&[100], true), lines(&[200]), lines(&[250])];
        assert_eq!(
            resize_host_line(&mut paras, 0, 0, 150, Flow::Nested),
            [0, 1]
        );
        assert_positions(&paras[1], &[250]);
        assert_positions(&paras[2], &[250]);
        assert!(!paras[2].stored_flow_shifted);
        let mut reset = [host(&[100, 0], true), lines(&[100])];
        assert_eq!(resize_host_line(&mut reset, 0, 0, 150, Flow::Nested), [0]);
        assert_positions(&reset[0], &[100, 0]);
        assert_positions(&reset[1], &[100]);
    }

    #[test]
    fn nested_block_moves_only_rows_below_table_in_same_flow() {
        let mut paras = [host(&[0, 100, 200], false), lines(&[300, 0]), lines(&[100])];
        assert_eq!(move_block_below(&mut paras, 0, 0, 100, 70), [0, 1]);
        assert_positions(&paras[0], &[0, 70, 170]);
        assert_positions(&paras[1], &[270, 0]);
        assert_positions(&paras[2], &[100]);
        let mut reset = [host(&[0, 100], false), lines(&[150])];
        assert_eq!(move_block_below(&mut reset, 0, 0, 100, 150), [0]);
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
