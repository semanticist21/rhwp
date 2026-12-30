//! 편집이 지은 중첩 표 칸 글줄이 쪽에서 나뉜 자리를 저장 사본에 한/글처럼 적는다.
//!
//! 한/글 12.30은 쪽 경계에서 "나눔"인 중첩 표의 행을 쪽 바닥의 글줄 사이에서 나누면 다음 쪽
//! 첫 줄의 vpos를 0으로 되감아 저장하고, 그 뒤 줄을 그 원점에서 잇는다. 편집 중인 칸 줄은
//! 이어 둔 채라 다음 편집도 쪽을 새로 나눈다. 저장본에 되감김이 없으면 다시 열 때 그 행이
//! 한/글이 한 쪽에 둔 저장 프레임처럼 보여 통째로 다음 쪽에 넘어간다.
use crate::document_core::DocumentCore;
use crate::model::control::Control;
use crate::model::document::Document;
use crate::model::paragraph::Paragraph;
use crate::model::table::{Table, TablePageBreak};
use crate::renderer::render_tree::{RenderNode, RenderNodeType};
use std::collections::HashMap;

/// 저장 사본에서 쪽 원점으로 되감을 칸 줄: (구역, 본문 문단, 칸까지의 경로, 칸 문단, 줄).
/// 경로 마지막 항목의 칸 문단 번호는 쓰지 않는다. 이미 원점(0)에 있는 줄이면 되감김을 풀어 앞 줄에 잇는다.
pub(crate) type NestedRowPageStart = (usize, usize, Vec<(usize, usize, usize)>, usize, usize);

/// 쪽 원점으로 되감긴 줄.
fn rewound_lines(paragraphs: &[Paragraph]) -> Vec<(usize, usize)> {
    (paragraphs.iter().enumerate())
        .flat_map(|(cell_para_idx, paragraph)| {
            (usize::from(cell_para_idx == 0)..paragraph.line_segs.len())
                .filter(|&line| paragraph.line_segs[line].vertical_pos == 0)
                .map(move |line| (cell_para_idx, line))
        })
        .collect()
}

/// 본문 문단 하나의 표 칸 글을 그린 쪽. 칸까지의 경로마다 (글 조각의 첫 글자 자리, 쪽)을 쪽 순서로 둔다.
/// 처음 물을 때 쪽 그림에서 한 번만 모은다.
type RunPages = Option<HashMap<Vec<(usize, usize, usize)>, Vec<(usize, u32)>>>;

fn collect_run_pages(
    node: &RenderNode,
    host: (usize, usize),
    page: u32,
    out: &mut HashMap<Vec<(usize, usize, usize)>, Vec<(usize, u32)>>,
) {
    if node.node_type.is_page_area() {
        return;
    }
    if let RenderNodeType::TextRun(run) = &node.node_type {
        if let (Some(cell), Some(start)) = (&run.cell_context, run.char_start) {
            if (run.section_index, cell.parent_para_index) == (Some(host.0), host.1)
                && !cell.in_textbox
            {
                let path = (cell.path.iter())
                    .map(|at| (at.control_index, at.cell_index, at.cell_para_index))
                    .collect();
                out.entry(path).or_default().push((start, page));
            }
        }
    }
    for child in &node.children {
        collect_run_pages(child, host, page, out);
    }
}

/// 칸 줄이 위에서 아래로만 이어지는가(되감김이 이미 있는 칸은 그 원점을 그대로 둔다).
fn continuous_lines(paragraphs: &[Paragraph]) -> bool {
    let mut previous = i32::MIN;
    paragraphs.iter().all(|paragraph| {
        !paragraph.line_segs.is_empty()
            && paragraph.line_segs.iter().all(|line| {
                let ok = line.vertical_pos >= previous;
                previous = line.vertical_pos;
                ok
            })
    })
}

impl DocumentCore {
    pub(crate) fn nested_row_page_starts(&self) -> Vec<NestedRowPageStart> {
        let mut starts = Vec::new();
        let edited = self.effective_layout_profile().session_edited();
        for (section_idx, section) in self.document.sections.iter().enumerate() {
            for (para_idx, paragraph) in section.paragraphs.iter().enumerate() {
                let mut pages = None;
                for (control_idx, control) in paragraph.controls.iter().enumerate() {
                    if let Control::Table(table) = control {
                        self.collect_nested_row_page_starts(
                            (section_idx, para_idx),
                            table,
                            edited,
                            &mut vec![(control_idx, 0, 0)],
                            &mut pages,
                            &mut starts,
                        );
                    }
                }
            }
        }
        starts
    }

    fn collect_nested_row_page_starts(
        &self,
        host: (usize, usize),
        table: &Table,
        edited: bool,
        path: &mut Vec<(usize, usize, usize)>,
        pages: &mut RunPages,
        starts: &mut Vec<NestedRowPageStart>,
    ) {
        // 편집한 행 뒤의 행도 화면에서 글줄 사이로 나뉘므로 그 자리를 함께 적는다.
        let first_edited_row = table
            .cells
            .iter()
            .filter(|cell| cell.paragraphs.iter().any(|p| p.cell_lines_edited))
            .map(|cell| cell.row)
            .min();
        for (cell_idx, cell) in table.cells.iter().enumerate() {
            path.last_mut().expect("경로는 표마다 한 항목").1 = cell_idx;
            // 편집한 칸은 다시 지은 문단부터 줄이 이어진다(그 앞의 저장 되감김은 그대로 둔다).
            let first =
                cell.paragraphs
                    .iter()
                    .position(|p| p.cell_lines_edited)
                    .or(first_edited_row
                        .is_some_and(|row| cell.row > row)
                        .then_some(0));
            if let Some(first) = first.filter(|&first| {
                path.len() > 1
                    && !table.common.treat_as_char
                    && table.layout_page_break() == TablePageBreak::RowBreak
                    && continuous_lines(&cell.paragraphs[first..])
            }) {
                let mut found = Vec::new();
                self.collect_cell_page_starts(
                    host,
                    path,
                    &cell.paragraphs,
                    first,
                    pages,
                    &mut found,
                );
                // 이미 원점에 있는 줄은 고칠 것이 없다. 남기면 되감김을 풀라는 뜻이 된다.
                starts.extend(
                    found.into_iter().filter(|start| {
                        cell.paragraphs[start.3].line_segs[start.4].vertical_pos != 0
                    }),
                );
            } else if edited
                && path.len() == 1
                && self.table_text_reflowed_path_exists(host.0, host.1, path[0].0)
                && cell
                    .paragraphs
                    .iter()
                    .all(crate::renderer::cell_paragraph_keeps_stored_line_frame)
            {
                // 줄을 넣어 쪽이 밀린 본문 표 글 칸의 옛 되감김은 쪽 가운데에 온다. 남겨 두면 다시 열 때 그 줄에서 쪽을
                // 끊는다. 한/글처럼 새 쪽의 첫 줄도 적는다. 칸 나누기처럼 화면이 저장 쪽 자리를 그대로 따르는 표는
                // 고치지 않는다. 고치지 않은 표 안의 한 행 표는 바깥 칸의 쪽 자리와 함께 저장된 그대로 둔다. 안쪽
                // 되감김만 풀면 바깥 칸이 쪽 끝이라고 적은 자리에 그 행이 통째로 남아 마지막 줄이 잘린다.
                let rewound = rewound_lines(&cell.paragraphs);
                let mut kept = Vec::new();
                if !rewound.is_empty()
                    && self
                        .collect_cell_page_starts(host, path, &cell.paragraphs, 0, pages, &mut kept)
                        .is_some()
                {
                    let stale = (rewound.into_iter())
                        .filter(|&(para, line)| !kept.iter().any(|k| (k.3, k.4) == (para, line)));
                    starts.extend(
                        stale.map(|(para, line)| (host.0, host.1, path.to_vec(), para, line)),
                    );
                    starts.extend(kept.into_iter().filter(|start| {
                        cell.paragraphs[start.3].line_segs[start.4].vertical_pos != 0
                    }));
                }
            }
            for (cell_para_idx, paragraph) in cell.paragraphs.iter().enumerate() {
                for (control_idx, control) in paragraph.controls.iter().enumerate() {
                    if let Control::Table(child) = control {
                        path.last_mut().expect("경로는 표마다 한 항목").2 = cell_para_idx;
                        path.push((control_idx, 0, 0));
                        self.collect_nested_row_page_starts(
                            host, child, edited, path, pages, starts,
                        );
                        path.pop();
                    }
                }
            }
        }
    }

    /// 칸 줄마다 놓인 쪽을 쪽 그림에서 읽어, `first` 문단부터 앞 줄보다 뒤 쪽에서 시작하는 줄을 모은다.
    /// 자리를 읽지 못한 줄이 있으면 거기서 멈추고 None이다.
    fn collect_cell_page_starts(
        &self,
        (section_idx, para_idx): (usize, usize),
        path: &[(usize, usize, usize)],
        paragraphs: &[Paragraph],
        first: usize,
        pages: &mut RunPages,
        starts: &mut Vec<NestedRowPageStart>,
    ) -> Option<()> {
        let pages = pages.get_or_insert_with(|| {
            let mut out = HashMap::new();
            for page in self
                .find_pages_for_paragraph(section_idx, para_idx)
                .unwrap_or_default()
            {
                if let Ok(tree) = self.shared_page_tree_cached(page) {
                    collect_run_pages(&tree.root, (section_idx, para_idx), page, &mut out);
                }
            }
            out
        });
        let mut at = path.to_vec();
        let mut previous_page = None;
        for (cell_para_idx, paragraph) in paragraphs.iter().enumerate() {
            at.last_mut()?.2 = cell_para_idx;
            let runs = pages.get(&at);
            for (line_idx, line) in paragraph.line_segs.iter().enumerate() {
                let char_at = |start: u32| {
                    paragraph
                        .char_offsets
                        .iter()
                        .position(|&offset| offset >= start)
                        .unwrap_or(paragraph.char_offsets.len())
                };
                let line_start = char_at(line.text_start);
                let line_end = paragraph
                    .line_segs
                    .get(line_idx + 1)
                    .map_or(paragraph.char_offsets.len(), |next| {
                        char_at(next.text_start)
                    });
                // 줄바꿈 자리의 캐럿은 앞 줄 끝에 놓인다. 쪽을 넘긴 첫 줄을 그 머리로 읽으면 앞 쪽으로
                // 읽혀 되감김이 한 줄 늦게 적힌다. 글자가 있는 줄은 첫 글자 뒤에서 읽는다.
                let char_offset = if line_idx > 0 && line_start < line_end {
                    line_start + 1
                } else {
                    line_start
                };
                let drawn = crate::document_core::text_to_logical_offset;
                let (from, to) = (drawn(paragraph, line_start), drawn(paragraph, line_end));
                let page = runs
                    .and_then(|runs| {
                        runs.iter()
                            .filter(|&&(start, _)| (from..to.max(from + 1)).contains(&start))
                            .map(|&(_, page)| u64::from(page))
                            .min()
                    })
                    // 글 조각이 없는 줄(표만 든 줄)은 캐럿 자리로 읽는다.
                    .or_else(|| {
                        let entries: Vec<_> = at.iter().map(|(control, cell, cell_para)| {
                            format!(r#"{{"controlIndex":{control},"cellIndex":{cell},"cellParaIndex":{cell_para}}}"#)
                        }).collect();
                        self.get_cursor_rect_by_path_native(
                            section_idx,
                            para_idx,
                            &format!("[{}]", entries.join(",")),
                            drawn(paragraph, char_offset),
                        )
                        .ok()
                        .and_then(|rect| serde_json::from_str::<serde_json::Value>(&rect).ok())
                        .and_then(|rect| rect["pageIndex"].as_u64())
                    })?;
                if cell_para_idx >= first && previous_page.is_some_and(|previous| page > previous) {
                    starts.push((
                        section_idx,
                        para_idx,
                        path.to_vec(),
                        cell_para_idx,
                        line_idx,
                    ));
                }
                previous_page = Some(page);
            }
        }
        Some(())
    }

    /// 저장 사본에서 쪽마다 그 쪽 첫 칸 줄을 원점(0)으로 두고 다음 쪽 첫 줄 앞까지 같은 만큼 올린다.
    pub(crate) fn write_nested_row_page_starts(
        document: &mut Document,
        starts: &[NestedRowPageStart],
    ) {
        let mut index = 0;
        while index < starts.len() {
            let (section_idx, para_idx, path, _, _) = &starts[index];
            let same_cell = starts[index..]
                .iter()
                .take_while(|(s, p, other, _, _)| {
                    s == section_idx && p == para_idx && other == path
                })
                .count();
            let cell_starts: Vec<(usize, usize)> = starts[index..index + same_cell]
                .iter()
                .map(|&(_, _, _, cell_para, line)| (cell_para, line))
                .collect();
            if let Some(paragraphs) = cell_paragraphs_mut(document, *section_idx, *para_idx, path) {
                let mut delta = 0;
                let mut end = 0;
                for (cell_para_idx, paragraph) in paragraphs.iter_mut().enumerate() {
                    for (line_idx, line) in paragraph.line_segs.iter_mut().enumerate() {
                        if cell_starts.contains(&(cell_para_idx, line_idx)) {
                            delta = match line.vertical_pos {
                                0 => -end,
                                stored => stored,
                            };
                        } else if line.vertical_pos == 0 {
                            delta = 0;
                        }
                        line.vertical_pos -= delta;
                        end = line.vertical_pos + line.line_height + line.line_spacing;
                    }
                }
            }
            index += same_cell;
        }
    }
}

fn cell_paragraphs_mut<'a>(
    document: &'a mut Document,
    section_idx: usize,
    para_idx: usize,
    path: &[(usize, usize, usize)],
) -> Option<&'a mut Vec<Paragraph>> {
    let mut paragraph = document
        .sections
        .get_mut(section_idx)?
        .paragraphs
        .get_mut(para_idx)?;
    let (last, outer) = path.split_last()?;
    for &(control, cell, cell_para) in outer {
        let Control::Table(table) = paragraph.controls.get_mut(control)? else {
            return None;
        };
        paragraph = table.cells.get_mut(cell)?.paragraphs.get_mut(cell_para)?;
    }
    let Control::Table(table) = paragraph.controls.get_mut(last.0)? else {
        return None;
    };
    Some(&mut table.cells.get_mut(last.1)?.paragraphs)
}
