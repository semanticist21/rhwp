//! 구역 나누기·합치기 — 한/글의 [쪽-구역 나누기]와 구역 경계 지우기.
//!
//! 한/글 12.30(Mac)에서 확인한 동작:
//! - 새 구역은 새 쪽에서 시작하고 캐럿은 그 처음에 선다. 문단 처음이면 그 문단부터, 문단 끝이면
//!   다음 문단부터 새 구역이다. 문단 가운데, 구역 첫 문단의 처음, 구역 마지막 문단의 끝에서는
//!   문단을 나눈다(앞 구역에 빈 문단이 남거나 새 구역이 빈 문단으로 시작한다).
//! - 새 구역은 앞 구역의 용지·각주/미주 모양·쪽 테두리·바탕쪽·단 모양과 홀수/짝수 시작을 잇고,
//!   사용자 시작 쪽 번호와 그림·표·수식 시작 번호는 '이어서'로 둔다.
//! - 구역 경계를 지우면 뒤 구역은 앞 구역의 모양(용지·단 등)을 따른다.

use super::super::helpers::{json_ok_with, logical_paragraph_length};
use crate::document_core::hyperlink_spans::divide_links;
use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::control::{AutoNumberType, Control};
use crate::model::document::Section;
use crate::model::page::ColumnDef;
use crate::model::paragraph::{ColumnBreakType, Paragraph};

/// 구역 첫 문단의 문단 머리 나누기 바이트. 한/글은 구역(0x01)과 다단(0x02)을 함께 적는다.
const SECTION_START_BREAK: u8 = 0x03;
/// `SectionDef`·`ColumnDef` 제어 문자(코드 2)의 control mask 비트.
const SECTION_COLUMN_DEF_MASK: u32 = 1 << 0x0002;
const EXTENDED_CONTROL_UNITS: u32 = 8;

impl DocumentCore {
    /// 본문 캐럿 자리에서 구역을 나눈다. 돌려주는 `section`·`para`는 새 구역의 첫 문단이다.
    pub fn split_section_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        char_offset: usize,
    ) -> Result<String, HwpError> {
        let section = self.document.sections.get(section_idx).ok_or_else(|| {
            HwpError::RenderError(format!(
                "구역 인덱스 {} 범위 초과 (총 {}개)",
                section_idx,
                self.document.sections.len()
            ))
        })?;
        let para = section.paragraphs.get(para_idx).ok_or_else(|| {
            HwpError::RenderError(format!(
                "문단 인덱스 {} 범위 초과 (총 {}개)",
                para_idx,
                section.paragraphs.len()
            ))
        })?;
        let length = logical_paragraph_length(para);
        let char_offset = char_offset.min(length);
        let last = para_idx + 1 == section.paragraphs.len();
        // 쪽·단·다단 설정 나누기가 걸린 문단의 처음에서는 한/글처럼 문단을 나눠, 나누기를 지닌 빈
        // 문단을 앞 구역에 남긴다(한/글 12.30에서 확인: 쪽이 하나 는다). 다음 문단에 나누기가 걸린
        // 문단의 끝에서도 문단을 나눠 새 구역이 빈 문단으로 시작하고, 나누기는 뒤 문단에 남는다.
        // HWP 3.0의 자연 쪽 경계에서 합성한 쪽 나누기는 사용자가 넣은 나누기가 아니다.
        let broken = |para: &Paragraph| match para.column_type {
            ColumnBreakType::Page => !para.page_break_synthesized,
            ColumnBreakType::Column | ColumnBreakType::MultiColumn => true,
            _ => false,
        };
        let next_broken = section.paragraphs.get(para_idx + 1).is_some_and(broken);
        let first_moved = if char_offset == 0 && para_idx > 0 && !broken(para) {
            para_idx
        } else if char_offset == length && length > 0 && !last && !next_broken {
            para_idx + 1
        } else {
            self.split_paragraph_native(section_idx, para_idx, char_offset, None)?;
            para_idx + 1
        };

        self.flush_cell_format_vpos();
        let tail_sealed = crate::model::section_tail::validate_preservation(&self.document).is_ok();
        let mut next_field_id = self.next_click_here_field_id();
        let section = &mut self.document.sections[section_idx];
        divide_links(&mut section.paragraphs, first_moved, &mut next_field_id)?;
        let column_def = Self::find_column_def_for_paragraph(&section.paragraphs, first_moved - 1);
        // 구역 중간의 구역 정의(HWPX 한 파일의 여러 secPr 등)가 있으면 그 자리에서 쓰이는 정의를 잇는다.
        // 첫 문단의 정의는 구역 정의(`section_def`)가 주인이다.
        let mut section_def = section.paragraphs[1..first_moved]
            .iter()
            .rev()
            .flat_map(|para| para.controls.iter().rev())
            .find_map(|control| match control {
                Control::SectionDef(def) => Some((**def).clone()),
                _ => None,
            })
            .unwrap_or_else(|| section.section_def.clone());
        section_def.page_num = 0;
        section_def.picture_num = 0;
        section_def.table_num = 0;
        section_def.equation_num = 0;
        let mut paragraphs = section.paragraphs.split_off(first_moved);
        section.raw_stream = None;
        let source_cache_seal = section
            .raw_provenance
            .take()
            .filter(|seal| seal.preserves_source_line_cache);
        section.raw_provenance = source_cache_seal.clone();
        // 읽을 때 구역 정의는 구역 안 마지막 정의를 따른다. 옮긴 쪽에 정의가 있었으면 남은 구역은
        // 제 첫 문단의 정의를 되찾는다.
        let moved_def = paragraphs.iter().any(|para| {
            para.controls
                .iter()
                .any(|c| matches!(c, Control::SectionDef(_)))
        });
        if moved_def {
            if let Some(def) = section.paragraphs[0].controls.iter().find_map(|c| match c {
                Control::SectionDef(def) => Some((**def).clone()),
                _ => None,
            }) {
                section.section_def = def;
            }
        }

        let first = &mut paragraphs[0];
        let leading: Vec<_> = first
            .controls
            .iter()
            .take_while(|control| matches!(control, Control::SectionDef(_) | Control::ColumnDef(_)))
            .collect();
        let own_section_def = leading.iter().find_map(|control| match control {
            Control::SectionDef(def) => Some((**def).clone()),
            _ => None,
        });
        let has_column_def = leading
            .iter()
            .any(|control| matches!(control, Control::ColumnDef(_)));
        // 다단 설정 나누기로 시작하는 문단은 제 단 정의를 그대로 새 구역의 단 정의로 쓴다.
        if !has_column_def {
            let column_def = if column_def.column_count == 0 {
                // 단 정의가 없는 구역은 한 단이다.
                ColumnDef {
                    column_count: 1,
                    same_width: true,
                    ..ColumnDef::default()
                }
            } else {
                column_def
            };
            let at = usize::from(own_section_def.is_some());
            insert_leading_control_at(first, at, Control::ColumnDef(column_def));
        }
        // 이미 구역 정의로 시작하는 문단은 그 정의를 새 구역의 정의로 올린다.
        let section_def = match own_section_def {
            Some(def) => def,
            None => {
                // 앞 구역에도 남는 바탕쪽을 한 벌 더 둔다.
                for master in &mut section_def.master_pages {
                    crate::model::marks::clear_position_marks(&mut master.paragraphs);
                }
                insert_leading_control_at(
                    first,
                    0,
                    Control::SectionDef(Box::new(section_def.clone())),
                );
                section_def
            }
        };
        first.column_type = ColumnBreakType::Section;
        first.raw_break_type = SECTION_START_BREAK;
        first.page_break_synthesized = false;
        first.invalidate_layout_inputs();
        // 새 구역은 새 쪽 맨 위에서 시작한다.
        self.reconnect_moved_lines(&mut paragraphs, 0, true);

        // 구역 끝 원본 목록의 바탕쪽 목록은 그 구역의 확장 바탕쪽이라 앞 구역에 남는다. 메모 목록은
        // 마지막 구역 끝에 쓰므로 마지막 구역을 나누면 새 마지막 구역으로 옮긴다.
        let trailing_lists = if section_idx + 1 == self.document.sections.len() {
            take_memo_groups(&mut self.document.sections[section_idx])
        } else {
            None
        };
        let new_section_idx = section_idx + 1;
        self.document.sections.insert(
            new_section_idx,
            Section {
                section_def,
                paragraphs,
                trailing_lists,
                raw_stream: None,
                raw_provenance: source_cache_seal,
            },
        );
        if tail_sealed {
            self.document.seal_section_tail_provenance();
        }
        self.rebuild_after_section_change(new_section_idx);
        Ok(json_ok_with(&format!(
            "\"section\":{},\"para\":0,\"charOffset\":0",
            new_section_idx
        )))
    }

    /// `section_idx` 구역을 앞 구역에 합친다. 합친 문단은 앞 구역의 모양을 따른다.
    /// 돌려주는 `para`는 앞 구역에서 옮겨 온 첫 문단의 번호다.
    pub fn merge_section_native(&mut self, section_idx: usize) -> Result<String, HwpError> {
        let first_moved = self.merge_section_list(&[section_idx])?;
        Ok(json_ok_with(&format!(
            "\"section\":{},\"para\":{}",
            section_idx - 1,
            first_moved
        )))
    }

    /// `first`부터 `last`까지의 구역을 `first` 앞 구역에 차례로 합친다. 합친 문단은 그 구역의 모양을 따른다.
    /// 구역을 하나씩 합치면 합칠 때마다 문서 전체를 다시 조판하므로 여럿이면 이것을 쓴다.
    pub fn merge_sections_native(&mut self, first: usize, last: usize) -> Result<String, HwpError> {
        if first > last || last >= self.document.sections.len() {
            return Err(HwpError::RenderError(format!(
                "합칠 구역 범위 {first}~{last} 오류 (총 {}개)",
                self.document.sections.len()
            )));
        }
        self.merge_section_list(&(first..=last).collect::<Vec<_>>())?;
        Ok(json_ok_with(&format!("\"section\":{}", first - 1)))
    }

    /// 번호가 커지는 차례로 적은 구역들을 저마다 바로 앞 구역에 합치고, 마지막에 옮긴 첫 문단의 번호를 준다.
    /// 하나라도 합칠 수 없으면 문서를 바꾸지 않는다.
    pub(super) fn merge_section_list(&mut self, sections: &[usize]) -> Result<usize, HwpError> {
        let count = self.document.sections.len();
        for &section_idx in sections {
            if section_idx == 0 || section_idx >= count {
                return Err(HwpError::RenderError(format!(
                    "합칠 구역 인덱스 {} 범위 오류 (총 {}개)",
                    section_idx, count
                )));
            }
            if self.document.sections[section_idx].paragraphs.is_empty() {
                return Err(HwpError::RenderError(format!(
                    "합칠 구역 {}에 문단이 없습니다",
                    section_idx
                )));
            }
        }
        self.flush_cell_format_vpos();
        let tail_sealed = crate::model::section_tail::validate_preservation(&self.document).is_ok();
        let mut first_moved = 0;
        let mut targets = std::collections::BTreeSet::new();
        for (merged, &section_idx) in sections.iter().enumerate() {
            let section_idx = section_idx - merged;
            let rewrap;
            (first_moved, rewrap) = self.append_section_to_previous(section_idx);
            targets.insert(section_idx - 1);
            // 다시 접을 글은 접은 뒤에야 높이를 안다. 그 뒤에 이을 구역이 있으면 먼저 조판한다.
            if rewrap || merged + 1 == sections.len() {
                if tail_sealed {
                    self.document.seal_section_tail_provenance();
                }
                self.rebuild_after_section_change(section_idx - 1);
                // 옮겨 온 각주는 합친 구역의 각주 모양을 따른다.
                targets.remove(&(section_idx - 1));
                for target in std::mem::take(&mut targets) {
                    self.refresh_footnote_numbers(target);
                }
            }
        }
        Ok(first_moved)
    }

    /// 구역 하나를 앞 구역 끝에 옮긴다. 옮긴 첫 문단의 번호와, 접는 폭이 달라 글을 다시 접어야 하는지를 준다.
    /// 파생 상태는 다시 만들지 않는다.
    fn append_section_to_previous(&mut self, section_idx: usize) -> (usize, bool) {
        let previous = section_idx - 1;
        // 뒤 구역 글은 앞 구역 폭으로 다시 접어야 한다. 접는 폭이 다르면 저장 줄 나눔을 버린다.
        let rewrap = (self.body_wrap_width(section_idx) - self.body_wrap_width(previous)).abs()
            > f64::EPSILON;
        let mut removed = self.document.sections.remove(section_idx);
        // 지운 구역의 바탕쪽은 사라지므로 그 구역 끝의 바탕쪽 목록도 버린다. 마지막 구역 끝에 쓰는
        // 메모 목록은 합친 구역 끝으로 옮긴다.
        self.keep_memo_groups(&mut removed, previous);
        let removed_source_cache = removed
            .raw_provenance
            .filter(|seal| seal.preserves_source_line_cache);
        let mut paragraphs = removed.paragraphs;
        if rewrap {
            for para in &mut paragraphs {
                para.invalidate_layout_inputs();
            }
        }
        if let Some(first) = paragraphs.first_mut() {
            while matches!(
                first.controls.first(),
                Some(Control::SectionDef(_) | Control::ColumnDef(_))
            ) {
                first.remove_control(0);
            }
            if matches!(
                first.column_type,
                ColumnBreakType::Section | ColumnBreakType::MultiColumn
            ) {
                first.column_type = ColumnBreakType::None;
            }
            first.raw_break_type = 0;
            first.invalidate_layout_inputs();
        }
        let first_moved = self.document.sections[previous].paragraphs.len();
        let mut merged = std::mem::take(&mut self.document.sections[previous].paragraphs);
        merged.append(&mut paragraphs);
        // 뒤 구역의 첫 줄은 쪽 맨 위(0)에 저장돼 있다. 쪽 바뀜으로 읽히지 않게 앞 글 흐름에 잇는다.
        self.reconnect_moved_lines(&mut merged, first_moved, false);
        let target = &mut self.document.sections[previous];
        target.paragraphs = merged;
        target.raw_stream = None;
        target.raw_provenance = target
            .raw_provenance
            .take()
            .filter(|seal| seal.preserves_source_line_cache)
            .or(removed_source_cache);
        (first_moved, rewrap)
    }

    /// 한컴 메일 머지가 레코드마다 서식 전체를 잇듯이, 문서의 모든 구역을 `count`벌이 되게 문서 끝에
    /// 차례로 복제한다. 벌마다 필드 번호와 메모 번호를 새로 매겨, 벌마다 누름틀·메모를 따로 채우고
    /// 저장할 수 있게 한다. 구역 정의(용지·바탕쪽·머리말 등)와 글·개체는 원본 구역 그대로다. 개체 번호도
    /// 벌마다 새로 매기고 캡션 번호는 문서 순서로 잇는다. `start_page`를 주면 첫 구역의 시작 쪽 번호로
    /// 적어 벌마다 그 번호부터 센다. 쪽을 다시 나누지 않도록 늘리면서 함께 적는다.
    /// 반환: `{"ok":true,"sections":<벌 하나의 구역 수>}`
    pub fn repeat_sections_native(
        &mut self,
        count: usize,
        start_page: Option<u16>,
    ) -> Result<String, HwpError> {
        let per_copy = self.document.sections.len();
        if count == 0 || per_copy == 0 {
            return Err(HwpError::RenderError(
                "늘릴 벌 수와 구역을 확인해 주세요".to_string(),
            ));
        }
        if let Some(page) = start_page {
            let untouched = self.document.sections[0].raw_stream.is_some();
            self.apply_section_def_json(0, &format!("{{\"pageNum\":{page}}}"))?;
            if untouched {
                // 시작 번호는 줄과 쪽 나눔을 바꾸지 않는다. 봉인을 남기면 글을 고친 문서로 보고 저장된 배치를 버린다.
                self.document.sections[0].raw_provenance = None;
            }
        }
        if count == 1 {
            return Ok(json_ok_with(&format!("\"sections\":{}", per_copy)));
        }
        self.flush_cell_format_vpos();
        let tail_sealed = crate::model::section_tail::validate_preservation(&self.document).is_ok();
        let mut allocator = crate::model::identity::Allocator {
            used: crate::model::identity::used_instance_ids(&self.document),
            next: 1,
        };
        let mut next_memo = 0u32;
        for (memo, _) in
            crate::model::section_tail::collect(&self.document.sections, &crate::storage::Unbounded)
                .unwrap_or_else(|never| match never {})
        {
            next_memo = next_memo.max(memo);
        }
        let originals = self.document.sections.clone();
        let mut copies = Vec::new();
        for _ in 1..count {
            let mut fields = std::collections::HashMap::new();
            let mut memos = std::collections::HashMap::new();
            // 구역을 건너 이어진 참조도 같은 벌의 개체를 가리키게 한 벌의 문단을 모아 번호를 매긴다.
            let mut body: Vec<_> = originals
                .iter()
                .flat_map(|s| s.paragraphs.clone())
                .collect();
            if super::clone_identity::reidentify_with_allocator(&mut body, &mut allocator).is_err()
            {
                // 원본에 같은 번호의 개체가 여럿이면 참조 대상을 가릴 수 없어 원본 번호를 둔다.
                body = originals
                    .iter()
                    .flat_map(|s| s.paragraphs.clone())
                    .collect();
            }
            let mut body = body.into_iter();
            let mut field = |id: u32| -> Result<u32, HwpError> {
                if id == 0 {
                    return Ok(0);
                }
                if let Some(id) = fields.get(&id) {
                    return Ok(*id);
                }
                let new = allocator.id()?;
                fields.insert(id, new);
                Ok(new)
            };
            let mut memo = |index: u32| -> u32 {
                if index == 0 {
                    return 0;
                }
                *memos.entry(index).or_insert_with(|| {
                    next_memo += 1;
                    next_memo
                })
            };
            for original in &originals {
                let mut copy = original.clone();
                copy.paragraphs = body.by_ref().take(original.paragraphs.len()).collect();
                crate::model::marks::clear_position_marks(&mut copy.paragraphs);
                for master in &mut copy.section_def.master_pages {
                    crate::model::marks::clear_position_marks(&mut master.paragraphs);
                }
                // 구역 끝 원본 목록은 원본 구역의 것이다. 복제한 바탕쪽·메모는 모델이 저장한다.
                copy.trailing_lists = None;
                copy.raw_stream = None;
                copy.raw_provenance = None;
                crate::model::identity::walk::walk(&mut copy.paragraphs, |node| {
                    let crate::model::identity::walk::Node::Paragraph(para) = node else {
                        return Ok(());
                    };
                    for end in &mut para.orphan_field_ends {
                        end.begin_id_ref = field(end.begin_id_ref)?;
                        end.field_id = field(end.field_id)?;
                        if end.begin_ctrl_id == crate::parser::tags::FIELD_MEMO {
                            end.memo_index = memo(end.memo_index);
                        }
                    }
                    for range in &mut para.field_ranges {
                        range.end_field_id = field(range.end_field_id)?;
                    }
                    for control in &mut para.controls {
                        if let Control::Field(f) = control {
                            f.field_id = field(f.field_id)?;
                            f.instance_id = f.instance_id.map(&mut field).transpose()?;
                            if f.is_memo() {
                                let index = memo(f.memo_index_from_command());
                                f.memo_index = index;
                                // 메모 명령의 번호 칸도 새 번호로 맞춘다(`MEMO/<글쓴이>/<번호>/…`).
                                let mut parts: Vec<String> =
                                    f.command.split('/').map(str::to_string).collect();
                                if parts.len() > 2 && parts[2].parse::<u32>().is_ok() {
                                    parts[2] = index.to_string();
                                    f.command = parts.join("/");
                                }
                            }
                        }
                    }
                    Ok(())
                })?;
                copies.push(copy);
            }
        }
        self.document.sections.extend(copies);
        if tail_sealed {
            self.document.seal_section_tail_provenance();
        }
        crate::parser::assign_object_numbers_with_changes(&mut self.document, |_, _| {});
        self.rebuild_after_section_change(per_copy);
        Ok(json_ok_with(&format!("\"sections\":{}", per_copy)))
    }

    /// 옮긴 `start` 문단부터 저장 줄 위치(쪽 안 좌표)를 다시 잇는다. `page_top`이면 `start` 문단의
    /// 줄을 새 쪽 맨 위(0)부터 차례로 다시 쌓고, 원래 쪽이 바뀌던 자리(저장 끝보다 앞선 시작)는 그대로
    /// 둔다. 아니면 `start` 문단의 저장 위치를 쪽 바뀜으로 읽지 않고 앞 글에 잇는다.
    ///
    /// 파일에서 읽은 원래 좌표(`source_line_seg_vertical_pos`, HWPX 저장이 쓰는 값)가 있으면 같은
    /// 규칙으로 그 좌표도 옮긴다. 메모리의 좌표는 구역 누적일 수 있어 저장에 쓰면 안 된다(#5847).
    fn reconnect_moved_lines(&self, paragraphs: &mut [Paragraph], start: usize, page_top: bool) {
        let swap_source = |paragraphs: &mut [Paragraph]| {
            for para in paragraphs.iter_mut() {
                let Some(source) = para.source_line_seg_vertical_pos.as_mut() else {
                    continue;
                };
                if source.len() == para.line_segs.len() {
                    for (seg, position) in para.line_segs.iter_mut().zip(source.iter_mut()) {
                        std::mem::swap(&mut seg.vertical_pos, position);
                    }
                }
            }
        };
        if paragraphs[start..]
            .iter()
            .any(|para| para.source_line_seg_vertical_pos.is_some())
        {
            // 앞 글도 파일 좌표로 맞춰 둔다. 바뀌는 것은 `start`부터다.
            swap_source(paragraphs);
            self.relink_lines(paragraphs, start, page_top);
            swap_source(paragraphs);
        }
        self.relink_lines(paragraphs, start, page_top);
    }

    fn relink_lines(&self, paragraphs: &mut [Paragraph], start: usize, page_top: bool) {
        let stored_end = crate::renderer::composer::paragraph_flow_end(&paragraphs[start]);
        if page_top {
            // 문단이 쪽을 넘어 이어졌어도 새 쪽에서는 한 흐름이다. 줄 전진량은 조판의 vpos 체인과 같다.
            let mut top = 0i32;
            for seg in &mut paragraphs[start].line_segs {
                seg.vertical_pos = top;
                let height = if seg.line_height > seg.text_height && seg.text_height > 0 {
                    seg.text_height
                } else {
                    seg.line_height
                };
                top = top.saturating_add(height.saturating_add(seg.line_spacing));
            }
        }
        crate::renderer::composer::recalculate_section_vpos(
            paragraphs,
            start,
            (!page_top).then(|| start..start + 1),
            stored_end.filter(|_| page_top),
            &self.styles,
            self.dpi,
            self.document.layout_profile().hwp3_layout(),
        );
    }

    /// 다른 문서의 독립 구역을 끼운다. 앞에 삽입할 때 기존 첫 문단의 책갈피·번호·머리말을 건드리지 않는다.
    pub(crate) fn insert_imported_section(
        &mut self,
        at: usize,
        def: crate::model::document::SectionDef,
        columns: ColumnDef,
        replace_empty: bool,
    ) {
        let reuse = replace_empty
            && self.document.sections.get(at).is_some_and(|sec| {
                sec.paragraphs.len() == 1
                    && sec.paragraphs[0].text.is_empty()
                    // 글을 지운 기록이 남은 구역은 비어 보여도 원문을 품는다.
                    && sec.paragraphs[0]
                        .tracking
                        .as_ref()
                        .is_none_or(|history| history.items.is_empty())
                    && sec.paragraphs[0]
                        .controls
                        .iter()
                        .all(|c| matches!(c, Control::SectionDef(_) | Control::ColumnDef(_)))
                    && sec.trailing_lists.is_none()
                    && sec.section_def.master_pages.is_empty()
                    && sec.section_def.extra_child_records.is_empty()
            });
        let mut first = Paragraph::new_empty();
        insert_leading_control_at(&mut first, 0, Control::SectionDef(Box::new(def.clone())));
        insert_leading_control_at(&mut first, 1, Control::ColumnDef(columns));
        first.column_type = ColumnBreakType::Section;
        first.raw_break_type = SECTION_START_BREAK;
        first.invalidate_layout_inputs();
        let new = Section {
            section_def: def,
            paragraphs: vec![first],
            trailing_lists: None,
            raw_stream: None,
            raw_provenance: None,
        };
        self.flush_cell_format_vpos();
        let tail_sealed = crate::model::section_tail::validate_preservation(&self.document).is_ok();
        if reuse {
            self.document.sections[at] = new;
        } else {
            self.document.sections.insert(at, new);
        }
        if tail_sealed {
            self.document.seal_section_tail_provenance();
        }
        self.rebuild_after_section_change(at);
    }

    /// 쪽 지우기에서 전체 구역을 없앨 때 인접 구역의 용지·번호·머리말을 그대로 둔다.
    pub fn remove_page_section(&mut self, index: usize) -> Result<(), HwpError> {
        let count = self.document.sections.len();
        if count <= 1 || index >= count {
            return Err(HwpError::RenderError(
                "마지막 구역을 없앨 수 없습니다".into(),
            ));
        }
        self.flush_cell_format_vpos();
        let sealed = crate::model::section_tail::validate_preservation(&self.document).is_ok();
        let mut removed = self.document.sections.remove(index);
        // 마지막 구역 끝에 쓰는 원본 메모 목록은 새 마지막 구역으로 옮긴다. 새 마지막 구역은 문서 메모 목록을
        // 맡으므로 원본 스트림을 그대로 다시 쓰지 않는다.
        if index + 1 == count {
            self.keep_memo_groups(&mut removed, index - 1);
            self.document.sections[index - 1].raw_stream = None;
        }
        if sealed {
            self.document.seal_section_tail_provenance();
        }
        self.rebuild_after_section_change(index.min(count - 2));
        Ok(())
    }

    /// 구역 수가 바뀌면 구역 번호로 맞춘 파생 상태를 모두 다시 만들고 주석 번호를 다시 매긴다.
    fn rebuild_after_section_change(&mut self, section_idx: usize) {
        self.rebuild_derived_state();
        // 문서 끝 미주는 마지막 구역이 모아 그린다.
        if !self
            .number_notes_by_section(AutoNumberType::Endnote, None)
            .is_empty()
        {
            self.mark_section_dirty(self.document.sections.len() - 1);
        }
        // 쪽마다 새로 시작하는 각주는 쪽 배정 뒤에 센다.
        self.refresh_footnote_numbers(section_idx);
    }
}

impl DocumentCore {
    /// 지우는 구역 끝의 원본 메모 목록을 `target` 구역 끝으로 옮긴다. 메모 봉인도 함께 옮겨 바뀌지 않은
    /// 메모는 원본 그대로 다시 쓴다.
    fn keep_memo_groups(&mut self, removed: &mut Section, target: usize) {
        let Some(memos) = take_memo_groups(removed) else {
            return;
        };
        let target = &mut self.document.sections[target];
        match target.trailing_lists.as_mut() {
            Some(tail) => {
                tail.records.extend(memos.records);
                tail.memo_seal = memos.memo_seal;
            }
            None => target.trailing_lists = Some(memos),
        }
        target.raw_stream = None;
    }
}

/// 구역 끝 원본 목록에서 메모 목록만 떼어 낸 목록. 메모 목록이 없으면 None이다. 남은 목록이 비면
/// 구역의 원본 목록을 없앤다. 떼어 낸 목록은 메모 봉인을 그대로 가져가 원본 그대로 다시 쓸 수 있다.
fn take_memo_groups(section: &mut Section) -> Option<crate::model::section_tail::SectionTail> {
    let tail = section.trailing_lists.as_mut()?;
    let mut memo = Vec::new();
    let mut rest = Vec::new();
    for (is_memo, group) in tail.record_groups() {
        if is_memo { &mut memo } else { &mut rest }.extend_from_slice(group);
    }
    if memo.is_empty() {
        return None;
    }
    let taken = crate::model::section_tail::SectionTail {
        records: memo,
        memo_seal: tail.memo_seal.take(),
        projection_seal: tail.projection_seal,
    };
    tail.records = rest;
    if tail.records.is_empty() {
        section.trailing_lists = None;
    }
    section.raw_stream = None;
    Some(taken)
}

/// 문단 맨 앞 `at`번째 컨트롤 자리(앞의 선행 정의 뒤)에 확장 제어 문자 하나를 넣고 그 8유닛만큼
/// 문단 좌표를 민다. 선행 정의는 글자보다 앞이므로 넣는 자리는 언제나 첫 글자 앞이다.
fn insert_leading_control_at(para: &mut Paragraph, at: usize, control: Control) {
    match para.insert_leading_definition(at, control, &crate::storage::Unbounded) {
        Ok(()) => {}
        Err(never) => match never {},
    }
    para.char_count += EXTENDED_CONTROL_UNITS;
    para.control_mask |= SECTION_COLUMN_DEF_MASK;
}

#[cfg(test)]
mod remove_page_section_tests {
    use super::*;
    #[test]
    fn deleting_whole_pages_keeps_surviving_section_layout() {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().unwrap();
        doc.split_section_native(0, 0, 0).unwrap();
        doc.set_page_def_native(1, r#"{"landscape":true,"marginLeft":8123}"#)
            .unwrap();
        let survivor = doc.get_page_def_native(1).unwrap();
        doc.remove_page_section(0).unwrap();
        assert_eq!(doc.document.sections.len(), 1);
        assert_eq!(doc.get_page_def_native(0).unwrap(), survivor);
        assert!(doc.remove_page_section(0).is_err());
        assert!(doc.remove_page_section(9).is_err());
    }
}
