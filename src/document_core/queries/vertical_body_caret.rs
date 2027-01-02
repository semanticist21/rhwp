//! 세로쓰기 구역 본문의 캐럿·세로 이동·선택·누르기와, 세로쓰기 칸·글상자까지 함께 쓰는 줄(열) 고르기.
//!
//! 세로 본문은 글자마다 런 하나로 세워 그린다(`renderer::layout::vertical_body`). 그래서 캐럿은
//! 그 글자 칸 위 변의 가로 막대이고(한컴 12.30처럼), 폭은 그 열(세운 줄)의 폭이다. 열 사이 이동은
//! 논리 줄 이동이다: 다음 줄은 왼쪽 열이고, 열 안의 세로 자리(`preferredX` 자리에 실은 y)를 지킨다.
use super::super::helpers::{json_f64, navigable_text_len};
use super::cursor_nav::LineCursorHit;
use crate::document_core::native_interaction::{NativeInteractionBounds, NativeSelectionRect};
use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::renderer::render_tree::{RenderNode, RenderNodeType};

/// 세운 본문 글자 하나. `x`·`w`는 그 글자가 놓인 열, `y`·`h`는 글자 칸이다.
#[derive(Clone, Copy, Debug)]
struct Glyph {
    page: u32,
    para: usize,
    offset: usize,
    empty: bool,
    x: f64,
    w: f64,
    y: f64,
    h: f64,
}

/// 캐럿 자리: 쪽, 막대 왼쪽 끝 (x, y), 막대 폭, 그 자리 글자 칸의 세로 길이.
#[derive(Clone, Copy, Debug)]
pub(crate) struct VerticalCaret {
    pub page: u32,
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

impl VerticalCaret {
    pub(crate) fn json(&self) -> String {
        format!(
            "{{\"pageIndex\":{},\"x\":{:.1},\"y\":{:.1},\"height\":{:.1},\"width\":{:.1},\"vertical\":true}}",
            self.page, self.x, self.y, self.h, self.w
        )
    }

    /// 캐럿이 든 칸의 안쪽 (x, y, 폭, 높이)을 더한 꼴.
    pub(crate) fn json_in_cell(&self, cell: Option<(f64, f64, f64, f64)>) -> String {
        let mut json = self.json();
        if let Some((x, y, w, h)) = cell {
            json.pop();
            json += &format!(
                ",\"cellBounds\":{{\"x\":{x:.1},\"y\":{y:.1},\"w\":{w:.1},\"h\":{h:.1}}}}}"
            );
        }
        json
    }
}

/// 줄 이동이 지키려는 자리. 가로 줄에서는 `x`가, 세로쓰기 열에서는 `y`가 가까운 글자로 간다.
#[derive(Clone, Copy, Debug)]
pub(crate) struct LineAim {
    pub x: f64,
    pub y: f64,
}

const FAR: f64 = 1.0e12;

impl LineAim {
    /// 줄의 처음이나 끝.
    pub(crate) fn edge(at_end: bool) -> Self {
        let far = if at_end { FAR } else { -FAR };
        Self { x: far, y: far }
    }

    /// 가로 줄에서 떠난다. 세로쓰기 칸에는 온 쪽에서 들어간다. 위에서 오면 열 처음, 아래에서 오면 열 끝이다.
    pub(crate) fn from_row(x: f64, delta: i32) -> Self {
        Self {
            x,
            y: if delta < 0 { FAR } else { -FAR },
        }
    }

    /// 세로쓰기 열의 캐럿 `(x, y)`에서 떠난다. 이어 옮기던 자리(`preferred`, 없으면 음수)는 y다.
    pub(crate) fn from_column((x, y): (f64, f64), preferred: f64) -> Self {
        Self {
            x,
            y: if preferred < 0.0 { y } else { preferred },
        }
    }

    /// 닿은 줄에서 이어 옮길 자리. 가로 줄에서 온 쪽으로만 들어간 열은 닿은 캐럿의 y(`caret_y`)를 지킨다.
    pub(crate) fn preferred(self, vertical: bool, caret_y: f64) -> f64 {
        match vertical {
            false => self.x,
            true if self.y.abs() >= FAR => caret_y,
            true => self.y,
        }
    }
}

fn collect(
    node: &RenderNode,
    sec: usize,
    page: u32,
    line: Option<(f64, f64)>,
    out: &mut Vec<Glyph>,
) {
    match &node.node_type {
        // 머리말·꼬리말·바탕쪽·각주는 본문 문단 번호를 섞지 않는다.
        RenderNodeType::Header
        | RenderNodeType::Footer
        | RenderNodeType::MasterPage
        | RenderNodeType::FootnoteArea => return,
        RenderNodeType::TextRun(run)
            if run.is_vertical && run.cell_context.is_none() && run.section_index == Some(sec) =>
        {
            if let (Some(para), Some(offset), Some((x, w))) = (run.para_index, run.char_start, line)
            {
                out.push(Glyph {
                    page,
                    para,
                    offset,
                    empty: run.text.is_empty(),
                    x,
                    w,
                    y: node.bbox.y,
                    h: node.bbox.height,
                });
            }
        }
        _ => {}
    }
    let line = match node.node_type {
        RenderNodeType::TextLine(_) => Some((node.bbox.x, node.bbox.width)),
        _ => line,
    };
    for child in &node.children {
        collect(child, sec, page, line, out);
    }
}

/// 글자 목록에서 캐럿 자리. 그 자리 글자의 칸 위 변, 없으면(문단·열 끝) 앞 글자 칸 아래 변이다.
fn caret_in(glyphs: &[Glyph], para: usize, offset: usize) -> Option<VerticalCaret> {
    let at = |g: &Glyph, y: f64| VerticalCaret {
        page: g.page,
        x: g.x,
        y,
        w: g.w,
        // 빈 문단은 칸 높이가 없으므로 열 폭(글자 크기)을 쓴다.
        h: if g.h > 0.0 { g.h } else { g.w },
    };
    let mine = || glyphs.iter().filter(|g| g.para == para);
    mine()
        .find(|g| g.offset == offset)
        .map(|g| at(g, g.y))
        .or_else(|| {
            mine()
                .rfind(|g| !g.empty && g.offset + 1 == offset)
                .map(|g| at(g, g.y + g.h))
        })
}

/// 고른 글자 칸을 열마다 한 상자로 잇는다. 정렬과 자간이 벌린 글자 사이도 칠해진다. 빈칸과 눕힌 영문은 칸 폭이
/// 달라, 같은 쪽에서 좁은 쪽의 가운데가 다른 쪽 안에 들면 한 열로 보고 둘을 다 덮는다.
pub(crate) fn join_columns(rects: Vec<NativeSelectionRect>) -> Vec<NativeSelectionRect> {
    let mut joined: Vec<NativeSelectionRect> = Vec::new();
    for rect in rects {
        let next = rect.bounds;
        match joined.last_mut().filter(|last| {
            let b = &last.bounds;
            let (narrow, wide) = if b.width < next.width {
                (b, &next)
            } else {
                (&next, b)
            };
            let center = narrow.x + narrow.width / 2.0;
            last.page == rect.page && center > wide.x && center < wide.x + wide.width
        }) {
            Some(last) => {
                let b = &mut last.bounds;
                let right = (b.x + b.width).max(next.x + next.width);
                let bottom = (b.y + b.height).max(next.y + next.height);
                b.x = b.x.min(next.x);
                b.y = b.y.min(next.y);
                b.width = right - b.x;
                b.height = bottom - b.y;
            }
            None => joined.push(rect),
        }
    }
    joined
}

/// 누른 자리에 가장 가까운 열의 가장 가까운 글자 칸 번호와, 그 칸의 아래 반(뒤 자리)인지. 글자 사이가
/// 벌어져 있어도 누른 열을 벗어나지 않는다. `boxes`는 (왼쪽, 위, 폭, 높이)다.
pub(crate) fn nearest_in_column(
    boxes: &[(f64, f64, f64, f64)],
    x: f64,
    y: f64,
) -> Option<(usize, bool)> {
    let center = |b: &(f64, f64, f64, f64)| b.0 + b.2 / 2.0;
    let column = boxes
        .iter()
        .map(center)
        .min_by(|a, b| (x - a).abs().total_cmp(&(x - b).abs()))?;
    let away = |b: &(f64, f64, f64, f64)| (b.1 - y).max(y - b.1 - b.3).max(0.0);
    let (index, b) = boxes
        .iter()
        .enumerate()
        .filter(|(_, b)| (center(b) - column).abs() < 0.5)
        .min_by(|(_, a), (_, b)| away(a).total_cmp(&away(b)))?;
    Some((index, y > b.1 + b.3 / 2.0))
}

impl DocumentCore {
    /// 본문이 세로쓰기인 구역인지(쪽 > 글자 방향 설정).
    pub(crate) fn body_is_vertical(&self, sec: usize) -> bool {
        self.document
            .sections
            .get(sec)
            .is_some_and(|s| s.section_def.text_direction != 0)
    }

    /// 경로 끝 칸·글상자의 글이 세로쓰기인가. 주석·머리말·꼬리말의 글은 여기서 가로로 본다.
    pub(crate) fn path_writes_in_columns(
        &self,
        sec: usize,
        parent: usize,
        path: &[(usize, usize, usize)],
    ) -> bool {
        self.resolve_innermost_cell_metrics(sec, parent, path)
            .is_some_and(|metrics| metrics.text_direction != 0)
    }

    /// 본문(`None`)이나 본문 표 칸·글상자의 글이 세로쓰기인가.
    pub(crate) fn writes_vertically(
        &self,
        sec: usize,
        cell: Option<(usize, usize, usize, usize)>,
    ) -> bool {
        match cell {
            Some((parent, control, cell, index)) => {
                self.path_writes_in_columns(sec, parent, &[(control, cell, index)])
            }
            None => self.body_is_vertical(sec),
        }
    }

    /// 세로쓰기 한 줄(열)의 캐럿 자리. 본문은 `para`, 칸·글상자는 `owner`(바깥 문단, 경로)의 줄이다. 가로 글이면
    /// None. 자동으로 나뉜 열의 끝은 글자 자리가 다음 열 처음과 같으므로 그 열의 끝 글자 아래를 마지막에 더하고
    /// 참을 함께 준다.
    fn vertical_line_carets(
        &self,
        sec: usize,
        para: usize,
        owner: Option<(usize, &[(usize, usize, usize)])>,
        (start, end): (usize, usize),
    ) -> Option<(Vec<(usize, VerticalCaret)>, bool)> {
        let text = match owner {
            Some((parent, path)) if self.path_writes_in_columns(sec, parent, path) => {
                self.resolve_paragraph_by_path(sec, parent, path).ok()?
            }
            None if self.body_is_vertical(sec) => self.get_render_paragraph_ref(sec, para).ok()?,
            _ => return None,
        };
        let glyphs = match owner {
            Some(_) => Vec::new(),
            None => self.vertical_glyphs(sec, para),
        };
        let caret = |offset: usize| match owner {
            None => caret_in(&glyphs, para, offset),
            Some((parent, path)) => {
                let (page, rect) = self
                    .locate_cell_cursor(sec, parent, path, offset, None, None)
                    .ok()?;
                Some(VerticalCaret {
                    page,
                    x: json_f64(&rect, "x")?,
                    y: json_f64(&rect, "y")?,
                    h: json_f64(&rect, "height")?,
                    w: json_f64(&rect, "width").unwrap_or(0.0),
                })
            }
        };
        // 강제 줄바꿈으로 끝난 열의 끝은 줄바꿈 글자 앞이고, 다음 열과 자리가 다르다.
        let last = Self::compute_line_info_struct(text, start)
            .map_or(end, |line| line.char_end.clamp(start, end));
        let wrapped = last == end && end > start && end < navigable_text_len(text);
        let mut carets: Vec<_> = (start..=if wrapped { end - 1 } else { last })
            .filter_map(|offset| Some((offset, caret(offset)?)))
            .collect();
        if let (true, Some(&(_, near))) = (wrapped, carets.last()) {
            let y = near.y + near.h;
            carets.push((end, VerticalCaret { y, ..near }));
        }
        Some((carets, wrapped))
    }

    /// 세로쓰기 줄(열)에서 `y`에 가장 가까운 자리. 나뉜 열의 끝은 다음 열로 읽히므로 고르지 않는다. 그린 글자가
    /// 없으면 줄 처음이다.
    pub(crate) fn vertical_line_hit(
        &self,
        sec: usize,
        para: usize,
        owner: Option<(usize, &[(usize, usize, usize)])>,
        range: (usize, usize),
        y: f64,
    ) -> Option<LineCursorHit> {
        let (mut carets, wrapped) = self.vertical_line_carets(sec, para, owner, range)?;
        if wrapped {
            carets.pop();
        }
        let best = carets
            .into_iter()
            .min_by(|(_, a), (_, b)| (a.y - y).abs().total_cmp(&(b.y - y).abs()));
        Some(LineCursorHit {
            offset: best.map_or(range.0, |(offset, _)| offset),
            rect: best.map(|(_, caret)| (caret.page, caret.x, caret.y, caret.h)),
        })
    }

    /// 세로쓰기 줄(열)의 처음이나 끝 캐럿. 나뉜 열의 끝은 그 열의 끝 글자 아래다.
    pub(crate) fn vertical_line_edge(
        &self,
        sec: usize,
        para: usize,
        owner: Option<(usize, &[(usize, usize, usize)])>,
        range: (usize, usize),
        at_end: bool,
    ) -> Option<VerticalCaret> {
        let (carets, _) = self.vertical_line_carets(sec, para, owner, range)?;
        let caret = if at_end {
            carets.last()
        } else {
            carets.first()
        };
        caret.map(|(_, caret)| *caret)
    }

    fn vertical_glyphs_on_page(&self, sec: usize, page: u32) -> Vec<Glyph> {
        let mut out = Vec::new();
        if let Ok(tree) = self.build_page_tree(page) {
            collect(&tree.root, sec, page, None, &mut out);
        }
        out
    }

    /// 문단이 그려진 모든 쪽의 세운 글자. 쪽마다 렌더 트리를 짓는다.
    fn vertical_glyphs(&self, sec: usize, para: usize) -> Vec<Glyph> {
        let pages = self
            .find_text_scan_pages_for_paragraph(sec, para)
            .unwrap_or_default();
        let mut out = Vec::new();
        for page in pages {
            out.extend(
                self.vertical_glyphs_on_page(sec, page)
                    .into_iter()
                    .filter(|g| g.para == para),
            );
        }
        out
    }

    /// 세로 본문 캐럿 자리(가로 막대). 세로 구역이 아니거나 그린 글자를 찾지 못하면 None.
    pub(crate) fn vertical_body_caret(
        &self,
        sec: usize,
        para: usize,
        offset: usize,
    ) -> Option<VerticalCaret> {
        if !self.body_is_vertical(sec) {
            return None;
        }
        caret_in(&self.vertical_glyphs(sec, para), para, offset)
    }

    /// 열 사이 이동(←→가 부르는 논리 줄 이동). `delta` +1은 다음 줄(왼쪽 열)이다. 같은 문단의
    /// 다음·앞 줄, 없으면 이웃 문단의 첫·끝 줄에서 `preferred_y`에 가장 가까운 자리로 간다.
    /// ponytail: 구역 경계에서는 멈춘다. 세로 구역 사이를 화살표로 넘는 일은 드물다.
    pub(crate) fn move_vertical_in_vertical_body(
        &self,
        sec: usize,
        para: usize,
        offset: usize,
        delta: i32,
        preferred_y: f64,
    ) -> Result<String, HwpError> {
        let para_count = self.document.sections[sec].paragraphs.len();
        let current_para = self.get_render_paragraph_ref(sec, para)?;
        let info = Self::compute_line_info_struct(current_para, offset)?;
        let current = self.vertical_body_caret(sec, para, offset);
        let py = if preferred_y >= 0.0 {
            preferred_y
        } else {
            current.map_or(0.0, |c| c.y)
        };
        let target_line = info.line_index as i32 + delta;
        let target = if target_line >= 0 && (target_line as usize) < info.line_count {
            Some((para, target_line as usize))
        } else if delta < 0 && para > 0 {
            let prev = self.get_render_paragraph_ref(sec, para - 1)?;
            let count = Self::compute_line_info_struct(prev, 0)?.line_count;
            Some((para - 1, count.saturating_sub(1)))
        } else if delta > 0 && para + 1 < para_count {
            Some((para + 1, 0))
        } else {
            None
        };
        let (new_para, new_offset, caret) = match target {
            Some((target_para, line)) => {
                let p = self.get_render_paragraph_ref(sec, target_para)?;
                let line_count = Self::compute_line_info_struct(p, 0)?.line_count;
                let (start, end) = Self::get_line_char_range(p, line);
                // 줄 끝 자리는 다음 줄(열) 시작과 같으므로 마지막 줄에서만 후보로 둔다.
                let last = if line + 1 >= line_count {
                    end.min(navigable_text_len(p))
                } else {
                    end.saturating_sub(1).max(start)
                };
                let glyphs = self.vertical_glyphs(sec, target_para);
                (start..=last)
                    .filter_map(|o| caret_in(&glyphs, target_para, o).map(|c| (o, c)))
                    .min_by(|a, b| (a.1.y - py).abs().total_cmp(&(b.1.y - py).abs()))
                    .map(|(o, c)| (target_para, o, Some(c)))
                    .unwrap_or((target_para, start, None))
            }
            None => (para, offset, current),
        };
        let caret = caret.unwrap_or(VerticalCaret {
            page: 0,
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 16.0,
        });
        Ok(format!(
            "{{\"sectionIndex\":{},\"paragraphIndex\":{},\"charOffset\":{},\"pageIndex\":{},\"x\":{:.1},\"y\":{:.1},\"height\":{:.1},\"width\":{:.1},\"vertical\":true,\"preferredX\":{:.1}}}",
            sec, new_para, new_offset, caret.page, caret.x, caret.y, caret.h, caret.w, py
        ))
    }

    /// 세로 본문 선택 상자. 고른 글자 칸을 열마다 이어 칠하고, 문단 끝을 넘는 선택은 한컴처럼
    /// 문단 부호 길이(`mark`)만큼 더 칠한다.
    pub(crate) fn vertical_body_selection_rects(
        &self,
        sec: usize,
        (start_para, start_offset): (usize, usize),
        (end_para, end_offset): (usize, usize),
        mark: f64,
    ) -> Result<Vec<NativeSelectionRect>, HwpError> {
        let rect = |page, x, y, width, height| NativeSelectionRect {
            page,
            bounds: NativeInteractionBounds {
                x,
                y,
                width,
                height,
            },
        };
        let mut rects: Vec<NativeSelectionRect> = Vec::new();
        for para in start_para..=end_para {
            let from = if para == start_para { start_offset } else { 0 };
            let to = if para == end_para {
                end_offset
            } else {
                usize::MAX
            };
            let glyphs = self.vertical_glyphs(sec, para);
            let first_of_para = rects.len();
            rects.extend(
                glyphs
                    .iter()
                    .filter(|g| !g.empty && g.offset >= from && g.offset < to)
                    .map(|g| rect(g.page, g.x, g.y, g.w, g.h)),
            );
            if para < end_para {
                if rects.len() > first_of_para {
                    if let Some(r) = rects.last_mut() {
                        r.bounds.height += mark;
                    }
                } else if let Some(c) = caret_in(
                    &glyphs,
                    para,
                    navigable_text_len(self.get_render_paragraph_ref(sec, para)?),
                ) {
                    rects.push(rect(c.page, c.x, c.y, c.w, mark));
                }
            }
        }
        let mut joined = join_columns(rects);
        joined.retain(|r| r.bounds.height > 0.01);
        Ok(joined)
    }

    /// 세로 본문 쪽을 누른 자리. 글자 위가 아니면(열 끝 아래·열 사이) 누른 x에 가장 가까운 열의,
    /// y에 가장 가까운 글자 경계로 간다. 그 쪽에 세운 본문 글자가 없으면 None.
    pub(crate) fn vertical_body_hit(
        &self,
        sec: usize,
        page: u32,
        x: f64,
        y: f64,
    ) -> Option<String> {
        let glyphs = self.vertical_glyphs_on_page(sec, page);
        let boxes: Vec<_> = glyphs.iter().map(|g| (g.x, g.y, g.w, g.h)).collect();
        let (index, after) = nearest_in_column(&boxes, x, y)?;
        let g = &glyphs[index];
        let offset = g.offset + usize::from(after && !g.empty);
        let caret = caret_in(&glyphs, g.para, offset)?;
        Some(format!(
            "{{\"sectionIndex\":{},\"paragraphIndex\":{},\"charOffset\":{},\"cursorRect\":{}}}",
            sec,
            g.para,
            offset,
            caret.json()
        ))
    }
}
