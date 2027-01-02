//! 내부 클립보드 + HTML 내보내기 관련 native 메서드

use super::super::helpers::{
    border_line_type_to_u8_val, clipboard_color_to_css, clipboard_escape_html,
    detect_clipboard_image_mime, get_textbox_from_shape, logical_paragraph_length,
    logical_to_text_offset, utf16_pos_to_char_idx,
};
use super::text_editing::logical_boundary;
use crate::document_core::{ClipboardData, DocumentCore};
use crate::error::HwpError;
use crate::model::control::{AutoNumberType, Control, FieldType};
use crate::model::event::DocumentEvent;
use crate::model::paragraph::{tab_ext_is_placeholder, FieldRange, LineSeg, Paragraph, StreamSlot};

#[derive(Default)]
pub(super) struct PastedNumbers {
    pub(super) objects: bool,
    pub(super) footnotes: bool,
    pub(super) endnotes: bool,
}

/// 개체를 붙이거나 지울 때뿐 아니라 새 번호 부호만 바뀌어도 뒤 캡션의 번호가 달라진다.
fn affects_object_numbers(control: &Control) -> bool {
    match control {
        Control::Table(_) | Control::Picture(_) | Control::Shape(_) | Control::Equation(_) => true,
        Control::NewNumber(n) => matches!(
            n.number_type,
            AutoNumberType::Picture | AutoNumberType::Table | AutoNumberType::Equation
        ),
        _ => false,
    }
}

/// 머리말·꼬리말과 주석은 안에 든 개체까지 함께 지워진다.
pub(super) fn erases_object_numbers(control: &mut Control) -> bool {
    let paragraphs = match control {
        Control::Header(h) => &mut h.paragraphs,
        Control::Footer(f) => &mut f.paragraphs,
        Control::Footnote(n) => &mut n.paragraphs,
        Control::Endnote(n) => &mut n.paragraphs,
        _ => return affects_object_numbers(control),
    };
    pasted_numbers(paragraphs).objects
}

/// 머리말·꼬리말과 표 안에 붙인 개체도 본문의 다음 캡션 번호에 영향을 준다.
pub(super) fn pasted_numbers(paras: &mut [Paragraph]) -> PastedNumbers {
    use crate::model::identity::walk::{walk, Node};
    let mut numbers = PastedNumbers::default();
    if paras.iter().all(|p| p.controls.is_empty()) {
        return numbers;
    }
    let _ = walk(paras, |node| {
        if let Node::Control(control) = node {
            match **control {
                Control::Footnote(_) => numbers.footnotes = true,
                Control::Endnote(_) => numbers.endnotes = true,
                // 독립 번호 필드는 순번을 쓰지 않지만 붙인 자리의 번호를 읽어야 한다.
                Control::AutoNumber(ref n) => {
                    numbers.objects |= matches!(
                        n.number_type,
                        AutoNumberType::Picture | AutoNumberType::Table | AutoNumberType::Equation
                    )
                }
                _ => numbers.objects |= affects_object_numbers(control),
            }
        }
        Ok(())
    });
    numbers
}

/// [Task #1161] 떠 있는 개체 반복 붙여넣기 cascade 1 회당 위치 오프셋(HWPUNIT).
/// 약 2mm (1mm = 7200/25.4 ≈ 283.46 HWPUNIT). 한컴 정합은 작업지시자 시각 대조로 미세조정.
const PASTE_CASCADE_STEP_HU: u32 = 567;

/// [#4413] 셀 안 컨트롤을 HTML로 변환하는 재귀(표 안의 표 안의 표…)의 깊이 상한.
/// `table_extract::MAX_NEST_DEPTH`/`explain::MAX_NEST_DEPTH`/`hidden_text::MAX_NEST_DEPTH`와
/// 같은 값·형태 — 병적으로 깊은 중첩 문서에서 export 재귀가 스택을 태우지 않게 막는다.
const MAX_NEST_DEPTH: usize = 8;

/// [#4275] HTML 내보내기에 쓸 셀 BorderFill — `table.zones` 가 덮어쓴 유효 값.
/// 셀 고유 `border_fill_id` 만 보면 cellzone 회색 헤더 등이 빠진다.
fn html_cell_border_fill_id(
    table: &crate::model::table::Table,
    cell: &crate::model::table::Cell,
) -> u16 {
    table
        .zones
        .iter()
        .rev()
        .find(|zone| zone.border_fill_id > 0 && table.zone_covers(zone, cell))
        .map(|zone| zone.border_fill_id)
        .unwrap_or(cell.border_fill_id)
}

/// 셀 HTML 내보내기에서 지원하지 않는 컨트롤을 경고 주석에 남기기 위한 표시 이름.
/// `Control::Table`/`Control::Picture`는 `control_to_html`이 직접 처리하므로 이 경로를
/// 타지 않지만, 매치 순서가 바뀌어도 무해한 이름을 반환하도록 모든 변형을 다룬다.
fn control_kind_label(control: &Control) -> &'static str {
    match control {
        Control::SectionDef(_) => "SectionDef",
        Control::ColumnDef(_) => "ColumnDef",
        Control::Table(_) => "Table",
        Control::Shape(_) => "Shape",
        Control::Picture(_) => "Picture",
        Control::Header(_) => "Header",
        Control::Footer(_) => "Footer",
        Control::Footnote(_) => "Footnote",
        Control::Endnote(_) => "Endnote",
        Control::AutoNumber(_) => "AutoNumber",
        Control::NewNumber(_) => "NewNumber",
        Control::PageNumberPos(_) => "PageNumberPos",
        Control::Bookmark(_) => "Bookmark",
        Control::IndexMark(_) => "IndexMark",
        Control::PageNumCtrl(_) => "PageNumCtrl",
        Control::Hyperlink(_) => "Hyperlink",
        Control::Ruby(_) => "Ruby",
        Control::CharOverlap(_) => "CharOverlap",
        Control::PageHide(_) => "PageHide",
        Control::HiddenComment(_) => "HiddenComment",
        Control::Equation(_) => "Equation",
        Control::Field(_) => "Field",
        Control::Form(_) => "Form",
        Control::Unknown(_) => "Unknown",
    }
}

/// [#2550] 압축 해제 상한 초과 항목(deflate bomb 포함)에 대한 공통 오류.
///
/// 범위 초과(`범위 초과`)와 같은 `RenderError` 계열이라 호출부 처리 경로가 같다.
fn bin_data_over_limit_error(bin_data_id: u16) -> HwpError {
    HwpError::RenderError(format!(
        "바이너리 데이터 {} 압축 해제 상한 {}MB 초과",
        bin_data_id,
        crate::model::bin_data::MAX_BIN_DATA_BYTES / (1024 * 1024)
    ))
}

pub(super) fn has_only_inline_forms(para: &Paragraph) -> bool {
    para.field_ranges.is_empty()
        && para.orphan_field_ends.is_empty()
        && para.controls.iter().any(|c| matches!(c, Control::Form(_)))
        && para.controls.iter().all(|c| {
            matches!(c, Control::SectionDef(_) | Control::ColumnDef(_))
                || matches!(c, Control::Form(form) if form.common.treat_as_char)
        })
}

fn clipboard_paragraphs_contain_field(paragraphs: &[Paragraph]) -> bool {
    paragraphs.iter().any(|para| {
        !para.field_ranges.is_empty()
            || para
                .controls
                .iter()
                .any(|ctrl| matches!(ctrl, Control::Field(field) if field.is_memo()))
    })
}

fn clipboard_control_char_code(ctrl: &Control) -> u16 {
    match ctrl {
        Control::SectionDef(_) | Control::ColumnDef(_) => 0x0002,
        Control::Field(_) => 0x0003,
        Control::Table(_)
        | Control::Shape(_)
        | Control::Picture(_)
        | Control::Hyperlink(_)
        | Control::Ruby(_)
        | Control::Equation(_)
        | Control::Form(_)
        | Control::Unknown(_) => 0x000B,
        Control::HiddenComment(_) => 0x000F,
        Control::Header(_) | Control::Footer(_) => 0x0010,
        Control::Footnote(_) | Control::Endnote(_) => 0x0011,
        Control::AutoNumber(_) | Control::NewNumber(_) => 0x0012,
        Control::PageNumberPos(_) | Control::PageHide(_) => 0x0015,
        Control::Bookmark(_) | Control::IndexMark(_) => 0x0016,
        Control::PageNumCtrl(_) => 0x0015,
        Control::CharOverlap(_) => 0x0017,
    }
}

fn recompute_clipboard_control_mask(para: &Paragraph) -> u32 {
    let mut mask = 0u32;
    for ctrl in &para.controls {
        mask |= 1u32 << clipboard_control_char_code(ctrl);
    }
    if !para.field_ranges.is_empty() {
        mask |= 1u32 << 0x0004;
    }
    if para.text.contains('\t') {
        mask |= 1u32 << 0x0009;
    }
    if para.text.contains('\n') {
        mask |= 1u32 << 0x000A;
    }
    mask
}

fn strip_header_footer_definitions(para: &mut Paragraph) {
    for ci in (0..para.controls.len()).rev() {
        if matches!(para.controls[ci], Control::Header(_) | Control::Footer(_)) {
            para.remove_control(ci);
        }
    }
}

/// 붙일 조각에서 붙여도 보이는 것이 달라지지 않는 머리말·꼬리말을 뺀다. 구역 첫 문단의 글을 오려도 머리말은 그
/// 구역에 남으므로, 조각에 든 사본까지 붙이면 두 벌이 된다. 머리말은 놓인 자리부터 적용되므로 구역에 같은 것이
/// 있어도 붙일 자리에 다른 머리말이 적용 중이면 넣어야 붙인 쪽에 제 머리말이 보인다.
/// ponytail: 오린 뒤 원래 머리말을 고치고 붙이면 다른 머리말로 본다.
fn drop_repeated_header_footers(
    section: &crate::model::document::Section,
    host: usize,
    copied: &mut [Paragraph],
) {
    use crate::model::header_footer::HeaderFooterApply::{Both, Even, Odd};
    /// 홀수 쪽 머리말, 짝수 쪽 머리말, 홀수 쪽 꼬리말, 짝수 쪽 꼬리말
    type Shown = [Option<String>; 4];
    let place = |control: &Control| match control {
        Control::Header(header) => Some((0, header.apply_to)),
        Control::Footer(footer) => Some((2, footer.apply_to)),
        _ => None,
    };
    // 붙인 머리말의 개체와 문단은 번호를 새로 받으므로 같은 차례로 다시 매겨 견준다.
    let numbered = |control: &Control| {
        let mut copy = [Paragraph::default()];
        copy[0].controls.push(control.clone());
        let mut allocator = crate::model::identity::Allocator {
            used: Default::default(),
            next: 1,
        };
        let _ = super::clone_identity::reidentify_with_allocator(&mut copy, &mut allocator);
        copy[0].controls.pop()
    };
    // 쪽 배치처럼 한 문단 안에서는 홀수·짝수 쪽 정의가 차례와 상관없이 양쪽 정의를 이긴다.
    let define = |shown: &mut Shown, controls: &[&Control]| {
        for specific in [false, true] {
            for control in controls {
                let Some((row, apply)) = place(control).filter(|p| (p.1 != Both) == specific)
                else {
                    continue;
                };
                let content = serde_json::to_string(&numbered(control)).ok();
                if apply != Even {
                    shown[row].clone_from(&content);
                }
                if apply != Odd {
                    shown[row + 1] = content;
                }
            }
        }
    };
    if !(copied.iter().flat_map(|para| &para.controls)).any(|control| place(control).is_some()) {
        return;
    }
    let mut before = Shown::default();
    for para in &section.paragraphs[..host] {
        define(&mut before, &para.controls.iter().collect::<Vec<_>>());
    }
    // 첫 조각은 붙일 문단에 합쳐져 그 문단의 정의와 한 문단을 이룬다.
    let mut host = section.paragraphs[host].controls.as_slice();
    for para in copied {
        let own: Vec<&Control> = host.iter().chain(&para.controls).collect();
        let mut without = before.clone();
        define(&mut without, &own[..host.len()]);
        define(&mut before, &own);
        host = &[];
        for ci in (0..para.controls.len()).rev() {
            if place(&para.controls[ci])
                .is_some_and(|(row, _)| before[row..row + 2] == without[row..row + 2])
            {
                para.remove_control(ci);
            }
        }
    }
}

/// 구역 중간에서 단 정의로 새 다단 영역을 여는 문단(다단 설정 나누기)인가.
pub(crate) fn opens_column_zone(para: &Paragraph) -> bool {
    para.controls
        .iter()
        .any(|ctrl| matches!(ctrl, Control::ColumnDef(_)))
        && !para
            .controls
            .iter()
            .any(|ctrl| matches!(ctrl, Control::SectionDef(_)))
}

/// 조각에 시작이 들지 않은 필드의 끝 표지를 걷는다. 블록 책갈피 안에서 시작한 복사는 시작을 두고 오므로,
/// 남은 끝은 HWPX에 짝 없이 저장되고 HWP에서는 사라진다. 문서에서도 시작을 찾지 못한 끝(필드 종류 0)은
/// 원본의 것이므로 그대로 둔다.
fn drop_unopened_field_ends(paragraphs: &mut [Paragraph]) {
    let opened: Vec<u32> = (paragraphs.iter().flat_map(|para| &para.controls))
        .filter_map(|control| match control {
            Control::Field(field) => Some(field.field_id),
            _ => None,
        })
        .collect();
    for para in paragraphs {
        for index in (0..para.orphan_field_ends.len()).rev() {
            let end = &para.orphan_field_ends[index];
            if end.begin_ctrl_id != 0 && !opened.contains(&end.begin_id_ref) {
                para.remove_orphan_field_end(index);
            }
        }
    }
}

pub(super) fn strip_structural_controls_for_text_clipboard(para: &mut Paragraph) {
    // [#4149] clip 사본이지만 다중 문단 붙여넣기에서 중간 문단이 통째로 문서에
    // 스플라이스되어 렌더 입력이 될 수 있다 — 컨트롤 제거로 compose 입력이
    // 바뀌므로 단일줄 과밀 memo 를 무효화한다.
    para.invalidate_layout_inputs();
    // 정의마다 제 자리를 거둔다. 글 앞뿐 아니라 글 가운데의 단 정의도 자리를 남기지 않는다.
    for index in (0..para.controls.len()).rev() {
        if matches!(
            para.controls[index],
            Control::SectionDef(_) | Control::ColumnDef(_)
        ) {
            para.take_control(index);
        }
    }
    para.control_mask = recompute_clipboard_control_mask(para);
}

/// `after_control` 이면 `text_offset` 자리에 놓인 개체 뒤를 가리킨다.
pub(super) fn text_to_split_logical_offset(
    para: &Paragraph,
    text_offset: usize,
    after_control: bool,
) -> usize {
    text_to_split_logical_slot(para, text_offset, passed_objects(after_control))
}

/// 캐럿 경계의 "그 글자 자리에서 지나온 개체 수". 글자 자리 경계(`false`)는 0, 그 자리 개체
/// 모두 뒤(`true`)는 [`ALL_OBJECTS`]다. 맞붙은 개체 사이는 그 사이 수다.
pub(crate) const ALL_OBJECTS: usize = usize::MAX;

pub(crate) fn passed_objects(after_control: bool) -> usize {
    if after_control {
        ALL_OBJECTS
    } else {
        0
    }
}

/// 글자 자리 `text_offset`에서 그 자리 개체 `passed`개를 지난 split 논리 자리.
pub(super) fn text_to_split_logical_slot(
    para: &Paragraph,
    text_offset: usize,
    passed: usize,
) -> usize {
    let control_positions = clamped_control_positions(para);
    if control_positions.is_empty() {
        return text_offset;
    }

    // 클립보드 range trimming 은 곧바로 Paragraph::split_at()을 호출한다.
    // 따라서 split_at()이 한 칸으로 세는 컨트롤과 같은 기준으로 변환해야
    // 앞에 놓인 개체 때문에 범위가 한 글자씩 밀리지 않는다.
    let slot_positions = || {
        para.controls
            .iter()
            .enumerate()
            .filter(|(_, ctrl)| Paragraph::occupies_split_slot(ctrl))
            .filter_map(|(ci, _)| control_positions.get(ci).copied())
    };
    let before_count = slot_positions().filter(|&pos| pos < text_offset).count();
    let here = slot_positions().filter(|&pos| pos == text_offset).count();
    text_offset + before_count + passed.min(here)
}

/// 컨트롤의 글자 자리. 글이 없는 문단의 원시 자리 0, 1, …은 개체 차례일 뿐이라 글 길이로 묶는다
/// (`logical_to_text_slot`과 같다). 맞붙은 개체 사이는 [`split_slot_rank`]로 가린다.
pub(super) fn clamped_control_positions(para: &Paragraph) -> Vec<usize> {
    let text_len = para.text.chars().count();
    para.control_edit_positions()
        .into_iter()
        .map(|pos| pos.min(text_len))
        .collect()
}

/// 범위 경계 [start, end) 안에 통째로 든 표지인가. 지우기가 걷고 복사가 담는 같은 집합이다.
///
/// 책갈피·숨은 설명은 개체처럼 글자 자리와 그 자리 순위(`split_slot_rank`)로 경계와 견준다. 그래서 범위 끝
/// 글자 자리의 표지는 끝이 그 앞 개체를 지났을 때만 들고(`a[책갈피]b`의 a만 고르면 밖), 문단 논리 끝이나
/// 다음 문단으로 이어지는 끝에서는 든다. 같은 문단에서 끝나는 필드는 시작이 범위 안이고 끝이 범위 끝
/// 앞이어야 든다. 범위 끝 글자 자리의 빈 필드는 그 뒤 개체를 범위가 지났을 때만 든다. 범위 시작이나 끝에
/// 닿은 빈 필드와 블록 글만 정확히 고른 블록 책갈피는 밖이다.
/// 걸친 필드, 다른 문단으로 이어지는 필드, 메모는 들지 않는다(메모는 글 지우기가 따로 걷는다).
/// 닿음 규칙은 `edges`(범위의 실제 시작·끝인가)가 참인 쪽에만 쓴다. 여러 문단 범위 안쪽 문단의 처음·끝과
/// 글을 표로 옮길 복사는 그 자리 표지를 담는다.
/// ponytail: 범위 끝 글자 자리에서 끝나는 글 든 필드는 그 자리 안쪽 개체 순서를 보지 않고 든 것으로 친다.
pub(super) fn mark_inside(
    para: &Paragraph,
    positions: &[usize],
    index: usize,
    start: (usize, usize),
    end: (usize, usize),
    (real_start, real_end): (bool, bool),
) -> bool {
    let Some(&at) = positions.get(index) else {
        return false;
    };
    let rank = split_slot_rank(para, positions, index);
    let after_start = at > start.0 || (at == start.0 && rank >= start.1);
    match &para.controls[index] {
        Control::Bookmark(_) | Control::HiddenComment(_) => {
            after_start && (at < end.0 || (at == end.0 && rank < end.1))
        }
        Control::Field(field) if !field.is_memo() => {
            // 시작이 범위의 실제 시작 자리에 닿았다(사이에 칸 차지 개체가 없다). 여러 문단 범위 안쪽
            // 문단의 처음은 범위 안이다.
            let touches_start = real_start && at == start.0 && rank == start.1;
            // 그 자리에서 이 필드 뒤의 칸 차지 개체를 범위 끝이 하나라도 지났는가.
            let occupied = (0..para.controls.len())
                .filter(|&other| {
                    positions.get(other) == Some(&at)
                        && Paragraph::occupies_split_slot(&para.controls[other])
                })
                .count();
            // 안쪽 문단의 끝(다음 문단으로 이어지는 끝)은 그 자리 표지까지 모두 담는다.
            let passes_after = if real_end {
                end.1.min(occupied) > rank
            } else {
                end.1 == ALL_OBJECTS
            };
            after_start
                && para
                    .field_ranges
                    .iter()
                    .find(|range| range.control_idx == index)
                    .is_some_and(|range| {
                        let empty = range.start_char_idx == range.end_char_idx;
                        // 범위 시작이나 끝에 닿은 빈 필드는 밖이다(바꿔 넣는 글이 그 필드에 든다). 문단 논리
                        // 끝에서 끝나는 범위도 그 자리 개체만 담는다(모두 선택은 앱이 걷는다). 블록 책갈피는
                        // 한컴 12.30처럼 블록 글만 정확히 고르면 빈 블록으로 남는다(앱 `#dropCrossedBlocks`).
                        let exact_block = field.field_type == FieldType::Bookmark
                            && touches_start
                            && real_end
                            && range.end_char_idx == end.0;
                        !(empty && touches_start)
                            && !exact_block
                            && (range.end_char_idx < end.0
                                || (range.end_char_idx == end.0 && (!empty || passes_after)))
                    })
        }
        _ => false,
    }
}

/// 컨트롤 `index`가 같은 글자 자리의 split 개체 가운데 몇 번째인가(0부터).
pub(super) fn split_slot_rank(para: &Paragraph, positions: &[usize], index: usize) -> usize {
    (0..index)
        .filter(|&other| {
            positions.get(other) == positions.get(index)
                && Paragraph::occupies_split_slot(&para.controls[other])
        })
        .count()
}

/// 글자 `end` 뒤에 있으면서 문단을 나눌 때 따라가지 않는 컨트롤(머리말·꼬리말·책갈피 따위)을
/// 뺀다. 나누면 앞 문단 끝에 남아 선택 끝에 붙은 컨트롤처럼 복사된다.
///
/// 누름틀 시작은 범위로 고르고, 구역·단 정의는 문단 맨 앞이라 그대로 둔다. 뺀 컨트롤의
/// 슬롯은 `end` 뒤 갭에 있어 이어지는 `end` 나누기가 함께 버린다. 끝 글자 자리의 책갈피·숨은 설명은
/// 지우기와 같은 순위 규칙(`mark_inside`)으로 범위 밖이면 뺀다.
fn drop_fixed_controls_after(para: &mut Paragraph, (end, end_passed): (usize, usize)) {
    let positions = clamped_control_positions(para);
    let ranks: Vec<usize> = (0..para.controls.len())
        .map(|ci| split_slot_rank(para, &positions, ci))
        .collect();
    let dropped = |ci: usize, ctrl: &Control| {
        positions.get(ci).is_some_and(|&pos| {
            pos > end
                || (pos == end
                    && matches!(ctrl, Control::Bookmark(_) | Control::HiddenComment(_))
                    && ranks[ci] >= end_passed)
        }) && !Paragraph::is_split_movable_control(ctrl)
            && !matches!(
                ctrl,
                Control::Field(_) | Control::SectionDef(_) | Control::ColumnDef(_)
            )
    };
    if !para
        .controls
        .iter()
        .enumerate()
        .any(|(ci, ctrl)| dropped(ci, ctrl))
    {
        return;
    }
    let old_controls = std::mem::take(&mut para.controls);
    let old_records = std::mem::take(&mut para.ctrl_data_records);
    let mut index_map = Vec::with_capacity(old_controls.len());
    for (ci, ctrl) in old_controls.into_iter().enumerate() {
        if dropped(ci, &ctrl) {
            index_map.push(None);
            continue;
        }
        index_map.push(Some(para.controls.len()));
        para.ctrl_data_records
            .push(old_records.get(ci).cloned().flatten());
        para.controls.push(ctrl);
    }
    for range in &mut para.field_ranges {
        if let Some(&Some(idx)) = index_map.get(range.control_idx) {
            range.control_idx = idx;
        }
    }
}

/// 셀 문단에 붙일 캐럿. 글자 자리이거나, 글자처럼 취급한 개체도 한 칸으로 센 논리 자리다.
#[derive(Clone, Copy)]
pub(super) enum CellCaret {
    Text(usize),
    Logical(usize),
}

impl CellCaret {
    /// `split_at` 이 받는 자리. 글자 자리는 그 자리 개체 앞이다.
    fn split_offset(self, para: &Paragraph) -> Result<usize, HwpError> {
        match self {
            CellCaret::Text(offset) => Ok(text_to_split_logical_offset(para, offset, false)),
            CellCaret::Logical(logical) => {
                caret_text_offset(para, logical)?;
                Ok(logical)
            }
        }
    }
}

/// 논리 캐럿의 (글자 자리, 그 자리 개체 뒤인지). 문단 논리 길이를 넘으면 거절한다.
fn caret_text_offset(para: &Paragraph, logical: usize) -> Result<(usize, bool), HwpError> {
    if logical > logical_paragraph_length(para) {
        return Err(HwpError::RenderError(
            "붙일 캐럿 위치를 확인해 주세요".into(),
        ));
    }
    Ok(logical_to_text_offset(para, logical))
}

fn clip_paragraph_text_range_for_clipboard(
    source: &Paragraph,
    start_char_offset: usize,
    end_char_offset: usize,
) -> Paragraph {
    // 글자 위치 경계는 시작 자리의 개체를 담고, 끝이 문단 끝이면 뒤에 붙은 개체도 담는다.
    let end_after_control = end_char_offset >= source.text.chars().count();
    clip_caret_range(
        source,
        (start_char_offset, 0),
        (end_char_offset, passed_objects(end_after_control)),
        false,
        (true, true),
    )
}

/// 표로 옮길 때는 글 없는 문단의 개체 뒤에 달린 책갈피도 함께 옮긴다.
/// 일반 오려 두기는 그 책갈피를 제자리에 두므로 복사본에 다시 담지 않는다.
fn clip_selection(
    source: &Paragraph,
    start: (usize, usize),
    end: (usize, usize),
    for_table: bool,
    logical: bool,
    edges: (bool, bool),
) -> Paragraph {
    if for_table
        && source.text.is_empty()
        && start == (0, 0)
        && end == (0, ALL_OBJECTS)
        && source
            .controls
            .iter()
            .any(|c| matches!(c, Control::Bookmark(_)))
    {
        return source.clone();
    }
    // 표로 옮길 조각은 칸에 통째로 들어가므로 범위 끝에 닿은 표지도 담는다.
    let edges = if for_table { (false, false) } else { edges };
    clip_caret_range(source, start, end, logical, edges)
}

/// [#7444] 캐럿 경계 `(글자 위치, 그 자리에서 지나온 개체 수)` 로 문단을 자른다.
/// 시작 앞에 지나온 개체는 빼고, 끝 앞에 지나온 개체는 담는다. 맞붙은 개체 사이 경계도
/// 그 사이에서 자른다(한/글 12.30: 두 각주 사이에서 시작한 선택은 뒤 각주만 담는다).
pub(super) fn clip_paragraph_caret_range_for_clipboard(
    source: &Paragraph,
    start: (usize, usize),
    end: (usize, usize),
    edges: (bool, bool),
) -> Paragraph {
    clip_caret_range(source, start, end, true, edges)
}

/// `logical`이면 논리 축 지우기와 같은 표지 규칙(`mark_inside`)으로 담는다. 글자 자리 복사는 예전처럼
/// 끝 글자 자리의 책갈피·숨은 설명을 담고, 걸친 채운 누름틀은 자른 자리에서 닫아 담는다
/// (글자 자리 지우기가 표지를 남기는 것과 짝이다).
fn clip_caret_range(
    source: &Paragraph,
    (start_char_offset, start_passed): (usize, usize),
    (end_char_offset, end_passed): (usize, usize),
    logical: bool,
    edges: (bool, bool),
) -> Paragraph {
    let start_after_control = start_passed > 0;
    let text_len = source.text.chars().count();
    let start = start_char_offset.min(text_len);
    let end = end_char_offset.min(text_len).max(start);

    // 범위 안에 통째로 든 필드(지우기가 걷는 것)만 담는다. 끝에서 나누면 걸친 필드도 앞 조각에 잘려 남으므로
    // 나누기 전 원래 범위로 고른다.
    let source_positions = clamped_control_positions(source);
    let inside_fields: Vec<(usize, usize)> = source
        .field_ranges
        .iter()
        .filter(|range| {
            mark_inside(
                source,
                &source_positions,
                range.control_idx,
                (start, start_passed),
                (end, end_passed),
                edges,
            )
        })
        .map(|range| (range.start_char_idx, range.end_char_idx))
        .collect();
    let mut clipped = source.clone();
    // 문단 끝 개체까지 담는 끝이면 글 뒤 컨트롤을 모두 담는다. 글 없는 문단은 표·그림 뒤 머리말의 글자 자리가
    // 글 길이를 넘어, 자르면 표 뒤 머리말을 잃었다.
    if end < text_len || end_passed != ALL_OBJECTS {
        drop_fixed_controls_after(
            &mut clipped,
            (end, if logical { end_passed } else { ALL_OBJECTS }),
        );
    }
    let end_logical = text_to_split_logical_slot(&clipped, end, end_passed);
    // 글 끝에서 그 자리 개체를 모두 지난 끝이면 문단 끝 개체까지 담아 자를 것이 없다. 그 밖의 끝은
    // 그 자리에 남은 떠 있는 개체도 잘라 낸다(글이 없는 문단의 0처럼 개체 앞 끝). `split_at`은 나누는
    // 자리의 개체를 뒤 조각으로 보낸다.
    if !(end >= text_len && end_passed == ALL_OBJECTS) {
        let _ = clipped.split_fragment(end_logical);
    }
    let inside_field = |para: &Paragraph, index: usize| match para.controls.get(index) {
        Some(Control::Field(field)) if !logical || field.is_memo() => true,
        Some(Control::Field(_)) => para.field_ranges.iter().any(|range| {
            range.control_idx == index
                && inside_fields.contains(&(range.start_char_idx, range.end_char_idx))
        }),
        _ => true,
    };
    let field_ok: Vec<bool> = (0..clipped.controls.len())
        .map(|index| inside_field(&clipped, index))
        .collect();
    if start == 0 && !start_after_control && field_ok.iter().all(|&ok| ok) {
        return clipped;
    }

    let control_positions = clamped_control_positions(&clipped);
    let slot_ranks: Vec<usize> = (0..clipped.controls.len())
        .map(|idx| split_slot_rank(&clipped, &control_positions, idx))
        .collect();
    let old_controls = clipped.controls.clone();
    let old_records = clipped.ctrl_data_records.clone();
    let old_ranges = clipped.field_ranges.clone();
    let old_slots = clipped.stream_slots(&mut Vec::new());
    let old_marks = [clipped.orphan_field_ends.len(), clipped.title_marks.len()];

    let start_logical = text_to_split_logical_slot(&clipped, start, start_passed);
    let mut suffix = clipped.split_fragment(start_logical);
    let mut keep_control = vec![false; old_controls.len()];

    for range in &old_ranges {
        if range.start_char_idx >= start
            && range.end_char_idx <= end
            && range.control_idx < keep_control.len()
            && field_ok[range.control_idx]
        {
            keep_control[range.control_idx] = true;
        }
    }

    for (idx, ctrl) in old_controls.iter().enumerate() {
        if matches!(
            ctrl,
            Control::SectionDef(_) | Control::ColumnDef(_) | Control::Field(_)
        ) {
            continue;
        }
        let pos = control_positions.get(idx).copied().unwrap_or(text_len);
        // 시작 자리의 개체는 지나온 수 뒤의 것만 담는다. 떠 있는 개체도 지우기처럼 그 앞 칸 차지 개체 수로
        // 견준다(`다[수식][떠 있는 그림]라`의 수식 뒤에서 시작하면 그림을 담는다). 책갈피·숨은 설명도
        // 지우기(`mark_inside`)처럼 순위로 견준다. 그 밖의 컨트롤은 글자 자리 경계에서만.
        let at_start = if Paragraph::is_split_movable_control(ctrl)
            || matches!(ctrl, Control::Bookmark(_) | Control::HiddenComment(_))
        {
            slot_ranks[idx] >= start_passed
        } else {
            !start_after_control
        };
        let after_start = pos > start || (pos == start && at_start);
        if after_start && pos <= end {
            keep_control[idx] = true;
        }
    }

    let mut index_map = vec![None; old_controls.len()];
    let mut new_controls = Vec::new();
    let mut new_records = Vec::new();
    let mut kept_positions = Vec::new();
    for (old_idx, ctrl) in old_controls.into_iter().enumerate() {
        if !keep_control.get(old_idx).copied().unwrap_or(false) {
            continue;
        }
        index_map[old_idx] = Some(new_controls.len());
        new_records.push(old_records.get(old_idx).cloned().flatten());
        new_controls.push(ctrl);
        let pos = control_positions.get(old_idx).copied().unwrap_or(text_len);
        kept_positions.push(pos.saturating_sub(start));
    }

    let mut range_map = vec![None; old_ranges.len()];
    let mut kept_ranges = 0;
    let new_field_ranges: Vec<FieldRange> = old_ranges
        .into_iter()
        .enumerate()
        .filter_map(|(old_idx, mut range)| {
            if range.start_char_idx < start || range.end_char_idx > end {
                return None;
            }
            let new_control_idx = index_map.get(range.control_idx).and_then(|idx| *idx)?;
            range.start_char_idx -= start;
            range.end_char_idx -= start;
            range.control_idx = new_control_idx;
            range_map[old_idx] = Some(kept_ranges);
            kept_ranges += 1;
            Some(range)
        })
        .collect();

    suffix.controls = new_controls;
    suffix.ctrl_data_records = new_records;
    suffix.field_ranges = new_field_ranges;
    // 필드 첫머리의 개체 뒤에서 잘랐으면 나누기가 끝 표지만 뒤 조각에 남긴다. 시작부터 다시 담은 필드에는 그 표지가 필요 없다.
    let whole: Vec<u32> = (suffix.field_ranges.iter())
        .filter_map(|range| Some(suffix.spanning_field_id(range.control_idx)?.0))
        .collect();
    (suffix.orphan_field_ends).retain(|end| !whole.contains(&end.begin_id_ref));
    suffix.control_mask = recompute_clipboard_control_mask(&suffix);
    // 남긴 컨트롤과 필드 표지를 원래 글자 자리 앞 갭에 둔다 — 나눈 문단의 갭에는 버린 컨트롤과 앞 문단에 남은
    // 컨트롤의 슬롯이 섞여 있거나 빠져 있어, 그대로 두면 붙인 개체가 뒤 글을 넘어간다.
    // 컨트롤을 모두 버려도 빈 갭이 남으면 HWP로 저장한 뒤 변경 기록의 자리가 어긋난다.
    suffix.rebuild_char_offsets(&kept_positions);
    // 다단락 필드의 끝과 제목 차례 표시는 뒤쪽 것이 조각에 남는다.
    let kept = [suffix.orphan_field_ends.len(), suffix.title_marks.len()];
    let mark = |kind: usize, index: usize| (index + kept[kind]).checked_sub(old_marks[kind]);
    let order: Vec<StreamSlot> = (old_slots.iter())
        .filter_map(|entry| match entry.slot {
            StreamSlot::Control(i) => index_map[i].map(StreamSlot::Control),
            StreamSlot::FieldEnd(i) => range_map[i].map(StreamSlot::FieldEnd),
            StreamSlot::OrphanEnd(i) => mark(0, i).map(StreamSlot::OrphanEnd),
            StreamSlot::TitleMark(i) => mark(1, i).map(StreamSlot::TitleMark),
        })
        .collect();
    suffix.seat_marks_in(&order);
    suffix
}

/// 글자 모양만 옮길 수 있는 실제 한 문단 조각인지 확인한다.
pub(super) fn is_single_text_fragment(paragraphs: &[Paragraph]) -> bool {
    let [para] = paragraphs else {
        return false;
    };
    !para.text.is_empty()
        && para.controls.is_empty()
        && para.field_ranges.is_empty()
        && para.orphan_field_ends.is_empty()
        && para.range_tags.is_empty()
        && para.title_marks.is_empty()
        && para.markpen_marks.is_empty()
        && para.ctrl_data_records.iter().all(Option::is_none)
        && para.tab_extended.iter().all(tab_ext_is_placeholder)
}

impl DocumentCore {
    pub fn has_internal_clipboard_native(&self) -> bool {
        self.clipboard.is_some()
    }

    /// 글자 모양만 옮길 수 있는 실제 한 문단 조각인지 읽는다.
    pub fn clipboard_is_single_text_native(&self) -> bool {
        self.clipboard
            .as_ref()
            .is_some_and(|clipboard| is_single_text_fragment(&clipboard.paragraphs))
    }

    /// 내부 클립보드의 플레인 텍스트를 반환한다.
    pub fn get_clipboard_text_native(&self) -> String {
        self.clipboard
            .as_ref()
            .map(|c| c.plain_text.clone())
            .unwrap_or_default()
    }

    /// Export the exact fragment copied by the caret-aware selection API.
    pub fn get_clipboard_html_native(&self) -> String {
        let mut html = String::from("<html><body>\n<!--StartFragment-->\n");
        if let Some(clipboard) = &self.clipboard {
            for para in &clipboard.paragraphs {
                let length = para.text.chars().count();
                let mut start = 0;
                for (control, offset) in para.controls.iter().zip(para.control_text_positions()) {
                    let end = offset.min(length);
                    if start < end {
                        html.push_str(&self.paragraph_to_html(para, Some(start), Some(end)));
                    }
                    html.push_str(&self.control_to_html(control, 0));
                    start = end;
                }
                if start < length || para.controls.is_empty() {
                    html.push_str(&self.paragraph_to_html(para, Some(start), Some(length)));
                }
            }
        }
        html.push_str("<!--EndFragment-->\n</body></html>");
        html
    }

    /// 내부 클립보드를 초기화한다.
    pub fn clear_clipboard_native(&mut self) {
        self.clipboard = None;
    }

    /// 내부 클립보드(조각·떠 있는 개체 붙이기 횟수)를 비켜 두고 비운다. 복사·붙이기를 작업 자리로
    /// 쓰는 편집 앞에서 부르고, 끝나면 `restore_internal_clipboard_native`로 되돌린다. 겹쳐 부르면
    /// 쌓인다. 행/열 바꿈 버퍼는 그 명령만 쓰므로 그대로 둔다.
    pub fn save_internal_clipboard_native(&mut self) {
        let saved = super::super::SavedClipboard {
            clipboard: self.clipboard.take(),
            paste_cascade_count: std::mem::take(&mut self.paste_cascade_count),
        };
        self.saved_clipboards.push(saved);
    }

    /// 마지막으로 비켜 둔 내부 클립보드로 되돌린다. 그 사이의 복사는 버린다. 비켜 둔 것이 없으면 false.
    pub fn restore_internal_clipboard_native(&mut self) -> bool {
        let Some(saved) = self.saved_clipboards.pop() else {
            return false;
        };
        self.clipboard = saved.clipboard;
        self.paste_cascade_count = saved.paste_cascade_count;
        true
    }

    /// 선택 영역을 내부 클립보드에 복사한다.
    ///
    /// 같은 구역 내 start ~ end 범위의 문단을 클립보드에 저장.
    /// 반환값: JSON `{"ok":true,"text":"<plain_text>"}`
    pub fn copy_selection_native(
        &mut self,
        section_idx: usize,
        start_para_idx: usize,
        start_char_offset: usize,
        end_para_idx: usize,
        end_char_offset: usize,
    ) -> Result<String, HwpError> {
        // 글자 위치 경계는 끝이 문단 끝이면 뒤에 붙은 개체도 담는다.
        let end_after_control = self
            .document
            .sections
            .get(section_idx)
            .and_then(|section| section.paragraphs.get(end_para_idx))
            .is_some_and(|para| end_char_offset >= para.text.chars().count());
        self.copy_selection_range(
            section_idx,
            start_para_idx,
            (start_char_offset, 0),
            end_para_idx,
            (end_char_offset, passed_objects(end_after_control)),
            false,
            false,
        )
    }

    /// [#7444] 선택 영역을 논리 오프셋(글자와 글자처럼 취급 개체·각주·미주를 한 칸씩
    /// 센다)으로 받아 내부 클립보드에 복사한다. 개체 바로 뒤에서 시작한 선택은 그 개체를
    /// 담지 않고, 개체 바로 뒤에서 끝난 선택은 담는다.
    ///
    /// 반환값: JSON `{"ok":true,"text":"<plain_text>"}`
    pub fn copy_selection_logical_native(
        &mut self,
        section_idx: usize,
        start_para_idx: usize,
        start_logical: usize,
        end_para_idx: usize,
        end_logical: usize,
    ) -> Result<String, HwpError> {
        self.copy_logical_range(
            section_idx,
            start_para_idx,
            start_logical,
            end_para_idx,
            end_logical,
            false,
        )
    }

    /// 표로 옮기는 범위. 셀은 글자 자리로 문단을 복사하고, 본문과 머리말·꼬리말, 각주·미주는 논리 캐럿을 쓴다.
    pub fn copy_selection_for_table_native(
        &mut self,
        place: &crate::document_core::queries::BookmarkPlace,
        start: usize,
        last: usize,
        end: usize,
    ) -> Result<String, HwpError> {
        let cell = !place.cell_path.is_empty();
        if !cell && place.header_footer.is_none() {
            return self.copy_logical_range(place.section, place.para, start, last, end, true);
        }
        // 주석 글의 캐럿은 머리말처럼 글자처럼 취급한 개체를 한 칸씩 센다. 글자 자리로 받으면 수식 한
        // 칸만큼 범위가 문단을 넘는다.
        let cell = cell && !matches!(self.area_at_place(place)?, "footnote" | "endnote");
        let (list, first) = self.paragraphs_at_place(place)?;
        let range_error = || HwpError::RenderError("표로 옮길 범위가 올바르지 않습니다".into());
        if first > last || last >= list.len() || (first == last && start > end) {
            return Err(range_error());
        }
        let mut selected = Vec::new();
        for (index, para) in list.iter().enumerate().take(last + 1).skip(first) {
            if index != first && index != last {
                selected.push(para.clone());
                continue;
            }
            let text_len = para.text.chars().count();
            let length = if cell {
                text_len
            } else {
                logical_paragraph_length(para)
            };
            let from = if index == first { start } else { 0 };
            let to = if index == last { end } else { length };
            if from > length || to > length {
                return Err(range_error());
            }
            let area_end = index + 1 == list.len();
            let left = if cell {
                (from, 0)
            } else if index != first {
                (0, 0)
            } else {
                logical_boundary(para, from, area_end)
            };
            let right = if index != last {
                (text_len, ALL_OBJECTS)
            } else if cell {
                (to, passed_objects(to == text_len))
            } else {
                logical_boundary(para, to, area_end)
            };
            selected.push(clip_selection(
                para,
                left,
                right,
                true,
                true,
                (false, false),
            ));
        }
        Ok(self.store_clipboard(selected, true))
    }

    fn copy_logical_range(
        &mut self,
        section_idx: usize,
        start_para_idx: usize,
        start_logical: usize,
        end_para_idx: usize,
        end_logical: usize,
        for_table: bool,
    ) -> Result<String, HwpError> {
        let para = |para_idx: usize| {
            self.document
                .sections
                .get(section_idx)
                .and_then(|section| section.paragraphs.get(para_idx))
        };
        if start_para_idx > end_para_idx
            || (start_para_idx == end_para_idx && start_logical > end_logical)
            || [(start_para_idx, start_logical), (end_para_idx, end_logical)]
                .into_iter()
                .any(|(index, offset)| {
                    para(index).is_none_or(|p| offset > logical_paragraph_length(p))
                })
        {
            return Err(HwpError::RenderError(
                "복사할 논리 범위가 올바르지 않습니다".into(),
            ));
        }
        if start_para_idx == end_para_idx && start_logical == end_logical {
            return Ok(super::super::helpers::json_ok_with("\"text\":\"\""));
        }
        let last = self.document.sections[section_idx].paragraphs.len() - 1;
        let split_by_caret = |paragraph: &Paragraph| {
            // 글자가 없는 문단의 원시 위치는 개체 순서를 나타낸다. 문단 나누기와
            // 같은 캐럿 축을 써 맞붙은 인라인 개체 사이를 가른다.
            has_only_inline_forms(paragraph)
                || (paragraph.text.is_empty()
                    && paragraph.char_offsets.is_empty()
                    && paragraph.field_ranges.is_empty()
                    && paragraph.orphan_field_ends.is_empty()
                    && paragraph.controls.iter().any(Control::is_logical_inline)
                    && paragraph.controls.iter().all(|ctrl| {
                        ctrl.is_logical_inline()
                            || matches!(ctrl, Control::SectionDef(_) | Control::ColumnDef(_))
                    }))
        };
        if split_by_caret(para(start_para_idx).unwrap())
            || split_by_caret(para(end_para_idx).unwrap())
        {
            let mut selected = Vec::new();
            for index in start_para_idx..=end_para_idx {
                let paragraph = para(index).unwrap();
                if index != start_para_idx && index != end_para_idx {
                    selected.push(paragraph.clone());
                    continue;
                }
                let from = if index == start_para_idx {
                    start_logical
                } else {
                    0
                };
                let to = if index == end_para_idx {
                    end_logical
                } else {
                    logical_paragraph_length(paragraph)
                };
                if split_by_caret(paragraph) {
                    // 양식과 글자 없이 맞붙은 개체를 각 캐럿 자리에서 자른다.
                    let mut fragment = paragraph.clone();
                    fragment.cut_from(to);
                    if from > 0 {
                        fragment = fragment.cut_from(from);
                    }
                    selected.push(fragment);
                } else {
                    // 범위가 다음 문단으로 이어지면 이 문단 끝 개체까지 담고, 앞 문단에서 이어 온 범위는
                    // 이 문단 처음 개체부터 담는다.
                    let start = if index == start_para_idx {
                        logical_boundary(paragraph, from, index == last)
                    } else {
                        (0, 0)
                    };
                    let end = if index == end_para_idx {
                        logical_boundary(paragraph, to, index == last)
                    } else {
                        (paragraph.text.chars().count(), ALL_OBJECTS)
                    };
                    selected.push(clip_selection(
                        paragraph,
                        start,
                        end,
                        for_table,
                        true,
                        (index == start_para_idx, index == end_para_idx),
                    ));
                }
            }
            return Ok(self.store_clipboard(selected, for_table));
        }
        // 지우기와 같은 경계다. 문단 끝에 붙은 개체(글자처럼 취급하지 않는 도형·그림·표 등)는 논리
        // 오프셋에 칸이 없어 경계 규칙이 담을지 정한다.
        let start = para(start_para_idx).map_or((start_logical, 0), |p| {
            logical_boundary(p, start_logical, start_para_idx == last)
        });
        let end = para(end_para_idx).map_or((end_logical, 0), |p| {
            logical_boundary(p, end_logical, end_para_idx == last)
        });
        self.copy_selection_range(
            section_idx,
            start_para_idx,
            start,
            end_para_idx,
            end,
            for_table,
            true,
        )
    }

    fn copy_selection_range(
        &mut self,
        section_idx: usize,
        start_para_idx: usize,
        start: (usize, usize),
        end_para_idx: usize,
        end: (usize, usize),
        for_table: bool,
        logical: bool,
    ) -> Result<String, HwpError> {
        // 인덱스 범위 검증
        if section_idx >= self.document.sections.len() {
            return Err(HwpError::RenderError(format!(
                "구역 인덱스 {} 범위 초과",
                section_idx
            )));
        }
        let section = &self.document.sections[section_idx];
        if start_para_idx >= section.paragraphs.len() || end_para_idx >= section.paragraphs.len() {
            return Err(HwpError::RenderError(format!(
                "문단 인덱스 범위 초과 (start={}, end={}, total={})",
                start_para_idx,
                end_para_idx,
                section.paragraphs.len()
            )));
        }
        if start_para_idx > end_para_idx {
            return Err(HwpError::RenderError(
                "시작 위치가 끝 위치보다 뒤에 있음".to_string(),
            ));
        }

        let mut clip_paragraphs = Vec::new();

        if start_para_idx == end_para_idx {
            // 단일 문단 내 선택
            clip_paragraphs.push(clip_selection(
                &section.paragraphs[start_para_idx],
                start,
                end,
                for_table,
                logical,
                (true, true),
            ));
        } else {
            // 다중 문단 선택
            // 첫 번째 문단: start_offset부터 끝까지
            let first_text_len = section.paragraphs[start_para_idx].text.chars().count();
            clip_paragraphs.push(clip_selection(
                &section.paragraphs[start_para_idx],
                start,
                (first_text_len, ALL_OBJECTS),
                for_table,
                logical,
                (true, false),
            ));

            // 중간 문단: 전체 복사
            for i in (start_para_idx + 1)..end_para_idx {
                clip_paragraphs.push(section.paragraphs[i].clone());
            }

            // 마지막 문단: 처음부터 end_offset까지
            clip_paragraphs.push(clip_selection(
                &section.paragraphs[end_para_idx],
                (0, 0),
                end,
                for_table,
                logical,
                (false, true),
            ));
        }

        // 떠 있는 개체뿐인 끝 문단까지 오려도 양 끝 문단의 머리말·꼬리말은 원래 구역에 남는다.
        // 두 벌이 되지 않게 양 끝의 정의만 뺀다. 중간 문단은 통째로 옮긴다.
        if end == (0, ALL_OBJECTS)
            && logical_paragraph_length(&section.paragraphs[end_para_idx]) == 0
        {
            for (index, para) in clip_paragraphs.iter_mut().enumerate() {
                if index != 0 && index != end_para_idx - start_para_idx {
                    continue;
                }
                strip_header_footer_definitions(para);
            }
        }
        Ok(self.store_clipboard(clip_paragraphs, for_table))
    }

    /// 붙일 조각. 복사한 글의 변경 기록이 문서에 아직 있으면 지운 글과 기록을 빼고 보이는 글만 붙인다. 함께 붙이면
    /// 기록 하나가 두 곳을 덮어, 거절할 때 지운 글이 붙인 자리에도 살아난다. 원본을 잘라 내 기록이 이 조각에만
    /// 남았으면 그대로 옮긴다.
    pub(super) fn clipboard_fragment(&mut self) -> Result<Option<Vec<Paragraph>>, HwpError> {
        let mut paragraphs = self.clipboard_copy()?;
        if let Some(paragraphs) = &mut paragraphs {
            crate::model::table_row_grid::drop_rows_in(paragraphs);
        }
        Ok(paragraphs)
    }

    /// `clipboard_fragment`에서 복사한 셀 블록의 행을 그대로 둔 것. 블록의 행마다 셀을 덮어 쓰는 셀 붙이기가 쓴다.
    pub(super) fn clipboard_copy(&mut self) -> Result<Option<Vec<Paragraph>>, HwpError> {
        let clip = (self.clipboard.as_ref()).filter(|clip| !clip.paragraphs.is_empty());
        let Some(clip) = clip else {
            return Ok(None);
        };
        let mut paragraphs = clip.paragraphs.clone();
        let moves = clip.moves_history;
        let resources = clip.resources.clone();
        super::tracked_review::drop_copied_history(&mut self.document, &mut paragraphs, moves);
        self.bring_back_resources(resources.as_deref(), paragraphs)
            .map(Some)
    }

    pub(super) fn store_clipboard(
        &mut self,
        mut clip_paragraphs: Vec<Paragraph>,
        moves_history: bool,
    ) -> String {
        // 구조적 컨트롤(SectionDef, ColumnDef 등) 제거 — 텍스트 복사에 불필요. 한컴 12.30처럼 둘째 문단부터의
        // 다단 설정 나누기(구역 정의 없는 단 정의)는 글과 함께 옮긴다. 첫 문단의 정의는 붙일 자리의 것을 쓴다.
        for (index, para) in clip_paragraphs.iter_mut().enumerate() {
            if index > 0 && opens_column_zone(para) {
                continue;
            }
            strip_structural_controls_for_text_clipboard(para);
        }
        drop_unopened_field_ends(&mut clip_paragraphs);

        // 플레인 텍스트 추출
        let plain_text: String = clip_paragraphs
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");

        let escaped = super::super::helpers::json_escape(&plain_text);

        self.clipboard = Some(ClipboardData {
            paragraphs: clip_paragraphs,
            plain_text: plain_text.clone(),
            copied_table_text_reflowed: false,
            from_other_document: false,
            moves_history,
            resources: None,
        });

        super::super::helpers::json_ok_with(&format!("\"text\":\"{}\"", escaped))
    }

    /// 표 셀 내부 선택 영역을 내부 클립보드에 복사한다.
    pub fn copy_selection_in_cell_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
        cell_idx: usize,
        start_cell_para_idx: usize,
        start_char_offset: usize,
        end_cell_para_idx: usize,
        end_char_offset: usize,
    ) -> Result<String, HwpError> {
        // 셀 문단 리스트 접근
        let cell_paragraphs = {
            let section =
                self.document.sections.get(section_idx).ok_or_else(|| {
                    HwpError::RenderError(format!("구역 {} 범위 초과", section_idx))
                })?;
            let para = section.paragraphs.get(parent_para_idx).ok_or_else(|| {
                HwpError::RenderError(format!("문단 {} 범위 초과", parent_para_idx))
            })?;
            let table = match para.controls.get(control_idx) {
                Some(Control::Table(t)) => t,
                _ => return Err(HwpError::RenderError("표가 아님".to_string())),
            };
            let cell = table
                .cells
                .get(cell_idx)
                .ok_or_else(|| HwpError::RenderError(format!("셀 {} 범위 초과", cell_idx)))?;
            &cell.paragraphs
        };

        if start_cell_para_idx >= cell_paragraphs.len()
            || end_cell_para_idx >= cell_paragraphs.len()
        {
            return Err(HwpError::RenderError(
                "셀 문단 인덱스 범위 초과".to_string(),
            ));
        }

        let mut clip_paragraphs = Vec::new();

        if start_cell_para_idx == end_cell_para_idx {
            clip_paragraphs.push(clip_paragraph_text_range_for_clipboard(
                &cell_paragraphs[start_cell_para_idx],
                start_char_offset,
                end_char_offset,
            ));
        } else {
            let first_text_len = cell_paragraphs[start_cell_para_idx].text.chars().count();
            clip_paragraphs.push(clip_paragraph_text_range_for_clipboard(
                &cell_paragraphs[start_cell_para_idx],
                start_char_offset,
                first_text_len,
            ));

            for i in (start_cell_para_idx + 1)..end_cell_para_idx {
                clip_paragraphs.push(cell_paragraphs[i].clone());
            }

            clip_paragraphs.push(clip_paragraph_text_range_for_clipboard(
                &cell_paragraphs[end_cell_para_idx],
                0,
                end_char_offset,
            ));
        }

        for para in &mut clip_paragraphs {
            strip_structural_controls_for_text_clipboard(para);
        }
        drop_unopened_field_ends(&mut clip_paragraphs);

        let plain_text: String = clip_paragraphs
            .iter()
            .map(|p| p.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");

        let escaped = super::super::helpers::json_escape(&plain_text);

        self.clipboard = Some(ClipboardData {
            paragraphs: clip_paragraphs,
            plain_text: plain_text.clone(),
            copied_table_text_reflowed: false,
            from_other_document: false,
            moves_history: false,
            resources: None,
        });

        Ok(super::super::helpers::json_ok_with(&format!(
            "\"text\":\"{}\"",
            escaped
        )))
    }

    /// 전체 cellPath가 가리키는 중첩 셀의 선택 영역을 내부 클립보드에 복사한다(#4272).
    pub fn copy_selection_in_cell_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        start_cell_para_idx: usize,
        start_char_offset: usize,
        end_cell_para_idx: usize,
        end_char_offset: usize,
    ) -> Result<String, HwpError> {
        if path.is_empty() {
            return Err(HwpError::RenderError("경로가 비어있습니다".to_string()));
        }
        if start_cell_para_idx > end_cell_para_idx {
            return Err(HwpError::RenderError(
                "시작 위치가 끝 위치보다 뒤에 있음".to_string(),
            ));
        }

        let mut clip_paragraphs = Vec::new();
        for cell_para_idx in start_cell_para_idx..=end_cell_para_idx {
            let mut para_path = path.to_vec();
            para_path.last_mut().unwrap().2 = cell_para_idx;
            let para = self.resolve_paragraph_by_path(section_idx, parent_para_idx, &para_path)?;
            let start = if cell_para_idx == start_cell_para_idx {
                start_char_offset
            } else {
                0
            };
            let end = if cell_para_idx == end_cell_para_idx {
                end_char_offset
            } else {
                para.text.chars().count()
            };
            clip_paragraphs.push(clip_paragraph_text_range_for_clipboard(para, start, end));
        }

        for para in &mut clip_paragraphs {
            strip_structural_controls_for_text_clipboard(para);
        }
        drop_unopened_field_ends(&mut clip_paragraphs);
        let plain_text = clip_paragraphs
            .iter()
            .map(|para| para.text.as_str())
            .collect::<Vec<_>>()
            .join("\n");
        let escaped = super::super::helpers::json_escape(&plain_text);
        self.clipboard = Some(ClipboardData {
            paragraphs: clip_paragraphs,
            plain_text,
            copied_table_text_reflowed: false,
            from_other_document: false,
            moves_history: false,
            resources: None,
        });

        Ok(super::super::helpers::json_ok_with(&format!(
            "\"text\":\"{}\"",
            escaped
        )))
    }

    /// cellPath가 가리키는 셀의 논리 캐럿(글자와 글자처럼 취급한 개체가 한 칸씩) 범위를 내부
    /// 클립보드에 복사한다. 수식처럼 글자 자리를 같이 쓰는 개체의 앞뒤를 가른다: 개체 바로 뒤에서
    /// 시작한 선택은 그 개체를 담지 않고, 바로 앞에서 끝난 선택도 담지 않는다(한/글 12.30 셀과 같다).
    pub fn copy_selection_in_cell_by_path_logical_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        start_cell_para_idx: usize,
        start_logical: usize,
        end_cell_para_idx: usize,
        end_logical: usize,
    ) -> Result<String, HwpError> {
        if path.is_empty() {
            return Err(HwpError::RenderError("경로가 비어있습니다".to_string()));
        }
        if start_cell_para_idx > end_cell_para_idx
            || (start_cell_para_idx == end_cell_para_idx && start_logical > end_logical)
        {
            return Err(HwpError::RenderError(
                "복사할 논리 범위가 올바르지 않습니다".into(),
            ));
        }
        let mut clip_paragraphs = Vec::new();
        for cell_para_idx in start_cell_para_idx..=end_cell_para_idx {
            let mut para_path = path.to_vec();
            para_path.last_mut().unwrap().2 = cell_para_idx;
            let para = self.resolve_paragraph_by_path(section_idx, parent_para_idx, &para_path)?;
            let length = logical_paragraph_length(para);
            let from = if cell_para_idx == start_cell_para_idx {
                start_logical
            } else {
                0
            };
            let to = if cell_para_idx == end_cell_para_idx {
                end_logical
            } else {
                length
            };
            if from > length || to > length {
                return Err(HwpError::RenderError(
                    "복사할 논리 범위가 올바르지 않습니다".into(),
                ));
            }
            // 본문·셀 지우기와 같은 경계라 오리기가 지우기와 다른 개체를 담지 않는다. 범위가 다음
            // 문단으로 이어지면 이 문단 끝 개체까지 담고, 앞 문단에서 이어 온 범위는 이 문단 처음
            // 개체부터 담는다. 다음 문단이 없으면 영역의 마지막 문단이다.
            let mut next_path = para_path.clone();
            next_path.last_mut().unwrap().2 = cell_para_idx + 1;
            let last = self
                .resolve_paragraph_by_path(section_idx, parent_para_idx, &next_path)
                .is_err();
            let start = if cell_para_idx == start_cell_para_idx {
                logical_boundary(para, from, last)
            } else {
                (0, 0)
            };
            let end = if cell_para_idx == end_cell_para_idx {
                logical_boundary(para, to, last)
            } else {
                (para.text.chars().count(), ALL_OBJECTS)
            };
            clip_paragraphs.push(clip_paragraph_caret_range_for_clipboard(
                para,
                start,
                end,
                (
                    cell_para_idx == start_cell_para_idx,
                    cell_para_idx == end_cell_para_idx,
                ),
            ));
        }
        Ok(self.store_clipboard(clip_paragraphs, false))
    }

    /// 컨트롤 객체(표, 이미지, 도형)를 내부 클립보드에 복사한다.
    pub fn copy_control_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        cell_path: &[(usize, usize, usize)],
        control_idx: usize,
    ) -> Result<String, HwpError> {
        let copied_table_text_reflowed = cell_path.is_empty()
            && self.table_text_reflowed_path_exists(section_idx, para_idx, control_idx);
        let (clip_para, plain_text) =
            self.control_fragment(section_idx, para_idx, cell_path, control_idx)?;
        self.set_control_clipboard(clip_para, plain_text.clone(), copied_table_text_reflowed);
        Ok(super::super::helpers::json_ok_with(&format!(
            "\"text\":\"{}\"",
            plain_text
        )))
    }

    /// 각 개체를 한 문단씩 담되, 한 개라도 복사할 수 없으면 기존 클립보드를 그대로 둔다.
    pub fn copy_controls_native(
        &mut self,
        section_idx: usize,
        targets: &[(usize, usize)],
    ) -> Result<String, HwpError> {
        if targets.len() < 2 || targets.windows(2).any(|pair| pair[0] >= pair[1]) {
            return Err(HwpError::RenderError(
                "개체를 문서 순서로 지정해야 합니다".into(),
            ));
        }
        let mut paragraphs = Vec::with_capacity(targets.len());
        let mut labels = Vec::with_capacity(targets.len());
        for &(para, ci) in targets {
            let (clip, label) = self.control_fragment(section_idx, para, &[], ci)?;
            if !Self::is_floating_fragment(&clip) {
                return Err(HwpError::refusal(
                    "본문에 떠 있는 그림이나 도형을 골라 주세요",
                ));
            }
            paragraphs.push(clip);
            labels.push(label);
        }
        let text = labels.join(" ");
        self.clipboard = Some(ClipboardData {
            paragraphs,
            plain_text: text.clone(),
            copied_table_text_reflowed: false,
            from_other_document: false,
            moves_history: false,
            resources: None,
        });
        self.paste_cascade_count = 0;
        Ok(serde_json::json!({"ok":true,"text":text}).to_string())
    }

    fn is_floating_fragment(para: &Paragraph) -> bool {
        para.text.is_empty()
            && match para.controls.as_slice() {
                [Control::Picture(pic)] => !pic.common.treat_as_char && !pic.is_locked(),
                [Control::Shape(shape)] => !shape.common().treat_as_char && !shape.common().locked,
                _ => false,
            }
    }

    fn control_fragment(
        &self,
        section_idx: usize,
        para_idx: usize,
        cell_path: &[(usize, usize, usize)],
        control_idx: usize,
    ) -> Result<(Paragraph, String), HwpError> {
        // [Task #1161] cell_path 가 비면 본문, 아니면 셀/글상자 안 문단.
        let para = self.resolve_control_para(section_idx, para_idx, cell_path)?;
        let control = para
            .controls
            .get(control_idx)
            .ok_or_else(|| HwpError::RenderError(format!("컨트롤 {} 범위 초과", control_idx)))?;

        let clip_para = Self::control_clip_paragraph(para, control_idx, control.clone());
        let plain_text = match control {
            Control::Table(_) => "[표]".to_string(),
            Control::Picture(_) => "[그림]".to_string(),
            Control::Shape(_) => "[도형]".to_string(),
            _ => "[컨트롤]".to_string(),
        };
        Ok((clip_para, plain_text))
    }

    /// Copy selected cells from a top-level or nested table into the normal clipboard.
    pub fn copy_table_cell_range_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        cell_path: &[(usize, usize, usize)],
        range: [u16; 4],
    ) -> Result<String, HwpError> {
        let [start_row, start_col, end_row, end_col] = range;
        let (&(control_idx, _, _), owner_path) = cell_path
            .split_last()
            .ok_or_else(|| HwpError::RenderError("표 경로가 비어 있습니다".to_string()))?;
        let source = self.resolve_table_by_path(section_idx, para_idx, cell_path)?;
        let table = source
            .copy_cell_range(start_row, start_col, end_row, end_col)
            .map_err(HwpError::RenderError)?;
        let mut rows = Vec::with_capacity(table.row_count as usize);
        for row in 0..table.row_count {
            let mut columns = Vec::with_capacity(table.col_count as usize);
            for col in 0..table.col_count {
                let cell = table
                    .cell_index_at(row, col)
                    .and_then(|index| table.cells.get(index));
                columns.push(
                    cell.filter(|cell| cell.row == row && cell.col == col)
                        .map(|cell| {
                            cell.paragraphs
                                .iter()
                                .map(|p| p.text.as_str())
                                .collect::<Vec<_>>()
                                .join("\n")
                        })
                        .unwrap_or_default(),
                );
            }
            rows.push(columns.join("\t"));
        }
        let plain_text = rows.join("\n");
        let para = self.resolve_control_para(section_idx, para_idx, owner_path)?;
        let clip_para =
            Self::control_clip_paragraph(para, control_idx, Control::Table(Box::new(table)));
        let copied_table_text_reflowed = owner_path.is_empty()
            && self.table_text_reflowed_path_exists(section_idx, para_idx, control_idx);
        self.set_control_clipboard(clip_para, plain_text, copied_table_text_reflowed);
        Ok("{\"ok\":true}".to_string())
    }

    fn control_clip_paragraph(para: &Paragraph, control_idx: usize, control: Control) -> Paragraph {
        // 컨트롤을 포함하는 단일 문단 생성
        // text는 비워둠 (serialize_para_text가 controls에서 확장 제어문자를 생성)
        // control_mask: 1 << ctrl_char_code (Table/Shape=0x000B→bit11=0x800 등)
        let ctrl_char_code = match &control {
            Control::Table(_) | Control::Shape(_) | Control::Picture(_) => 0x000Bu16,
            Control::SectionDef(_) | Control::ColumnDef(_) => 0x0002u16,
            Control::Footnote(_) | Control::Endnote(_) => 0x0011u16,
            Control::Header(_) | Control::Footer(_) => 0x0010u16,
            Control::AutoNumber(_) | Control::NewNumber(_) => 0x0012u16,
            _ => 0x000Bu16,
        };
        // 컨트롤 치수에 맞는 line_segs 생성 (insert_picture_native 패턴)
        let ctrl_line_seg = {
            let ctrl_height = match &control {
                Control::Picture(pic) => pic.common.height as i32,
                Control::Shape(shape) => shape.common().height as i32,
                _ => 0,
            };
            if ctrl_height > 0 {
                LineSeg {
                    text_start: 0,
                    line_height: ctrl_height,
                    text_height: ctrl_height,
                    baseline_distance: (ctrl_height * 850) / 1000,
                    line_spacing: 600,
                    tag: LineSeg::TAG_SINGLE_SEGMENT_LINE,
                    ..Default::default()
                }
            } else {
                LineSeg {
                    text_start: 0,
                    line_height: 400,
                    text_height: 400,
                    baseline_distance: 320,
                    tag: LineSeg::TAG_SINGLE_SEGMENT_LINE,
                    ..Default::default()
                }
            }
        };

        Paragraph {
            text: String::new(),
            char_count: 9, // 확장 제어문자(8 code units) + 문단끝(1)
            control_mask: 1u32 << ctrl_char_code,
            char_offsets: vec![],
            char_shapes: vec![crate::model::paragraph::CharShapeRef {
                start_pos: 0,
                // 원본 문단 첫 글자가 아니라 컨트롤 앵커 위치의 글자모양을 복사한다.
                char_shape_id: para
                    .char_shape_id_at(
                        para.control_edit_positions()
                            .get(control_idx)
                            .copied()
                            .unwrap_or(0),
                    )
                    .unwrap_or(0),
            }],
            line_segs: vec![ctrl_line_seg],
            para_shape_id: para.para_shape_id,
            style_id: para.style_id,
            controls: vec![control],
            ctrl_data_records: vec![para.ctrl_data_records.get(control_idx).cloned().flatten()],
            has_para_text: true,
            ..Default::default()
        }
    }

    fn set_control_clipboard(
        &mut self,
        clip_para: Paragraph,
        plain_text: String,
        copied_table_text_reflowed: bool,
    ) {
        self.clipboard = Some(ClipboardData {
            paragraphs: vec![clip_para],
            plain_text,
            copied_table_text_reflowed,
            from_other_document: false,
            moves_history: false,
            resources: None,
        });
        // [Task #1161] 새 컨트롤 복사 → cascade 리셋(다음 첫 붙여넣기부터 누적 시작).
        self.paste_cascade_count = 0;
    }

    /// 캡션 없는 개체도 순번을 차지한다. 원본의 저장 번호는 두고 뒤 구역까지 표시 번호만 다시 매긴다.
    /// 본문 독립 번호는 조판할 때 글자로 바뀐다. 호출자가 통째로 다시 짤 구역을 빼고
    /// 표시가 바뀐 문단만 갱신해, 표가 자란 문단의 저장 줄을 맞출 표시를 유지한다.
    pub(super) fn refresh_object_numbers(&mut self, rebuilding: Option<usize>) {
        let mut changed = Vec::new();
        crate::parser::assign_object_numbers_with_changes(&mut self.document, |section, para| {
            if Some(section) != rebuilding {
                changed.push((section, para));
            }
        });
        for (section, para) in changed {
            self.recompose_paragraph(section, para);
        }
    }

    pub(super) fn recompose_after_object_change(&mut self, section_idx: usize) {
        self.refresh_object_numbers(Some(section_idx));
        self.recompose_section(section_idx);
    }

    /// 내부 클립보드의 내용을 캐럿 위치에 붙여넣는다 (본문 문단).
    pub fn paste_internal_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        char_offset: usize,
    ) -> Result<String, HwpError> {
        self.paste_internal_at_caret_native(section_idx, para_idx, char_offset, None)
    }

    /// 순수 서식 글 조각은 본문 논리 캐럿과 일반 입력의 필드 소속을 따른다.
    pub fn paste_internal_text_logical_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        logical_offset: usize,
    ) -> Result<String, HwpError> {
        if !self.clipboard_is_single_text_native() {
            return Ok("{\"ok\":false,\"error\":\"not a single text fragment\"}".into());
        }
        let para = self
            .document
            .sections
            .get(section_idx)
            .and_then(|section| section.paragraphs.get(para_idx))
            .ok_or_else(|| HwpError::RenderError("붙일 본문 위치를 확인해 주세요".into()))?;
        if logical_offset > logical_paragraph_length(para) {
            return Err(HwpError::RenderError(
                "붙일 캐럿 위치를 확인해 주세요".into(),
            ));
        }
        self.paste_internal_at_caret_native(
            section_idx,
            para_idx,
            logical_offset,
            Some(logical_offset),
        )
    }

    /// 내부 클립보드를 본문 논리 캐럿(`insertTextLogical` 과 같은 축)에 붙인다.
    ///
    /// `paste_internal_native` 는 컨트롤 없는 한 문단 조각만 글자 자리로 받고, 여러 문단·개체 조각은
    /// 문단 나누기 자리(논리 축)로 받는다. 각주·글자처럼 취급한 개체 뒤에서는 두 축이 달라, 이 API는
    /// 어느 조각이든 논리 캐럿으로 받는다. 반환 `charOffset` 은 `paste_internal_native` 와 같은 글자 자리다.
    pub fn paste_internal_logical_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        logical_offset: usize,
    ) -> Result<String, HwpError> {
        let para = self
            .document
            .sections
            .get(section_idx)
            .and_then(|section| section.paragraphs.get(para_idx))
            .ok_or_else(|| HwpError::RenderError("붙일 본문 위치를 확인해 주세요".into()))?;
        if logical_offset > logical_paragraph_length(para) {
            return Err(HwpError::RenderError(
                "붙일 캐럿 위치를 확인해 주세요".into(),
            ));
        }
        self.paste_internal_at_caret_native(
            section_idx,
            para_idx,
            logical_offset,
            Some(logical_offset),
        )
    }

    /// `logical`이 없으면 `char_offset`은 `paste_internal_native`가 받는 자리다.
    fn paste_internal_at_caret_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        char_offset: usize,
        logical: Option<usize>,
    ) -> Result<String, HwpError> {
        let Some(mut clip_paras) = self.clipboard_fragment()? else {
            return Ok("{\"ok\":false,\"error\":\"clipboard empty\"}".to_string());
        };
        // 인덱스 검증
        if section_idx >= self.document.sections.len() {
            return Err(HwpError::RenderError(format!(
                "구역 {} 범위 초과",
                section_idx
            )));
        }
        if para_idx >= self.document.sections[section_idx].paragraphs.len() {
            return Err(HwpError::RenderError(format!(
                "문단 {} 범위 초과",
                para_idx
            )));
        }

        // 아래에서 머리말이 빠져 글만 남아도 받은 자리는 담긴 조각의 축 그대로다.
        let logical = logical.or_else(|| {
            (clip_paras.len() > 1 || !clip_paras[0].controls.is_empty()).then_some(char_offset)
        });
        if !self.paste_keeps_header_footer {
            drop_repeated_header_footers(
                &self.document.sections[section_idx],
                para_idx,
                &mut clip_paras,
            );
        }
        super::clone_identity::reidentify_clipboard(&self.document, &mut clip_paras)?;
        // Reidentify prunes memo fragments; report what actually remains.
        let contains_field = clipboard_paragraphs_contain_field(&clip_paras);
        self.document.sections[section_idx].raw_stream = None;

        let clip_count = clip_paras.len();

        if clip_count == 1 && clip_paras[0].controls.is_empty() {
            // 단일 문단 텍스트 붙여넣기 (컨트롤 없음)
            let clip_text = clip_paras[0].text.clone();
            let clip_char_shapes = clip_paras[0].char_shapes.clone();
            let clip_char_offsets = clip_paras[0].char_offsets.clone();
            let new_chars = clip_text.chars().count();

            // 텍스트 삽입
            let target = &self.document.sections[section_idx].paragraphs[para_idx];
            let char_offset =
                logical.map_or(char_offset, |at| logical_to_text_offset(target, at).0);
            let caret_base = super::text_editing::insertion_caret_base(target, char_offset);
            let inserted_at = char_offset.min(target.text.chars().count());
            super::text_editing::insert_body_text_with_field_affinity(
                &mut self.document.sections[section_idx].paragraphs[para_idx],
                self.active_field.as_ref(),
                self.exited_field.as_ref(),
                section_idx,
                para_idx,
                char_offset,
                logical,
                &clip_paras[0],
            );

            // 클립보드의 글자 모양 적용
            self.apply_clipboard_char_shapes(
                section_idx,
                para_idx,
                inserted_at,
                &clip_char_shapes,
                &clip_char_offsets,
                new_chars,
            );

            // [Task #2299] 리셋 판별용 — reflow 이전 저장 흐름 end 캡처.
            let stored_end_for_reset = crate::renderer::composer::paragraph_flow_end(
                &self.document.sections[section_idx].paragraphs[para_idx],
            );
            self.reflow_paragraph(section_idx, para_idx);
            // [Task #2299] 붙여넣기로 문단 높이가 변했으므로 하류 vpos 를 재연결한다.
            // 생략하면 후속 문단 first < 커진 end 세임이 저장돼 이후 편집의 리셋
            // 보존이 이를 단/쪽 경계로 오인한다.
            let doc_hwp3_layout = self.document.layout_profile().hwp3_layout();
            crate::renderer::composer::recalculate_section_vpos(
                &mut self.document.sections[section_idx].paragraphs,
                para_idx,
                None,
                stored_end_for_reset,
                &self.styles,
                self.dpi,
                doc_hwp3_layout,
            );
            self.recompose_paragraph(section_idx, para_idx);
            self.paginate_if_needed();

            let new_offset = caret_base + new_chars;
            self.event_log.push(DocumentEvent::ContentPasted {
                section: section_idx,
                para: para_idx,
            });
            return Ok(super::super::helpers::json_ok_with(&format!(
                "\"paraIdx\":{},\"charOffset\":{},\"containsField\":{}",
                para_idx, new_offset, contains_field
            )));
        }

        // 다중 문단 또는 컨트롤 포함 붙여넣기
        // 나누는 자리를 품은 필드. 한 문단 조각은 다시 합친 뒤 붙인 내용까지 품게 한다.
        let host = &self.document.sections[section_idx].paragraphs[para_idx];
        let split_text = logical_to_text_offset(host, char_offset).0;
        let spanning: Vec<(usize, usize, usize)> = host
            .field_ranges
            .iter()
            .filter(|fr| fr.start_char_idx < split_text && split_text < fr.end_char_idx)
            .map(|fr| {
                let before = (fr.end_pos - host.gap_start(fr.end_char_idx)) / 8;
                (
                    fr.control_idx,
                    fr.end_char_idx - split_text,
                    before as usize,
                )
            })
            .collect();
        // 문단 나눔까지 가져오면 처음에 붙인 기존 본문은 끝 문단으로, 중간에 붙인 본문은 첫 문단으로 이어진다.
        let move_tail = clip_count > 1 && char_offset == 0;
        let keep_first = super::clone_identity::join_clipboard_outline(
            &self.document,
            host,
            &mut clip_paras,
            move_tail,
        )?;
        // 1. 현재 문단을 캐럿 위치에서 분할. 그 자리에 걸린 떠 있는 개체는 친 글처럼 앞 문단에 남는다.
        let right_half = self.document.sections[section_idx].paragraphs[para_idx]
            .split_after_floats(char_offset);

        // 첫 문단에 합쳐질 개요의 번호와 모양을 유지한다.
        let host = &mut self.document.sections[section_idx].paragraphs[para_idx];
        let inline = self
            .clipboard
            .as_ref()
            .is_some_and(|clip| clip.from_other_document)
            && clip_paras[0]
                .controls
                .iter()
                .any(Control::is_treat_as_char_object);
        let first = &clip_paras[0];
        if keep_first {
            host.para_shape_id = first.para_shape_id;
            host.style_id = first.style_id;
            let id = crate::document_core::hyperlink::paragraph_instance_id(first);
            if crate::document_core::hyperlink::paragraph_instance_id(host) != id {
                crate::document_core::hyperlink::set_paragraph_instance_id(host, id);
            }
        } else if inline
            && host.text.is_empty()
            && right_half.text.is_empty()
            && right_half.controls.is_empty()
            && host
                .controls
                .iter()
                .all(|control| matches!(control, Control::SectionDef(_) | Control::ColumnDef(_)))
        {
            host.para_shape_id = first.para_shape_id;
        }

        // 2. 왼쪽 절반에 첫 번째 클립보드 문단 병합
        self.document.sections[section_idx].paragraphs[para_idx].merge_from(&clip_paras[0]);

        // 3. 나머지 클립보드 문단 삽입
        let mut insert_idx = para_idx + 1;
        for i in 1..clip_count {
            self.document.sections[section_idx]
                .paragraphs
                .insert(insert_idx, clip_paras[i].clone());
            insert_idx += 1;
        }

        // 4. 마지막 삽입된 문단에 오른쪽 절반 병합
        let last_para_idx = insert_idx - 1;
        let merge_point =
            self.document.sections[section_idx].paragraphs[last_para_idx].merge_from(&right_half);
        if clip_count == 1 && !spanning.is_empty() {
            // 나누기가 앞 문단 끝에서 닫은 필드를 원래 끝(오른쪽 조각 안)까지 다시 늘린다.
            let para = &mut self.document.sections[section_idx].paragraphs[para_idx];
            for (control, tail, before) in spanning {
                para.move_field_end(control, merge_point + tail, before);
            }
        }

        // 5. 영향받는 모든 문단 리플로우
        for i in para_idx..=last_para_idx {
            self.reflow_paragraph(section_idx, i);
        }

        // [Task #2299] 삽입 문단들의 vpos 를 흐름에 연결한다. 클립보드 클론의
        // 원본 좌표/placeholder 를 방치하면 이후 편집의 vpos 재계산이 이를 저장
        // 단/쪽 리셋으로 오인해 영구 고착시킨다 — 신규 구간은 리셋 보존에서 제외.
        let doc_hwp3_layout = self.document.layout_profile().hwp3_layout();
        crate::renderer::composer::recalculate_section_vpos(
            &mut self.document.sections[section_idx].paragraphs,
            para_idx,
            Some(para_idx + 1..last_para_idx + 1),
            None,
            &self.styles,
            self.dpi,
            doc_hwp3_layout,
        );

        // 6. 개체 번호가 바뀌지 않으면 붙인 문단만 다시 조판한다.
        let numbers = pasted_numbers(&mut clip_paras);
        if numbers.objects {
            self.recompose_after_object_change(section_idx);
        } else {
            self.recompose_paragraph(section_idx, para_idx);
            for i in para_idx + 1..=last_para_idx {
                self.insert_composed_paragraph(section_idx, i);
            }
        }
        self.paginate_if_needed();
        // 붙인 각주·미주는 한/글처럼 문서 차례로 번호를 다시 매긴다.
        if numbers.footnotes || numbers.endnotes {
            self.renumber_notes_after_edit(section_idx);
        }

        self.event_log.push(DocumentEvent::ContentPasted {
            section: section_idx,
            para: para_idx,
        });
        Ok(super::super::helpers::json_ok_with(&format!(
            "\"paraIdx\":{},\"charOffset\":{},\"containsField\":{}",
            last_para_idx, merge_point, contains_field
        )))
    }

    /// 칸·글상자 안 떠 있는 개체를 고른 채 붙일 때 켠다. 켜 두는 동안 칸 붙이기는 그 자리 앵커 앞에 붙인다
    /// (한컴 12.30). 붙이기가 끝나면 끈다.
    pub fn set_paste_before_object(&mut self, on: bool) {
        self.paste_before_object = on;
    }

    /// 문서를 표 칸·글상자에 끼워 넣을 때 켠다. 켜 두는 동안 칸 붙이기가 붙이는 문단의 머리말·꼬리말을
    /// 그대로 넣는다(한컴 12.30은 끼운 문서의 머리말·꼬리말을 칸에 두고 쪽에 그린다). 끝나면 끈다.
    pub fn set_paste_keeps_header_footer(&mut self, on: bool) {
        self.paste_keeps_header_footer = on;
    }

    pub(super) fn paste_paragraphs_into_cell_paragraphs(
        cell_paras: &mut Vec<Paragraph>,
        cell_para_idx: usize,
        caret: CellCaret,
        clip_paras: &[Paragraph],
        before_object: bool,
    ) -> Result<(usize, usize), HwpError> {
        if cell_para_idx >= cell_paras.len() {
            return Err(HwpError::RenderError(format!(
                "셀 문단 {} 범위 초과",
                cell_para_idx
            )));
        }

        let clip_count = clip_paras.len();
        // 고른 떠 있는 개체 앞에 붙일 때는 아래 나누어 잇기로 간다. 나누기는 그 자리 앵커를 뒤 조각에 두므로
        // 붙인 글이 앵커 앞에 온다. 글만 넣는 길은 그 자리에 친 글처럼 앵커 뒤에 넣는다.
        if clip_count == 1 && clip_paras[0].controls.is_empty() && !before_object {
            let clip_text = clip_paras[0].text.clone();
            let new_chars = clip_text.chars().count();
            let old_len = cell_paras[cell_para_idx].text.chars().count();
            let end = super::super::helpers::navigable_text_len(&cell_paras[cell_para_idx]);
            // 글자 자리도 논리 자리처럼 친 글과 같은 누름틀 규칙으로 넣는다. 빈 누름틀 끝 슬롯
            // 뒤에 날 글을 넣으면 범위만 그 글을 덮어 뒤 개체가 누름틀 시작 자리로 읽힌다.
            let (char_offset, logical) = match caret {
                CellCaret::Text(offset) => (offset, None),
                CellCaret::Logical(logical) => {
                    // 개체 바로 뒤 논리 자리면 그 개체 뒤에 넣는다.
                    let (offset, _) = caret_text_offset(&cell_paras[cell_para_idx], logical)?;
                    (offset, Some(logical))
                }
            };
            super::text_editing::insert_body_text_with_field_affinity(
                &mut cell_paras[cell_para_idx],
                None,
                None,
                0,
                0,
                char_offset,
                logical,
                &clip_paras[0],
            );

            let clip_char_shapes = clip_paras[0].char_shapes.clone();
            let clip_char_offsets = clip_paras[0].char_offsets.clone();
            Self::apply_clipboard_char_shapes_to_para(
                &mut cell_paras[cell_para_idx],
                char_offset.min(old_len),
                &clip_char_shapes,
                &clip_char_offsets,
                new_chars,
            );

            return Ok((cell_para_idx, char_offset.min(end) + new_chars));
        }

        let split_offset = caret.split_offset(&cell_paras[cell_para_idx])?;
        // 그 자리에 걸린 떠 있는 개체는 친 글처럼 앞 문단에 남는다. 고른 개체 앞에 붙일 때만 뒤 조각에 둔다.
        let right_half = if before_object {
            cell_paras[cell_para_idx].split_at(split_offset)
        } else {
            cell_paras[cell_para_idx].split_after_floats(split_offset)
        };
        cell_paras[cell_para_idx].merge_from(&clip_paras[0]);

        let mut insert_idx = cell_para_idx + 1;
        for clip_para in clip_paras.iter().skip(1) {
            cell_paras.insert(insert_idx, clip_para.clone());
            insert_idx += 1;
        }

        let last_para_idx = insert_idx - 1;
        let merge_point = cell_paras[last_para_idx].merge_from(&right_half);
        Ok((last_para_idx, merge_point))
    }

    // 본문에서 글과 같은 자리에 붙은 머리말·꼬리말 정의는 보통 붙이기로 셀·글상자·주석 안에
    // 들이지 않는다. 본문에 다시 붙일 수 있도록 클립보드는 두고 사본만 손질한다.
    // 문서 끼워 넣기(`paste_keeps_header_footer`)는 한컴 12.30처럼 그대로 넣는다.
    fn prepare_nested_paste(
        &self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        paragraphs: &mut [Paragraph],
    ) -> Result<(), HwpError> {
        for para in paragraphs.iter_mut() {
            if !self.paste_keeps_header_footer {
                strip_header_footer_definitions(para);
            }
            // 표 칸·글상자는 단을 나누지 않는다. 한컴 12.30은 단 정의를 적어 두기만 하지만 본문 밖에는 단 정의를
            // 두지 않는 엔진 규칙대로 빼고 글만 붙인다.
            if opens_column_zone(para) {
                strip_structural_controls_for_text_clipboard(para);
                para.column_type = crate::model::paragraph::ColumnBreakType::None;
                para.raw_break_type &= !2;
            }
        }
        self.release_border_paint_in_text(section_idx, parent_para_idx, path, paragraphs);
        super::clone_identity::reidentify_clipboard(&self.document, paragraphs)
    }

    /// 내부 클립보드의 내용을 표 셀 내부에 붙여넣는다.
    pub fn paste_internal_in_cell_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
        cell_idx: usize,
        cell_para_idx: usize,
        char_offset: usize,
    ) -> Result<String, HwpError> {
        let Some(mut clip_paras) = self.clipboard_fragment()? else {
            return Ok("{\"ok\":false,\"error\":\"clipboard empty\"}".to_string());
        };
        let path = [(control_idx, cell_idx, cell_para_idx)];
        self.prepare_nested_paste(section_idx, parent_para_idx, &path, &mut clip_paras)?;
        let contains_field = clipboard_paragraphs_contain_field(&clip_paras);

        let before_object = self.paste_before_object;
        let (last_para_idx, merge_point) = {
            let section =
                self.document.sections.get_mut(section_idx).ok_or_else(|| {
                    HwpError::RenderError(format!("구역 {} 범위 초과", section_idx))
                })?;
            let para = section.paragraphs.get_mut(parent_para_idx).ok_or_else(|| {
                HwpError::RenderError(format!("문단 {} 범위 초과", parent_para_idx))
            })?;
            let control = para.controls.get_mut(control_idx).ok_or_else(|| {
                HwpError::RenderError(format!("컨트롤 {} 범위 초과", control_idx))
            })?;
            let cell_paras = match control {
                Control::Table(t) => {
                    &mut t
                        .cells
                        .get_mut(cell_idx)
                        .ok_or_else(|| HwpError::RenderError(format!("셀 {} 범위 초과", cell_idx)))?
                        .paragraphs
                }
                // 셀 65534는 도형 캡션이다.
                Control::Shape(s) => super::super::helpers::shape_cell_paragraphs_mut(s, cell_idx)
                    .ok_or_else(|| HwpError::RenderError("글상자 없음".to_string()))?,
                Control::Picture(p) => {
                    &mut p
                        .caption
                        .as_mut()
                        .ok_or_else(|| HwpError::RenderError("캡션 없음".to_string()))?
                        .paragraphs
                }
                Control::Equation(p) => {
                    &mut p
                        .caption
                        .as_mut()
                        .ok_or_else(|| HwpError::RenderError("캡션 없음".to_string()))?
                        .paragraphs
                }
                _ => return Err(HwpError::RenderError("표/글상자/캡션이 아님".to_string())),
            };
            Self::paste_paragraphs_into_cell_paragraphs(
                cell_paras,
                cell_para_idx,
                CellCaret::Text(char_offset),
                &clip_paras,
                before_object,
            )?
        };

        for i in cell_para_idx..=last_para_idx {
            self.reflow_cell_paragraph(section_idx, parent_para_idx, control_idx, cell_idx, i);
        }
        self.restack_pasted_cell_paragraphs(
            section_idx,
            parent_para_idx,
            &[(control_idx, cell_idx, cell_para_idx)],
            last_para_idx,
        );
        self.document.sections[section_idx].raw_stream = None;
        self.finish_cell_paste(section_idx, parent_para_idx, control_idx, &mut clip_paras);

        self.event_log.push(DocumentEvent::ContentPasted {
            section: section_idx,
            para: parent_para_idx,
        });
        Ok(super::super::helpers::json_ok_with(&format!(
            "\"cellParaIdx\":{},\"charOffset\":{},\"containsField\":{}",
            last_para_idx, merge_point, contains_field
        )))
    }

    /// 붙인 문단에 남은 원문 본문의 세로 위치를 셀 안 위치로 다시 쌓는다. 남기면 배치는
    /// 그 간격을 따르고 측정은 줄 합만 써서 글이 칸 아래로 넘는다. 뒤 문단의 저장 줄은
    /// 붙이기 전 그대로 둔다. `path`의 마지막 문단이 붙이기를 시작한 문단이다.
    fn restack_pasted_cell_paragraphs(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        last_para_idx: usize,
    ) {
        let Some(&(_, _, first_para_idx)) = path.last() else {
            return;
        };
        let styles = self.styles.clone();
        let dpi = self.dpi;
        let is_hwp3_variant = self.document.layout_profile().hwp3_layout();
        let Ok(paragraphs) =
            self.get_cell_paragraphs_mut_by_path(section_idx, parent_para_idx, path)
        else {
            return;
        };
        let end = (last_para_idx + 1).min(paragraphs.len());
        super::text_editing::recalculate_cell_paragraph_vpos(
            &mut paragraphs[..end],
            first_para_idx,
            None,
            &styles,
            dpi,
            is_hwp3_variant,
        );
    }

    /// 내부 클립보드의 내용을 cellPath가 가리키는 중첩 표 셀에 붙여넣는다.
    pub fn paste_internal_in_cell_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        char_offset: usize,
    ) -> Result<String, HwpError> {
        self.paste_internal_in_cell_by_path_at(
            section_idx,
            parent_para_idx,
            path,
            CellCaret::Text(char_offset),
        )
    }

    /// 내부 클립보드를 cellPath가 가리키는 셀 문단의 논리 캐럿(`copySelectionInCellByPathLogical`과
    /// 같은 축)에 붙인다. 수식 같은 글자처럼 취급한 개체 바로 뒤 자리면 그 뒤에 붙인다.
    pub fn paste_internal_in_cell_by_path_logical_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        logical_offset: usize,
    ) -> Result<String, HwpError> {
        self.paste_internal_in_cell_by_path_at(
            section_idx,
            parent_para_idx,
            path,
            CellCaret::Logical(logical_offset),
        )
    }

    fn paste_internal_in_cell_by_path_at(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        caret: CellCaret,
    ) -> Result<String, HwpError> {
        let Some(mut clip_paras) = self.clipboard_fragment()? else {
            return Ok("{\"ok\":false,\"error\":\"clipboard empty\"}".to_string());
        };
        if path.is_empty() {
            return Err(HwpError::RenderError("경로가 비어있습니다".to_string()));
        }
        self.prepare_nested_paste(section_idx, parent_para_idx, path, &mut clip_paras)?;
        let contains_field = clipboard_paragraphs_contain_field(&clip_paras);
        if self.path_terminates_at_note(section_idx, parent_para_idx, path) {
            place_floats_in_area(&mut clip_paras, true);
        }

        let cell_para_idx = path[path.len() - 1].2;
        let before_object = self.paste_before_object;
        let (last_para_idx, merge_point) = {
            let cell_paras =
                self.get_cell_paragraphs_mut_by_path(section_idx, parent_para_idx, path)?;
            Self::paste_paragraphs_into_cell_paragraphs(
                cell_paras,
                cell_para_idx,
                caret,
                &clip_paras,
                before_object,
            )?
        };

        // [#2825] flat 형제 paste_internal_in_cell_native 는 붙여넣기 직후
        // reflow_cell_paragraph 로 셀 폭 기준 재래핑을 하지만, path 버전은 이 호출이
        // 없어 깊이 ≥2 중첩 셀에 붙여넣은 문단이 이전 line_segs 를 그대로 유지했다.
        // #2755 가 delete/split/merge by_path 에 도입한 reflow_cell_paragraph_by_path
        // 를 붙여넣기 경로에도 동일하게 적용한다.
        for i in cell_para_idx..=last_para_idx {
            self.reflow_cell_paragraph_by_path(section_idx, parent_para_idx, path, i);
        }
        self.restack_pasted_cell_paragraphs(section_idx, parent_para_idx, path, last_para_idx);

        self.document.sections[section_idx].raw_stream = None;
        self.finish_cell_paste(section_idx, parent_para_idx, path[0].0, &mut clip_paras);

        self.event_log.push(DocumentEvent::ContentPasted {
            section: section_idx,
            para: parent_para_idx,
        });
        Ok(super::super::helpers::json_ok_with(&format!(
            "\"cellParaIdx\":{},\"charOffset\":{},\"containsField\":{}",
            last_para_idx, merge_point, contains_field
        )))
    }

    fn finish_cell_paste(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
        clip_paras: &mut [Paragraph],
    ) {
        if parent_para_idx != crate::document_core::MASTER_PAGE_ROOT_PARA
            && pasted_numbers(clip_paras).objects
        {
            self.refresh_object_numbers(None);
            // 표가 커지면 본문 저장 줄도 늘려야 하므로 바뀐 문단 표시를 유지한다.
            self.recompose_cell_host(section_idx, parent_para_idx);
        } else {
            self.mark_cell_control_dirty(section_idx, parent_para_idx, control_idx);
            self.mark_section_dirty(section_idx);
        }
        self.paginate_if_needed();
    }

    /// 클립보드의 글자 모양(CharShape)을 삽입된 텍스트 범위에 적용한다.
    pub(crate) fn apply_clipboard_char_shapes(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        insert_offset: usize,
        clip_char_shapes: &[crate::model::paragraph::CharShapeRef],
        clip_char_offsets: &[u32],
        inserted_chars: usize,
    ) {
        Self::apply_clipboard_char_shapes_to_para(
            &mut self.document.sections[section_idx].paragraphs[para_idx],
            insert_offset,
            clip_char_shapes,
            clip_char_offsets,
            inserted_chars,
        );
    }

    /// 클립보드의 글자 모양을 특정 문단에 적용한다 (정적 메서드).
    pub(crate) fn apply_clipboard_char_shapes_to_para(
        para: &mut Paragraph,
        insert_offset: usize,
        clip_char_shapes: &[crate::model::paragraph::CharShapeRef],
        clip_char_offsets: &[u32],
        inserted_chars: usize,
    ) {
        if clip_char_shapes.is_empty() {
            return;
        }

        for i in 0..clip_char_shapes.len() {
            let cs = &clip_char_shapes[i];

            // UTF-16 위치를 char 인덱스로 변환
            let start_char_idx = clip_char_offsets
                .iter()
                .position(|&off| off >= cs.start_pos)
                .unwrap_or(0);

            let end_char_idx = if i + 1 < clip_char_shapes.len() {
                clip_char_offsets
                    .iter()
                    .position(|&off| off >= clip_char_shapes[i + 1].start_pos)
                    .unwrap_or(inserted_chars)
            } else {
                inserted_chars
            };

            if start_char_idx < end_char_idx && end_char_idx <= inserted_chars {
                para.apply_char_shape_range(
                    insert_offset + start_char_idx,
                    insert_offset + end_char_idx,
                    cs.char_shape_id,
                );
            }
        }
    }

    /// 내부 클립보드에 붙여넣기 가능한 개체 컨트롤(표/그림/도형)이 포함되어 있는지 확인한다.
    /// SectionDef, ColumnDef 등 구조적 컨트롤은 개체가 아니므로 제외한다.
    pub fn clipboard_has_control_native(&self) -> bool {
        self.clipboard
            .as_ref()
            .map(|c| {
                c.paragraphs
                    .first()
                    .map(|p| {
                        p.controls.iter().any(|ctrl| {
                            matches!(
                                ctrl,
                                Control::Table(_) | Control::Picture(_) | Control::Shape(_)
                            )
                        })
                    })
                    .unwrap_or(false)
            })
            .unwrap_or(false)
    }

    /// 내부 클립보드의 컨트롤 객체를 캐럿 위치에 붙여넣는다 (본문).
    ///
    /// 클립보드에 컨트롤이 없으면 `{"ok":false}` 반환.
    /// 반환값: JSON `{"ok":true,"paraIdx":<idx>,"controlIdx":0}`
    pub fn paste_control_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        char_offset: usize,
    ) -> Result<String, HwpError> {
        let inherit_table_text_reflow = self
            .clipboard
            .as_ref()
            .is_some_and(|clipboard| clipboard.copied_table_text_reflowed);
        // 클립보드에서 컨트롤 문단 확인
        let mut clip_para = match self.clipboard_fragment()? {
            Some(paragraphs) => match paragraphs.into_iter().next() {
                Some(p) if !p.controls.is_empty() => p,
                _ => return Ok("{\"ok\":false,\"error\":\"no control in clipboard\"}".to_string()),
            },
            None => return Ok("{\"ok\":false,\"error\":\"clipboard empty\"}".to_string()),
        };

        // Validate before touching either the document or cascade state.
        if section_idx >= self.document.sections.len() {
            return Err(HwpError::RenderError(format!(
                "구역 {} 범위 초과",
                section_idx
            )));
        }
        if para_idx >= self.document.sections[section_idx].paragraphs.len() {
            return Err(HwpError::RenderError(format!(
                "문단 {} 범위 초과",
                para_idx
            )));
        }
        super::clone_identity::reidentify_clipboard(
            &self.document,
            std::slice::from_mut(&mut clip_para),
        )?;

        self.cascade_pasted_control(clip_para.controls.first_mut());
        let renumber = pasted_numbers(std::slice::from_mut(&mut clip_para)).objects;

        self.document.sections[section_idx].raw_stream = None;

        // 커서 위치 문단의 속성 상속 (빈 문단 생성용) — 커서 offset 의 글자모양 기준.
        let current_para = &self.document.sections[section_idx].paragraphs[para_idx];
        // 아래 문단 나누기는 논리 캐럿을 받는다. 글자 모양은 그 캐럿의 글자 자리에서 읽는다.
        let shape_offset = logical_to_text_offset(current_para, char_offset).0;
        let default_char_shape_id: u32 = current_para.char_shape_id_at(shape_offset).unwrap_or(0);
        let default_para_shape_id: u16 = current_para.para_shape_id;

        // 편집 영역 폭
        let pd = &self.document.sections[section_idx].section_def.page_def;
        let content_width =
            (pd.width as i32 - pd.margin_left as i32 - pd.margin_right as i32).max(7200) as u32;

        // 삽입 위치 결정 (create_shape_control_native 패턴)
        let para = &self.document.sections[section_idx].paragraphs[para_idx];
        let is_empty_para = para.text.is_empty() && para.controls.is_empty();

        let insert_para_idx;
        // [Task #2299] 분할 삽입이면 우측 절반까지 신규 구간에 포함해야 한다.
        let mut did_split_for_control = false;
        if is_empty_para && char_offset == 0 {
            clip_para.take_hidden_content(para);
            self.document.sections[section_idx].paragraphs[para_idx] = clip_para;
            insert_para_idx = para_idx;
        } else if char_offset == 0 && para.controls.is_empty() {
            self.document.sections[section_idx]
                .paragraphs
                .insert(para_idx, clip_para);
            insert_para_idx = para_idx;
        } else {
            if char_offset > 0 && !para.text.is_empty() {
                did_split_for_control = true;
                let new_para =
                    self.document.sections[section_idx].paragraphs[para_idx].split_at(char_offset);
                self.document.sections[section_idx]
                    .paragraphs
                    .insert(para_idx + 1, new_para);
                self.document.sections[section_idx]
                    .paragraphs
                    .insert(para_idx + 1, clip_para);
                insert_para_idx = para_idx + 1;
            } else {
                self.document.sections[section_idx]
                    .paragraphs
                    .insert(para_idx + 1, clip_para);
                insert_para_idx = para_idx + 1;
            }
        }

        if inherit_table_text_reflow {
            self.mark_table_text_reflowed_after_edit(section_idx, insert_para_idx, 0)?;
        }

        // 삽입된 문단의 line_segs 보정: 컨트롤 치수 반영
        // copy_control_native()에서 line_segs가 기본값(line_height:400, segment_width:0)으로
        // 하드코딩되므로, 실제 컨트롤 크기에 맞게 재설정한다.
        // (insert_picture_native 패턴: line_height=pic.height, segment_width=content_width)
        {
            let inserted = &mut self.document.sections[section_idx].paragraphs[insert_para_idx];
            let ctrl_height = inserted
                .controls
                .first()
                .map(|ctrl| match ctrl {
                    Control::Picture(pic) => pic.common.height as i32,
                    Control::Shape(shape) => shape.common().height as i32,
                    _ => 0,
                })
                .unwrap_or(0);
            if let Some(ls) = inserted.line_segs.first_mut() {
                ls.segment_width = content_width as i32;
                if ctrl_height > 0 {
                    ls.line_height = ctrl_height;
                    ls.text_height = ctrl_height;
                    ls.baseline_distance = (ctrl_height * 850) / 1000;
                    ls.line_spacing = 600;
                }
            }
        }

        // 컨트롤 아래에 빈 문단 추가 (HWP 표준)
        let mut empty_raw = vec![0u8; 10];
        empty_raw[0..2].copy_from_slice(&1u16.to_le_bytes());
        empty_raw[4..6].copy_from_slice(&1u16.to_le_bytes());
        let empty_para = Paragraph {
            text: String::new(),
            char_count: 1,
            char_count_msb: false,
            control_mask: 0,
            para_shape_id: default_para_shape_id,
            style_id: 0,
            char_shapes: vec![crate::model::paragraph::CharShapeRef {
                start_pos: 0,
                char_shape_id: default_char_shape_id,
            }],
            line_segs: vec![LineSeg {
                text_start: 0,
                line_height: 1000,
                text_height: 1000,
                baseline_distance: 850,
                line_spacing: 600,
                segment_width: content_width as i32,
                tag: LineSeg::TAG_SINGLE_SEGMENT_LINE,
                ..Default::default()
            }],
            has_para_text: false,
            raw_header_extra: empty_raw,
            ..Default::default()
        };
        self.document.sections[section_idx]
            .paragraphs
            .insert(insert_para_idx + 1, empty_para);

        // [Task #2299] 신규 문단들(컨트롤 host·이웃 빈 문단·분할 우측)의 placeholder
        // vpos 를 흐름에 연결한다 — 방치하면 이후 편집의 vpos 재계산이 저장 단/쪽
        // 리셋으로 오인해 영구 고착시킨다. 분할 좌측은 높이가 바뀌어 reflow 한다.
        let fresh_end = insert_para_idx + 2 + usize::from(did_split_for_control);
        if did_split_for_control {
            // [Task #2299] 리셋 판별용 — reflow 이전 저장 흐름 end 캡처.
            let stored_end_for_reset = crate::renderer::composer::paragraph_flow_end(
                &self.document.sections[section_idx].paragraphs[para_idx],
            );
            self.reflow_paragraph(section_idx, para_idx);
        }
        let doc_hwp3_layout = self.document.layout_profile().hwp3_layout();
        crate::renderer::composer::recalculate_section_vpos(
            &mut self.document.sections[section_idx].paragraphs,
            para_idx,
            Some(insert_para_idx..fresh_end),
            None,
            &self.styles,
            self.dpi,
            doc_hwp3_layout,
        );

        // 리플로우 + 페이지네이션
        if renumber {
            self.refresh_object_numbers(Some(section_idx));
        }
        self.recompose_section(section_idx);
        self.paginate_if_needed();
        // 떠 있는 어울림 개체를 붙이면 host 와 개체 옆 뒤 문단의 줄을 밴드 소유자가 다시 낸다
        // (개체 넣기와 같은 경로). 밴드를 만들 수 없는 형상이면 종전 줄이 남는다.
        if self.document.sections[section_idx].paragraphs[insert_para_idx]
            .controls
            .iter()
            .any(crate::renderer::composer::control_owns_edited_band)
        {
            let _ = self.apply_body_edit_through_picture_band(section_idx, insert_para_idx, |_| {});
        }

        self.event_log.push(DocumentEvent::ContentPasted {
            section: section_idx,
            para: insert_para_idx,
        });
        Ok(super::super::helpers::json_ok_with(&format!(
            "\"paraIdx\":{},\"controlIdx\":0",
            insert_para_idx
        )))
    }

    /// [Task #1161] 떠 있는 개체(treat_as_char=false) 반복 붙여넣기 시 한컴처럼
    /// cascade 오프셋을 누적해 동일 위치 겹침을 방지한다. inline(글자처럼 취급)은
    /// 텍스트 흐름이 위치를 정하므로 제외(첫 붙여넣기부터 +1*step).
    fn cascade_pasted_control(&mut self, control: Option<&mut Control>) {
        let cascade = self.paste_cascade_count.saturating_add(1);
        let common = match control {
            Some(Control::Picture(p)) if !p.common.treat_as_char => Some(&mut p.common),
            Some(Control::Shape(s)) if !s.common().treat_as_char => Some(s.common_mut()),
            _ => None,
        };
        if let Some(common) = common {
            let off = cascade.saturating_mul(PASTE_CASCADE_STEP_HU);
            common.vertical_offset = common.vertical_offset.saturating_add(off);
            common.horizontal_offset = common.horizontal_offset.saturating_add(off);
            self.paste_cascade_count = cascade;
        }
    }

    /// 한꺼번에 복사한 개체의 참조를 함께 갱신하고 모두 같은 거리만큼 옮긴다.
    /// 복제한 문단에 다 들어간 뒤에만 원문과 붙인 횟수를 바꾼다.
    pub fn paste_controls_in_place_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        logical: usize,
    ) -> Result<String, HwpError> {
        use crate::document_core::inline_control::{caret_slot, insert_slot, remove_slot};
        let mut clips = self
            .clipboard_fragment()?
            .filter(|clips| clips.len() >= 2 && clips.iter().all(Self::is_floating_fragment))
            .ok_or_else(|| HwpError::RenderError("함께 복사한 개체가 없습니다".into()))?;
        let mut dest = self
            .document
            .sections
            .get(section_idx)
            .and_then(|s| s.paragraphs.get(para_idx))
            .ok_or_else(|| HwpError::RenderError("붙일 본문 위치를 확인해 주세요".into()))?
            .clone();
        let (mut raw, first) = caret_slot(&dest, logical)?;
        super::clone_identity::reidentify_clipboard(&self.document, &mut clips)?;
        let cascade = self.paste_cascade_count.saturating_add(1);
        let delta = cascade.saturating_mul(PASTE_CASCADE_STEP_HU);
        for (i, clip) in clips.iter_mut().enumerate() {
            let (mut slot, _) = remove_slot(clip, 0)?;
            let common = match &mut slot.control {
                Control::Picture(pic) => &mut pic.common,
                Control::Shape(shape) => shape.common_mut(),
                _ => unreachable!("떠 있는 그림·도형만 확인함"),
            };
            common.vertical_offset = common.vertical_offset.saturating_add(delta);
            common.horizontal_offset = common.horizontal_offset.saturating_add(delta);
            insert_slot(&mut dest, raw, first + i, slot)?;
            raw = raw
                .checked_add(8)
                .ok_or_else(|| HwpError::RenderError("개체 좌표가 너무 큽니다".into()))?;
        }
        dest.control_mask |= 1 << 11;
        let section = &mut self.document.sections[section_idx];
        section.raw_stream = None;
        section.paragraphs[para_idx] = dest;
        self.paste_cascade_count = cascade;
        self.finish_control_paste(section_idx, para_idx);
        Ok(serde_json::json!({"ok":true,"paraIdx":para_idx,"controlIdx":first,"count":clips.len()}).to_string())
    }

    /// 클립보드의 그림·도형 하나를 문단을 나누지 않고 캐럿 문단의 논리 자리 `logical` 에 둔다.
    /// 한/글처럼 같은 문단에 이미 떠 있는 개체의 기준 문단과 어울림 자리, 누름틀 범위가 그대로다.
    /// 글자처럼 취급한 개체는 그 자리의 글자 칸이 된다. 그림·도형 하나가 아니면 `ok:false` 를 돌려준다.
    ///
    /// 반환값: JSON `{"ok":true,"paraIdx":<idx>,"controlIdx":<idx>,"inline":<bool>}`
    pub fn paste_control_in_place_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        logical: usize,
    ) -> Result<String, HwpError> {
        let mut clip_para = match self
            .clipboard_fragment()?
            .and_then(|clips| clips.into_iter().next())
        {
            Some(p)
                if p.controls.len() == 1
                    && matches!(p.controls[0], Control::Picture(_) | Control::Shape(_)) =>
            {
                p
            }
            _ => return Ok("{\"ok\":false,\"error\":\"no picture or shape in clipboard\"}".into()),
        };
        let para = self
            .document
            .sections
            .get(section_idx)
            .and_then(|section| section.paragraphs.get(para_idx))
            .ok_or_else(|| HwpError::RenderError("붙일 본문 위치를 확인해 주세요".into()))?;
        if logical > logical_paragraph_length(para) {
            return Err(HwpError::RenderError(
                "붙일 캐럿 위치를 확인해 주세요".into(),
            ));
        }
        let text_offset = logical_to_text_offset(para, logical).0;
        super::clone_identity::reidentify_clipboard(
            &self.document,
            std::slice::from_mut(&mut clip_para),
        )?;
        let mut control = clip_para.controls.remove(0);
        let inline = match &control {
            Control::Picture(pic) => pic.common.treat_as_char,
            Control::Shape(shape) => shape.common().treat_as_char,
            _ => false,
        };
        self.cascade_pasted_control(Some(&mut control));
        self.document.sections[section_idx].raw_stream = None;
        // ponytail: 같은 글자 자리에 개체가 여럿이면 캐럿과 무관하게 그 자리 개체들 뒤에 둔다.
        let control_idx = Self::insert_inline_control(
            &mut self.document.sections[section_idx].paragraphs[para_idx],
            text_offset,
            control,
        );
        self.finish_control_paste(section_idx, para_idx);
        Ok(super::super::helpers::json_ok_with(&format!(
            "\"paraIdx\":{},\"controlIdx\":{},\"inline\":{}",
            para_idx, control_idx, inline
        )))
    }

    fn finish_control_paste(&mut self, section_idx: usize, para_idx: usize) {
        self.reflow_paragraph(section_idx, para_idx);
        self.recompose_after_object_change(section_idx);
        self.paginate_if_needed();
        if self.document.sections[section_idx].paragraphs[para_idx]
            .controls
            .iter()
            .any(crate::renderer::composer::control_owns_edited_band)
        {
            let _ = self.apply_body_edit_through_picture_band(section_idx, para_idx, |_| {});
        }
        self.event_log.push(DocumentEvent::ContentPasted {
            section: section_idx,
            para: para_idx,
        });
    }

    // === 클립보드 HTML 생성 ===

    /// 선택 영역을 HTML 문자열로 변환한다 (본문).
    pub fn export_selection_html_native(
        &self,
        section_idx: usize,
        start_para_idx: usize,
        start_char_offset: usize,
        end_para_idx: usize,
        end_char_offset: usize,
    ) -> Result<String, HwpError> {
        let section = self
            .document
            .sections
            .get(section_idx)
            .ok_or_else(|| HwpError::RenderError(format!("구역 {} 범위 초과", section_idx)))?;

        if start_para_idx >= section.paragraphs.len() || end_para_idx >= section.paragraphs.len() {
            return Err(HwpError::RenderError("문단 범위 초과".to_string()));
        }

        let mut html = String::from("<html><body>\n<!--StartFragment-->\n");

        for pi in start_para_idx..=end_para_idx {
            let para = &section.paragraphs[pi];
            let start = if pi == start_para_idx {
                Some(start_char_offset)
            } else {
                None
            };
            let end = if pi == end_para_idx {
                Some(end_char_offset)
            } else {
                None
            };
            html.push_str(&self.paragraph_to_html(para, start, end));
        }

        html.push_str("<!--EndFragment-->\n</body></html>");
        Ok(html)
    }

    /// 선택 영역을 HTML 문자열로 변환한다 (셀 내부).
    pub fn export_selection_in_cell_html_native(
        &self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
        cell_idx: usize,
        start_cell_para_idx: usize,
        start_char_offset: usize,
        end_cell_para_idx: usize,
        end_char_offset: usize,
    ) -> Result<String, HwpError> {
        let section = self
            .document
            .sections
            .get(section_idx)
            .ok_or_else(|| HwpError::RenderError(format!("구역 {} 범위 초과", section_idx)))?;
        let para = section
            .paragraphs
            .get(parent_para_idx)
            .ok_or_else(|| HwpError::RenderError(format!("문단 {} 범위 초과", parent_para_idx)))?;
        let table = match para.controls.get(control_idx) {
            Some(Control::Table(t)) => t,
            _ => return Err(HwpError::RenderError("표가 아님".to_string())),
        };
        let cell = table
            .cells
            .get(cell_idx)
            .ok_or_else(|| HwpError::RenderError(format!("셀 {} 범위 초과", cell_idx)))?;

        let mut html = String::from("<html><body>\n<!--StartFragment-->\n");

        for pi in start_cell_para_idx..=end_cell_para_idx {
            if pi >= cell.paragraphs.len() {
                break;
            }
            let cpara = &cell.paragraphs[pi];
            let start = if pi == start_cell_para_idx {
                Some(start_char_offset)
            } else {
                None
            };
            let end = if pi == end_cell_para_idx {
                Some(end_char_offset)
            } else {
                None
            };
            // [#4413] 이 셀은 본문 직속(depth 0) 표의 셀이므로 그 안 문단에
            // 붙은 컨트롤(중첩 표·그림 등)은 depth 1부터 검사한다.
            html.push_str(&self.cell_paragraph_to_html(cpara, start, end, 1));
        }

        html.push_str("<!--EndFragment-->\n</body></html>");
        Ok(html)
    }

    /// 전체 cellPath가 가리키는 중첩 셀의 선택 영역을 HTML로 변환한다(#4272).
    pub fn export_selection_in_cell_html_by_path_native(
        &self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        start_cell_para_idx: usize,
        start_char_offset: usize,
        end_cell_para_idx: usize,
        end_char_offset: usize,
    ) -> Result<String, HwpError> {
        if path.is_empty() {
            return Err(HwpError::RenderError("경로가 비어있습니다".to_string()));
        }
        if start_cell_para_idx > end_cell_para_idx {
            return Err(HwpError::RenderError(
                "시작 위치가 끝 위치보다 뒤에 있음".to_string(),
            ));
        }

        let mut html = String::from("<html><body>\n<!--StartFragment-->\n");
        // [#4413] path 의 각 항목이 표 중첩 한 단계이므로, 그 안 문단의
        // 컨트롤은 path.len() 깊이(= 이 셀 자체가 이미 path.len()번 중첩된
        // 지점)에서부터 검사한다. cell_path 가 1개면 depth 1부터 시작하는
        // `export_selection_in_cell_html_native`와 같은 규칙이다.
        let control_depth = path.len();
        for cell_para_idx in start_cell_para_idx..=end_cell_para_idx {
            let mut para_path = path.to_vec();
            para_path.last_mut().unwrap().2 = cell_para_idx;
            let para = self.resolve_paragraph_by_path(section_idx, parent_para_idx, &para_path)?;
            let start = (cell_para_idx == start_cell_para_idx).then_some(start_char_offset);
            let end = (cell_para_idx == end_cell_para_idx).then_some(end_char_offset);
            html.push_str(&self.cell_paragraph_to_html(para, start, end, control_depth));
        }
        html.push_str("<!--EndFragment-->\n</body></html>");
        Ok(html)
    }

    /// 컨트롤 객체를 HTML 문자열로 변환한다.
    pub fn export_control_html_native(
        &self,
        section_idx: usize,
        para_idx: usize,
        cell_path: &[(usize, usize, usize)],
        control_idx: usize,
    ) -> Result<String, HwpError> {
        self.export_control_html(section_idx, para_idx, cell_path, control_idx, None)
    }

    /// 본문 개체를 파일로 내보낼 때만 셀 안 링크 범위와 수식·캡션 자리를 표시한다.
    /// 주소와 수식 원문은 담지 않는다. 호출자가 문서에서 읽고 검사한 뒤 채운다.
    pub fn export_file_control_html_native(
        &self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
    ) -> Result<String, HwpError> {
        self.export_control_html(
            section_idx,
            para_idx,
            &[],
            control_idx,
            Some(&control_idx.to_string()),
        )
    }

    fn export_control_html(
        &self,
        section_idx: usize,
        para_idx: usize,
        cell_path: &[(usize, usize, usize)],
        control_idx: usize,
        file_path: Option<&str>,
    ) -> Result<String, HwpError> {
        // [Task #1161] cell_path 가 비면 본문, 아니면 셀/글상자 안 문단.
        let para = self.resolve_control_para(section_idx, para_idx, cell_path)?;
        let control = para
            .controls
            .get(control_idx)
            .ok_or_else(|| HwpError::RenderError(format!("컨트롤 {} 범위 초과", control_idx)))?;

        let mut html = String::from("<html><body>\n<!--StartFragment-->\n");
        // 직접 선택해 내보내는 컨트롤은 문서 안 실제 중첩 위치와 무관하게 새
        // export 루트로 취급한다 — depth 0부터 MAX_NEST_DEPTH 예산을 새로 받는다.
        html.push_str(&self.control_html_at(control, 0, file_path));
        html.push_str("<!--EndFragment-->\n</body></html>");
        Ok(html)
    }

    /// 단일 문단을 HTML로 변환한다 (선택적 범위 지정).
    pub(crate) fn paragraph_to_html(
        &self,
        para: &Paragraph,
        start_offset: Option<usize>,
        end_offset: Option<usize>,
    ) -> String {
        let chars: Vec<char> = para.text.chars().collect();
        let start_idx = start_offset.unwrap_or(0).min(chars.len());
        let end_idx = end_offset.unwrap_or(chars.len()).min(chars.len());
        if start_idx > end_idx
            || (start_idx == end_idx && (start_offset.is_none() || end_offset.is_none()))
        {
            return String::new();
        }

        // 문단 스타일 CSS
        let para_css = self.para_style_to_css(para.para_shape_id);
        let mut html = format!("<p style=\"margin:0;{}\">", para_css);

        self.append_paragraph_text_html(&mut html, para, &chars, start_idx, end_idx);
        html.push_str("</p>\n");
        html
    }

    fn append_paragraph_text_html(
        &self,
        html: &mut String,
        para: &Paragraph,
        chars: &[char],
        start_idx: usize,
        end_idx: usize,
    ) {
        let style_ranges = self.get_char_style_ranges(para, start_idx, end_idx);

        for (from, to, style) in style_ranges {
            self.append_html_run(html, &chars[from..to], style);
        }
    }

    fn append_html_run(&self, html: &mut String, chars: &[char], style: u32) {
        let segment: String = chars
            .iter()
            .filter(|c| !c.is_control() || **c == '\t' || **c == '\n')
            .collect();
        if !segment.is_empty() {
            html.push_str(&format!(
                "<span style=\"{}\">{}</span>",
                self.char_style_to_css(style),
                // 먼저 사용자 태그를 이스케이프한 뒤, 강제 줄바꿈만 HTML로 내보낸다.
                clipboard_escape_html(&segment).replace('\n', "<br>")
            ));
        }
    }

    /// 문단 내 char 인덱스 범위에서 CharShapeRef 경계를 기준으로 (start, end, char_shape_id) 목록을 반환한다.
    pub(crate) fn get_char_style_ranges(
        &self,
        para: &Paragraph,
        start_idx: usize,
        end_idx: usize,
    ) -> Vec<(usize, usize, u32)> {
        if para.char_shapes.is_empty() {
            return vec![(start_idx, end_idx, 0)];
        }

        // CharShapeRef의 start_pos (UTF-16) → char index 변환
        let mut boundaries: Vec<(usize, u32)> = Vec::new();
        for cs in &para.char_shapes {
            let char_idx = utf16_pos_to_char_idx(&para.char_offsets, cs.start_pos);
            boundaries.push((char_idx, cs.char_shape_id));
        }

        let mut ranges = Vec::new();
        for i in 0..boundaries.len() {
            let (bound_start, shape_id) = boundaries[i];
            let bound_end = if i + 1 < boundaries.len() {
                boundaries[i + 1].0
            } else {
                end_idx
            };

            // 범위와 교차하는 부분만 포함
            let rs = bound_start.max(start_idx);
            let re = bound_end.min(end_idx);
            if rs < re {
                ranges.push((rs, re, shape_id));
            }
        }

        // 시작점 이전에 스타일이 없으면 첫 CharShapeRef의 스타일 사용
        if ranges.is_empty() && !boundaries.is_empty() {
            let last_before = boundaries
                .iter()
                .rev()
                .find(|(idx, _)| *idx <= start_idx)
                .map(|(_, id)| *id)
                .unwrap_or(boundaries[0].1);
            ranges.push((start_idx, end_idx, last_before));
        }

        ranges
    }

    /// CharShape ID → CSS 인라인 스타일 문자열 변환.
    pub(crate) fn char_style_to_css(&self, char_shape_id: u32) -> String {
        let cs = match self.styles.char_styles.get(char_shape_id as usize) {
            Some(s) => s,
            None => return String::new(),
        };

        let mut css = String::new();

        // font-family (한국어 + 영어 폰트 목록)
        let mut fonts: Vec<&str> = Vec::new();
        if !cs.font_family.is_empty() {
            fonts.push(&cs.font_family);
        }
        if cs.font_families.len() > 1
            && !cs.font_families[1].is_empty()
            && cs.font_families[1] != cs.font_family
        {
            fonts.push(&cs.font_families[1]);
        }
        if !fonts.is_empty() {
            let font_list: Vec<String> = fonts
                .iter()
                .map(|f| format!("'{}'", clipboard_escape_html(f)))
                .collect();
            css.push_str(&format!("font-family:{};", font_list.join(",")));
        }

        // font-size (px → pt 변환: pt = px * 72 / 96)
        if cs.font_size > 0.0 {
            let pt = cs.font_size * 72.0 / self.dpi;
            css.push_str(&format!("font-size:{:.1}pt;", pt));
        }

        // font-weight / font-style
        if cs.bold {
            css.push_str("font-weight:bold;");
        }
        if cs.italic {
            css.push_str("font-style:italic;");
        }

        // color
        let color = clipboard_color_to_css(cs.text_color);
        css.push_str(&format!("color:{};", color));

        // text-decoration
        let has_underline = !matches!(cs.underline, crate::model::style::UnderlineType::None);
        if has_underline && cs.strikethrough {
            css.push_str("text-decoration:underline line-through;");
        } else if has_underline {
            css.push_str("text-decoration:underline;");
        } else if cs.strikethrough {
            css.push_str("text-decoration:line-through;");
        }

        // letter-spacing (0이 아닌 경우만)
        if cs.letter_spacing.abs() > 0.1 {
            css.push_str(&format!("letter-spacing:{:.1}px;", cs.letter_spacing));
        }

        css
    }

    /// ParaShape ID → CSS 인라인 스타일 문자열 변환.
    pub(crate) fn para_style_to_css(&self, para_shape_id: u16) -> String {
        let ps = match self.styles.para_styles.get(para_shape_id as usize) {
            Some(s) => s,
            None => return String::new(),
        };

        let mut css = String::new();

        // text-align
        let align = match ps.alignment {
            crate::model::style::Alignment::Left => "left",
            crate::model::style::Alignment::Right => "right",
            crate::model::style::Alignment::Center => "center",
            crate::model::style::Alignment::Justify => "justify",
            crate::model::style::Alignment::Distribute => "justify",
            crate::model::style::Alignment::Split => "justify",
        };
        css.push_str(&format!("text-align:{};", align));

        // margin-left / margin-right (px)
        if ps.margin_left > 0.1 {
            css.push_str(&format!("margin-left:{:.1}px;", ps.margin_left));
        }
        if ps.margin_right > 0.1 {
            css.push_str(&format!("margin-right:{:.1}px;", ps.margin_right));
        }

        // text-indent
        if ps.indent.abs() > 0.1 {
            css.push_str(&format!("text-indent:{:.1}px;", ps.indent));
        }

        // line-height
        match ps.line_spacing_type {
            crate::model::style::LineSpacingType::Percent => {
                css.push_str(&format!("line-height:{:.0}%;", ps.line_spacing));
            }
            crate::model::style::LineSpacingType::Fixed => {
                css.push_str(&format!("line-height:{:.1}px;", ps.line_spacing));
            }
            _ => {}
        }

        if let Some(border) = ps
            .border_fill_id
            .checked_sub(1)
            .and_then(|id| self.styles.border_styles.get(id as usize))
        {
            let before = css.len();
            self.apply_border_fill_css(&mut css, border);
            // 선과 배경이 모두 없으면 저장된 간격이 문단 배치를 바꾸지 않게 한다.
            if css.len() > before && ps.border_spacing.iter().any(|&v| v > 0.0) {
                // 한글과 Word는 선을 바깥으로 넓힌다. 일반 padding은 셀 안의 본문 폭을 줄인다.
                let [left, right, top, bottom] =
                    ps.border_spacing.map(|v| v.max(0.0) * 72.0 / self.dpi);
                css.push_str(&format!(
                    "mso-padding-alt:{top:.2}pt {right:.2}pt {bottom:.2}pt {left:.2}pt;"
                ));
            }
        }

        css
    }

    /// Control 객체를 HTML로 변환한다.
    ///
    /// `depth`는 이 컨트롤을 담은 셀의 표 중첩 깊이(0 = 최상위 표 바로 안)다.
    /// `Control::Table`이 `depth >= MAX_NEST_DEPTH`이면 재귀를 멈추고 생략
    /// 사실을 주석으로 남긴다 — `table_extract::MAX_NEST_DEPTH`와 같은 값·형태.
    /// 표·그림·수식 외에는 빠진 내용을 호출자가 구별하도록 주석을 남긴다.
    pub(crate) fn control_to_html(&self, control: &Control, depth: usize) -> String {
        self.control_html_at(control, depth, None)
    }

    fn control_html_at(&self, control: &Control, depth: usize, file_path: Option<&str>) -> String {
        match control {
            Control::Table(table) => {
                if depth >= MAX_NEST_DEPTH {
                    return format!(
                        "<!-- rhwp: 표 중첩 깊이 상한({})을 넘어 생략됨 -->\n",
                        MAX_NEST_DEPTH
                    );
                }
                self.table_to_html_at_depth(table, depth, file_path)
            }
            Control::Picture(pic) => self.picture_to_html(pic, file_path.is_some()),
            Control::Equation(_) if file_path.is_some() => {
                // 본문 수식도 파일에는 위치만 싣고 앱이 미리보기 그림을 채운다.
                format!("<!--rhwp-equation:{}-->", file_path.unwrap_or_default())
            }
            Control::Equation(eq) if eq.caption.is_none() => {
                use base64::Engine;
                use crate::document_core::html_table_import::{common_html_attr, equation_html_attr};
                let svg = self.render_equation_preview_with_font_native(
                    &eq.script,
                    eq.font_size,
                    eq.color,
                    &eq.font_name,
                );
                let image = base64::engine::general_purpose::STANDARD.encode(svg);
                let data = equation_html_attr(eq);
                let layout = common_html_attr(&eq.common);
                let width = crate::renderer::hwpunit_to_px(eq.common.width as i32, self.dpi);
                let height = crate::renderer::hwpunit_to_px(eq.common.height as i32, self.dpi);
                format!(
                    r#"<img src="data:image/svg+xml;base64,{image}" alt="수식" data-rhwp-equation="{data}"{layout} width="{width:.0}" height="{height:.0}" />"#
                )
            }
            other => format!(
                "<!-- rhwp: 셀 안 {} 컨트롤은 클립보드 HTML 내보내기 미지원 - 경고: 내용 생략됨 -->\n",
                control_kind_label(other)
            ),
        }
    }

    /// 최상위 Table 컨트롤을 HTML <table>로 변환한다.
    ///
    /// 재귀 깊이는 내부 구현에서만 관리해, 기존 최상위 변환 진입점의 계약을
    /// 유지한다.
    pub(crate) fn table_to_html(&self, table: &crate::model::table::Table) -> String {
        self.table_to_html_at_depth(table, 0, None)
    }

    /// Table 컨트롤을 현재 중첩 깊이의 HTML <table>로 변환한다.
    /// `depth`는 이 표 자체의 중첩 깊이(0 = 최상위) — 셀 안 문단의 컨트롤을
    /// 처리할 때는 `depth + 1`을 넘겨, 그 컨트롤이 표이면 `control_to_html`이
    /// 상한을 검사한 뒤 그 값으로 재귀한다.
    fn table_to_html_at_depth(
        &self,
        table: &crate::model::table::Table,
        depth: usize,
        file_path: Option<&str>,
    ) -> String {
        let geometry = format!(
            "width:{}.{:02}pt;height:{}.{:02}pt;",
            table.common.width / 100,
            table.common.width % 100,
            table.common.height / 100,
            table.common.height % 100
        );
        let metadata = crate::document_core::html_table_import::common_html_attr(&table.common);
        let outer = format!(
            " data-rhwp-geometry=\"exact\" data-rhwp-outer-margin=\"{},{},{},{}\"",
            table.outer_margin_left,
            table.outer_margin_right,
            table.outer_margin_top,
            table.outer_margin_bottom
        );
        let mut html = format!(
            "<table style=\"border-collapse:{};border-spacing:{:.2}pt;padding:{:.2}pt {:.2}pt {:.2}pt {:.2}pt;{geometry}\"{metadata}{outer} data-rhwp-cell-spacing=\"{}\" data-rhwp-table-padding=\"{},{},{},{}\" cellpadding=\"0\" cellspacing=\"0\">\n",
            if table.cell_spacing > 0 { "separate" } else { "collapse" },
            f64::from(table.cell_spacing.max(0)) / 100.0,
            f64::from(table.padding.top.max(0)) / 100.0,
            f64::from(table.padding.right.max(0)) / 100.0,
            f64::from(table.padding.bottom.max(0)) / 100.0,
            f64::from(table.padding.left.max(0)) / 100.0,
            table.cell_spacing,
            table.padding.left, table.padding.right, table.padding.top, table.padding.bottom,
        );

        // 행별로 그룹화
        // 끝 행이 위에서 내려온 병합뿐이어도 <tr> 을 적는다. 빠뜨리면 읽는 쪽이 rowspan 을 잘라 행이 사라진다.
        let rows = table
            .cells
            .iter()
            .map(|c| c.row.saturating_add(c.row_span.max(1)))
            .max()
            .unwrap_or(1);
        for row in 0..rows {
            html.push_str("<tr>\n");
            let mut row_cells: Vec<_> = table
                .cells
                .iter()
                .enumerate()
                .filter(|(_, c)| c.row == row)
                .collect();
            row_cells.sort_by_key(|(_, c)| c.col);

            for (cell_idx, cell) in row_cells {
                // 병합된 셀은 첫 번째 셀만 출력 (rowspan/colspan 은 merge 된 셀 정보)
                let mut td_style = String::new();
                let mut border_data = String::new();

                // 셀 배경/테두리 (BorderFill) — border_fill_id는 1-based
                // (styles.border_styles는 0-based). 다른 소비처(예:
                // renderer/layout/table_layout.rs, document_core/queries/hidden_text.rs)와
                // 동일하게 -1 보정한다. [#4412]
                // [#4275] cellzone overlay 가 있으면 그 유효 id 를 쓴다.
                let fill_id = html_cell_border_fill_id(table, cell);
                if fill_id > 0 {
                    let idx = (fill_id as usize).saturating_sub(1);
                    if let Some(bs) = self.styles.border_styles.get(idx) {
                        self.apply_border_fill_css(&mut td_style, bs);
                        // CSS가 표현하지 못하는 선 종류와 선 없음의 지난 굵기·색도 원문에서 유지한다.
                        border_data = format!(
                            " data-rhwp-borders=\"{}\"",
                            bs.borders
                                .iter()
                                .map(|border| {
                                    format!(
                                        "{},{},{}",
                                        border_line_type_to_u8_val(border.line_type),
                                        border.width,
                                        border.color
                                    )
                                })
                                .collect::<Vec<_>>()
                                .join(";")
                        );
                    }
                }

                // 다른 앱에는 실제 여백을 보여 주고, 엔진에는 미적용 저장 값과 선택 플래그도 보낸다.
                let padding = |own: i16, inherited: i16| {
                    f64::from(
                        if cell.use_cell_padding_axis(own, inherited) {
                            own
                        } else {
                            inherited
                        }
                        .max(0),
                    ) / 100.0
                };
                td_style.push_str(&format!(
                    "padding:{:.2}pt {:.2}pt {:.2}pt {:.2}pt;",
                    padding(cell.padding.top, table.padding.top),
                    padding(cell.padding.right, table.padding.right),
                    padding(cell.padding.bottom, table.padding.bottom),
                    padding(cell.padding.left, table.padding.left),
                ));

                // vertical-align
                td_style.push_str(match cell.vertical_align {
                    crate::model::table::VerticalAlign::Top => "vertical-align:top;",
                    crate::model::table::VerticalAlign::Center => "vertical-align:middle;",
                    crate::model::table::VerticalAlign::Bottom => "vertical-align:bottom;",
                });
                td_style.push_str(&format!(
                    "width:{}.{:02}pt;height:{}.{:02}pt;",
                    cell.width / 100,
                    cell.width % 100,
                    cell.height / 100,
                    cell.height % 100
                ));

                let mut td_attrs = format!(
                    "style=\"{}\" data-rhwp-cell-padding=\"{},{},{},{}\" data-rhwp-inner-margin=\"{}\"{}",
                    td_style, cell.padding.left, cell.padding.right, cell.padding.top,
                    cell.padding.bottom, u8::from(cell.apply_inner_margin), border_data,
                );
                if cell.col_span > 1 {
                    td_attrs.push_str(&format!(" colspan=\"{}\"", cell.col_span));
                }
                if cell.row_span > 1 {
                    td_attrs.push_str(&format!(" rowspan=\"{}\"", cell.row_span));
                }

                html.push_str(&format!("<td {}>\n", td_attrs));

                // 셀 내부 문단들 — 텍스트뿐 아니라 문단에 붙은 컨트롤(중첩
                // 표·그림 등)도 함께 내보낸다 [#4413]. 이 표 자체는 depth이므로
                // 그 셀 문단의 컨트롤은 depth+1에서 검사한다.
                for (para_idx, cpara) in cell.paragraphs.iter().enumerate() {
                    // 표시 순서로 정렬하기 전의 셀 번호로 원문을 찾는다.
                    let path = file_path.map(|table| format!("{table},{cell_idx},{para_idx}"));
                    html.push_str(&self.inner_paragraph_to_html(
                        cpara,
                        depth + 1,
                        path.as_deref(),
                        0,
                    ));
                }

                html.push_str("</td>\n");
            }
            html.push_str("</tr>\n");
        }

        html.push_str("</table>\n");
        html
    }

    /// 머리말·꼬리말·주석·글상자에서도 글자 사이의 그림과 수식을 제자리에 둔다.
    /// 그 안의 표도 셀의 원문 경로를 이어 가며, 주석 첫 문단은 번호만 건너뛴다.
    pub fn export_file_inner_html_native(
        &self,
        section: usize,
        host: usize,
        control: usize,
        count: usize,
        first_offset: usize,
    ) -> Result<String, HwpError> {
        let mut html = String::new();
        for index in 0..count {
            let para = self.resolve_paragraph_by_path(section, host, &[(control, 0, index)])?;
            let path = format!("{control},0,{index}");
            let from = if index == 0 { first_offset } else { 0 };
            html.push_str(
                self.inner_paragraph_to_html(para, 1, Some(&path), from)
                    .trim_end(),
            );
        }
        Ok(html)
    }

    fn file_cell_control_html(
        &self,
        control: &Control,
        depth: usize,
        path: &str,
        index: usize,
    ) -> String {
        let (fragment, caption) = match control {
            Control::Equation(_) => return format!("<!--rhwp-equation:{path}:{index}-->"),
            Control::Table(table) => (
                self.control_html_at(control, depth, Some(&format!("{path},{index}"))),
                table.caption.as_ref(),
            ),
            Control::Picture(picture) => (
                self.picture_to_html(picture, true),
                picture.caption.as_ref(),
            ),
            _ => return String::new(),
        };
        // 셀마다 개체 번호가 다시 시작된다. 원래의 전체 주소로 그린 자동 번호와 캡션 서식을 찾게 한다.
        if let Some(caption) = caption {
            if fragment.starts_with("<img ") || fragment.starts_with("<table ") {
                return format!(
                    "<!--rhwp-caption:{path},{index}:{}-->{fragment}",
                    caption.direction as u8
                );
            }
        }
        fragment
    }

    /// 글자 서식 경계는 문단마다 한 번 읽는다. 링크가 겹치면 어느 주소를 쓸지는
    /// 호출자가 결정하므로 양쪽 끝에서 모두 나누고 원문 범위만 표시한다.
    fn cell_html_text<'a>(
        &'a self,
        para: &'a Paragraph,
        chars: &'a [char],
        path: Option<&'a str>,
    ) -> impl FnMut(&mut String, usize, usize) + 'a {
        let mut edges = Vec::new();
        if path.is_some() {
            for field in &para.field_ranges {
                if field.start_char_idx < field.end_char_idx
                    && matches!(para.controls.get(field.control_idx), Some(Control::Field(f)) if f.field_type == FieldType::Hyperlink)
                {
                    edges.push((field.start_char_idx, 1_i32));
                    edges.push((field.end_char_idx, -1));
                }
            }
            edges.sort_unstable();
        }
        let file = path.is_some();
        let mut edges = edges.into_iter().peekable();
        let mut active = 0;
        let styles = if file {
            let mut ranges = self.get_char_style_ranges(para, 0, chars.len());
            // 원문 첫 서식이 개체 뒤에서 시작해도 앞글자는 같은 서식으로 남긴다.
            if let Some((start, _, _)) = ranges.first_mut() {
                *start = 0;
            }
            ranges
        } else {
            Vec::new()
        };
        let mut styles = styles.into_iter().peekable();
        move |html: &mut String, mut from: usize, to: usize| {
            if !file {
                self.append_paragraph_text_html(html, para, chars, from, to);
                return;
            }
            while from < to {
                while let Some((_, delta)) = edges.next_if(|(at, _)| *at <= from) {
                    active += delta;
                }
                let end = edges.peek().map_or(to, |&(at, _)| at.min(to));
                if active > 0 {
                    html.push_str(&format!(
                        r#"<a data-rhwp-link="{}:{from}:{end}">"#,
                        path.unwrap_or_default()
                    ));
                }
                while let Some(&(start, stop, style)) = styles.peek() {
                    if start >= end {
                        break;
                    }
                    if stop > from {
                        self.append_html_run(html, &chars[start.max(from)..stop.min(end)], style);
                    }
                    if stop > end {
                        break;
                    }
                    styles.next();
                }
                if active > 0 {
                    html.push_str("</a>");
                }
                from = end;
            }
        }
    }

    // 표 칸과 개체 안에서는 빈 문단과 인라인 개체 앞뒤의 글을 한 문단에 담는다.
    fn inner_paragraph_to_html(
        &self,
        para: &Paragraph,
        depth: usize,
        file_path: Option<&str>,
        first_offset: usize,
    ) -> String {
        if file_path.is_none()
            && para.controls.iter().any(|control| {
                !matches!(
                    control,
                    Control::Picture(_) | Control::Table(_) | Control::Equation(_)
                )
            })
        {
            return self.cell_paragraph_to_html(para, None, None, depth);
        }

        let chars: Vec<_> = para.text.chars().collect();
        // p에는 table을 넣을 수 없다. 브라우저가 문단을 갈라 놓지 않는 div로 표시한다.
        let has_table = para
            .controls
            .iter()
            .any(|control| matches!(control, Control::Table(_)));
        let floating = para.controls.iter().any(|control| match control {
            Control::Picture(picture) => !picture.common.treat_as_char,
            Control::Table(table) => !table.common.treat_as_char,
            Control::Equation(equation) => !equation.common.treat_as_char,
            _ => false,
        });
        let (tag, marker) = if floating {
            ("div", " data-rhwp-paragraph=\"objects\"")
        } else if has_table {
            ("div", " data-rhwp-paragraph=\"inline\"")
        } else {
            ("p", "")
        };
        let mut html = format!(
            "<{tag}{marker} style=\"margin:0;{}\">",
            self.para_style_to_css(para.para_shape_id)
        );
        let mut text = self.cell_html_text(para, &chars, file_path);
        let positions = para.control_edit_positions();
        let mut cursor = first_offset.min(chars.len());
        for (index, (control, position)) in para.controls.iter().zip(positions).enumerate() {
            if matches!(control, Control::Field(_)) {
                continue;
            }
            let position = position.clamp(cursor, chars.len());
            text(&mut html, cursor, position);
            let fragment = match file_path {
                Some(path) => self.file_cell_control_html(control, depth, path, index),
                None => self.control_to_html(control, depth),
            };
            if matches!(control, Control::Table(table) if table.common.treat_as_char) {
                html.push_str(
                    fragment
                        .replacen("<table style=\"", "<table style=\"display:inline-table;", 1)
                        .trim_end(),
                );
            } else {
                html.push_str(fragment.trim_end());
            }
            cursor = position;
        }
        text(&mut html, cursor, chars.len());
        html.push_str(&format!("</{tag}>\n"));
        html
    }

    /// 셀 안 문단을 HTML로 변환한다 — 텍스트(`paragraph_to_html`)에 더해
    /// `para.controls`(중첩 표·그림 등)도 순회해 이어붙인다.
    ///
    /// [#4413] 셀 내용 내보내기가 `para.controls`를 전혀 보지 않아 표 셀 안의
    /// 중첩 표·이미지가 경고 없이 통째로 사라지던 결함 수정. `paragraph_to_html`
    /// 자체는 본문(셀 밖) 선택 내보내기와도 공유하므로 그대로 두고, 셀 전용
    /// 진입점에서만 컨트롤을 이어붙인다.
    ///
    /// `depth`는 이 문단을 담은 셀이 속한 표의 중첩 깊이다 — `control_to_html`에
    /// 그대로 전달해 `MAX_NEST_DEPTH` 상한을 적용한다.
    pub(crate) fn cell_paragraph_to_html(
        &self,
        para: &Paragraph,
        start_offset: Option<usize>,
        end_offset: Option<usize>,
        depth: usize,
    ) -> String {
        let mut html = self.paragraph_to_html(para, start_offset, end_offset);
        for ctrl in &para.controls {
            html.push_str(&self.control_to_html(ctrl, depth));
        }
        html
    }

    /// BorderFill 스타일을 CSS로 변환하여 추가한다.
    pub(crate) fn apply_border_fill_css(
        &self,
        css: &mut String,
        bs: &crate::renderer::style_resolver::ResolvedBorderStyle,
    ) {
        // 배경색
        if let Some(fill_color) = bs.fill_color {
            css.push_str(&format!(
                "background-color:{};",
                clipboard_color_to_css(fill_color)
            ));
        }

        // 테두리 (좌, 우, 상, 하)
        let sides = ["left", "right", "top", "bottom"];
        for (i, side) in sides.iter().enumerate() {
            let bl = &bs.borders[i];
            if crate::renderer::layout::border_line_is_drawn(bl) {
                let color = clipboard_color_to_css(bl.color);
                let style = match bl.line_type {
                    crate::model::style::BorderLineType::Dash => "dashed",
                    crate::model::style::BorderLineType::Dot => "dotted",
                    crate::model::style::BorderLineType::Double => "double",
                    _ => "solid",
                };
                css.push_str(&format!(
                    "border-{}:{}mm {} {};",
                    side,
                    crate::model::style::border_width_mm_str(bl.width),
                    style,
                    color,
                ));
            }
        }
    }

    /// Picture 컨트롤을 HTML <img>로 변환한다.
    fn picture_to_html(&self, pic: &crate::model::image::Picture, file: bool) -> String {
        use base64::Engine;

        let bin_data_id = pic.image_attr.bin_data_id;
        if bin_data_id == 0 {
            return String::new();
        }

        // 이미지 데이터 찾기 (bin_data_id는 1-indexed 순번)
        let image_data = if bin_data_id > 0 {
            self.document
                .bin_data_content
                .get((bin_data_id - 1) as usize)
        } else {
            None
        };

        // [#2550] 상한 초과(deflate bomb 포함)는 이미지 누락과 같은 빈 조각으로 접는다.
        // 파일을 찾지 못한 연결 그림처럼 내용이 빈 그림도 빈 data URI 대신 생략한다.
        let bytes = image_data.and_then(|bdc| {
            bdc.data
                .load_limited(crate::model::bin_data::MAX_BIN_DATA_BYTES)
        });
        if bytes.as_ref().is_some_and(Vec::is_empty) {
            self.record_diagnostic(format!("export-html-empty-picture bin={bin_data_id}"));
        }
        if let Some(bytes) = bytes.filter(|bytes| !bytes.is_empty()) {
            let mime = detect_clipboard_image_mime(&bytes);
            let (mime_type, bytes) = if file && mime == "application/octet-stream" {
                Self::file_picture_bytes(pic, bytes)
            } else {
                (mime, bytes)
            };
            let base64_data = base64::engine::general_purpose::STANDARD.encode(bytes);

            // 크기 계산 (HWPUNIT → px)
            let w = crate::renderer::hwpunit_to_px(pic.common.width as i32, self.dpi);
            let h = crate::renderer::hwpunit_to_px(pic.common.height as i32, self.dpi);

            format!(
                "<img src=\"data:{};base64,{}\"{} width=\"{:.0}\" height=\"{:.0}\" />\n",
                mime_type,
                base64_data,
                crate::document_core::html_table_import::common_html_attr(&pic.common),
                w,
                h
            )
        } else {
            String::new()
        }
    }

    /// 머리말·꼬리말과 겹친 그림은 쪽의 위치로 구별할 수 없다. 해당 개체의 바이트와
    /// 효과로 화면과 같은 변환을 하고, 읽을 수 없거나 상한을 넘기면 원본을 남긴다.
    fn file_picture_bytes(
        pic: &crate::model::image::Picture,
        bytes: Vec<u8>,
    ) -> (&'static str, Vec<u8>) {
        use crate::renderer::image_resolver::{emitted_source_image_bytes, source_image_variant};
        use crate::renderer::render_tree::ImageNode;

        let mut image = ImageNode::new(pic.image_attr.bin_data_id, Some(bytes));
        image.brightness = pic.image_attr.brightness;
        image.contrast = pic.image_attr.contrast;
        image.effect = pic.image_attr.effect;
        image.crop = pic.render_crop_rect();
        image.original_size_hu = pic.crop_reference_size();
        let variant = source_image_variant(&image);
        let bytes = image.data.take().unwrap_or_default();
        let (mime, converted) = emitted_source_image_bytes(&bytes, variant);
        if matches!(mime, "image/png" | "image/svg+xml")
            && converted.len() <= crate::model::bin_data::MAX_BIN_DATA_BYTES
        {
            (mime, converted.into_owned())
        } else {
            ("application/octet-stream", bytes)
        }
    }

    /// 컨트롤의 이미지 바이너리 데이터를 반환한다.
    /// Picture 컨트롤만 지원하며, 다른 타입은 에러를 반환한다.
    pub fn get_control_image_data_native(
        &self,
        section_idx: usize,
        para_idx: usize,
        cell_path: &[(usize, usize, usize)],
        control_idx: usize,
    ) -> Result<Vec<u8>, HwpError> {
        // [Task #1161] cell_path 가 비면 본문, 아니면 셀/글상자 안 문단.
        let para = self.resolve_control_para(section_idx, para_idx, cell_path)?;
        let control = para
            .controls
            .get(control_idx)
            .ok_or_else(|| HwpError::RenderError(format!("컨트롤 {} 범위 초과", control_idx)))?;

        let pic = match control {
            Control::Picture(p) => p,
            _ => {
                return Err(HwpError::RenderError(
                    "Picture 컨트롤이 아닙니다".to_string(),
                ))
            }
        };

        let bin_data_id = pic.image_attr.bin_data_id;
        if bin_data_id == 0 {
            return Err(HwpError::RenderError(
                "이미지 데이터 없음 (bin_data_id=0)".to_string(),
            ));
        }

        let bdc = self
            .document
            .bin_data_content
            .get((bin_data_id - 1) as usize)
            .ok_or_else(|| {
                HwpError::RenderError(format!("바이너리 데이터 {} 범위 초과", bin_data_id))
            })?;

        bdc.data
            .load_limited(crate::model::bin_data::MAX_BIN_DATA_BYTES)
            .ok_or_else(|| bin_data_over_limit_error(bin_data_id))
    }

    /// 컨트롤의 이미지 MIME 타입을 반환한다.
    pub fn get_control_image_mime_native(
        &self,
        section_idx: usize,
        para_idx: usize,
        cell_path: &[(usize, usize, usize)],
        control_idx: usize,
    ) -> Result<String, HwpError> {
        // [Task #1161] cell_path 가 비면 본문, 아니면 셀/글상자 안 문단.
        let para = self.resolve_control_para(section_idx, para_idx, cell_path)?;
        let control = para
            .controls
            .get(control_idx)
            .ok_or_else(|| HwpError::RenderError(format!("컨트롤 {} 범위 초과", control_idx)))?;

        let pic = match control {
            Control::Picture(p) => p,
            _ => {
                return Err(HwpError::RenderError(
                    "Picture 컨트롤이 아닙니다".to_string(),
                ))
            }
        };

        let bin_data_id = pic.image_attr.bin_data_id;
        if bin_data_id == 0 {
            return Err(HwpError::RenderError(
                "이미지 데이터 없음 (bin_data_id=0)".to_string(),
            ));
        }

        let bdc = self
            .document
            .bin_data_content
            .get((bin_data_id - 1) as usize)
            .ok_or_else(|| {
                HwpError::RenderError(format!("바이너리 데이터 {} 범위 초과", bin_data_id))
            })?;

        let bytes = bdc
            .data
            .load_limited(crate::model::bin_data::MAX_BIN_DATA_BYTES)
            .ok_or_else(|| bin_data_over_limit_error(bin_data_id))?;
        Ok(detect_clipboard_image_mime(&bytes).to_string())
    }

    /// BinData ID(1-based)로 이미지 바이너리 데이터를 반환한다.
    pub fn get_bin_data_image_data_native(&self, bin_data_id: u16) -> Result<Vec<u8>, HwpError> {
        if bin_data_id == 0 {
            return Err(HwpError::RenderError(
                "이미지 데이터 없음 (bin_data_id=0)".to_string(),
            ));
        }
        let bdc = self
            .document
            .bin_data_content
            .get((bin_data_id - 1) as usize)
            .ok_or_else(|| {
                HwpError::RenderError(format!("바이너리 데이터 {} 범위 초과", bin_data_id))
            })?;
        bdc.data
            .load_limited(crate::model::bin_data::MAX_BIN_DATA_BYTES)
            .ok_or_else(|| bin_data_over_limit_error(bin_data_id))
    }

    /// BinData ID(1-based)로 이미지 MIME 타입을 반환한다.
    pub fn get_bin_data_image_mime_native(&self, bin_data_id: u16) -> Result<String, HwpError> {
        if bin_data_id == 0 {
            return Err(HwpError::RenderError(
                "이미지 데이터 없음 (bin_data_id=0)".to_string(),
            ));
        }
        let bdc = self
            .document
            .bin_data_content
            .get((bin_data_id - 1) as usize)
            .ok_or_else(|| {
                HwpError::RenderError(format!("바이너리 데이터 {} 범위 초과", bin_data_id))
            })?;
        let bytes = bdc
            .data
            .load_limited(crate::model::bin_data::MAX_BIN_DATA_BYTES)
            .ok_or_else(|| bin_data_over_limit_error(bin_data_id))?;
        Ok(detect_clipboard_image_mime(&bytes).to_string())
    }

    // === 클립보드 HTML 붙여넣기 ===
}

/// 한컴 12.30은 각주·미주에 붙인 떠 있는 그림·도형을 떠 있는 채로 문단 세로·단 가로 기준에 둔다(본문과 함께
/// 움직임). 문단·단 기준으로 놓았던 자리는 지키고, 종이·쪽 기준이었으면 자리 0에 둔다. 글자처럼 취급한 개체와
/// 배치(글 앞·뒤·어울림 등)는 그대로 둔다. `keep_place`가 거짓이면 늘 자리 0에 둔다. 표 칸은 좁아서 지킨 자리가
/// 칸 밖일 수 있다.
pub(super) fn place_floats_in_area(paragraphs: &mut [Paragraph], keep_place: bool) {
    use crate::model::shape::{HorzAlign, HorzRelTo, VertAlign, VertRelTo};
    for paragraph in paragraphs {
        for control in &mut paragraph.controls {
            let common = match control {
                Control::Picture(picture) => &mut picture.common,
                Control::Shape(shape) => shape.common_mut(),
                _ => continue,
            };
            if common.treat_as_char {
                continue;
            }
            // 본문 영역으로 제한하지 않던 개체의 세로 자리도 주석에서는 쓸 수 없다.
            if !(keep_place && common.vert_rel_to == VertRelTo::Para && common.flow_with_text) {
                common.vert_rel_to = VertRelTo::Para;
                common.vert_align = VertAlign::Top;
                common.vertical_offset = 0;
            }
            if !(keep_place && matches!(common.horz_rel_to, HorzRelTo::Column | HorzRelTo::Para)) {
                common.horz_rel_to = HorzRelTo::Column;
                common.horz_align = HorzAlign::Left;
                common.horizontal_offset = 0;
            }
            common.flow_with_text = true;
            common.attr |= 1 << 13;
        }
    }
}

#[cfg(test)]
mod char_shape_inherit_tests {
    use crate::document_core::DocumentCore;
    use crate::model::paragraph::CharShapeRef;

    /// 혼합 글자모양 문단: 텍스트 20자, 글자 인덱스 0~9 는 34, 10~ 는 37.
    fn core_with_mixed_shape_paragraph() -> DocumentCore {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "0123456789abcdefghij")
            .unwrap();
        let para = &mut core.document.sections[0].paragraphs[0];
        // 컨트롤(SectionDef 등)이 UTF-16 앞자리를 차지하므로 경계는 char_offsets 로 계산.
        let boundary = para.char_offsets[10];
        para.char_shapes = vec![
            CharShapeRef {
                start_pos: 0,
                char_shape_id: 34,
            },
            CharShapeRef {
                start_pos: boundary,
                char_shape_id: 37,
            },
        ];
        core
    }

    /// 혼합 문단 offset 12(글자모양 37 구간)에 인라인 표를 만들고 복사하면,
    /// 클립보드 문단은 문단 첫 글자모양(34)이 아니라 컨트롤 앵커 위치의
    /// 글자모양(37)을 가져야 한다.
    #[test]
    fn copy_control_uses_char_shape_at_control_anchor() {
        let mut core = core_with_mixed_shape_paragraph();
        let res = core
            .create_table_ex_native(0, 0, 12, 1, 1, true, None, None)
            .unwrap();
        let ctrl_idx: usize = res
            .split("\"controlIdx\":")
            .nth(1)
            .and_then(|s| s.split([',', '}']).next())
            .and_then(|s| s.trim().parse().ok())
            .unwrap();

        core.copy_control_native(0, 0, &[], ctrl_idx).unwrap();

        let clip_para = core
            .clipboard
            .as_ref()
            .and_then(|c| c.paragraphs.first())
            .expect("클립보드 문단");
        assert_eq!(
            clip_para.char_shapes.first().map(|cs| cs.char_shape_id),
            Some(37),
            "클립보드 문단이 컨트롤 앵커 글자모양(37)이 아닌 값을 가짐"
        );
    }

    /// 혼합 문단 offset 10 에 컨트롤을 붙여넣으면, 컨트롤 아래에 생성되는
    /// 빈 문단은 커서 offset 글자모양(37)을 상속해야 한다.
    #[test]
    fn paste_control_empty_neighbor_inherits_char_shape_at_cursor_offset() {
        let mut core = core_with_mixed_shape_paragraph();
        let res = core
            .create_table_ex_native(0, 0, 12, 1, 1, true, None, None)
            .unwrap();
        let ctrl_idx: usize = res
            .split("\"controlIdx\":")
            .nth(1)
            .and_then(|s| s.split([',', '}']).next())
            .and_then(|s| s.trim().parse().ok())
            .unwrap();
        core.copy_control_native(0, 0, &[], ctrl_idx).unwrap();

        let res = core.paste_control_native(0, 0, 10).unwrap();
        let insert_para_idx: usize = res
            .split("\"paraIdx\":")
            .nth(1)
            .and_then(|s| s.split([',', '}']).next())
            .and_then(|s| s.trim().parse().ok())
            .unwrap();

        let empty_neighbor = &core.document.sections[0].paragraphs[insert_para_idx + 1];
        assert_eq!(
            empty_neighbor
                .char_shapes
                .first()
                .map(|cs| cs.char_shape_id),
            Some(37),
            "붙여넣기 후 빈 이웃 문단이 커서 offset 글자모양(37)이 아닌 값을 상속"
        );
    }
}

/// [#2825] `paste_internal_in_cell_by_path_native` 가 깊이 ≥2 중첩 셀에서도
/// 최내곽 셀 폭으로 재래핑(reflow)하는지 검증한다.
#[cfg(test)]
mod nested_cell_paste_reflow_tests {
    use crate::document_core::{ClipboardData, DocumentCore};
    use crate::model::control::Control;
    use crate::model::document::{Document, Section, SectionDef};
    use crate::model::page::PageDef;
    use crate::model::paragraph::{CharShapeRef, Paragraph};
    use crate::model::table::{Cell, Table};

    /// 바깥 표(셀 폭 5000, 넉넉함) 문단 안에 안쪽 표(셀 폭 200, 좁음)를 중첩시키고,
    /// 안쪽 셀에는 빈 문단 하나만 둔다. path 는 [(outer,0,0),(inner,0,0)].
    fn core_with_nested_narrow_empty_cell() -> (DocumentCore, Vec<(usize, usize, usize)>) {
        let inner_para = Paragraph::default();

        let inner_table = Table {
            row_count: 1,
            col_count: 1,
            cells: vec![Cell {
                row: 0,
                col: 0,
                col_span: 1,
                row_span: 1,
                width: 200, // 최내곽 셀 폭
                paragraphs: vec![inner_para],
                ..Default::default()
            }],
            ..Default::default()
        };

        let mut outer_cell_para = Paragraph::default();
        outer_cell_para
            .controls
            .push(Control::Table(Box::new(inner_table)));
        let inner_ctrl_idx = outer_cell_para.controls.len() - 1;

        let outer_table = Table {
            row_count: 1,
            col_count: 1,
            cells: vec![Cell {
                row: 0,
                col: 0,
                col_span: 1,
                row_span: 1,
                width: 5000, // 바깥 셀은 넉넉히 — 안쪽 셀 폭이 실제 리플로우 기준임을 분리
                paragraphs: vec![outer_cell_para],
                ..Default::default()
            }],
            ..Default::default()
        };

        let mut body_para = Paragraph::default();
        body_para
            .controls
            .push(Control::Table(Box::new(outer_table)));
        let outer_ctrl_idx = body_para.controls.len() - 1;

        let mut section = Section {
            section_def: SectionDef {
                page_def: PageDef {
                    width: 59528,
                    height: 84188,
                    margin_left: 8504,
                    margin_right: 8504,
                    margin_top: 5668,
                    margin_bottom: 4252,
                    margin_header: 4252,
                    margin_footer: 4252,
                    ..Default::default()
                },
                ..Default::default()
            },
            ..Default::default()
        };
        section.paragraphs.push(body_para);
        let mut doc = Document::default();
        doc.sections.push(section);

        let mut core = DocumentCore::new_empty();
        core.document = doc;
        core.composed = vec![Vec::new()];
        core.dirty_sections = vec![true];
        core.dirty_paragraphs = vec![None];
        let path = vec![(outer_ctrl_idx, 0, 0), (inner_ctrl_idx, 0, 0)];
        (core, path)
    }

    /// [#2825] red→green: 40자 텍스트를 내부 클립보드로 채운 뒤 폭 200 최내곽 셀에
    /// 붙여넣으면, 붙여넣기 직후 셀 폭 기준으로 재래핑돼 여러 줄이어야 한다.
    /// 수정 전에는 `paste_internal_in_cell_by_path_native` 가 재래핑을 호출하지
    /// 않아 `line_segs` 가 1줄(insert_text_at 직후 미보정 상태)로 남았다.
    #[test]
    fn paste_in_nested_cell_by_path_reflows_inner_cell() {
        let (mut core, path) = core_with_nested_narrow_empty_cell();
        let text = "A".repeat(40);
        core.clipboard = Some(ClipboardData {
            paragraphs: vec![Paragraph {
                text: text.clone(),
                char_offsets: (0..text.chars().count() as u32).collect(),
                char_count: text.chars().count() as u32,
                char_shapes: vec![CharShapeRef {
                    start_pos: 0,
                    char_shape_id: 0,
                }],
                has_para_text: true,
                ..Default::default()
            }],
            plain_text: text,
            copied_table_text_reflowed: false,
            from_other_document: false,
            moves_history: false,
            resources: None,
        });

        core.paste_internal_in_cell_by_path_native(0, 0, &path, 0)
            .expect("중첩 셀 붙여넣기가 성공해야 함");

        let paras = core.get_cell_paragraphs_mut_by_path(0, 0, &path).unwrap();
        assert!(
            paras[0].line_segs.len() > 1,
            "폭 200 최내곽 셀에 40자를 붙여넣으면 여러 줄로 재래핑돼야 함 (실제 {}줄)",
            paras[0].line_segs.len()
        );
    }
}

#[cfg(test)]
mod clipboard_equation_tests {
    use super::{Control, DocumentCore};

    #[test]
    fn clipped_equation_between_bookmarks_precedes_the_next_character() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가,나").unwrap();
        core.add_bookmark_native(0, 0, 2, "앞").unwrap();
        core.insert_equation_native(0, 0, 2, "x", 1000, 0).unwrap();
        core.add_bookmark_native(0, 0, 2, "뒤").unwrap();
        let source = &core.document.sections[0].paragraphs[0];
        let clipped = super::clip_selection(
            source,
            (2, 0),
            (3, super::ALL_OBJECTS),
            true,
            true,
            (true, true),
        );
        assert_eq!(clipped.text, "나");
        assert!(matches!(
            clipped.controls.as_slice(),
            [
                Control::Bookmark(_),
                Control::Equation(_),
                Control::Bookmark(_)
            ]
        ));
        assert_eq!(clipped.control_text_positions(), [0, 0, 0]);
        assert_eq!(clipped.char_offsets, [24]);
    }

    /// 첫머리의 각주 뒤에서 복사한 메모는 시작과 끝 표지를 하나씩만 담는다.
    #[test]
    fn a_memo_copied_from_behind_its_first_note_closes_once() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가나다").unwrap();
        core.insert_memo_at(0, 0, 0, 2, "저자", "메모").unwrap();
        core.insert_footnote_native(0, 0, 0).unwrap();
        let clipped = super::clip_caret_range(
            &core.document.sections[0].paragraphs[0],
            (0, 1),
            (2, 0),
            true,
            (true, true),
        );
        assert_eq!(clipped.text, "가나");
        assert!(matches!(clipped.controls.as_slice(), [Control::Field(_)]));
        assert_eq!(clipped.field_ranges.len(), 1);
        assert!(clipped.orphan_field_ends.is_empty());
        assert_eq!(clipped.char_offsets, [8, 9]);
    }

    #[test]
    fn inner_html_keeps_the_equation_editable_and_rejects_damaged_metadata() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.split_paragraph_native(0, 0, 0, None).unwrap();
        core.insert_text_native(0, 1, 0, "가나").unwrap();
        core.insert_equation_native(0, 1, 1, "x over 2", 1200, 0x123456)
            .unwrap();
        let html =
            core.inner_paragraph_to_html(&core.document.sections[0].paragraphs[1], 0, None, 0);
        assert!(html.contains("data-rhwp-equation="));
        let file = core.export_file_control_html_native(0, 1, 0).unwrap();
        assert!(file.contains("<!--rhwp-equation:0-->"));
        assert!(!file.contains("data-rhwp-equation="));
        let result = core.parse_html_to_paragraphs(&html, 42000).unwrap();
        assert_eq!(result.len(), 1);
        let p = &result[0];
        assert_eq!(p.text, "가나");
        assert_eq!(p.char_offsets, [0, 9]);
        let [Control::Equation(eq)] = p.controls.as_slice() else {
            panic!("수식이 편집 가능한 상태로 붙지 않았습니다")
        };
        assert_eq!(eq.script, "x over 2");
        assert_eq!(eq.font_size, 1200);
        assert_eq!(eq.color, 0x123456);
        let damaged = html.replace("data-rhwp-equation=\"", "data-rhwp-equation=\"!");
        assert!(core.parse_html_to_paragraphs(&damaged, 42000).is_err());
    }
}

/// [#4412] `table_to_html`(문서 간 복사·붙여넣기 HTML 경로)이 `cell.border_fill_id`를
/// 1-based 보정 없이 `styles.border_styles`(0-based)에 그대로 인덱싱해, 실제 BorderFill보다
/// 한 칸 뒤(id 기준 +1)의 BorderFill 색상이 붙던 결함의 회귀 테스트.
#[cfg(test)]
mod clipboard_border_fill_offset_tests {
    use crate::document_core::DocumentCore;
    use crate::model::style::{BorderFill, BorderLine, BorderLineType, Fill, FillType, SolidFill};
    use crate::model::table::{Cell, Table};

    /// 4방향 동일한 실선 테두리 + 단색 채우기를 갖는 BorderFill을 만든다.
    fn border_fill(border_color: u32, fill_color: u32) -> BorderFill {
        let line = BorderLine {
            line_type: BorderLineType::Solid,
            width: 2,
            color: border_color,
        };
        BorderFill {
            borders: [line, line, line, line],
            fill: Fill {
                fill_type: FillType::Solid,
                solid: Some(SolidFill {
                    background_color: fill_color,
                    pattern_color: 0,
                    pattern_type: -1,
                }),
                ..Default::default()
            },
            ..Default::default()
        }
    }

    /// border_fills = [default0, default1, decoy(회색), REAL(녹/청), decoy2(주황/자홍)].
    /// `cell.border_fill_id = 4`(1-based)는 index 3(REAL)을 가리켜야 하며, 색이 한 칸
    /// 밀려 index 4(decoy2)를 가리키면 안 된다.
    #[test]
    fn table_to_html_uses_correct_border_fill_for_1_based_id() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();

        core.document.doc_info.border_fills = vec![
            border_fill(0x000000, 0x000000), // index 0 → id 1 (default0)
            border_fill(0x000000, 0x000000), // index 1 → id 2 (default1)
            border_fill(0xC0C0C0, 0xC0C0C0), // index 2 → id 3 (decoy, 회색)
            border_fill(0x00FF00, 0xFFFF00), // index 3 → id 4 (REAL, 테두리#00ff00/배경#00ffff)
            border_fill(0x008CFF, 0xFF00FF), // index 4 → id 5 (decoy2, 테두리#ff8c00/배경#ff00ff)
        ];
        core.rebuild_resolved_styles();

        let table = Table {
            row_count: 1,
            col_count: 1,
            cells: vec![Cell {
                row: 0,
                col: 0,
                col_span: 1,
                row_span: 1,
                width: 2000,
                border_fill_id: 4,
                ..Default::default()
            }],
            ..Default::default()
        };

        let html = core.table_to_html(&table);

        assert!(
            html.contains("border-left:0.15mm solid #00ff00"),
            "REAL(id=4, index 3)의 테두리색(#00ff00)이 출력되지 않음:\n{html}"
        );
        assert!(
            html.contains("background-color:#00ffff"),
            "REAL(id=4, index 3)의 배경색(#00ffff)이 출력되지 않음:\n{html}"
        );
        assert!(
            !html.contains("#ff8c00") && !html.contains("#ff00ff"),
            "decoy2(id=5, index 4)의 색상이 한 칸 밀려 출력됨:\n{html}"
        );
    }
}

/// #4413: `paragraph_to_html`이 `para.text`만 읽고 `para.controls`를 보지 않아
/// 표 셀 안의 중첩 표·이미지가 문서 간 복사에서 통째로 사라지던 결함의 회귀 테스트.
#[cfg(test)]
mod cell_control_export_tests {
    use super::MAX_NEST_DEPTH;
    use crate::document_core::DocumentCore;
    use crate::model::control::{Bookmark, Control};
    use crate::model::document::{Document, Section};
    use crate::model::image::{ImageAttr, Picture};
    use crate::model::paragraph::Paragraph;
    use crate::model::shape::CommonObjAttr;
    use crate::model::table::{Cell, Table};

    /// 본문 문단 하나에 표 컨트롤(1x1)을 붙이고, 그 유일한 셀의 문단으로
    /// `outer_cell_para`를 넣는다. 반환값은 (core, parent_para_idx, control_idx, cell_idx).
    fn core_with_body_table(outer_cell_para: Paragraph) -> (DocumentCore, usize, usize, usize) {
        let outer_table = Table {
            row_count: 1,
            col_count: 1,
            cells: vec![Cell {
                row: 0,
                col: 0,
                col_span: 1,
                row_span: 1,
                width: 5000,
                paragraphs: vec![outer_cell_para],
                ..Default::default()
            }],
            ..Default::default()
        };

        let mut body_para = Paragraph::default();
        body_para
            .controls
            .push(Control::Table(Box::new(outer_table)));

        let mut section = Section::default();
        section.paragraphs.push(body_para);
        let mut doc = Document::default();
        doc.sections.push(section);

        let mut core = DocumentCore::new_empty();
        core.document = doc;

        (core, 0, 0, 0)
    }

    fn make_inner_table_with_marker(marker: &str) -> Table {
        let mut inner_para = Paragraph::default();
        inner_para.text = marker.to_string();
        inner_para.char_offsets = (0..inner_para.text.chars().count() as u32).collect();

        Table {
            row_count: 1,
            col_count: 1,
            cells: vec![Cell {
                row: 0,
                col: 0,
                col_span: 1,
                row_span: 1,
                width: 2000,
                paragraphs: vec![inner_para],
                ..Default::default()
            }],
            ..Default::default()
        }
    }

    /// [적대적 검증 대조군] 내부 클립보드(같은 문서)는 원래 셀의 컨트롤을
    /// 보존한다 — 이슈 #4413이 명시한 대조군. `copy_selection_in_cell_native`는
    /// `Paragraph::clone()`으로 셀 문단을 통째로 복사하고, `strip_structural_
    /// controls_for_text_clipboard`가 SectionDef/ColumnDef만 제거하므로
    /// `Control::Table`은 그대로 남는다.
    #[test]
    fn internal_clipboard_preserves_nested_table_in_cell_control_group() {
        let mut outer_cell_para = Paragraph::default();
        outer_cell_para
            .controls
            .push(Control::Table(Box::new(make_inner_table_with_marker(
                "INNERMARK",
            ))));

        let (mut core, parent_para_idx, control_idx, cell_idx) =
            core_with_body_table(outer_cell_para);

        core.copy_selection_in_cell_native(0, parent_para_idx, control_idx, cell_idx, 0, 0, 0, 0)
            .expect("내부 클립보드 복사가 성공해야 함");

        let clip = core.clipboard.as_ref().expect("클립보드가 채워져야 함");
        assert_eq!(clip.paragraphs.len(), 1);
        assert!(
            matches!(clip.paragraphs[0].controls.first(), Some(Control::Table(_))),
            "내부 클립보드(같은 문서 안 복사)는 중첩 표 컨트롤을 보존해야 함(대조군). 실제 controls: {:?}",
            clip.paragraphs[0].controls
        );
    }

    /// #4413 red→green: 셀 문단에 붙은 `Control::Table`(중첩 표)이 셀 내용 HTML
    /// 내보내기에서 사라지면 안 된다. 수정 전에는 `export_selection_in_cell_html_native`가
    /// `paragraph_to_html`만 호출해(controls 미참조) 안쪽 표가 전혀 나타나지 않았다.
    #[test]
    fn nested_table_in_cell_is_exported_to_html() {
        let mut outer_cell_para = Paragraph::default();
        outer_cell_para
            .controls
            .push(Control::Table(Box::new(make_inner_table_with_marker(
                "INNERMARK",
            ))));

        let (core, parent_para_idx, control_idx, cell_idx) = core_with_body_table(outer_cell_para);

        let html = core
            .export_selection_in_cell_html_native(
                0,
                parent_para_idx,
                control_idx,
                cell_idx,
                0,
                0,
                0,
                0,
            )
            .expect("셀 내용 HTML 내보내기가 성공해야 함");

        assert_eq!(
            html.matches("<table").count(),
            1,
            "셀 안 중첩 표가 <table 하나로 내보내져야 함. 실제 HTML: {html}"
        );
        assert!(
            html.contains("INNERMARK"),
            "안쪽 표 셀 텍스트가 내보낸 HTML에 있어야 함. 실제 HTML: {html}"
        );
    }

    /// #4413 red→green, cellPath 버전(#4272): `export_selection_in_cell_html_by_path_native`도
    /// 같은 결함을 공유했다 — cellPath 하나짜리 얕은 셀도 컨트롤을 보지 않았다.
    #[test]
    fn nested_table_in_cell_by_path_is_exported_to_html() {
        let mut outer_cell_para = Paragraph::default();
        outer_cell_para
            .controls
            .push(Control::Table(Box::new(make_inner_table_with_marker(
                "INNERMARK",
            ))));

        let (core, parent_para_idx, control_idx, cell_idx) = core_with_body_table(outer_cell_para);
        let path = vec![(control_idx, cell_idx, 0)];

        let html = core
            .export_selection_in_cell_html_by_path_native(0, parent_para_idx, &path, 0, 0, 0, 0)
            .expect("cellPath 셀 내용 HTML 내보내기가 성공해야 함");

        assert!(
            html.contains("<table"),
            "cellPath 경로로 내보내도 셀 안 중첩 표가 나와야 함. 실제 HTML: {html}"
        );
        assert!(
            html.contains("INNERMARK"),
            "cellPath 경로로 내보내도 안쪽 표 셀 텍스트가 있어야 함. 실제 HTML: {html}"
        );
    }

    /// #4413 red→green: 셀 문단에 붙은 `Control::Picture`(셀 안 이미지)가 셀 내용
    /// HTML 내보내기에서 사라지면 안 된다.
    #[test]
    fn picture_in_cell_is_exported_to_html() {
        let mut outer_cell_para = Paragraph::default();
        outer_cell_para
            .controls
            .push(Control::Picture(Box::new(Picture {
                common: CommonObjAttr {
                    treat_as_char: true,
                    width: 1000,
                    height: 1000,
                    ..Default::default()
                },
                image_attr: ImageAttr {
                    bin_data_id: 1,
                    ..Default::default()
                },
                ..Default::default()
            })));

        let (mut core, parent_para_idx, control_idx, cell_idx) =
            core_with_body_table(outer_cell_para);
        core.document
            .bin_data_content
            .push(crate::model::bin_data::BinDataContent {
                id: 1,
                data: crate::model::bin_data::BinDataBytes::from_shared(vec![
                    0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A,
                ]),
                extension: "png".to_string(),
            });

        let html = core
            .export_selection_in_cell_html_native(
                0,
                parent_para_idx,
                control_idx,
                cell_idx,
                0,
                0,
                0,
                0,
            )
            .expect("셀 내용 HTML 내보내기가 성공해야 함");

        assert!(
            html.contains("<img"),
            "셀 안 이미지가 <img>로 내보내져야 함. 실제 HTML: {html}"
        );
    }

    /// [본문 대조군] 본문(셀 밖) 그림은 애초에 문제가 없었다 — 직접 컨트롤을
    /// 선택해 내보내는 `export_control_html_native` 경로는 셀 순회와 무관하게
    /// 항상 `control_to_html`을 탔다. 위치(셀 안 vs 본문 직접 선택)에 결함이
    /// 국한됨을 확정하는 대조군.
    #[test]
    fn body_level_picture_export_via_control_html_was_already_fine() {
        let pic = Picture {
            common: CommonObjAttr {
                treat_as_char: true,
                width: 1000,
                height: 1000,
                ..Default::default()
            },
            image_attr: ImageAttr {
                bin_data_id: 1,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut body_para = Paragraph::default();
        body_para.controls.push(Control::Picture(Box::new(pic)));

        let mut section = Section::default();
        section.paragraphs.push(body_para);
        let mut doc = Document::default();
        doc.sections.push(section);
        doc.bin_data_content
            .push(crate::model::bin_data::BinDataContent {
                id: 1,
                data: crate::model::bin_data::BinDataBytes::from_shared(vec![
                    0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A,
                ]),
                extension: "png".to_string(),
            });

        let mut core = DocumentCore::new_empty();
        core.document = doc;

        let html = core
            .export_control_html_native(0, 0, &[], 0)
            .expect("본문 컨트롤 HTML 내보내기가 성공해야 함");

        assert!(
            html.contains("<img"),
            "본문에서 직접 선택한 그림은 원래도 <img>로 내보내져야 함. 실제 HTML: {html}"
        );
    }

    /// #4413 수정: `Control::Table`/`Control::Picture` 외의 셀 안 컨트롤(예: 책갈피)은
    /// 아직 지원 대상이 아니다(#4414 소관) — 조용히 버리지 않고 HTML 주석 경고를
    /// 남겨야 한다.
    #[test]
    fn unsupported_cell_control_leaves_warning_comment_not_silent_drop() {
        let mut outer_cell_para = Paragraph::default();
        outer_cell_para
            .controls
            .push(Control::Bookmark(Bookmark::default()));

        let (core, parent_para_idx, control_idx, cell_idx) = core_with_body_table(outer_cell_para);

        let html = core
            .export_selection_in_cell_html_native(
                0,
                parent_para_idx,
                control_idx,
                cell_idx,
                0,
                0,
                0,
                0,
            )
            .expect("셀 내용 HTML 내보내기가 성공해야 함");

        assert!(
            html.contains("<!--") && html.contains("Bookmark"),
            "지원하지 않는 셀 컨트롤은 조용히 버리지 말고 어떤 컨트롤이 생략됐는지 \
             HTML 주석 경고를 남겨야 함. 실제 HTML: {html}"
        );
    }

    /// #4413 수정: 표 중첩 HTML 변환 재귀에 `MAX_NEST_DEPTH` 상한이 실제로 걸린다.
    /// `MAX_NEST_DEPTH + 4`단 깊이로 표를 중첩시키고 최상위에서 내보내면, 가장
    /// 안쪽(마커 포함) 표는 상한을 넘어 렌더링되지 않고 생략 주석만 남아야 한다.
    /// 상한이 없으면 병적으로 깊은 중첩 문서에서 export 재귀가 스택을 태울 수 있다.
    #[test]
    fn nested_table_recursion_is_capped_at_max_depth() {
        const LEVELS: usize = MAX_NEST_DEPTH + 4;

        let mut table = make_inner_table_with_marker("DEEPMARK");
        for _ in 0..LEVELS {
            let mut wrapper_para = Paragraph::default();
            wrapper_para.controls.push(Control::Table(Box::new(table)));
            table = Table {
                row_count: 1,
                col_count: 1,
                cells: vec![Cell {
                    row: 0,
                    col: 0,
                    col_span: 1,
                    row_span: 1,
                    width: 2000,
                    paragraphs: vec![wrapper_para],
                    ..Default::default()
                }],
                ..Default::default()
            };
        }

        let mut body_para = Paragraph::default();
        body_para.controls.push(Control::Table(Box::new(table)));

        let mut section = Section::default();
        section.paragraphs.push(body_para);
        let mut doc = Document::default();
        doc.sections.push(section);

        let mut core = DocumentCore::new_empty();
        core.document = doc;

        let html = core
            .export_control_html_native(0, 0, &[], 0)
            .expect("최상위 표 컨트롤 HTML 내보내기가 성공해야 함");

        assert!(
            !html.contains("DEEPMARK"),
            "깊이 상한을 넘는 가장 안쪽 표는 렌더링되면 안 됨. 실제 HTML: {html}"
        );
        assert!(
            html.contains("깊이 상한"),
            "깊이 상한에 걸리면 생략 사실을 주석으로 남겨야 함. 실제 HTML: {html}"
        );
    }
}

#[cfg(test)]
mod copied_mark_order {
    use super::*;

    fn orders(rest: &mut Vec<char>, from: usize, out: &mut Vec<String>) {
        if from == rest.len() {
            out.push(rest.iter().collect());
        }
        for i in from..rest.len() {
            rest.swap(from, i);
            orders(rest, from + 1, out);
            rest.swap(from, i);
        }
    }

    /// 한 틈에 놓인 표지와 개체를 모든 차례로 놓고 복사한다. 복사본은 담지 않은 자리만 빼고 그 차례 그대로다.
    #[test]
    fn a_copied_piece_keeps_every_order_of_one_gap() {
        let mut gaps = Vec::new();
        orders(&mut "NQS)T[]".chars().collect(), 0, &mut gaps);
        gaps.retain(|gap| gap.find('[') < gap.find(']'));
        assert_eq!(gaps.len(), 2520);
        let copy = |source: &Paragraph, start: usize| {
            let edges = (true, true);
            clip_paragraph_caret_range_for_clipboard(source, (start, 0), (5, 0), edges).spell()
        };
        for gap in gaps {
            let source = Paragraph::spelled(&format!("가(나다{gap}라마바"));
            // 글자 자리 1은 링크의 시작 앞이고 2는 링크 안이라 링크를 담지 않는다.
            assert_eq!(copy(&source, 1), format!("(나다{gap}라마"));
            let cut = gap.replace(')', "");
            assert_eq!(copy(&source, 2), format!("다{cut}라마"));
        }
    }

    /// 구역·단 정의를 빼면 글 가운데와 글 없는 문단에서도 그 자리가 함께 사라진다.
    #[test]
    fn stripping_definitions_leaves_no_slot_behind() {
        for spec in ["DD()", "DD()S", "가나D(다D)라마", "D가(DQ)D나", "가()D"] {
            let mut p = Paragraph::spelled(spec);
            strip_structural_controls_for_text_clipboard(&mut p);
            assert_eq!(p.spell(), spec.replace('D', ""), "{spec}");
        }
    }
}
