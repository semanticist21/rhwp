//! 본문 inline의 측정·fit·배치 결과 소유자.

#[path = "inline_flow/plan.rs"]
pub(super) mod plan;

use super::{TypesetEngine, TypesetState};
use crate::model::control::Control;
use crate::model::paragraph::{LineSeg, Paragraph};
use crate::renderer::height_measurer::MeasuredTable;
use crate::renderer::inline_flow;
use crate::renderer::pagination::PageItem;
use crate::renderer::style_resolver::ResolvedStyleSet;

impl TypesetEngine {
    pub(super) fn typeset_inline_flow(
        &self,
        st: &mut TypesetState,
        para_index: usize,
        para: &Paragraph,
        styles: &ResolvedStyleSet,
        tables: &[MeasuredTable],
    ) -> bool {
        match self.typeset_inline_flow_with_storage(
            st,
            para_index,
            para,
            styles,
            tables,
            &crate::storage::Unbounded,
        ) {
            Ok(value) => value,
            Err(never) => match never {},
        }
    }

    pub(super) fn typeset_inline_flow_with_storage<S: crate::storage::Storage>(
        &self,
        st: &mut TypesetState,
        para_index: usize,
        para: &Paragraph,
        styles: &ResolvedStyleSet,
        tables: &[MeasuredTable],
        storage: &S,
    ) -> Result<bool, S::Error> {
        let column = st.inline_flow_column();
        let table_text_rows = inline_flow::supports_table_text_rows_with_storage(
            para,
            styles.legacy_body_symbols,
            storage,
        )?;
        let picture_rows = inline_flow::supports_picture_rows(para);
        // 앞 개체가 다음 쪽으로 넘어가면 문서를 열 때 그 옆으로 깎아 둔 줄은 이 쪽의 줄이 아니다.
        let neighbor_left = !st.next_page_side_wraps.is_empty()
            && crate::renderer::para_has_no_stored_line_segs(para);
        // [#8282] 저장 줄이 있는 본문은 증언 없는 어울림 개체가 있을 때만 후보다.
        // 빈 저장 문단은 끊긴 저장 사다리로 증언을 잃은 저장 host 뒤에서만 같은 대상이다.
        let reflow_stored_text = !st.unwitnessed_side_wraps.is_empty()
            && (inline_flow::supports_stored_plain_text(para)
                || (st.ladder_unwitnessed_side_wrap
                    && inline_flow::supports_stored_empty_line(para)));
        // 빈 문단은 단 전체를 막은 자리차지 개체 띠에 걸릴 때만 글 문단처럼 줄을 내린다.
        let empty_line = inline_flow::supports_empty_line(para)
            && st.side_wrap_exclusions.values().any(|exclusion| {
                let hu = |px| crate::renderer::px_to_hwpunit(px, self.dpi);
                exclusion.horizontal.start <= hu(column.x)
                    && exclusion.horizontal.end >= hu(column.x + column.width)
            });
        if !inline_flow::supports(
            para,
            super::super::px_to_hwpunit(column.width, self.dpi),
            styles,
        ) && !inline_flow::supports_plain_text(para)
            && !inline_flow::supports_square_float_host(para)
            && !reflow_stored_text
            && !empty_line
        {
            return Ok(false);
        }
        if !table_text_rows
            && !picture_rows
            && !neighbor_left
            && st.side_wrap_exclusions.is_empty()
            && !para.controls.iter().any(|control| {
                inline_flow::control_places_own_rows(para, control)
                    || crate::renderer::pagination::rides_anchor_page(para, control)
            })
        {
            // 어울림 입력이 없는 기존 inline 문단에서는 토큰/plan도 만들지 않는다.
            return Ok(false);
        }
        let build = |st: &TypesetState, start: f64, preceding: bool| {
            let mut input = st.inline_flow_input(start, preceding);
            input.reflow_stored_text = reflow_stored_text;
            plan::build_plan_with_storage(
                input, para, para_index, styles, tables, self.dpi, storage,
            )
        };
        let Some(mut plan) = build(st, st.current_height, true)? else {
            return Ok(false);
        };
        // An unchanged plain row can continue a shared cursor, but an old
        // exclusion alone does not transfer ownership from a legacy paragraph.
        // In that case its paint cursor may differ from current_height, so
        // publishing an unrelated absolute plan would rewind the next row.
        let follows_shared_rows = st
            .current_items
            .last()
            .and_then(|item| st.inline_flow_plans.get(&item.para_index()))
            .is_some_and(|previous| (previous.end - st.current_height).abs() < 0.01);
        if !table_text_rows
            && !picture_rows
            && !neighbor_left
            && !plan.carved
            && (empty_line || plan.text_rows.is_none() || !follows_shared_rows)
        {
            // 글을 비키지 않는 개체도 쪽을 넘는 문단에서는 앵커 줄이 있는 쪽에 놓는다.
            if para.controls.iter().any(inline_flow::is_paragraph_anchored)
                && plan.occupied_end() > st.available_height() + 0.01
            {
                return self.typeset_split_flow_with_storage(
                    st, para_index, para, styles, tables, &plan, storage,
                );
            }
            return Ok(false);
        }
        if reflow_stored_text
            && !plan.carved_by_any(
                st.unwitnessed_side_wraps
                    .iter()
                    .filter_map(|key| st.side_wrap_exclusions.get(key)),
                column.y,
                self.dpi,
            )
        {
            // 저장 줄은 증언된 개체에 대해서는 정본이다. 증언 없는 개체와 겹칠 때만 대체한다.
            return Ok(false);
        }
        // 마지막 줄 뒤 간격은 다음 흐름의 전진량이다. 표 경로와 같은
        // 실제 행·개체 하단으로 수용하고, 확정 뒤에는 end 전체를 전진한다.
        if plan.occupied_end() > st.available_height() + 0.01 {
            if self.typeset_split_flow_with_storage(
                st, para_index, para, styles, tables, &plan, storage,
            )? {
                return Ok(true);
            }
            // 현재 단에 앞 행이 실제로 들어가면 문단 전체를 다음 단으로 옮기지
            // 않는다. 아직 inline plan의 부분 행 소유자가 없으므로, 제외 영역과
            // 부동 도형에 의존하지 않는 경우 기존 문단 분할 소유자에게 맡긴다.
            // 그 소유자는 측정한 줄 범위를 paint에도 전달한다.
            if picture_rows
                && !plan.carved
                && plan.floating_shapes.is_empty()
                && plan.rows.len() > 1
                && plan.rows[0].y + plan.rows[0].height <= st.available_height()
            {
                return Ok(false);
            }
            // 새 단 후보가 실제로 수용 가능할 때만 상태를 전진한다.
            // 한 단보다 큰 혼합 문단의 fragment owner는 아직 기존 경로에 있다.
            let Some(candidate) = build(st, 0.0, false)? else {
                return Ok(false);
            };
            if candidate.occupied_end() > st.base_available_height() + 0.01
                || st.current_items.is_empty()
            {
                return Ok(false);
            }
            st.advance_column_or_new_page_with_storage(storage)?;
            let Some(candidate) = build(st, st.current_height, true)? else {
                return Ok(false);
            };
            if candidate.occupied_end() > st.available_height() + 0.01 {
                // 실제 다음 단의 폭/각주 예산이 예비 후보와 다르면 기존 분할기로 넘긴다.
                // 수용 불가능한 plan을 확정 metadata로 게시하지 않는다.
                return Ok(false);
            }
            plan = candidate;
        }
        st.commit_inline_flow_with_storage(para_index, plan, storage)?;
        Ok(true)
    }

    /// 글과 자기 개체를 함께 짠 문단이 쪽을 넘으면 쪽마다 줄을 나눠 놓는다(한/글 12.30 인쇄).
    /// 개체는 앵커 줄이 있는 쪽에 놓이고, 다음 쪽으로 넘어간 개체는 그 쪽에 남은 줄이 비킨다.
    /// 나눌 수 없는 문단은 상태를 바꾸지 않고 `false`를 돌려준다.
    #[allow(clippy::too_many_arguments)]
    fn typeset_split_flow_with_storage<S: crate::storage::Storage>(
        &self,
        st: &mut TypesetState,
        para_index: usize,
        para: &Paragraph,
        styles: &ResolvedStyleSet,
        tables: &[MeasuredTable],
        whole: &inline_flow::InlineFlowPlan,
        storage: &S,
    ) -> Result<bool, S::Error> {
        if whole.text_rows.as_ref().is_none_or(|rows| rows.len() < 2)
            || !crate::renderer::para_has_no_stored_line_segs(para)
            || !inline_flow::splits_across_pages(para)
        {
            return Ok(false);
        }
        let style = styles.para_styles.get(para.para_shape_id as usize);
        let (keep_lines, widow_orphan) = style.map_or((false, false), |style| {
            (style.keep_lines, style.widow_orphan)
        });
        let mut placed: Vec<LineSeg> = Vec::new();
        let mut from = 0;
        // 첫 쪽은 부른 쪽에서 이미 짠 줄을 쓴다.
        let mut ready = Some(whole.clone());
        loop {
            let Some((mut plan, mut end)) = self.fit_split_flow(
                st,
                para_index,
                para,
                styles,
                tables,
                from,
                ready.take(),
                storage,
            )?
            else {
                // 첫 조각을 짜지 못하면 기존 분할기가 문단을 맡는다.
                return Ok(false);
            };
            let mut rows = plan.text_rows.take().unwrap_or_default();
            let mut fitted = rows.partition_point(|row| row.text_start < end);
            let left = rows.len() - fitted;
            let first_lines = from == 0 && !st.current_items.is_empty();
            if left > 0 && keep_lines {
                if first_lines {
                    fitted = 0;
                }
            } else if left > 0 && widow_orphan {
                // 첫 줄 하나나 끝 줄 하나만 쪽에 따로 남기지 않는다.
                if left < 2 && fitted > 1 {
                    fitted -= 1;
                }
                if first_lines && fitted < 2 {
                    fitted = 0;
                }
            }
            if fitted == 0 && left > 0 {
                if st.current_items.is_empty() {
                    if from == 0 {
                        return Ok(false);
                    }
                    // 줄 하나도 들어가지 않는 쪽이다. 한 줄은 놓아 무한히 넘기지 않는다.
                    fitted = 1;
                } else {
                    st.advance_column_or_new_page_with_storage(storage)?;
                    continue;
                }
            }
            if fitted < rows.len() {
                end = rows[fitted].text_start;
            }
            let more = fitted < rows.len();
            let first = placed.len();
            // 다음 쪽 첫 줄은 이 쪽 마지막 줄의 글 끝을 알려 주는 경계로만 남는다.
            rows.truncate(fitted + usize::from(more));
            plan.text_rows = Some(placed.iter().cloned().chain(rows.drain(..)).collect());
            let last = first + fitted;
            placed = plan
                .text_rows
                .iter()
                .flatten()
                .take(last)
                .cloned()
                .collect();
            plan.fragment = Some(first..last);
            if more {
                plan.end = st.available_height();
            }
            let start = plan.start;
            st.commit_inline_flow_with_storage(para_index, plan, storage)?;
            self.place_split_objects(
                st,
                para_index,
                para,
                styles,
                start,
                &(from..if more { end } else { u32::MAX }),
                storage,
            )?;
            if !more {
                return Ok(true);
            }
            from = end;
            st.advance_column_or_new_page_with_storage(storage)?;
        }
    }

    /// 현재 쪽에 `from`부터 들어가는 줄을 짠다. 돌려준 자리부터의 글은 다음 쪽 몫이다.
    #[allow(clippy::too_many_arguments)]
    fn fit_split_flow<S: crate::storage::Storage>(
        &self,
        st: &TypesetState,
        para_index: usize,
        para: &Paragraph,
        styles: &ResolvedStyleSet,
        tables: &[MeasuredTable],
        from: u32,
        mut ready: Option<inline_flow::InlineFlowPlan>,
        storage: &S,
    ) -> Result<Option<(inline_flow::InlineFlowPlan, u32)>, S::Error> {
        let before = styles
            .para_styles
            .get(para.para_shape_id as usize)
            .filter(|_| from == 0)
            .map_or(0.0, |style| style.spacing_before);
        let limit = st.available_height() + 0.5;
        let mut end = u32::MAX;
        loop {
            let mut input = st.inline_flow_input(st.current_height, true);
            input.span = from..end;
            let plan = match ready.take() {
                Some(plan) => Some(plan),
                None => plan::build_plan_with_storage(
                    input, para, para_index, styles, tables, self.dpi, storage,
                )?,
            };
            let Some(plan) = plan else {
                return Ok(None);
            };
            let overflow = plan.text_rows.iter().flatten().find(|row| {
                let bottom = row.vertical_pos + row.line_height;
                plan.start + before + crate::renderer::hwpunit_to_px(bottom, self.dpi) > limit
            });
            match overflow.map(|row| row.text_start) {
                // 넘친 줄에 걸린 개체는 다음 쪽 것이다. 빼고 다시 짠다.
                Some(next) if next < end => {
                    let late = para
                        .control_utf16_positions()
                        .iter()
                        .any(|at| (next..end).contains(at));
                    end = next;
                    if !late {
                        return Ok(Some((plan, end)));
                    }
                }
                _ => return Ok(Some((plan, end))),
            }
        }
    }

    /// 이 쪽 줄에 걸린 개체를 놓는다. 본문 아래 끝을 넘는 개체는 다음 쪽 맨 위로 보낸다.
    #[allow(clippy::too_many_arguments)]
    fn place_split_objects<S: crate::storage::Storage>(
        &self,
        st: &mut TypesetState,
        para_index: usize,
        para: &Paragraph,
        styles: &ResolvedStyleSet,
        start: f64,
        span: &std::ops::Range<u32>,
        storage: &S,
    ) -> Result<(), S::Error> {
        for (index, control) in para.controls.iter().enumerate() {
            let (Control::Picture(_) | Control::Shape(_)) = control else {
                continue;
            };
            let Some(origin) = st.split_object_origin(para, styles, index, start, span, storage)?
            else {
                continue;
            };
            let key = (para_index, index);
            let own = st.no_overlap_drop(para_index, index, para, origin, styles);
            let drop = own.map_or(0.0, |own| own.drop);
            let anchor = crate::renderer::float_placement::stored_picture_anchor_delta(
                para,
                index,
                st.inline_flow_column().width,
                styles,
                self.dpi,
            )
            .unwrap_or(0.0);
            let overflow = (st.col_count == 1)
                .then(|| {
                    crate::renderer::float_placement::overflow_para_object_next_page_placement(
                        control,
                        origin + anchor + drop,
                        false,
                        st.available_height(),
                        self.dpi,
                    )
                })
                .flatten();
            st.mark_object_placed(key);
            if let Some(mut placement) = overflow {
                if let Some(own) = own {
                    st.defer_no_overlap_box(key, para, own, placement, &mut placement);
                }
                st.defer_stored_frame(super::DeferredStoredFrameControl {
                    following_body_para_index: None,
                    kind: super::DeferredStoredFrameKind::Picture,
                    para_index,
                    control_index: index,
                    placement,
                    target_page: None,
                });
                continue;
            }
            st.append_item_with_storage(
                PageItem::Shape {
                    para_index,
                    control_index: index,
                },
                storage,
            )?;
            if inline_flow::is_paragraph_anchored(control) {
                // 글을 비키는 도형은 paint가 걸린 줄까지의 거리를 따로 더한다.
                let painted_anchor = match control {
                    Control::Shape(shape)
                        if shape.common().text_wrap
                            != crate::model::shape::TextWrap::TopAndBottom
                            || crate::renderer::float_placement::control_splits_text(
                                para, control,
                            ) =>
                    {
                        0.0
                    }
                    _ => anchor,
                };
                let flow_end = st.current_height;
                st.record_paragraph_float_placement_with_storage(
                    key,
                    crate::renderer::float_placement::split_object_placement(
                        origin + painted_anchor + drop,
                        flow_end,
                    ),
                    storage,
                )?;
            }
            st.commit_no_overlap_box(key, para, origin, own, storage)?;
            st.register_side_wrap_picture(
                para_index,
                index,
                para,
                Some(origin + drop),
                styles,
                true,
            );
        }
        Ok(())
    }

    /// 쪽을 넘는 저장 문단에서 본문 아래 끝을 넘는 개체를 줄보다 먼저 다음 쪽 맨 위로 보낸다.
    /// 저장 줄은 다음 쪽에서 이미 그 개체를 비킨 자리이므로 개체의 자리도 줄보다 먼저 있어야 한다.
    pub(super) fn defer_stored_split_objects(
        &self,
        st: &mut TypesetState,
        para_index: usize,
        para: &Paragraph,
    ) {
        if st.col_count != 1
            || crate::renderer::para_has_no_stored_line_segs(para)
            || !para
                .controls
                .iter()
                .any(|control| crate::renderer::pagination::rides_anchor_page(para, control))
        {
            return;
        }
        let first_page = st.pages.len();
        let heights = (st.available_height(), st.base_available_height());
        let start = st.current_height;
        let last = para.line_segs.len() - 1;
        if stored_line_place(para, last, start, heights, self.dpi).0 == 0 {
            return;
        }
        for (index, control) in para.controls.iter().enumerate() {
            if !crate::renderer::pagination::rides_anchor_page(para, control) {
                continue;
            }
            let Some(line) = stored_anchor_line(para, index) else {
                continue;
            };
            let (page, top) = stored_line_place(para, line, start, heights, self.dpi);
            let Some(placement) =
                crate::renderer::float_placement::overflow_para_object_next_page_placement(
                    control,
                    top,
                    false,
                    if page == 0 { heights.0 } else { heights.1 },
                    self.dpi,
                )
            else {
                continue;
            };
            st.mark_object_placed((para_index, index));
            st.defer_stored_frame(super::DeferredStoredFrameControl {
                target_page: Some(first_page + page + 1),
                following_body_para_index: None,
                kind: super::DeferredStoredFrameKind::Picture,
                para_index,
                control_index: index,
                placement,
            });
        }
    }

    /// 쪽을 넘긴 저장 문단의 개체를 앵커 줄이 있는 쪽의 그 줄 자리에 놓는다.
    /// `origin`은 문단이 시작한 쪽의 흐름 원점이다. 대상이 아니면 `false`다.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn place_stored_split_object<S: crate::storage::Storage>(
        &self,
        st: &mut TypesetState,
        key: (usize, usize),
        para: &Paragraph,
        styles: &ResolvedStyleSet,
        origin: f64,
        storage: &S,
    ) -> Result<bool, S::Error> {
        let control = &para.controls[key.1];
        if crate::renderer::para_has_no_stored_line_segs(para)
            || !crate::renderer::pagination::rides_anchor_page(para, control)
        {
            return Ok(false);
        }
        let Some(line) = stored_anchor_line(para, key.1) else {
            return Ok(false);
        };
        let fragment = |items: &[PageItem]| {
            items.iter().find_map(|item| match item {
                PageItem::PartialParagraph {
                    para_index,
                    start_line,
                    end_line,
                } if *para_index == key.0 && (*start_line..*end_line).contains(&line) => {
                    Some(*start_line)
                }
                _ => None,
            })
        };
        let current = fragment(&st.current_items);
        let earlier = || {
            st.pages
                .iter()
                .enumerate()
                .rev()
                .find_map(|(page, content)| {
                    content
                        .column_contents
                        .iter()
                        .enumerate()
                        .find_map(|(column, content)| {
                            fragment(&content.items).map(|start| (Some((page, column)), start))
                        })
                })
        };
        let Some((target, first)) = current.map(|start| (None, start)).or_else(earlier) else {
            return Ok(false);
        };
        let top = if first == 0 { origin } else { 0.0 };
        let place = stored_fragment_line_top(para, control, first, line, top, self.dpi);
        // 글을 비키는 도형은 paint가 걸린 줄까지의 거리를 따로 더한다.
        let painted = match control {
            Control::Shape(shape)
                if shape.common().text_wrap != crate::model::shape::TextWrap::TopAndBottom =>
            {
                crate::renderer::float_placement::stored_picture_anchor_delta(
                    para,
                    key.1,
                    st.inline_flow_column().width,
                    styles,
                    self.dpi,
                )
                .unwrap_or(0.0)
            }
            _ => 0.0,
        };
        let item = PageItem::Shape {
            para_index: key.0,
            control_index: key.1,
        };
        match target {
            Some((page, column)) => {
                let flow_end = st.layout.body_area.height;
                st.append_routed_item(page, column, item);
                st.record_routed_placement(
                    page,
                    column,
                    key,
                    crate::renderer::float_placement::split_object_placement(
                        place - painted,
                        flow_end,
                    ),
                );
            }
            None => {
                // 줄을 민 자리차지 개체의 높이는 줄 진행량에 없다.
                let pushed = stored_push(para, control, first, line);
                st.advance_flow_by(crate::renderer::hwpunit_to_px(pushed, self.dpi));
                let flow_end = st.current_height;
                st.append_item_with_storage(item, storage)?;
                st.record_paragraph_float_placement_with_storage(
                    key,
                    crate::renderer::float_placement::split_object_placement(
                        place - painted,
                        flow_end,
                    ),
                    storage,
                )?;
            }
        }
        Ok(true)
    }
}

/// 같은 쪽에서 자리차지 개체가 앵커 줄을 자기 아래로 민 거리(HU).
fn stored_push(para: &Paragraph, control: &Control, first: usize, line: usize) -> i32 {
    let takes_place = match control {
        Control::Picture(picture) => &picture.common,
        Control::Shape(shape) => shape.common(),
        _ => return 0,
    }
    .text_wrap
        == crate::model::shape::TextWrap::TopAndBottom;
    if !takes_place || line <= first {
        return 0;
    }
    let (above, own) = (&para.line_segs[line - 1], &para.line_segs[line]);
    (own.vertical_pos - above.vertical_pos - above.line_height - above.line_spacing).max(0)
}

/// 저장 줄에서 개체가 걸린 줄. 한/글은 개체를 비키기 전의 줄에 개체를 걸므로, 비켜 짧아진 줄에서는
/// 개체 자리의 글이 걸린 줄보다 뒤에 있다. 개체보다 위인데도 이미 짧은 줄이 걸린 줄이다.
fn stored_anchor_line(para: &Paragraph, index: usize) -> Option<usize> {
    let mut line = crate::renderer::layout::control_line_seg_index(para, index)?;
    let control = &para.controls[index];
    let square = crate::renderer::composer::control_is_square_float_object;
    if !square(control)
        || para
            .controls
            .iter()
            .filter(|control| square(control))
            .count()
            > 1
    {
        return Some(line);
    }
    let offset = match control {
        Control::Picture(picture) => &picture.common,
        Control::Shape(shape) => shape.common(),
        _ => return Some(line),
    }
    .vertical_offset as i32;
    let rows = &para.line_segs;
    let full = rows.iter().map(|row| row.segment_width).max()?;
    while let Some(above) = line.checked_sub(1).map(|above| &rows[above]) {
        let top = rows[line].vertical_pos.saturating_add(offset);
        if above.segment_width >= full
            || above.vertical_pos > rows[line].vertical_pos
            || top < above.vertical_pos + above.line_height
        {
            break;
        }
        line -= 1;
    }
    Some(line)
}

/// 저장 줄이 놓이는 쪽(문단이 시작한 쪽이 0)과 그 쪽 단 상대 자리(px).
fn stored_line_place(
    para: &Paragraph,
    line: usize,
    start: f64,
    (first, rest): (f64, f64),
    dpi: f64,
) -> (usize, f64) {
    let px = |hu: i32| crate::renderer::hwpunit_to_px(hu, dpi);
    let (mut page, mut top) = (0, start);
    for pair in para.line_segs[..=line].windows(2) {
        let step = pair[1].vertical_pos - pair[0].vertical_pos;
        let advance = pair[0].line_height + pair[0].line_spacing;
        let next = top + px(if step < 0 { advance } else { step });
        let limit = if page == 0 { first } else { rest };
        if step < 0 || next + px(pair[1].line_height) > limit + 0.5 {
            page += 1;
            top = 0.0;
        } else {
            top = next;
        }
    }
    (page, top)
}

/// 조각의 첫 줄 `first`가 `top`에 있을 때 `line`에 걸린 개체의 앵커 자리.
/// 앵커 줄을 자기 아래로 민 자리차지 개체는 앞 줄 끝에 놓인다.
fn stored_fragment_line_top(
    para: &Paragraph,
    control: &Control,
    first: usize,
    line: usize,
    top: f64,
    dpi: f64,
) -> f64 {
    let pushes = match control {
        Control::Picture(picture) => &picture.common,
        Control::Shape(shape) => shape.common(),
        _ => return top,
    }
    .text_wrap
        == crate::model::shape::TextWrap::TopAndBottom;
    let mut y = 0;
    for (index, pair) in para.line_segs[first..=line].windows(2).enumerate() {
        let step = pair[1].vertical_pos - pair[0].vertical_pos;
        let advance = pair[0].line_height + pair[0].line_spacing;
        y += if step < 0 || (pushes && first + index + 1 == line) {
            step.clamp(0, advance.max(0))
                .max(if step < 0 { advance } else { 0 })
        } else {
            step
        };
    }
    top + crate::renderer::hwpunit_to_px(y, dpi)
}
