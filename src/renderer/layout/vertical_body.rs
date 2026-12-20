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
//!
//! 글자처럼 둔 표·그림은 눕힌 쪽에서 가로·세로를 바꾼 대역 그림으로 짠다
//! (`render_normalization::vertical_objects`). 본문을 세운 뒤 대역 자리에 원래 개체를 그린다:
//! 열을 따라서는 대역이 차지한 길이(실제 높이)에, 열 두께 방향으로는 열 가운데에 선다.
use super::table_cell_content::nested_table_cell_context;
use super::text_measurement::{compute_char_positions, is_cjk_char, is_vertical_rotate_char};
use super::{CellContext, LayoutEngine};
use crate::model::bin_data::BinDataContent;
use crate::model::control::Control;
use crate::model::paragraph::Paragraph;
use crate::model::shape::{HorzAlign, TextWrap, VertAlign};
use crate::model::style::Alignment;
use crate::renderer::composer::inline_control_occupied_size_hwp;
use crate::renderer::hwpunit_to_px;
use crate::renderer::page_layout::{LayoutRect, PageLayoutInfo};
use crate::renderer::render_normalization::vertical_objects::{FloatAnchor, VerticalObject};
use crate::renderer::render_tree::{
    BoundingBox, NodeId, PageLayoutContext, PageRenderTree, RenderNode, RenderNodeType,
};
use crate::renderer::style_resolver::ResolvedStyleSet;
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

pub(crate) fn translate(node: &mut RenderNode, dx: f64, dy: f64) {
    node.bbox.x += dx;
    node.bbox.y += dy;
    if let Some(paths) = &mut node.paint_clip {
        for path in paths {
            *path = path.map(|x, y| (x + dx, y + dy));
        }
    }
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

/// 세운 본문의 대역 그림 노드가 가리키는 (문단, 컨트롤) 번호. 표 칸 안의 그림은 대역이 아니다.
fn stand_in_key(node: &RenderNode, section_index: usize) -> Option<(usize, usize)> {
    match &node.node_type {
        RenderNodeType::Image(image)
            if image.cell_context.is_none()
                && image.section_index.is_none_or(|s| s == section_index) =>
        {
            image.para_index.zip(image.control_index)
        }
        RenderNodeType::Placeholder(placeholder) if placeholder.cell_context.is_none() => {
            placeholder
                .control_ref
                .as_ref()
                .filter(|r| r.section_index == section_index)
                .map(|r| (r.para_index, r.control_index))
        }
        _ => None,
    }
}

impl LayoutEngine {
    pub(crate) fn set_vertical_objects(
        &self,
        objects: Option<(usize, std::sync::Arc<Vec<VerticalObject>>)>,
    ) {
        *self.vertical_objects.borrow_mut() = objects;
    }

    /// 세운 본문의 대역 그림 자리에 원래 표·그림을 그린다.
    pub(crate) fn place_vertical_objects(
        &self,
        tree: &mut PageRenderTree,
        body: &mut RenderNode,
        section_index: usize,
        paragraphs: &[Paragraph],
        styles: &ResolvedStyleSet,
        bin_data_content: &[BinDataContent],
    ) {
        let objects = match &*self.vertical_objects.borrow() {
            Some((section, objects)) if *section == section_index && !objects.is_empty() => {
                std::sync::Arc::clone(objects)
            }
            _ => return,
        };
        let mut lifted = Vec::new();
        self.place_in(
            tree,
            body,
            None,
            &mut lifted,
            &objects,
            section_index,
            paragraphs,
            styles,
            bin_data_content,
        );
        body.children.extend(lifted);
    }

    #[allow(clippy::too_many_arguments)]
    fn place_in(
        &self,
        tree: &mut PageRenderTree,
        node: &mut RenderNode,
        column: Option<BoundingBox>,
        lifted: &mut Vec<RenderNode>,
        objects: &[VerticalObject],
        section_index: usize,
        paragraphs: &[Paragraph],
        styles: &ResolvedStyleSet,
        bin_data_content: &[BinDataContent],
    ) {
        // 세운 줄 상자가 곧 열이다(가로 = 열 두께).
        let in_line = matches!(node.node_type, RenderNodeType::TextLine(_));
        let column = if in_line { Some(node.bbox) } else { column };
        for mut child in std::mem::take(&mut node.children) {
            let object = stand_in_key(&child, section_index)
                .and_then(|(para, ctrl)| objects.iter().find(|(p, c, _)| *p == para && *c == ctrl));
            let Some((para, ctrl, control)) = object else {
                let mut inner = Vec::new();
                self.place_in(
                    tree,
                    &mut child,
                    column,
                    &mut inner,
                    objects,
                    section_index,
                    paragraphs,
                    styles,
                    bin_data_content,
                );
                node.children.push(child);
                node.children.extend(inner);
                continue;
            };
            // 대역은 가운데를 지킨 채 눕힌 쪽의 크기로 섰다: 가로가 열 따라 길이, 세로가 열 두께.
            let b = child.bbox;
            let (width, height) = (b.height, b.width);
            let center_x = column.map_or(b.x + b.width / 2.0, |c| c.x + c.width / 2.0);
            let area = LayoutRect {
                x: center_x - width / 2.0,
                y: b.y + b.height / 2.0 - height / 2.0,
                width,
                height,
            };
            let mut placed = self.upright_object(
                tree.frame_mut(),
                control,
                &area,
                section_index,
                (*para, *ctrl),
                paragraphs.get(*para),
                None,
                styles,
                bin_data_content,
            );
            // 표는 줄 밖(열과 같은 층)에 둔다.
            if in_line && matches!(control, Control::Table(_)) {
                lifted.append(&mut placed.children);
            } else {
                node.children.append(&mut placed.children);
            }
        }
    }

    /// 세운 개체를 `area` 자리에 그린 노드들을 담아 준다. `cell_ctx`는 개체가 든 칸·글상자의 경로다.
    #[allow(clippy::too_many_arguments)]
    fn upright_object(
        &self,
        tree: &mut PageLayoutContext,
        control: &Control,
        area: &LayoutRect,
        section_index: usize,
        (para, ctrl): (usize, usize),
        host: Option<&Paragraph>,
        cell_ctx: Option<&CellContext>,
        styles: &ResolvedStyleSet,
        bin_data_content: &[BinDataContent],
    ) -> RenderNode {
        let mut placed = RenderNode::new(
            tree.next_id(),
            RenderNodeType::Column(0),
            BoundingBox::new(area.x, area.y, area.width, area.height),
        );
        let (margin_left, margin_top) = match control {
            Control::Table(table) if cell_ctx.is_some_and(|ctx| ctx.in_textbox) => {
                self.layout_embedded_table(
                    tree,
                    &mut placed,
                    table,
                    styles,
                    area,
                    area.y,
                    cell_ctx.map(|ctx| {
                        (
                            section_index,
                            ctx.parent_para_index,
                            ctx.path.as_slice(),
                            ctrl,
                        )
                    }),
                    bin_data_content,
                    Alignment::Left,
                    Some(area.x),
                    cell_ctx.map(|ctx| (section_index, ctx)),
                );
                (table.outer_margin_left, table.outer_margin_top)
            }
            Control::Table(table) => {
                let nested = cell_ctx
                    .map(|ctx| nested_table_cell_context(ctx.parent_para_index, &ctx.path, ctrl));
                self.layout_table(
                    tree,
                    &mut placed,
                    table,
                    section_index,
                    styles,
                    0,
                    area,
                    area.y,
                    bin_data_content,
                    None,
                    cell_ctx.map_or(0, |ctx| ctx.path.len()),
                    nested
                        .as_ref()
                        .and_then(CellContext::nested_table_meta)
                        .or(Some((para, ctrl))),
                    Alignment::Left,
                    nested,
                    0.0,
                    0.0,
                    Some(area.x),
                    None,
                    None,
                    None,
                    false,
                    false,
                    0.0,
                    None,
                    Self::standalone_table_char_border_fill(host, table, styles),
                );
                (table.outer_margin_left, table.outer_margin_top)
            }
            Control::Picture(picture) => {
                self.layout_picture(
                    tree,
                    &mut placed,
                    picture,
                    area,
                    bin_data_content,
                    Alignment::Left,
                    Some(section_index),
                    Some(para),
                    Some(ctrl),
                    cell_ctx,
                    styles,
                );
                (picture.common.margin.left, picture.common.margin.top)
            }
            _ => (0, 0),
        };
        // 개체와 캡션을 함께 담은 상자를 자리 + 바깥 여백에 맞춘다.
        let left = placed.children.iter().map(|n| n.bbox.x).reduce(f64::min);
        let top = placed.children.iter().map(|n| n.bbox.y).reduce(f64::min);
        if let (Some(left), Some(top)) = (left, top) {
            let dx = area.x + hwpunit_to_px(i32::from(margin_left), self.dpi) - left;
            let dy = area.y + hwpunit_to_px(i32::from(margin_top), self.dpi) - top;
            for n in &mut placed.children {
                translate(n, dx, dy);
            }
        }
        placed
    }

    /// 세로쓰기에서 글자처럼 취급하지 않는 표는 본문 열 오른쪽에 자기 폭만큼 자리를 쓴다.
    /// 가로 위치는 열 머리부터 아래로, 세로 위치는 오른쪽부터 왼쪽으로 잰다.
    pub(super) fn vertical_table_columns<'a>(
        &'a self,
        host: &'a Paragraph,
    ) -> impl Iterator<Item = (usize, f64, f64)> + 'a {
        host.controls
            .iter()
            .enumerate()
            .filter_map(|(ctrl, control)| {
                let Control::Table(table) = control else {
                    return None;
                };
                if table.common.treat_as_char {
                    return None;
                }
                let offset = hwpunit_to_px(table.common.vertical_offset as i32, self.dpi);
                let start = hwpunit_to_px(table.common.horizontal_offset as i32, self.dpi);
                Some((
                    ctrl,
                    (self.vertical_table_width(table) + offset).max(0.0),
                    start,
                ))
            })
    }

    fn vertical_table_width(&self, table: &crate::model::table::Table) -> f64 {
        let grid: f64 = self
            .resolve_column_widths(table, table.col_count as usize)
            .iter()
            .sum();
        grid.max(hwpunit_to_px(table.flow_width_hu() as i32, self.dpi))
            + hwpunit_to_px(
                i32::from(table.outer_margin_left) + i32::from(table.outer_margin_right),
                self.dpi,
            )
    }

    /// 세로쓰기 칸·글상자의 표·그림을 열 가운데에 세우고, 열을 나아간 길이를 준다.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn place_column_object(
        &self,
        tree: &mut PageLayoutContext,
        parent: &mut RenderNode,
        host: &Paragraph,
        ctrl: usize,
        (center_x, y): (f64, f64),
        section_index: usize,
        cell_ctx: &CellContext,
        styles: &ResolvedStyleSet,
        bin_data_content: &[BinDataContent],
    ) -> f64 {
        let Some(control) = host.controls.get(ctrl) else {
            return 0.0;
        };
        let (width, height, center_x) = match control {
            Control::Table(table) if !table.common.treat_as_char => (
                self.vertical_table_width(table),
                self.calc_nested_table_height(table, styles),
                center_x - hwpunit_to_px(table.common.vertical_offset as i32, self.dpi) / 2.0,
            ),
            _ => {
                let Some((w, h)) = inline_control_occupied_size_hwp(control, styles, self.dpi)
                else {
                    return 0.0;
                };
                (
                    hwpunit_to_px(w, self.dpi),
                    hwpunit_to_px(h, self.dpi),
                    center_x,
                )
            }
        };
        let area = LayoutRect {
            x: center_x - width / 2.0,
            y,
            width,
            height,
        };
        let mut placed = self.upright_object(
            tree,
            control,
            &area,
            section_index,
            (cell_ctx.parent_para_index, ctrl),
            None,
            Some(cell_ctx),
            styles,
            bin_data_content,
        );
        parent.children.append(&mut placed.children);
        height
    }

    /// 세로쓰기 칸·글상자에 떠 있는 그림을 저장 위치에 그린다. 한컴 12.30은 본문처럼 눕힌 칸에서 위치를 재므로
    /// 가로 위치는 위에서 아래로, 세로 위치는 오른쪽에서 왼쪽으로 간다. `anchors`의 `column`은 닻이 든 열의 오른쪽 끝이다.
    /// 글 앞으로 두지 않은 그림은 `under`번 자식 앞(글 아래)에 넣어 겹친 글이 보이게 한다.
    /// '쪽 영역 안으로 제한'을 끈 칸 그림은 칸 밖 문단이 기준이라 `outer`(표)에 그린다.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn place_vertical_floats(
        &self,
        tree: &mut PageLayoutContext,
        parent: &mut RenderNode,
        under: &mut usize,
        mut outer: Option<&mut RenderNode>,
        host: &Paragraph,
        inner_area: &LayoutRect,
        anchors: &[FloatAnchor],
        section_index: usize,
        cell_ctx: &CellContext,
        styles: &ResolvedStyleSet,
        bin_data_content: &[BinDataContent],
    ) {
        let right = inner_area.x + inner_area.width;
        let lying = LayoutRect {
            x: 0.0,
            y: 0.0,
            width: inner_area.height,
            height: inner_area.width,
        };
        for anchor in anchors {
            let ctrl = anchor.control;
            let Control::Picture(picture) = &host.controls[ctrl] else {
                continue;
            };
            let width = hwpunit_to_px(picture.common.width as i32, self.dpi);
            let height = hwpunit_to_px(picture.common.height as i32, self.dpi);
            let host_origin = outer
                .is_some()
                .then(|| self.cell_object_host_origin(&picture.common, width))
                .flatten();
            let (x, y) = host_origin.unwrap_or_else(|| {
                let (mut down, mut left) = self.compute_object_position(
                    &picture.common,
                    height,
                    width,
                    &lying,
                    &lying,
                    &lying,
                    &lying,
                    right - anchor.column,
                    Alignment::Left,
                );
                // 한컴은 왼쪽으로 칸 밖에 나간 그림을 칸 끝에서 자르므로 칸(`outer`)은 자르게 둔다. 글상자는 자르지 않아
                // 안으로 당긴다. 아래로 넘친 그림은 한컴이 그리지 않지만 고를 수 있게 칸 안으로 당긴다.
                if picture.common.flow_with_text {
                    down = down.min((lying.width - height).max(0.0));
                    if outer.is_none() {
                        left = left.min((lying.height - width).max(0.0));
                    }
                }
                (right - left - width, inner_area.y + down)
            });
            let mut placed = picture.clone();
            placed.common.horizontal_offset = 0;
            placed.common.vertical_offset = 0;
            placed.common.horz_align = HorzAlign::Left;
            placed.common.vert_align = VertAlign::Top;
            let outside = host_origin.is_some();
            let parent = match &mut outer {
                Some(outer) if outside => &mut **outer,
                _ => &mut *parent,
            };
            let first = parent.children.len();
            self.layout_picture(
                tree,
                parent,
                &placed,
                &LayoutRect {
                    x,
                    y,
                    width,
                    height,
                },
                bin_data_content,
                Alignment::Left,
                Some(section_index),
                Some(cell_ctx.parent_para_index),
                Some(ctrl),
                Some(cell_ctx),
                styles,
            );
            if !outside && placed.common.text_wrap != TextWrap::InFrontOfText {
                let count = parent.children.len() - first;
                parent.children[*under..].rotate_right(count);
                *under += count;
            }
        }
    }
}
