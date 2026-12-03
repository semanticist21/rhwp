//! 세로쓰기 구역의 본문을 세운다.
//!
//! 한컴 12.30은 세로쓰기 구역의 본문을 쪽을 오른쪽으로 90° 눕혀 본 가로 쪽에 짠다(저장 줄의
//! `horzsize`가 열 길이, `vertpos`가 오른쪽에서 쌓은 열 위치다). 조판·쪽 나눔은 그 눕힌 쪽
//! (`PageAreas::vertical_for_page`)에서 가로쓰기와 같게 하고, 여기서 본문 노드를 실제 쪽으로
//! 돌린다: 눕힌 쪽의 점 `(x, y)`는 실제 쪽의 `(용지 폭 - y, x)`다. 줄은 오른쪽에서 왼쪽으로
//! 놓이는 열이 되고, 글자는 한 자씩 열 가운데에 세운다. 영문 눕힘이면 한글·한자 밖의 글자를
//! 오른쪽으로 90° 돌리고, 영문 세움이면 영숫자도 세워 한 칸씩 내린다. 표·그림 같은 개체는
//! 한컴처럼 돌리지 않고 가운데 자리만 옮긴다.
//!
//! 각주는 눕힌 쪽 본문 아래에 짜서 함께 세우므로 본문 왼쪽 끝의 열이 되고 구분선도 세로가 된다.
//! 머리말·꼬리말을 세로로 쓰면 머리말·꼬리말·쪽 번호도 눕힌 쪽의 위·아래 띠에 짜서 세운다:
//! 머리말은 본문 오른쪽, 꼬리말과 아래쪽 쪽 번호는 본문 왼쪽 여백의 열이 된다.
use super::text_measurement::{compute_char_positions, is_cjk_char, is_vertical_rotate_char};
use crate::renderer::page_layout::{LayoutRect, PageLayoutInfo};
use crate::renderer::render_tree::{BoundingBox, NodeId, RenderNode, RenderNodeType};
use crate::renderer::PathCommand;

/// 눕힌 쪽의 상자를 실제 쪽 상자로 돌린다.
fn rotate_box(b: &BoundingBox, page_width: f64) -> BoundingBox {
    BoundingBox::new(page_width - b.y - b.height, b.x, b.height, b.width)
}

/// 본문 노드(눕힌 쪽 좌표)를 실제 쪽으로 세운다. `direction`: 1=영문 눕힘, 2=영문 세움.
pub(crate) fn erect_body(
    body: &mut RenderNode,
    page_width: f64,
    direction: u8,
    next_id: &mut dyn FnMut() -> NodeId,
) {
    erect_container(body, page_width, direction, next_id);
}

/// 눕힌 쪽에 짠 머리말·꼬리말·각주 영역이나 쪽 번호 줄을 실제 쪽으로 세운다.
pub(crate) fn erect_area(
    node: &mut RenderNode,
    page_width: f64,
    direction: u8,
    next_id: &mut dyn FnMut() -> NodeId,
) {
    match node.node_type {
        RenderNodeType::TextLine(_) => erect_line(node, page_width, direction, next_id),
        RenderNodeType::Header | RenderNodeType::Footer | RenderNodeType::FootnoteArea => {
            erect_container(node, page_width, direction, next_id)
        }
        _ => move_upright(node, page_width),
    }
}

/// 머리말·꼬리말을 세로로 쓰는 구역에서 머리말·꼬리말·쪽 번호를 짤 눕힌 쪽.
/// 실제 쪽의 오른쪽·왼쪽 띠인 머리말·꼬리말 영역을 눕힌 쪽의 위·아래 띠로 되돌린다.
pub(crate) fn turned_layout(layout: &PageLayoutInfo) -> PageLayoutInfo {
    let unturn = |r: &LayoutRect| LayoutRect {
        x: r.y,
        y: layout.page_width - r.x - r.width,
        width: r.height,
        height: r.width,
    };
    let mut turned = layout.clone();
    turned.page_width = layout.page_height;
    turned.page_height = layout.page_width;
    turned.header_area = unturn(&layout.header_area);
    turned.footer_area = unturn(&layout.footer_area);
    turned
}

fn erect_container(
    node: &mut RenderNode,
    page_width: f64,
    direction: u8,
    next_id: &mut dyn FnMut() -> NodeId,
) {
    node.bbox = rotate_box(&node.bbox, page_width);
    node.paint_clip = None;
    if let RenderNodeType::Body {
        clip_rect: Some(clip),
    } = &mut node.node_type
    {
        *clip = rotate_box(clip, page_width);
    }
    // 각주 구분선은 개체가 아니라 영역의 일부라서 열과 함께 세로로 돌린다.
    let footnote = matches!(node.node_type, RenderNodeType::FootnoteArea);
    for child in &mut node.children {
        match child.node_type {
            RenderNodeType::Column(_) => erect_container(child, page_width, direction, next_id),
            RenderNodeType::TextLine(_) => erect_line(child, page_width, direction, next_id),
            RenderNodeType::Line(_) | RenderNodeType::Path(_) if footnote => {
                turn(child, page_width)
            }
            _ => move_upright(child, page_width),
        }
    }
}

/// 선·경로를 모양째 돌린다: 눕힌 쪽의 점 `(x, y)`는 실제 쪽의 `(용지 폭 - y, x)`다.
fn turn(node: &mut RenderNode, page_width: f64) {
    let point = |x: &mut f64, y: &mut f64| {
        let (px, py) = (page_width - *y, *x);
        *x = px;
        *y = py;
    };
    node.bbox = rotate_box(&node.bbox, page_width);
    node.paint_clip = None;
    match &mut node.node_type {
        RenderNodeType::Line(line) => {
            point(&mut line.x1, &mut line.y1);
            point(&mut line.x2, &mut line.y2);
        }
        RenderNodeType::Path(path) => {
            for cmd in &mut path.commands {
                match cmd {
                    PathCommand::MoveTo(x, y) | PathCommand::LineTo(x, y) => point(x, y),
                    PathCommand::CurveTo(x1, y1, x2, y2, x, y) => {
                        point(x1, y1);
                        point(x2, y2);
                        point(x, y);
                    }
                    PathCommand::ArcTo(_, _, rotation, _, _, x, y) => {
                        *rotation += 90.0;
                        point(x, y);
                    }
                    PathCommand::ClosePath => {}
                }
            }
        }
        _ => {}
    }
    for child in &mut node.children {
        turn(child, page_width);
    }
}

/// 개체는 돌리지 않고 가운데가 돌린 자리에 오도록 통째로 옮긴다.
fn move_upright(node: &mut RenderNode, page_width: f64) {
    let b = node.bbox;
    let (cx, cy) = (b.x + b.width / 2.0, b.y + b.height / 2.0);
    let dx = page_width - cy - b.width / 2.0 - b.x;
    let dy = cx - b.height / 2.0 - b.y;
    translate(node, dx, dy);
}

fn translate(node: &mut RenderNode, dx: f64, dy: f64) {
    node.bbox.x += dx;
    node.bbox.y += dy;
    node.paint_clip = None;
    match &mut node.node_type {
        RenderNodeType::Line(line) => {
            line.x1 += dx;
            line.x2 += dx;
            line.y1 += dy;
            line.y2 += dy;
        }
        RenderNodeType::Path(path) => {
            for cmd in &mut path.commands {
                match cmd {
                    PathCommand::MoveTo(x, y) | PathCommand::LineTo(x, y) => {
                        *x += dx;
                        *y += dy;
                    }
                    PathCommand::CurveTo(x1, y1, x2, y2, x, y) => {
                        *x1 += dx;
                        *y1 += dy;
                        *x2 += dx;
                        *y2 += dy;
                        *x += dx;
                        *y += dy;
                    }
                    PathCommand::ArcTo(_, _, _, _, _, x, y) => {
                        *x += dx;
                        *y += dy;
                    }
                    PathCommand::ClosePath => {}
                }
            }
        }
        RenderNodeType::Body {
            clip_rect: Some(clip),
        } => {
            clip.x += dx;
            clip.y += dy;
        }
        _ => {}
    }
    for child in &mut node.children {
        translate(child, dx, dy);
    }
}

/// 세로 글자가 열 아래로 나아가는 길이. 가로 폭(`width`)은 눕힌 글자와 구두점이 그대로 쓰고,
/// 영문 세움의 영숫자는 한 칸(글자 크기)을 쓴다. 조판이 쓴 가로 자리와 어긋나지 않게
/// 영문 눕힘은 가로 폭을 그대로 쓴다.
fn advance(ch: char, width: f64, font_size: f64, direction: u8) -> f64 {
    if direction == 2 && ch.is_ascii_alphanumeric() {
        font_size
    } else {
        width
    }
}

/// 세로 본문에서 칸 오른쪽 위로 옮겨 세우는 마침표·쉼표와 그 모양 글자.
fn vertical_stop(ch: char) -> Option<char> {
    match ch {
        '.' | '\u{3002}' => Some('\u{3002}'),
        ',' | '\u{3001}' => Some('\u{3001}'),
        _ => None,
    }
}

/// 한 줄(눕힌 쪽의 가로 줄)을 실제 쪽의 열로 세운다.
fn erect_line(
    line: &mut RenderNode,
    page_width: f64,
    direction: u8,
    next_id: &mut dyn FnMut() -> NodeId,
) {
    let logical = line.bbox;
    line.bbox = rotate_box(&logical, page_width);
    line.paint_clip = None;
    let column_x = line.bbox.x;
    let column_width = line.bbox.width;
    let mut cursor = f64::MIN;
    let children = std::mem::take(&mut line.children);
    for mut child in children {
        let RenderNodeType::TextRun(run) = &child.node_type else {
            move_upright(&mut child, page_width);
            line.children.push(child);
            continue;
        };
        if run.char_overlap.is_some() {
            move_upright(&mut child, page_width);
            line.children.push(child);
            continue;
        }
        let font_size = run.style.font_size.max(1.0);
        let text = run.display_or_text().to_string();
        let positions = run
            .layout_positions
            .clone()
            .filter(|p| p.len() == text.chars().count() + 1)
            .unwrap_or_else(|| compute_char_positions(&text, &run.style));
        let start = child.bbox.x;
        let mut y = if direction == 2 {
            cursor.max(start)
        } else {
            start
        };
        let chars: Vec<char> = text.chars().collect();
        if chars.is_empty() {
            // 빈 런(문단 끝 표시 등)은 커서 자리의 한 칸으로 둔다.
            let mut run = run.clone();
            run.is_vertical = true;
            child.node_type = RenderNodeType::TextRun(run);
            child.bbox = BoundingBox::new(
                column_x + (column_width - font_size) / 2.0,
                y,
                font_size,
                0.0,
            );
            child.paint_clip = None;
            line.children.push(child);
            continue;
        }
        let last = chars.len() - 1;
        for (i, &ch) in chars.iter().enumerate() {
            let width = positions
                .get(i + 1)
                .zip(positions.get(i))
                .map(|(b, a)| (b - a).max(0.0))
                .unwrap_or(font_size);
            let step = if direction == 2 {
                advance(ch, width, font_size, direction)
            } else {
                y = start + positions.get(i).copied().unwrap_or(0.0);
                width
            };
            // 한컴 12.30은 마침표·쉼표를 영문 방향과 상관없이 고리점·모점(。、) 모양으로 세워 칸
            // 오른쪽 위에 둔다. 가로 글꼴의 。、는 칸 왼쪽 아래에 있으므로 반 칸씩 오른쪽 위로 옮긴다.
            let stop = vertical_stop(ch);
            let upright =
                stop.is_some() || is_cjk_char(ch) || (direction == 2 && ch.is_ascii_alphanumeric());
            let rotate = stop.is_none() && (is_vertical_rotate_char(ch) || !upright);
            // 한컴 12.30은 괄호·낫표도 세로 모양 글자로 바꾸지 않고 돌려 그린다(세로 모양 글리프가 없는
            // 글꼴에서도 보인다).
            let rotation = if rotate { 90.0 } else { 0.0 };
            // 세운 영숫자는 제 폭으로 열 가운데에 둔다.
            let glyph_width = if !rotate && stop.is_none() && !is_cjk_char(ch) {
                width.max(1.0)
            } else {
                font_size
            };
            let mut glyph = run.clone();
            glyph.text = stop.unwrap_or(ch).to_string();
            glyph.display_text = None;
            glyph.layout_positions = None;
            glyph.char_start = run.char_start.map(|s| s + i);
            glyph.is_para_end = run.is_para_end && i == last;
            glyph.is_line_break_end = run.is_line_break_end && i == last;
            glyph.rotation = rotation;
            glyph.is_vertical = true;
            let shift = if stop.is_some() { font_size / 2.0 } else { 0.0 };
            glyph.baseline = font_size * 0.85 - shift;
            let id = if i == 0 { child.id } else { next_id() };
            let mut node = RenderNode::new(
                id,
                RenderNodeType::TextRun(glyph),
                BoundingBox::new(
                    column_x + (column_width - glyph_width) / 2.0 + shift,
                    y,
                    glyph_width,
                    step,
                ),
            );
            node.visible = child.visible;
            line.children.push(node);
            y += step;
        }
        cursor = y;
    }
}
