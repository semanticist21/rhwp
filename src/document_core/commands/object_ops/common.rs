//! 공통 개체 속성/헬퍼 + 새 번호 (object_ops 분할, #1904).

use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::control::{AutoNumber, AutoNumberType, Control};
use crate::model::paragraph::Paragraph;
use crate::model::shape::{
    Caption, CommonObjAttr, ObjectNumberingType, ShapeComponentAttr, ShapeObject, SizeCriterion,
    TextWrap,
};

/// 크기·회전 계산에는 외접 상자의 실측 길이를 쓰고 저장할 때만 본래 기준의 1만분율로 돌린다.
pub(super) struct ObjectFrame {
    declared: (u32, u32),
    extent: (u32, u32),
}

impl ObjectFrame {
    pub(super) fn read(c: &CommonObjAttr, attr: &ShapeComponentAttr, props: &str) -> Self {
        let (w, h) = c.stored_dimensions(attr);
        // 속성 조회 결과를 그대로 돌려주는 편집기는 길이가 아니라 원래 선언값을 준다.
        let axis = |raw, length, name, ratio| {
            if crate::document_core::helpers::json_u32(props, name) == Some(raw)
                && crate::document_core::helpers::json_u32(props, ratio).is_none()
            {
                raw
            } else {
                length
            }
        };
        Self {
            declared: (c.width, c.height),
            extent: (
                axis(c.width, w, "width", "widthRatio"),
                axis(c.height, h, "height", "heightRatio"),
            ),
        }
    }

    pub(super) fn apply(&self, c: &mut CommonObjAttr) {
        (c.width, c.height) = self.extent;
    }

    pub(super) fn store(self, c: &mut CommonObjAttr, width: Option<u32>, height: Option<u32>) {
        let axis = |new, ratio: Option<u32>, old, raw, criterion| {
            if criterion == SizeCriterion::Absolute {
                new
            } else if let Some(ratio) = ratio {
                ratio
            } else if new == old || old == 0 {
                raw
            } else {
                (f64::from(raw) * f64::from(new) / f64::from(old))
                    .round()
                    .max(1.0) as u32
            }
        };
        c.width = axis(
            c.width,
            width,
            self.extent.0,
            self.declared.0,
            c.width_criterion,
        );
        c.height = axis(
            c.height,
            height,
            self.extent.1,
            self.declared.1,
            c.height_criterion,
        );
    }
}

pub(super) type CaptionLayout = (u32, u8, ObjectNumberingType);

fn caption_label(kind: ObjectNumberingType) -> Option<(&'static str, AutoNumberType)> {
    match kind {
        ObjectNumberingType::Picture => Some(("그림 ", AutoNumberType::Picture)),
        ObjectNumberingType::Table => Some(("표 ", AutoNumberType::Table)),
        ObjectNumberingType::Equation => Some(("수식 ", AutoNumberType::Equation)),
        ObjectNumberingType::None => None,
    }
}

/// 한컴 12.30은 ‘없음’이면 빈 캡션을, 나머지는 개체의 번호 종류에 맞는 자동 번호를 넣는다.
pub(super) fn new_caption_paragraph(kind: ObjectNumberingType, suffix_char: char) -> Paragraph {
    let Some((prefix, number_type)) = caption_label(kind) else {
        return Paragraph::new_empty();
    };
    Paragraph::new_auto_number_caption(
        prefix,
        AutoNumber {
            number_type,
            suffix_char,
            ..Default::default()
        },
    )
}

/// 번호 종류를 바꾸면 한컴이 넣는 첫 자동 번호와 그 접두어만 따라 바꾼다.
/// 직접 고친 접두어, 설명 글과 그 뒤의 다른 조판 부호는 지운 뒤 새로 만들지 않는다.
pub(super) fn sync_caption_number(
    caption: Option<&mut Caption>,
    old: ObjectNumberingType,
    new: ObjectNumberingType,
) {
    if old == new {
        return;
    }
    let Some(p) = caption.and_then(|c| c.paragraphs.first_mut()) else {
        return;
    };
    let label = caption_label(new);
    if let Some((before, kind)) = caption_label(old) {
        if !matches!(p.controls.first(), Some(Control::AutoNumber(n)) if n.number_type == kind) {
            return;
        }
        let len = before.chars().count();
        let generated = p.text.starts_with(before)
            && p.control_edit_positions().first() == Some(&len)
            && p.text.chars().nth(len) == Some(' ');
        if let Some((after, ty)) = label {
            if generated {
                p.delete_text_at(0, len);
                p.insert_text_at(0, after);
            }
            if let Some(Control::AutoNumber(n)) = p.controls.first_mut() {
                n.number_type = ty;
            }
        } else if generated {
            let space = usize::from(p.text.chars().nth(len + 1) == Some(' '));
            p.delete_text_at_removing_owned_controls(0, len + 1 + space);
        }
    } else if let Some((prefix, ty)) = label {
        if p.controls
            .iter()
            .any(|c| matches!(c, Control::AutoNumber(_)))
        {
            return;
        }
        p.insert_text_at(0, &format!("{prefix} "));
        crate::document_core::queries::hwpctrl_sets::insert_auto_number_in_para(
            p,
            prefix.chars().count(),
            ty,
        );
        p.control_mask |= 1 << 0x12;
    }
}

/// [#6740] 변환 파생 상태(`raw_rendering`)의 무효화 판정용 지문.
///
/// 직렬화기는 `raw_rendering` 이 비어 있을 때만 변환 행렬을 새로 만든다
/// (`serializer/control.rs` 의 rendering 블록). 그러므로 setter 가 값 변화 없이
/// raw 를 비우면 한컴 원본 행렬이 rhwp 재생성본으로 바뀌고, 속성 bag 에는 원본
/// 바이트가 없으므로 되돌릴 길이 없다(#5890 이중 장부 비용).
///
/// #6355 가 그림에서 도입한 판정과 같은 형태다 — 실제로 변환이 바뀐 뒤에만 비운다.
pub(crate) fn shape_transform_fingerprint(
    common: &crate::model::shape::CommonObjAttr,
    attr: &crate::model::shape::ShapeComponentAttr,
) -> (u32, u32, u32, u32, u32, u32, i16, bool, bool) {
    (
        common.width,
        common.height,
        common.horizontal_offset,
        common.vertical_offset,
        attr.current_width,
        attr.current_height,
        attr.rotation_angle,
        attr.horz_flip,
        attr.vert_flip,
    )
}

/// 회전한 개체의 틀 크기는 회전 외접 상자다. 틀 크기를 바꾸면 회전 전 로컬 크기를
/// 같은 비율로 바꾸고, 회전하지 않은 개체는 틀 크기가 곧 로컬 크기다.
pub(crate) fn rotated_local_size(
    old_frame: u32,
    old_local: u32,
    new_frame: u32,
    angle: i16,
) -> u32 {
    if angle.rem_euclid(360) != 0 && old_frame > 0 && old_local > 0 {
        ((f64::from(old_local) * f64::from(new_frame) / f64::from(old_frame)).round()).max(1.0)
            as u32
    } else {
        new_frame
    }
}

/// 위치를 뺀 크기·회전·대칭이 바뀌었는가. 위치 이동은 개체 틀 기준인 저장 행렬을 바꾸지 않는다.
pub(crate) fn shape_geometry_changed(
    before: (u32, u32, u32, u32, u32, u32, i16, bool, bool),
    shape: &ShapeObject,
) -> bool {
    let after = shape_transform_fingerprint(shape.common(), shape.shape_attr());
    let geometry =
        |f: (u32, u32, u32, u32, u32, u32, i16, bool, bool)| (f.0, f.1, f.4, f.5, f.6, f.7, f.8);
    geometry(before) != geometry(after)
}

/// 다각형의 실제 편집 변환을 저장 행렬에 합성한다.
/// 위치만 옮기거나 같은 속성을 재적용할 때는 원본 행렬을 보존한다.
fn compose_affine(a: [f64; 6], b: [f64; 6]) -> [f64; 6] {
    [
        a[0] * b[0] + a[1] * b[3],
        a[0] * b[1] + a[1] * b[4],
        a[0] * b[2] + a[1] * b[5] + a[2],
        a[3] * b[0] + a[4] * b[3],
        a[3] * b[1] + a[4] * b[4],
        a[3] * b[2] + a[4] * b[5] + a[5],
    ]
}

pub(crate) fn update_changed_polygon_geometry(
    shape: &mut ShapeObject,
    before: (u32, u32, u32, u32, u32, u32, i16, bool, bool),
) {
    if !shape_geometry_changed(before, shape) {
        return;
    }
    let current_frame =
        super::shape::group_geometry::frame_matrix(shape.common(), shape.shape_attr());
    let old_frame = super::shape::group_geometry::frame_matrix(
        &crate::model::shape::CommonObjAttr {
            width: before.0,
            height: before.1,
            ..Default::default()
        },
        &crate::model::shape::ShapeComponentAttr {
            original_width: shape.shape_attr().original_width,
            original_height: shape.shape_attr().original_height,
            current_width: before.4,
            current_height: before.5,
            rotation_angle: before.6,
            horz_flip: before.7,
            vert_flip: before.8,
            ..Default::default()
        },
    );
    let ShapeObject::Polygon(poly) = shape else {
        return;
    };
    let sa = &mut poly.drawing.shape_attr;
    let determinant = old_frame[0] * old_frame[4] - old_frame[1] * old_frame[3];
    if determinant == 0.0 || !determinant.is_finite() || poly.points.is_empty() {
        sa.raw_rendering.clear();
        return;
    }
    let inverse = [
        old_frame[4] / determinant,
        -old_frame[1] / determinant,
        (old_frame[1] * old_frame[5] - old_frame[4] * old_frame[2]) / determinant,
        -old_frame[3] / determinant,
        old_frame[0] / determinant,
        (old_frame[3] * old_frame[2] - old_frame[0] * old_frame[5]) / determinant,
    ];
    let source = if sa.has_saved_affine_geometry() {
        [
            sa.render_sx,
            sa.render_b,
            sa.render_tx,
            sa.render_c,
            sa.render_sy,
            sa.render_ty,
        ]
    } else {
        old_frame
    };
    // 원본 저장 행렬과 이상적인 배치 프레임 사이의 잔여 변환을 한 번 보존한다.
    // 매번 현재 frame에 합성하므로 회전 외곽 크기를 로컬 배율로 다시 쓰지 않고,
    // 여러 편집과 역연산도 직전 계산의 오차를 누적하지 않는다.
    let reference =
        poly.affine_edit_reference
            .get_or_insert(crate::model::shape::PolygonAffineEditReference {
                width: before.4,
                height: before.5,
                rotation: before.6,
                horz_flip: before.7,
                vert_flip: before.8,
                matrix: compose_affine(inverse, source),
            });
    let m = compose_affine(current_frame, reference.matrix);
    sa.render_sx = m[0];
    sa.render_b = m[1];
    sa.render_tx = m[2];
    sa.render_c = m[3];
    sa.render_sy = m[4];
    sa.render_ty = m[5];
    sa.raw_rendering = crate::serializer::control::serialize_affine_rendering(sa);
}

impl DocumentCore {
    /// 인라인 개체 편집 뒤 실제 줄과 후속 문단의 저장 흐름을 함께 갱신한다.
    pub(crate) fn reflow_body_inline_object_change(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        stored_end_before: Option<i32>,
    ) {
        self.reflow_paragraph(section_idx, para_idx);
        self.finish_body_inline_object_reflow(section_idx, para_idx, stored_end_before);
    }

    /// 이미 구성한 줄 결과를 후속 본문 원점에 반영한다. 같은 문단을 다시 조판하지 않는다.
    pub(crate) fn finish_body_inline_object_reflow(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        stored_end_before: Option<i32>,
    ) {
        let hwp3_layout = self.document.layout_profile().hwp3_layout();
        crate::renderer::composer::recalculate_section_vpos(
            &mut self.document.sections[section_idx].paragraphs,
            para_idx,
            None,
            stored_end_before,
            &self.styles,
            self.dpi,
            hwp3_layout,
        );
    }

    const COMMON_OBJ_ATTR_KNOWN_MASK: u32 = 0x01
        | (0x03 << 3)
        | (0x07 << 5)
        | (0x03 << 8)
        | (0x07 << 10)
        | (1 << 13)
        | (1 << 14)
        | (0x07 << 15)
        | (0x03 << 18)
        | (1 << 20)
        | (0x07 << 21)
        | (0x03 << 24)
        | crate::model::shape::ObjectNumberingType::HWP5_ATTR_MASK
        | (1 << 28);
    pub(crate) fn sync_common_obj_attr_known_bits(c: &mut crate::model::shape::CommonObjAttr) {
        // [#4400] pack_common_attr_bits 는 serializer 소유로 이동했다.
        let packed = crate::serializer::control::pack_common_attr_bits(c);
        c.attr = (c.attr & !Self::COMMON_OBJ_ATTR_KNOWN_MASK)
            | (packed & Self::COMMON_OBJ_ATTR_KNOWN_MASK);
    }
    /// 글 없이 글자 자리를 차지하지 않는 조판 부호(구역·단 정의, 머리말·꼬리말, 쪽 번호 위치·감추기,
    /// 새 번호, 숨은 설명, 책갈피 등)만 든 빈 줄인가. 한컴처럼 그 줄에 표를 넣으면 부호와 같은 문단에 둔다.
    pub(crate) fn is_structure_only_empty_paragraph(para: &Paragraph) -> bool {
        para.text.is_empty()
            && !para.controls.is_empty()
            && para.controls.iter().all(|ctrl| {
                matches!(
                    ctrl,
                    Control::SectionDef(_)
                        | Control::ColumnDef(_)
                        | Control::Header(_)
                        | Control::Footer(_)
                        | Control::PageNumberPos(_)
                        | Control::PageHide(_)
                        | Control::PageNumCtrl(_)
                        | Control::NewNumber(_)
                        | Control::HiddenComment(_)
                        | Control::Bookmark(_)
                        | Control::IndexMark(_)
                )
            })
    }
    /// 본문 컨트롤 배열의 변경을 활성 누름틀의 같은 소유 주소에 반영한다.
    /// 셀 안의 필드는 맨 앞 경로가 본문 소유자이고, 나머지 경로와 필드 번호는 그대로다.
    pub(crate) fn remap_active_field_root_control(
        active_field: &mut Option<crate::document_core::ActiveFieldInfo>,
        section_idx: usize,
        para_idx: usize,
        remap: impl FnOnce(usize) -> Option<usize>,
    ) {
        Self::remap_active_field_control(active_field, section_idx, para_idx, &[], remap);
    }

    pub(crate) fn remap_active_field_control(
        active_field: &mut Option<crate::document_core::ActiveFieldInfo>,
        section_idx: usize,
        para_idx: usize,
        parent_path: &[(usize, usize, usize)],
        remap: impl FnOnce(usize) -> Option<usize>,
    ) {
        let Some(active) = active_field.as_mut() else {
            return;
        };
        if active.section_idx != section_idx || active.para_idx != para_idx {
            return;
        }
        let path = active.cell_path.as_deref_mut().unwrap_or_default();
        if !path.starts_with(parent_path) {
            return;
        }
        let owner = match path.get_mut(parent_path.len()) {
            Some((control_idx, _, _)) => control_idx,
            None => &mut active.control_idx,
        };
        if let Some(updated) = remap(*owner) {
            *owner = updated;
        } else {
            *active_field = None;
        }
    }

    /// 본문 컨트롤 삽입 뒤 같은 문단의 본문 또는 셀 활성 주소를 민다.
    pub(crate) fn shift_active_field_for_control_insert(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
    ) {
        Self::remap_active_field_root_control(
            &mut self.active_field,
            section_idx,
            para_idx,
            |index| {
                Some(if index >= control_idx {
                    index + 1
                } else {
                    index
                })
            },
        );
    }
    /// 컨트롤 삭제 후 문단의 line_segs를 재계산한다.
    ///
    /// `removed`는 방금 `remove_control`로 뺀 컨트롤이다. 줄을 차지하던 개체(글자처럼 취급,
    /// 어울림·자리 차지)를 지웠으면 남은 글과 개체로 줄을 다시 나누고, 줄을 차지하지 않던 개체는
    /// 저장 줄을 그대로 둔다.
    pub(crate) fn reflow_paragraph_line_segs_after_control_delete(
        para: &mut Paragraph,
        removed: &Control,
        styles: &crate::renderer::style_resolver::ResolvedStyleSet,
        dpi: f64,
    ) {
        fn common(ctrl: &Control) -> Option<&crate::model::shape::CommonObjAttr> {
            match ctrl {
                Control::Picture(pic) => Some(&pic.common),
                Control::Shape(shape) => Some(shape.common()),
                Control::Equation(eq) => Some(&eq.common),
                _ => None,
            }
        }
        // 한컴 12.30처럼 글 앞으로·글 뒤로 띄운 개체는 줄 높이도 줄 나눔도 차지하지 않는다.
        // `remove_control`이 그 8유닛 자리를 줄 시작까지 당겼으므로 저장 줄이 곧 지금 줄이다.
        // 넣을 때(`create_shape_control_native`) 줄을 다시 짜지 않는 것과 같다.
        if common(removed).is_some_and(|c| {
            !c.treat_as_char
                && matches!(c.text_wrap, TextWrap::InFrontOfText | TextWrap::BehindText)
        }) {
            return;
        }
        // [#4149] 컨트롤 삭제는 char_offsets −8 시프트로 compose 입력을 바꾼다 —
        // 빈 문단 분기도 포함해 단일줄 과밀 memo 를 무효화한다. 삽입 쌍둥이
        // `shift_for_inline_control_insert` 와 대칭 (셀 그림/도형/수식/각주 삭제
        // 가족이 전부 이 함수로 수렴).
        para.invalidate_layout_inputs();
        // 글자처럼 취급한 개체는 줄 나눔이 그 높이를 잰다. 어울림·자리 차지 개체는 줄 높이가 아니라
        // 조판이 줄을 비켜 놓으므로, 남은 개체 높이를 첫 줄 높이로 쓰지 않는다.
        let inline_object_remains = para
            .controls
            .iter()
            .filter_map(common)
            .any(|c| c.treat_as_char);
        if para.text.is_empty() && !inline_object_remains {
            // 글도 높이를 차지하는 컨트롤도 없음 → 기본 텍스트 높이의 한 줄로 다시 둔다.
            // 글 없는 문단의 줄 나눔은 0에서 시작하는 한 줄뿐이라 이 줄이 곧 새 줄 구성이다.
            // 위 무효화 표지만 남기면 저장기가 이 문단을 줄 없이 써서, 한/글이 쓰는 빈 문단
            // (PARA_TEXT 없이 줄 하나)과 달라진다.
            if let Some(mut ls) = para.line_segs.first().cloned() {
                ls.text_start = 0;
                ls.line_height = 1000;
                ls.text_height = 1000;
                ls.baseline_distance = 850;
                ls.line_spacing = 600;
                para.replace_line_segs(vec![ls]);
            }
        } else {
            // 텍스트가 있으면 reflow_line_segs로 재계산.
            //
            // 이 자리의 상자는 문단이 이미 들고 있던 상자다 — 컨트롤 하나를 지운
            // 것뿐이므로 원점도 폭도 종전 기록이 권위다. 스냅은 하지 않는다:
            // 저장값이 이미 한컴이 확정한 값이고, 여기서 다시 격자에 맞추면
            // 원본 기록을 우리 격자로 덮어쓴다.
            let stored = para.line_segs.first();
            let column_start = stored.map(|s| s.column_start).unwrap_or(0);
            let seg_width = stored.map(|s| s.segment_width).unwrap_or(0);
            crate::renderer::composer::reflow_line_segs(
                para,
                crate::renderer::composer::ParagraphBox::content(
                    column_start..column_start.saturating_add(seg_width),
                ),
                styles,
                dpi,
            );
        }
    }
    /// CommonObjAttr → JSON 문자열 (Shape/Picture 공용 속성)
    pub(crate) fn common_obj_attr_to_json(c: &crate::model::shape::CommonObjAttr) -> String {
        let vert_rel = match c.vert_rel_to {
            crate::model::shape::VertRelTo::Paper => "Paper",
            crate::model::shape::VertRelTo::Page => "Page",
            crate::model::shape::VertRelTo::Para => "Para",
        };
        let vert_align = match c.vert_align {
            crate::model::shape::VertAlign::Top => "Top",
            crate::model::shape::VertAlign::Center => "Center",
            crate::model::shape::VertAlign::Bottom => "Bottom",
            crate::model::shape::VertAlign::Inside => "Inside",
            crate::model::shape::VertAlign::Outside => "Outside",
        };
        let horz_rel = match c.horz_rel_to {
            crate::model::shape::HorzRelTo::Paper => "Paper",
            crate::model::shape::HorzRelTo::Page => "Page",
            crate::model::shape::HorzRelTo::Column => "Column",
            crate::model::shape::HorzRelTo::Para => "Para",
        };
        let horz_align = match c.horz_align {
            crate::model::shape::HorzAlign::Left => "Left",
            crate::model::shape::HorzAlign::Center => "Center",
            crate::model::shape::HorzAlign::Right => "Right",
            crate::model::shape::HorzAlign::Inside => "Inside",
            crate::model::shape::HorzAlign::Outside => "Outside",
        };

        let desc_escaped = crate::document_core::helpers::json_escape(&c.description);
        // 개체 속성 창의 바깥 여백은 HWP가 더해 둔 그림자 몫을 뺀 값이다(한/글 12.30).
        let margin = c.margin;
        format!(
            "\"width\":{}{},\"height\":{},\"treatAsChar\":{},\
             \"vertRelTo\":\"{}\",\"vertAlign\":\"{}\",\
             \"horzRelTo\":\"{}\",\"horzAlign\":\"{}\",\
             \"vertOffset\":{},\"horzOffset\":{},\
             \"textWrap\":\"{}\"{},\"restrictInPage\":{},\"allowOverlap\":{},\"sizeProtect\":{},\
             \"zOrder\":{},\"instanceId\":{},\
             \"outerMarginLeft\":{},\"outerMarginTop\":{},\
             \"outerMarginRight\":{},\"outerMarginBottom\":{},\
             \"description\":\"{}\",\"dropCapStyle\":\"{}\"",
            c.width,
            Self::layout_fields(c),
            c.height,
            c.treat_as_char,
            vert_rel,
            vert_align,
            horz_rel,
            horz_align,
            c.vertical_offset,
            c.horizontal_offset,
            Self::wrap_name(c.text_wrap),
            Self::previous_wrap_field(c),
            c.flow_with_text,
            c.allow_overlap,
            c.size_protect,
            c.z_order,
            c.instance_id,
            margin.left,
            margin.top,
            margin.right,
            margin.bottom,
            desc_escaped,
            crate::serializer::hwpx::shape::drop_cap_style_str(c.drop_cap_style),
        )
    }
    pub(in crate::document_core::commands) fn wrap_name(wrap: TextWrap) -> &'static str {
        match wrap {
            TextWrap::Square => "Square",
            TextWrap::Tight => "Tight",
            TextWrap::Through => "Through",
            TextWrap::TopAndBottom => "TopAndBottom",
            TextWrap::BehindText => "BehindText",
            TextWrap::InFrontOfText => "InFrontOfText",
        }
    }

    /// 고정 크기가 아닌 축의 길이는 기준 길이의 1만분율이다.
    pub(super) fn layout_fields(c: &crate::model::shape::CommonObjAttr) -> String {
        use crate::model::shape::SizeCriterion;
        let mut fields = format!(
            r#","textFlow":"{:?}","keepWithAnchor":{},"numberingType":"{:?}""#,
            c.text_flow,
            c.prevent_page_break != 0,
            c.numbering_type
        );
        for (key, criterion) in [
            ("widthRelTo", c.width_criterion),
            ("heightRelTo", c.height_criterion),
        ] {
            if criterion != SizeCriterion::Absolute {
                fields.push_str(&format!(r#","{key}":"{criterion:?}""#));
            }
        }
        fields
    }

    pub(super) fn apply_layout_fields(
        c: &mut crate::model::shape::CommonObjAttr,
        width: Option<&str>,
        height: Option<&str>,
        flow: Option<&str>,
        hold: Option<bool>,
        numbering: Option<&str>,
    ) {
        use crate::model::shape::{ObjectNumberingType, SizeCriterion, TextFlow};
        c.width_criterion = match width {
            Some("Paper") => SizeCriterion::Paper,
            Some("Page") => SizeCriterion::Page,
            Some("Column") => SizeCriterion::Column,
            Some("Para") => SizeCriterion::Para,
            Some("Absolute") => SizeCriterion::Absolute,
            _ => c.width_criterion,
        };
        c.height_criterion = match height {
            Some("Paper") => SizeCriterion::Paper,
            Some("Page") => SizeCriterion::Page,
            Some("Absolute") => SizeCriterion::Absolute,
            _ => c.height_criterion,
        };
        c.text_flow = match flow {
            Some("BothSides") => TextFlow::BothSides,
            Some("LeftOnly") => TextFlow::LeftOnly,
            Some("RightOnly") => TextFlow::RightOnly,
            Some("LargestOnly") => TextFlow::LargestOnly,
            _ => c.text_flow,
        };
        if let Some(value) = hold {
            if value != (c.prevent_page_break != 0) {
                c.prevent_page_break = i32::from(value);
            }
        }
        if let Some(value) = numbering {
            c.numbering_type = match value {
                "None" => ObjectNumberingType::None,
                "Picture" => ObjectNumberingType::Picture,
                "Table" => ObjectNumberingType::Table,
                "Equation" => ObjectNumberingType::Equation,
                _ => c.numbering_type,
            };
            c.attr =
                (c.attr & !ObjectNumberingType::HWP5_ATTR_MASK) | c.numbering_type.hwp5_attr_bits();
        }
    }

    pub(super) fn previous_wrap_field(c: &crate::model::shape::CommonObjAttr) -> String {
        match c.wrap_before_inline {
            Some(previous) if c.treat_as_char => {
                format!(r#","wrapBeforeInline":"{}""#, Self::wrap_name(previous))
            }
            _ => String::new(),
        }
    }

    pub(super) fn apply_wrap_fields(
        c: &mut crate::model::shape::CommonObjAttr,
        inline: Option<bool>,
        wrap: Option<&str>,
    ) {
        if let Some(inline) = inline {
            // 속성 창은 배치와 글자처럼 취급을 함께 보낸다. 독립 그림 크기 변경 중
            // 줄을 다시 재려고 글자처럼 취급만 잠시 끄고 켤 때는 기억한 배치를 지킨다.
            if inline != c.treat_as_char && wrap.is_some() {
                c.wrap_before_inline = inline.then_some(c.text_wrap);
            }
            c.treat_as_char = inline;
            c.attr = (c.attr & !1) | u32::from(inline);
        }
        c.text_wrap = match wrap {
            Some("Square") => TextWrap::Square,
            Some("Tight") => TextWrap::Tight,
            Some("Through") => TextWrap::Through,
            Some("TopAndBottom") => TextWrap::TopAndBottom,
            Some("BehindText") => TextWrap::BehindText,
            Some("InFrontOfText") => TextWrap::InFrontOfText,
            _ => c.text_wrap,
        };
    }

    /// JSON → CommonObjAttr 필드 업데이트 (Shape/Picture 공용)
    pub(crate) fn apply_common_obj_attr_from_json(
        c: &mut crate::model::shape::CommonObjAttr,
        props_json: &str,
    ) {
        use crate::document_core::helpers::{json_bool, json_i16, json_str, json_u32};

        // [#6806] 퇴화값 0 만 최소 크기로 올린다. Undo 는 저장된 0 복원을 명시할 수 있다.
        let restore_stored_zero = json_bool(props_json, "restoreStoredZero") == Some(true);
        if let Some(w) = json_u32(props_json, "width") {
            let width = super::clamp_degenerate_size(w, c.width, restore_stored_zero);
            // 종이·쪽·단·문단에 따른 너비(1만분율)에 새 길이를 주면 고정 값이 된다.
            if width != c.width {
                c.width_criterion = crate::model::shape::SizeCriterion::Absolute;
            }
            c.width = width;
        }
        if let Some(h) = json_u32(props_json, "height") {
            let height = super::clamp_degenerate_size(h, c.height, restore_stored_zero);
            if height != c.height {
                c.height_criterion = crate::model::shape::SizeCriterion::Absolute;
            }
            c.height = height;
        }
        Self::apply_layout_fields(
            c,
            json_str(props_json, "widthRelTo").as_deref(),
            json_str(props_json, "heightRelTo").as_deref(),
            json_str(props_json, "textFlow").as_deref(),
            json_bool(props_json, "keepWithAnchor"),
            json_str(props_json, "numberingType").as_deref(),
        );
        Self::apply_wrap_fields(
            c,
            json_bool(props_json, "treatAsChar"),
            json_str(props_json, "textWrap").as_deref(),
        );
        if let Some(v) = json_str(props_json, "vertRelTo") {
            c.vert_rel_to = match v.as_str() {
                "Paper" => crate::model::shape::VertRelTo::Paper,
                "Page" => crate::model::shape::VertRelTo::Page,
                "Para" => crate::model::shape::VertRelTo::Para,
                _ => c.vert_rel_to,
            };
        }
        if let Some(v) = json_str(props_json, "horzRelTo") {
            c.horz_rel_to = match v.as_str() {
                "Paper" => crate::model::shape::HorzRelTo::Paper,
                "Page" => crate::model::shape::HorzRelTo::Page,
                "Column" => crate::model::shape::HorzRelTo::Column,
                "Para" => crate::model::shape::HorzRelTo::Para,
                _ => c.horz_rel_to,
            };
        }
        if let Some(v) = json_str(props_json, "vertAlign") {
            c.vert_align = match v.as_str() {
                "Top" => crate::model::shape::VertAlign::Top,
                "Center" => crate::model::shape::VertAlign::Center,
                "Bottom" => crate::model::shape::VertAlign::Bottom,
                _ => c.vert_align,
            };
        }
        if let Some(v) = json_str(props_json, "horzAlign") {
            c.horz_align = match v.as_str() {
                "Left" => crate::model::shape::HorzAlign::Left,
                "Center" => crate::model::shape::HorzAlign::Center,
                "Right" => crate::model::shape::HorzAlign::Right,
                // 한/글 가로 정렬 안쪽·바깥쪽(맞쪽이 아니면 왼쪽·오른쪽과 같다)
                "Inside" => crate::model::shape::HorzAlign::Inside,
                "Outside" => crate::model::shape::HorzAlign::Outside,
                _ => c.horz_align,
            };
        }
        // 문단 첫 글자 장식 방식(한/글이 장식 글자를 담는 글상자에 둔다).
        if let Some(v) = json_str(props_json, "dropCapStyle") {
            c.drop_cap_style = match v.as_str() {
                "None" => crate::model::shape::DropCapStyle::None,
                "DoubleLine" => crate::model::shape::DropCapStyle::DoubleLine,
                "TripleLine" => crate::model::shape::DropCapStyle::TripleLine,
                "Margin" => crate::model::shape::DropCapStyle::Margin,
                _ => c.drop_cap_style,
            };
            // 한글이 만든 장식 글상자는 잠그고 오른쪽에만 문단을 흘린다.
            if matches!(v.as_str(), "DoubleLine" | "TripleLine" | "Margin") {
                c.set_locked(true);
                c.text_flow = crate::model::shape::TextFlow::RightOnly;
            }
        }

        // [#6806] 「쪽 영역 안으로 제한」과 「서로 겹침 허용」은 독립이다 — 한컴은 둘을 동시에 켜서
        // 저장한다(corpus 그림 70·도형 12·표 39건). 종전의 "제한이면 겹침 해제" 결합은 파싱 경로에는
        // 없고 setter 에만 있어, 같은 봉지를 되먹이는 것만으로 겹침 허용이 꺼졌다.
        if let Some(v) = json_bool(props_json, "restrictInPage") {
            c.flow_with_text = v;
            if v {
                c.attr |= 1 << 13;
            } else {
                c.attr &= !(1 << 13);
            }
        }
        if let Some(v) = json_bool(props_json, "allowOverlap") {
            c.allow_overlap = v;
            if v {
                c.attr |= 1 << 14;
            } else {
                c.attr &= !(1 << 14);
            }
        }
        if let Some(v) = json_bool(props_json, "sizeProtect") {
            c.size_protect = v;
            if v {
                c.attr |= 1 << 20;
            } else {
                c.attr &= !(1 << 20);
            }
        }
        if let Some(v) = json_u32(props_json, "vertOffset") {
            c.vertical_offset = v;
        }
        if let Some(v) = json_u32(props_json, "horzOffset") {
            c.horizontal_offset = v;
        }
        if let Some(v) = json_str(props_json, "description") {
            c.description = v;
        }
        if let Some(v) = json_i16(props_json, "outerMarginLeft") {
            c.margin.left = v;
        }
        if let Some(v) = json_i16(props_json, "outerMarginTop") {
            c.margin.top = v;
        }
        if let Some(v) = json_i16(props_json, "outerMarginRight") {
            c.margin.right = v;
        }
        if let Some(v) = json_i16(props_json, "outerMarginBottom") {
            c.margin.bottom = v;
        }
        Self::sync_common_obj_attr_known_bits(c);
    }
    /// 직선 끝점 이동: 글로벌 좌표(HWPUNIT)로 시작/끝점을 직접 설정
    pub fn move_line_endpoint_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
        start_x: i32,
        start_y: i32,
        end_x: i32,
        end_y: i32,
    ) -> Result<String, HwpError> {
        let section = self
            .document
            .sections
            .get_mut(section_idx)
            .ok_or_else(|| HwpError::RenderError("구역 범위 초과".to_string()))?;
        let para = section
            .paragraphs
            .get_mut(para_idx)
            .ok_or_else(|| HwpError::RenderError("문단 범위 초과".to_string()))?;
        let ctrl = para
            .controls
            .get_mut(control_idx)
            .ok_or_else(|| HwpError::RenderError("컨트롤 범위 초과".to_string()))?;
        Self::set_line_endpoints(ctrl, start_x, start_y, end_x, end_y)?;

        section.raw_stream = None;
        self.recompose_cell_host(section_idx, para_idx);
        self.paginate_if_needed();
        self.update_connectors_in_section(section_idx);

        Ok("{\"ok\":true}".to_string())
    }
    /// 직선의 시작/끝점을 글로벌 HWPUNIT 좌표로 정한다(위치·크기·저장 끝점을 함께 맞춘다).
    fn set_line_endpoints(
        ctrl: &mut Control,
        start_x: i32,
        start_y: i32,
        end_x: i32,
        end_y: i32,
    ) -> Result<(), HwpError> {
        let line = match ctrl {
            Control::Shape(ref mut s) => match s.as_mut() {
                ShapeObject::Line(ref mut l) => l,
                _ => return Err(HwpError::RenderError("직선이 아닙니다".to_string())),
            },
            _ => return Err(HwpError::RenderError("Shape이 아닙니다".to_string())),
        };
        let sa = &line.drawing.shape_attr;
        if sa.rotation_angle.rem_euclid(360) != 0 || sa.horz_flip || sa.vert_flip {
            let point = |x: i32, y: i32| (f64::from(x), f64::from(y));
            super::shape::group_geometry::move_turned_line_endpoints(
                line,
                point(start_x, start_y),
                point(end_x, end_y),
            );
            return Ok(());
        }

        let min_x = start_x.min(end_x);
        let min_y = start_y.min(end_y);
        let w = (start_x - end_x).abs().max(1);
        let h = (start_y - end_y).abs().max(0);

        line.common.horizontal_offset = min_x as u32;
        line.common.vertical_offset = min_y as u32;
        line.common.width = w as u32;
        line.common.height = h.max(1) as u32;
        // 방향 플래그가 있는 선은 저장 끝점이 논리 시작이다(HWP5 표 92, 렌더러와 같은 계약).
        let start = crate::model::Point {
            x: start_x - min_x,
            y: start_y - min_y,
        };
        let end = crate::model::Point {
            x: end_x - min_x,
            y: end_y - min_y,
        };
        (line.start, line.end) = if line.started_right_or_bottom {
            (end, start)
        } else {
            (start, end)
        };

        line.drawing.shape_attr.current_width = w as u32;
        line.drawing.shape_attr.original_width = w as u32;
        line.drawing.shape_attr.current_height = h.max(1) as u32;
        line.drawing.shape_attr.original_height = h.max(1) as u32;
        line.drawing.shape_attr.rotation_center.x = w / 2;
        line.drawing.shape_attr.rotation_center.y = h / 2;
        line.drawing.shape_attr.raw_rendering = Vec::new();
        Ok(())
    }

    /// 직선 끝점 이동의 경로 변형: 표 셀·글상자·머리말/꼬리말 안 직선(`cell_path_json` 경로 문단의 컨트롤)을 옮긴다.
    #[allow(clippy::too_many_arguments)]
    pub fn move_line_endpoint_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        cell_path_json: &str,
        control_idx: usize,
        start_x: i32,
        start_y: i32,
        end_x: i32,
        end_y: i32,
    ) -> Result<String, HwpError> {
        let path = Self::parse_cell_path_json(cell_path_json)?;
        self.touch_master_root(section_idx, parent_para_idx, &path)?;
        {
            let section = self
                .document
                .sections
                .get_mut(section_idx)
                .ok_or_else(|| HwpError::RenderError("구역 범위 초과".to_string()))?;
            let para = Self::resolve_cell_paragraph_mut(section, parent_para_idx, &path)?;
            let ctrl = para
                .controls
                .get_mut(control_idx)
                .ok_or_else(|| HwpError::RenderError("컨트롤 범위 초과".to_string()))?;
            Self::set_line_endpoints(ctrl, start_x, start_y, end_x, end_y)?;
            section.raw_stream = None;
        }
        self.finish_loaded_source_cache_after_object_edit(section_idx);
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();
        self.update_connectors_in_section(section_idx);
        Ok("{\"ok\":true}".to_string())
    }
    /// 꺾인·곡선 연결선의 가운데 선(안쪽 제어점 둘)을 그 축으로 옮긴다(HWPUNIT 거리).
    ///
    /// 한/글처럼 끝점·크기·위치는 그대로 두고, 축이 x면 `dx`만, y면 `dy`만 쓴다.
    /// 가운데 점은 끝점 상자 밖으로도 옮길 수 있다.
    pub fn move_connector_midpoint_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        control_idx: usize,
        dx: i32,
        dy: i32,
    ) -> Result<String, HwpError> {
        let section = self
            .document
            .sections
            .get_mut(section_idx)
            .ok_or_else(|| HwpError::RenderError("구역 범위 초과".to_string()))?;
        let ctrl = section
            .paragraphs
            .get_mut(para_idx)
            .and_then(|para| para.controls.get_mut(control_idx))
            .ok_or_else(|| HwpError::RenderError("컨트롤 범위 초과".to_string()))?;
        Self::shift_connector_midpoint(ctrl, dx, dy)?;
        section.raw_stream = None;
        self.recompose_cell_host(section_idx, para_idx);
        self.paginate_if_needed();
        Ok("{\"ok\":true}".to_string())
    }

    /// 가운데 점 이동의 경로 변형: 표 셀·글상자·머리말/꼬리말 안 연결선(`cell_path_json` 경로 문단의 컨트롤).
    pub fn move_connector_midpoint_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        cell_path_json: &str,
        control_idx: usize,
        dx: i32,
        dy: i32,
    ) -> Result<String, HwpError> {
        let path = Self::parse_cell_path_json(cell_path_json)?;
        self.touch_master_root(section_idx, parent_para_idx, &path)?;
        {
            let section = self
                .document
                .sections
                .get_mut(section_idx)
                .ok_or_else(|| HwpError::RenderError("구역 범위 초과".to_string()))?;
            let para = Self::resolve_cell_paragraph_mut(section, parent_para_idx, &path)?;
            let ctrl = para
                .controls
                .get_mut(control_idx)
                .ok_or_else(|| HwpError::RenderError("컨트롤 범위 초과".to_string()))?;
            Self::shift_connector_midpoint(ctrl, dx, dy)?;
            section.raw_stream = None;
        }
        self.finish_loaded_source_cache_after_object_edit(section_idx);
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();
        Ok("{\"ok\":true}".to_string())
    }

    fn shift_connector_midpoint(ctrl: &mut Control, dx: i32, dy: i32) -> Result<(), HwpError> {
        let conn = match ctrl {
            Control::Shape(shape) => match shape.as_mut() {
                ShapeObject::Line(line) => line.connector.as_mut(),
                _ => None,
            },
            _ => None,
        }
        .ok_or_else(|| HwpError::RenderError("연결선이 아닙니다".to_string()))?;
        let axis = conn
            .midpoint_axis()
            .ok_or_else(|| HwpError::refusal("가운데 점을 옮길 수 없는 연결선입니다"))?;
        for point in &mut conn.control_points[1..3] {
            if axis == 'x' {
                point.x = point.x.saturating_add(dx);
            } else {
                point.y = point.y.saturating_add(dy);
            }
        }
        Ok(())
    }

    pub(crate) fn first_char_or_nul(value: &str) -> char {
        value.chars().next().unwrap_or('\0')
    }
    pub(crate) fn hwpunit16_from_json(json: &str, key: &str) -> Option<i16> {
        crate::document_core::helpers::json_i32(json, key)
            .map(|v| v.clamp(i16::MIN as i32, i16::MAX as i32) as i16)
    }
}

impl crate::document_core::DocumentCore {
    /// 쪽 번호를 새로 시작하는 새 번호 지정을 넣는다.
    pub fn insert_new_number_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        char_offset: usize,
        start_num: u16,
    ) -> Result<String, crate::error::HwpError> {
        self.insert_new_number_of_kind_native(
            section_idx,
            para_idx,
            char_offset,
            start_num,
            crate::model::control::AutoNumberType::Page,
        )
    }

    /// `number_type` 번호를 그 자리부터 `start_num`으로 다시 세는 새 번호 지정을 넣는다.
    /// 한컴 12.30 새 번호로 시작의 번호 종류(쪽·각주·미주·그림·표·수식)다.
    /// 같은 글자 자리의 개체 뒤에 넣는다.
    pub fn insert_new_number_of_kind_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        char_offset: usize,
        start_num: u16,
        number_type: crate::model::control::AutoNumberType,
    ) -> Result<String, crate::error::HwpError> {
        self.insert_new_number_in_slot_native(
            section_idx,
            para_idx,
            char_offset,
            None,
            start_num,
            number_type,
        )
    }

    /// 새 번호 지정을 캐럿 자리에 넣는다. `objects_before`는 같은 글자 자리에 맞붙은 논리 개체
    /// (글자처럼 취급한 표·그림, 각주 따위) 가운데 캐럿 앞에 있는 수다. 문단 처음 표 앞의 캐럿이면
    /// 0이고, 새 번호가 그 표보다 먼저 와 표 번호도 다시 센다. `None`이면 그 자리 개체 모두 뒤다.
    pub fn insert_new_number_in_slot_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        char_offset: usize,
        objects_before: Option<usize>,
        start_num: u16,
        number_type: crate::model::control::AutoNumberType,
    ) -> Result<String, crate::error::HwpError> {
        use crate::error::HwpError;
        use crate::model::control::{AutoNumberType, Control, NewNumber};

        if number_type == AutoNumberType::TotalPage {
            return Err(HwpError::refusal("총 쪽수는 새 번호로 시작할 수 없습니다"));
        }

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

        let new_number = NewNumber {
            number_type,
            number: start_num,
        };

        self.document.sections[section_idx].raw_stream = None;
        let paragraph = &mut self.document.sections[section_idx].paragraphs[para_idx];

        let insert_idx = {
            // 글이 없는 문단의 개체는 모두 글자 자리 0이고 캐럿 앞 개체 수가 사이 자리를 가린다.
            let positions =
                crate::document_core::commands::clipboard::clamped_control_positions(paragraph);
            let protection = paragraph.protection_starting_at(char_offset);
            let mut idx = paragraph.controls.len();
            let mut passed = 0usize;
            for (i, &pos) in positions.iter().enumerate() {
                // 자동 번호는 자기 자리표 글자 앞에 놓인다. 그 글자 자리에 넣는 새 번호를 뒤에 두면
                // 번호와 자리표가 갈라져 저장본에 공백이 하나 더 생긴다(#9982,
                // `helpers::inline_control_insert_index` 와 같은 규칙).
                if pos > char_offset
                    || Some(i) == protection
                    || (pos == char_offset
                        && matches!(paragraph.controls[i], Control::AutoNumber(_)))
                {
                    idx = i;
                    break;
                }
                // 캐럿 뒤의 첫 논리 개체 앞에 둔다. 구역·단 정의 같은 부호는 그대로 앞에 남는다.
                if pos == char_offset && paragraph.controls[i].is_logical_inline() {
                    if Some(passed) == objects_before {
                        idx = i;
                        break;
                    }
                    passed += 1;
                }
            }
            idx
        };

        // [#3214] controls 기준 인덱스를 ctrl_data_records 에 그대로 쓰기 전에 정렬한다.
        paragraph.align_ctrl_data_records();
        paragraph
            .controls
            .insert(insert_idx, Control::NewNumber(new_number));
        paragraph.ctrl_data_records.insert(insert_idx, None);

        paragraph.shift_for_inline_control_insert(insert_idx, char_offset);
        paragraph.char_count += 8;
        paragraph.control_mask |= 1u32 << 0x0012;
        paragraph.has_para_text = true;
        self.shift_active_field_for_control_insert(section_idx, para_idx, insert_idx);

        self.reflow_paragraph(section_idx, para_idx);
        if matches!(
            number_type,
            AutoNumberType::Picture | AutoNumberType::Table | AutoNumberType::Equation
        ) {
            // 캡션 번호(그림·표·수식)는 문서 순서로 다시 매기고, 바뀔 수 있는 뒤 구역도 다시 짠다.
            crate::parser::assign_auto_numbers(&mut self.document);
            for later in section_idx + 1..self.document.sections.len() {
                self.recompose_section(later);
            }
        }
        self.recompose_section(section_idx);
        self.paginate_if_needed();
        match number_type {
            AutoNumberType::Footnote => self.refresh_footnote_numbers(section_idx),
            AutoNumberType::Endnote => self.refresh_endnote_numbers(section_idx),
            _ => {}
        }
        self.invalidate_page_tree_cache();

        Ok(crate::document_core::helpers::json_ok_with(&format!(
            "\"controlIdx\":{}",
            insert_idx
        )))
    }

    /// 표 셀(중첩 표 포함) 문단의 글자 자리에 새 번호(쪽 번호)를 넣는다 (#9747).
    ///
    /// 한/글 2022는 셀 안에서도 새 번호를 막지 않고 그 셀 문단의 캐럿 자리에
    /// `<hp:newNum numType="PAGE">`를 둔다. 컨트롤 삽입은 본문 `insert_new_number_native`와
    /// 같고, 셀 문단 리플로우·더티 처리는 `insert_footnote_by_path_native`와 같다.
    /// `path`는 `...ByPath` API의 셀 경로이고 마지막 단계 문단이 넣을 문단이다.
    /// `char_offset`은 Studio 캐럿 자리다 — 글자처럼 취급한 개체(수식 등)도 한 칸으로 센다
    /// (`replaceTextAtCellCaretByPath`·`insertColumnBreakByPath`와 같은 축).
    /// 반환: JSON `{"ok":true,"controlIdx":N}`
    pub fn insert_new_number_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        char_offset: usize,
        start_num: u16,
    ) -> Result<String, crate::error::HwpError> {
        use crate::error::HwpError;
        use crate::model::control::{AutoNumberType, Control, NewNumber};

        let (Some(&(outer_ctrl, _, _)), Some(&(_, _, inner_para))) = (path.first(), path.last())
        else {
            return Err(HwpError::RenderError("cellPath가 비어 있음".into()));
        };
        let (text_offset, insert_idx) = {
            let para = self.resolve_paragraph_by_path(section_idx, parent_para_idx, path)?;
            Self::new_number_insert_point_at_caret(para, char_offset)?
        };

        let para = self.get_cell_paragraph_mut_by_path(section_idx, parent_para_idx, path)?;
        // [#3214] controls 기준 인덱스를 ctrl_data_records 에 그대로 쓰기 전에 정렬한다.
        para.align_ctrl_data_records();
        para.controls.insert(
            insert_idx,
            Control::NewNumber(NewNumber {
                number_type: AutoNumberType::Page,
                number: start_num,
            }),
        );
        para.ctrl_data_records.insert(insert_idx, None);
        para.shift_for_inline_control_insert(insert_idx, text_offset);
        para.char_count += 8;
        para.control_mask |= 1u32 << 0x0012;
        para.has_para_text = true;
        // 이 문단이나 그 안쪽의 활성 누름틀은 컨트롤 번호가 밀렸을 수 있다.
        if self.active_field.as_ref().is_some_and(|active| {
            active.section_idx == section_idx
                && active.para_idx == parent_para_idx
                && active
                    .cell_path
                    .as_deref()
                    .is_some_and(|p| p.starts_with(path))
        }) {
            self.clear_active_field();
        }

        self.reflow_cell_paragraph_by_path(section_idx, parent_para_idx, path, inner_para);
        self.recalculate_cell_paragraph_vpos_by_path(
            section_idx,
            parent_para_idx,
            path,
            inner_para,
            None,
        );
        self.mark_cell_control_dirty(section_idx, parent_para_idx, outer_ctrl);
        self.document.sections[section_idx].raw_stream = None;
        self.mark_section_dirty(section_idx);
        self.recompose_section(section_idx);
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();

        Ok(crate::document_core::helpers::json_ok_with(&format!(
            "\"controlIdx\":{}",
            insert_idx
        )))
    }

    /// 캐럿 자리를 (글자 자리, 넣을 `controls` 번호)로 바꾼다. 문단 논리 길이를 넘으면 거절한다.
    ///
    /// 글자 자리는 `logical_to_text_offset`으로 얻는다. 캐럿 바로 뒤가 같은 글자 자리의
    /// 글자처럼 취급한 개체면 그 개체 앞에 넣는다 — 글자 자리와 앞뒤 표시만으로는 두 개체 사이를
    /// 가리킬 수 없어 `insert_body_text_with_field_affinity`처럼 논리 자리로 다음 개체를 찾는다.
    /// 그 밖에는 본문 새 번호와 같은 글자 차례 규약(그 글자 자리의 컨트롤 뒤)을 따른다.
    fn new_number_insert_point_at_caret(
        para: &crate::model::paragraph::Paragraph,
        caret: usize,
    ) -> Result<(usize, usize), crate::error::HwpError> {
        use crate::document_core::helpers::{
            find_logical_control_positions, logical_paragraph_length, logical_to_text_offset,
        };
        if caret > logical_paragraph_length(para) {
            return Err(crate::error::HwpError::RenderError(format!(
                "캐럿 자리 {} 범위 초과",
                caret
            )));
        }
        let (text_offset, _) = logical_to_text_offset(para, caret);
        let next_object = para
            .controls
            .iter()
            .zip(find_logical_control_positions(para))
            .position(|(ctrl, slot)| slot == caret && ctrl.is_logical_inline());
        let insert_idx = next_object.unwrap_or_else(|| {
            para.control_edit_positions()
                .iter()
                .position(|&pos| pos > text_offset)
                .unwrap_or(para.controls.len())
        });
        // 보호 필드가 시작하는 자리면 그 필드 앞이다.
        let insert_idx = para
            .protection_starting_at(text_offset)
            .map_or(insert_idx, |protection| insert_idx.min(protection));
        Ok((text_offset, insert_idx))
    }
}
