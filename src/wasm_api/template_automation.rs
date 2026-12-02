//! Thin template automation adapter. All parsing/preparation/mutation lives in core.
use super::HwpDocument;
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
impl HwpDocument {
    /// Import from a distinct, read-only document handle; no source bytes in JSON.
    /// Options JSON: {request:{sourceSection,sourceStart,sourceEnd,targetSection,insertBefore,count,limits?},dryRun?:boolean}.
    #[wasm_bindgen(js_name = importParagraphBlock)]
    pub fn import_paragraph_block(
        &mut self,
        source: &HwpDocument,
        options_json: &str,
    ) -> Result<String, JsValue> {
        self.import_paragraph_block_json_native(source.document(), options_json)
            .map_err(JsValue::from)
    }

    /// 문서 끼워 넣기의 쪽 모양 유지. 원본 문서는 바꾸지 않는다.
    #[wasm_bindgen(js_name = importSectionLayout)]
    pub fn import_section_layout(
        &mut self,
        source: &HwpDocument,
        from: u32,
        to: u32,
        replace_empty: bool,
    ) -> Result<(), JsValue> {
        self.import_section_layout_native(
            source.document(),
            from as usize,
            to as usize,
            replace_empty,
        )
        .map_err(JsValue::from)
    }

    /// Options JSON: {operation:{action,request},dryRun?:boolean}.
    /// Preview prepares detached changes; it never mutates or saves the document.
    #[wasm_bindgen(js_name = applyTemplateOperation)]
    pub fn apply_template_operation(&mut self, options_json: &str) -> Result<String, JsValue> {
        self.apply_template_operation_json_native(options_json)
            .map_err(JsValue::from)
    }
}
