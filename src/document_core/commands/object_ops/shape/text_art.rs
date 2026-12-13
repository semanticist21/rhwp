//! 글맵시 속성 조회·변경. 크기·선·채우기·배치는 도형 속성(`get/setShapeProperties`)이 맡는다.

use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::control::Control;
use crate::model::shape::{ShapeObject, TextArt};
use serde_json::{json, Value};

/// 한컴 12.30 글맵시 만들기의 처음 값(함초롬바탕, 물결 2, 줄 간격 120, 글자 간격 100).
pub(crate) fn default_text_art(text: &str) -> TextArt {
    TextArt {
        text: text.to_string(),
        font_name: "함초롬바탕".into(),
        font_style: "보통".into(),
        font_type: 1,
        shape: 17,
        line_spacing: 120,
        char_spacing: 100,
        ..Default::default()
    }
}

fn to_json(art: &TextArt) -> Value {
    json!({
        "text": art.text,
        "fontName": art.font_name,
        "shape": art.shape,
        "lineSpacing": art.line_spacing,
        "charSpacing": art.char_spacing,
        "align": art.align,
        "shadowType": art.shadow_type,
        "shadowOffsetX": art.shadow_offset_x,
        "shadowOffsetY": art.shadow_offset_y,
        "shadowColor": art.shadow_color,
    })
}

/// 주어진 키만 바꾼다. 범위는 한컴 도움말(줄·글자 간격 50~500, 그림자 위치 -48~48)로 묶는다.
fn apply(art: &mut TextArt, v: &Value) -> Result<(), HwpError> {
    let int = |key: &str| v.get(key).and_then(Value::as_i64);
    if let Some(text) = v.get("text").and_then(Value::as_str) {
        art.text = text.replace("\r\n", "\n");
    }
    if let Some(name) = v.get("fontName").and_then(Value::as_str) {
        art.font_name = name.to_string();
    }
    if let Some(shape) = int("shape") {
        if !(0..55).contains(&shape) {
            return Err(HwpError::RenderError(format!(
                "글맵시 모양 {shape} 범위 밖"
            )));
        }
        art.shape = shape as i32;
    }
    if let Some(n) = int("lineSpacing") {
        art.line_spacing = n.clamp(50, 500) as i32;
    }
    if let Some(n) = int("charSpacing") {
        art.char_spacing = n.clamp(50, 500) as i32;
    }
    if let Some(n) = int("align") {
        art.align = n.clamp(0, 4) as i32;
    }
    if let Some(n) = int("shadowType") {
        art.shadow_type = n.clamp(0, 1) as i32;
    }
    if let Some(n) = int("shadowOffsetX") {
        art.shadow_offset_x = n.clamp(-48, 48) as i32;
    }
    if let Some(n) = int("shadowOffsetY") {
        art.shadow_offset_y = n.clamp(-48, 48) as i32;
    }
    if let Some(n) = int("shadowColor") {
        art.shadow_color = n as u32 & 0x00FF_FFFF;
    }
    Ok(())
}

/// 글맵시 속성 JSON. 글맵시가 아니면 `null`.
fn text_art_json(shape: &ShapeObject) -> String {
    match shape {
        ShapeObject::Rectangle(r) => r.text_art.as_deref().map(to_json),
        _ => None,
    }
    .unwrap_or(Value::Null)
    .to_string()
}

/// 글맵시 속성을 바꾼다. 사각형에 쓰면 그 사각형을 글맵시로 만든다(넣기 경로:
/// 한컴 처음 값의 글맵시 위에 주어진 키를 얹고, 채우기 파랑·선 없음으로 둔다).
fn write_text_art(shape: &mut ShapeObject, v: &Value) -> Result<(), HwpError> {
    let ShapeObject::Rectangle(rect) = shape else {
        return Err(HwpError::RenderError("글맵시가 아닌 개체입니다".into()));
    };
    let mut art = rect
        .text_art
        .as_deref()
        .cloned()
        .unwrap_or_else(|| default_text_art(""));
    apply(&mut art, v)?;
    if rect.text_art.is_none() {
        // 한컴 12.30 새 글맵시는 안쪽 선을 쓰되 처음에는 선을 그리지 않는다.
        rect.drawing.text_box = None;
        rect.drawing.sync_text_box_storage_bit();
        rect.drawing.border_line = crate::model::style::ShapeBorderLine {
            outline_style: 2,
            ..Default::default()
        };
        rect.drawing.fill = crate::model::style::Fill {
            fill_type: crate::model::style::FillType::Solid,
            solid: Some(crate::model::style::SolidFill {
                background_color: 0xFF0000,
                pattern_color: 0,
                pattern_type: -1,
            }),
            ..Default::default()
        };
    }
    if v.get("stylePreset").and_then(Value::as_bool) == Some(true) {
        // 한컴 견본 25개 모두 선 종류·끝 모양은 견본마다 다르고, 화살표는 양끝 모두
        // 없음·작게·채우기다. 단순히 글이나 모양만 고칠 때는 원래 선을 그대로 둔다.
        let line = &mut rect.drawing.border_line;
        line.outline_style = 2;
        line.attr = (line.attr & 0x3ff) | 0xc000_0000;
    }
    rect.text_art = Some(Box::new(art));
    rect.drawing.shape_attr.ctrl_id = crate::parser::tags::SHAPE_TEXTART_ID;
    Ok(())
}

fn parse_props(props_json: &str) -> Result<Value, HwpError> {
    serde_json::from_str(props_json)
        .map_err(|e| HwpError::RenderError(format!("글맵시 속성 JSON: {e}")))
}

impl DocumentCore {
    /// 화면에 공급한 글꼴을 글맵시에도 쓴다. 원문·편집 이력·쪽 나눔은 바꾸지 않는다.
    /// 빈 바이트를 보내면 해당 글꼴의 윤곽을 거두고 기존 글자 그리기로 돌아간다.
    pub fn register_text_art_font_native(&mut self, family: &str, bytes: &[u8]) -> bool {
        let changed = self.layout_engine.text_art_fonts.register(family, bytes);
        if changed {
            self.invalidate_page_tree_cache();
        }
        changed
    }

    /// 글맵시 속성 JSON. 글맵시가 아니면 `null`.
    pub fn get_text_art_native(
        &self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
    ) -> Result<String, HwpError> {
        let shape = self.resolve_shape_control_ref(section_idx, parent_para_idx, control_idx)?;
        Ok(text_art_json(shape))
    }

    /// 글맵시 속성을 바꾼다. 사각형에 쓰면 그 사각형을 글맵시로 만든다.
    pub fn set_text_art_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
        props_json: &str,
    ) -> Result<String, HwpError> {
        let v = parse_props(props_json)?;
        let shape = self.resolve_shape_control_mut(section_idx, parent_para_idx, control_idx)?;
        write_text_art(shape, &v)?;
        self.document.sections[section_idx].raw_stream = None;
        self.recompose_section(section_idx);
        self.paginate_if_needed();
        Ok(crate::document_core::helpers::json_ok())
    }

    /// 경로 문단(표 칸·글상자·캡션·머리말·꼬리말·주석) 안 개체의 글맵시 속성 JSON. 글맵시가 아니면 `null`.
    pub fn get_text_art_by_path_native(
        &self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        control_idx: usize,
    ) -> Result<String, HwpError> {
        let para = self.resolve_paragraph_by_path(section_idx, parent_para_idx, path)?;
        match para.controls.get(control_idx) {
            Some(Control::Shape(shape)) => Ok(text_art_json(shape)),
            _ => Err(HwpError::RenderError(
                "지정된 컨트롤이 도형이 아닙니다".to_string(),
            )),
        }
    }

    /// 경로 문단 안 개체의 글맵시 속성을 바꾼다. 사각형에 쓰면 그 사각형을 글맵시로 만든다.
    pub fn set_text_art_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        control_idx: usize,
        props_json: &str,
    ) -> Result<String, HwpError> {
        let v = parse_props(props_json)?;
        self.touch_master_root(section_idx, parent_para_idx, path)?;
        let section = self.document.sections.get_mut(section_idx).ok_or_else(|| {
            HwpError::RenderError(format!("구역 인덱스 {} 범위 초과", section_idx))
        })?;
        let para = Self::resolve_cell_paragraph_mut(section, parent_para_idx, path)?;
        let Some(Control::Shape(shape)) = para.controls.get_mut(control_idx) else {
            return Err(HwpError::RenderError(
                "지정된 컨트롤이 도형이 아닙니다".to_string(),
            ));
        };
        write_text_art(shape, &v)?;
        // 경로 도형 속성 변경(`set_cell_shape_properties_by_path_native`)과 같은 뒤처리.
        section.raw_stream = None;
        self.finish_loaded_source_cache_after_object_edit(section_idx);
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();
        Ok(crate::document_core::helpers::json_ok())
    }
}
