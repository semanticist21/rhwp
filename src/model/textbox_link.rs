//! 글상자 연결(한컴 [글상자 연결]) 묶음.
//!
//! 한컴은 연결된 글을 모두 첫 글상자의 문단에 두고, 뒤 글상자는 빈 문단 하나만 가진다.
//! 각 글상자는 자기 글 목록 번호(`link_list_id`)와 다음 글상자 번호(`link_list_next_id`)를
//! 갖고, 첫 글상자 문단의 줄 세로 위치가 0 쪽으로 되돌아가는 곳에서 다음 글상자로 넘어간다.

use super::control::Control;
use super::paragraph::Paragraph;
use super::shape::TextBox;

/// 문단 목록 안 글상자 자리: (문단, 컨트롤, 글상자 순번). 순번은 독립 글상자면 0, 묶음이면
/// 원본 자식 순서의 글상자 번호다(`ShapeObject::textbox_shape_at`, 편집 경로의 셀 번호와 같다).
pub type BoxKey = (usize, usize, usize);

/// 문단 목록(본문·표 칸·머리말 …)의 그 자리 글상자.
pub fn text_box_at(paragraphs: &[Paragraph], (para, ctrl, k): BoxKey) -> Option<&TextBox> {
    match paragraphs.get(para)?.controls.get(ctrl)? {
        Control::Shape(shape) => shape.textbox_shape_at(k)?.drawing()?.text_box.as_ref(),
        _ => None,
    }
}

/// 본문 문단 목록의 (문단, 컨트롤) 자리 독립 글상자.
pub fn body_text_box(paragraphs: &[Paragraph], para: usize, ctrl: usize) -> Option<&TextBox> {
    text_box_at(paragraphs, (para, ctrl, 0))
}

/// 연결 번호가 있는 글상자(묶음 안 글상자 포함): (번호, 다음 번호, 자리).
fn numbered_boxes(paragraphs: &[Paragraph]) -> Vec<(u32, u32, BoxKey)> {
    let mut out = Vec::new();
    for (pi, para) in paragraphs.iter().enumerate() {
        for (ci, control) in para.controls.iter().enumerate() {
            let Control::Shape(shape) = control else {
                continue;
            };
            for k in 0..shape.textbox_shape_count() {
                if let Some(tb) = text_box_at(paragraphs, (pi, ci, k)) {
                    if tb.link_list_id != 0 {
                        out.push((tb.link_list_id, tb.link_list_next_id, (pi, ci, k)));
                    }
                }
            }
        }
    }
    out
}

/// 이 글상자가 든 연결 묶음을 첫 글상자부터 차례로 준다. 연결이 없으면 `None`.
/// 연결은 한 문단 목록(본문·같은 표 칸·같은 머리말) 안에서만 찾는다.
pub fn chain(paragraphs: &[Paragraph], key: BoxKey) -> Option<Vec<BoxKey>> {
    if text_box_at(paragraphs, key)?.link_list_id == 0 {
        return None;
    }
    let boxes = numbered_boxes(paragraphs);
    let mut head = boxes.iter().find(|b| b.2 == key)?;
    // 앞 글상자를 따라 첫 글상자로 간다. 고리가 있으면 연결이 없는 것으로 본다.
    for _ in 0..=boxes.len() {
        match boxes.iter().find(|b| b.1 == head.0) {
            Some(prev) => head = prev,
            None => break,
        }
    }
    if boxes.iter().any(|b| b.1 == head.0) {
        return None;
    }
    let mut out = vec![head.2];
    let mut cur = head;
    while cur.1 != 0 {
        match boxes.iter().find(|b| b.0 == cur.1) {
            Some(next) if !out.contains(&next.2) => {
                out.push(next.2);
                cur = next;
            }
            _ => break,
        }
    }
    (out.len() >= 2).then_some(out)
}

/// 이 글상자 앞 글상자가 있는가(연결 받는 글상자인가).
pub fn has_previous(paragraphs: &[Paragraph], key: BoxKey) -> bool {
    chain(paragraphs, key).is_some_and(|c| c[0] != key)
}

/// 문단 목록과 그 안(표 칸·머리말·글상자·묶음)의 가장 큰 연결 번호.
pub fn max_link_id(paragraphs: &[Paragraph]) -> u32 {
    fn shape_max(shape: &super::shape::ShapeObject) -> u32 {
        (0..shape.textbox_shape_count())
            .filter_map(|k| shape.textbox_shape_at(k)?.drawing()?.text_box.as_ref())
            .map(|tb| {
                tb.link_list_id
                    .max(tb.link_list_next_id)
                    .max(max_link_id(&tb.paragraphs))
            })
            .max()
            .unwrap_or(0)
    }
    paragraphs
        .iter()
        .flat_map(|p| &p.controls)
        .map(|control| match control {
            Control::Shape(shape) => shape_max(shape),
            Control::Table(table) => table
                .cells
                .iter()
                .map(|cell| max_link_id(&cell.paragraphs))
                .max()
                .unwrap_or(0),
            Control::Header(_) | Control::Footer(_) => control
                .header_footer_paragraphs()
                .map(|paras| max_link_id(paras))
                .unwrap_or(0),
            _ => 0,
        })
        .max()
        .unwrap_or(0)
}

/// 줄 조각의 끝: 문단의 모든 줄.
pub const ALL_LINES: usize = usize::MAX;

/// 첫 글상자 문단의 줄을 저장 세로 위치가 되돌아가는 곳에서 끊어 글상자 `boxes`개에 나눈다.
/// 글상자마다 (문단, 시작 줄, 끝 줄) 조각을 준다. 줄이 없는 문단은 그때 글상자에 통째로 든다.
pub fn split_lines(head: &[Paragraph], boxes: usize) -> Vec<Vec<(usize, usize, usize)>> {
    let mut out = vec![Vec::new(); boxes.max(1)];
    let mut seg = 0usize;
    let mut prev_vpos: Option<i32> = None;
    for (pi, para) in head.iter().enumerate() {
        if para.line_segs.is_empty() {
            out[seg].push((pi, 0, ALL_LINES));
            continue;
        }
        let mut start = 0;
        for (li, line) in para.line_segs.iter().enumerate() {
            if prev_vpos.is_some_and(|prev| line.vertical_pos < prev) && seg + 1 < out.len() {
                if li > start {
                    out[seg].push((pi, start, li));
                }
                seg += 1;
                start = li;
            }
            prev_vpos = Some(line.vertical_pos);
        }
        out[seg].push((pi, start, para.line_segs.len()));
    }
    out
}
