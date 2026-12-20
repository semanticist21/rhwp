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

    #[wasm_bindgen(js_name = splitImportHead)]
    pub fn split_import_head(&mut self, section: u32) -> Result<(), JsValue> {
        self.split_import_head_native(section as usize)
            .map_err(JsValue::from)
    }

    #[wasm_bindgen(js_name = mergeImportHead)]
    pub fn merge_import_head(&mut self, section: u32, head: u32) -> Result<(), JsValue> {
        self.merge_import_head_native(section as usize, head as usize)
            .map_err(JsValue::from)
    }

    /// 구역 정의를 떼고 옮긴 문단을 합치기 전에 구역 사이의 링크를 잇는다.
    #[wasm_bindgen(js_name = relinkImportedSections)]
    pub fn relink_imported_sections(
        &mut self,
        source: &HwpDocument,
        blocks: &str,
        with_codes: bool,
        join_at_start: Option<bool>,
    ) -> Result<(), JsValue> {
        let ranges: Vec<(usize, usize, usize)> = serde_json::from_str(blocks)
            .map_err(|_| JsValue::from_str("옮긴 구역 범위가 올바르지 않습니다"))?;
        self.relink_imported_sections_native(source, &ranges, with_codes, join_at_start)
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
