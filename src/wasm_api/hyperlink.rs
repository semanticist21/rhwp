//! Studio 하이퍼링크의 엄격한 JSON options 어댑터 (#6963).
use super::HwpDocument;
use crate::document_core::hyperlink::{HyperlinkDestination, HyperlinkTarget, LinkObjectAddress};
use crate::model::hyperlink::HwpLink;
use serde::Deserialize;
use wasm_bindgen::prelude::*;

fn parse<T: serde::de::DeserializeOwned>(json: &str) -> Result<T, JsValue> {
    serde_json::from_str(json).map_err(|e| JsValue::from_str(&e.to_string()))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct InsertOptions {
    target: HyperlinkTarget,
    start: usize,
    end: usize,
    /// 여러 문단을 고르면 `end`가 든 끝 문단. `target` 문단과 같은 목록의 번호다.
    #[serde(default)]
    end_para: Option<usize>,
    #[serde(default)]
    uri: Option<String>,
    #[serde(default)]
    bookmark: Option<String>,
    /// 참이면 `mailto:` 주소를 웹 주소 꼴(URL 종류)로 적는다. 한컴 입력어 자동 실행에서
    /// 사용자가 `mailto:` 를 직접 친 주소의 저장 꼴이다.
    #[serde(default)]
    mail_as_web: bool,
    tooltip: Option<String>,
    /// 한글 문서 링크(문서의 처음·책갈피·개요·표·그림·수식, 지금·다른 문서).
    #[serde(default)]
    hwp: Option<HwpLink>,
    /// 지금 문서의 개요·표·그림·수식 대상 자리. `hwp`와 함께 쓴다.
    #[serde(default)]
    at: Option<LinkObjectAddress>,
    /// 외부 파일 링크의 경로.
    #[serde(default)]
    file: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UpdateOptions {
    tooltip: Option<String>,
    target: HyperlinkTarget,
    field_id: u32,
    #[serde(default)]
    uri: Option<String>,
    #[serde(default)]
    bookmark: Option<String>,
}

/// 링크 대상은 웹 주소 `uri` 또는 문서 내부 책갈피 이름 `bookmark` 중 정확히 하나다.
fn one_destination_error() -> JsValue {
    JsValue::from_str("uri와 bookmark 중 하나만 지정해야 합니다")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct TextOptions {
    target: HyperlinkTarget,
    field_id: u32,
    text: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct RemoveOptions {
    target: HyperlinkTarget,
    field_id: u32,
    #[serde(default)]
    restore_formatting: bool,
}

#[wasm_bindgen]
impl HwpDocument {
    /// Shared destination semantics for host routing; this never executes a link.
    #[wasm_bindgen(js_name = classifyHyperlinkDestination)]
    pub fn classify_hyperlink_destination(uri: &str) -> String {
        serde_json::json!({
            "uri": uri,
            "kind": crate::model::hyperlink::classify_destination(uri),
        })
        .to_string()
    }

    /// 표시 문자는 Unicode scalar 축이다. 대상 누락 시 본문으로 폴백하지 않는다. 여러 문단 링크는 걸친 문단마다
    /// 그 문단의 몫으로 나오고 `paragraphs`에 첫 문단과 끝 문단 번호가 있다.
    #[wasm_bindgen(js_name = getHyperlinkContext)]
    pub fn get_hyperlink_context(&self, target_json: &str) -> Result<String, JsValue> {
        let target: HyperlinkTarget = parse(target_json)?;
        let paragraph = self.core.hyperlink_paragraph(&target)?;
        Ok(serde_json::json!({
            "text": paragraph.text,
            "links": self.core.hyperlinks_native(&target)?,
        })
        .to_string())
    }

    #[wasm_bindgen(js_name = getObjectHyperlink)]
    pub fn get_object_hyperlink(
        &self,
        target_json: &str,
        control: usize,
    ) -> Result<String, JsValue> {
        let link = self
            .core
            .object_hyperlink_native(&parse(target_json)?, control)?;
        Ok(link.map_or_else(|| "null".into(), |v| v.to_string()))
    }

    #[wasm_bindgen(js_name = setObjectHyperlink)]
    pub fn set_object_hyperlink(
        &mut self,
        target_json: &str,
        control: usize,
        destination_json: &str,
        tooltip: &str,
    ) -> Result<(), JsValue> {
        let link: Option<HyperlinkDestination> = parse(destination_json)?;
        self.core
            .set_object_hyperlink_native(&parse(target_json)?, control, link.as_ref(), tooltip)
            .map_err(Into::into)
    }

    /// 링크가 든 모든 문단 주소(본문·표 셀·글상자·캡션·머리말·꼬리말·각주·미주)의 JSON 배열.
    /// 각 주소는 `getHyperlinkContext`가 받는 꼴이다.
    #[wasm_bindgen(js_name = getHyperlinkTargets)]
    pub fn get_hyperlink_targets(&self) -> String {
        serde_json::to_string(&self.core.hyperlink_targets_native()).unwrap_or_else(|_| "[]".into())
    }

    /// 한글 문서 링크 대상 목록(개요·표·그림·수식의 주소와 인스턴스 ID) JSON.
    #[wasm_bindgen(js_name = getLinkDestinations)]
    pub fn get_link_destinations(&self) -> String {
        self.core.link_destinations_native().to_string()
    }

    /// 상호 참조 대상(`kind`: table·figure·equation·footnote·endnote·outline)의 인스턴스 ID.
    /// 없거나 겹치면 새로 매긴다. `at_json`은 [`LinkObjectAddress`]다.
    #[wasm_bindgen(js_name = crossReferenceTargetId)]
    pub fn cross_reference_target_id(&mut self, kind: &str, at_json: &str) -> Result<u32, JsValue> {
        let at: LinkObjectAddress = parse(at_json)?;
        self.core
            .cross_reference_target_id_native(kind, &at)
            .map_err(Into::into)
    }

    #[wasm_bindgen(js_name = insertHyperlinkEx)]
    pub fn insert_hyperlink_ex(&mut self, options_json: &str) -> Result<u32, JsValue> {
        let o: InsertOptions = parse(options_json)?;
        let dest = match (o.uri, o.bookmark, o.hwp, o.at, o.file) {
            (Some(uri), None, None, None, None) => HyperlinkDestination::Uri { uri },
            (None, Some(bookmark), None, None, None) => HyperlinkDestination::Bookmark { bookmark },
            (None, None, Some(hwp), at, None) => HyperlinkDestination::Document { hwp, at },
            (None, None, None, None, Some(file)) => HyperlinkDestination::File { file },
            _ => {
                return Err(JsValue::from_str(
                    "uri·bookmark·hwp·file 중 하나만 지정해야 합니다",
                ))
            }
        };
        let tooltip = o.tooltip.as_deref().unwrap_or("");
        match o.end_para {
            Some(end_para) => self.core.insert_spanning_hyperlink_native(
                &o.target,
                o.start,
                (end_para, o.end),
                &dest,
                tooltip,
                o.mail_as_web,
            ),
            None => self.core.insert_described_hyperlink_native(
                &o.target,
                o.start,
                o.end,
                &dest,
                tooltip,
                o.mail_as_web,
            ),
        }
        .map_err(Into::into)
    }

    #[wasm_bindgen(js_name = updateHyperlinkEx)]
    pub fn update_hyperlink_ex(&mut self, options_json: &str) -> Result<bool, JsValue> {
        let o: UpdateOptions = parse(options_json)?;
        let destination = match (o.uri, o.bookmark) {
            (Some(uri), None) => HyperlinkDestination::Uri { uri },
            (None, Some(bookmark)) => HyperlinkDestination::Bookmark { bookmark },
            _ => return Err(one_destination_error()),
        };
        self.core
            .update_described_hyperlink_native(
                &o.target,
                o.field_id,
                &destination,
                o.tooltip.as_deref(),
            )
            .map_err(Into::into)
    }

    /// 하이퍼링크를 교정 부호 자료 연결로 바꾸고 순번을 돌려준다. `text`는 글 아래에 보일 설명이다.
    #[wasm_bindgen(js_name = markHyperlinkAsProof)]
    pub fn mark_hyperlink_as_proof(&mut self, options_json: &str) -> Result<u32, JsValue> {
        let o: TextOptions = parse(options_json)?;
        self.core
            .mark_hyperlink_as_proof_native(&o.target, o.field_id, &o.text)
            .map_err(Into::into)
    }

    #[wasm_bindgen(js_name = replaceHyperlinkTextEx)]
    pub fn replace_hyperlink_text_ex(&mut self, options_json: &str) -> Result<bool, JsValue> {
        let o: TextOptions = parse(options_json)?;
        self.core
            .replace_hyperlink_text_native(&o.target, o.field_id, &o.text)
            .map_err(Into::into)
    }

    #[wasm_bindgen(js_name = removeHyperlinkEx)]
    pub fn remove_hyperlink_ex(&mut self, options_json: &str) -> Result<(), JsValue> {
        let o: RemoveOptions = parse(options_json)?;
        self.core
            .remove_hyperlink_with_format_native(&o.target, o.field_id, o.restore_formatting)
            .map_err(Into::into)
    }
}
