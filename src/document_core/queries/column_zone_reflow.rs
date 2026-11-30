//! 구역 단 사이 간격을 바꾼 다단 영역의 저장 줄 위치를 한컴 12.30처럼 다시 나눈다.
use crate::document_core::DocumentCore;
use crate::model::control::Control;
use crate::model::page::ColumnType;
use crate::model::paragraph::{ColumnBreakType, Paragraph};
use crate::renderer::pagination::PageItem;
use crate::renderer::render_tree::{RenderNode, RenderNodeType};
use crate::renderer::style_resolver::ResolvedStyleSet;

/// 글만 든 다단 영역: 문단 `start..end`, 단 수, 마지막 쪽에서 단마다 고르게 나누는지.
struct ColumnZone {
    start: usize,
    end: usize,
    columns: usize,
    balance: bool,
}

/// 영역 흐름의 줄: (문단, 줄, 흐름 위끝 HU, 줄 높이 HU).
type FlowLine = (usize, usize, i32, i32);

impl DocumentCore {
    /// 구역 단 사이 간격이 바뀌면 다단 영역의 위끝이 움직여, 한컴이 옛 간격으로 나눈 저장 줄의
    /// 단·쪽 넘김(영역 안 줄 세로 위치 되감김)이 맞지 않는다. 한컴 12.30은 다시 나눈다. 영역 줄을
    /// 그 쪽 남은 높이로 단마다 채우고, 남은 줄이 한 쪽에 다 들면 단마다 고르게 나눈다(shortcut.hwp
    /// 간격 0·5669 인쇄와 간격 0으로 다시 저장한 줄 위치). 저장 줄 위치는 영역(단) 위끝 기준이므로
    /// 앞 영역부터 다시 나누고, 다시 조판한 쪽에서 다음 영역의 위끝을 읽는다.
    pub(crate) fn reflow_column_zone_ladders(&mut self, section_idx: usize) {
        let zones = column_zones(
            &self.document.sections[section_idx].paragraphs,
            &self.styles,
        );
        for zone in zones {
            let Some((first_room, page_room)) = self.zone_room_hu(section_idx, zone.start) else {
                continue;
            };
            let lines = zone_flow_lines(
                &self.document.sections[section_idx].paragraphs,
                &zone,
                &self.styles,
                self.dpi,
            );
            let ladder =
                hancom_column_ladder(&lines, zone.columns, first_room, page_room, zone.balance);
            let paragraphs = &mut self.document.sections[section_idx].paragraphs;
            let mut changed = false;
            for (&(para, line, ..), vpos) in lines.iter().zip(ladder) {
                let seg = &mut paragraphs[para].line_segs[line];
                changed |= seg.vertical_pos != vpos;
                seg.vertical_pos = vpos;
            }
            if changed {
                self.mark_section_dirty(section_idx);
                self.paginate();
            }
        }
    }

    /// 영역 첫 줄을 놓은 쪽에서 그 줄 위끝부터 본문 아래끝까지의 높이와 본문 높이(HU).
    fn zone_room_hu(&self, section_idx: usize, start: usize) -> Option<(i32, i32)> {
        let offset: usize = self.pagination[..section_idx]
            .iter()
            .map(|result| result.pages.len())
            .sum();
        let (local, page) = self
            .pagination
            .get(section_idx)?
            .pages
            .iter()
            .enumerate()
            .find(|(_, page)| {
                page.column_contents.iter().any(|column| {
                    column.items.iter().any(|item| match item {
                        PageItem::FullParagraph { para_index } => *para_index == start,
                        PageItem::PartialParagraph {
                            para_index,
                            start_line,
                            ..
                        } => *para_index == start && *start_line == 0,
                        _ => false,
                    })
                })
            })?;
        let tree = self.build_page_render_tree((offset + local) as u32).ok()?;
        fn first_line_top(node: &RenderNode, section: usize, para: usize) -> Option<f64> {
            if let RenderNodeType::TextLine(line) = &node.node_type {
                if line.para_index == Some(para)
                    && line.line_index == Some(0)
                    && line.section_index.is_none_or(|index| index == section)
                {
                    return Some(node.bbox.y);
                }
            }
            node.children
                .iter()
                .find_map(|child| first_line_top(child, section, para))
        }
        let top = first_line_top(&tree.root, section_idx, start)?;
        let body = &page.layout.body_area;
        let hu = |px: f64| (px * 7200.0 / self.dpi).round() as i32;
        Some((hu(body.y + body.height - top), hu(body.height)))
    }
}

/// 구역의 글만 든 다단 영역. 영역 안 단·쪽 나누기, 개체, 묶음 제약이 있는 영역은 한컴의 저장 줄을 둔다.
fn column_zones(paragraphs: &[Paragraph], styles: &ResolvedStyleSet) -> Vec<ColumnZone> {
    let opens_zone = |para: &Paragraph| {
        matches!(
            para.column_type,
            ColumnBreakType::MultiColumn | ColumnBreakType::Section
        ) || para
            .controls
            .iter()
            .any(|ctrl| matches!(ctrl, Control::ColumnDef(_)))
    };
    let mut zones = Vec::new();
    for (start, para) in paragraphs.iter().enumerate() {
        let Some(def) = para.controls.iter().find_map(|ctrl| match ctrl {
            Control::ColumnDef(def) => Some(def),
            _ => None,
        }) else {
            continue;
        };
        if def.column_count < 2 || def.column_type == ColumnType::Parallel {
            continue;
        }
        let end = (start + 1..paragraphs.len())
            .find(|&index| opens_zone(&paragraphs[index]))
            .unwrap_or(paragraphs.len());
        let plain = paragraphs[start..end].iter().enumerate().all(|(at, para)| {
            !para.line_segs.is_empty()
                && (at == 0 || para.column_type == ColumnBreakType::None)
                && para
                    .controls
                    .iter()
                    .all(|ctrl| matches!(ctrl, Control::ColumnDef(_) | Control::SectionDef(_)))
                && styles
                    .para_styles
                    .get(para.para_shape_id as usize)
                    .is_some_and(|style| {
                        !style.keep_with_next && !style.keep_lines && !style.widow_orphan
                    })
        });
        if plain {
            zones.push(ColumnZone {
                start,
                end,
                columns: usize::from(def.column_count),
                // 배분 단은 늘, 일반 단은 다음 단 정의가 닫을 때 고르게 나눈다.
                balance: def.column_type == ColumnType::Distribute || end < paragraphs.len(),
            });
        }
    }
    zones
}

/// 영역 줄을 한 단에 이어 놓은 흐름 위치. 저장 줄이 되감기는 자리(옛 단·쪽 넘김)는 앞 줄 높이와
/// 줄 간격(문단이 바뀌면 문단 뒤·앞 간격까지)만큼 잇는다.
fn zone_flow_lines(
    paragraphs: &[Paragraph],
    zone: &ColumnZone,
    styles: &ResolvedStyleSet,
    dpi: f64,
) -> Vec<FlowLine> {
    let spacing = |para: &Paragraph, after: bool| {
        styles
            .para_styles
            .get(para.para_shape_id as usize)
            .map_or(0, |style| {
                let px = if after {
                    style.spacing_after
                } else {
                    style.spacing_before
                };
                (px * 7200.0 / dpi).round() as i32
            })
    };
    let mut lines: Vec<FlowLine> = Vec::new();
    for (index, para) in paragraphs
        .iter()
        .enumerate()
        .take(zone.end)
        .skip(zone.start)
    {
        for (line, seg) in para.line_segs.iter().enumerate() {
            let top = lines
                .last()
                .map_or(0, |&(prev_para, prev_line, prev_top, _)| {
                    let prev = &paragraphs[prev_para].line_segs[prev_line];
                    let step = seg.vertical_pos - prev.vertical_pos;
                    if step > 0 {
                        return prev_top + step;
                    }
                    let gap = if prev_para == index {
                        0
                    } else {
                        spacing(&paragraphs[prev_para], true) + spacing(para, false)
                    };
                    prev_top + prev.line_height + prev.line_spacing + gap
                });
            lines.push((index, line, top, seg.line_height));
        }
    }
    lines
}

/// 영역 흐름 줄 (.., 위끝, 높이)을 한컴처럼 단·쪽에 나눈 각 줄의 단 상대 세로 위치.
/// 첫 쪽은 `first_room`, 다음 쪽부터는 `page_room` 높이에 줄 아래끝(줄 간격 제외)이 들면 그 단에 둔다.
/// 남은 줄이 그 쪽 단들에 다 들고 `balance`면 모든 줄이 드는 가장 낮은 단 높이로 고르게 나눈다.
fn hancom_column_ladder(
    lines: &[FlowLine],
    columns: usize,
    first_room: i32,
    page_room: i32,
    balance: bool,
) -> Vec<i32> {
    // `from` 줄부터 `limit` 높이 단 하나에 드는 줄 다음 자리. 단 첫 줄은 늘 든다.
    let fill = |from: usize, limit: i32| {
        let origin = lines[from].2;
        (from + 1..lines.len())
            .find(|&index| lines[index].2 - origin + lines[index].3 > limit)
            .unwrap_or(lines.len())
    };
    let place = |from: usize, limit: i32| {
        let mut starts = Vec::new();
        let mut index = from;
        while index < lines.len() && starts.len() < columns {
            starts.push(index);
            index = fill(index, limit);
        }
        (starts, index)
    };
    let mut ladder = vec![0; lines.len()];
    let (mut start, mut room) = (0, first_room);
    while start < lines.len() {
        let (mut starts, mut end) = place(start, room);
        if end == lines.len() && balance {
            let origin = lines[start].2;
            if let Some(height) = lines[start..]
                .iter()
                .map(|line| line.2 - origin + line.3)
                .find(|&height| place(start, height).1 == lines.len())
            {
                (starts, end) = place(start, height);
            }
        }
        for (at, &column) in starts.iter().enumerate() {
            let until = starts.get(at + 1).copied().unwrap_or(end);
            let origin = lines[column].2;
            for (slot, line) in ladder[column..until].iter_mut().zip(&lines[column..until]) {
                *slot = line.2 - origin;
            }
        }
        start = end;
        room = page_room;
    }
    ladder
}
