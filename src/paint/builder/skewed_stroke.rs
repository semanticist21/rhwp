//! 기울인 외곽의 선. 한/글 12.30은 점만 기울이고 선은 고른 굵기로 긋는다.

use crate::model::shape::shadow::transformed_box;
use crate::renderer::render_tree::{BoundingBox, PathNode, RenderNode, RenderNodeType};
use crate::renderer::{svg_arc_to_beziers, PathCommand};

/// 채우기와 함께 기울 노드에서 선을 떼어, 기울인 자리에 고른 굵기로 긋는 마디를 만든다.
pub(super) fn take(node: &mut RenderNode, skew: [f64; 6]) -> Option<RenderNode> {
    let bbox = node.bbox;
    let (mut path, style) = match &mut node.node_type {
        RenderNodeType::Rectangle(rect) if !rect.picture_border => (
            PathNode::new(
                outline(bbox, rect.corner_radius, rect.corner_radius),
                rect.style.clone(),
                None,
            ),
            &mut rect.style,
        ),
        RenderNodeType::Ellipse(ellipse) => (
            PathNode::new(
                outline(bbox, bbox.width / 2.0, bbox.height / 2.0),
                ellipse.style.clone(),
                None,
            ),
            &mut ellipse.style,
        ),
        RenderNodeType::Path(path) if path.style.stroke_color.is_some() => {
            let line = PathNode {
                line_style: path.line_style.take(),
                ..PathNode::new(path.commands.clone(), path.style.clone(), None)
            };
            (line, &mut path.style)
        }
        _ => return None,
    };
    style.stroke_color.take()?;
    style.stroke_width = 0.0;
    path.style.fill_color = None;
    path.style.pattern = None;
    path.style.shadow = None;
    path.commands = transformed(&path.commands, skew);
    let [x, y, w, h] = transformed_box(skew, [bbox.x, bbox.y, bbox.width, bbox.height]);
    let mut stroke = RenderNode::new(
        node.id,
        RenderNodeType::Path(path),
        BoundingBox::new(x, y, w, h),
    );
    stroke.layer = node.layer;
    Some(stroke)
}

fn outline(b: BoundingBox, rx: f64, ry: f64) -> Vec<PathCommand> {
    use PathCommand::{ArcTo, ClosePath, LineTo, MoveTo};
    let (right, bottom) = (b.x + b.width, b.y + b.height);
    let (rx, ry) = (rx.min(b.width / 2.0), ry.min(b.height / 2.0));
    if rx <= 0.0 || ry <= 0.0 {
        return vec![
            MoveTo(b.x, b.y),
            LineTo(right, b.y),
            LineTo(right, bottom),
            LineTo(b.x, bottom),
            ClosePath,
        ];
    }
    let arc = |x, y| ArcTo(rx, ry, 0.0, false, true, x, y);
    vec![
        MoveTo(b.x + rx, b.y),
        LineTo(right - rx, b.y),
        arc(right, b.y + ry),
        LineTo(right, bottom - ry),
        arc(right - rx, bottom),
        LineTo(b.x + rx, bottom),
        arc(b.x, bottom - ry),
        LineTo(b.x, b.y + ry),
        arc(b.x + rx, b.y),
        ClosePath,
    ]
}

fn transformed(commands: &[PathCommand], [a, b, c, d, e, f]: [f64; 6]) -> Vec<PathCommand> {
    use PathCommand::{ArcTo, ClosePath, CurveTo, LineTo, MoveTo};
    let at = |x: f64, y: f64| (a * x + c * y + e, b * x + d * y + f);
    let mut out = Vec::with_capacity(commands.len());
    let mut last = (0.0, 0.0);
    for command in commands {
        // 호는 기울이면 호로 적을 수 없어 베지어로 푼다.
        let pieces = match *command {
            ArcTo(rx, ry, phi, large, sweep, x, y) => {
                svg_arc_to_beziers(last.0, last.1, rx, ry, phi, large, sweep, x, y)
            }
            _ => vec![command.clone()],
        };
        for piece in pieces {
            out.push(match piece {
                MoveTo(x, y) => {
                    last = (x, y);
                    let (x, y) = at(x, y);
                    MoveTo(x, y)
                }
                LineTo(x, y) | ArcTo(_, _, _, _, _, x, y) => {
                    last = (x, y);
                    let (x, y) = at(x, y);
                    LineTo(x, y)
                }
                CurveTo(x1, y1, x2, y2, x, y) => {
                    last = (x, y);
                    let ((x1, y1), (x2, y2), (x, y)) = (at(x1, y1), at(x2, y2), at(x, y));
                    CurveTo(x1, y1, x2, y2, x, y)
                }
                ClosePath => ClosePath,
            });
        }
    }
    out
}
