//! 도형 그림자 속성. 묶음에는 제 그림자가 없어, 한컴 12.30처럼 안쪽 묶음까지 그 안 도형이 주고받는다.

use crate::document_core::helpers::{json_i32, json_u32};
use crate::error::HwpError;
use crate::model::shape::{DrawingObjAttr, ShapeObject};

const KEYS: [&str; 5] = [
    "shadowType",
    "shadowColor",
    "shadowOffsetX",
    "shadowOffsetY",
    "shadowAlpha",
];

/// 그림자를 가질 수 있는 도형을 모은다. 묶음은 안의 도형이고, 묶음 속 그림은 그림자가 없다.
fn collect<'a>(shape: &'a ShapeObject, out: &mut Vec<&'a DrawingObjAttr>) {
    match shape {
        ShapeObject::Group(group) => group.children.iter().for_each(|child| collect(child, out)),
        shape => out.extend(shape.drawing()),
    }
}

/// 조회 JSON 조각. 한컴 12.30은 구성원의 그림자가 모두 같은 묶음에서만 그림자를 복사하므로, 다르면 그림자
/// 값을 빼고 그림자를 받을 도형 수(`shadowMembers`)만 알린다.
pub(super) fn group_shadow_json(group: &ShapeObject) -> String {
    let mut members = Vec::new();
    collect(group, &mut members);
    let mut json = format!(",\"shadowMembers\":{}", members.len());
    let key = |d: &DrawingObjAttr| {
        (
            d.shadow_type,
            d.shadow_color,
            d.shadow_offset_x,
            d.shadow_offset_y,
            d.shadow_alpha,
        )
    };
    if let Some(first) = members.first() {
        // 그림자가 없으면 색·위치는 쓰이지 않는다.
        if members
            .iter()
            .all(|d| key(d) == key(first) || (d.shadow_type, first.shadow_type) == (0, 0))
        {
            json.push_str(&shadow_json(first));
        }
    }
    json
}

pub(super) fn shadow_json(d: &DrawingObjAttr) -> String {
    format!(
        ",\"shadowType\":{},\"shadowColor\":{},\"shadowOffsetX\":{},\"shadowOffsetY\":{},\"shadowAlpha\":{}",
        d.shadow_type, d.shadow_color, d.shadow_offset_x, d.shadow_offset_y, d.shadow_alpha
    )
}

/// 그림뿐인 묶음처럼 받을 도형이 없는 그림자 값은 고치기 전에 거절한다.
pub(super) fn validate(shape: &ShapeObject, props: &str) -> Result<(), HwpError> {
    let mut members = Vec::new();
    collect(shape, &mut members);
    if members.is_empty() && KEYS.iter().any(|key| json_i32(props, key).is_some()) {
        return Err(HwpError::InvalidField(
            "그림자를 받을 도형이 없습니다".to_string(),
        ));
    }
    Ok(())
}

pub(super) fn apply(shape: &mut ShapeObject, props: &str) {
    if let ShapeObject::Group(group) = shape {
        for child in &mut group.children {
            apply(child, props);
        }
        return;
    }
    let Some(d) = shape.drawing_mut() else {
        return;
    };
    if let Some(v) = json_u32(props, "shadowType") {
        d.shadow_type = v;
    }
    if let Some(v) = json_i32(props, "shadowColor") {
        d.shadow_color = v as u32;
    }
    if let Some(v) = json_i32(props, "shadowOffsetX") {
        d.shadow_offset_x = v;
    }
    if let Some(v) = json_i32(props, "shadowOffsetY") {
        d.shadow_offset_y = v;
    }
    if let Some(v) = json_i32(props, "shadowAlpha") {
        d.shadow_alpha = v.clamp(0, 255) as u8;
    }
}
