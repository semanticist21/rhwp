//! 글상자 연결: 연결·끊기와 연결된 글상자로 줄 나누기.
//!
//! 한컴 [글상자 연결]은 넘친 글을 다음 글상자로 잇는다. 글은 모두 첫 글상자 문단에 있고,
//! 줄의 저장 세로 위치가 다음 글상자 위에서 다시 시작한다(`model::textbox_link`).
//!
//! 연결 묶음은 한 문단 목록(본문·표 칸·머리말/꼬리말) 안에 있다. 그 목록은 (바깥 본문 문단,
//! 경로)로 찾는다: 경로가 비면 본문이고, 아니면 by-path API 경로의 끝 마디가 가리키는 목록이다
//! (끝 마디의 `cell_para_index`는 보지 않는다). 글상자는 그 목록 안 (문단, 컨트롤, 글상자 순번)이다.

use super::text_editing::recalculate_cell_paragraph_vpos;
use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::control::Control;
use crate::model::paragraph::Paragraph;
use crate::model::shape::{turned_text_box, ShapeObject, TextBox};
use crate::model::textbox_link::{self, BoxKey};
use crate::renderer::composer::{
    rebreak_vertical_line_segs_after, reflow_line_segs, reflow_line_segs_after, ParagraphBox,
};
use crate::renderer::render_normalization::vertical_objects;

type Path = [(usize, usize, usize)];

/// 묶음 자식은 독립 개체 크기가 없어 원본 크기와 묶음 배율로 잰다(`cell_metrics_for_control`과 같다).
/// 한컴 12.30도 배율을 곱한 높이의 소수를 버린다(7000 × 4.109428 → 28765라 28766을 채우던 마지막 줄이 넘어간다).
fn box_height(control: &Control, k: usize) -> Option<i32> {
    let Control::Shape(shape) = control else {
        return None;
    };
    let owner = shape.textbox_shape_at(k)?;
    let tb = owner.drawing()?.text_box.as_ref()?;
    // 세로쓰기는 열이 오른쪽에서 왼쪽으로 쌓이므로 글상자 너비가 담는 양이다.
    let vertical = tb.list_attr & 0x07 != 0;
    let extent = if matches!(shape.as_ref(), ShapeObject::Group(_)) {
        let (width, height) = owner.shape_attr().rendered_extent();
        if vertical {
            width as i32
        } else {
            height as i32
        }
    } else if vertical {
        owner.common().width as i32
    } else {
        owner.common().height as i32
    };
    let margins = if vertical {
        i32::from(tb.margin_left) + i32::from(tb.margin_right)
    } else {
        i32::from(tb.margin_top) + i32::from(tb.margin_bottom)
    };
    Some(extent - margins)
}

/// 경로 한 마디: 문단의 표 칸 또는 머리말/꼬리말 문단 목록.
fn link_step(para: &Paragraph, c: usize, cell: usize) -> Option<&[Paragraph]> {
    match para.controls.get(c)? {
        Control::Table(table) => Some(&table.cells.get(cell)?.paragraphs),
        ctrl @ (Control::Header(_) | Control::Footer(_)) => {
            ctrl.header_footer_paragraphs().map(Vec::as_slice)
        }
        _ => None,
    }
}

fn text_box_mut(paragraphs: &mut [Paragraph], (p, c, k): BoxKey) -> Option<&mut TextBox> {
    match paragraphs.get_mut(p)?.controls.get_mut(c)? {
        Control::Shape(shape) => shape
            .textbox_shape_at_mut(k)?
            .drawing_mut()?
            .text_box
            .as_mut(),
        _ => None,
    }
}

impl DocumentCore {
    /// 연결 묶음을 찾는 문단 목록(본문·표 칸·머리말/꼬리말, 그 안 표 칸).
    fn link_paragraphs(&self, sec: usize, parent: usize, path: &Path) -> Option<&[Paragraph]> {
        let section = self.document.sections.get(sec)?;
        let Some((last, outer)) = path.split_last() else {
            return Some(&section.paragraphs);
        };
        let mut para = section.paragraphs.get(parent)?;
        for &(c, cell, p) in outer {
            para = link_step(para, c, cell)?.get(p)?;
        }
        link_step(para, last.0, last.1)
    }

    fn link_paragraphs_mut(
        &mut self,
        sec: usize,
        parent: usize,
        path: &Path,
    ) -> Option<&mut Vec<Paragraph>> {
        if path.is_empty() {
            return Some(&mut self.document.sections.get_mut(sec)?.paragraphs);
        }
        self.get_cell_paragraphs_mut_by_path(sec, parent, path).ok()
    }

    /// 본문 (문단, 컨트롤) 자리 글상자의 연결 상태(`get_text_box_link_at_native`).
    pub fn get_text_box_link_native(&self, sec: usize, para: usize, ctrl: usize) -> String {
        self.get_text_box_link_at_native(sec, para, &[], (para, ctrl, 0))
    }

    /// 문단 목록 안 글상자의 연결 상태를 JSON으로 준다. 이전·다음 글상자는 같은 목록 안 자리다.
    /// `{"textBox","linked","head","previous":{"para","control","index"}|null,"next":…,"hasText"}`
    pub fn get_text_box_link_at_native(
        &self,
        sec: usize,
        parent: usize,
        path: &Path,
        key: BoxKey,
    ) -> String {
        let Some(paras) = self.link_paragraphs(sec, parent, path) else {
            return r#"{"textBox":false}"#.to_string();
        };
        let Some(tb) = textbox_link::text_box_at(paras, key) else {
            return r#"{"textBox":false}"#.to_string();
        };
        let chain = textbox_link::chain(paras, key);
        let position = chain
            .as_ref()
            .and_then(|c| c.iter().position(|&at| at == key));
        // 이전·다음 글상자 자리(한컴 [이전 글상자]·[다음 글상자]).
        let neighbor = |offset: isize| -> String {
            match (&chain, position) {
                (Some(c), Some(i)) => i
                    .checked_add_signed(offset)
                    .and_then(|j| c.get(j))
                    .map(|(p, c, k)| format!(r#"{{"para":{},"control":{},"index":{}}}"#, p, c, k))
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

    /// 본문 글상자 연결(`link_text_boxes_at_native`).
    pub fn link_text_boxes_native(
        &mut self,
        sec: usize,
        src: (usize, usize),
        dst: (usize, usize),
        overwrite: bool,
    ) -> Result<String, HwpError> {
        self.link_text_boxes_at_native(sec, 0, &[], (src.0, src.1, 0), (dst.0, dst.1, 0), overwrite)
    }

    /// 글상자 연결 — 한컴 [도형]-[글상자 연결]. 같은 문단 목록 안 `src`의 넘친 글을 `dst`로 잇는다.
    ///
    /// `dst`에 글이 있으면 `overwrite`일 때만 그 글을 지우고 잇는다(한컴 "연결할 글상자에 이미
    /// 입력된 내용이 있습니다. 덮어 쓸까요?"). 결과 `{"ok":true}` 또는
    /// `{"ok":false,"reason":"hasText"|"self"|"linked"|"notTextBox"}`.
    pub fn link_text_boxes_at_native(
        &mut self,
        sec: usize,
        parent: usize,
        path: &Path,
        src: BoxKey,
        dst: BoxKey,
        overwrite: bool,
    ) -> Result<String, HwpError> {
        let reason = |r: &str| Ok(format!(r#"{{"ok":false,"reason":"{}"}}"#, r));
        if sec >= self.document.sections.len() {
            return Err(HwpError::InvalidField(format!("구역 {} 없음", sec)));
        }
        let Some(paras) = self.link_paragraphs(sec, parent, path) else {
            return reason("notTextBox");
        };
        let (Some(_), Some(dst_tb)) = (
            textbox_link::text_box_at(paras, src),
            textbox_link::text_box_at(paras, dst),
        ) else {
            return reason("notTextBox");
        };
        if src == dst {
            return reason("self");
        }
        // 받는 글상자는 아직 어느 연결에도 없어야 하고, 보내는 글상자는 연결의 끝이어야 한다.
        let src_chain = textbox_link::chain(paras, src);
        if textbox_link::chain(paras, dst).is_some()
            || src_chain.as_ref().is_some_and(|c| c.last() != Some(&src))
        {
            return reason("linked");
        }
        let dst_has_text = paragraphs_have_text(&dst_tb.paragraphs);
        if dst_has_text && !overwrite {
            return reason("hasText");
        }
        // 연결 번호는 문서 전체에서 하나뿐이다.
        let mut next_id = self
            .document
            .sections
            .iter()
            .map(|s| textbox_link::max_link_id(&s.paragraphs))
            .max()
            .unwrap_or(0);
        let paras = self
            .link_paragraphs_mut(sec, parent, path)
            .expect("확인한 문단 목록");
        let src_tb = text_box_mut(paras, src).expect("확인한 글상자");
        if src_tb.link_list_id == 0 {
            next_id += 1;
            src_tb.link_list_id = next_id;
        }
        next_id += 1;
        src_tb.link_list_next_id = next_id;
        let dst_tb = text_box_mut(paras, dst).expect("확인한 글상자");
        dst_tb.link_list_id = next_id;
        dst_tb.link_list_next_id = 0;
        // 받는 글상자는 한컴처럼 빈 문단 하나만 둔다. 덮어쓰면 첫 문단 모양을 남긴다.
        let mut empty = Paragraph::new_empty();
        if let Some(first) = dst_tb.paragraphs.first() {
            empty.para_shape_id = first.para_shape_id;
            empty.style_id = first.style_id;
        }
        dst_tb.paragraphs = vec![empty];
        self.flow_linked_text_boxes_at(sec, parent, path, src);
        self.document.sections[sec].raw_stream = None;
        self.finish_link_edit(sec);
        Ok(r#"{"ok":true}"#.to_string())
    }

    /// 본문 글상자 연결 끊기(`unlink_text_box_at_native`).
    pub fn unlink_text_box_native(
        &mut self,
        sec: usize,
        para: usize,
        ctrl: usize,
    ) -> Result<String, HwpError> {
        self.unlink_text_box_at_native(sec, para, &[], (para, ctrl, 0))
    }

    /// 글상자 연결 끊기 — 한컴 [글상자 연결 해제]. 이 글상자 뒤를 끊는다. 마지막 글상자면 앞
    /// 글상자와의 연결을 끊는다. 글은 첫 글상자에 그대로 남고, 끊긴 뒤 글상자는 빈 채로 남는다.
    pub fn unlink_text_box_at_native(
        &mut self,
        sec: usize,
        parent: usize,
        path: &Path,
        key: BoxKey,
    ) -> Result<String, HwpError> {
        if sec >= self.document.sections.len() {
            return Err(HwpError::InvalidField(format!("구역 {} 없음", sec)));
        }
        let Some(chain) = self
            .link_paragraphs(sec, parent, path)
            .and_then(|paras| textbox_link::chain(paras, key))
        else {
            return Ok(r#"{"ok":false}"#.to_string());
        };
        let at = chain.iter().position(|&b| b == key).unwrap_or(0);
        // 끊는 자리: 이 글상자 뒤, 마지막이면 그 앞.
        let cut = if at + 1 < chain.len() { at } else { at - 1 };
        let head = chain[0];
        let paras = self
            .link_paragraphs_mut(sec, parent, path)
            .expect("확인한 문단 목록");
        for (i, &b) in chain.iter().enumerate().skip(cut) {
            let tb = text_box_mut(paras, b).expect("묶음 글상자");
            tb.link_list_next_id = 0;
            if i > cut {
                tb.link_list_id = 0;
            }
        }
        if cut == 0 {
            text_box_mut(paras, head).expect("첫 글상자").link_list_id = 0;
        }
        // 연결이 남으면 다시 나누고, 다 끊겼으면 첫 글상자 줄을 한 상자 안으로 되돌린다.
        if textbox_link::chain(paras, head).is_some() {
            self.flow_linked_text_boxes_at(sec, parent, path, head);
        } else {
            self.relayout_linked_paragraphs(sec, parent, path, &[head], &[]);
        }
        self.document.sections[sec].raw_stream = None;
        self.finish_link_edit(sec);
        Ok(r#"{"ok":true}"#.to_string())
    }

    fn finish_link_edit(&mut self, sec: usize) {
        self.recompose_section(sec);
        self.paginate_if_needed();
    }

    /// 글상자 문단 경로(`path` 끝 마디가 글상자)로 고친 글이 연결 묶음에 있으면 다시 나눈다.
    pub(crate) fn flow_linked_text_boxes_by_text_path(
        &mut self,
        sec: usize,
        parent: usize,
        path: &Path,
    ) {
        if let Some((&(ctrl, k, _), outer)) = path.split_last() {
            let host = outer.last().map_or(parent, |e| e.2);
            self.flow_linked_text_boxes_at(sec, parent, outer, (host, ctrl, k));
        }
    }

    /// 이 글상자가 연결 묶음에 있으면 첫 글상자 문단의 줄을 글상자마다 다시 나눈다.
    /// 글 편집·크기 바꾸기·연결 뒤에 부른다. 연결이 없으면 아무것도 하지 않는다.
    pub(crate) fn flow_linked_text_boxes_at(
        &mut self,
        sec: usize,
        parent: usize,
        path: &Path,
        key: BoxKey,
    ) {
        let Some(paras) = self.link_paragraphs(sec, parent, path) else {
            return;
        };
        let Some(chain) = textbox_link::chain(paras, key) else {
            return;
        };
        // 글상자마다 글 높이(HWPUNIT)
        let heights: Vec<i32> = chain
            .iter()
            .filter_map(|&(p, c, k)| box_height(paras[p].controls.get(c)?, k))
            .collect();
        if heights.len() != chain.len() {
            return;
        }
        self.relayout_linked_paragraphs(sec, parent, path, &chain, &heights);
        let last = chain[chain.len() - 1];
        if let Some(needed) = self
            .link_paragraphs(sec, parent, path)
            .and_then(|paras| last_box_text_height(paras, &chain))
        {
            if let Some(paras) = self.link_paragraphs_mut(sec, parent, path) {
                grow_last_group_box(paras, last, needed);
            }
        }
    }

    /// 첫 글상자 문단을 줄 나눔·세로 위치까지 다시 짜서 글상자 `chain`에 나눈다.
    /// `heights`가 비면 연결이 없는 한 상자로 되돌린다(세로 위치를 이어 붙인다).
    fn relayout_linked_paragraphs(
        &mut self,
        sec: usize,
        parent: usize,
        path: &Path,
        chain: &[BoxKey],
        heights: &[i32],
    ) {
        let styles = self.resolve_render_styles();
        let dpi = self.dpi;
        let is_hwp3_variant = self.document.layout_profile().hwp3_layout();
        let Some(paras) = self.link_paragraphs(sec, parent, path) else {
            return;
        };
        // 글상자 글 폭(px). 문단 여백은 문단마다 `content_for_style`로 다시 뺀다.
        let widths: Vec<f64> = chain
            .iter()
            .map(|&(p, c, k)| {
                Self::cell_metrics_for_control(&paras[p].controls[c], k)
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
        let Some(tb) = self
            .link_paragraphs_mut(sec, parent, path)
            .and_then(|paras| text_box_mut(paras, head))
        else {
            return;
        };
        let text_direction = (tb.list_attr & 0x07) as u8;
        let paragraphs = &mut tb.paragraphs;
        // 문단마다 이미 그 글상자 폭으로 접은 (시작 줄, 글상자) 조각. 처음엔 없다.
        let mut folded: Vec<Vec<(usize, usize)>> = vec![Vec::new(); paragraphs.len()];
        // 한 판에 문단마다 조각 하나씩 바로잡으므로, 앞 문단이 뒤 문단을 미는 만큼 판을 더 돈다.
        for _round in 0..=paragraphs.len() + 2 * chain.len() {
            stack_line_positions(paragraphs, &styles, dpi, is_hwp3_variant);
            if heights.is_empty() {
                break;
            }
            let pieces = distribute_lines(paragraphs, heights, &styles, dpi);
            if same_width {
                break;
            }
            // 한컴처럼 줄마다 그 줄이 놓이는 글상자 폭으로 접는다. 문단 안에서 폭이 다른 글상자로
            // 넘어가면 넘어간 줄부터 다음 글상자 폭으로 다시 접는다(다단 문단과 같은 길).
            let mut changed = false;
            for (pi, para) in paragraphs.iter_mut().enumerate() {
                let want = &pieces[pi];
                let same = want
                    .iter()
                    .zip(&folded[pi])
                    .take_while(|(a, b)| a == b)
                    .count();
                if same == want.len() && same == folded[pi].len() {
                    continue;
                }
                // 처음 어긋난 조각부터 다시 접는다. 접은 조각이 남았는데 그 줄이 이제 앞
                // 글상자에 들면 그 줄부터 앞 글상자 폭으로 되접는다.
                let (line, b) = match want.get(same) {
                    Some(&piece) => piece,
                    None => (folded[pi][same].0, want[same - 1].1),
                };
                folded[pi].truncate(same);
                if same < want.len() {
                    folded[pi].push((line, b));
                }
                let style = styles.para_styles.get(para.para_shape_id as usize);
                let paragraph_box = ParagraphBox::content_for_style(widths[b], style, dpi);
                let originals = if text_direction != 0 {
                    vertical_objects::stand_in(para, &styles, dpi)
                } else {
                    Vec::new()
                };
                if line == 0 {
                    reflow_line_segs(para, paragraph_box, &styles, dpi);
                } else {
                    reflow_line_segs_after(para, line, paragraph_box, &styles, dpi);
                }
                // 세로쓰기는 그리기와 같은 세로 전진으로 열을 다시 나눈다.
                if text_direction != 0 {
                    rebreak_vertical_line_segs_after(
                        para,
                        line,
                        &styles,
                        widths[b],
                        text_direction,
                        dpi,
                    );
                    vertical_objects::restore(para, originals);
                }
                changed = true;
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
        self.mark_paragraph_dirty(sec, if path.is_empty() { head.0 } else { parent });
    }
}

/// 묶음 안 연결의 마지막 글상자가 남은 글을 다 담는 높이(여백 포함, HWPUNIT). 가로쓰기만 잰다.
fn last_box_text_height(paras: &[Paragraph], chain: &[BoxKey]) -> Option<i32> {
    let last = *chain.last()?;
    match paras.get(last.0)?.controls.get(last.1)? {
        Control::Shape(shape) if matches!(shape.as_ref(), ShapeObject::Group(_)) => {}
        _ => return None,
    }
    let head = textbox_link::text_box_at(paras, chain[0])?;
    if head.list_attr & 0x07 != 0 {
        return None;
    }
    // 마지막 조각의 줄 세로 위치는 그 글상자 위에서 잰 값이다(`distribute_lines`).
    let slices = textbox_link::split_lines(&head.paragraphs, chain.len());
    let text = slices
        .last()?
        .iter()
        .flat_map(|&(p, start, end)| {
            let segs = &head.paragraphs[p].line_segs;
            let end = end.min(segs.len());
            &segs[start.min(end)..end]
        })
        .map(|line| line.vertical_pos + line.line_height)
        .max()?;
    let tb = textbox_link::text_box_at(paras, last)?;
    Some(text + i32::from(tb.margin_top) + i32::from(tb.margin_bottom))
}

/// 한컴 12.30은 묶음 안 연결의 마지막 글상자가 남은 글에 맞춰 자란 높이를 그 자식의 크기 행렬과
/// 묶음 크기에 새겨 저장한다(14000×7000 → 세로 배율 3.195143, 묶음 38000×25366). 새기지 않으면
/// 한컴은 그 글상자에 첫 줄부터 다시 그린다. 묶음 밖 글상자는 그릴 때 자라므로 여기서 두지 않는다.
/// 줄이지는 않는다.
fn grow_last_group_box(paras: &mut [Paragraph], (p, c, mut k): BoxKey, needed: i32) {
    let Some(Control::Shape(shape)) = paras.get_mut(p).and_then(|para| para.controls.get_mut(c))
    else {
        return;
    };
    let Some(child) = shape.textbox_shape_at_mut(k) else {
        return;
    };
    let sa = child.shape_attr();
    let (_, drawn) = sa.rendered_extent();
    if child.common().size_protect || drawn <= 0.0 || drawn.round() as i32 >= needed {
        return;
    }
    let factor = f64::from(needed) / drawn;
    let turned =
        sa.render_b != 0.0 || sa.render_c != 0.0 || sa.render_sx < 0.0 || sa.render_sy < 0.0;
    child.common_mut().height = needed as u32;
    let sa = child.shape_attr_mut();
    // 그려진 외접 상자의 위 변. 돌리거나 뒤집은 글상자는 이 변을 둔 채 쪽 세로로 늘인다.
    let top = sa.render_ty
        + (sa.render_c * f64::from(sa.original_width)).min(0.0)
        + (sa.render_sy * f64::from(sa.original_height)).min(0.0);
    let bottom = top + f64::from(needed);
    if turned {
        let (scale, rotation) = turned_text_box::scale_and_rotation(
            sa,
            [
                sa.render_sx,
                sa.render_b,
                sa.render_c * factor,
                sa.render_sy * factor,
            ],
        );
        let at = (sa.render_tx, top + (sa.render_ty - top) * factor);
        DocumentCore::store_group_rendering(sa, at, scale, rotation);
    } else {
        scale_own_height(sa, factor);
        sa.current_height = needed as u32;
    }
    sa.rotation_center.y = needed / 2;

    // 글상자를 품은 묶음마다 틀 아래를 늘린다. 현재 크기와 원본 크기의 배율은 지킨다.
    let mut shape = shape.as_mut();
    while let ShapeObject::Group(group) = shape {
        let sa = &mut group.shape_attr;
        let frame = f64::from(sa.original_height) * sa.render_sy;
        let height = bottom - sa.render_ty;
        if frame > 0.0 && height > frame + 0.5 {
            let grow = |v: u32| (f64::from(v) * height / frame).round() as u32;
            sa.original_height = grow(sa.original_height);
            sa.current_height = grow(sa.current_height);
            group.common.height = height.round() as u32;
            sa.rotation_center.y = (group.common.height / 2) as i32;
        }
        let mut next = None;
        for child in &mut group.children {
            let count = child.textbox_shape_count();
            if k < count {
                next = Some(child);
                break;
            }
            k -= count;
        }
        let Some(child) = next else {
            return;
        };
        shape = child;
    }
}

/// 묶음 자식을 제 위쪽 변에 둔 채 세로로 늘인다. 자식 자신의 크기 행렬(마지막 쌍)에 배율을 새긴다.
fn scale_own_height(sa: &mut crate::model::shape::ShapeComponentAttr, factor: f64) {
    sa.render_b *= factor;
    sa.render_sy *= factor;
    // 개수(2바이트), 이동, (크기, 회전) 쌍. 행렬은 f64 여섯 개다. 없으면 저장기가 합성 행렬로 만든다.
    const MATRIX: usize = 6 * 8;
    let raw = &mut sa.raw_rendering;
    if raw.len() < 2 + 3 * MATRIX {
        return;
    }
    let pairs = usize::from(u16::from_le_bytes([raw[0], raw[1]]));
    let end = 2 + MATRIX + pairs * 2 * MATRIX;
    if pairs == 0 || raw.len() < end {
        return;
    }
    for column in [1, 4] {
        let at = end - 2 * MATRIX + column * 8;
        let v = f64::from_le_bytes(raw[at..at + 8].try_into().expect("8바이트"));
        raw[at..at + 8].copy_from_slice(&(v * factor).to_le_bytes());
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
/// (문단 첫 줄은 앞 간격을 둔다). 문단마다 (시작 줄, 글상자) 조각을 준다. 첫 조각은 늘 0줄부터다.
fn distribute_lines(
    paragraphs: &mut [Paragraph],
    heights: &[i32],
    styles: &crate::renderer::style_resolver::ResolvedStyleSet,
    dpi: f64,
) -> Vec<Vec<(usize, usize)>> {
    let mut pieces = Vec::with_capacity(paragraphs.len());
    let mut current = 0usize;
    let mut origin = 0i32;
    let mut first_in_box = true;
    for para in paragraphs.iter_mut() {
        let before = styles
            .para_styles
            .get(para.para_shape_id as usize)
            .map(|s| crate::renderer::px_to_hwpunit(s.spacing_before, dpi))
            .unwrap_or(0);
        let mut own = vec![(0usize, current)];
        for (li, line) in para.line_segs.iter_mut().enumerate() {
            let v = line.vertical_pos;
            let bottom = v - origin + line.line_height;
            if !first_in_box && bottom > heights[current] && current + 1 < heights.len() {
                current += 1;
                origin = if li == 0 { v - before } else { v };
                if li == 0 {
                    own[0].1 = current;
                } else {
                    own.push((li, current));
                }
            }
            line.vertical_pos = v - origin;
            first_in_box = false;
        }
        pieces.push(own);
    }
    pieces
}
