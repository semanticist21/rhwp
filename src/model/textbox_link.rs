//! 글상자 연결(한컴 [글상자 연결]) 묶음.
//!
//! 한컴은 연결된 글을 모두 첫 글상자의 문단에 두고, 뒤 글상자는 빈 문단 하나만 가진다.
//! 각 글상자는 자기 글 목록 번호(`link_list_id`)와 다음 글상자 번호(`link_list_next_id`)를
//! 갖고, 첫 글상자 문단의 줄 세로 위치가 0 쪽으로 되돌아가는 곳에서 다음 글상자로 넘어간다.

use super::control::Control;
use super::paragraph::Paragraph;
use super::shape::TextBox;

/// 본문 문단 목록의 (문단, 컨트롤) 자리 글상자. 묶음 자식·표 셀 안 글상자는 다루지 않는다.
pub fn body_text_box(paragraphs: &[Paragraph], para: usize, ctrl: usize) -> Option<&TextBox> {
    match paragraphs.get(para)?.controls.get(ctrl)? {
        Control::Shape(shape) => shape.drawing()?.text_box.as_ref(),
        _ => None,
    }
}

/// 연결 번호가 있는 본문 글상자: (번호, 다음 번호, 문단, 컨트롤).
fn numbered_boxes(paragraphs: &[Paragraph]) -> Vec<(u32, u32, usize, usize)> {
    let mut out = Vec::new();
    for (pi, para) in paragraphs.iter().enumerate() {
        for ci in 0..para.controls.len() {
            if let Some(tb) = body_text_box(paragraphs, pi, ci) {
                if tb.link_list_id != 0 {
                    out.push((tb.link_list_id, tb.link_list_next_id, pi, ci));
                }
            }
        }
    }
    out
}

/// 이 글상자가 든 연결 묶음을 첫 글상자부터 차례로 준다. 연결이 없으면 `None`.
pub fn chain(paragraphs: &[Paragraph], para: usize, ctrl: usize) -> Option<Vec<(usize, usize)>> {
    if body_text_box(paragraphs, para, ctrl)?.link_list_id == 0 {
        return None;
    }
    let boxes = numbered_boxes(paragraphs);
    let mut head = boxes.iter().find(|b| b.2 == para && b.3 == ctrl)?;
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
    let mut out = vec![(head.2, head.3)];
    let mut cur = head;
    while cur.1 != 0 {
        match boxes.iter().find(|b| b.0 == cur.1) {
            Some(next) if !out.contains(&(next.2, next.3)) => {
                out.push((next.2, next.3));
                cur = next;
            }
            _ => break,
        }
    }
    (out.len() >= 2).then_some(out)
}

/// 이 글상자 앞 글상자가 있는가(연결 받는 글상자인가).
pub fn has_previous(paragraphs: &[Paragraph], para: usize, ctrl: usize) -> bool {
    chain(paragraphs, para, ctrl).is_some_and(|c| c[0] != (para, ctrl))
}

/// 문서 안 가장 큰 연결 번호.
pub fn max_link_id(paragraphs: &[Paragraph]) -> u32 {
    numbered_boxes(paragraphs)
        .iter()
        .map(|b| b.0.max(b.1))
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
