//! 같은 단의 글줄 흐름과 문단 앵커 개체를 그리는 공통 순서.
//!
//! 문서/조판 tree의 자식 순서는 유지한다. paint 소비자만 같은 단에서 흐름을 먼저,
//! 앵커를 원본 z-order와 문서 주소 순으로 소비하며 소유 clip을 넘어 이동하지 않는다.

use super::render_tree::{doc_path_for_node, DocPath, NodeId, RenderNode, RenderNodeType};
use crate::model::shape::TextWrap;
use crate::paint::replay_order::render_layer_replay_plane;
use std::collections::HashMap;

pub(crate) enum Children<'a> {
    Document(std::slice::Iter<'a, RenderNode>),
    Paint(std::vec::IntoIter<&'a RenderNode>),
}

impl<'a> Iterator for Children<'a> {
    type Item = &'a RenderNode;

    fn next(&mut self) -> Option<Self::Item> {
        match self {
            Self::Document(children) => children.next(),
            Self::Paint(children) => children.next(),
        }
    }
}

impl DoubleEndedIterator for Children<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        match self {
            Self::Document(children) => children.next_back(),
            Self::Paint(children) => children.next_back(),
        }
    }
}

pub(crate) fn document_path_for_paint(node: &RenderNode) -> Option<DocPath> {
    match &node.node_type {
        RenderNodeType::TextLine(line) => line.caption_owner.map(|owner| {
            vec![
                owner.sec_idx as u32,
                owner.para_idx as u32,
                owner.control_idx as u32,
            ]
        }),
        _ => doc_path_for_node(node),
    }
}

fn key(node: &RenderNode) -> (u8, i32, DocPath) {
    let wrap = node.layer.and_then(|layer| layer.text_wrap);
    let plane = match wrap {
        Some(TextWrap::BehindText) => 0,
        Some(TextWrap::InFrontOfText) => 3,
        Some(_) => 2,
        None => match &node.node_type {
            // 명시적 layer 이전의 Image plane도 Native/SVG 계약대로 유지한다.
            RenderNodeType::Image(image) => match image.text_wrap {
                Some(TextWrap::BehindText) => 0,
                Some(TextWrap::InFrontOfText) => 3,
                _ => 1,
            },
            _ => 1,
        },
    };
    if plane == 1 {
        // 일반 흐름끼리는 안정 정렬로 기존 문서 순서를 유지한다.
        return (1, 0, Vec::new());
    }
    (
        plane,
        node.layer.map_or(0, |layer| layer.z_order),
        if node.layer.is_some() {
            document_path_for_paint(node).unwrap_or_default()
        } else {
            Vec::new()
        },
    )
}

/// 그리는 차례. 큰 쪽이 위에 보인다: 가장 바깥 개체의 차례, 재생 평면, 쪽 안 순번.
pub(crate) type PaintRank = ((u8, i32, DocPath), u8, usize);

/// 쪽에 그린 표마다 그리는 차례. 겹친 표 가운데 위에 보이는 표를 고를 때 쓴다.
pub(crate) fn table_ranks(root: &RenderNode) -> HashMap<NodeId, PaintRank> {
    fn walk(
        node: &RenderNode,
        outer: Option<&(u8, i32, DocPath)>,
        plane: u8,
        ranks: &mut HashMap<NodeId, PaintRank>,
    ) {
        let is_table = matches!(node.node_type, RenderNodeType::Table(_));
        let plane = match node.layer {
            Some(layer) => render_layer_replay_plane(Some(layer)) as u8,
            None => plane,
        };
        let own = (outer.is_none() && (is_table || node.layer.is_some())).then(|| key(node));
        let outer = outer.or(own.as_ref());
        if let Some(outer) = outer.filter(|_| is_table) {
            ranks.insert(node.id, (outer.clone(), plane, ranks.len()));
        }
        for child in children(node) {
            walk(child, outer, plane, ranks);
        }
    }
    let mut ranks = HashMap::new();
    walk(
        root,
        None,
        render_layer_replay_plane(None) as u8,
        &mut ranks,
    );
    ranks
}

/// 위에 그린 자식부터.
pub(crate) fn topmost_first(node: &RenderNode) -> Vec<&RenderNode> {
    let mut ordered: Vec<_> = children(node).collect();
    ordered.sort_by_key(|child| render_layer_replay_plane(child.layer) as u8);
    ordered.reverse();
    ordered
}

pub(crate) fn children(node: &RenderNode) -> Children<'_> {
    if !matches!(node.node_type, RenderNodeType::Column(_))
        || !node.children.iter().any(|child| {
            child.layer.and_then(|layer| layer.text_wrap).is_some()
                || matches!(&child.node_type, RenderNodeType::Image(image)
                    if matches!(image.text_wrap, Some(TextWrap::BehindText | TextWrap::InFrontOfText)))
        })
    {
        return Children::Document(node.children.iter());
    }
    let mut ordered: Vec<_> = node.children.iter().collect();
    let keys = sibling_keys(&node.children, key);
    ordered.sort_by_key(|child| keys[&child.id].clone());
    Children::Paint(ordered.into_iter())
}

/// 단 내부 paint와 종이 기준 개체 조립이 같은 그림 소유 키를 소비한다.
pub(crate) fn sibling_keys<K: Clone>(
    nodes: &[RenderNode],
    key: impl Fn(&RenderNode) -> K,
) -> std::collections::HashMap<super::render_tree::NodeId, K> {
    // 그림 외곽은 owner와 하나의 paint 개체다. layer가 없는 외곽을 일반
    // 흐름으로 먼저 보내면 뒤의 그림이 자기 선을 덮는다. 실제 같은 부모의
    // owner 키를 공유하며 안정 정렬로 원래 image → border 순서를 보존한다.
    let images: std::collections::HashMap<_, _> = nodes
        .iter()
        .filter(|child| matches!(child.node_type, RenderNodeType::Image(_)))
        .map(|child| (child.id, child))
        .collect();
    nodes
        .iter()
        .map(|child| {
            let owner = match &child.node_type {
                RenderNodeType::Rectangle(rect) if rect.picture_border => rect
                    .image_frame_owner
                    .and_then(|id| images.get(&id).copied()),
                _ => None,
            };
            (child.id, key(owner.unwrap_or(child)))
        })
        .collect()
}
