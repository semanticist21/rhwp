//! 도형 생성/속성/그룹 native 명령 (object_ops 분할, #1904).

pub(super) mod group_geometry;
// 한컴 다각형 편집의 꼭짓점 읽기·고치기.
mod points;
mod preserved_child;
mod shadow_props;
mod text_art;

use super::MIN_SHAPE_SIZE;
use crate::document_core::commands::text_editing::CellReflowMetrics;
use crate::document_core::helpers::{get_textbox_at, get_textbox_from_shape};
use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::control::Control;
use crate::model::event::DocumentEvent;
use crate::model::paragraph::Paragraph;
use crate::model::shape::{
    turned_text_box, Caption, CaptionDirection, CaptionVertAlign, ShapeObject,
};
use crate::renderer::layout::shape_layout::grown_text_box_height;
use crate::renderer::style_resolver::ResolvedStyleSet;

/// The placement of an object stacked with the others of the section: a drawing object or a
/// picture. Both draw in one order (plane, z order, path), so ordering one against the other
/// has to see both.
fn stacked_common(ctrl: &Control) -> Option<&crate::model::shape::CommonObjAttr> {
    match ctrl {
        Control::Shape(shape) => Some(shape.common()),
        Control::Picture(picture) => Some(&picture.common),
        _ => None,
    }
}

fn stacked_common_mut(ctrl: &mut Control) -> Option<&mut crate::model::shape::CommonObjAttr> {
    match ctrl {
        Control::Shape(shape) => Some(shape.common_mut()),
        Control::Picture(picture) => Some(&mut picture.common),
        _ => None,
    }
}

#[derive(Clone, Copy, Default, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
enum ZOrderControlKind {
    #[default]
    Shape,
    Picture,
    Equation,
}

#[derive(serde::Deserialize)]
#[serde(untagged)]
enum ZOrderPair {
    // Untagged struct variants accept maps, not positional arrays.
    Object {
        ppi: u32,
        ci: u32,
        z: i32,
        #[serde(default)]
        kind: ZOrderControlKind,
    },
}

impl ZOrderControlKind {
    fn matches(self, control: &Control) -> bool {
        match (self, control) {
            // a picture stacks with the drawing objects under the same kind
            (Self::Shape, Control::Shape(_) | Control::Picture(_)) => true,
            (Self::Picture, Control::Picture(picture)) => !picture.common.treat_as_char,
            (Self::Equation, Control::Equation(equation)) => !equation.common.treat_as_char,
            _ => false,
        }
    }
}

#[derive(Clone, Copy)]
struct OrderedControl {
    rank: i32,
    para: usize,
    index: usize,
    kind: ZOrderControlKind,
}

impl OrderedControl {
    fn address(self) -> (usize, usize) {
        (self.para, self.index)
    }
}

fn z_order_plane(wrap: crate::model::shape::TextWrap) -> u8 {
    use crate::model::shape::TextWrap;
    match wrap {
        TextWrap::BehindText => 1,
        TextWrap::InFrontOfText => 3,
        _ => 2,
    }
}

impl DocumentCore {
    pub(crate) fn shape_caption_ref(shape: &ShapeObject) -> Option<&Caption> {
        match shape {
            ShapeObject::Line(s) => s.drawing.caption.as_ref(),
            ShapeObject::Rectangle(s) => s.drawing.caption.as_ref(),
            ShapeObject::Ellipse(s) => s.drawing.caption.as_ref(),
            ShapeObject::Arc(s) => s.drawing.caption.as_ref(),
            ShapeObject::Polygon(s) => s.drawing.caption.as_ref(),
            ShapeObject::Curve(s) => s.drawing.caption.as_ref(),
            ShapeObject::Group(s) => s.caption.as_ref(),
            ShapeObject::Picture(s) => s.caption.as_ref(),
            ShapeObject::Chart(s) => s.caption.as_ref(),
            ShapeObject::Ole(s) => s.caption.as_ref(),
        }
    }

    pub(crate) fn shape_caption_mut(shape: &mut ShapeObject) -> &mut Option<Caption> {
        match shape {
            ShapeObject::Line(s) => &mut s.drawing.caption,
            ShapeObject::Rectangle(s) => &mut s.drawing.caption,
            ShapeObject::Ellipse(s) => &mut s.drawing.caption,
            ShapeObject::Arc(s) => &mut s.drawing.caption,
            ShapeObject::Polygon(s) => &mut s.drawing.caption,
            ShapeObject::Curve(s) => &mut s.drawing.caption,
            ShapeObject::Group(s) => &mut s.caption,
            ShapeObject::Picture(s) => &mut s.caption,
            ShapeObject::Chart(s) => &mut s.caption,
            ShapeObject::Ole(s) => &mut s.caption,
        }
    }

    fn clear_shape_caption(shape: &mut ShapeObject) -> bool {
        let had_caption = Self::shape_caption_ref(shape).is_some()
            || shape
                .drawing()
                .is_some_and(|drawing| drawing.caption.is_some());
        match shape {
            ShapeObject::Line(s) => s.drawing.caption = None,
            ShapeObject::Rectangle(s) => s.drawing.caption = None,
            ShapeObject::Ellipse(s) => s.drawing.caption = None,
            ShapeObject::Arc(s) => s.drawing.caption = None,
            ShapeObject::Polygon(s) => s.drawing.caption = None,
            ShapeObject::Curve(s) => s.drawing.caption = None,
            ShapeObject::Group(s) => s.caption = None,
            ShapeObject::Picture(s) => s.caption = None,
            ShapeObject::Chart(s) => {
                s.caption = None;
                s.drawing.caption = None;
            }
            ShapeObject::Ole(s) => {
                s.caption = None;
                s.drawing.caption = None;
            }
        }
        if had_caption {
            shape.common_mut().attr &= !(1 << 29);
        }
        had_caption
    }

    fn format_shape_caption_props_json(shape: &ShapeObject) -> String {
        let caption = Self::shape_caption_ref(shape);
        format!(
            ",\"hasCaption\":{},\"captionDirection\":\"{}\",\"captionVertAlign\":\"{}\",\"captionWidth\":{},\"captionSpacing\":{},\"captionMaxWidth\":{},\"captionIncludeMargin\":{},\"captionSingleLine\":{}",
            caption.is_some(),
            caption.map_or("Bottom", |cap| match cap.direction {
                CaptionDirection::Left => "Left",
                CaptionDirection::Right => "Right",
                CaptionDirection::Top => "Top",
                CaptionDirection::Bottom => "Bottom",
            }),
            caption.map_or("Top", |cap| match cap.vert_align {
                CaptionVertAlign::Top => "Top",
                CaptionVertAlign::Center => "Center",
                CaptionVertAlign::Bottom => "Bottom",
            }),
            caption.map_or(0u32, |cap| cap.width),
            caption.map_or(0i16, |cap| cap.spacing),
            caption.map_or(0u32, |cap| cap.max_width),
            caption.map_or(false, |cap| cap.include_margin),
            caption.is_some_and(|cap| cap.line_wrap == 1),
        )
    }

    fn apply_shape_caption_props(shape: &mut ShapeObject, props_json: &str) -> bool {
        use crate::document_core::helpers::{json_bool, json_i16, json_str, json_u32};

        let Some(has_caption) = json_bool(props_json, "hasCaption") else {
            return false;
        };
        if !has_caption {
            return Self::clear_shape_caption(shape);
        }

        let default_max_width = shape.common().stored_dimensions(shape.shape_attr()).0;
        let ole = matches!(shape, ShapeObject::Ole(_));
        let numbering = shape.common().numbering_type;
        let mut created = false;
        {
            let caption_slot = Self::shape_caption_mut(shape);
            if caption_slot.is_none() {
                // 크기·간격을 주지 않으면 표 캡션처럼 30mm·3mm로 만든다.
                let mut caption = Caption {
                    max_width: default_max_width,
                    width: 8504,
                    spacing: 850,
                    ..Default::default()
                };
                // 한컴 12.30에서 그리기 개체 캡션은 그림 캡션처럼 번호 뒤에 마침표가 없다("그림 N").
                // OLE 개체는 HWP 그림 번호 뒤 마침표를 지킨다.
                caption
                    .paragraphs
                    .push(super::common::new_caption_paragraph(
                        numbering,
                        if ole { '.' } else { '\0' },
                    ));
                *caption_slot = Some(caption);
                created = true;
            }

            if let Some(caption) = caption_slot.as_mut() {
                if let Some(v) = json_str(props_json, "captionDirection") {
                    caption.direction = match v.as_str() {
                        "Left" => CaptionDirection::Left,
                        "Right" => CaptionDirection::Right,
                        "Top" => CaptionDirection::Top,
                        _ => CaptionDirection::Bottom,
                    };
                }
                if let Some(v) = json_str(props_json, "captionVertAlign") {
                    caption.vert_align = match v.as_str() {
                        "Center" => CaptionVertAlign::Center,
                        "Bottom" => CaptionVertAlign::Bottom,
                        _ => CaptionVertAlign::Top,
                    };
                }
                if let Some(v) = json_u32(props_json, "captionWidth") {
                    caption.width = v;
                }
                if let Some(v) = json_i16(props_json, "captionSpacing") {
                    caption.spacing = v;
                }
                if let Some(v) = json_bool(props_json, "captionIncludeMargin") {
                    caption.include_margin = v;
                }
                if let Some(v) = json_bool(props_json, "captionSingleLine") {
                    caption.line_wrap = u8::from(v);
                }
            }
        }

        if created {
            shape.common_mut().attr |= 1 << 29;
        }
        created
    }

    fn resolve_shape_control_ref(
        &self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
    ) -> Result<&ShapeObject, HwpError> {
        let section = self.document.sections.get(section_idx).ok_or_else(|| {
            HwpError::RenderError(format!("구역 인덱스 {} 범위 초과", section_idx))
        })?;

        let body_len = section.paragraphs.len();
        let para = if parent_para_idx < body_len {
            section.paragraphs.get(parent_para_idx).ok_or_else(|| {
                HwpError::RenderError(format!("문단 인덱스 {} 범위 초과", parent_para_idx))
            })?
        } else {
            let mut virtual_idx = parent_para_idx - body_len;
            let mut found = None;
            'outer: for body_para in &section.paragraphs {
                for ctrl in &body_para.controls {
                    if let Control::Endnote(en) = ctrl {
                        if virtual_idx < en.paragraphs.len() {
                            found = en.paragraphs.get(virtual_idx);
                            break 'outer;
                        }
                        virtual_idx -= en.paragraphs.len();
                    }
                }
            }
            found.ok_or_else(|| {
                HwpError::RenderError(format!("문단 인덱스 {} 범위 초과", parent_para_idx))
            })?
        };

        let ctrl = para.controls.get(control_idx).ok_or_else(|| {
            HwpError::RenderError(format!("컨트롤 인덱스 {} 범위 초과", control_idx))
        })?;
        match ctrl {
            Control::Shape(s) => Ok(s.as_ref()),
            _ => Err(HwpError::RenderError(
                "지정된 컨트롤이 Shape이 아닙니다".to_string(),
            )),
        }
    }
    fn resolve_shape_control_mut(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
    ) -> Result<&mut ShapeObject, HwpError> {
        let section = self.document.sections.get_mut(section_idx).ok_or_else(|| {
            HwpError::RenderError(format!("구역 인덱스 {} 범위 초과", section_idx))
        })?;

        let body_len = section.paragraphs.len();
        let para = if parent_para_idx < body_len {
            section.paragraphs.get_mut(parent_para_idx).ok_or_else(|| {
                HwpError::RenderError(format!("문단 인덱스 {} 범위 초과", parent_para_idx))
            })?
        } else {
            let mut virtual_idx = parent_para_idx - body_len;
            let mut found = None;
            'outer: for body_para in &mut section.paragraphs {
                for ctrl in &mut body_para.controls {
                    if let Control::Endnote(en) = ctrl {
                        if virtual_idx < en.paragraphs.len() {
                            found = en.paragraphs.get_mut(virtual_idx);
                            break 'outer;
                        }
                        virtual_idx -= en.paragraphs.len();
                    }
                }
            }
            found.ok_or_else(|| {
                HwpError::RenderError(format!("문단 인덱스 {} 범위 초과", parent_para_idx))
            })?
        };

        let ctrl = para.controls.get_mut(control_idx).ok_or_else(|| {
            HwpError::RenderError(format!("컨트롤 인덱스 {} 범위 초과", control_idx))
        })?;
        match ctrl {
            Control::Shape(s) => Ok(s.as_mut()),
            _ => Err(HwpError::RenderError(
                "지정된 컨트롤이 Shape이 아닙니다".to_string(),
            )),
        }
    }
    /// 글상자의 문단을 지금 줄 길이로 다시 나눈다. `path` 마지막 항목은 (도형, 글상자, _)이다.
    pub(crate) fn reflow_text_box(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
    ) {
        let count = self
            .get_cell_paragraphs_mut_by_path(section_idx, parent_para_idx, path)
            .map_or(0, |paras| paras.len());
        let mut inner = path.to_vec();
        let last = inner.len() - 1;
        for i in 0..count {
            inner[last].2 = i;
            self.reflow_cell_paragraph_by_path(section_idx, parent_para_idx, &inner, i);
        }
        self.recalculate_cell_paragraph_vpos_by_path(section_idx, parent_para_idx, path, 0, None);
    }
    /// 글상자(Shape) 속성 조회 (네이티브).
    pub fn get_shape_properties_native(
        &self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
    ) -> Result<String, HwpError> {
        let shape = self.resolve_shape_control_ref(section_idx, parent_para_idx, control_idx)?;

        let c = shape.common();
        let common_json = Self::common_obj_attr_to_json(c);

        // TextBox 속성
        let tb_json = if let Some(tb) = get_textbox_from_shape(shape) {
            let va = match tb.vertical_align {
                crate::model::table::VerticalAlign::Top => "Top",
                crate::model::table::VerticalAlign::Center => "Center",
                crate::model::table::VerticalAlign::Bottom => "Bottom",
            };
            format!(
                ",\"tbMarginLeft\":{},\"tbMarginRight\":{},\"tbMarginTop\":{},\"tbMarginBottom\":{},\"tbVerticalAlign\":\"{}\",\"tbTextDirection\":\"{}\"",
                tb.margin_left, tb.margin_right, tb.margin_top, tb.margin_bottom, va,
                textbox_direction_name(tb)
            )
        } else {
            String::new()
        };

        // 테두리 / 회전 / 채우기 정보
        let drawing = shape.drawing();
        let extra_json = if let Some(d) = drawing {
            let sa = &d.shape_attr;
            let fill = &d.fill;
            let fill_type = match fill.fill_type {
                crate::model::style::FillType::None => "none",
                crate::model::style::FillType::Solid => "solid",
                crate::model::style::FillType::Gradient => "gradient",
                crate::model::style::FillType::Image => "image",
            };
            // borderAttr 비트필드 분해
            let bl = &d.border_line;
            let line_type = bl.attr & 0x3F; // bits 0-5: 선 종류 (0~17)
            let line_end_shape = (bl.attr >> 6) & 0x0F; // bits 6-9: 끝 모양
            let arrow_start = (bl.attr >> 10) & 0x3F; // bits 10-15: 화살표 시작 모양
            let arrow_end = (bl.attr >> 16) & 0x3F; // bits 16-21: 화살표 끝 모양
            let arrow_start_size = (bl.attr >> 22) & 0x0F; // bits 22-25: 화살표 시작 크기
            let arrow_end_size = (bl.attr >> 26) & 0x0F; // bits 26-29: 화살표 끝 크기

            let mut extra = format!(
                ",\"borderColor\":{},\"borderWidth\":{},\"borderAttr\":{},\"borderOutlineStyle\":{},\"lineAlpha\":{}\
                ,\"lineType\":{},\"lineEndShape\":{}\
                ,\"arrowStart\":{},\"arrowEnd\":{},\"arrowStartSize\":{},\"arrowEndSize\":{}\
                ,\"arrowStartFill\":{},\"arrowEndFill\":{}\
                ,\"rotationAngle\":{},\"horzFlip\":{},\"vertFlip\":{}\
                ,\"skewX\":{},\"skewY\":{}\
                ,\"fillType\":\"{}\"",
                bl.color, bl.width, bl.attr, bl.outline_style, bl.alpha,
                line_type, line_end_shape,
                arrow_start, arrow_end, arrow_start_size, arrow_end_size,
                bl.attr & 0x4000_0000 != 0, bl.attr & 0x8000_0000 != 0,
                sa.rotation_angle, sa.horz_flip, sa.vert_flip,
                skew_degrees(sa).0, skew_degrees(sa).1,
                fill_type
            );
            // 단색 채우기
            if let Some(ref s) = fill.solid {
                extra.push_str(&format!(
                    ",\"fillBgColor\":{},\"fillPatColor\":{},\"fillPatType\":{}",
                    s.background_color, s.pattern_color, s.pattern_type
                ));
            }
            // 그러데이션 채우기
            if let Some(ref g) = fill.gradient {
                extra.push_str(&format!(
                    ",\"gradientType\":{},\"gradientAngle\":{},\"gradientCenterX\":{},\"gradientCenterY\":{},\"gradientBlur\":{}",
                    g.gradient_type, g.angle, g.center_x, g.center_y, g.blur
                ));
                extra.push_str(&gradient_stops_json(g));
            }
            if let Some(ref image) = fill.image {
                extra.push_str(&crate::document_core::helpers::image_fill_json(image));
            }
            if let Some(ref image) = fill.image {
                extra.push_str(&crate::document_core::helpers::image_fill_json(image));
            }
            extra.push_str(&format!(",\"fillAlpha\":{}", fill.alpha));
            // 그림자
            extra.push_str(&shadow_props::shadow_json(d));
            extra.push_str(&format!(",\"scInstId\":{}", d.inst_id));
            extra
        } else if let crate::model::shape::ShapeObject::Group(group) = shape {
            // 묶음 회전·대칭(한컴 12.30 개체 속성 > 배치)
            let sa = &group.shape_attr;
            format!(
                ",\"rotationAngle\":{},\"horzFlip\":{},\"vertFlip\":{}{}",
                sa.rotation_angle,
                sa.horz_flip,
                sa.vert_flip,
                shadow_props::group_shadow_json(shape)
            )
        } else {
            String::new()
        };

        // Rectangle 전용: 모서리 곡률
        let round_json = if let crate::model::shape::ShapeObject::Rectangle(ref rect) = shape {
            format!(",\"roundRate\":{}", rect.round_rate)
        } else if let crate::model::shape::ShapeObject::Ellipse(ref ellipse) = shape {
            ellipse_arc_json(ellipse)
        } else if let crate::model::shape::ShapeObject::Arc(ref arc) = shape {
            // 호 테두리: 0 호·1 부채꼴·2 활(한컴 개체 속성 > 호 테두리)
            format!(",\"arcType\":{}", arc.arc_type)
        } else {
            String::new()
        };

        // 연결선 종류·가운데 점 좌표와 그 점을 옮기는 축
        // 직선은 돌리기 전 틀 크기(current)도 준다. 한/글 12.30 배치 탭은 돌린 직선의 크기 칸에 이 원래 크기를 보인다.
        let connector_json = if let crate::model::shape::ShapeObject::Line(ref line) = shape {
            let sa = &line.drawing.shape_attr;
            format!(
                ",\"frameWidth\":{},\"frameHeight\":{}{}",
                sa.current_width,
                sa.current_height,
                super::connector::connector_props_json(line)
            )
        } else {
            String::new()
        };

        let caption_json = Self::format_shape_caption_props_json(shape);
        Ok(format!(
            "{{{}{}{}{}{}{}}}",
            common_json, tb_json, extra_json, round_json, connector_json, caption_json
        ))
    }
    pub(super) fn validate_image_fill_reference(&self, props: &str) -> Result<(), HwpError> {
        if let Some(id) = crate::document_core::helpers::json_u32(props, "imageBinDataId") {
            let valid = id
                .checked_sub(1)
                .and_then(|index| self.document.doc_info.bin_data_list.get(index as usize))
                .is_some_and(|entry| {
                    entry.data_type != crate::model::bin_data::BinDataType::Storage
                });
            if !valid {
                return Err(HwpError::InvalidField(format!(
                    "문서에 없는 그림 자원: {id}"
                )));
            }
        }
        Ok(())
    }

    /// 글상자(Shape) 속성 변경 (네이티브).
    pub fn set_shape_properties_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
        props_json: &str,
    ) -> Result<String, HwpError> {
        use crate::document_core::helpers::{json_bool, json_i16, json_i32, json_str, json_u8};

        let caption_styles = self.resolve_render_styles();
        let (dpi, hwp3_layout) = (self.dpi, self.document.layout_profile().hwp3_layout());
        self.validate_image_fill_reference(props_json)?;
        // 글자처럼 취급 전환·글자처럼 취급한 도형의 크기 편집은 문단 저장 줄을 다시 새긴다.
        let stored_end_before = self
            .document
            .sections
            .get(section_idx)
            .and_then(|section| section.paragraphs.get(parent_para_idx))
            .and_then(crate::renderer::composer::paragraph_flow_end);
        // 그려진 높이는 연결된 글상자가 앞 상자에서 넘겨받은 글도 담는다.
        let shape = self.resolve_shape_control_ref(section_idx, parent_para_idx, control_idx)?;
        let drawn_height = starts_turning(shape, props_json)
            .then(|| {
                self.rendered_object_origin_hu(section_idx, parent_para_idx, control_idx, shape)
            })
            .flatten()
            .map(|(_, _, height)| height as u32);
        let shape = self.resolve_shape_control_mut(section_idx, parent_para_idx, control_idx)?;
        let skew = validated_skew(shape, props_json)?;
        shadow_props::validate(shape, props_json)?;
        let caption_width_before = shape_caption_layout(shape);
        let text_frames = text_frames(shape);

        // [#8399] 어울림 배제 밴드 지문 — 그림 속성 편집(#6204)과 같은 재투영 판정.
        let band_geometry_before = super::picture::picture_band_geometry(shape.common());
        let caption_room_before = caption_room(shape);
        // [#6740] 변환 파생 상태 무효화 판정용 — 어떤 대입보다 먼저 잰다.
        let size_before =
            super::common::ObjectFrame::read(shape.common(), shape.shape_attr(), props_json);
        size_before.apply(shape.common_mut());
        let transform_before =
            super::common::shape_transform_fingerprint(shape.common(), shape.shape_attr());

        if starts_turning(shape, props_json) {
            let height =
                drawn_height.or_else(|| grown_text_box_height(shape, &caption_styles, dpi));
            bake_height(shape, height);
        }

        // CommonObjAttr 업데이트
        // 리사이즈 핸들을 반대편으로 끌어당길 때 studio가 width/height=0 을 보내
        // 도형이 렌더러상 사라지는 버그 방어: 최소 크기 clamp.
        let c = shape.common_mut();
        // [#6806] 클램프는 퇴화값 0(리사이즈 핸들을 반대편으로 넘긴 경우)에만 건다.
        // 한컴 문서의 가로선은 높이 3·4 로 저장되어 있어(corpus 도형 894 중 95건이 200 미만)
        // `max(200)` 은 되먹임·undo 봉지의 정당한 값을 200 으로 부풀렸다.
        let width_before = c.width;
        let height_before = c.height;
        let restore_stored_zero = json_bool(props_json, "restoreStoredZero") == Some(true);
        let new_w = crate::document_core::helpers::json_u32(props_json, "width")
            .map(|w| super::clamp_degenerate_size(w, width_before, restore_stored_zero));
        let new_h = crate::document_core::helpers::json_u32(props_json, "height")
            .map(|h| super::clamp_degenerate_size(h, height_before, restore_stored_zero));
        let previous_numbering = c.numbering_type;
        Self::apply_common_obj_attr_from_json(c, props_json);
        let numbering = c.numbering_type;
        if numbering != previous_numbering {
            super::common::sync_caption_number(
                Self::shape_caption_mut(shape).as_mut(),
                previous_numbering,
                numbering,
            );
        }

        // ShapeComponentAttr 크기/회전/채우기 동기화
        if let Some(d) = shape.drawing_mut() {
            // [#6806] 값이 실제로 바뀔 때만 `current_*` 를 따라가게 한다.
            // 게터가 내보내는 `width` 는 `common.width` 라, 종전에는 같은 봉지를 되먹여도
            // 크기가 다시 대입됐다.
            //
            // `original_*` 는 **생성 시 크기**(HWP5 SHAPE_COMPONENT offset 20/24)이고
            // 도형의 로컬 좌표계 크기다 — 렌더러는 끝점·꼭짓점을 `current/original` 로
            // 스케일한다(`layout/shape_layout.rs` Line 1388·Arc 1684·Rectangle 1156,
            // 글상자 글꼴 비 2691). 리사이즈는 상자만 바꾸고 로컬 좌표는 그대로 두므로
            // 여기서 `original_*` 를 다시 쓰면 분모가 분자를 따라가 스케일이 1 로 무너진다.
            // 묶음(아래)과 Polygon·Curve 는 이미 이 규칙을 지키고 있었고, 같은 렌더러
            // 의존을 가진 Line·Arc·Rectangle 만 빠져 있었다.
            // 회전한 도형의 틀은 외접 상자이므로 그림과 같은 비율로 로컬 크기를 바꾼다.
            let angle = d.shape_attr.rotation_angle;
            if let Some(w) = new_w.filter(|&w| w != width_before) {
                d.shape_attr.current_width = super::common::rotated_local_size(
                    width_before,
                    d.shape_attr.current_width,
                    w,
                    angle,
                );
            }
            if let Some(h) = new_h.filter(|&h| h != height_before) {
                d.shape_attr.current_height = super::common::rotated_local_size(
                    height_before,
                    d.shape_attr.current_height,
                    h,
                    angle,
                );
            }

            // 회전/기울임
            if let Some(v) = json_i16(props_json, "rotationAngle") {
                d.shape_attr.rotation_angle = v;
            }
            // 대칭(flip)
            if let Some(v) = json_bool(props_json, "horzFlip") {
                d.shape_attr.horz_flip = v;
                if v {
                    d.shape_attr.flip |= 1;
                } else {
                    d.shape_attr.flip &= !1;
                }
            }
            if let Some(v) = json_bool(props_json, "vertFlip") {
                d.shape_attr.vert_flip = v;
                if v {
                    d.shape_attr.flip |= 2;
                } else {
                    d.shape_attr.flip &= !2;
                }
            }

            // 테두리 선 — 색상/굵기
            if let Some(v) = json_i32(props_json, "borderColor") {
                d.border_line.color = v as u32;
            }
            if let Some(v) = json_i32(props_json, "borderWidth") {
                d.border_line.width = v;
            }
            if let Some(v) = json_i32(props_json, "lineAlpha") {
                d.border_line.alpha = v.clamp(0, 255) as u8;
            }

            // 테두리 선 — attr 비트필드 개별 필드 업데이트
            {
                let mut attr = d.border_line.attr;
                if let Some(v) = json_i32(props_json, "lineType") {
                    attr = (attr & !0x3F) | ((v as u32) & 0x3F);
                }
                if let Some(v) = json_i32(props_json, "lineEndShape") {
                    attr = (attr & !(0x0F << 6)) | (((v as u32) & 0x0F) << 6);
                }
                if let Some(v) = json_i32(props_json, "arrowStart") {
                    attr = (attr & !(0x3F << 10)) | (((v as u32) & 0x3F) << 10);
                }
                if let Some(v) = json_i32(props_json, "arrowEnd") {
                    attr = (attr & !(0x3F << 16)) | (((v as u32) & 0x3F) << 16);
                }
                if let Some(v) = json_i32(props_json, "arrowStartSize") {
                    attr = (attr & !(0x0F << 22)) | (((v as u32) & 0x0F) << 22);
                }
                if let Some(v) = json_i32(props_json, "arrowEndSize") {
                    attr = (attr & !(0x0F << 26)) | (((v as u32) & 0x0F) << 26);
                }
                // 화살표 채움: 시작 bit 30, 끝 bit 31(HWPX headfill·tailfill)
                if let Some(fill) = json_bool(props_json, "arrowStartFill") {
                    attr = if fill {
                        attr | 0x4000_0000
                    } else {
                        attr & !0x4000_0000
                    };
                }
                if let Some(fill) = json_bool(props_json, "arrowEndFill") {
                    attr = if fill {
                        attr | 0x8000_0000
                    } else {
                        attr & !0x8000_0000
                    };
                }
                d.border_line.attr = attr;
            }

            // 채우기 (단색)
            if let Some(v) = json_str(props_json, "fillType") {
                d.fill.fill_type = match v.as_str() {
                    "solid" => crate::model::style::FillType::Solid,
                    "gradient" => crate::model::style::FillType::Gradient,
                    "image" => crate::model::style::FillType::Image,
                    _ => crate::model::style::FillType::None,
                };
            }
            if let Some(v) = json_i32(props_json, "fillBgColor") {
                let solid = d.fill.solid.get_or_insert_with(|| {
                    crate::model::style::SolidFill {
                        pattern_type: -1, // -1 = 단색 채우기 (0은 채우기 없음)
                        ..Default::default()
                    }
                });
                solid.background_color = v as u32;
            }
            if let Some(v) = json_i32(props_json, "fillPatColor") {
                let solid = d
                    .fill
                    .solid
                    .get_or_insert_with(|| crate::model::style::SolidFill {
                        pattern_type: -1,
                        ..Default::default()
                    });
                solid.pattern_color = v as u32;
            }
            if let Some(v) = json_i32(props_json, "fillPatType") {
                let solid = d
                    .fill
                    .solid
                    .get_or_insert_with(|| crate::model::style::SolidFill {
                        pattern_type: -1,
                        ..Default::default()
                    });
                solid.pattern_type = v;
            }
            if let Some(v) = json_u8(props_json, "fillAlpha") {
                d.fill.alpha = v;
            }

            // 채우기 (그라디언트)
            if let Some(v) = json_i16(props_json, "gradientType") {
                let grad = d.fill.gradient.get_or_insert_with(Default::default);
                grad.gradient_type = v;
            }
            if let Some(v) = json_i16(props_json, "gradientAngle") {
                let grad = d.fill.gradient.get_or_insert_with(Default::default);
                grad.angle = v;
            }
            if let Some(v) = json_i16(props_json, "gradientCenterX") {
                let grad = d.fill.gradient.get_or_insert_with(Default::default);
                grad.center_x = v;
            }
            if let Some(v) = json_i16(props_json, "gradientCenterY") {
                let grad = d.fill.gradient.get_or_insert_with(Default::default);
                grad.center_y = v;
            }
            if let Some(v) = json_i16(props_json, "gradientBlur") {
                let grad = d.fill.gradient.get_or_insert_with(Default::default);
                grad.blur = v;
            }
            apply_gradient_stops(&mut d.fill, props_json);
            // 채우기 (그림) — 같은 문서의 그림 번호만 받는다.
            crate::document_core::helpers::patch_image_fill(&mut d.fill.image, props_json);

            // TextBox 속성 업데이트
            if let Some(ref mut tb) = d.text_box {
                if let Some(v) = json_i16(props_json, "tbMarginLeft") {
                    tb.margin_left = v;
                }
                if let Some(v) = json_i16(props_json, "tbMarginRight") {
                    tb.margin_right = v;
                }
                if let Some(v) = json_i16(props_json, "tbMarginTop") {
                    tb.margin_top = v;
                }
                if let Some(v) = json_i16(props_json, "tbMarginBottom") {
                    tb.margin_bottom = v;
                }
                if let Some(v) = json_str(props_json, "tbVerticalAlign") {
                    tb.vertical_align = match v.as_str() {
                        "Top" => crate::model::table::VerticalAlign::Top,
                        "Center" => crate::model::table::VerticalAlign::Center,
                        "Bottom" => crate::model::table::VerticalAlign::Bottom,
                        _ => tb.vertical_align,
                    };
                }
                apply_textbox_direction(tb, props_json);
            }
        }

        shadow_props::apply(shape, props_json);

        // Rectangle 곡률
        if let crate::model::shape::ShapeObject::Rectangle(ref mut rect) = shape {
            if let Some(v) = crate::document_core::helpers::json_u8(props_json, "roundRate") {
                rect.round_rate = v;
            }
        }
        // 타원 → 호·부채꼴·활(한컴 다각형 편집·개체 속성 호 테두리)
        if let crate::model::shape::ShapeObject::Ellipse(ref mut ellipse) = shape {
            apply_ellipse_arc(ellipse, props_json);
        }
        // 호 테두리(0 호·1 부채꼴·2 활)
        if let crate::model::shape::ShapeObject::Arc(ref mut arc) = shape {
            if let Some(v) = crate::document_core::helpers::json_i32(props_json, "arcType") {
                arc.arc_type = v.clamp(0, 2) as u8;
            }
        }

        // 꼭짓점은 original 좌표계로 보존한다. current/common 크기로 덮으면
        // 저장 시 current/original 배율이 두 번 적용된다.
        let scaled = group_geometry::finish_top_level_edit(shape, transform_before);

        let caption_changed = Self::apply_shape_caption_props(shape, props_json);

        // 묶음 크기 바꾸기: original은 두고 current와 자손 행렬에 배율을 합성한다(한컴 12.30).
        if let crate::model::shape::ShapeObject::Group(ref mut group) = shape {
            group_geometry::finish_group_edit(group, transform_before, new_w, new_h, props_json);
        }

        if !scaled {
            super::common::update_changed_polygon_geometry(shape, transform_before);
        }
        apply_skew(shape, skew);
        group_geometry::apply_edges(shape, props_json);
        size_before.store(
            shape.common_mut(),
            crate::document_core::helpers::json_u32(props_json, "widthRatio"),
            crate::document_core::helpers::json_u32(props_json, "heightRatio"),
        );
        reflow_shape_caption_if_width_changed(
            shape,
            caption_width_before,
            &caption_styles,
            dpi,
            hwp3_layout,
        );
        let rewrap = changed_text_frames(&text_frames, shape);

        let renumbered = caption_changed
            || crate::document_core::helpers::json_str(props_json, "numberingType").is_some();
        if renumbered {
            crate::parser::assign_auto_numbers(&mut self.document);
        }

        for k in rewrap {
            self.reflow_text_box(section_idx, parent_para_idx, &[(control_idx, k, 0)]);
        }

        // 연결된 글상자의 크기·여백이 바뀌면 넘친 줄을 다시 나눈다(묶음은 안의 글상자마다).
        let boxes = match self.document.sections[section_idx].paragraphs[parent_para_idx]
            .controls
            .get(control_idx)
        {
            Some(Control::Shape(shape)) => shape.textbox_shape_count(),
            _ => 0,
        };
        for k in 0..boxes {
            self.flow_linked_text_boxes_at(
                section_idx,
                parent_para_idx,
                &[],
                (parent_para_idx, control_idx, k),
            );
        }

        // 리플로우 + 렌더 트리 캐시 무효화
        let section = &mut self.document.sections[section_idx];
        section.raw_stream = None;
        self.recompose_object_host(section_idx, parent_para_idx, renumbered);
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();
        // [#8399] 어울림 도형의 밴드 기하가 바뀌면 그 밴드에 되감긴 문단의 저장 줄을 새로
        // 새긴다. 밴드를 만들 수 없는 형상이면 종전 경로가 그대로 남는다.
        let shape_after = self
            .resolve_shape_control_ref(section_idx, parent_para_idx, control_idx)
            .ok();
        let band_geometry_after =
            shape_after.map(|shape| super::picture::picture_band_geometry(shape.common()));
        if band_geometry_after.as_ref() != Some(&band_geometry_before)
            || shape_after.map(caption_room) != Some(caption_room_before)
        {
            let _ = self.apply_body_edit_through_picture_band(section_idx, parent_para_idx, |_| {});
            // 글자처럼 취급을 켜거나 끄면(또는 그런 도형의 크기를 바꾸면) 줄 높이가 개체를 따라야
            // 한/글처럼 개체가 줄 위에 선다. 저장 줄을 다시 새기지 않으면 이전 줄 높이로 그리고 저장한다.
            if band_geometry_before.treat_as_char
                || band_geometry_after
                    .as_ref()
                    .is_some_and(|band| band.treat_as_char)
            {
                self.reflow_body_inline_object_change(
                    section_idx,
                    parent_para_idx,
                    stored_end_before,
                );
                self.recompose_cell_host(section_idx, parent_para_idx);
                self.paginate_if_needed();
                self.invalidate_page_tree_cache();
            }
        }

        self.event_log.push(DocumentEvent::PictureResized {
            section: section_idx,
            para: parent_para_idx,
            ctrl: control_idx,
        });
        Ok("{\"ok\":true}".to_string())
    }
    /// [Task #1138] Shape 속성 → JSON. get_shape_properties_native +
    /// get_cell_shape_properties_by_path_native 공유.
    pub(crate) fn format_shape_props_inner(
        shape: &crate::model::shape::ShapeObject,
    ) -> Result<String, HwpError> {
        let c = shape.common();
        let common_json = Self::common_obj_attr_to_json(c);

        // TextBox 속성
        let tb_json = if let Some(tb) = get_textbox_from_shape(shape) {
            let va = match tb.vertical_align {
                crate::model::table::VerticalAlign::Top => "Top",
                crate::model::table::VerticalAlign::Center => "Center",
                crate::model::table::VerticalAlign::Bottom => "Bottom",
            };
            format!(
                ",\"tbMarginLeft\":{},\"tbMarginRight\":{},\"tbMarginTop\":{},\"tbMarginBottom\":{},\"tbVerticalAlign\":\"{}\",\"tbTextDirection\":\"{}\"",
                tb.margin_left, tb.margin_right, tb.margin_top, tb.margin_bottom, va,
                textbox_direction_name(tb)
            )
        } else {
            String::new()
        };

        // 테두리 / 회전 / 채우기 정보
        let drawing = shape.drawing();
        let extra_json = if let Some(d) = drawing {
            let sa = &d.shape_attr;
            let fill = &d.fill;
            let fill_type = match fill.fill_type {
                crate::model::style::FillType::None => "none",
                crate::model::style::FillType::Solid => "solid",
                crate::model::style::FillType::Gradient => "gradient",
                crate::model::style::FillType::Image => "image",
            };
            let bl = &d.border_line;
            let line_type = bl.attr & 0x3F;
            let line_end_shape = (bl.attr >> 6) & 0x0F;
            let arrow_start = (bl.attr >> 10) & 0x3F;
            let arrow_end = (bl.attr >> 16) & 0x3F;
            let arrow_start_size = (bl.attr >> 22) & 0x0F;
            let arrow_end_size = (bl.attr >> 26) & 0x0F;

            let mut extra = format!(
                ",\"borderColor\":{},\"borderWidth\":{},\"borderAttr\":{},\"borderOutlineStyle\":{},\"lineAlpha\":{}\
                ,\"lineType\":{},\"lineEndShape\":{}\
                ,\"arrowStart\":{},\"arrowEnd\":{},\"arrowStartSize\":{},\"arrowEndSize\":{}\
                ,\"arrowStartFill\":{},\"arrowEndFill\":{}\
                ,\"rotationAngle\":{},\"horzFlip\":{},\"vertFlip\":{}\
                ,\"skewX\":{},\"skewY\":{}\
                ,\"fillType\":\"{}\"",
                bl.color, bl.width, bl.attr, bl.outline_style, bl.alpha,
                line_type, line_end_shape,
                arrow_start, arrow_end, arrow_start_size, arrow_end_size,
                bl.attr & 0x4000_0000 != 0, bl.attr & 0x8000_0000 != 0,
                sa.rotation_angle, sa.horz_flip, sa.vert_flip,
                skew_degrees(sa).0, skew_degrees(sa).1,
                fill_type
            );
            if let Some(ref s) = fill.solid {
                extra.push_str(&format!(
                    ",\"fillBgColor\":{},\"fillPatColor\":{},\"fillPatType\":{}",
                    s.background_color, s.pattern_color, s.pattern_type
                ));
            }
            if let Some(ref g) = fill.gradient {
                extra.push_str(&format!(
                    ",\"gradientType\":{},\"gradientAngle\":{},\"gradientCenterX\":{},\"gradientCenterY\":{},\"gradientBlur\":{}",
                    g.gradient_type, g.angle, g.center_x, g.center_y, g.blur
                ));
                extra.push_str(&gradient_stops_json(g));
            }
            if let Some(ref image) = fill.image {
                extra.push_str(&crate::document_core::helpers::image_fill_json(image));
            }
            if let Some(ref image) = fill.image {
                extra.push_str(&crate::document_core::helpers::image_fill_json(image));
            }
            extra.push_str(&format!(",\"fillAlpha\":{}", fill.alpha));
            extra.push_str(&shadow_props::shadow_json(d));
            extra.push_str(&format!(",\"scInstId\":{}", d.inst_id));
            extra
        } else if let crate::model::shape::ShapeObject::Group(group) = shape {
            // 묶음 회전·대칭(한컴 12.30 개체 속성 > 배치)
            let sa = &group.shape_attr;
            format!(
                ",\"rotationAngle\":{},\"horzFlip\":{},\"vertFlip\":{}{}",
                sa.rotation_angle,
                sa.horz_flip,
                sa.vert_flip,
                shadow_props::group_shadow_json(shape)
            )
        } else {
            String::new()
        };

        let round_json = if let crate::model::shape::ShapeObject::Rectangle(ref rect) = shape {
            format!(",\"roundRate\":{}", rect.round_rate)
        } else if let crate::model::shape::ShapeObject::Arc(ref arc) = shape {
            format!(",\"arcType\":{}", arc.arc_type)
        } else {
            String::new()
        };

        // 연결선 종류·가운데 점 좌표와 그 점을 옮기는 축
        // 직선은 돌리기 전 틀 크기(current)도 준다. 한/글 12.30 배치 탭은 돌린 직선의 크기 칸에 이 원래 크기를 보인다.
        let connector_json = if let crate::model::shape::ShapeObject::Line(ref line) = shape {
            let sa = &line.drawing.shape_attr;
            format!(
                ",\"frameWidth\":{},\"frameHeight\":{}{}",
                sa.current_width,
                sa.current_height,
                super::connector::connector_props_json(line)
            )
        } else {
            String::new()
        };

        let caption_json = Self::format_shape_caption_props_json(shape);
        Ok(format!(
            "{{{}{}{}{}{}{}}}",
            common_json, tb_json, extra_json, round_json, connector_json, caption_json
        ))
    }
    /// [Task #1138] Shape 속성 JSON 적용 (mutation only). 후처리 (recompose /
    /// paginate / cache invalidate / event log) 는 호출자 책임.
    /// set_shape_properties_native + set_cell_shape_properties_by_path_native 공유.
    /// 반환: (caption_changed, 줄 길이가 바뀐 글상자). caption이면 호출자가 AutoNumber 후처리,
    /// 글상자면 문단 재조판을 맡는다.
    pub(crate) fn apply_shape_props_inner(
        shape: &mut crate::model::shape::ShapeObject,
        props_json: &str,
        styles: &ResolvedStyleSet,
        dpi: f64,
    ) -> Result<(bool, Vec<usize>), HwpError> {
        use crate::document_core::helpers::{json_bool, json_i16, json_i32, json_str, json_u8};

        let skew = validated_skew(shape, props_json)?;
        shadow_props::validate(shape, props_json)?;
        // [#6740] 변환 파생 상태 무효화 판정용 — 어떤 대입보다 먼저 잰다.
        let size_before =
            super::common::ObjectFrame::read(shape.common(), shape.shape_attr(), props_json);
        size_before.apply(shape.common_mut());
        let transform_before =
            super::common::shape_transform_fingerprint(shape.common(), shape.shape_attr());

        let text_frames = text_frames(shape);
        if starts_turning(shape, props_json) {
            let height = grown_text_box_height(shape, styles, dpi);
            bake_height(shape, height);
        }
        let c = shape.common_mut();
        // [#6806] 클램프는 퇴화값 0(리사이즈 핸들을 반대편으로 넘긴 경우)에만 건다.
        // 한컴 문서의 가로선은 높이 3·4 로 저장되어 있어(corpus 도형 894 중 95건이 200 미만)
        // `max(200)` 은 되먹임·undo 봉지의 정당한 값을 200 으로 부풀렸다.
        let width_before = c.width;
        let height_before = c.height;
        let restore_stored_zero = json_bool(props_json, "restoreStoredZero") == Some(true);
        let new_w = crate::document_core::helpers::json_u32(props_json, "width")
            .map(|w| super::clamp_degenerate_size(w, width_before, restore_stored_zero));
        let new_h = crate::document_core::helpers::json_u32(props_json, "height")
            .map(|h| super::clamp_degenerate_size(h, height_before, restore_stored_zero));
        let previous_numbering = c.numbering_type;
        Self::apply_common_obj_attr_from_json(c, props_json);
        let numbering = c.numbering_type;
        if numbering != previous_numbering {
            super::common::sync_caption_number(
                Self::shape_caption_mut(shape).as_mut(),
                previous_numbering,
                numbering,
            );
        }

        if let Some(d) = shape.drawing_mut() {
            // [#6806] 본문 경로와 동형 — 값이 바뀔 때만 `current_*` 만 따라간다.
            // `original_*`(생성 시 크기)는 렌더 스케일 분모라 리사이즈가 다시 쓰지 않는다.
            let angle = d.shape_attr.rotation_angle;
            if let Some(w) = new_w.filter(|&w| w != width_before) {
                d.shape_attr.current_width = super::common::rotated_local_size(
                    width_before,
                    d.shape_attr.current_width,
                    w,
                    angle,
                );
            }
            if let Some(h) = new_h.filter(|&h| h != height_before) {
                d.shape_attr.current_height = super::common::rotated_local_size(
                    height_before,
                    d.shape_attr.current_height,
                    h,
                    angle,
                );
            }
            if let Some(v) = json_i16(props_json, "rotationAngle") {
                d.shape_attr.rotation_angle = v;
            }
            if let Some(v) = json_bool(props_json, "horzFlip") {
                d.shape_attr.horz_flip = v;
                if v {
                    d.shape_attr.flip |= 1;
                } else {
                    d.shape_attr.flip &= !1;
                }
            }
            if let Some(v) = json_bool(props_json, "vertFlip") {
                d.shape_attr.vert_flip = v;
                if v {
                    d.shape_attr.flip |= 2;
                } else {
                    d.shape_attr.flip &= !2;
                }
            }
            if let Some(v) = json_i32(props_json, "borderColor") {
                d.border_line.color = v as u32;
            }
            if let Some(v) = json_i32(props_json, "borderWidth") {
                d.border_line.width = v;
            }
            if let Some(v) = json_i32(props_json, "lineAlpha") {
                d.border_line.alpha = v.clamp(0, 255) as u8;
            }
            {
                let mut attr = d.border_line.attr;
                if let Some(v) = json_i32(props_json, "lineType") {
                    attr = (attr & !0x3F) | ((v as u32) & 0x3F);
                }
                if let Some(v) = json_i32(props_json, "lineEndShape") {
                    attr = (attr & !(0x0F << 6)) | (((v as u32) & 0x0F) << 6);
                }
                if let Some(v) = json_i32(props_json, "arrowStart") {
                    attr = (attr & !(0x3F << 10)) | (((v as u32) & 0x3F) << 10);
                }
                if let Some(v) = json_i32(props_json, "arrowEnd") {
                    attr = (attr & !(0x3F << 16)) | (((v as u32) & 0x3F) << 16);
                }
                if let Some(v) = json_i32(props_json, "arrowStartSize") {
                    attr = (attr & !(0x0F << 22)) | (((v as u32) & 0x0F) << 22);
                }
                if let Some(v) = json_i32(props_json, "arrowEndSize") {
                    attr = (attr & !(0x0F << 26)) | (((v as u32) & 0x0F) << 26);
                }
                // 화살표 채움: 시작 bit 30, 끝 bit 31(HWPX headfill·tailfill)
                if let Some(fill) = json_bool(props_json, "arrowStartFill") {
                    attr = if fill {
                        attr | 0x4000_0000
                    } else {
                        attr & !0x4000_0000
                    };
                }
                if let Some(fill) = json_bool(props_json, "arrowEndFill") {
                    attr = if fill {
                        attr | 0x8000_0000
                    } else {
                        attr & !0x8000_0000
                    };
                }
                d.border_line.attr = attr;
            }
            if let Some(v) = json_str(props_json, "fillType") {
                d.fill.fill_type = match v.as_str() {
                    "solid" => crate::model::style::FillType::Solid,
                    "gradient" => crate::model::style::FillType::Gradient,
                    "image" => crate::model::style::FillType::Image,
                    _ => crate::model::style::FillType::None,
                };
            }
            if let Some(v) = json_i32(props_json, "fillBgColor") {
                let solid = d
                    .fill
                    .solid
                    .get_or_insert_with(|| crate::model::style::SolidFill {
                        pattern_type: -1,
                        ..Default::default()
                    });
                solid.background_color = v as u32;
            }
            if let Some(v) = json_i32(props_json, "fillPatColor") {
                let solid = d
                    .fill
                    .solid
                    .get_or_insert_with(|| crate::model::style::SolidFill {
                        pattern_type: -1,
                        ..Default::default()
                    });
                solid.pattern_color = v as u32;
            }
            if let Some(v) = json_i32(props_json, "fillPatType") {
                let solid = d
                    .fill
                    .solid
                    .get_or_insert_with(|| crate::model::style::SolidFill {
                        pattern_type: -1,
                        ..Default::default()
                    });
                solid.pattern_type = v;
            }
            if let Some(v) = json_u8(props_json, "fillAlpha") {
                d.fill.alpha = v;
            }
            if let Some(v) = json_i16(props_json, "gradientType") {
                let grad = d.fill.gradient.get_or_insert_with(Default::default);
                grad.gradient_type = v;
            }
            if let Some(v) = json_i16(props_json, "gradientAngle") {
                let grad = d.fill.gradient.get_or_insert_with(Default::default);
                grad.angle = v;
            }
            if let Some(v) = json_i16(props_json, "gradientCenterX") {
                let grad = d.fill.gradient.get_or_insert_with(Default::default);
                grad.center_x = v;
            }
            if let Some(v) = json_i16(props_json, "gradientCenterY") {
                let grad = d.fill.gradient.get_or_insert_with(Default::default);
                grad.center_y = v;
            }
            if let Some(v) = json_i16(props_json, "gradientBlur") {
                let grad = d.fill.gradient.get_or_insert_with(Default::default);
                grad.blur = v;
            }
            apply_gradient_stops(&mut d.fill, props_json);
            // 채우기 (그림) — 같은 문서의 그림 번호만 받는다.
            crate::document_core::helpers::patch_image_fill(&mut d.fill.image, props_json);
            if let Some(ref mut tb) = d.text_box {
                if let Some(v) = json_i16(props_json, "tbMarginLeft") {
                    tb.margin_left = v;
                }
                if let Some(v) = json_i16(props_json, "tbMarginRight") {
                    tb.margin_right = v;
                }
                if let Some(v) = json_i16(props_json, "tbMarginTop") {
                    tb.margin_top = v;
                }
                if let Some(v) = json_i16(props_json, "tbMarginBottom") {
                    tb.margin_bottom = v;
                }
                if let Some(v) = json_str(props_json, "tbVerticalAlign") {
                    tb.vertical_align = match v.as_str() {
                        "Top" => crate::model::table::VerticalAlign::Top,
                        "Center" => crate::model::table::VerticalAlign::Center,
                        "Bottom" => crate::model::table::VerticalAlign::Bottom,
                        _ => tb.vertical_align,
                    };
                }
                apply_textbox_direction(tb, props_json);
            }
        }

        shadow_props::apply(shape, props_json);

        if let crate::model::shape::ShapeObject::Rectangle(ref mut rect) = shape {
            if let Some(v) = crate::document_core::helpers::json_u8(props_json, "roundRate") {
                rect.round_rate = v;
            }
        }

        let scaled = group_geometry::finish_top_level_edit(shape, transform_before);

        let caption_changed = Self::apply_shape_caption_props(shape, props_json);

        if let crate::model::shape::ShapeObject::Group(ref mut group) = shape {
            group_geometry::finish_group_edit(group, transform_before, new_w, new_h, props_json);
        }
        if !scaled {
            super::common::update_changed_polygon_geometry(shape, transform_before);
        }
        apply_skew(shape, skew);
        group_geometry::apply_edges(shape, props_json);
        size_before.store(
            shape.common_mut(),
            crate::document_core::helpers::json_u32(props_json, "widthRatio"),
            crate::document_core::helpers::json_u32(props_json, "heightRatio"),
        );
        Ok((caption_changed, changed_text_frames(&text_frames, shape)))
    }
    /// 글상자(Shape) 삭제 (네이티브).
    ///
    /// delete_picture_control_native()와 동일한 패턴.
    pub fn delete_shape_control_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
    ) -> Result<String, HwpError> {
        if section_idx >= self.document.sections.len() {
            return Err(HwpError::RenderError(format!(
                "구역 인덱스 {} 범위 초과",
                section_idx
            )));
        }
        let section = &mut self.document.sections[section_idx];
        if parent_para_idx >= section.paragraphs.len() {
            return Err(HwpError::RenderError(format!(
                "문단 인덱스 {} 범위 초과",
                parent_para_idx
            )));
        }
        let para = &mut section.paragraphs[parent_para_idx];
        if control_idx >= para.controls.len() {
            return Err(HwpError::RenderError(format!(
                "컨트롤 인덱스 {} 범위 초과",
                control_idx
            )));
        }
        // 떠 있는 양식 개체도 그리기 개체처럼 골라 지운다.
        if !matches!(
            &para.controls[control_idx],
            Control::Shape(_) | Control::Form(_)
        ) {
            return Err(HwpError::RenderError(
                "지정된 컨트롤이 Shape이 아닙니다".to_string(),
            ));
        }

        let removed = para.remove_control(control_idx);
        // 활성 필드 자신 또는 셀의 본문 소유자 번호를 같은 제거 결과로 갱신한다.
        Self::remap_active_field_root_control(
            &mut self.active_field,
            section_idx,
            parent_para_idx,
            |index| match index.cmp(&control_idx) {
                std::cmp::Ordering::Less => Some(index),
                std::cmp::Ordering::Equal => None,
                std::cmp::Ordering::Greater => Some(index - 1),
            },
        );

        // line_segs 재계산: 도형 높이가 반영된 line_segs를 텍스트 기반으로 리셋
        Self::reflow_paragraph_line_segs_after_control_delete(
            para,
            &removed,
            &self.styles,
            self.dpi,
        );

        section.raw_stream = None;
        // 지운 개체에 붙어 있던 연결선은 끝을 떼어 그 자리에 남긴다.
        self.detach_dangling_connectors();
        if matches!(removed, Control::Shape(_)) {
            self.refresh_object_numbers(None);
        }
        self.recompose_cell_host(section_idx, parent_para_idx);
        self.paginate_if_needed();

        self.event_log.push(DocumentEvent::PictureDeleted {
            section: section_idx,
            para: parent_para_idx,
            ctrl: control_idx,
        });
        Ok("{\"ok\":true}".to_string())
    }
    /// 커서 위치에 글상자(Rectangle + TextBox)를 삽입한다 (네이티브).
    pub fn create_shape_control_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        char_offset: usize,
        width: u32,
        height: u32,
        horz_offset: u32,
        vert_offset: u32,
        treat_as_char: bool,
        text_wrap_str: &str,
        shape_type: &str,
        line_flip_x: bool,
        line_flip_y: bool,
        polygon_points: &[crate::model::Point],
    ) -> Result<String, HwpError> {
        // 유효성 검사
        if section_idx >= self.document.sections.len() {
            return Err(HwpError::RenderError(format!(
                "구역 인덱스 {} 범위 초과",
                section_idx
            )));
        }
        if para_idx >= self.document.sections[section_idx].paragraphs.len() {
            return Err(HwpError::RenderError(format!(
                "문단 인덱스 {} 범위 초과",
                para_idx
            )));
        }
        if width == 0 && height == 0 {
            return Err(HwpError::RenderError(
                "폭과 높이가 모두 0입니다".to_string(),
            ));
        }

        let current_para = &self.document.sections[section_idx].paragraphs[para_idx];
        let inherited = (
            current_para.char_shape_id_at(char_offset).unwrap_or(0),
            current_para.para_shape_id,
        );
        let shape_obj = self.new_shape_object(
            section_idx,
            inherited,
            (width, height),
            (horz_offset, vert_offset),
            treat_as_char,
            text_wrap_str,
            shape_type,
            (line_flip_x, line_flip_y),
            polygon_points,
        )?;

        let stored_end_before = crate::renderer::composer::paragraph_flow_end(
            &self.document.sections[section_idx].paragraphs[para_idx],
        );
        // --- 기존 문단에 인라인 컨트롤로 삽입 ---
        self.document.sections[section_idx].raw_stream = None;

        let insert_para_idx = para_idx;
        let insert_ctrl_idx;
        {
            let paragraph = &mut self.document.sections[section_idx].paragraphs[para_idx];

            // 컨트롤 삽입 위치 결정 (char_offset 기준)
            let insert_idx =
                crate::document_core::helpers::inline_control_insert_index(paragraph, char_offset);

            // 컨트롤 추가
            // [#3214] controls 기준 인덱스를 ctrl_data_records 에 그대로 쓰기 전에 정렬한다.
            paragraph.align_ctrl_data_records();
            paragraph
                .controls
                .insert(insert_idx, Control::Shape(Box::new(shape_obj)));
            paragraph.ctrl_data_records.insert(insert_idx, None);

            // 컨트롤은 char_offsets 에 원소로 들어가지 않고 8 code unit 갭으로 표현된다.
            // 각주·수식·그림 경로와 같은 공용 시프트로 갭을 내고 뒤 누름틀 번호도 민다.
            paragraph.shift_for_inline_control_insert(insert_idx, char_offset);

            // char_count 갱신 (확장 컨트롤 = 8 code units)
            paragraph.char_count += 8;

            // control_mask에 GSO 비트 설정
            paragraph.control_mask |= 0x00000800;
            // has_para_text 보장
            paragraph.has_para_text = true;
            insert_ctrl_idx = insert_idx;
        }
        self.shift_active_field_for_control_insert(section_idx, para_idx, insert_ctrl_idx);

        if treat_as_char {
            self.reflow_body_inline_object_change(section_idx, para_idx, stored_end_before);
        }

        // 리플로우 + 페이지네이션
        self.refresh_object_numbers(Some(section_idx));
        self.recompose_section(section_idx);
        self.paginate_if_needed();
        // [#8399] 어울림 도형은 host 와 뒤 문단의 줄을 깎는다 — 그림 밴드와 같은 소유자가
        // 저장 줄을 발행한다. 밴드를 만들 수 없으면 종전 전폭 줄이 남는다.
        if !treat_as_char {
            let _ = self.apply_body_edit_through_picture_band(section_idx, insert_para_idx, |_| {});
        }

        self.event_log.push(DocumentEvent::PictureInserted {
            section: section_idx,
            para: insert_para_idx,
        });
        Ok(crate::document_core::helpers::json_ok_with(&format!(
            "\"paraIdx\":{},\"controlIdx\":{}",
            insert_para_idx, insert_ctrl_idx
        )))
    }
    /// 경로 문단(표 칸·글상자·캡션·머리말·꼬리말·각주·미주와 그 안의 중첩 컨테이너)의 글자 자리에
    /// 도형을 넣는다. 한/글 12.30은 표 칸·글상자·머리말 안에서도 도형·글맵시를 그 문단의 개체로 둔다.
    /// 띄운 도형은 `offsets`(가로·세로 위치)와 `text_wrap_str` 로 두고(기준은 본문 도형과 같은 종이,
    /// 머리말·꼬리말에서는 한/글처럼 그 틀 원점이고, 캡션에서는 캡션 칸 원점이다),
    /// 주석 영역은 띄운 개체를 그리지 않으므로 주석 문단(`path` 마지막 마디가 주석)에는 한/글 12.30
    /// 주석 안 개체처럼 글자처럼 취급으로 넣는다. `segment_types` 는 곡선 구간 종류(0 직선·1 곡선)다.
    /// 반환: `{"ok":true,"cellParaIdx":N,"controlIdx":N}` (경로 문단 안 번호).
    #[allow(clippy::too_many_arguments)]
    pub fn create_shape_control_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        char_offset: usize,
        (width, height): (u32, u32),
        offsets: (u32, u32),
        treat_as_char: bool,
        text_wrap_str: &str,
        shape_type: &str,
        line_flips: (bool, bool),
        polygon_points: &[crate::model::Point],
        segment_types: Option<&[u8]>,
    ) -> Result<String, HwpError> {
        if width == 0 && height == 0 {
            return Err(HwpError::RenderError(
                "폭과 높이가 모두 0입니다".to_string(),
            ));
        }
        let para = self.resolve_paragraph_by_path(section_idx, parent_para_idx, path)?;
        let inherited = (
            para.char_shape_id_at(char_offset).unwrap_or(0),
            para.para_shape_id,
        );
        let in_note = self.path_terminates_at_note(section_idx, parent_para_idx, path);
        // 문단 띠만은 한/글 12.30도 주석에 자리차지 개체로 띄우고 글을 그 아래로 민다.
        let (offsets, treat_as_char, text_wrap_str) = if in_note && shape_type != "para-band" {
            ((0, 0), true, "Square")
        } else {
            (offsets, treat_as_char, text_wrap_str)
        };
        let mut shape_obj = self.new_shape_object(
            section_idx,
            inherited,
            (width, height),
            offsets,
            treat_as_char,
            text_wrap_str,
            shape_type,
            line_flips,
            polygon_points,
        )?;
        if let (crate::model::shape::ShapeObject::Curve(curve), Some(types)) =
            (&mut shape_obj, segment_types)
        {
            if types.len() + 1 != curve.points.len() {
                return Err(HwpError::RenderError(
                    "구간 종류 수가 꼭짓점 수보다 하나 적어야 합니다".to_string(),
                ));
            }
            curve.segment_types = types.iter().map(|&t| t.min(1)).collect();
        }
        let cell_para_idx = path[path.len() - 1].2;
        self.document.sections[section_idx].raw_stream = None;
        let paras = self.get_cell_paragraphs_mut_by_path(section_idx, parent_para_idx, path)?;
        let insert_idx = Self::insert_inline_control(
            &mut paras[cell_para_idx],
            char_offset,
            Control::Shape(Box::new(shape_obj)),
        );
        self.refresh_object_numbers(Some(section_idx));
        self.reflow_after_inline_insert_by_path(section_idx, parent_para_idx, path);
        self.event_log.push(DocumentEvent::PictureInserted {
            section: section_idx,
            para: parent_para_idx,
        });
        Ok(format!(
            "{{\"ok\":true,\"cellParaIdx\":{},\"controlIdx\":{}}}",
            cell_para_idx, insert_idx
        ))
    }

    /// 새 도형 개체(글상자·선·타원·다각형·호·곡선·연결선)를 조립한다. 문서는 바꾸지 않는다.
    /// `inherited` 는 넣을 문단의 (글자 모양, 문단 모양)으로 글상자 안 빈 문단이 물려받는다.
    #[allow(clippy::too_many_arguments)]
    fn new_shape_object(
        &self,
        section_idx: usize,
        (default_char_shape_id, default_para_shape_id): (u32, u16),
        (width, height): (u32, u32),
        (horz_offset, vert_offset): (u32, u32),
        treat_as_char: bool,
        text_wrap_str: &str,
        shape_type: &str,
        (line_flip_x, line_flip_y): (bool, bool),
        polygon_points: &[crate::model::Point],
    ) -> Result<crate::model::shape::ShapeObject, HwpError> {
        use crate::model::paragraph::{CharShapeRef, LineSeg};
        use crate::model::shape::*;
        use crate::model::style::{Fill, ShapeBorderLine};

        let text_wrap = match text_wrap_str {
            "Square" => TextWrap::Square,
            "Tight" => TextWrap::Tight,
            "Through" => TextWrap::Through,
            "TopAndBottom" => TextWrap::TopAndBottom,
            "BehindText" => TextWrap::BehindText,
            "InFrontOfText" => TextWrap::InFrontOfText,
            _ => TextWrap::InFrontOfText,
        };

        // 편집 영역 폭
        let pd = &self.document.sections[section_idx].section_def.page_def;
        let content_width =
            (pd.width as i32 - pd.margin_left as i32 - pd.margin_right as i32).max(7200) as u32;

        // attr 비트 계산
        // 도형(line/ellipse/rectangle) 및 floating 글상자: 한컴 기본값 0x046A4000
        //   Paper/Top/Paper/Left/InFrontOfText + 절대크기 + allow_overlap + bit26
        // inline 글상자(treat_as_char=true): Para/Top/Column/Left/Square = 0x0A0210
        // [Task #1280 v2] 삽입 글상자는 한컴 정답값 floating(treat_as_char=false)+글앞으로(InFrontOfText).
        //   권위 샘플 samples/textbox-under-image.hwp 실측: 글상자 배치=글앞으로/Paper/Paper/false.
        //   serializer(control.rs:1768)는 common.attr!=0 이면 그대로 직렬화하므로 attr 와 enum 필드를
        //   함께 정합시킨다. treat_as_char=true 인 inline 글상자는 #1280 본편 동작을 그대로 보존.
        let inline_textbox = shape_type == "textbox" && treat_as_char;
        let mut attr: u32 = if inline_textbox { 0x0A0210 } else { 0x046A4000 };
        if treat_as_char {
            attr |= 0x01;
        }

        // --- 빈 문단 (글상자 내부용) ---
        let tb_inner_width = width.saturating_sub(1020); // 양쪽 여백 510+510
        let mut inner_raw_header_extra = vec![0u8; 10];
        inner_raw_header_extra[0..2].copy_from_slice(&1u16.to_le_bytes());
        inner_raw_header_extra[4..6].copy_from_slice(&1u16.to_le_bytes());
        let inner_para = Paragraph {
            text: String::new(),
            char_count: 1,
            char_count_msb: true,
            control_mask: 0,
            para_shape_id: default_para_shape_id,
            style_id: 0,
            char_shapes: vec![CharShapeRef {
                start_pos: 0,
                char_shape_id: default_char_shape_id,
            }],
            line_segs: vec![LineSeg {
                text_start: 0,
                line_height: 1000,
                text_height: 1000,
                baseline_distance: 850,
                line_spacing: 600,
                segment_width: tb_inner_width as i32,
                tag: LineSeg::TAG_SINGLE_SEGMENT_LINE,
                ..Default::default()
            }],
            has_para_text: false,
            raw_header_extra: inner_raw_header_extra,
            ..Default::default()
        };

        // --- 도형 구조 조립 ---
        let w_i = width as i32;
        let h_i = height as i32;
        let new_z_order = self.max_shape_z_order_in_section(section_idx) + 1;

        // ctrl_id 결정
        let is_connector = shape_type.starts_with("connector-");
        // 한컴은 원본·현재·공통 크기의 0축을 가진 선을 인쇄에서 누락할 수 있다.
        // 선 끝점은 요청된 0축 그대로 유지하고 저장 프레임만 최소 1HU로 둔다.
        let (stored_width, stored_height) = if shape_type == "line" || is_connector {
            (width.max(1), height.max(1))
        } else {
            (width, height)
        };
        let ctrl_id: u32 = match shape_type {
            "line"
            | "connector-straight"
            | "connector-stroke"
            | "connector-arc"
            | "connector-straight-arrow"
            | "connector-stroke-arrow"
            | "connector-arc-arrow" => {
                if is_connector {
                    0x24636f6c
                } else {
                    0x246c696e
                }
            } // '$col' or '$lin'
            "ellipse" => 0x24656c6c, // '$ell'
            "polygon" => 0x24706f6c, // '$pol'
            "arc" => 0x24617263,     // '$arc'
            "curve" => 0x24637572,   // '$cur'
            _ => 0x24726563,         // '$rec' (rectangle, textbox)
        };

        let instance_id = self.next_instance_id()?;
        let mut common = CommonObjAttr {
            ctrl_id,
            attr,
            // 새 도형의 번호 종류도 한컴 기본 속성의 그림 번호 비트와 일치시킨다. 한컴 12.30은 직선과
            // 연결선도 그림으로 센다.
            numbering_type: if shape_type == "para-band" {
                ObjectNumberingType::None
            } else {
                ObjectNumberingType::from_hwp5_attr(attr)
            },
            vertical_offset: vert_offset,
            horizontal_offset: horz_offset,
            width: stored_width,
            height: stored_height,
            z_order: new_z_order,
            instance_id,
            margin: if shape_type == "textbox" {
                crate::model::Padding {
                    left: 283,
                    right: 283,
                    top: 283,
                    bottom: 283,
                }
            } else {
                crate::model::Padding {
                    left: 0,
                    right: 0,
                    top: 0,
                    bottom: 0,
                }
            },
            treat_as_char,
            // [Task #1280 v2] inline 글상자만 Para/Column(본문 기준), floating 글상자·도형은 Paper.
            vert_rel_to: if inline_textbox {
                VertRelTo::Para
            } else {
                VertRelTo::Paper
            },
            vert_align: VertAlign::Top,
            horz_rel_to: if inline_textbox {
                HorzRelTo::Column
            } else {
                HorzRelTo::Paper
            },
            horz_align: HorzAlign::Left,
            text_wrap,
            description: match shape_type {
                "line" => "선입니다.".to_string(),
                "ellipse" => "타원입니다.".to_string(),
                "rectangle" => "사각형입니다.".to_string(),
                "textbox" => "글상자입니다.".to_string(),
                "polygon" => "다각형입니다.".to_string(),
                "arc" => "호입니다.".to_string(),
                "curve" => "곡선입니다.".to_string(),
                "connector-straight" => "직선 연결선입니다.".to_string(),
                "connector-stroke" => "꺾인 연결선입니다.".to_string(),
                "connector-arc" => "곡선 연결선입니다.".to_string(),
                _ => "그리기 개체.".to_string(),
            },
            ..Default::default()
        };

        let has_textbox = shape_type == "textbox";
        let has_fill = shape_type != "line" && !is_connector;

        let mut drawing = DrawingObjAttr {
            shape_attr: ShapeComponentAttr {
                ctrl_id,
                is_two_ctrl_id: true,
                original_width: stored_width,
                original_height: stored_height,
                current_width: stored_width,
                current_height: stored_height,
                local_file_version: 1,
                flip: 0x00080000, // 한컴 기본값
                rotation_center: crate::model::Point {
                    x: (width / 2) as i32,
                    y: (height / 2) as i32,
                },
                ..Default::default()
            },
            border_line: ShapeBorderLine {
                color: 0,
                width: 33,
                attr: 0xD1000041,
                outline_style: 0,
                alpha: 0,
            },
            fill: if has_fill {
                Fill {
                    fill_type: crate::model::style::FillType::Solid,
                    solid: Some(crate::model::style::SolidFill {
                        background_color: 0x00FFFFFF,
                        pattern_color: 0,
                        pattern_type: -1,
                    }),
                    gradient: None,
                    image: None,
                    alpha: 0,
                }
            } else {
                Fill::default()
            },
            text_box: if has_textbox {
                Some(TextBox {
                    font_line_heights_refreshed: false,
                    paint_clip: None,
                    list_attr: 0,
                    editable: false,
                    text_margin_explicit: false,
                    vertical_align: crate::model::table::VerticalAlign::Top,
                    margin_left: 283,
                    margin_right: 283,
                    margin_top: 283,
                    margin_bottom: 283,
                    max_width: width,
                    link_list_id: 0,
                    link_list_next_id: 0,
                    raw_list_header_extra: vec![0u8; 13],
                    paragraphs: vec![inner_para],
                })
            } else {
                None
            },
            // inst_id: 한컴 SubjectID 기준 = (CTRL_HEADER instance_id & 0x3FFFFFFF) + 1
            inst_id: (instance_id & 0x3FFFFFFF) + 1,
            ..Default::default()
        };
        drawing.sync_text_box_storage_bit();

        // 한/글 문단 띠: 문단 너비 100%, 문단 기준 자리 차지, 검은 면에 선 없는 사각형이다.
        // 주석 안처럼 글자처럼 넣으면 줄 폭을 재야 하므로 받은 길이를 쓴다.
        if shape_type == "para-band" {
            if !treat_as_char {
                common.width = 10_000;
                common.width_criterion = SizeCriterion::Para;
                common.vert_rel_to = VertRelTo::Para;
                common.horz_rel_to = HorzRelTo::Para;
                common.text_wrap = TextWrap::TopAndBottom;
            }
            common.flow_with_text = true;
            common.allow_overlap = false;
            common.description = "문단띠로 사각형입니다.".to_string();
            common.attr = crate::serializer::control::pack_common_attr_bits(&common);
            drawing.border_line.width = 0;
            drawing.border_line.attr &= !0x3f;
            if let Some(solid) = &mut drawing.fill.solid {
                solid.background_color = 0;
            }
        }

        Ok(match shape_type {
            "line"
            | "connector-straight"
            | "connector-stroke"
            | "connector-arc"
            | "connector-straight-arrow"
            | "connector-stroke-arrow"
            | "connector-arc-arrow" => {
                // 드래그 방향에 따라 시작/끝점 결정
                let (sx, sy, ex, ey) = match (line_flip_x, line_flip_y) {
                    (false, false) => (0, 0, w_i, h_i), // 좌상→우하
                    (false, true) => (0, h_i, w_i, 0),  // 좌하→우상
                    (true, false) => (w_i, 0, 0, h_i),  // 우상→좌하
                    (true, true) => (w_i, h_i, 0, 0),   // 우하→좌상
                };
                let connector = if is_connector {
                    use crate::model::shape::{ConnectorControlPoint, ConnectorData, LinkLineType};
                    let link_type = match shape_type {
                        "connector-straight" => LinkLineType::StraightNoArrow,
                        "connector-straight-arrow" => LinkLineType::StraightOneWay,
                        "connector-stroke" => LinkLineType::StrokeNoArrow,
                        "connector-stroke-arrow" => LinkLineType::StrokeOneWay,
                        "connector-arc" => LinkLineType::ArcNoArrow,
                        "connector-arc-arrow" => LinkLineType::ArcOneWay,
                        _ => LinkLineType::StraightNoArrow,
                    };
                    // 꺽인/곡선 연결선: 한컴 호환 제어점 생성
                    // 구조: 시작앵커(type=3) + 중간점(type=2) + 끝앵커(type=26)
                    let control_points = match link_type {
                        LinkLineType::StrokeNoArrow
                        | LinkLineType::StrokeOneWay
                        | LinkLineType::StrokeBoth
                        | LinkLineType::ArcNoArrow
                        | LinkLineType::ArcOneWay
                        | LinkLineType::ArcBoth => {
                            vec![
                                ConnectorControlPoint {
                                    x: sx,
                                    y: sy,
                                    point_type: 3,
                                }, // 시작 앵커
                                ConnectorControlPoint {
                                    x: ex,
                                    y: sy,
                                    point_type: 2,
                                }, // 중간 (직각 꺾임)
                                ConnectorControlPoint {
                                    x: ex,
                                    y: ey,
                                    point_type: 26,
                                }, // 끝 앵커
                            ]
                        }
                        _ => Vec::new(),
                    };
                    Some(ConnectorData {
                        link_type,
                        start_subject_id: 0,
                        start_subject_index: 0,
                        end_subject_id: 0,
                        end_subject_index: 0,
                        control_points,
                        raw_trailing: vec![0x1a, 0, 0, 0, 0, 0], // 한컴 호환 패딩
                    })
                } else {
                    None
                };
                ShapeObject::Line(LineShape {
                    common,
                    drawing,
                    start: crate::model::Point { x: sx, y: sy },
                    end: crate::model::Point { x: ex, y: ey },
                    // 끌기 방향은 위 끝점 좌표에 이미 담겼다. 방향 반전 플래그까지 켜면
                    // 시작과 끝을 한 번 더 바꿔 그린다(`line_direction`, #8153).
                    started_right_or_bottom: false,
                    connector,
                })
            }
            "ellipse" => ShapeObject::Ellipse(EllipseShape {
                common,
                drawing,
                attr: 0,
                center: crate::model::Point {
                    x: w_i / 2,
                    y: h_i / 2,
                },
                axis1: crate::model::Point { x: w_i, y: h_i / 2 },
                axis2: crate::model::Point { x: w_i / 2, y: h_i },
                start1: crate::model::Point { x: w_i, y: h_i / 2 },
                end1: crate::model::Point { x: w_i, y: h_i / 2 },
                start2: crate::model::Point { x: w_i, y: h_i / 2 },
                end2: crate::model::Point { x: w_i, y: h_i / 2 },
            }),
            "polygon" => {
                let points = if !polygon_points.is_empty() {
                    polygon_points.to_vec()
                } else {
                    // 기본 삼각형 (bbox 내접)
                    vec![
                        crate::model::Point { x: w_i / 2, y: 0 },
                        crate::model::Point { x: w_i, y: h_i },
                        crate::model::Point { x: 0, y: h_i },
                    ]
                };
                ShapeObject::Polygon(PolygonShape {
                    common,
                    drawing,
                    points,
                    affine_edit_reference: None,
                    raw_trailing: Vec::new(),
                })
            }
            "curve" => {
                // 한컴 12.30 곡선 그리기: 누른 점을 지나는 곡선 구간들(점 N개 → 구간 N-1개).
                let points = if polygon_points.len() >= 2 {
                    polygon_points.to_vec()
                } else {
                    vec![
                        crate::model::Point { x: 0, y: h_i },
                        crate::model::Point { x: w_i / 2, y: 0 },
                        crate::model::Point { x: w_i, y: h_i },
                    ]
                };
                ShapeObject::Curve(CurveShape {
                    common,
                    drawing,
                    segment_types: vec![1; points.len() - 1],
                    points,
                })
            }
            "arc" => {
                // 사각형에 내접하는 타원의 1/4 호 (우상 사분면)
                // center: bbox 중심, axis1: 우측 중앙, axis2: 상단 중앙
                ShapeObject::Arc(ArcShape {
                    common,
                    drawing,
                    arc_type: 0, // 0=Arc
                    center: crate::model::Point {
                        x: w_i / 2,
                        y: h_i / 2,
                    },
                    axis1: crate::model::Point { x: w_i, y: h_i / 2 },
                    axis2: crate::model::Point { x: w_i / 2, y: 0 },
                })
            }
            _ => ShapeObject::Rectangle(RectangleShape {
                common,
                drawing,
                round_rate: 0,
                x_coords: [0, w_i, w_i, 0],
                y_coords: [0, 0, h_i, h_i],
                text_art: None,
            }),
        })
    }
    /// 실제 편집 쪽에서 같은 표시 층의 부동 수식과 도형을 찾는다.
    fn floating_equation_order_group(
        &self,
        section_idx: usize,
        target: (usize, usize),
    ) -> Result<Option<Vec<OrderedControl>>, HwpError> {
        let section = &self.document.sections[section_idx];
        let Some(target_common) = section
            .paragraphs
            .get(target.0)
            .and_then(|para| para.controls.get(target.1))
            .and_then(stacked_common)
        else {
            return Ok(None);
        };
        if target_common.treat_as_char {
            return Ok(None);
        }
        let plane = z_order_plane(target_common.text_wrap);
        let same_plane = |common: &crate::model::shape::CommonObjAttr| {
            !common.treat_as_char && z_order_plane(common.text_wrap) == plane
        };
        if !section
            .paragraphs
            .iter()
            .flat_map(|p| &p.controls)
            .any(|c| matches!(c, Control::Equation(eq) if same_plane(&eq.common)))
        {
            return Ok(None);
        }

        let page_count = self
            .pagination
            .get(section_idx)
            .map_or(0, |r| r.pages.len());
        let start = self.pagination[..section_idx.min(self.pagination.len())]
            .iter()
            .map(|result| result.pages.len() as u32)
            .sum::<u32>();
        let hints = self
            .find_pages_for_paragraph(section_idx, target.0)
            .unwrap_or_default();
        let fallback_pages =
            (start..start + page_count as u32).filter(|page| hints.binary_search(page).is_err());
        for page in hints.iter().copied().chain(fallback_pages) {
            let layout: serde_json::Value =
                serde_json::from_str(&self.get_page_control_layout_native(page)?).map_err(
                    |err| HwpError::RenderError(format!("쪽 개체 배치를 읽지 못했습니다: {err}")),
                )?;
            let mut controls = Vec::new();
            for row in layout["controls"].as_array().into_iter().flatten() {
                if row["secIdx"].as_u64() != Some(section_idx as u64)
                    || ["cellIdx", "cellPath", "headerFooter", "noteRef"]
                        .iter()
                        .any(|key| row.get(key).is_some())
                {
                    continue;
                }
                let (Some(para), Some(index)) =
                    (row["paraIdx"].as_u64(), row["controlIdx"].as_u64())
                else {
                    continue;
                };
                let (para, index) = (para as usize, index as usize);
                let Some(control) = section
                    .paragraphs
                    .get(para)
                    .and_then(|p| p.controls.get(index))
                else {
                    continue;
                };
                let (kind, common) = match control {
                    Control::Equation(eq) => (ZOrderControlKind::Equation, &eq.common),
                    other => match stacked_common(other) {
                        Some(common) => (ZOrderControlKind::Shape, common),
                        None => continue,
                    },
                };
                if same_plane(common) {
                    controls.push(OrderedControl {
                        rank: common.z_order,
                        para,
                        index,
                        kind,
                    });
                }
            }
            if controls.iter().any(|entry| entry.address() == target) {
                if !controls
                    .iter()
                    .any(|entry| matches!(entry.kind, ZOrderControlKind::Equation))
                {
                    return Ok(None);
                }
                controls.sort_unstable_by_key(|entry| (entry.rank, entry.address()));
                controls.dedup_by_key(|entry| entry.address());
                return Ok(Some(controls));
            }
        }
        Ok(None)
    }

    fn change_floating_equation_group_order(
        &mut self,
        section_idx: usize,
        target: (usize, usize),
        operation: &str,
        mut controls: Vec<OrderedControl>,
    ) -> Result<String, HwpError> {
        let current = controls
            .iter()
            .position(|entry| entry.address() == target)
            .expect("쪽의 이동 대상 확인됨");
        let last = controls.len() - 1;
        let next = match operation {
            "front" => last,
            "back" => 0,
            "forward" => (current + 1).min(last),
            "backward" => current.saturating_sub(1),
            _ => {
                return Err(HwpError::RenderError(format!(
                    "알 수 없는 operation: {operation}"
                )))
            }
        };
        if next == current {
            return Ok(
                serde_json::json!({"ok":true, "zOrder":controls[current].rank, "moves":[]})
                    .to_string(),
            );
        }

        // 기존 순위에 틈이 있으면 그대로 재사용한다. 동률은 문서 순서로
        // 다시 돌아가지 않도록 같은 쪽·같은 층 안에서만 해소한다.
        let mut ranks: Vec<i32> = controls.iter().map(|entry| entry.rank).collect();
        let moved = controls.remove(current);
        controls.insert(next, moved);
        let step = |i: usize| i32::from(controls[i].address() > controls[i + 1].address());
        let mut upper = i32::MAX;
        for i in (0..last).rev() {
            upper -= step(i);
            ranks[i] = ranks[i].min(upper);
        }
        for i in 1..=last {
            ranks[i] = ranks[i].max(ranks[i - 1] + step(i - 1));
        }
        let mut pairs = Vec::new();
        let mut moves = Vec::new();
        for (entry, rank) in controls.into_iter().zip(ranks.iter().copied()) {
            if rank == entry.rank {
                continue;
            }
            let (Ok(ppi), Ok(ci)) = (u32::try_from(entry.para), u32::try_from(entry.index)) else {
                return Err(HwpError::RenderError(format!(
                    "순위 변경 개체 주소 범위 초과 (ppi={}, ci={})",
                    entry.para, entry.index
                )));
            };
            let mut movement = serde_json::json!({
                "ppi":ppi, "ci":ci, "before":entry.rank, "after":rank,
            });
            if matches!(entry.kind, ZOrderControlKind::Equation) {
                movement["kind"] = "equation".into();
            }
            moves.push(movement);
            pairs.push(ZOrderPair::Object {
                ppi,
                ci,
                z: rank,
                kind: entry.kind,
            });
        }
        self.write_shape_z_order_pairs(section_idx, &pairs)?;
        Ok(serde_json::json!({"ok":true, "zOrder":ranks[next], "moves":moves}).to_string())
    }

    /// 글상자(Shape) z-order 변경 (네이티브).
    /// operation: "front" | "back" | "forward" | "backward"
    pub fn change_shape_z_order_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
        operation: &str,
    ) -> Result<String, HwpError> {
        let section = self.document.sections.get(section_idx).ok_or_else(|| {
            HwpError::RenderError(format!("구역 인덱스 {} 범위 초과", section_idx))
        })?;

        let target = (para_idx, control_idx);
        if let Some(controls) = self.floating_equation_order_group(section_idx, target)? {
            return self.change_floating_equation_group_order(
                section_idx,
                target,
                operation,
                controls,
            );
        }

        // 구역 내 모든 Shape·그림의 (z_order, para_idx, ctrl_idx) 수집 — 그림도 도형과 같은
        // z 순서로 겹쳐 그려지므로(plane·z_order·경로) 한 줄에 세운다.
        let mut shape_infos: Vec<(i32, usize, usize)> = Vec::new();
        for (pi, para) in section.paragraphs.iter().enumerate() {
            for (ci, ctrl) in para.controls.iter().enumerate() {
                if let Some(common) = stacked_common(ctrl) {
                    shape_infos.push((common.z_order, pi, ci));
                }
            }
        }

        // (z_order, para_idx, ctrl_idx) 기준 정렬 — 렌더링 순서와 동일
        shape_infos.sort();

        let target_pos = shape_infos
            .iter()
            .position(|&(_, pi, ci)| pi == para_idx && ci == control_idx)
            .ok_or_else(|| HwpError::RenderError("대상 Shape를 찾을 수 없습니다".to_string()))?;
        let current_z = shape_infos[target_pos].0;
        // 순위가 정수 범위를 넘을 때만 같은 층의 순위를 다시 배정한다.
        let last = shape_infos.len() - 1;
        let destination = match operation {
            "front" if target_pos != last && shape_infos[last].0 == i32::MAX => Some(last),
            "back" if target_pos != 0 && shape_infos[0].0 == i32::MIN => Some(0),
            "forward" if target_pos != last && current_z == i32::MAX => Some(target_pos + 1),
            "backward" if target_pos != 0 && current_z == i32::MIN => Some(target_pos - 1),
            _ => None,
        };
        if let Some(destination) = destination {
            return self.reorder_shapes_at_rank_limit(
                section_idx,
                shape_infos,
                target_pos,
                destination,
            );
        }
        let Some((new_z, neighbor_change)) =
            Self::plan_z_order_change(&shape_infos, target_pos, operation)?
        else {
            return Ok(crate::document_core::helpers::json_ok_with(&format!(
                "\"zOrder\":{}",
                current_z
            )));
        };
        let result =
            Self::z_order_change_json((para_idx, control_idx), current_z, new_z, neighbor_change);

        // z_order 변경: 대상 + 이웃
        {
            let section = &mut self.document.sections[section_idx];
            if let Some(common) =
                stacked_common_mut(&mut section.paragraphs[para_idx].controls[control_idx])
            {
                common.z_order = new_z;
            }
            if let Some((n_pi, n_ci, n_z)) = neighbor_change {
                if let Some(common) =
                    stacked_common_mut(&mut section.paragraphs[n_pi].controls[n_ci])
                {
                    common.z_order = n_z;
                }
            }
        }

        self.document.sections[section_idx].raw_stream = None;
        self.recompose_cell_host(section_idx, para_idx);
        self.paginate_if_needed();

        Ok(result)
    }

    /// z 순서 연산의 대상 새 값과 맞바꿀 이웃 `(문단, 컨트롤, 새 값)`. 이미 맨 앞·뒤면 `None`이다.
    /// `infos`는 `(z, 문단, 컨트롤)`을 그리는 차례(오름차순)로 정렬한 목록이다.
    fn plan_z_order_change(
        infos: &[(i32, usize, usize)],
        target_pos: usize,
        operation: &str,
    ) -> Result<Option<(i32, Option<(usize, usize, i32)>)>, HwpError> {
        let current_z = infos[target_pos].0;
        let last_pos = infos.len() - 1;
        Ok(match operation {
            "front" => (target_pos != last_pos).then(|| (infos[last_pos].0 + 1, None)),
            "back" => (target_pos != 0).then(|| (infos[0].0 - 1, None)),
            "forward" | "backward" => {
                let neighbor = if operation == "forward" {
                    infos.get(target_pos + 1)
                } else {
                    target_pos.checked_sub(1).map(|pos| &infos[pos])
                };
                neighbor.map(|&(z, pi, ci)| {
                    if z == current_z {
                        // 같은 z_order — 대상만 1 옮겨 이웃 위·아래로 보낸다.
                        (
                            current_z + if operation == "forward" { 1 } else { -1 },
                            None,
                        )
                    } else {
                        // 다른 z_order — 이웃과 z_order 교환
                        (z, Some((pi, ci, current_z)))
                    }
                })
            }
            _ => {
                return Err(HwpError::RenderError(format!(
                    "알 수 없는 operation: {}",
                    operation
                )))
            }
        })
    }

    /// [#5769 후속] 자기기술 변경 레코드 — SetZOrderCommand 가 이대로 소비해 undo/redo
    /// 의 절대 대입 쌍으로 쓴다. 교환인 경우 이웃의 이전 값은 new_z 와 같다(둘의 z 를
    /// 맞바꾼 것). 기존 소비자는 zOrder 키만 읽으므로 추가 필드는 안전하다.
    fn z_order_change_json(
        (para_idx, control_idx): (usize, usize),
        current_z: i32,
        new_z: i32,
        neighbor_change: Option<(usize, usize, i32)>,
    ) -> String {
        let mut moves_json = format!(
            "{{\"ppi\":{},\"ci\":{},\"before\":{},\"after\":{}}}",
            para_idx, control_idx, current_z, new_z
        );
        if let Some((n_pi, n_ci, n_z)) = neighbor_change {
            moves_json.push_str(&format!(
                ",{{\"ppi\":{},\"ci\":{},\"before\":{},\"after\":{}}}",
                n_pi, n_ci, new_z, n_z
            ));
        }
        crate::document_core::helpers::json_ok_with(&format!(
            "\"zOrder\":{},\"moves\":[{}]",
            new_z, moves_json
        ))
    }

    /// `change_shape_z_order_native`의 경로 변형: 표 셀·글상자·머리말/꼬리말·각주 문단(`cell_path_json`은
    /// `setCellShapePropertiesByPath`와 같은 경로)에 떠 있는 도형·그림의 z 순서를 바꾼다.
    /// 견주는 범위는 경로 마지막 단계가 가리키는 문단 목록(같은 셀·글상자·머리말)의 도형과 그림이다 —
    /// 셀 안 개체는 셀 안에서 (z, 문단, 컨트롤) 차례로 그린다. 반환은 본문 연산과 같고 `ppi`는 그 목록의 문단 번호다.
    pub fn change_shape_z_order_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        cell_path_json: &str,
        control_idx: usize,
        operation: &str,
    ) -> Result<String, HwpError> {
        fn z_of(ctrl: &mut Control) -> Option<&mut i32> {
            match ctrl {
                Control::Shape(shape) => Some(&mut shape.common_mut().z_order),
                Control::Picture(picture) => Some(&mut picture.common.z_order),
                _ => None,
            }
        }
        let mut path = Self::parse_cell_path_json(cell_path_json)?;
        self.touch_master_root(section_idx, parent_para_idx, &path)?;
        let last = path.len() - 1;
        let para_idx = path[last].2;
        let section = self.document.sections.get_mut(section_idx).ok_or_else(|| {
            HwpError::RenderError(format!("구역 인덱스 {} 범위 초과", section_idx))
        })?;
        // 경로 마지막 단계의 문단 번호를 0부터 늘려 같은 목록의 문단을 모두 본다.
        let mut infos: Vec<(i32, usize, usize)> = Vec::new();
        for pi in 0.. {
            path[last].2 = pi;
            let Ok(para) = Self::resolve_cell_paragraph_mut(section, parent_para_idx, &path) else {
                break;
            };
            for (ci, ctrl) in para.controls.iter_mut().enumerate() {
                if let Some(z) = z_of(ctrl) {
                    infos.push((*z, pi, ci));
                }
            }
        }
        infos.sort();
        let target_pos = infos
            .iter()
            .position(|&(_, pi, ci)| pi == para_idx && ci == control_idx)
            .ok_or_else(|| HwpError::RenderError("대상 개체를 찾을 수 없습니다".to_string()))?;
        let current_z = infos[target_pos].0;
        let Some((new_z, neighbor_change)) =
            Self::plan_z_order_change(&infos, target_pos, operation)?
        else {
            return Ok(crate::document_core::helpers::json_ok_with(&format!(
                "\"zOrder\":{}",
                current_z
            )));
        };
        let result =
            Self::z_order_change_json((para_idx, control_idx), current_z, new_z, neighbor_change);
        for (pi, ci, z) in std::iter::once((para_idx, control_idx, new_z)).chain(neighbor_change) {
            path[last].2 = pi;
            let para = Self::resolve_cell_paragraph_mut(section, parent_para_idx, &path)?;
            if let Some(slot) = para.controls.get_mut(ci).and_then(z_of) {
                *slot = z;
            }
        }
        section.raw_stream = None;
        self.finish_loaded_source_cache_after_object_edit(section_idx);
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();
        Ok(result)
    }

    fn reorder_shapes_at_rank_limit(
        &mut self,
        section_idx: usize,
        shapes: Vec<ShapeRank>,
        target: usize,
        destination: usize,
    ) -> Result<String, HwpError> {
        let (previous_rank, paragraph, control) = shapes[target];
        let changes = plan_shape_ranks_at_limit(shapes, target, destination).ok_or_else(|| {
            HwpError::RenderError("도형의 상대 순위를 32비트 범위에 배정할 수 없습니다".to_owned())
        })?;
        let moves: Vec<_> = changes.iter().map(|entry| serde_json::json!({
            "ppi": entry.paragraph, "ci": entry.control, "before": entry.before, "after": entry.after,
        })).collect();
        let pairs: Vec<_> = changes
            .iter()
            .map(|entry| {
                serde_json::json!({
                    "ppi": entry.paragraph, "ci": entry.control, "z": entry.after,
                })
            })
            .collect();
        let rank = changes
            .iter()
            .find(|entry| entry.paragraph == paragraph && entry.control == control)
            .map_or(previous_rank, |entry| entry.after);
        self.apply_shape_z_order_pairs_native(
            section_idx,
            &serde_json::to_string(&pairs).unwrap(),
        )?;
        Ok(serde_json::json!({"ok": true, "zOrder": rank, "moves": moves}).to_string())
    }

    /// [#5769 후속] z 순서 절대 대입 — `SetZOrderCommand` 의 undo/redo 가 쓴다.
    ///
    /// pairs_json: `[{"ppi":N,"ci":N,"z":N},...]`. 부동 수식에는 `"kind":"equation"`을 명시한다.
    /// 상대 연산(front/forward/…)과 달리 값
    /// 자체를 복원하므로 [`Self::change_shape_z_order_native`] 이 남긴 `moves` 를 뒤집어
    /// 넣으면 정확한 역연산이다 — Shape z 대입에는 대입 외 부작용이 없다(#5769 선결 규약).
    /// 적용 후 passthrough 무효화·파생 상태 재구성 후처리는 상대 연산과 동일하다. 하나라도
    /// 검증에 어긋나면 아무것도 적용하지 않고 거절한다 — 부분 적용은 undo 도중의 문서 오염이다.
    pub fn apply_shape_z_order_pairs_native(
        &mut self,
        section_idx: usize,
        pairs_json: &str,
    ) -> Result<String, HwpError> {
        let pairs: Vec<ZOrderPair> = serde_json::from_str(pairs_json)
            .map_err(|e| HwpError::RenderError(format!("pairs JSON 파싱 실패: {}", e)))?;
        if pairs.is_empty() {
            return Ok(crate::document_core::helpers::json_ok_with("\"applied\":0"));
        }

        self.write_shape_z_order_pairs(section_idx, &pairs)?;
        Ok(serde_json::json!({"ok":true, "applied":pairs.len()}).to_string())
    }

    fn write_shape_z_order_pairs(
        &mut self,
        section_idx: usize,
        pairs: &[ZOrderPair],
    ) -> Result<(), HwpError> {
        let section = self.document.sections.get_mut(section_idx).ok_or_else(|| {
            HwpError::RenderError(format!("구역 인덱스 {} 범위 초과", section_idx))
        })?;
        for &ZOrderPair::Object { ppi, ci, kind, .. } in pairs {
            let control = section
                .paragraphs
                .get(ppi as usize)
                .and_then(|para| para.controls.get(ci as usize));
            if !control.is_some_and(|control| kind.matches(control)) {
                return Err(HwpError::RenderError(format!(
                    "지목 (ppi={}, ci={})의 Shape 또는 부동 수식 종류가 기록과 다릅니다",
                    ppi, ci
                )));
            }
        }

        for &ZOrderPair::Object { ppi, ci, z, .. } in pairs {
            let control = &mut section.paragraphs[ppi as usize].controls[ci as usize];
            let common = match control {
                Control::Equation(equation) => &mut equation.common,
                other => stacked_common_mut(other).expect("개체 주소와 종류를 먼저 검증함"),
            };
            common.z_order = z;
        }

        self.document.sections[section_idx].raw_stream = None;
        self.recompose_section(section_idx);
        self.paginate_if_needed();

        Ok(())
    }
    /// 그룹 자식 개체들을 비례 스케일 (크기/위치/도형좌표 포함)
    fn scale_group_children(children: &mut [crate::model::shape::ShapeObject], sx: f64, sy: f64) {
        use crate::model::shape::ShapeObject as SO;
        fn sp(v: i32, s: f64) -> i32 {
            (v as f64 * s).round() as i32
        }

        for child in children.iter_mut() {
            // CommonObjAttr 스케일
            let c = child.common_mut();
            c.horizontal_offset = (c.horizontal_offset as f64 * sx) as u32;
            c.vertical_offset = (c.vertical_offset as f64 * sy) as u32;
            c.width = ((c.width as f64 * sx).round().max(1.0)) as u32;
            c.height = ((c.height as f64 * sy).round().max(1.0)) as u32;
            let new_horz = c.horizontal_offset;
            let new_vert = c.vertical_offset;
            let new_cw = c.width;
            let new_ch = c.height;

            // 도형별 좌표 스케일
            match child {
                SO::Line(ref mut s) => {
                    s.start.x = sp(s.start.x, sx);
                    s.start.y = sp(s.start.y, sy);
                    s.end.x = sp(s.end.x, sx);
                    s.end.y = sp(s.end.y, sy);
                }
                SO::Rectangle(ref mut s) => {
                    let w = new_cw as i32;
                    let h = new_ch as i32;
                    s.x_coords = [0, w, w, 0];
                    s.y_coords = [0, 0, h, h];
                }
                SO::Ellipse(ref mut s) => {
                    s.center.x = sp(s.center.x, sx);
                    s.center.y = sp(s.center.y, sy);
                    s.axis1.x = sp(s.axis1.x, sx);
                    s.axis1.y = sp(s.axis1.y, sy);
                    s.axis2.x = sp(s.axis2.x, sx);
                    s.axis2.y = sp(s.axis2.y, sy);
                    s.start1.x = sp(s.start1.x, sx);
                    s.start1.y = sp(s.start1.y, sy);
                    s.end1.x = sp(s.end1.x, sx);
                    s.end1.y = sp(s.end1.y, sy);
                    s.start2.x = sp(s.start2.x, sx);
                    s.start2.y = sp(s.start2.y, sy);
                    s.end2.x = sp(s.end2.x, sx);
                    s.end2.y = sp(s.end2.y, sy);
                }
                SO::Arc(ref mut s) => {
                    s.center.x = sp(s.center.x, sx);
                    s.center.y = sp(s.center.y, sy);
                    s.axis1.x = sp(s.axis1.x, sx);
                    s.axis1.y = sp(s.axis1.y, sy);
                    s.axis2.x = sp(s.axis2.x, sx);
                    s.axis2.y = sp(s.axis2.y, sy);
                }
                SO::Polygon(ref mut s) => {
                    for p in &mut s.points {
                        p.x = sp(p.x, sx);
                        p.y = sp(p.y, sy);
                    }
                }
                SO::Curve(ref mut s) => {
                    for p in &mut s.points {
                        p.x = sp(p.x, sx);
                        p.y = sp(p.y, sy);
                    }
                }
                SO::Group(ref mut g) => {
                    g.shape_attr.current_width = new_cw;
                    g.shape_attr.original_width = new_cw;
                    g.shape_attr.current_height = new_ch;
                    g.shape_attr.original_height = new_ch;
                    Self::scale_group_children(&mut g.children, sx, sy);
                }
                SO::Picture(_) => {} // 그림은 크기만 변경
                SO::Chart(_) => {}   // 차트: 크기만 변경, 내부 좌표 스케일 없음 (Task #195 단계 2)
                SO::Ole(_) => {}     // OLE: 크기만 변경
            }

            // shape_attr 동기화
            let sa = match child {
                SO::Line(s) => &mut s.drawing.shape_attr,
                SO::Rectangle(s) => &mut s.drawing.shape_attr,
                SO::Ellipse(s) => &mut s.drawing.shape_attr,
                SO::Arc(s) => &mut s.drawing.shape_attr,
                SO::Polygon(s) => &mut s.drawing.shape_attr,
                SO::Curve(s) => &mut s.drawing.shape_attr,
                SO::Group(g) => &mut g.shape_attr,
                SO::Picture(p) => &mut p.shape_attr,
                SO::Chart(c) => &mut c.drawing.shape_attr,
                SO::Ole(o) => &mut o.drawing.shape_attr,
            };
            sa.offset_x = new_horz as i32;
            sa.offset_y = new_vert as i32;
            sa.current_width = new_cw;
            sa.original_width = new_cw;
            sa.current_height = new_ch;
            sa.original_height = new_ch;
            sa.render_tx = new_horz as f64;
            sa.render_ty = new_vert as f64;
            sa.raw_rendering = Vec::new();
        }
    }
    /// 구역 내 모든 Shape의 z_order 최대값을 반환 (새 Shape 생성 시 사용)
    pub(crate) fn max_shape_z_order_in_section(&self, section_idx: usize) -> i32 {
        self.document
            .sections
            .get(section_idx)
            .map(|section| {
                section
                    .paragraphs
                    .iter()
                    .flat_map(|p| p.controls.iter())
                    .filter_map(|ctrl| {
                        if let Control::Shape(shape) = ctrl {
                            Some(shape.z_order())
                        } else {
                            None
                        }
                    })
                    .max()
                    .unwrap_or(-1)
            })
            .unwrap_or(-1)
    }

    /// 개체가 실제로 그려진 쪽 번호, 개체 틀의 왼쪽 위 꼭짓점 (쪽 절대 좌표, HWPUNIT)과 그려진 틀 높이.
    /// 회전·대칭된 도형은 현재 크기 상자를 틀 중심에 그리므로 노드 중심에서 틀 크기의 반을 뺀다.
    /// 넘친 글로 자란 글상자는 위 변을 둔 채 아래로 늘어나 그려지므로, 그려진 위 변이 틀 위 변이고
    /// 높이는 자란 높이다(한컴 12.30도 이 높이로 묶음 상자를 잡는다).
    fn rendered_object_origin_hu(
        &self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
        shape: &crate::model::shape::ShapeObject,
    ) -> Option<(u32, (i32, i32), i32)> {
        use crate::renderer::render_tree::{doc_path_for_node, RenderNode, RenderNodeType};
        let common = shape.common();

        fn find<'a>(node: &'a RenderNode, key: &[usize]) -> Option<&'a RenderNode> {
            if node.node_type.is_page_area()
                || node.header_footer_source.is_some()
                || node.cell_frame_paint
            {
                return None;
            }
            let referenced_in_body = |source: &crate::renderer::render_tree::ObjectControlRef| {
                [
                    source.section_index,
                    source.para_index,
                    source.control_index,
                ] == key
            };
            let owns_target = match &node.node_type {
                RenderNodeType::Placeholder(placeholder) => {
                    placeholder.cell_context.is_none()
                        && placeholder.control_ref.as_ref().is_some_and(|source| {
                            source.kind == "picture" && referenced_in_body(source)
                        })
                }
                RenderNodeType::Rectangle(_)
                | RenderNodeType::Ellipse(_)
                | RenderNodeType::Path(_)
                | RenderNodeType::Line(_)
                | RenderNodeType::Image(_)
                | RenderNodeType::Group(_) => doc_path_for_node(node)
                    .is_some_and(|path| path.iter().map(|&i| i as usize).eq(key.iter().copied())),
                _ => false,
            };
            if owns_target {
                return Some(node);
            }
            // 본문 주소는 표 셀·글상자·묶음 자식의 로컬 주소와 겹칠 수 있다.
            if matches!(
                node.node_type,
                RenderNodeType::Table(_)
                    | RenderNodeType::Group(_)
                    | RenderNodeType::TextBox
                    | RenderNodeType::FootnoteArea
            ) {
                return None;
            }
            node.children.iter().find_map(|child| find(child, key))
        }

        let pages = self.find_pages_for_paragraph(section_idx, para_idx).ok()?;
        let mut placement = None;
        for page in pages {
            let tree = self.shared_page_tree_cached(page).ok()?;
            // 돌린 글상자는 글을 담은 외접 상자가 그려진 틀이다.
            let frame = [section_idx, para_idx, control_idx, 0, 0];
            let Some(node) = find(&tree.root, &frame).or_else(|| find(&tree.root, &frame[..3]))
            else {
                continue;
            };
            // 명령에는 쪽 번호가 없으므로 여러 쪽에 배치된 주소를 특정할 수 없다.
            if placement.is_some() {
                return None;
            }
            let cx = node.bbox.x + node.bbox.width / 2.0;
            let cy = node.bbox.y + node.bbox.height / 2.0;
            let drawn = crate::renderer::px_to_hwpunit(node.bbox.height, self.dpi);
            let grown = drawn > common.height as i32 + 1
                && (shape.shape_attr().rotation_angle == 0
                    || turned_text_box::has_upright_text(shape))
                && shape.drawing().is_some_and(|d| d.text_box.is_some());
            let height = if grown { drawn } else { common.height as i32 };
            let origin = (
                crate::renderer::px_to_hwpunit(cx, self.dpi) - common.width as i32 / 2,
                crate::renderer::px_to_hwpunit(cy, self.dpi) - height / 2,
            );
            placement = Some((page, origin, height));
        }
        placement
    }

    /// 렌더링 행렬을 그룹 깊이에 맞는 원본 바이트(이동 + 그룹 단계별 (크기, 회전) 쌍)와
    /// 합성값으로 함께 기록한다. 바깥 단계 쌍은 단위행렬이고 마지막 쌍이 개체 자신의 것이다.
    /// 파서와 같은 합성(이동 × 회전 × 크기)이라 HWP/HWPX 저장 후 다시 열어도 같은 행렬이 된다.
    pub(in crate::document_core::commands) fn store_group_rendering(
        sa: &mut crate::model::shape::ShapeComponentAttr,
        (tx, ty): (f64, f64),
        sca: [f64; 6],
        rot: [f64; 6],
    ) {
        const IDENTITY: [f64; 6] = [1.0, 0.0, 0.0, 0.0, 1.0, 0.0];
        let trans = [1.0, 0.0, tx, 0.0, 1.0, ty];
        let mut raw = Vec::with_capacity(2 + 48 + (sa.group_level as usize + 1) * 96);
        raw.extend_from_slice(&(sa.group_level + 1).to_le_bytes());
        let pairs = std::iter::repeat((IDENTITY, IDENTITY))
            .take(sa.group_level as usize)
            .chain(std::iter::once((sca, rot)));
        for m in std::iter::once(trans).chain(pairs.flat_map(|(s, r)| [s, r])) {
            for v in m {
                raw.extend_from_slice(&v.to_le_bytes());
            }
        }
        sa.raw_rendering = raw;
        // 저장 행렬과 같은 순서로 이동 × 회전 × 배율을 합성한다. 독립 그림의 회전에는 이동 성분도 있다.
        sa.render_sx = rot[0] * sca[0] + rot[1] * sca[3];
        sa.render_b = rot[0] * sca[1] + rot[1] * sca[4];
        sa.render_c = rot[3] * sca[0] + rot[4] * sca[3];
        sa.render_sy = rot[3] * sca[1] + rot[4] * sca[4];
        sa.render_tx = tx + rot[2] + rot[0] * sca[2] + rot[1] * sca[5];
        sa.render_ty = ty + rot[5] + rot[3] * sca[2] + rot[4] * sca[5];
    }

    /// 최상위 개체를 묶음 로컬 상자 (x, y)로 옮긴다. 최상위에서는 틀 중심에 현재 크기로
    /// 대칭 후 회전해 그리므로, 같은 모습이 되도록 원래 크기 → 현재 크기 배율, 대칭,
    /// 회전을 렌더링 행렬에 합성한다. 묶음을 묶으면 손자 행렬(최상위 묶음 좌표계)도 함께 민다.
    fn place_group_child(child: &mut ShapeObject, x: i32, y: i32) {
        if let ShapeObject::Group(g) = child {
            fn shift_rendering(sa: &mut crate::model::shape::ShapeComponentAttr, x: f64, y: f64) {
                sa.group_level += 1;
                let lin = [
                    sa.render_sx,
                    sa.render_b,
                    0.0,
                    sa.render_c,
                    sa.render_sy,
                    0.0,
                ];
                let t = (sa.render_tx + x, sa.render_ty + y);
                DocumentCore::store_group_rendering(sa, t, lin, [1.0, 0.0, 0.0, 0.0, 1.0, 0.0]);
            }
            fn shift(group: &mut crate::model::shape::GroupShape, x: f64, y: f64) {
                preserved_child::nest(group, |sa| shift_rendering(sa, x, y));
                for c in &mut group.children {
                    shift_rendering(c.shape_attr_mut(), x, y);
                    if let ShapeObject::Group(g) = c {
                        shift(g, x, y);
                    }
                }
            }
            shift(g, x as f64, y as f64);
        }
        let placement = group_geometry::placement(child, x as f64, y as f64);
        let sa = child.shape_attr_mut();
        sa.offset_x = x;
        sa.offset_y = y;
        sa.group_level = 1;
        sa.is_two_ctrl_id = false; // 그룹 자식은 ctrl_id 1번만
        Self::store_group_rendering(
            sa,
            placement.translation,
            placement.scale,
            placement.rotation,
        );
    }

    /// 개체의 캡션을 떼어 같은 자리의 글상자(선·채우기 없는 사각형)로 만든다. (x, y)는 그려진 개체의 왼쪽 위
    /// HWPUNIT 이고, 돌려주는 자리도 같은 좌표계의 글상자 왼쪽 위다. 셋째 값은 캡션을 포함한 틀 원점에서
    /// 그려진 개체까지의 거리다. 캡션이 없으면 None이다.
    /// 글상자 여백은 0이라 캡션 글이 캡션 자리에 그대로 선다.
    fn caption_to_text_box(
        &self,
        shape: &mut ShapeObject,
        x: i32,
        y: i32,
    ) -> Option<(ShapeObject, (i32, i32), (i32, i32))> {
        use crate::model::shape::*;
        let caption = match &mut *shape {
            ShapeObject::Group(g) => g.caption.take(),
            ShapeObject::Picture(p) => p.caption.take(),
            ShapeObject::Chart(c) => c.caption.take().or_else(|| c.drawing.caption.take()),
            ShapeObject::Ole(o) => o.caption.take().or_else(|| o.drawing.caption.take()),
            other => other.drawing_mut().and_then(|d| d.caption.take()),
        }?;
        // attr bit 29는 캡션이 있다는 표시다(한컴 호환). 캡션을 뗐으니 끈다.
        shape.common_mut().attr &= !(1 << 29);
        let common = shape.common().clone();
        let height = crate::renderer::px_to_hwpunit(
            crate::renderer::composer::caption_height_px_in_context(
                &Some(caption.clone()),
                Some(&self.styles),
                self.dpi,
            ),
            self.dpi,
        )
        .max(1);
        let spacing = i32::from(caption.spacing);
        let width = caption.text_width(common.width, &common.margin).max(1) as i32;
        let (ow, oh) = (common.width as i32, common.height as i32);
        let side_y = match caption.vert_align {
            CaptionVertAlign::Top => 0,
            CaptionVertAlign::Center => (oh - height).max(0) / 2,
            CaptionVertAlign::Bottom => (oh - height).max(0),
        };
        let left = caption.margin_extension_left(&common.margin) as i32;
        let (bx, by) = match caption.direction {
            CaptionDirection::Top => (-left, -(height + spacing)),
            CaptionDirection::Bottom => (-left, oh + spacing),
            CaptionDirection::Left => (-(width + spacing), side_y),
            CaptionDirection::Right => (ow + spacing, side_y),
        };
        let (w, h) = (width as u32, height as u32);
        let instance_id = common.instance_id.wrapping_add(1) | 0x4000_0000;
        let ctrl_id = 0x24726563; // '$rec'
        let mut drawing = DrawingObjAttr {
            shape_attr: ShapeComponentAttr {
                ctrl_id,
                is_two_ctrl_id: true,
                original_width: w,
                original_height: h,
                current_width: w,
                current_height: h,
                local_file_version: 1,
                flip: 0x00080000,
                rotation_center: crate::model::Point {
                    x: width / 2,
                    y: height / 2,
                },
                ..Default::default()
            },
            // 선 종류 0은 선 없음이다. 채우기도 없어 캡션처럼 글만 보인다.
            border_line: crate::model::style::ShapeBorderLine {
                color: 0,
                width: 0,
                attr: 0xD100_0040,
                outline_style: 0,
                alpha: 0,
            },
            text_box: Some(TextBox {
                editable: false,
                font_line_heights_refreshed: false,
                paint_clip: None,
                list_attr: 0,
                text_margin_explicit: true,
                vertical_align: crate::model::table::VerticalAlign::Top,
                margin_left: 0,
                margin_right: 0,
                margin_top: 0,
                margin_bottom: 0,
                max_width: w,
                link_list_id: 0,
                link_list_next_id: 0,
                raw_list_header_extra: vec![0u8; 13],
                paragraphs: caption.paragraphs,
            }),
            inst_id: (instance_id & 0x3FFF_FFFF) + 1,
            ..Default::default()
        };
        drawing.sync_text_box_storage_bit();
        let text_box = ShapeObject::Rectangle(RectangleShape {
            common: CommonObjAttr {
                ctrl_id,
                width: w,
                height: h,
                instance_id,
                z_order: common.z_order,
                description: "글상자입니다.".to_string(),
                ..Default::default()
            },
            drawing,
            round_rate: 0,
            x_coords: [0, width, width, 0],
            y_coords: [0, 0, height, height],
            text_art: None,
        });
        // 틀 원점에서 그려진 개체까지의 거리(왼쪽 캡션은 가로, 위 캡션은 세로).
        let frame_shift = match caption.direction {
            CaptionDirection::Left => (width + spacing, 0),
            CaptionDirection::Top => (0, height + spacing),
            _ => (0, 0),
        };
        Some((text_box, (x + bx, y + by), frame_shift))
    }

    // ─── 개체 묶기/풀기 API ──────────────────────────────
    /// 선택된 개체들을 GroupShape로 묶는다.
    /// targets: [(para_idx, control_idx), ...] — 같은 구역과 쪽의 Shape 또는 Picture
    /// 반환: JSON `{"ok":true, "paraIdx":N, "controlIdx":N}`
    pub fn group_shapes_native(
        &mut self,
        section_idx: usize,
        targets: &[(usize, usize)],
    ) -> Result<String, HwpError> {
        use crate::model::control::Control;
        use crate::model::shape::*;

        if targets.len() < 2 {
            return Err(HwpError::RenderError(
                "묶기 위해서는 2개 이상의 개체가 필요합니다".to_string(),
            ));
        }
        if section_idx >= self.document.sections.len() {
            return Err(HwpError::RenderError(format!(
                "구역 인덱스 {} 범위 초과",
                section_idx
            )));
        }

        // 같은 인덱스를 두 번 지우면 첫 삭제 뒤에 밀린 이웃 개체까지 지운다.
        let mut sorted_targets = targets.to_vec();
        sorted_targets.sort_unstable_by(|a, b| b.cmp(a));
        if sorted_targets.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(HwpError::RenderError(
                "묶기 대상에 중복 개체가 있습니다".to_string(),
            ));
        }

        // 1) 대상 개체들을 ShapeObject로 수집 (인덱스 유효성 검사 포함)
        let section = &self.document.sections[section_idx];
        let mut items: Vec<(usize, usize, ShapeObject)> = Vec::new();
        for &(pi, ci) in targets {
            if pi >= section.paragraphs.len() {
                return Err(HwpError::RenderError(format!(
                    "문단 인덱스 {} 범위 초과",
                    pi
                )));
            }
            if ci >= section.paragraphs[pi].controls.len() {
                return Err(HwpError::RenderError(format!(
                    "컨트롤 인덱스 {} 범위 초과 (문단 {})",
                    ci, pi
                )));
            }
            let shape_obj = match &section.paragraphs[pi].controls[ci] {
                Control::Shape(s) => (**s).clone(),
                Control::Picture(p) => ShapeObject::Picture(p.clone()),
                _ => {
                    return Err(HwpError::RenderError(format!(
                        "컨트롤 ({},{})은 Shape/Picture가 아닙니다",
                        pi, ci
                    )))
                }
            };
            items.push((pi, ci, shape_obj));
        }
        // 묶음 안 자식 순서가 곧 그리기 순서다. 선택 순서가 아니라 원래 z-order(같으면
        // 문서 순서)로 정렬해야 겹친 개체의 앞뒤가 묶은 뒤에도 그대로다.
        items.sort_by_key(|(pi, ci, s)| (s.common().z_order, *pi, *ci));

        // 첫 번째 삽입 위치 (원래 개체 중 가장 앞에 있는 것). 묶음은 이 문단에 놓이므로
        // 위치 기준·배치 속성도 이 개체의 것을 물려받는다(문단 기준이면 기준 문단이 같다).
        let insert_target = *targets.iter().min().unwrap();
        let anchor = items
            .iter()
            .position(|(pi, ci, _)| (*pi, *ci) == insert_target)
            .unwrap();
        let fc = items[anchor].2.common().clone();
        let _parity = crate::renderer::object_alignment::PageParityScope::enter(
            self.paragraph_on_even_page(section_idx, insert_target.0),
        );

        // 한컴 12.30은 구성원이 모두 그림이면 묶음도 그림으로 세고, 없음이 하나라도 있으면 없음으로 둔다.
        let numbering_type = if items
            .iter()
            .all(|(_, _, s)| s.common().numbering_type == fc.numbering_type)
        {
            fc.numbering_type
        } else {
            ObjectNumberingType::None
        };

        // 쪽 절대 좌표는 모든 대상이 같은 쪽에 있을 때만 함께 사용할 수 있다.
        // 배치를 확인할 수 없는 대상도 문서를 수정하기 전에 거절한다.
        let mut on_page = None;
        let mut origins = Vec::with_capacity(items.len());
        for (pi, ci, shape) in &mut items {
            let (page, origin, drawn_h) = self
                .rendered_object_origin_hu(section_idx, *pi, *ci, shape)
                .ok_or_else(|| {
                    HwpError::RenderError(format!(
                        "개체 ({pi},{ci})가 배치된 쪽을 확인할 수 없습니다"
                    ))
                })?;
            if on_page.is_some_and(|first| first != page) {
                return Err(HwpError::RenderError(
                    "같은 쪽에 놓인 개체만 묶을 수 있습니다".to_string(),
                ));
            }
            on_page = Some(page);
            // 한컴 12.30처럼 넘친 글로 자라 그려진 글상자는 자란 높이를 묶음 자식 크기 행렬에 새긴다
            // (14000×7000 → 세로 배율 4.109428). 묶음 상자도 이 높이까지 덮는다.
            if drawn_h > shape.common().height as i32 {
                shape.common_mut().height = drawn_h as u32;
                // 돌린 글상자는 돌리기 전 크기를 두고 늘인 틀로 행렬을 만든다(`placement`).
                let turned = turned_text_box::has_upright_text(shape);
                let sa = shape.shape_attr_mut();
                if !turned {
                    sa.current_height = drawn_h as u32;
                }
                sa.rotation_center.y = drawn_h / 2;
            }
            origins.push(origin);
        }
        // HWP 묶음 자식은 캡션을 가질 수 없다. 사용자 결정대로 캡션은 묶음 안의 글상자 자식으로 바꿔 글·글자·
        // 문단 모양과 개체에 대한 자리를 그대로 둔다.
        // 기준 개체의 위치값은 캡션을 포함한 틀 기준이라, 왼쪽·위 캡션만큼 그려진 자리에서 되돌린 틀 원점을 쓴다.
        let mut anchor_frame = origins[anchor];
        let (items, origins): (Vec<_>, Vec<_>) = items
            .into_iter()
            .zip(origins)
            .enumerate()
            .flat_map(|(index, ((pi, ci, mut shape), (x, y)))| {
                let caption_box = self.caption_to_text_box(&mut shape, x, y);
                if index == anchor {
                    if let Some((_, _, (sx, sy))) = &caption_box {
                        anchor_frame = (x - sx, y - sy);
                    }
                }
                std::iter::once(((pi, ci, shape), (x, y))).chain(
                    caption_box.map(|(text_box, at, _)| ((usize::MAX, usize::MAX, text_box), at)),
                )
            })
            .unzip();
        let anchor = items
            .iter()
            .position(|(pi, ci, _)| (*pi, *ci) == insert_target)
            .unwrap();
        let mut group_min_x = i32::MAX;
        let mut group_min_y = i32::MAX;
        let mut group_max_x = i32::MIN;
        let mut group_max_y = i32::MIN;
        for ((_, _, s), &(x, y)) in items.iter().zip(&origins) {
            // 저장 행렬과 같은 변환을 사용한다. 회전 전 프레임만 합치면 자식이
            // 부모 경계를 벗어나 한컴에서 그룹 전체가 다시 축소된다.
            let (left, top, right, bottom) =
                group_geometry::placement(s, x as f64, y as f64).bounds();
            group_min_x = group_min_x.min(left.floor() as i32);
            group_min_y = group_min_y.min(top.floor() as i32);
            group_max_x = group_max_x.max(right.ceil() as i32);
            group_max_y = group_max_y.max(bottom.ceil() as i32);
        }
        let group_w = (group_max_x - group_min_x).max(1) as u32;
        let group_h = (group_max_y - group_min_y).max(1) as u32;

        // 묶음 상자를 기준 개체와 같은 기준·정렬에 놓는 오프셋. 같은 기준이면 그려진 자리
        // 차이가 곧 오프셋 차이고, 가운데/오른쪽 정렬은 폭 차이만큼 더 보정한다.
        let (anchor_x, anchor_y) = anchor_frame;
        let (anchor_w, anchor_h) = (fc.width as i32, fc.height as i32);
        let (dx, dy) = (group_min_x - anchor_x, group_min_y - anchor_y);
        let (dw, dh) = (group_w as i32 - anchor_w, group_h as i32 - anchor_h);
        let h_off = fc.horizontal_offset as i32;
        let v_off = fc.vertical_offset as i32;
        let group_h_off = match crate::renderer::object_alignment::page_horz_align(fc.horz_align) {
            HorzAlign::Left | HorzAlign::Inside => h_off + dx,
            HorzAlign::Center => h_off + dx + dw / 2,
            HorzAlign::Right | HorzAlign::Outside => h_off - dx - dw,
        };
        let group_v_off = match fc.vert_align {
            VertAlign::Top | VertAlign::Inside => v_off + dy,
            VertAlign::Center => v_off + dy + dh / 2,
            VertAlign::Bottom | VertAlign::Outside => v_off - dy - dh,
        };

        // 2) 자식을 그룹 로컬 좌표로 옮기되, 그려지던 모습(크기·회전·대칭)은 렌더링 행렬로 보존
        let new_z_order = items
            .iter()
            .map(|(_, _, s)| s.common().z_order)
            .max()
            .unwrap();
        let mut children: Vec<ShapeObject> = Vec::with_capacity(items.len());
        for ((_, _, mut child), &(x, y)) in items.into_iter().zip(&origins) {
            let new_horz = x - group_min_x;
            let new_vert = y - group_min_y;
            child.common_mut().horizontal_offset = new_horz as u32;
            child.common_mut().vertical_offset = new_vert as u32;
            Self::place_group_child(&mut child, new_horz, new_vert);
            children.push(child);
        }

        // 3) GroupShape 조립
        let group = GroupShape {
            common: CommonObjAttr {
                ctrl_id: 0x24636f6e, // '$con' — 그룹 컨테이너
                attr: fc.attr,
                numbering_type,
                vertical_offset: group_v_off as u32,
                horizontal_offset: group_h_off as u32,
                width: group_w,
                height: group_h,
                z_order: new_z_order,
                margin: fc.margin.clone(),
                treat_as_char: fc.treat_as_char,
                vert_rel_to: fc.vert_rel_to,
                vert_align: fc.vert_align,
                horz_rel_to: fc.horz_rel_to,
                horz_align: fc.horz_align,
                text_wrap: fc.text_wrap,
                description: "묶음 개체입니다.".to_string(),
                ..Default::default()
            },
            shape_attr: ShapeComponentAttr {
                ctrl_id: 0x24636f6e, // '$con'
                is_two_ctrl_id: true,
                original_width: group_w,
                original_height: group_h,
                current_width: group_w,
                current_height: group_h,
                local_file_version: 1,
                flip: 0x00080000,
                rotation_center: crate::model::Point {
                    x: (group_w / 2) as i32,
                    y: (group_h / 2) as i32,
                },
                ..Default::default()
            },
            children,
            caption: None,
            preserved_children: Vec::new(),
        };

        let group_obj = ShapeObject::Group(group);

        // 첫 대상의 8유닛 슬롯은 그룹이 그대로 사용한다. 다른 대상만 뒤에서
        // 제거하면 앵커 좌표와 남은 컨트롤 인덱스가 그 자리를 유지한다.
        for &(pi, ci) in &sorted_targets {
            if (pi, ci) == insert_target {
                continue;
            }
            self.document.sections[section_idx].paragraphs[pi].remove_control(ci);
            Self::remap_active_field_root_control(
                &mut self.active_field,
                section_idx,
                pi,
                |index| match index.cmp(&ci) {
                    std::cmp::Ordering::Less => Some(index),
                    std::cmp::Ordering::Equal => None,
                    std::cmp::Ordering::Greater => Some(index - 1),
                },
            );
        }

        let (insert_pi, insert_ci) = insert_target;
        let para = &mut self.document.sections[section_idx].paragraphs[insert_pi];
        para.controls[insert_ci] = Control::Shape(Box::new(group_obj));
        if let Some(record) = para.ctrl_data_records.get_mut(insert_ci) {
            *record = None;
        }
        para.invalidate_layout_inputs();
        Self::remap_active_field_root_control(
            &mut self.active_field,
            section_idx,
            insert_pi,
            |index| (index != insert_ci).then_some(index),
        );

        // 7) 리플로우 + 페이지네이션
        self.document.sections[section_idx].raw_stream = None;
        self.refresh_object_numbers(Some(section_idx));
        self.recompose_section(section_idx);
        self.paginate_if_needed();

        self.event_log.push(DocumentEvent::PictureInserted {
            section: section_idx,
            para: insert_pi,
        });
        Ok(crate::document_core::helpers::json_ok_with(&format!(
            "\"paraIdx\":{},\"controlIdx\":{}",
            insert_pi, insert_ci
        )))
    }
    /// GroupShape를 풀어 자식 개체들을 개별 Shape/Picture로 복원한다.
    /// 스펙: 한 단계만 풀기 (중첩 그룹은 유지), 자식 cnt 1 감소
    pub fn ungroup_shape_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
    ) -> Result<String, HwpError> {
        use crate::model::control::Control;
        use crate::model::shape::*;

        if section_idx >= self.document.sections.len() {
            return Err(HwpError::RenderError(format!(
                "구역 인덱스 {} 범위 초과",
                section_idx
            )));
        }
        let _parity = crate::renderer::object_alignment::PageParityScope::enter(
            self.paragraph_on_even_page(section_idx, para_idx),
        );
        let section = &mut self.document.sections[section_idx];
        if para_idx >= section.paragraphs.len() {
            return Err(HwpError::RenderError(format!(
                "문단 인덱스 {} 범위 초과",
                para_idx
            )));
        }
        let para = &mut section.paragraphs[para_idx];
        if control_idx >= para.controls.len() {
            return Err(HwpError::RenderError(format!(
                "컨트롤 인덱스 {} 범위 초과",
                control_idx
            )));
        }

        // GroupShape 추출
        match &para.controls[control_idx] {
            Control::Shape(s) => match s.as_ref() {
                // 글맵시처럼 원문으로만 보관한 자식은 단독 개체로 옮길 수 없다. 풀면 사라지므로
                // 문서를 고치기 전에 거절한다.
                ShapeObject::Group(g) if g.has_preserved_children() => {
                    return Err(HwpError::RenderError(
                        "글맵시처럼 아직 편집할 수 없는 개체가 든 묶음은 풀 수 없습니다"
                            .to_string(),
                    ))
                }
                ShapeObject::Group(_) => {}
                _ => {
                    return Err(HwpError::RenderError(
                        "지정된 컨트롤이 GroupShape이 아닙니다".to_string(),
                    ))
                }
            },
            _ => {
                return Err(HwpError::RenderError(
                    "지정된 컨트롤이 Shape이 아닙니다".to_string(),
                ))
            }
        };
        // GroupShape를 꺼냄
        let group_ctrl = para.controls.remove(control_idx);
        if control_idx < para.ctrl_data_records.len() {
            para.ctrl_data_records.remove(control_idx);
        }
        if para.char_count >= 8 {
            para.char_count -= 8;
        }

        let group_shape = match group_ctrl {
            Control::Shape(s) => match *s {
                ShapeObject::Group(g) => g,
                _ => unreachable!(),
            },
            _ => unreachable!(),
        };

        // 묶음 상자 (기준·정렬 좌표계의 오프셋과 크기)
        let gc = &group_shape.common;
        let group_x = gc.horizontal_offset as i32;
        let group_y = gc.vertical_offset as i32;
        let (group_w, group_h) = (gc.width as f64, gc.height as f64);

        // 자식들을 개별 컨트롤로 복원
        let mut insert_idx = control_idx;
        for mut child in group_shape.children {
            // 자식이 그려진 자리의 권위는 렌더링 행렬(최상위 묶음 좌표계)이다. offset_x/y 와
            // 크기 필드는 저장 경로에 따라 행렬과 어긋날 수 있어(회전 행렬 보정 등) 쓰지 않는다.
            // 행렬이 원래 상자를 옮긴 실제 크기·중심으로 최상위 틀을 만든다. 최상위 도형은 틀
            // 중심에 현재 크기로 회전·대칭해 그리므로 같은 모습이 된다.
            {
                let frame = (child.common().width as f64, child.common().height as f64);
                let sheared = child.draws_outline() && child.shape_attr().is_sheared();
                let sa = child.shape_attr_mut();
                let positive = |v: u32, fallback: f64| if v > 0 { v as f64 } else { fallback };
                let ow = positive(sa.original_width, positive(sa.current_width, frame.0));
                let oh = positive(sa.original_height, positive(sa.current_height, frame.1));
                // 넘친 글이 늘이거나 크기를 바꿔 기울인 도형은 한컴 12.30처럼 그 행렬을 두고 외접 상자를 틀로 삼는다
                // (14000×7000을 30도 돌려 늘인 상자를 풀면 틀 15624×19166, 현재 크기 15635×9453).
                let (w, h) = if sheared {
                    sa.rendered_extent()
                } else {
                    (
                        ow * sa.render_sx.hypot(sa.render_c),
                        oh * sa.render_b.hypot(sa.render_sy),
                    )
                };
                let (w, h) = (w.round().max(1.0), h.round().max(1.0));
                let cx = sa.render_sx * ow / 2.0 + sa.render_b * oh / 2.0 + sa.render_tx;
                let cy = sa.render_c * ow / 2.0 + sa.render_sy * oh / 2.0 + sa.render_ty;
                let (lx, ly) = ((cx - w / 2.0).round(), (cy - h / 2.0).round());
                if sa.group_level > 0 {
                    sa.group_level -= 1;
                }
                sa.offset_x = 0;
                sa.offset_y = 0;
                sa.current_width = w as u32;
                sa.current_height = h as u32;
                sa.original_width = ow as u32;
                sa.original_height = oh as u32;
                sa.is_two_ctrl_id = true;
                // 최상위 개체의 회전·크기는 rotation_angle·current/original 로 표현한다.
                // 행렬을 비워야 저장 시 그 값들로 다시 만든다.
                if sheared {
                    let (scale, rotation) = turned_text_box::scale_and_rotation(
                        sa,
                        [sa.render_sx, sa.render_b, sa.render_c, sa.render_sy],
                    );
                    sa.current_width = (ow * scale[0]) as u32;
                    sa.current_height = (oh * scale[4]) as u32;
                    sa.rotation_center.x = (w / 2.0) as i32;
                    sa.rotation_center.y = (h / 2.0) as i32;
                    let at = (sa.render_tx - lx, sa.render_ty - ly);
                    Self::store_group_rendering(sa, at, scale, rotation);
                } else {
                    sa.raw_rendering = Vec::new();
                    sa.render_tx = 0.0;
                    sa.render_ty = 0.0;
                    sa.render_sx = 1.0;
                    sa.render_sy = 1.0;
                    sa.render_b = 0.0;
                    sa.render_c = 0.0;
                }

                // 묶음과 같은 기준·정렬에서 묶음 상자 안 (lx, ly) 에 오도록 오프셋을 정한다.
                // 가운데/오른쪽 정렬은 자식과 묶음의 크기 차이만큼 보정해야 같은 자리다.
                let c = child.common_mut();
                let (lx, ly, w, h) = (lx as i32, ly as i32, w, h);
                c.horizontal_offset =
                    match crate::renderer::object_alignment::page_horz_align(gc.horz_align) {
                        HorzAlign::Left | HorzAlign::Inside => group_x + lx,
                        HorzAlign::Center => group_x + lx + ((w - group_w) / 2.0).round() as i32,
                        HorzAlign::Right | HorzAlign::Outside => {
                            group_x - lx + (group_w - w).round() as i32
                        }
                    } as u32;
                c.vertical_offset = match gc.vert_align {
                    VertAlign::Top | VertAlign::Inside => group_y + ly,
                    VertAlign::Center => group_y + ly + ((h - group_h) / 2.0).round() as i32,
                    VertAlign::Bottom | VertAlign::Outside => {
                        group_y - ly + (group_h - h).round() as i32
                    }
                } as u32;
                c.width = w as u32;
                c.height = h as u32;
                c.vert_rel_to = gc.vert_rel_to;
                c.vert_align = gc.vert_align;
                c.horz_rel_to = gc.horz_rel_to;
                c.horz_align = gc.horz_align;
                c.text_wrap = gc.text_wrap;
                c.attr = gc.attr;
                c.treat_as_char = gc.treat_as_char;
            }
            if child.shape_attr().raw_rendering.is_empty() {
                group_geometry::refresh_top_level_frame(&mut child);
            }

            // 문단에 삽입
            // [#3214] controls 기준 인덱스를 ctrl_data_records 에 그대로 쓰기 전에 정렬한다.
            para.align_ctrl_data_records();
            // 그림 자식은 한컴처럼 그림 컨트롤로 되살린다. 도형 컨트롤에 담으면 그림 속성·쪽 개체
            // 목록이 그 그림을 찾지 못한다.
            let control = match child {
                ShapeObject::Picture(picture) => Control::Picture(picture),
                child => Control::Shape(Box::new(child)),
            };
            para.controls.insert(insert_idx, control);
            para.ctrl_data_records.insert(insert_idx, None);
            para.char_count += 8;
            para.control_mask |= 0x00000800;
            para.has_para_text = true;
            insert_idx += 1;
        }

        // 그룹 1개 → 자식 N개: 첫 자식이 묶음의 8유닛을 물려받고, 나머지 N-1 개는 도형·각주
        // 넣기와 같은 공용 시프트로 묶음 뒤에 갭을 낸다. char_offsets 만 밀면 글자 모양 경계·
        // 범위 태그·줄 시작이 옛 좌표에 남아 뒤 글의 서식이 앞으로 당겨진다.
        let children_count = insert_idx - control_idx;
        if children_count > 1 {
            let text_positions = para.control_edit_positions();
            let char_offset = text_positions
                .get(control_idx)
                .copied()
                .unwrap_or_else(|| para.text.chars().count());
            for _ in 1..children_count {
                para.shift_for_control_slot_insert(char_offset);
            }
        }

        // 묶음 하나가 자식 N개가 되면 뒤 컨트롤 번호가 N-1 만큼 밀린다. 누름틀 범위가 옛
        // 번호에 남으면 자식 도형을 가리켜, 누름틀이 조회와 저장에서 사라진다.
        let remap = |idx: usize| {
            if idx > control_idx {
                idx + children_count - 1
            } else {
                idx
            }
        };
        for range in &mut para.field_ranges {
            range.control_idx = remap(range.control_idx);
        }
        Self::remap_active_field_root_control(
            &mut self.active_field,
            section_idx,
            para_idx,
            |index| Some(remap(index)),
        );

        // 리플로우 + 페이지네이션
        self.document.sections[section_idx].raw_stream = None;
        self.refresh_object_numbers(Some(section_idx));
        self.recompose_section(section_idx);
        self.paginate_if_needed();
        // 되살린 자식에 붙은 연결선을 최상위 틀의 연결점으로 다시 잇는다.
        self.update_connectors_in_section(section_idx);

        self.event_log.push(DocumentEvent::PictureDeleted {
            section: section_idx,
            para: para_idx,
            ctrl: control_idx,
        });
        Ok("{\"ok\":true}".to_string())
    }

    // ─── 수식 속성 API ──────────────────────────────────
    pub(crate) fn footnote_shape_number_format_code(
        format: crate::model::footnote::NumberFormat,
    ) -> u8 {
        crate::model::footnote::FootnoteShape::number_format_attr_code(format) as u8
    }
    fn footnote_shape_number_format_from_str(
        value: &str,
        fallback: crate::model::footnote::NumberFormat,
    ) -> crate::model::footnote::NumberFormat {
        crate::model::footnote::FootnoteShape::number_format_from_name(value, fallback)
    }
    pub(crate) fn footnote_shape_number_format_name(
        format: crate::model::footnote::NumberFormat,
    ) -> &'static str {
        use crate::model::footnote::NumberFormat;
        match format {
            NumberFormat::Digit => "digit",
            NumberFormat::CircledDigit => "circledDigit",
            NumberFormat::UpperRoman => "upperRoman",
            NumberFormat::LowerRoman => "lowerRoman",
            NumberFormat::UpperAlpha => "upperAlpha",
            NumberFormat::LowerAlpha => "lowerAlpha",
            NumberFormat::CircledUpperAlpha => "circledUpperAlpha",
            NumberFormat::CircledLowerAlpha => "circledLowerAlpha",
            NumberFormat::HangulSyllable => "hangulSyllable",
            NumberFormat::CircledHangulSyllable => "circledHangulSyllable",
            NumberFormat::HangulJamo => "hangulJamo",
            NumberFormat::CircledHangulJamo => "circledHangulJamo",
            NumberFormat::HangulDigit => "hangulDigit",
            NumberFormat::HanjaDigit => "hanjaDigit",
            NumberFormat::CircledHanjaDigit => "circledHanjaDigit",
            NumberFormat::HanjaGapEul => "hanjaGapEul",
            NumberFormat::HanjaGapEulHanja => "hanjaGapEulHanja",
            NumberFormat::FourSymbol => "fourSymbol",
            NumberFormat::UserChar => "userChar",
        }
    }
    fn encode_footnote_shape_attr(shape: &crate::model::footnote::FootnoteShape) -> u32 {
        shape.encode_attr()
    }
    fn sync_endnote_control_with_shape(
        endnote: &mut crate::model::footnote::Endnote,
        number_format_code: u8,
        prefix_char: char,
        suffix_char: char,
        user_symbol: char,
    ) {
        use crate::model::control::{AutoNumberType, Control};

        endnote.before_decoration_letter = if prefix_char == '\0' {
            0
        } else {
            prefix_char as u16
        };
        endnote.after_decoration_letter = if suffix_char == '\0' {
            0
        } else {
            suffix_char as u16
        };
        endnote.number_shape = number_format_code as u32;

        for para in &mut endnote.paragraphs {
            for ctrl in &mut para.controls {
                if let Control::AutoNumber(auto_num) = ctrl {
                    if auto_num.number_type == AutoNumberType::Endnote {
                        auto_num.format = number_format_code;
                        auto_num.prefix_char = prefix_char;
                        auto_num.suffix_char = suffix_char;
                        auto_num.user_symbol = user_symbol;
                        auto_num.number = endnote.number;
                        auto_num.assigned_number = endnote.number;
                    }
                }
            }
        }
    }
    /// 문단들의 미주 번호 모양·장식 문자를 구역의 미주 모양과 맞춘다.
    /// 번호는 `refresh_endnote_numbers`가 매긴다.
    pub(crate) fn sync_paragraph_endnotes_with_shape(
        paragraphs: &mut [crate::model::paragraph::Paragraph],
        number_format_code: u8,
        prefix_char: char,
        suffix_char: char,
        user_symbol: char,
    ) {
        for para in paragraphs {
            for ctrl in &mut para.controls {
                match ctrl {
                    Control::Endnote(endnote) => {
                        Self::sync_endnote_control_with_shape(
                            endnote,
                            number_format_code,
                            prefix_char,
                            suffix_char,
                            user_symbol,
                        );
                    }
                    Control::Table(table) => {
                        for cell in &mut table.cells {
                            Self::sync_paragraph_endnotes_with_shape(
                                &mut cell.paragraphs,
                                number_format_code,
                                prefix_char,
                                suffix_char,
                                user_symbol,
                            );
                        }
                    }
                    Control::Shape(shape) => {
                        if let Some(text_box) =
                            shape.drawing_mut().and_then(|d| d.text_box.as_mut())
                        {
                            Self::sync_paragraph_endnotes_with_shape(
                                &mut text_box.paragraphs,
                                number_format_code,
                                prefix_char,
                                suffix_char,
                                user_symbol,
                            );
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    /// 문단들의 `kind` 주석(각주·미주)에 문서 순서대로 `counter` 다음 번호를 매긴다. 같은
    /// 종류의 "새 번호로 시작"은 다음 번호를 그 값으로 정한다. `assign`이 거짓인 각주의 "쪽마다
    /// 새로 시작" 구역은 번호를 두고 `counter`를 1로 둔다. 한/글 12.30은 그 뒤에 이어 세는 구역을
    /// 그 구역의 각주 수·쪽 배치와 상관없이 2부터 센다(1·2|1, 1·2|1·2, 1·2|1|1, 1|1·2 모두 2·3).
    /// 번호가 바뀐 주석이 있으면 true.
    fn number_paragraph_notes(
        paragraphs: &mut [Paragraph],
        kind: crate::model::control::AutoNumberType,
        counter: &mut u16,
        assign: bool,
    ) -> bool {
        let mut changed = false;
        for para in paragraphs {
            for ctrl in &mut para.controls {
                let (number, note_paragraphs) = match ctrl {
                    Control::NewNumber(new_number) if new_number.number_type == kind => {
                        *counter = new_number.number.saturating_sub(1);
                        continue;
                    }
                    Control::Footnote(note)
                        if kind == crate::model::control::AutoNumberType::Footnote =>
                    {
                        (&mut note.number, &mut note.paragraphs)
                    }
                    Control::Endnote(note)
                        if kind == crate::model::control::AutoNumberType::Endnote =>
                    {
                        (&mut note.number, &mut note.paragraphs)
                    }
                    Control::Table(table) => {
                        for cell in &mut table.cells {
                            changed |= Self::number_paragraph_notes(
                                &mut cell.paragraphs,
                                kind,
                                counter,
                                assign,
                            );
                        }
                        continue;
                    }
                    Control::Shape(shape) => {
                        if let Some(text_box) =
                            shape.drawing_mut().and_then(|d| d.text_box.as_mut())
                        {
                            changed |= Self::number_paragraph_notes(
                                &mut text_box.paragraphs,
                                kind,
                                counter,
                                assign,
                            );
                        }
                        continue;
                    }
                    _ => continue,
                };
                if !assign {
                    *counter = 1;
                    continue;
                }
                *counter = counter.saturating_add(1);
                changed |= Self::set_note_number(number, note_paragraphs, kind, *counter);
            }
        }
        changed
    }
    /// 주석 하나의 번호와 그 안 자동 번호만 `value`로 바꾼다. 번호 모양·장식 문자는 두며, 바뀌면 true.
    /// HWPX는 자동 번호에 저장된 값을 그대로 읽으므로, 주석 번호가 맞아도 자동 번호는 다를 수 있다.
    pub(super) fn set_note_number(
        number: &mut u16,
        note_paragraphs: &mut [Paragraph],
        kind: crate::model::control::AutoNumberType,
        value: u16,
    ) -> bool {
        let mut changed = *number != value;
        *number = value;
        for note_para in note_paragraphs {
            for note_ctrl in &mut note_para.controls {
                if let Control::AutoNumber(auto_num) = note_ctrl {
                    if auto_num.number_type == kind {
                        changed |= (auto_num.number, auto_num.assigned_number) != (value, value);
                        auto_num.number = value;
                        auto_num.assigned_number = value;
                    }
                }
            }
        }
        changed
    }
    /// 문서의 `kind` 주석 번호를 구역마다 주석 모양의 번호 매기기대로 다시 매기고, 번호가 바뀐
    /// 구역을 돌려준다. 한/글처럼 "앞 구역에 이어서"는 앞 구역의 번호를 잇고, "현재 구역부터 새로
    /// 시작"은 주석이 없는 구역이라도 그 구역의 시작 번호에서 다시 센다. 각주의 "쪽마다 새로
    /// 시작" 구역은 쪽 배정 뒤에 번호를 매기므로 여기서는 매기지 않는다. 번호가 바뀐 구역은 다시
    /// 조판하되, `edited` 구역은 호출자가 이어서 다시 조판하므로 건너뛴다.
    pub(crate) fn number_notes_by_section(
        &mut self,
        kind: crate::model::control::AutoNumberType,
        edited: Option<usize>,
    ) -> Vec<usize> {
        use crate::model::control::AutoNumberType;
        use crate::model::footnote::FootnoteNumbering;

        let start = match kind {
            AutoNumberType::Footnote => self.document.doc_properties.footnote_start_num,
            _ => self.document.doc_properties.endnote_start_num,
        };
        let mut counter = start.max(1) - 1;
        let mut changed = Vec::new();
        for index in 0..self.document.sections.len() {
            let section = &mut self.document.sections[index];
            let shape = match kind {
                AutoNumberType::Footnote => &section.section_def.footnote_shape,
                _ => &section.section_def.endnote_shape,
            };
            if shape.numbering != FootnoteNumbering::Continue {
                counter = shape.start_number.max(1) - 1;
            }
            let assign = kind != AutoNumberType::Footnote
                || shape.numbering != FootnoteNumbering::RestartPage;
            if Self::number_paragraph_notes(&mut section.paragraphs, kind, &mut counter, assign) {
                section.raw_stream = None;
                changed.push(index);
                if Some(index) != edited {
                    self.recompose_note_hosts(index, None);
                }
            }
        }
        changed
    }
    /// 문서의 미주 번호를 구역마다 미주 모양의 번호 매기기대로 다시 매긴다
    /// ([`Self::number_notes_by_section`]).
    pub(crate) fn refresh_endnote_numbers(&mut self, edited: usize) {
        use crate::model::footnote::FootnotePlacement;

        let changed = self
            .number_notes_by_section(crate::model::control::AutoNumberType::Endnote, Some(edited));
        if changed.iter().any(|&index| {
            matches!(
                self.document.sections[index]
                    .section_def
                    .endnote_shape
                    .placement,
                FootnotePlacement::EachColumn
            )
        }) {
            // 문서 끝 미주는 마지막 구역이 모아 그린다.
            self.mark_section_dirty(self.document.sections.len() - 1);
        }
    }
    /// HWP 직렬화가 읽는 문단 control stream의 구역 정의를 section 메타와 맞춘다.
    pub(crate) fn sync_section_def_controls_from_section(&mut self, section_idx: usize) {
        let Some(section) = self.document.sections.get_mut(section_idx) else {
            return;
        };
        let section_def = section.section_def.clone();
        for paragraph in &mut section.paragraphs {
            for control in &mut paragraph.controls {
                if let Control::SectionDef(control_section_def) = control {
                    **control_section_def = section_def.clone();
                }
            }
        }
    }

    /// 현재 구역의 미주 모양을 조회한다.
    pub fn get_endnote_shape_native(&self, section_idx: usize) -> Result<String, HwpError> {
        let section = self.document.sections.get(section_idx).ok_or_else(|| {
            HwpError::RenderError(format!("구역 인덱스 {} 범위 초과", section_idx))
        })?;
        let shape = &section.section_def.endnote_shape;
        let separator_enabled = shape.separator_length != 0
            || shape.separator_line_type != 0
            || shape.separator_line_width != 0;
        let separator_color =
            crate::document_core::helpers::clipboard_color_to_css(shape.separator_color);

        Ok(format!(
            concat!(
                "{{\"ok\":true,",
                "\"numberFormat\":\"{}\",",
                "\"userChar\":\"{}\",",
                "\"prefixChar\":\"{}\",",
                "\"suffixChar\":\"{}\",",
                "\"startNumber\":{},",
                "\"separatorEnabled\":{},",
                "\"separatorLength\":{},",
                "\"separatorMarginTop\":{},",
                "\"separatorMarginBottom\":{},",
                "\"noteSpacing\":{},",
                "\"separatorLineType\":{},",
                "\"separatorLineWidth\":{},",
                "\"separatorColor\":\"{}\",",
                "\"numberCodeSuperscript\":{},",
                "\"printInlineAfterText\":{},",
                "\"numbering\":\"{}\",",
                "\"placement\":\"{}\"",
                "}}"
            ),
            Self::footnote_shape_number_format_name(shape.number_format),
            Self::json_escape_note_char(shape.user_char),
            Self::json_escape_note_char(shape.prefix_char),
            Self::json_escape_note_char(shape.suffix_char),
            shape.start_number,
            if separator_enabled { "true" } else { "false" },
            shape.separator_length,
            shape.separator_above_margin_hu(),
            shape.separator_below_margin_hu(),
            shape.between_notes_margin_hu(),
            shape.separator_line_type,
            shape.separator_line_width,
            separator_color,
            if shape.number_code_superscript {
                "true"
            } else {
                "false"
            },
            if shape.print_inline_after_text {
                "true"
            } else {
                "false"
            },
            Self::footnote_numbering_name(shape.numbering),
            Self::footnote_placement_name(shape.placement),
        ))
    }
    /// 현재 구역의 미주 모양을 적용한다.
    pub fn apply_endnote_shape_native(
        &mut self,
        section_idx: usize,
        props_json: &str,
    ) -> Result<String, HwpError> {
        use crate::model::footnote::FootnotePlacement;

        let updates_document_end = {
            let section = self.document.sections.get_mut(section_idx).ok_or_else(|| {
                HwpError::RenderError(format!("구역 인덱스 {} 범위 초과", section_idx))
            })?;
            let shape = &mut section.section_def.endnote_shape;
            let was_document_end = matches!(shape.placement, FootnotePlacement::EachColumn);

            if let Some(v) = crate::document_core::helpers::json_str(props_json, "numberFormat") {
                shape.number_format =
                    Self::footnote_shape_number_format_from_str(&v, shape.number_format);
            }
            if let Some(v) = crate::document_core::helpers::json_str(props_json, "userChar") {
                shape.user_char = Self::first_char_or_nul(&v);
            }
            if let Some(v) = crate::document_core::helpers::json_str(props_json, "prefixChar") {
                shape.prefix_char = Self::first_char_or_nul(&v);
            }
            if let Some(v) = crate::document_core::helpers::json_str(props_json, "suffixChar") {
                shape.suffix_char = Self::first_char_or_nul(&v);
            }
            if let Some(v) = crate::document_core::helpers::json_u16(props_json, "startNumber") {
                shape.start_number = v.max(1);
                // 한/글은 시작 번호를 "현재 구역부터 새로 시작"에서만 쓴다. 번호 매기기 없이 시작
                // 번호만 주면 그 선택으로 본다(아래 numbering이 있으면 그것을 따른다).
                shape.numbering = crate::model::footnote::FootnoteNumbering::RestartSection;
            }
            if let Some(v) = Self::hwpunit16_from_json(props_json, "separatorLength") {
                shape.separator_length = i32::from(v.max(0));
            }
            if let Some(v) = Self::hwpunit16_from_json(props_json, "separatorMarginTop") {
                let above = v.max(0);
                // HWP5 저장본은 구분선 위 값을 fallback 슬롯에 보관하는 경우가 있어 함께 갱신한다.
                shape.separator_margin_top = above;
                shape.separator_margin_bottom = above;
            }
            if let Some(v) = Self::hwpunit16_from_json(props_json, "separatorMarginBottom") {
                shape.note_spacing = v.max(0);
            }
            if let Some(v) = Self::hwpunit16_from_json(props_json, "noteSpacing") {
                shape.raw_unknown = v.max(0) as u16;
            }
            if let Some(v) = crate::document_core::helpers::json_u8(props_json, "separatorLineType")
            {
                shape.separator_line_type = v;
            }
            if let Some(v) =
                crate::document_core::helpers::json_u8(props_json, "separatorLineWidth")
            {
                shape.separator_line_width = v;
            }
            if let Some(v) = crate::document_core::helpers::json_color(props_json, "separatorColor")
            {
                shape.separator_color = v;
            }
            if let Some(v) = crate::document_core::helpers::json_str(props_json, "numbering") {
                shape.numbering = Self::footnote_numbering_from_str(&v, shape.numbering);
            }
            if let Some(v) = crate::document_core::helpers::json_str(props_json, "placement") {
                shape.placement = Self::footnote_placement_from_str(&v, shape.placement);
            }
            if let Some(v) =
                crate::document_core::helpers::json_bool(props_json, "numberCodeSuperscript")
            {
                shape.number_code_superscript = v;
            }
            if let Some(v) =
                crate::document_core::helpers::json_bool(props_json, "printInlineAfterText")
            {
                shape.print_inline_after_text = v;
            }
            if let Some(false) =
                crate::document_core::helpers::json_bool(props_json, "separatorEnabled")
            {
                shape.separator_length = 0;
                shape.separator_line_type = 0;
                shape.separator_line_width = 0;
            }
            shape.attr = Self::encode_footnote_shape_attr(shape);
            let number_format_code = Self::footnote_shape_number_format_code(shape.number_format);
            let prefix_char = shape.prefix_char;
            let suffix_char = shape.suffix_char;
            let is_document_end = matches!(shape.placement, FootnotePlacement::EachColumn);
            let user_symbol = shape.user_char;
            Self::sync_paragraph_endnotes_with_shape(
                &mut section.paragraphs,
                number_format_code,
                prefix_char,
                suffix_char,
                user_symbol,
            );
            section.raw_stream = None;
            was_document_end || is_document_end
        };
        self.sync_section_def_controls_from_section(section_idx);
        self.refresh_endnote_numbers(section_idx);

        self.recompose_section(section_idx);
        if updates_document_end {
            let last_section = self.document.sections.len() - 1;
            if section_idx != last_section {
                // 전후 어느 배치가 문서 끝이면 마지막 구역의 미주 사본도 다시 만든다.
                self.mark_section_dirty(last_section);
            }
        }
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();

        Ok(crate::document_core::helpers::json_ok())
    }
}

/// 글상자 글 방향 이름. list_attr bit 0~2(1=영문 눕힘, 2=영문 세움)를 읽는다.
/// 그러데이션 색·위치·번짐 중심(`gradientColors`·`gradientPositions`·`gradientStepCenter`).
/// 색은 COLORREF 숫자다. 개체 모양 복사·새 그리기 속성이 그러데이션을 옮길 때 쓴다.
fn gradient_stops_json(g: &crate::model::style::GradientFill) -> String {
    format!(
        ",\"gradientColors\":{:?},\"gradientPositions\":{:?},\"gradientStepCenter\":{}",
        g.colors, g.positions, g.step_center
    )
}

fn apply_gradient_stops(fill: &mut crate::model::style::Fill, props_json: &str) {
    let Ok(v) = serde_json::from_str::<serde_json::Value>(props_json) else {
        return;
    };
    let list = |key: &str| -> Option<Vec<i64>> {
        v.get(key)?
            .as_array()?
            .iter()
            .map(serde_json::Value::as_i64)
            .collect()
    };
    let colors = list("gradientColors");
    let positions = list("gradientPositions");
    let center = v
        .get("gradientStepCenter")
        .and_then(serde_json::Value::as_u64);
    if colors.is_none() && positions.is_none() && center.is_none() {
        return;
    }
    let grad = fill.gradient.get_or_insert_with(Default::default);
    if let Some(colors) = colors {
        grad.colors = colors.into_iter().map(|c| c as u32).collect();
    }
    if let Some(positions) = positions {
        grad.positions = positions.into_iter().map(|p| p as i32).collect();
    }
    if let Some(center) = center {
        grad.step_center = center.min(100) as u8;
    }
}

fn textbox_direction_name(tb: &crate::model::shape::TextBox) -> &'static str {
    match tb.list_attr & 0x07 {
        0 => "Horizontal",
        1 => "Vertical",
        _ => "VerticalAll",
    }
}

/// `tbTextDirection`("Horizontal"|"Vertical"|"VerticalAll")을 적는다. HWP·HWPX 파서와 같이
/// bit 0~2는 영문 눕힘 1, 영문 세움 2다.
fn apply_textbox_direction(tb: &mut crate::model::shape::TextBox, props_json: &str) {
    let Some(v) = crate::document_core::helpers::json_str(props_json, "tbTextDirection") else {
        return;
    };
    let code = match v.as_str() {
        "Horizontal" => 0,
        "Vertical" => 1,
        "VerticalAll" => 2,
        _ => return,
    };
    tb.list_attr = (tb.list_attr & !0x07) | code;
}

/// 이 편집이 돌지 않은 도형을 돌리는가.
fn starts_turning(shape: &ShapeObject, props: &str) -> bool {
    crate::document_core::helpers::json_i32(props, "rotationAngle")
        .is_some_and(|angle| angle != 0 && shape.shape_attr().rotation_angle == 0)
}

/// 한컴 12.30은 넘친 글로 자란 글상자를 돌리면 자란 높이를 새 크기로 굳힌 뒤 돌린다
/// (14000×7000이 19166으로 자란 상자를 90도 돌리면 19166×14000).
fn bake_height(shape: &mut ShapeObject, grown: Option<u32>) {
    if let Some(height) = grown.filter(|&height| height > shape.common().height) {
        shape.common_mut().height = height;
        shape.shape_attr_mut().current_height = height;
    }
}

type TextFrame = (u32, Option<CellReflowMetrics>);

/// 안에 든 글상자마다의 글 방향과 줄 길이.
fn text_frames(shape: &ShapeObject) -> Vec<TextFrame> {
    (0..shape.textbox_shape_count())
        .map(|k| {
            (
                get_textbox_at(shape, k).map_or(0, |tb| tb.list_attr & 0x07),
                DocumentCore::text_box_metrics(shape, k),
            )
        })
        .collect()
}

/// 편집으로 글 방향이나 줄 길이가 바뀐 글상자 번호. 한/글 12.30은 이때 들어맞던 글도 다시 나눈다.
fn changed_text_frames(before: &[TextFrame], shape: &ShapeObject) -> Vec<usize> {
    let after = text_frames(shape);
    (0..after.len())
        .filter(|&k| before.get(k) != after.get(k))
        .collect()
}

/// 호로 바꾼 타원의 종류와 시작·끝 매개 각(도, 아래로 내려가는 y축에서 시계 방향 +).
fn ellipse_arc_json(ellipse: &crate::model::shape::EllipseShape) -> String {
    let Some(kind) = ellipse.arc_type() else {
        return ",\"ellipseArcType\":\"none\"".to_string();
    };
    let sa = &ellipse.drawing.shape_attr;
    let (start, end) = ellipse.arc_angles(sa.original_width, sa.original_height);
    let round = |r: f64| (r.to_degrees() * 100.0).round() / 100.0;
    format!(
        ",\"ellipseArcType\":\"{}\",\"ellipseArcStart\":{},\"ellipseArcEnd\":{}",
        ["arc", "pie", "chord"][usize::from(kind.min(2))],
        round(start),
        round(end)
    )
}

/// `ellipseArcType`("none"·"arc"·"pie"·"chord")과 `ellipseArcStart`·`ellipseArcEnd`(도)를 적용한다.
/// 각을 주지 않고 처음 호로 바꾸면 한컴처럼 위 점을 끝으로 둔 온전한 둘레에서 시작한다.
fn apply_ellipse_arc(ellipse: &mut crate::model::shape::EllipseShape, props_json: &str) {
    use crate::document_core::helpers::{json_f64, json_str};
    let kind = json_str(props_json, "ellipseArcType").map(|v| match v.as_str() {
        "arc" => Some(0),
        "pie" => Some(1),
        "chord" => Some(2),
        _ => None,
    });
    let start = json_f64(props_json, "ellipseArcStart");
    let end = json_f64(props_json, "ellipseArcEnd");
    if kind.is_none() && start.is_none() && end.is_none() {
        return;
    }
    let sa = &ellipse.drawing.shape_attr;
    let (ow, oh) = (sa.original_width, sa.original_height);
    let (old_start, old_end) = if ellipse.arc_type().is_some() {
        let (s, e) = ellipse.arc_angles(ow, oh);
        (s.to_degrees(), e.to_degrees())
    } else {
        (-90.0, -90.0)
    };
    if let Some(kind) = kind {
        ellipse.set_arc_type(kind);
    }
    if ellipse.arc_type().is_some() {
        ellipse.set_arc_angles(start.unwrap_or(old_start), end.unwrap_or(old_end), ow, oh);
    }
}

/// 도형 캡션 글 폭. 캡션이 없으면 None이다.
pub(crate) fn shape_caption_layout(shape: &ShapeObject) -> Option<super::common::CaptionLayout> {
    let common = shape.common();
    DocumentCore::shape_caption_ref(shape).map(|caption| {
        (
            caption.text_width(
                common.stored_dimensions(shape.shape_attr()).0,
                &common.margin,
            ),
            caption.line_wrap,
            common.numbering_type,
        )
    })
}

/// 속성 변경으로 도형 캡션 글 폭이 바뀌었으면(새 캡션 포함) 캡션 글을 새 폭으로 다시 줄 나눈다.
/// 한/글 개체 속성의 가로·세로 기울이기 각도 한계(도).
pub(crate) const MAX_SKEW_DEGREES: i32 = 89;

/// 저장 행렬의 회전을 먼저 풀고 각 축의 대칭을 풀어 기울이기 각도를 읽는다.
pub(crate) fn skew_degrees(sa: &crate::model::shape::ShapeComponentAttr) -> (f64, f64) {
    if sa.raw_rendering.is_empty() || (sa.rotation_angle.rem_euclid(360) != 0 && !sa.is_sheared()) {
        return (0.0, 0.0);
    }
    let ([sx, b, _, c, sy, _], _) = crate::model::shape::turned_text_box::scale_and_rotation(
        sa,
        [sa.render_sx, sa.render_b, sa.render_c, sa.render_sy],
    );
    if sx.abs() < 1e-9 || sy.abs() < 1e-9 {
        return (0.0, 0.0);
    }
    let degrees = |shear: f64| ((-shear).atan().to_degrees() * 100.0).round() / 100.0 + 0.0;
    (
        degrees(b * sx.signum() / sy.abs()),
        degrees(c * sy.signum() / sx.abs()),
    )
}

/// 다른 속성을 쓰기 전에 기울일 수 있는 개체인지, 각도가 범위 안인지 확인한다.
fn validated_skew(
    shape: &ShapeObject,
    props: &str,
) -> Result<(Option<i32>, Option<i32>), HwpError> {
    use crate::document_core::helpers::json_i32;

    let axes = (json_i32(props, "skewX"), json_i32(props, "skewY"));
    if axes == (None, None) {
        return Ok(axes);
    }
    let sa = shape.shape_attr();
    let old = skew_degrees(sa);
    let requested = (
        axes.0.map_or(old.0, f64::from),
        axes.1.map_or(old.1, f64::from),
    );
    if requested == (0.0, 0.0) && old == requested {
        return Ok(axes);
    }
    if !matches!(
        shape,
        ShapeObject::Rectangle(_)
            | ShapeObject::Ellipse(_)
            | ShapeObject::Arc(_)
            | ShapeObject::Polygon(_)
            | ShapeObject::Curve(_)
    ) {
        return Err(HwpError::refusal("이 개체는 기울일 수 없습니다"));
    }
    let limit = f64::from(MAX_SKEW_DEGREES);
    if requested.0.abs() > limit || requested.1.abs() > limit {
        return Err(HwpError::RenderError(format!(
            "기울이기는 -{MAX_SKEW_DEGREES}~{MAX_SKEW_DEGREES}도까지입니다"
        )));
    }
    Ok(axes)
}

/// `skewX`·`skewY`(도)를 한/글 12.30처럼 저장 행렬에 넣는다. 배율 행렬에 -tan 전단을 두고,
/// 이동 행렬과 개체 offset을 기울인 모양의 외접 상자 왼쪽 위로, 개체 크기를 외접 상자로 맞춘다.
/// 개체 위치(가로·세로 offset)는 그대로 둔다. 회전·대칭한 도형은 개체 축에서 기울인 뒤 제 방향으로 돌린다.
/// 조회 결과를 그대로 되먹인 같은 값(직선·묶음의 0 포함)은 아무것도 바꾸지 않는다.
fn apply_skew(shape: &mut ShapeObject, axes: (Option<i32>, Option<i32>)) {
    if axes == (None, None) {
        return;
    }
    let sa = shape.shape_attr();
    let (old_x, old_y) = skew_degrees(sa);
    let x = axes.0.map_or(old_x, f64::from);
    let y = axes.1.map_or(old_y, f64::from);
    if x == old_x && y == old_y {
        return;
    }
    let original = (f64::from(sa.original_width), f64::from(sa.original_height));
    let current = (
        f64::from(if sa.current_width > 0 {
            sa.current_width
        } else {
            sa.original_width
        }),
        f64::from(if sa.current_height > 0 {
            sa.current_height
        } else {
            sa.original_height
        }),
    );
    if original.0 <= 0.0 || original.1 <= 0.0 {
        return;
    }
    let (sx, sy) = (current.0 / original.0, current.1 / original.1);
    let (tan_x, tan_y) = (x.to_radians().tan(), y.to_radians().tan());
    // 원래 좌표 → 기울인 좌표: x' = sx·x − tanX·sy·y, y' = −tanY·sx·x + sy·y
    let (b, c) = (-tan_x * sy, -tan_y * sx);
    if sa.rotation_angle.rem_euclid(360) != 0 || sa.horz_flip || sa.vert_flip {
        let fx = if sa.horz_flip { -1.0 } else { 1.0 };
        let fy = if sa.vert_flip { -1.0 } else { 1.0 };
        let (sin, cos) = f64::from(sa.rotation_angle).to_radians().sin_cos();
        let (a, b, c, d) = (sx * fx, b * fx, c * fy, sy * fy);
        let matrix = [
            cos * a - sin * c,
            cos * b - sin * d,
            sin * a + cos * c,
            sin * b + cos * d,
        ];
        group_geometry::set_outline(shape, original, matrix, true);
        // 기울일 때는 회전 역행렬의 소수 오차로 로컬 치수가 한 단위씩 줄지 않게 한다.
        let sa = shape.shape_attr_mut();
        sa.current_width = current.0 as u32;
        sa.current_height = current.1 as u32;
        return;
    }
    let corners = [(0.0, 0.0), (original.0, 0.0), (0.0, original.1), original]
        .map(|(px, py)| (sx * px + b * py, c * px + sy * py));
    let min_x = corners.iter().map(|p| p.0).fold(f64::INFINITY, f64::min);
    let min_y = corners.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let max_x = corners
        .iter()
        .map(|p| p.0)
        .fold(f64::NEG_INFINITY, f64::max);
    let max_y = corners
        .iter()
        .map(|p| p.1)
        .fold(f64::NEG_INFINITY, f64::max);
    let (width, height) = ((max_x - min_x).round(), (max_y - min_y).round());
    let sa = shape.shape_attr_mut();
    sa.render_sx = sx;
    sa.render_b = b;
    sa.render_c = c;
    sa.render_sy = sy;
    sa.render_tx = -min_x;
    sa.render_ty = -min_y;
    sa.offset_x = (-min_x).round() as i32;
    sa.offset_y = (-min_y).round() as i32;
    sa.rotation_center = crate::model::Point {
        x: (width / 2.0) as i32,
        y: (height / 2.0) as i32,
    };
    sa.raw_rendering = crate::serializer::control::serialize_affine_rendering(sa);
    let common = shape.common_mut();
    common.width = width as u32;
    common.height = height as u32;
}

/// 캡션이 글자처럼 취급 도형의 줄이나 자리차지 도형의 띠에 더하는 (가로, 세로) 크기(HWPUNIT). 바뀌면
/// 그 줄을 다시 새긴다. 다른 배치의 캡션은 글을 밀지 않는다.
pub(crate) fn caption_room(shape: &ShapeObject) -> (i32, i32) {
    let common = shape.common();
    if common.treat_as_char || crate::renderer::float_placement::shape_takes_place(shape) {
        (
            crate::renderer::composer::inline_shape_width_hu(shape) - common.width as i32,
            crate::renderer::composer::with_vertical_caption_hu(shape, 0),
        )
    } else {
        (0, 0)
    }
}

pub(crate) fn reflow_shape_caption_if_width_changed(
    shape: &mut ShapeObject,
    before: Option<super::common::CaptionLayout>,
    styles: &crate::renderer::style_resolver::ResolvedStyleSet,
    dpi: f64,
    is_hwp3_variant: bool,
) {
    let after = shape_caption_layout(shape);
    if let (Some((width, _, _)), Some(caption)) = (
        after.filter(|_| after != before),
        DocumentCore::shape_caption_mut(shape).as_mut(),
    ) {
        super::super::text_editing::reflow_caption_to_width(
            caption,
            width,
            styles,
            dpi,
            is_hwp3_variant,
        );
    }
}

type ShapeRank = (i32, usize, usize);

#[derive(Debug, PartialEq, Eq)]
struct ShapeRankChange {
    paragraph: usize,
    control: usize,
    before: i32,
    after: i32,
}

/// Reuse existing rank values where possible. Equal ranks keep document order,
/// so reserve a gap only where the desired order reverses the two addresses.
fn plan_shape_ranks_at_limit(
    mut order: Vec<ShapeRank>,
    target: usize,
    destination: usize,
) -> Option<Vec<ShapeRankChange>> {
    let boundary_rank = order[destination].0;
    let moved = order.remove(target);
    order.insert(destination, moved);

    let strict_increase =
        |left: ShapeRank, right: ShapeRank| i64::from((left.1, left.2) > (right.1, right.2));
    let mut upper = vec![i64::from(i32::MAX); order.len()];
    for index in (0..order.len() - 1).rev() {
        upper[index] = upper[index + 1] - strict_increase(order[index], order[index + 1]);
    }

    let mut changes = Vec::new();
    let mut lower = i64::from(i32::MIN);
    for (index, &(before, paragraph, control)) in order.iter().enumerate() {
        if lower > upper[index] {
            return None;
        }
        let preferred = if index == destination {
            boundary_rank
        } else {
            before
        };
        let rank = i64::from(preferred).clamp(lower, upper[index]);
        let after = i32::try_from(rank).ok()?;
        if before != after {
            changes.push(ShapeRankChange {
                paragraph,
                control,
                before,
                after,
            });
        }
        if let Some(next) = order.get(index + 1) {
            lower = rank + strict_increase(order[index], *next);
        }
    }
    Some(changes)
}

#[cfg(test)]
mod resize_clamp_tests {
    use super::*;
    use crate::model::document::{Document, Section, SectionDef};
    use crate::model::page::PageDef;

    fn make_test_core() -> DocumentCore {
        let mut doc = Document::default();
        doc.sections.push(Section {
            section_def: SectionDef {
                page_def: PageDef {
                    width: 59528,
                    height: 84188,
                    margin_left: 8504,
                    margin_right: 8504,
                    margin_top: 5668,
                    margin_bottom: 4252,
                    margin_header: 4252,
                    margin_footer: 4252,
                    ..Default::default()
                },
                ..Default::default()
            },
            paragraphs: vec![Paragraph::default()],
            trailing_lists: None,
            raw_stream: None,
            raw_provenance: None,
        });
        let mut core = DocumentCore::new_empty();
        // set_document이 composed/styles/pagination 벡터를 일관되게 초기화한다.
        core.set_document(doc);
        core
    }

    fn create_rectangle(core: &mut DocumentCore) -> (usize, usize) {
        let res = core
            .create_shape_control_native(
                0,
                0,
                0,
                9000,
                6750,
                0,
                0,
                false,
                "InFrontOfText",
                "rectangle",
                false,
                false,
                &[],
            )
            .expect("create rectangle");
        let para_idx = res
            .split("\"paraIdx\":")
            .nth(1)
            .and_then(|s| s.split(',').next())
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        let ctrl_idx = res
            .split("\"controlIdx\":")
            .nth(1)
            .and_then(|s| s.split(|c: char| !c.is_ascii_digit()).next())
            .and_then(|s| s.parse::<usize>().ok())
            .unwrap_or(0);
        (para_idx, ctrl_idx)
    }

    fn shape_common<'a>(
        core: &'a DocumentCore,
        para: usize,
        ctrl: usize,
    ) -> &'a crate::model::shape::CommonObjAttr {
        let c = &core.document.sections[0].paragraphs[para].controls[ctrl];
        match c {
            Control::Shape(s) => s.common(),
            _ => panic!("expected shape"),
        }
    }

    /// 회전한 도형의 너비는 회전 외접 틀이다. 틀 너비를 바꾸면 한/글 12.30처럼 외곽을 쪽 가로로만 늘이고,
    /// 현재 크기는 늘인 크기 행렬의 대각 성분이다.
    #[test]
    fn rotated_frame_width_stretches_the_outline() {
        let mut core = make_test_core();
        let (p, c) = create_rectangle(&mut core);
        core.set_shape_properties_native(0, p, c, r#"{"rotationAngle":30}"#)
            .expect("rotate");
        let frame = shape_common(&core, p, c).width;
        // 9000×6750을 30도 돌린 외접 상자의 너비
        assert_eq!(frame, 11169);
        core.set_shape_properties_native(0, p, c, &format!(r#"{{"width":{}}}"#, frame + 283))
            .expect("resize");
        let Control::Shape(s) = &core.document.sections[0].paragraphs[p].controls[c] else {
            panic!("expected shape");
        };
        assert_eq!(s.common().width, frame + 283);
        assert_eq!(s.shape_attr().current_width, 9171);
        assert_eq!(s.shape_attr().current_height, 6792);
    }

    /// 위치만 옮기면 개체 틀 기준인 저장 행렬을 지우지 않는다. 크기를 바꾸면 비운다.
    #[test]
    fn move_keeps_stored_rendering_matrix() {
        let mut core = make_test_core();
        let (p, c) = create_rectangle(&mut core);
        let stored = |core: &DocumentCore| {
            let Control::Shape(s) = &core.document.sections[0].paragraphs[p].controls[c] else {
                panic!("expected shape");
            };
            let sa = s.shape_attr();
            (sa.raw_rendering.clone(), sa.render_b, sa.render_tx)
        };
        if let Control::Shape(s) = &mut core.document.sections[0].paragraphs[p].controls[c] {
            let sa = s.shape_attr_mut();
            // 기울이지 않은 이동 행렬. 기울인 도형의 크기 편집은 행렬을 배율로 합성한다(shape_skew).
            sa.raw_rendering = vec![1, 2, 3];
            sa.render_tx = 4500.0;
        }
        core.set_shape_properties_native(0, p, c, r#"{"horzOffset":1500,"vertOffset":750}"#)
            .expect("move");
        assert_eq!(shape_common(&core, p, c).horizontal_offset, 1500);
        assert_eq!(stored(&core), (vec![1, 2, 3], 0.0, 4500.0));
        core.set_shape_properties_native(0, p, c, r#"{"width":12000}"#)
            .expect("resize");
        assert_eq!(stored(&core), (Vec::new(), 0.0, 0.0));
    }

    /// 리사이즈 핸들을 반대편 너머로 잡아끌 때 studio가 width=0 을 보내도
    /// 도형 공통 크기는 MIN_SHAPE_SIZE 이상을 유지해야 한다.
    #[test]
    fn resize_to_zero_width_clamps_to_min() {
        let mut core = make_test_core();
        let (para, ctrl) = create_rectangle(&mut core);

        core.set_shape_properties_native(0, para, ctrl, r#"{"width":0,"height":0}"#)
            .expect("resize to 0");

        let common = shape_common(&core, para, ctrl);
        assert!(
            common.width >= MIN_SHAPE_SIZE,
            "width clamped: {}",
            common.width
        );
        assert!(
            common.height >= MIN_SHAPE_SIZE,
            "height clamped: {}",
            common.height
        );
    }

    /// Rectangle은 common.width/height 를 기반으로 x_coords/y_coords 를 재계산한다.
    /// 0으로 내려가면 [0,0,0,0]이 되어 화면에서 사라졌던 버그 방어.
    #[test]
    fn rectangle_coords_nonzero_after_shrink_to_zero() {
        let mut core = make_test_core();
        let (para, ctrl) = create_rectangle(&mut core);

        core.set_shape_properties_native(0, para, ctrl, r#"{"width":0,"height":0}"#)
            .expect("resize to 0");

        let ctrl_ref = &core.document.sections[0].paragraphs[para].controls[ctrl];
        if let Control::Shape(shape) = ctrl_ref {
            if let ShapeObject::Rectangle(rect) = shape.as_ref() {
                assert_ne!(rect.x_coords, [0, 0, 0, 0], "Rectangle x_coords collapsed");
                assert_ne!(rect.y_coords, [0, 0, 0, 0], "Rectangle y_coords collapsed");
            } else {
                panic!("expected Rectangle variant");
            }
        }
    }

    /// 반복된 0-resize 후에도 원상 복구 가능한 양의 크기로 리사이즈할 수 있어야 한다.
    /// (사용자 보고 시나리오: 핸들 여러 번 클릭 → 도형 소실 → 되돌리기 불가)
    #[test]
    fn repeated_zero_resize_does_not_corrupt_state() {
        let mut core = make_test_core();
        let (para, ctrl) = create_rectangle(&mut core);

        for _ in 0..5 {
            core.set_shape_properties_native(0, para, ctrl, r#"{"width":0,"height":0}"#)
                .expect("repeated resize");
        }
        core.set_shape_properties_native(0, para, ctrl, r#"{"width":12000,"height":8000}"#)
            .expect("restore");

        let common = shape_common(&core, para, ctrl);
        assert_eq!(common.width, 12000);
        assert_eq!(common.height, 8000);
    }

    /// group_shapes_native 는 그룹으로 묶이는 컨트롤보다 앞서 문단에 남아있는 텍스트의
    /// char_offsets 를 건드리면 안 된다. 삽입 지점(safe_offset) 이전 항목은 그대로 두고
    /// 그 이후만 +8 시프트해야 한다(create_shape_control_native 와 동일 규약, shape.rs:1519).
    /// 회귀 전에는 para.char_offsets 전체를 무조건 +8 해서, 그룹 대상보다 앞에 있는
    /// 텍스트/컨트롤의 오프셋까지 밀렸다.
    #[test]
    fn group_shapes_only_shifts_char_offsets_after_insertion_point() {
        let mut core = make_test_core();
        {
            // 문단에 실제 텍스트 "A"를 미리 채워 char_offsets=[0] 상태를 만든다.
            let para = &mut core.document.sections[0].paragraphs[0];
            para.text = "A".to_string();
            para.char_offsets = vec![0];
            para.char_count = 1;
        }

        // 텍스트 뒤(char_offset=1)에 사각형 3개를 순서대로 삽입한다.
        let mut ctrl_indices = Vec::new();
        for _ in 0..3 {
            let res = core
                .create_shape_control_native(
                    0,
                    0,
                    1,
                    900,
                    900,
                    0,
                    0,
                    false,
                    "InFrontOfText",
                    "rectangle",
                    false,
                    false,
                    &[],
                )
                .expect("create rectangle");
            let ctrl_idx = res
                .split("\"controlIdx\":")
                .nth(1)
                .and_then(|s| s.split(|c: char| !c.is_ascii_digit()).next())
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap();
            ctrl_indices.push(ctrl_idx);
        }
        assert_eq!(
            core.document.sections[0].paragraphs[0].char_offsets,
            vec![0],
            "사전 조건: 삽입 후에도 'A' 오프셋은 0 이어야 한다"
        );

        // 뒤의 두 도형만 묶는다 — 첫 도형은 문단에 그대로 남아 있다.
        core.group_shapes_native(0, &[(0, ctrl_indices[1]), (0, ctrl_indices[2])])
            .expect("group shapes");

        assert_eq!(
            core.document.sections[0].paragraphs[0].char_offsets,
            vec![0],
            "그룹 묶기가 삽입 지점 이전 텍스트(char 'A')의 char_offsets 를 밀면 안 된다"
        );
    }

    /// [Issue #2912] ungroup_shape_native 는 언그룹 지점 이전 char_offsets 를 건드리면 안
    /// 된다. group_shapes_native(#2905/#2910) 와 반대 방향(1개 → N개)의 연산이지만 동일한
    /// 규약을 지켜야 한다: 삽입/시프트 지점(find_control_text_positions 기준) 이전 항목은
    /// 그대로 두고 그 이후만 시프트한다.
    ///
    /// 회귀 전에는 para.char_offsets 전체에 무조건 net_delta 를 더해서, 언그룹 대상보다
    /// 앞서 문단에 남아있는 텍스트("A")의 char_offsets 항목까지 밀렸다.
    #[test]
    fn ungroup_shape_only_shifts_char_offsets_after_insertion_point() {
        let mut core = make_test_core();
        {
            // 문단에 실제 텍스트 "A"를 미리 채워 char_offsets=[0] 상태를 만든다.
            let para = &mut core.document.sections[0].paragraphs[0];
            para.text = "A".to_string();
            para.char_offsets = vec![0];
            para.char_count = 1;
        }

        // 텍스트 뒤(char_offset=1)에 사각형 3개를 순서대로 삽입한다.
        let mut ctrl_indices = Vec::new();
        for _ in 0..3 {
            let res = core
                .create_shape_control_native(
                    0,
                    0,
                    1,
                    900,
                    900,
                    0,
                    0,
                    false,
                    "InFrontOfText",
                    "rectangle",
                    false,
                    false,
                    &[],
                )
                .expect("create rectangle");
            let ctrl_idx = res
                .split("\"controlIdx\":")
                .nth(1)
                .and_then(|s| s.split(|c: char| !c.is_ascii_digit()).next())
                .and_then(|s| s.parse::<usize>().ok())
                .unwrap();
            ctrl_indices.push(ctrl_idx);
        }
        assert_eq!(
            core.document.sections[0].paragraphs[0].char_offsets,
            vec![0],
            "사전 조건: 사각형 삽입 후에도 'A' 오프셋은 0 이어야 한다"
        );

        // 뒤의 두 도형을 GroupShape 로 직접 감싸 넣는다 (group_shapes_native 는 별도 결함
        // #2905 계열이 있어 이 테스트의 관심사인 ungroup_shape_native 만 독립적으로
        // 검증하기 위해 그룹 생성은 우회한다). ctrl_indices[1], [2] 는 char_offsets
        // 배열 길이(1) 를 넘어서는 위치에 있으므로 그룹으로 합쳐도 char_offsets 는
        // 여전히 [0] 이어야 한다 — 이는 group_shapes_native 가 올바르게 구현되었을 때와
        // 동일한 사전 조건이다.
        let group_ctrl_idx;
        {
            use crate::model::control::Control;
            use crate::model::shape::{GroupShape, ShapeObject};
            let para = &mut core.document.sections[0].paragraphs[0];
            let removed_third = para.controls.remove(ctrl_indices[2]);
            para.ctrl_data_records.remove(ctrl_indices[2]);
            let removed_second = para.controls.remove(ctrl_indices[1]);
            para.ctrl_data_records.remove(ctrl_indices[1]);
            let shape_of = |c: Control| -> ShapeObject {
                match c {
                    Control::Shape(s) => *s,
                    _ => panic!("expected shape control"),
                }
            };
            let child_a = shape_of(removed_second);
            let child_b = shape_of(removed_third);
            let group = GroupShape {
                common: child_a.common().clone(),
                shape_attr: child_a.shape_attr().clone(),
                children: vec![child_a, child_b],
                caption: None,
                preserved_children: Vec::new(),
            };
            group_ctrl_idx = ctrl_indices[1];
            para.controls.insert(
                group_ctrl_idx,
                Control::Shape(Box::new(ShapeObject::Group(group))),
            );
            para.ctrl_data_records.insert(group_ctrl_idx, None);
        }
        assert_eq!(
            core.document.sections[0].paragraphs[0].char_offsets,
            vec![0],
            "사전 조건: 그룹 삽입 후에도 'A' 오프셋은 0 이어야 한다"
        );

        // 방금 만든 그룹을 다시 풀어낸다 (1개 → 2개, net_delta = 8).
        core.ungroup_shape_native(0, 0, group_ctrl_idx)
            .expect("ungroup shapes");

        assert_eq!(
            core.document.sections[0].paragraphs[0].char_offsets,
            vec![0],
            "언그룹이 삽입 지점 이전 텍스트(char 'A')의 char_offsets 를 밀면 안 된다"
        );
    }
}

#[cfg(test)]
mod char_shape_inherit_tests {
    use super::*;
    use crate::model::control::Control;
    use crate::model::paragraph::CharShapeRef;

    /// 혼합 글자모양 문단: 텍스트 20자, 글자 인덱스 0~9 는 34, 10~ 는 37.
    /// 커서 offset 10 의 글자모양(37)은 첫 엔트리(34)와 다르다.
    fn core_with_mixed_shape_paragraph() -> DocumentCore {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "0123456789abcdefghij")
            .unwrap();
        let para = &mut core.document.sections[0].paragraphs[0];
        // 컨트롤(SectionDef 등)이 UTF-16 앞자리를 차지하므로 경계는 char_offsets 로 계산.
        let boundary = para.char_offsets[10];
        para.char_shapes = vec![
            CharShapeRef {
                start_pos: 0,
                char_shape_id: 34,
            },
            CharShapeRef {
                start_pos: boundary,
                char_shape_id: 37,
            },
        ];
        core
    }

    /// [index-axis 회귀] 도형 삽입이 char_offsets(텍스트축, 길이=글자수)에 controls축 인덱스로
    /// 원소를 끼워넣어 char_offsets.len() 이 text.chars().count() 와 어긋나던 결함.
    #[test]
    fn create_shape_preserves_char_offsets_length_invariant() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "AB").unwrap();
        core.create_shape_control_native(
            0,
            0,
            1,
            9000,
            6750,
            0,
            0,
            false,
            "InFrontOfText",
            "textbox",
            false,
            false,
            &[],
        )
        .unwrap();
        let para = &core.document.sections[0].paragraphs[0];
        assert_eq!(
            para.char_offsets.len(),
            para.text.chars().count(),
            "도형 삽입 후 char_offsets 길이가 텍스트 글자 수와 일치해야 함(컨트롤은 갭으로 표현)"
        );
    }

    #[test]
    fn create_textbox_inherits_char_shape_at_cursor_offset() {
        let mut core = core_with_mixed_shape_paragraph();
        core.create_shape_control_native(
            0,
            0,
            10,
            9000,
            6750,
            0,
            0,
            false,
            "InFrontOfText",
            "textbox",
            false,
            false,
            &[],
        )
        .unwrap();

        let tb_para = core.document.sections[0]
            .paragraphs
            .iter()
            .find_map(|p| {
                p.controls.iter().find_map(|c| match c {
                    Control::Shape(s) => crate::document_core::helpers::get_textbox_from_shape(s)
                        .map(|tb| &tb.paragraphs[0]),
                    _ => None,
                })
            })
            .expect("글상자 내부 문단");
        assert_eq!(
            tb_para.char_shapes.first().map(|cs| cs.char_shape_id),
            Some(37),
            "글상자 내부 문단이 커서 offset 글자모양(37)이 아닌 값을 상속"
        );
    }
}
