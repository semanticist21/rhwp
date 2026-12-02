//! 바탕쪽 만들기·지우기·조회.
//!
//! 바탕쪽 문단의 글 편집은 머리말·꼬리말 편집 API가 `applyTo = MASTER_PAGE_APPLY_BASE + n`
//! 으로 맡는다(`header_footer_ops.rs`). 이 모듈은 바탕쪽 목록 자체와 모델 접근을 둔다.

use crate::document_core::{
    header_footer_apply_from_u8, header_footer_apply_to_u8, DocumentCore, MASTER_PAGE_APPLY_BASE,
};
use crate::error::HwpError;
use crate::model::header_footer::{HeaderFooterApply, MasterPage};
use crate::model::paragraph::Paragraph;
use crate::parser::tags::HWPTAG_LIST_HEADER;

/// 구역이 아직 HWP 원본 레코드로 바탕쪽을 저장하는가(구역 정의 자식의 기본 바탕쪽이나 구역 끝 목록의
/// 확장 바탕쪽). 그렇다면 모델을 고쳐도 저장에 실리지 않으므로 먼저 `release_raw_master_pages`로 푼다.
pub(crate) fn holds_raw_master_records(section: &crate::model::document::Section) -> bool {
    section
        .section_def
        .extra_child_records
        .iter()
        .any(|raw| raw.tag_id == HWPTAG_LIST_HEADER)
        || section
            .trailing_lists
            .as_ref()
            .is_some_and(|tail| tail.master_list_mask().contains(&true))
}

/// 바탕쪽 하나의 조회 JSON 조각.
fn master_page_json(index: usize, master: &MasterPage) -> String {
    format!(
        "{{\"index\":{},\"applyTo\":{},\"isExtension\":{},\"overlap\":{},\"replaceBase\":{},\"front\":{},\"pageNumber\":{},\"paraCount\":{}}}",
        index,
        header_footer_apply_to_u8(master.apply_to),
        master.is_extension,
        // 확장 바탕쪽은 대신 그리지 않을 때만 겹친다(HWPX pageDuplicate).
        master.overlap && !(master.is_extension && master.replace_base),
        master.replace_base,
        master.page_front,
        master
            .optional_page_number
            .map_or("null".to_string(), |n| n.to_string()),
        master.paragraphs.len()
    )
}

/// 바탕쪽 글 영역 너비 `width`(px)를 단 정의대로 나눈 단 영역(위 0, 높이 1). 한 단이면 비어 있다.
pub(crate) fn master_column_areas(
    def: &crate::model::page::ColumnDef,
    width: f64,
    dpi: f64,
) -> Vec<crate::renderer::page_layout::LayoutRect> {
    if def.column_count < 2 {
        return Vec::new();
    }
    let frame = crate::renderer::page_layout::LayoutRect {
        x: 0.0,
        y: 0.0,
        width,
        height: 1.0,
    };
    crate::renderer::page_layout::calculate_column_areas(&frame, def, dpi)
}

impl DocumentCore {
    /// 바탕쪽 글 영역(바탕쪽 조판과 같은 틀)의 너비·높이(px). 너비가 없으면 쪽 글 영역 너비다.
    fn master_text_frame(&self, section_idx: usize, slot: usize) -> Option<(f64, f64)> {
        use crate::renderer::hwpunit_to_px;
        let section = self.document.sections.get(section_idx)?;
        let master = section.section_def.master_pages.get(slot)?;
        let page = &section.section_def.page_def;
        let width = if master.text_width > 0 {
            master.text_width as i32
        } else {
            page.width as i32 - page.margin_left as i32 - page.margin_right as i32
        };
        Some((
            hwpunit_to_px(width, self.dpi),
            hwpunit_to_px(master.text_height as i32, self.dpi),
        ))
    }

    /// 바탕쪽에 너비가 다른 단으로 나눈 단 정의가 있는가.
    pub(crate) fn master_has_uneven_columns(&self, section_idx: usize, slot: usize) -> bool {
        let Some((width, _)) = self.master_text_frame(section_idx, slot) else {
            return false;
        };
        let master = &self.document.sections[section_idx].section_def.master_pages[slot];
        master
            .paragraphs
            .iter()
            .flat_map(|p| &p.controls)
            .any(|c| match c {
                crate::model::control::Control::ColumnDef(def) => {
                    master_column_areas(def, width, self.dpi)
                        .windows(2)
                        .any(|pair| (pair[0].width - pair[1].width).abs() > 0.5)
                }
                _ => false,
            })
    }

    /// 다단 바탕쪽 글을 바탕쪽 조판처럼 단마다 위에서 아래로 흘리며, 문단의 줄을 그 줄이 놓이는 단의 너비로 접는다.
    /// 단이 바뀌는 줄은 한컴 저장본처럼 세로 위치를 0으로 되돌린다(조판이 그 줄부터 다음 단으로 안다). 단 나누기
    /// 문단은 다음 단 맨 위에서, 뒤 문단의 새 단 정의는 그때까지 쓴 글 아래에서 시작한다. 마지막 단을 넘친 줄은 그
    /// 단 너비로 둔다(그리지 않는다).
    pub(crate) fn reflow_master_columns(&mut self, section_idx: usize, slot: usize) {
        use crate::model::control::Control;
        use crate::model::paragraph::ColumnBreakType;
        use crate::renderer::composer::{reflow_line_segs, reflow_line_segs_after, ParagraphBox};
        use crate::renderer::hwpunit_to_px;
        let Some((width, height)) = self.master_text_frame(section_idx, slot) else {
            return;
        };
        let styles = self.resolve_render_styles();
        let dpi = self.dpi;
        let master = &self.document.sections[section_idx].section_def.master_pages[slot];
        // 문단마다 적용되는 단 정의(조판의 다단 영역 순서와 같다).
        let defs: Vec<_> = (0..master.paragraphs.len())
            .map(|p| master.column_def_at(p).cloned())
            .collect();
        let columns_at = |def: &Option<crate::model::page::ColumnDef>, top: f64| {
            let mut areas = def
                .as_ref()
                .map(|def| master_column_areas(def, width, dpi))
                .unwrap_or_default();
            if areas.is_empty() {
                areas.push(crate::renderer::page_layout::LayoutRect {
                    x: 0.0,
                    y: 0.0,
                    width,
                    height: 1.0,
                });
            }
            for area in &mut areas {
                area.y = top;
                area.height = (height - top).max(0.0);
            }
            areas
        };
        let paragraphs =
            &mut self.document.sections[section_idx].section_def.master_pages[slot].paragraphs;
        let mut columns = columns_at(&defs.first().cloned().flatten(), 0.0);
        let mut column = 0usize;
        let mut y = 0.0f64;
        let mut zone_bottom = 0.0f64;
        for (pi, para) in paragraphs.iter_mut().enumerate() {
            if pi > 0
                && para
                    .controls
                    .iter()
                    .any(|c| matches!(c, Control::ColumnDef(_)))
            {
                let top = zone_bottom.max(y);
                columns = columns_at(&defs[pi], top);
                column = 0;
                y = top;
                zone_bottom = top;
            }
            if pi > 0 && para.column_type == ColumnBreakType::Column && columns.len() > 1 {
                column += 1;
                if let Some(next) = columns.get(column) {
                    y = next.y;
                }
            }
            let style = styles.para_styles.get(para.para_shape_id as usize);
            let margins = style.map_or(0.0, |s| s.margin_left + s.margin_right);
            let line_box = |column: usize| {
                let area = columns[column.min(columns.len() - 1)];
                ParagraphBox::content_width_px((area.width - margins).max(0.0), dpi)
            };
            reflow_line_segs(para, line_box(column), &styles, dpi);
            super::footnote_ops::reserve_tac_caption_lines(para, dpi);
            // 조판과 같이 글을 그리는 문단만 흐름을 쓴다(개체만 든 문단·글자처럼 취급한 개체 문단은 아니다).
            let lays_text = para.controls.is_empty()
                || (!para.text.is_empty()
                    && !para.controls.iter().any(Control::is_treat_as_char_object));
            if !lays_text || columns.len() < 2 || column >= columns.len() {
                continue;
            }
            let start_y = y;
            let mut line_y = y;
            let mut first = 0;
            let mut line = 0;
            while line < para.line_segs.len() {
                let seg = &para.line_segs[line];
                let line_height = hwpunit_to_px(seg.line_height + seg.line_spacing, dpi);
                let area = columns[column];
                if (line > first || line_y > area.y) && line_y + line_height > area.y + area.height
                {
                    if column + 1 >= columns.len() {
                        break;
                    }
                    column += 1;
                    line_y = columns[column].y;
                    first = line;
                    reflow_line_segs_after(para, line, line_box(column), &styles, dpi);
                    // 다음 단 첫 줄부터 세로 위치를 다시 쌓는다.
                    let mut vpos = 0;
                    for seg in &mut para.line_segs[line..] {
                        seg.vertical_pos = vpos;
                        vpos += seg.line_height + seg.line_spacing;
                    }
                    continue;
                }
                line_y += line_height;
                line += 1;
            }
            let before = if first == 0 && line_y >= start_y {
                style.map_or(0.0, |s| s.spacing_before)
            } else {
                0.0
            };
            y = line_y + before + style.map_or(0.0, |s| s.spacing_after);
            zone_bottom = zone_bottom.max(y);
        }
    }

    /// 바탕쪽 문단 모두를 그 단 너비로 다시 접는다(너비가 다른 단이면 흐름째).
    fn reflow_master_paragraphs(
        &mut self,
        section_idx: usize,
        apply_to: u8,
    ) -> Result<(), HwpError> {
        let slot = crate::document_core::master_page_slot(apply_to)
            .ok_or_else(|| HwpError::RenderError("바탕쪽 번호를 확인해 주세요".to_string()))?;
        if self.master_has_uneven_columns(section_idx, slot) {
            self.reflow_master_columns(section_idx, slot);
        } else {
            let count = self.master_page_ref(section_idx, slot)?.paragraphs.len();
            for para in 0..count {
                self.reflow_hf_paragraph(section_idx, false, apply_to, para);
            }
        }
        Ok(())
    }

    /// 한컴 바탕쪽 화면의 쪽 > 단 나누기: 바탕쪽 문단을 캐럿 자리에서 나누고 뒤 문단을 다음 단 맨 위에서 시작한다.
    /// 반환: `{"ok":true,"hfParaIndex":N}`(나눈 뒤 문단).
    pub fn insert_master_column_break_native(
        &mut self,
        section_idx: usize,
        apply_to: u8,
        para_idx: usize,
        char_offset: usize,
    ) -> Result<String, HwpError> {
        let slot = crate::document_core::master_page_slot(apply_to)
            .ok_or_else(|| HwpError::RenderError("바탕쪽 번호를 확인해 주세요".to_string()))?;
        let master = self.master_page_mut(section_idx, slot)?;
        let paragraph = master.paragraphs.get_mut(para_idx).ok_or_else(|| {
            HwpError::RenderError(format!("바탕쪽 문단 인덱스 {para_idx} 범위 초과"))
        })?;
        let mut next = paragraph.split_at_with(char_offset, true);
        next.column_type = crate::model::paragraph::ColumnBreakType::Column;
        next.raw_break_type = 0x08;
        master.paragraphs.insert(para_idx + 1, next);
        self.reflow_master_paragraphs(section_idx, apply_to)?;
        self.sync_master_page_edit(section_idx, apply_to);
        self.document.sections[section_idx].raw_stream = None;
        self.mark_section_dirty(section_idx);
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();
        Ok(format!("{{\"ok\":true,\"hfParaIndex\":{}}}", para_idx + 1))
    }

    pub(crate) fn master_page_ref(
        &self,
        section_idx: usize,
        slot: usize,
    ) -> Result<&MasterPage, HwpError> {
        self.document
            .sections
            .get(section_idx)
            .and_then(|section| section.section_def.master_pages.get(slot))
            .ok_or_else(|| {
                HwpError::RenderError(format!(
                    "구역 {}의 {}번째 바탕쪽이 없습니다",
                    section_idx, slot
                ))
            })
    }

    /// 고칠 바탕쪽. HWP 원본 레코드가 가진 바탕쪽은 모델이 저장을 맡도록 소유를 넘긴다.
    pub(crate) fn master_page_mut(
        &mut self,
        section_idx: usize,
        slot: usize,
    ) -> Result<&mut MasterPage, HwpError> {
        self.master_page_ref(section_idx, slot)?;
        self.release_raw_master_pages(section_idx)?;
        Ok(&mut self.document.sections[section_idx].section_def.master_pages[slot])
    }

    /// HWP에서 읽은 바탕쪽은 원본 레코드를 그대로 다시 쓴다. 바탕쪽을 고치기 전에 그 레코드(구역 정의
    /// 자식의 기본 바탕쪽과 구역 끝 목록의 확장 바탕쪽)를 버려 모델에서 저장하게 한다. 구역 끝의 메모
    /// 목록은 그대로 둔다.
    pub(crate) fn release_raw_master_pages(&mut self, section_idx: usize) -> Result<(), HwpError> {
        let (base_start, tail_mask) = self.raw_master_release_plan(section_idx)?;
        if base_start.is_none() && tail_mask.is_none() {
            return Ok(());
        }
        // 원본을 버리기 전에 구역 끝 목록의 봉인이 맞았으면, 버린 뒤의 투영으로 다시 봉인한다.
        // 이 구역의 바탕쪽은 이제 모델이 저장하므로 끝 목록과 어긋나지 않는다.
        let sealed = crate::model::section_tail::validate_preservation(&self.document).is_ok();
        let section = &mut self.document.sections[section_idx];
        if let Some(start) = base_start {
            section.section_def.extra_child_records.truncate(start);
        }
        if let Some(mask) = tail_mask {
            if let Some(tail) = section.trailing_lists.as_mut() {
                let mut flags = mask.into_iter();
                tail.records.retain(|_| !flags.next().unwrap_or(false));
                if tail.records.is_empty() {
                    section.trailing_lists = None;
                }
            }
        }
        section.raw_stream = None;
        if sealed {
            let digest = crate::model::section_tail::projection_digest(&self.document);
            for section in &mut self.document.sections {
                if let Some(tail) = section.trailing_lists.as_mut() {
                    tail.projection_seal = Some(digest);
                }
            }
        }
        Ok(())
    }

    /// 버릴 바탕쪽 원본 레코드 (구역 정의 자식에서 기본 바탕쪽이 시작하는 자리, 구역 끝 목록의 확장 바탕쪽 표시).
    /// 바탕쪽이 아닌 원본 목록이 섞여 버릴 수 없으면 오류다. 문서는 바꾸지 않는다.
    #[allow(clippy::type_complexity)]
    pub(crate) fn raw_master_release_plan(
        &self,
        section_idx: usize,
    ) -> Result<(Option<usize>, Option<Vec<bool>>), HwpError> {
        let section = self
            .document
            .sections
            .get(section_idx)
            .ok_or_else(|| HwpError::RenderError(format!("구역 {} 범위 초과", section_idx)))?;
        Self::raw_master_release_plan_for(section)
    }

    #[allow(clippy::type_complexity)]
    pub(crate) fn raw_master_release_plan_for(
        section: &crate::model::document::Section,
    ) -> Result<(Option<usize>, Option<Vec<bool>>), HwpError> {
        let records = &section.section_def.extra_child_records;
        let top_level = records
            .iter()
            .filter(|raw| raw.tag_id == HWPTAG_LIST_HEADER)
            .map(|raw| raw.level)
            .min();
        let base_start = top_level.map(|top_level| {
            records
                .iter()
                .position(|raw| raw.tag_id == HWPTAG_LIST_HEADER && raw.level == top_level)
                .unwrap_or(records.len())
        });
        if let (Some(top_level), Some(start)) = (top_level, base_start) {
            // 영역이 0×0인 목록은 바탕쪽이 아니다(파서가 건너뛴 메모 목록). 함께 버리면 잃으므로 막는다.
            let all_masters = records[start..]
                .iter()
                .filter(|raw| raw.tag_id == HWPTAG_LIST_HEADER && raw.level == top_level)
                .all(|raw| raw.data.get(8..16).is_some_and(|area| area != [0u8; 8]));
            if !all_masters {
                return Err(HwpError::RenderError(
                    "바탕쪽이 아닌 원본 목록이 함께 저장된 구역입니다".to_string(),
                ));
            }
        }
        let tail_mask = section
            .trailing_lists
            .as_ref()
            .map(|tail| tail.master_list_mask())
            .filter(|mask| mask.contains(&true));
        Ok((base_start, tail_mask))
    }

    /// 구역의 바탕쪽 목록. 반환: `{"ok":true,"masterPages":[{index,applyTo,isExtension,...}]}`
    pub fn get_master_pages_native(&self, section_idx: usize) -> Result<String, HwpError> {
        let section = self
            .document
            .sections
            .get(section_idx)
            .ok_or_else(|| HwpError::RenderError(format!("구역 {} 범위 초과", section_idx)))?;
        let items: Vec<String> = section
            .section_def
            .master_pages
            .iter()
            .enumerate()
            .map(|(index, master)| master_page_json(index, master))
            .collect();
        Ok(format!(
            "{{\"ok\":true,\"masterPages\":[{}]}}",
            items.join(",")
        ))
    }

    /// 쪽에서 고칠 바탕쪽. 그 쪽에 그린 바탕쪽이 있으면 그것을(겹쳐 그린 마지막 쪽·임의 쪽 바탕쪽이
    /// 있으면 한컴 12.30처럼 그것을), 감춰 그리지 않았으면 그 쪽 구역(없으면 앞 구역)에서 쪽의 홀짝에
    /// 맞는 바탕쪽을 고른다. 한컴 도움말 "바탕쪽 고치기"처럼 현재 구역에 바탕쪽이 없으면 앞 구역으로
    /// 거슬러 찾는다.
    ///
    /// 반환: `{"ok":true,"sectionIndex":N,"applyTo":16+n}` 또는 `{"ok":true,"found":false}`
    pub fn get_master_page_edit_target_native(&self, page_num: u32) -> Result<String, HwpError> {
        let (page, _, _) = self.find_page(page_num)?;
        let target = page
            .extra_master_pages
            .last()
            .or(page.active_master_page.as_ref())
            .map(|r| (r.section_index, r.master_page_index))
            .or_else(|| {
                let odd = page.page_number % 2 == 1;
                (0..=page.section_index).rev().find_map(|section_idx| {
                    let masters = &self.document.sections[section_idx].section_def.master_pages;
                    let base = |apply| {
                        masters
                            .iter()
                            .position(|m| !m.is_extension && m.apply_to == apply)
                    };
                    base(if odd {
                        HeaderFooterApply::Odd
                    } else {
                        HeaderFooterApply::Even
                    })
                    .or_else(|| base(HeaderFooterApply::Both))
                    .or_else(|| (!masters.is_empty()).then_some(0))
                    .map(|slot| (section_idx, slot))
                })
            });
        Ok(match target {
            Some((section_idx, slot)) => format!(
                "{{\"ok\":true,\"found\":true,\"sectionIndex\":{},\"applyTo\":{}}}",
                section_idx,
                usize::from(MASTER_PAGE_APPLY_BASE) + slot
            ),
            None => "{\"ok\":true,\"found\":false}".to_string(),
        })
    }

    /// 빈 문단 하나를 가진 바탕쪽을 만든다. 같은 종류(같은 기본 종류, 마지막 쪽, 같은 임의 쪽)가 있으면
    /// 오류다. 글 영역은 한컴처럼 구역 용지의 본문 영역이다(머리말·꼬리말 여백 제외).
    ///
    /// options:
    /// - `{"applyTo":0|1|2}`: 기본 바탕쪽(0 양 쪽, 1 짝수 쪽, 2 홀수 쪽)
    /// - `{"kind":"last"}`: 구역의 마지막 쪽 바탕쪽
    /// - `{"kind":"page","pageNumber":n}`: 구역 안 n째 쪽(1부터) 바탕쪽
    /// - 마지막 쪽·임의 쪽은 `"overlap":true`면 기본 바탕쪽 위에 겹쳐 그리고, 아니면 기본 바탕쪽 대신 그린다.
    /// - `"front":true`는 한컴 "인쇄할 때 바탕쪽 맨 위로 보내기"다.
    ///
    /// 반환: `{"ok":true,"applyTo":16+n}`
    pub fn create_master_page_native(
        &mut self,
        section_idx: usize,
        options_json: &str,
    ) -> Result<String, HwpError> {
        use crate::document_core::helpers::{json_bool, json_str, json_u16};
        let invalid = || HwpError::RenderError("바탕쪽 종류를 확인해 주세요".to_string());
        // 확장 바탕쪽의 지정 쪽: None은 마지막 쪽이다.
        let extension: Option<Option<u16>> = match json_str(options_json, "kind").as_deref() {
            None => None,
            Some("last") => Some(None),
            Some("page") => Some(Some(
                json_u16(options_json, "pageNumber")
                    .filter(|number| (1..u16::MAX - 3).contains(number))
                    .ok_or_else(invalid)?,
            )),
            Some(_) => return Err(invalid()),
        };
        let apply = match extension {
            Some(_) => HeaderFooterApply::Both,
            None => header_footer_apply_from_u8(
                json_u16(options_json, "applyTo")
                    .filter(|code| *code <= 2)
                    .ok_or_else(invalid)? as u8,
            ),
        };
        let overlap = extension.is_some() && json_bool(options_json, "overlap").unwrap_or(false);
        let section = self
            .document
            .sections
            .get(section_idx)
            .ok_or_else(|| HwpError::RenderError(format!("구역 {} 범위 초과", section_idx)))?;
        if section
            .section_def
            .master_pages
            .iter()
            .any(|m| match extension {
                None => !m.is_extension && m.apply_to == apply,
                Some(page) => m.is_extension && m.optional_page_number == page,
            })
        {
            return Err(HwpError::RenderError(
                "이미 같은 종류의 바탕쪽이 있습니다".to_string(),
            ));
        }
        let page = &section.section_def.page_def;
        let text_width = (page.width as i64
            - page.margin_left as i64
            - page.margin_right as i64
            - page.margin_gutter as i64)
            .max(0) as u32;
        let text_height = (page.height as i64
            - page.margin_top as i64
            - page.margin_bottom as i64
            - page.margin_header as i64
            - page.margin_footer as i64)
            .max(0) as u32;
        self.release_raw_master_pages(section_idx)?;
        let masters = &mut self.document.sections[section_idx].section_def.master_pages;
        // 한컴 12.30처럼 양 쪽·짝수 쪽·홀수 쪽, 구역 마지막 쪽, 구역 안 쪽 번호 차례로 둔다(이전·이후
        // 바탕쪽 차례이자 저장 차례). 확장 바탕쪽은 만든 차례와 관계없이 이 차례로 저장된다.
        let rank = |is_extension: bool, apply: HeaderFooterApply, page: Option<u16>| {
            if is_extension {
                3 + u32::from(page.unwrap_or(0))
            } else {
                match apply {
                    HeaderFooterApply::Both => 0,
                    HeaderFooterApply::Even => 1,
                    HeaderFooterApply::Odd => 2,
                }
            }
        };
        let new_rank = rank(extension.is_some(), apply, extension.flatten());
        let slot = masters
            .iter()
            .position(|m| rank(m.is_extension, m.apply_to, m.optional_page_number) > new_rank)
            .unwrap_or(masters.len());
        masters.insert(
            slot,
            MasterPage {
                apply_to: apply,
                is_extension: extension.is_some(),
                overlap,
                replace_base: extension.is_some() && !overlap,
                ext_flags: match extension {
                    None => 0,
                    Some(page) => 0x02 | u16::from(overlap) | if page.is_some() { 0x04 } else { 0 },
                },
                page_front: json_bool(options_json, "front").unwrap_or(false),
                optional_page_number: extension.flatten(),
                paragraphs: vec![Paragraph::default()],
                text_width,
                text_height,
                hwpx_page_number: Some(extension.flatten().unwrap_or(0)),
                ..Default::default()
            },
        );
        self.document.sections[section_idx].raw_stream = None;
        self.sync_section_def_controls_from_section(section_idx);
        self.mark_section_dirty(section_idx);
        self.paginate_if_needed();
        Ok(format!(
            "{{\"ok\":true,\"applyTo\":{}}}",
            usize::from(MASTER_PAGE_APPLY_BASE) + slot
        ))
    }

    /// 바탕쪽 하나를 지운다. `apply_to`는 `16 + n`이다.
    /// 한컴 바탕쪽 화면의 단 설정: 바탕쪽(`apply_to`) 문단 `para_idx`에 적용되는 단 정의를 `def`로 바꾼다.
    /// 바탕쪽에 단 정의가 없으면 첫 문단 맨 앞에 넣고(한 단이면 넣지 않는다), 바탕쪽 글을 새 단 너비로 다시 접는다.
    /// 조판은 바탕쪽 글을 단마다 위에서 아래로 흘린다. 반환: `{"ok":true}`.
    pub fn set_master_page_column_def_native(
        &mut self,
        section_idx: usize,
        apply_to: u8,
        para_idx: usize,
        def: crate::model::page::ColumnDef,
    ) -> Result<String, HwpError> {
        use crate::model::control::Control;
        let slot = crate::document_core::master_page_slot(apply_to)
            .ok_or_else(|| HwpError::RenderError("바탕쪽 번호를 확인해 주세요".to_string()))?;
        let master = self.master_page_mut(section_idx, slot)?;
        match master.column_def_position(para_idx) {
            Some((p, c)) => master.paragraphs[p].controls[c] = Control::ColumnDef(def),
            None if def.column_count > 1 => {
                let paragraph = master
                    .paragraphs
                    .first_mut()
                    .ok_or_else(|| HwpError::RenderError("바탕쪽에 문단이 없습니다".to_string()))?;
                paragraph.align_ctrl_data_records();
                paragraph.controls.insert(0, Control::ColumnDef(def));
                paragraph.ctrl_data_records.insert(0, None);
                paragraph.shift_for_inline_control_insert(0, 0);
                paragraph.char_count += 8;
                // 구역·단 정의 조판 부호(문자 2)
                paragraph.control_mask |= 1u32 << 2;
                paragraph.has_para_text = true;
            }
            None => return Ok("{\"ok\":true}".to_string()),
        }
        self.reflow_master_paragraphs(section_idx, apply_to)?;
        self.sync_master_page_edit(section_idx, apply_to);
        self.document.sections[section_idx].raw_stream = None;
        self.mark_section_dirty(section_idx);
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();
        Ok("{\"ok\":true}".to_string())
    }

    pub fn delete_master_page_native(
        &mut self,
        section_idx: usize,
        apply_to: u8,
    ) -> Result<String, HwpError> {
        let slot = crate::document_core::master_page_slot(apply_to)
            .ok_or_else(|| HwpError::RenderError("바탕쪽 번호를 확인해 주세요".to_string()))?;
        self.master_page_mut(section_idx, slot)?;
        self.document.sections[section_idx]
            .section_def
            .master_pages
            .remove(slot);
        self.document.sections[section_idx].raw_stream = None;
        self.sync_section_def_controls_from_section(section_idx);
        self.mark_section_dirty(section_idx);
        self.paginate_if_needed();
        Ok("{\"ok\":true}".to_string())
    }
}
