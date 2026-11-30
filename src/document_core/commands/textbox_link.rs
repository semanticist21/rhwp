//! 글상자 연결: 연결·끊기와 연결된 글상자로 줄 나누기.
//!
//! 한컴 [글상자 연결]은 넘친 글을 다음 글상자로 잇는다. 글은 모두 첫 글상자 문단에 있고,
//! 줄의 저장 세로 위치가 다음 글상자 위에서 다시 시작한다(`model::textbox_link`).

use super::text_editing::recalculate_cell_paragraph_vpos;
use crate::document_core::helpers::{get_textbox_from_shape, get_textbox_from_shape_mut};
use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::control::Control;
use crate::model::paragraph::Paragraph;
use crate::model::textbox_link;
use crate::renderer::composer::{reflow_line_segs, ParagraphBox};

impl DocumentCore {
    /// 본문 (문단, 컨트롤) 자리 글상자의 연결 상태를 JSON으로 준다.
    /// `{"textBox","linked","head","previous":{"para","control"}|null,"next":…,"hasText"}`
    pub fn get_text_box_link_native(&self, sec: usize, para: usize, ctrl: usize) -> String {
        let Some(section) = self.document.sections.get(sec) else {
            return r#"{"textBox":false}"#.to_string();
        };
        let paras = &section.paragraphs;
        let Some(tb) = textbox_link::body_text_box(paras, para, ctrl) else {
            return r#"{"textBox":false}"#.to_string();
        };
        let chain = textbox_link::chain(paras, para, ctrl);
        let position = chain
            .as_ref()
            .and_then(|c| c.iter().position(|&key| key == (para, ctrl)));
        // 이전·다음 글상자 자리(한컴 [이전 글상자]·[다음 글상자]).
        let neighbor = |offset: isize| -> String {
            match (&chain, position) {
                (Some(c), Some(i)) => i
                    .checked_add_signed(offset)
                    .and_then(|j| c.get(j))
                    .map(|(p, k)| format!(r#"{{"para":{},"control":{}}}"#, p, k))
                    .unwrap_or_else(|| "null".to_string()),
                _ => "null".to_string(),
            }
        };
        format!(
            r#"{{"textBox":true,"linked":{},"head":{},"previous":{},"next":{},"hasText":{}}}"#,
            chain.is_some(),
            position == Some(0),
            neighbor(-1),
            neighbor(1),
            paragraphs_have_text(&tb.paragraphs),
        )
    }

    /// 글상자 연결 — 한컴 [도형]-[글상자 연결]. `src`의 넘친 글을 `dst`로 잇는다.
    ///
    /// `dst`에 글이 있으면 `overwrite`일 때만 그 글을 지우고 잇는다(한컴 "연결할 글상자에 이미
    /// 입력된 내용이 있습니다. 덮어 쓸까요?"). 결과 `{"ok":true}` 또는
    /// `{"ok":false,"reason":"hasText"|"self"|"linked"|"notTextBox"}`.
    pub fn link_text_boxes_native(
        &mut self,
        sec: usize,
        src: (usize, usize),
        dst: (usize, usize),
        overwrite: bool,
    ) -> Result<String, HwpError> {
        let reason = |r: &str| Ok(format!(r#"{{"ok":false,"reason":"{}"}}"#, r));
        let section = self
            .document
            .sections
            .get(sec)
            .ok_or_else(|| HwpError::InvalidField(format!("구역 {} 없음", sec)))?;
        let paras = &section.paragraphs;
        let (Some(_), Some(dst_tb)) = (
            textbox_link::body_text_box(paras, src.0, src.1),
            textbox_link::body_text_box(paras, dst.0, dst.1),
        ) else {
            return reason("notTextBox");
        };
        if src == dst {
            return reason("self");
        }
        // 받는 글상자는 아직 어느 연결에도 없어야 하고, 보내는 글상자는 연결의 끝이어야 한다.
        let src_chain = textbox_link::chain(paras, src.0, src.1);
        if textbox_link::chain(paras, dst.0, dst.1).is_some()
            || src_chain.as_ref().is_some_and(|c| c.last() != Some(&src))
        {
            return reason("linked");
        }
        let dst_has_text = paragraphs_have_text(&dst_tb.paragraphs);
        if dst_has_text && !overwrite {
            return reason("hasText");
        }
        let mut next_id = self
            .document
            .sections
            .iter()
            .map(|s| textbox_link::max_link_id(&s.paragraphs))
            .max()
            .unwrap_or(0);
        let src_tb = self.body_text_box_mut(sec, src).expect("확인한 글상자");
        if src_tb.link_list_id == 0 {
            next_id += 1;
            src_tb.link_list_id = next_id;
        }
        next_id += 1;
        src_tb.link_list_next_id = next_id;
        let dst_tb = self.body_text_box_mut(sec, dst).expect("확인한 글상자");
        dst_tb.link_list_id = next_id;
        dst_tb.link_list_next_id = 0;
        // 받는 글상자는 한컴처럼 빈 문단 하나만 둔다. 덮어쓰면 첫 문단 모양을 남긴다.
        let mut empty = Paragraph::new_empty();
        if let Some(first) = dst_tb.paragraphs.first() {
            empty.para_shape_id = first.para_shape_id;
            empty.style_id = first.style_id;
        }
        dst_tb.paragraphs = vec![empty];
        self.flow_linked_text_boxes(sec, src.0, src.1);
        self.document.sections[sec].raw_stream = None;
        self.recompose_section(sec);
        self.paginate_if_needed();
        Ok(r#"{"ok":true}"#.to_string())
    }

    /// 글상자 연결 끊기 — 한컴 [글상자 연결 해제]. 이 글상자 뒤를 끊는다. 마지막 글상자면 앞
    /// 글상자와의 연결을 끊는다. 글은 첫 글상자에 그대로 남고, 끊긴 뒤 글상자는 빈 채로 남는다.
    pub fn unlink_text_box_native(
        &mut self,
        sec: usize,
        para: usize,
        ctrl: usize,
    ) -> Result<String, HwpError> {
        let section = self
            .document
            .sections
            .get(sec)
            .ok_or_else(|| HwpError::InvalidField(format!("구역 {} 없음", sec)))?;
        let Some(chain) = textbox_link::chain(&section.paragraphs, para, ctrl) else {
            return Ok(r#"{"ok":false}"#.to_string());
        };
        let at = chain
            .iter()
            .position(|&key| key == (para, ctrl))
            .unwrap_or(0);
        // 끊는 자리: 이 글상자 뒤, 마지막이면 그 앞.
        let cut = if at + 1 < chain.len() { at } else { at - 1 };
        let head = chain[0];
        for (i, &key) in chain.iter().enumerate().skip(cut) {
            let tb = self.body_text_box_mut(sec, key).expect("묶음 글상자");
            tb.link_list_next_id = 0;
            if i > cut {
                tb.link_list_id = 0;
            }
        }
        if cut == 0 {
            self.body_text_box_mut(sec, head)
                .expect("첫 글상자")
                .link_list_id = 0;
        }
        self.flow_linked_text_boxes_or_collapse(sec, head);
        self.document.sections[sec].raw_stream = None;
        self.recompose_section(sec);
        self.paginate_if_needed();
        Ok(r#"{"ok":true}"#.to_string())
    }

    fn body_text_box_mut(
        &mut self,
        sec: usize,
        (para, ctrl): (usize, usize),
    ) -> Option<&mut crate::model::shape::TextBox> {
        match self
            .document
            .sections
            .get_mut(sec)?
            .paragraphs
            .get_mut(para)?
            .controls
            .get_mut(ctrl)?
        {
            Control::Shape(shape) => get_textbox_from_shape_mut(shape),
            _ => None,
        }
    }

    /// 연결이 남으면 다시 나누고, 다 끊겼으면 첫 글상자 줄을 한 상자 안으로 되돌린다.
    fn flow_linked_text_boxes_or_collapse(&mut self, sec: usize, head: (usize, usize)) {
        let linked =
            textbox_link::chain(&self.document.sections[sec].paragraphs, head.0, head.1).is_some();
        if linked {
            self.flow_linked_text_boxes(sec, head.0, head.1);
        } else {
            self.relayout_linked_paragraphs(sec, &[head], &[]);
        }
    }

    /// 이 본문 글상자가 연결 묶음에 있으면 첫 글상자 문단의 줄을 글상자마다 다시 나눈다.
    /// 글 편집·크기 바꾸기·연결 뒤에 부른다. 연결이 없으면 아무것도 하지 않는다.
    pub(crate) fn flow_linked_text_boxes(&mut self, sec: usize, para: usize, ctrl: usize) {
        let Some(section) = self.document.sections.get(sec) else {
            return;
        };
        let Some(chain) = textbox_link::chain(&section.paragraphs, para, ctrl) else {
            return;
        };
        // 글상자마다 글 높이(HWPUNIT)
        let heights: Vec<i32> = chain
            .iter()
            .filter_map(|&(p, c)| match section.paragraphs[p].controls.get(c) {
                Some(Control::Shape(shape)) => {
                    let tb = get_textbox_from_shape(shape)?;
                    Some(
                        shape.common().height as i32
                            - i32::from(tb.margin_top)
                            - i32::from(tb.margin_bottom),
                    )
                }
                _ => None,
            })
            .collect();
        if heights.len() != chain.len() {
            return;
        }
        self.relayout_linked_paragraphs(sec, &chain, &heights);
    }

    /// 첫 글상자 문단을 줄 나눔·세로 위치까지 다시 짜서 글상자 `chain`에 나눈다.
    /// `heights`가 비면 연결이 없는 한 상자로 되돌린다(세로 위치를 이어 붙인다).
    fn relayout_linked_paragraphs(
        &mut self,
        sec: usize,
        chain: &[(usize, usize)],
        heights: &[i32],
    ) {
        let styles = self.resolve_render_styles();
        let dpi = self.dpi;
        let is_hwp3_variant = self.document.layout_profile().hwp3_layout();
        // 글상자 글 폭(px). 문단 여백은 문단마다 `content_for_style`로 다시 뺀다.
        let widths: Vec<f64> = chain
            .iter()
            .map(|&(p, c)| {
                let control = &self.document.sections[sec].paragraphs[p].controls[c];
                Self::cell_metrics_for_control(control, 0)
                    .map(|m| {
                        crate::renderer::hwpunit_to_px(
                            m.width.saturating_sub(m.horizontal_padding),
                            dpi,
                        )
                        .max(0.0)
                    })
                    .unwrap_or(0.0)
            })
            .collect();
        let same_width = widths.windows(2).all(|w| (w[0] - w[1]).abs() < 0.5);
        let head = chain[0];
        let Some(tb) = self.body_text_box_mut(sec, head) else {
            return;
        };
        let paragraphs = &mut tb.paragraphs;
        // 문단마다 시작 글상자. 처음엔 모르므로 None.
        let mut start_box: Vec<Option<usize>> = vec![None; paragraphs.len()];
        for _round in 0..=chain.len() {
            stack_line_positions(paragraphs, &styles, dpi, is_hwp3_variant);
            if heights.is_empty() {
                break;
            }
            let boxes = distribute_lines(paragraphs, heights, &styles, dpi);
            if same_width {
                break;
            }
            // ponytail: 문단은 시작하는 글상자 폭으로 줄을 나눈다. 문단 안에서 폭이 다른
            // 글상자로 넘어가면 넘어간 줄도 앞 글상자 폭을 쓴다(한컴은 줄마다 그 글상자 폭).
            let mut changed = false;
            for (pi, para) in paragraphs.iter_mut().enumerate() {
                if start_box[pi] != Some(boxes[pi]) {
                    start_box[pi] = Some(boxes[pi]);
                    let style = styles.para_styles.get(para.para_shape_id as usize);
                    reflow_line_segs(
                        para,
                        ParagraphBox::content_for_style(widths[boxes[pi]], style, dpi),
                        &styles,
                        dpi,
                    );
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
        for para in paragraphs.iter_mut() {
            // 원본 쪽 좌표 스냅샷이 새 세로 위치를 덮지 않게 한다(HWPX 저장).
            para.source_line_seg_vertical_pos = None;
            para.cell_vpos_reset = None;
        }
        self.mark_cell_control_dirty(sec, head.0, head.1);
    }
}

fn paragraphs_have_text(paragraphs: &[Paragraph]) -> bool {
    paragraphs
        .iter()
        .any(|p| p.text.chars().any(|ch| !ch.is_whitespace()) || !p.controls.is_empty())
}

/// 연결 경계를 지우고 줄 세로 위치를 위에서부터 이어 쌓는다.
fn stack_line_positions(
    paragraphs: &mut [Paragraph],
    styles: &crate::renderer::style_resolver::ResolvedStyleSet,
    dpi: f64,
    is_hwp3_variant: bool,
) {
    for para in paragraphs.iter_mut() {
        para.cell_vpos_reset = Some(false);
        // 문단 안 줄은 앞 줄 높이와 줄 간격만큼 내려간다(한컴 저장 꼴: 900 + 252 = 1152).
        let mut y = para.line_segs.first().map(|l| l.vertical_pos).unwrap_or(0);
        for line in para.line_segs.iter_mut() {
            line.vertical_pos = y;
            y = y
                .saturating_add(line.line_height)
                .saturating_add(line.line_spacing);
        }
    }
    // 첫 문단 자리는 그대로 두고 뒤 문단을 이어 붙인다(문단 간격은 셀과 같은 규칙).
    if paragraphs.len() < 2 {
        return;
    }
    recalculate_cell_paragraph_vpos(paragraphs, 1, None, styles, dpi, is_hwp3_variant);
}

/// 이어 쌓은 줄을 글상자 높이에 맞춰 나눈다. 넘치는 줄은 다음 글상자 위에서 다시 시작한다
/// (문단 첫 줄은 앞 간격을 둔다). 문단마다 시작 글상자 순번을 준다.
fn distribute_lines(
    paragraphs: &mut [Paragraph],
    heights: &[i32],
    styles: &crate::renderer::style_resolver::ResolvedStyleSet,
    dpi: f64,
) -> Vec<usize> {
    let mut boxes = vec![0usize; paragraphs.len()];
    let mut current = 0usize;
    let mut origin = 0i32;
    let mut first_in_box = true;
    for (pi, para) in paragraphs.iter_mut().enumerate() {
        let before = styles
            .para_styles
            .get(para.para_shape_id as usize)
            .map(|s| crate::renderer::px_to_hwpunit(s.spacing_before, dpi))
            .unwrap_or(0);
        boxes[pi] = current;
        for (li, line) in para.line_segs.iter_mut().enumerate() {
            let v = line.vertical_pos;
            let bottom = v - origin + line.line_height;
            if !first_in_box && bottom > heights[current] && current + 1 < heights.len() {
                current += 1;
                origin = if li == 0 { v - before } else { v };
                if li == 0 {
                    boxes[pi] = current;
                }
            }
            line.vertical_pos = v - origin;
            first_in_box = false;
        }
    }
    boxes
}
