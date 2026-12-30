//! 투명 1×1 래퍼를 펼쳐 그린 표에 문서의 주소를 돌려준다.
//!
//! 배치하는 동안 펼친 표는 래퍼의 자리에 놓이므로 래퍼의 주소를 쓴다. 쪽을 다 짠 뒤 래퍼 표와 그 하나뿐인 칸을
//! 노드로 되살려 그 안에 펼친 표를 넣고, 펼친 표에는 자기 주소를 단다. 그래야 래퍼를 물으면 칸 하나가,
//! 안쪽 표를 물으면 안쪽 칸이 나온다. 되살린 노드는 아무것도 그리지 않는다.

use super::{BoundingBox, CellContext, CellPathEntry, RenderNode, RenderNodeType, TableCellNode};
use crate::model::control::Control;
use crate::model::table::Table;
use crate::renderer::render_tree::{PageRenderTree, TableNode};

/// 펼친 래퍼 하나.
#[derive(Debug, Clone)]
pub(crate) struct UnwrappedTable {
    /// 래퍼 칸의 첫 문단에서 안쪽 표의 컨트롤 번호.
    nested_control: usize,
    border_fill_id: u16,
    text_direction: u8,
    /// 그린 표 상자에서 래퍼 상자까지 왼쪽·위·오른쪽·아래로 넓힐 길이(px).
    insets: [f64; 4],
}

/// `outer`를 펼쳐 `children`에 그린 표에 래퍼를 적는다. `address`와 `depth`는 배치에 쓴 래퍼의 주소다.
pub(super) fn mark(
    children: &mut [RenderNode],
    outer: &Table,
    address: Option<(usize, usize)>,
    depth: usize,
    frame: BoundingBox,
) {
    let (Some(address), Some(cell)) = (address, outer.cells.first()) else {
        return;
    };
    let Some(nested_control) = nested_control(outer) else {
        return;
    };
    let Some(drawn) = drawn_table(children, address, depth) else {
        return;
    };
    let table = drawn.bbox;
    drawn.unwrapped.push(UnwrappedTable {
        nested_control,
        border_fill_id: outer.border_fill_id,
        text_direction: cell.text_direction,
        insets: [
            table.x - frame.x,
            table.y - frame.y,
            frame.x + frame.width - table.x - table.width,
            frame.y + frame.height - table.y - table.height,
        ],
    });
}

/// `outer`에서 `drawn`까지 펼친 래퍼를 모두 `node`에 적는다. 나뉜 조각의 래퍼는 조각 상자를 그대로 쓴다.
pub(in crate::renderer::layout) fn mark_fragment(
    node: &mut RenderNode,
    outer: &Table,
    drawn: &Table,
) {
    let mut wrappers = Vec::new();
    let mut table = outer;
    while !std::ptr::eq(table, drawn) {
        let (Some(cell), Some(nested_control)) = (table.cells.first(), nested_control(table))
        else {
            return;
        };
        wrappers.push(UnwrappedTable {
            nested_control,
            border_fill_id: table.border_fill_id,
            text_direction: cell.text_direction,
            insets: [0.0; 4],
        });
        let Control::Table(nested) = &cell.paragraphs[0].controls[nested_control] else {
            return;
        };
        table = nested;
    }
    wrappers.reverse();
    node.unwrapped = wrappers;
}

fn nested_control(wrapper: &Table) -> Option<usize> {
    let paragraph = wrapper.cells.first()?.paragraphs.first()?;
    paragraph
        .controls
        .iter()
        .position(|control| matches!(control, Control::Table(_)))
}

/// 래퍼의 주소로 놓은 표. 칸의 표시 영역에 싸여 있을 수 있다.
fn drawn_table(
    children: &mut [RenderNode],
    address: (usize, usize),
    depth: usize,
) -> Option<&mut RenderNode> {
    children.iter_mut().find_map(|node| match &node.node_type {
        RenderNodeType::Table(table) => (table.para_index.zip(table.control_index)
            == Some(address)
            && table.cell_context.as_ref().map_or(0, |ctx| ctx.path.len()) == depth)
            .then_some(node),
        RenderNodeType::TableCell(cell) if cell.model_cell_index.is_none() => {
            drawn_table(&mut node.children, address, depth)
        }
        _ => None,
    })
}

/// 다 짠 쪽에서 펼친 표마다 래퍼를 되살린다. 주소를 고치는 단계가 모두 끝난 뒤 한 번 부른다.
pub(crate) fn publish(tree: &mut PageRenderTree) {
    let frame = &mut tree.frame;
    restore(&mut tree.root, &mut || frame.next_id());
}

fn restore(node: &mut RenderNode, next_id: &mut impl FnMut() -> u32) {
    for child in &mut node.children {
        restore(child, next_id);
        if !child.unwrapped.is_empty() {
            wrap(child, next_id);
        }
    }
}

fn wrap(node: &mut RenderNode, next_id: &mut impl FnMut() -> u32) {
    let RenderNodeType::Table(drawn) = &mut node.node_type else {
        return;
    };
    let (Some(para), Some(control)) = (drawn.para_index, drawn.control_index) else {
        return;
    };
    let entry = |control_index| CellPathEntry {
        control_index,
        cell_index: 0,
        cell_para_index: 0,
        text_direction: 0,
    };
    // 표 노드의 경로는 마지막 마디가 표 자신이다. 본문 표만 경로가 없다.
    let mut path = drawn.cell_context.clone().unwrap_or(CellContext {
        in_textbox: false,
        parent_para_index: para,
        path: vec![entry(control)],
    });
    let table = node.bbox;
    // 바깥 래퍼부터.
    let mut wrappers = Vec::new();
    let mut address = (para, control, drawn.cell_context.take());
    for step in node.unwrapped.iter().rev() {
        let [left, top, right, bottom] = step.insets;
        let frame = BoundingBox::new(
            table.x - left,
            table.y - top,
            table.width + left + right,
            table.height + top + bottom,
        );
        let mut wrapper = RenderNode::new(
            next_id(),
            RenderNodeType::Table(TableNode {
                row_count: 1,
                col_count: 1,
                border_fill_id: step.border_fill_id,
                section_index: drawn.section_index,
                para_index: Some(address.0),
                control_index: Some(address.1),
                cell_context: address.2.take(),
            }),
            frame,
        );
        wrapper.visible = node.visible;
        wrapper.layer = node.layer;
        wrapper.header_footer_source = node.header_footer_source.clone();
        wrapper.transparent_wrapper = true;
        let mut cell = RenderNode::new(
            next_id(),
            RenderNodeType::TableCell(TableCellNode {
                col: 0,
                row: 0,
                col_span: 1,
                row_span: 1,
                border_fill_id: 0,
                text_direction: step.text_direction,
                clip: false,
                closed_reflow_frame: false,
                page_fragment: false,
                model_cell_index: Some(0),
                model_para_range: None,
            }),
            frame,
        );
        cell.transparent_wrapper = true;
        wrapper.children.push(cell);
        wrappers.push(wrapper);
        if let Some(last) = path.path.last_mut() {
            last.text_direction = step.text_direction;
        }
        path.path.push(entry(step.nested_control));
        address = (0, step.nested_control, Some(path.clone()));
    }
    drawn.para_index = Some(address.0);
    drawn.control_index = Some(address.1);
    drawn.cell_context = address.2;
    // 안쪽 래퍼부터 감싼다.
    for mut wrapper in wrappers.into_iter().rev() {
        std::mem::swap(node, &mut wrapper);
        node.children[0].children.push(wrapper);
    }
}
