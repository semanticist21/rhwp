//! 떠 있는 수식의 선언 프레임과 표시 내용 상자를 분리한다.

use crate::model::bin_data::BinDataContent;
use crate::model::shape::{CaptionDirection, CaptionVertAlign};
use crate::model::{control::Equation, style::Alignment};
use crate::renderer::equation::{self, inline_box};
use crate::renderer::hwpunit_to_px;
use crate::renderer::page_layout::LayoutRect;
use crate::renderer::render_tree::{
    BoundingBox, EquationNode, PageLayoutContext, RenderNode, RenderNodeType,
};
use crate::renderer::style_resolver::ResolvedStyleSet;

use super::{CellContext, CellPathEntry, LayoutEngine};

/// 수식 캡션을 그릴 재료: 문단 서식·저장소와, 수식이 든 문단의 문맥(본문이면 None).
/// `editable` 이 거짓이면 캡션 글줄에 편집 경로를 달지 않는다(경로 주소가 없는 자리).
pub(super) struct EquationCaptionHost<'a> {
    pub styles: &'a ResolvedStyleSet,
    pub bin_data_content: &'a [BinDataContent],
    pub outer: Option<&'a CellContext>,
    pub editable: bool,
}

impl LayoutEngine {
    /// 수식 캡션 글줄의 문맥: 수식이 든 문단 문맥 뒤에 [(수식, 0, 캡션 문단)]을 붙인다(그림 캡션과 같은 셀 0).
    pub(super) fn equation_caption_context(
        outer: Option<&CellContext>,
        para_index: usize,
        control_index: usize,
    ) -> CellContext {
        let mut ctx = outer.cloned().unwrap_or(CellContext {
            in_textbox: false,
            parent_para_index: para_index,
            path: Vec::new(),
        });
        ctx.path.push(CellPathEntry {
            control_index,
            cell_index: 0,
            cell_para_index: 0,
            text_direction: 0,
        });
        ctx
    }

    /// 수식 상자(`frame`) 둘레에 캡션을 그린다. 위·아래 캡션은 상자 폭(여백 확대 포함), 왼쪽·오른쪽은
    /// 캡션 폭으로 상자 옆에 두고 상자 높이에서 자른다(그림 캡션과 같은 배치).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn layout_equation_caption(
        &self,
        tree: &mut PageLayoutContext,
        parent: &mut RenderNode,
        eq: &Equation,
        frame: BoundingBox,
        host: &EquationCaptionHost<'_>,
        section_index: usize,
        para_index: usize,
        control_index: usize,
        col_area: &LayoutRect,
    ) {
        let Some(caption) = eq.caption.as_ref() else {
            return;
        };
        let spacing = hwpunit_to_px(i32::from(caption.spacing), self.dpi);
        let caption_h = self.calculate_caption_height(&eq.caption, host.styles);
        let ext_left = hwpunit_to_px(
            caption.margin_extension_left(&eq.common.margin) as i32,
            self.dpi,
        );
        let ext_w = hwpunit_to_px(
            caption.text_width(eq.common.width, &eq.common.margin) as i32 - eq.common.width as i32,
            self.dpi,
        )
        .max(0.0);
        let side_w = hwpunit_to_px(caption.width as i32, self.dpi);
        let side_y = frame.y
            + match caption.vert_align {
                CaptionVertAlign::Top => 0.0,
                CaptionVertAlign::Center => (frame.height - caption_h).max(0.0) / 2.0,
                CaptionVertAlign::Bottom => (frame.height - caption_h).max(0.0),
            };
        let (x, w, y) = match caption.direction {
            CaptionDirection::Top => (
                frame.x - ext_left,
                frame.width + ext_w,
                frame.y - spacing - caption_h,
            ),
            CaptionDirection::Bottom => (
                frame.x - ext_left,
                frame.width + ext_w,
                frame.y + frame.height + spacing,
            ),
            CaptionDirection::Left => (frame.x - spacing - side_w, side_w, side_y),
            CaptionDirection::Right => (frame.x + frame.width + spacing, side_w, side_y),
        };
        let first = parent.children.len();
        self.layout_caption(
            tree,
            parent,
            caption,
            host.styles,
            col_area,
            x,
            w,
            y,
            host.bin_data_content,
            host.editable
                .then(|| Self::equation_caption_context(host.outer, para_index, control_index)),
            crate::renderer::render_tree::CaptionOwner::new(
                Some(section_index),
                Some(para_index),
                Some(control_index),
                crate::renderer::render_tree::CaptionControlKind::Image,
            ),
        );
        Self::clip_side_caption(
            parent,
            first,
            caption,
            x,
            w,
            frame.y,
            frame.y + frame.height,
        );
    }

    /// 캡션이 차지하는 바깥 상자 덧폭: (왼쪽, 위, 오른쪽, 아래) px.
    pub(super) fn equation_caption_outsets(
        &self,
        eq: &Equation,
        styles: &ResolvedStyleSet,
    ) -> (f64, f64, f64, f64) {
        let Some(caption) = eq.caption.as_ref() else {
            return (0.0, 0.0, 0.0, 0.0);
        };
        let spacing = hwpunit_to_px(i32::from(caption.spacing), self.dpi);
        let caption_h = self.calculate_caption_height(&eq.caption, styles);
        let side = hwpunit_to_px(caption.width as i32, self.dpi) + spacing;
        match caption.direction {
            CaptionDirection::Top => (0.0, caption_h + spacing, 0.0, 0.0),
            CaptionDirection::Bottom => (0.0, 0.0, 0.0, caption_h + spacing),
            CaptionDirection::Left => (side, 0.0, 0.0, 0.0),
            CaptionDirection::Right => (0.0, 0.0, side, 0.0),
        }
    }
}

impl LayoutEngine {
    /// 실제 개체의 기준 영역·정렬·부호 있는 오프셋을 공통 배치 계약으로 해소한다.
    /// 선언 프레임은 정렬에, 논리 내용 상자는 수식 표시와 기준선에 사용한다.
    /// 이미 줄에 등록된 인라인 수식의 소유는 호출자가 유지한다.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn layout_floating_equation(
        &self,
        tree: &mut PageLayoutContext,
        parent: &mut RenderNode,
        eq: &Equation,
        section_index: usize,
        para_index: usize,
        control_index: usize,
        col_area: &LayoutRect,
        body_area: &LayoutRect,
        paper_area: &LayoutRect,
        para_y: f64,
        alignment: Alignment,
        host: &EquationCaptionHost<'_>,
    ) {
        let horizontal = inline_box::horizontal_metrics(eq);
        let eq_h = hwpunit_to_px(equation::flow_height_hwp(eq) as i32, self.dpi);
        let (frame_w, frame_h) = if eq.common.treat_as_char {
            // 별도 인라인 좌표가 없는 경로의 기존 문단 정렬을 유지한다.
            (
                hwpunit_to_px(horizontal.occupied_width_hwp(), self.dpi),
                eq_h,
            )
        } else {
            self.resolve_object_size(&eq.common, col_area, body_area, paper_area)
        };
        // 캡션이 있으면 개체 위치는 캡션까지 품은 상자 기준이다(그림 캡션 상자와 같다).
        let (cap_l, cap_t, cap_r, cap_b) = self.equation_caption_outsets(eq, host.styles);
        let (box_x, box_y) = self.compute_object_position(
            &eq.common,
            frame_w + cap_l + cap_r,
            frame_h + cap_t + cap_b,
            col_area,
            col_area,
            body_area,
            paper_area,
            para_y,
            alignment,
        );
        let (eq_x, eq_y) = (box_x + cap_l, box_y + cap_t);
        // 호출자가 마지막 자식을 수식 노드로 보고 주소를 덧붙이므로 캡션을 먼저 그린다.
        self.layout_equation_caption(
            tree,
            parent,
            eq,
            BoundingBox::new(eq_x, eq_y, frame_w, frame_h),
            host,
            section_index,
            para_index,
            control_index,
            col_area,
        );

        let font_size_px = hwpunit_to_px(eq.font_size as i32, self.dpi);
        let equation::PaintParts {
            layout_box,
            color_str,
            svg_content,
        } = equation::paint_parts(eq, self.dpi);
        let mut node = RenderNode::new(
            tree.next_id(),
            RenderNodeType::Equation(EquationNode {
                svg_content,
                layout_box,
                color_str,
                color: eq.color,
                script: eq.script.clone(),
                font_size: font_size_px,
                section_index: Some(section_index),
                para_index: Some(para_index),
                control_index: Some(control_index),
                cell_index: None,
                cell_para_index: None,
                note_ref: None,
            }),
            BoundingBox::new(
                horizontal.content_origin_x(eq_x, self.dpi),
                eq_y,
                hwpunit_to_px(horizontal.content_width_hwp, self.dpi),
                eq_h,
            ),
        );
        if !eq.common.treat_as_char {
            node.set_layer(Self::render_layer_from_common(
                &eq.common,
                para_index,
                control_index,
            ));
        }
        parent.children.push(node);
    }
}
