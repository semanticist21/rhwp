//! HTML 붙여넣기 + HTML 파싱 관련 native 메서드

use super::super::helpers::*;
use super::clipboard::CellCaret;

mod cell_flow;
mod inline_content;
use crate::document_core::html_table_import::extract_html_attr;
use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::control::Control;
use crate::model::event::DocumentEvent;
use crate::model::paragraph::{LineSeg, Paragraph};
use crate::renderer::page_layout::PageLayoutInfo;

/// parse_inline_content 가 서식으로 읽는 span·b·strong·i·em·u 태그면
/// (태그 이름, 닫는 태그인지)를 돌려준다.
fn inline_format_tag(tag_lower: &str) -> Option<(&str, bool)> {
    let tag = tag_lower.strip_prefix('<')?;
    let (closing, tag) = match tag.strip_prefix('/') {
        Some(rest) => (true, rest),
        None => (false, tag),
    };
    let name = tag.split(|c: char| !c.is_ascii_alphanumeric()).next()?;
    matches!(name, "span" | "b" | "strong" | "i" | "em" | "u").then_some((name, closing))
}

/// 인라인 구간 끝까지 닫히지 않은 서식 여는 태그들을 순서대로 이어 돌려준다.
fn open_format_tags(run: &str) -> String {
    let mut open: Vec<(String, &str)> = Vec::new();
    for (start, _) in run.match_indices('<') {
        let Some(end) = run[start..].find('>') else {
            break;
        };
        let tag = &run[start..=start + end];
        match inline_format_tag(&tag.to_lowercase()) {
            Some((name, true)) => {
                if let Some(i) = open.iter().rposition(|(open, _)| open == name) {
                    open.truncate(i);
                }
            }
            Some((name, false)) => open.push((name.to_string(), tag)),
            None => {}
        }
    }
    open.into_iter().map(|(_, tag)| tag).collect()
}

// 표시한 문단도 블록을 임의로 합치지 않는다. 표 밖에는 닫힌 인라인 요소만 허용한다.
fn inline_paragraph_runs(html: &str) -> Option<Vec<(bool, String)>> {
    let chars: Vec<char> = html.chars().collect();
    let mut runs = Vec::new();
    let mut formats: Vec<String> = Vec::new();
    let mut start = 0;
    let mut pos = 0;
    while pos < chars.len() {
        if chars[pos] != '<' {
            pos += 1;
            continue;
        }
        let end = find_char(&chars, pos, '>');
        if end >= chars.len() {
            return None;
        }
        let tag: String = chars[pos..=end].iter().collect();
        let lower = tag.to_lowercase();
        let name = lower
            .trim_start_matches('<')
            .trim_start_matches('/')
            .split(|c: char| !c.is_ascii_alphanumeric())
            .next()?;
        if name == "table" && !lower.starts_with("</") && formats.is_empty() {
            let table_end = find_closing_tag_chars(&chars, pos, "table");
            let table: String = chars[pos..table_end].iter().collect();
            if !table.to_lowercase().ends_with("</table>") {
                return None;
            }
            runs.push((false, chars[start..pos].iter().collect()));
            runs.push((true, table));
            pos = table_end;
            start = pos;
            continue;
        }
        if let Some((name, closing)) = inline_format_tag(&lower) {
            if closing {
                if formats.pop().as_deref() != Some(name) {
                    return None;
                }
            } else {
                formats.push(name.to_string());
            }
        } else if !matches!(name, "br" | "img") || lower.starts_with("</") {
            return None;
        }
        pos = end + 1;
    }
    if !formats.is_empty() {
        return None;
    }
    runs.push((false, chars[start..].iter().collect()));
    Some(runs)
}

fn hides_clipboard_content(tag: &str, key: &str) -> bool {
    if matches!(key, "head" | "template" | "noscript") || has_html_attribute(tag, "hidden") {
        return true;
    }
    let Some(style) = html_attribute(tag, "style", false) else {
        return false;
    };
    let mut hidden = false;
    let mut important = false;
    for declaration in style.split(';') {
        let Some((name, value)) = declaration.split_once(':') else {
            continue;
        };
        if !name.trim().eq_ignore_ascii_case("display") {
            continue;
        }
        let (value, priority) = match value.split_once('!') {
            Some((value, mark)) if mark.trim().eq_ignore_ascii_case("important") => (value, true),
            Some(_) => continue,
            None => (value, false),
        };
        if (priority || !important) && !value.trim().is_empty() {
            important = priority;
            hidden = value.trim().eq_ignore_ascii_case("none");
        }
    }
    hidden
}

fn has_closing_tag(tag: &str, key: &str) -> bool {
    !tag.ends_with("/>")
        && !matches!(
            key,
            "area"
                | "base"
                | "br"
                | "col"
                | "embed"
                | "hr"
                | "img"
                | "input"
                | "link"
                | "meta"
                | "param"
                | "source"
                | "track"
                | "wbr"
        )
}

/// 속성이나 주석·스크립트에 들어 있는 예제 마크업은 클립보드 조각의 경계가 아니다.
fn html_fragment(html: &str) -> &str {
    let (mut fragment, mut body) = (None, None);
    let mut pos = 0;
    let mut hidden = Vec::<&str>::new();
    while let Some(offset) = html[pos..].find('<') {
        let start = pos + offset;
        let rest = &html[start..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            let Some(end) = comment.find("-->") else {
                break;
            };
            pos = start + 4 + end + 3;
            if hidden.is_empty() {
                match &comment[..end] {
                    "StartFragment" if fragment.is_none() => fragment = Some(pos),
                    "EndFragment" if fragment.is_some() => {
                        return &html[fragment.unwrap_or(0)..start]
                    }
                    _ => {}
                }
            }
            continue;
        }
        let Some(tag) = markup_tag(rest) else { break };
        pos = start + tag.len();
        let (name, closing) = tag_name_and_direction(tag);
        let key = name.to_ascii_lowercase();
        if closing {
            if hidden
                .last()
                .is_some_and(|open| open.eq_ignore_ascii_case(name))
            {
                hidden.pop();
            } else if key == "body" && hidden.is_empty() && body.is_some() {
                return &html[fragment.or(body).unwrap_or(0)..start];
            }
        } else if has_closing_tag(tag, &key) {
            match key.as_str() {
                "script" | "style" | "title" | "textarea" => {
                    pos += raw_text_end(&html[pos..], name)
                }
                "body"
                    if body.is_none()
                        && hidden.iter().all(|open| open.eq_ignore_ascii_case("head")) =>
                {
                    if hides_clipboard_content(tag, &key) {
                        return "";
                    }
                    hidden.clear();
                    body = Some(pos);
                }
                _ if hidden
                    .last()
                    .is_some_and(|open| open.eq_ignore_ascii_case(name))
                    || hides_clipboard_content(tag, &key) =>
                {
                    hidden.push(name)
                }
                _ => {}
            }
        }
    }
    &html[fragment.or(body).unwrap_or(0)..]
}

fn tag_name_and_direction(tag: &str) -> (&str, bool) {
    let inner = &tag[1..tag.len() - 1];
    let name = inner
        .strip_prefix('/')
        .unwrap_or(inner)
        .split(|c: char| c.is_ascii_whitespace() || c == '/')
        .next()
        .unwrap_or_default();
    (name, inner.starts_with('/'))
}

/// 속성 따옴표 안에 든 부등호까지 태그의 일부다.
fn markup_tag(text: &str) -> Option<&str> {
    let mut quote = None;
    for (index, byte) in text.bytes().enumerate() {
        match quote {
            Some(active) if active == byte => quote = None,
            None if byte == b'"' || byte == b'\'' => quote = Some(byte),
            None if byte == b'>' => return Some(&text[..=index]),
            _ => {}
        }
    }
    None
}

/// script·style 안에 여는 태그 모양의 문자열이 있어도 중첩으로 세지 않는다.
/// 닫는 태그에는 이름 뒤에 공백이 올 수 있다.
fn raw_text_end(text: &str, name: &str) -> usize {
    for (at, _) in text.match_indices("</") {
        let rest = &text[at + 2..];
        if rest
            .get(..name.len())
            .is_some_and(|s| s.eq_ignore_ascii_case(name))
        {
            let suffix = rest[name.len()..].trim_start_matches(|c: char| c.is_ascii_whitespace());
            if suffix.starts_with('>') {
                return text.len() - suffix.len() + 1;
            }
        }
    }
    text.len()
}

/// 붙이는 조각에 보이지 않는 머리말·스크립트와 주석은 평문으로 바꿀 때도 쓰지 않는다.
/// 그림만 복사할 때 브라우저가 덧붙인 줄과 사용자가 넣은 줄바꿈을 구별한다.
fn visible_fragment(html: &str) -> Result<(std::borrow::Cow<'_, str>, bool), HwpError> {
    let html = html_fragment(html);
    let mut kept = String::new();
    let (mut pos, mut from) = (0, 0);
    let (mut object_or_marker, mut explicit_break) = (false, false);
    let mut hidden: Vec<&str> = Vec::new();
    while let Some(offset) = html[pos..].find('<') {
        let start = pos + offset;
        if let Some(rest) = html[start..].strip_prefix("<!--") {
            if hidden.is_empty() {
                kept.push_str(&html[from..start]);
            }
            pos = rest
                .find("-->")
                .map_or(html.len(), |end| start + 4 + end + 3);
            from = pos;
            continue;
        }
        let Some(tag) = markup_tag(&html[start..]) else {
            break;
        };
        pos = start + tag.len();
        let inner = &tag[1..tag.len() - 1];
        let (name, closing) = tag_name_and_direction(tag);
        let key = name.to_ascii_lowercase();
        let suppressing = !hidden.is_empty();
        if closing {
            if hidden.last().is_some_and(|n| n.eq_ignore_ascii_case(name)) {
                hidden.pop();
            }
        } else if matches!(key.as_str(), "style" | "script" | "title") && has_closing_tag(tag, &key)
        {
            if !suppressing {
                kept.push_str(&html[from..start]);
            }
            pos += raw_text_end(&html[pos..], name);
            from = pos;
            continue;
        } else if hidden
            .last()
            .is_some_and(|open| open.eq_ignore_ascii_case(name))
            || hides_clipboard_content(tag, &key)
        {
            if has_closing_tag(tag, &key) {
                hidden.push(name);
            } else {
                if !suppressing {
                    kept.push_str(&html[from..start]);
                }
                from = pos;
                continue;
            }
        }
        if suppressing || !hidden.is_empty() {
            if !suppressing {
                kept.push_str(&html[from..start]);
            }
            from = pos;
            continue;
        }
        if !closing {
            match key.as_str() {
                "br" if !html_attribute(tag, "class", false).is_some_and(|value| {
                    value
                        .split_ascii_whitespace()
                        .any(|v| v.eq_ignore_ascii_case("Apple-interchange-newline"))
                }) =>
                {
                    explicit_break = true
                }
                "img" | "table" | "br" => object_or_marker = true,
                _ => {}
            }
        }
        // 문단·표·글자 파서가 따옴표 속 부등호를 태그 경계로 읽지 않도록 한 번만 바꾼다.
        if inner.contains(['<', '>']) {
            // 속성 안에 숨은 개체 정보를 이스케이프하면 사전 검사에서 빠져 일부만 붙는다.
            for literal in inner.split('<').skip(1) {
                if let Some((nested, _)) = literal.split_once('>') {
                    let lower = nested.to_ascii_lowercase();
                    if lower.contains("data-rhwp-common-") || lower.contains("data-rhwp-equation") {
                        return Err(crate::document_core::html_table_import::invalid_html_common());
                    }
                }
            }
            kept.push_str(&html[from..=start]);
            kept.push_str(&inner.replace('<', "&lt;").replace('>', "&gt;"));
            kept.push('>');
            from = pos;
        }
    }
    let content = if from == 0 {
        std::borrow::Cow::Borrowed(html)
    } else {
        if hidden.is_empty() {
            kept.push_str(&html[from..]);
        }
        std::borrow::Cow::Owned(kept)
    };
    Ok((content, object_or_marker && !explicit_break))
}

fn begins_with_inline_paragraph(html: &str) -> bool {
    let mut content = html_fragment(html).trim_start();
    while let Some(comment) = content.strip_prefix("<!--") {
        let Some((_, rest)) = comment.split_once("-->") else {
            return false;
        };
        content = rest.trim_start();
    }
    let Some(end) = content.find('>') else {
        return false;
    };
    let tag = &content[..=end];
    if !opens_tag(tag, "div")
        || !matches!(
            extract_html_attr(tag, "data-rhwp-paragraph").as_deref(),
            Some("inline" | "objects")
        )
    {
        return false;
    }
    let div_end = find_closing_tag(content, 0, "div");
    let div = &content[..div_end];
    div.to_lowercase().ends_with("</div>")
        && div_end
            .checked_sub(6)
            .and_then(|close| div.get(end + 1..close))
            .is_some_and(|inner| inline_paragraph_runs(inner).is_some())
}

/// 이번에 붙인, 문단에 띄운 자리차지 표가 바깥 여백까지 차지하는 높이.
fn pasted_float_height(
    paragraph: &Paragraph,
    existing: &std::collections::HashSet<crate::document_core::TableTextReflowKey>,
) -> i32 {
    let heights = paragraph.controls.iter().map(|control| match control {
        Control::Table(table)
            if crate::renderer::float_placement::is_para_topbottom_float(&table.common)
                && !existing
                    .contains(&crate::document_core::TableTextReflowKey::from_table(table)) =>
        {
            i32::try_from(table.common.height)
                .unwrap_or(i32::MAX)
                .saturating_add(i32::from(table.outer_margin_top))
                .saturating_add(i32::from(table.outer_margin_bottom))
        }
        _ => 0,
    });
    heights.fold(0, i32::saturating_add)
}

/// 글로 바꾸어 버리는 파서 폴백과 누락된 개체를 순수 글로 오인하지 않는다.
fn is_text_only_html(html: &str) -> bool {
    if html.len() > DocumentCore::HTML_PASTE_MAX_BYTES
        || html
            .split("<!--")
            .skip(1)
            .any(|comment| comment.trim_start().starts_with("[data-hwpjson]"))
        || (html.contains("<!--sudal-clipboard:") && !html.contains("<!--sudal-text-fragment-->"))
    {
        return false;
    }
    let mut rest = html_fragment(html);
    let mut open = Vec::<String>::new();
    while let Some(start) = rest.find('<') {
        rest = &rest[start..];
        if let Some(comment) = rest.strip_prefix("<!--") {
            let Some((_, after)) = comment.split_once("-->") else {
                return false;
            };
            rest = after;
            continue;
        }
        let Some(end) = rest.find('>') else {
            return false;
        };
        let raw = &rest[1..end];
        if raw.starts_with(char::is_whitespace) || raw.contains('<') {
            return false;
        }
        let (closing, tag) = match raw.strip_prefix('/') {
            Some(tag) => (true, tag),
            None => (false, raw),
        };
        let name_end = tag
            .find(|c: char| c.is_whitespace() || c == '/')
            .unwrap_or(tag.len());
        let name = tag[..name_end].to_ascii_lowercase();
        if !matches!(
            name.as_str(),
            "p" | "div" | "span" | "b" | "strong" | "i" | "em" | "u" | "br"
        ) {
            return false;
        }
        // 인라인 서식이나 p 안의 블록은 파서가 글로 합쳐 문단 경계를 잃는다.
        if !closing
            && matches!(name.as_str(), "p" | "div")
            && open.iter().any(|parent| parent != "div")
        {
            return false;
        }
        let attrs = &tag[name_end..];
        let mut quote = None;
        for character in attrs.chars() {
            match quote {
                Some(current) if character == current => quote = None,
                None if matches!(character, '\'' | '"') => quote = Some(character),
                _ => {}
            }
        }
        if quote.is_some() {
            return false;
        }
        if closing {
            if !attrs.trim().is_empty() || open.pop().as_deref() != Some(name.as_str()) {
                return false;
            }
        } else if name != "br" {
            if attrs.trim_end().ends_with('/')
                || open.len() + 1 >= DocumentCore::HTML_PASTE_MAX_RECURSION_DEPTH as usize
            {
                return false;
            }
            open.push(name);
        }
        rest = &rest[end + 1..];
    }
    open.is_empty()
}

impl DocumentCore {
    /// 그림과 글 중 어떤 형식으로 붙일지 정할 때 실제 붙이기와 같은 본문을 읽는다.
    pub fn visible_clipboard_body(&self, html: &str) -> Result<String, HwpError> {
        visible_fragment(html).map(|(body, _)| body.into_owned())
    }

    /// HTML 을 파싱해 본문 캐럿 자리에 붙인다.
    ///
    /// `char_offset` 과 돌려주는 `charOffset` 은 캐럿의 논리 위치다 — 글자와 각주·미주·글자처럼
    /// 취급한 개체를 한 칸씩 센다(`getLogicalLength`·`navigateNextEditable` 과 같은 축).
    pub fn paste_html_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        char_offset: usize,
        html: &str,
    ) -> Result<String, HwpError> {
        self.html_paste_in_body = true;
        let pasted =
            self.paste_html_at_caret_native(section_idx, para_idx, char_offset, html, false);
        self.html_paste_in_body = false;
        pasted
    }

    /// 머리말·주석·캡션처럼 본문이 아닌 자리로 옮길 HTML을 임시 문서에 붙인다. 표를 글자처럼 둔다.
    pub fn paste_html_with_inline_tables_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        char_offset: usize,
        html: &str,
    ) -> Result<String, HwpError> {
        self.paste_html_at_caret_native(section_idx, para_idx, char_offset, html, false)
    }

    /// 순수 한 문단 HTML을 일반 입력과 같은 누름틀·논리 캐럿 경계로 붙인다.
    /// 반환 charOffset은 paste_internal_text_logical_native와 같은 글자 자리다.
    pub fn paste_html_text_logical_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        logical_offset: usize,
        html: &str,
    ) -> Result<String, HwpError> {
        let para = self
            .document
            .sections
            .get(section_idx)
            .and_then(|section| section.paragraphs.get(para_idx))
            .ok_or_else(|| HwpError::RenderError("붙일 본문 위치를 확인해 주세요".into()))?;
        if logical_offset > logical_paragraph_length(para) {
            return Err(HwpError::RenderError(
                "붙일 캐럿 위치를 확인해 주세요".into(),
            ));
        }
        if !is_text_only_html(html) {
            return Ok("{\"ok\":false,\"error\":\"not a text HTML fragment\"}".into());
        }
        self.paste_html_at_caret_native(section_idx, para_idx, logical_offset, html, true)
    }

    fn paste_html_at_caret_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        char_offset: usize,
        html: &str,
        text_only: bool,
    ) -> Result<String, HwpError> {
        if section_idx >= self.document.sections.len() {
            return Err(HwpError::RenderError(format!(
                "구역 {} 범위 초과",
                section_idx
            )));
        }
        if para_idx >= self.document.sections[section_idx].paragraphs.len() {
            return Err(HwpError::RenderError(format!(
                "문단 {} 범위 초과",
                para_idx
            )));
        }

        // HTML 파싱 → 문단 목록 생성
        let section = &self.document.sections[section_idx];
        let columns = Self::find_column_def_for_paragraph(&section.paragraphs, para_idx);
        let layout =
            PageLayoutInfo::from_page_def(&section.section_def.page_def, &columns, self.dpi);
        // 여러 단으로 이어지는 붙이기도 가장 좁은 단 안에 놓는다.
        let width = layout
            .column_areas
            .iter()
            .map(|area| area.width)
            .fold(f64::INFINITY, f64::min);
        let width = crate::renderer::px_to_hwpunit(width, self.dpi).max(1) as u32;
        let before = text_only.then(|| {
            (
                self.document.doc_info.clone(),
                self.document.bin_data_content.len(),
            )
        });
        let parsed_paras = self.parse_html_to_paragraphs(html, width)?;
        if let Some((doc_info, bin_count)) = before {
            if !super::clipboard::is_single_text_fragment(&parsed_paras) {
                self.document.doc_info = doc_info;
                crate::model::bin_data::remove_appended(&mut self.document, bin_count);
                self.rebuild_resolved_styles();
                return Ok("{\"ok\":false,\"error\":\"not a single text fragment\"}".into());
            }
        }
        if parsed_paras.is_empty() {
            return Ok("{\"ok\":false,\"error\":\"empty html\"}".to_string());
        }

        self.document.sections[section_idx].raw_stream = None;
        // 붙이기 전부터 캐럿 문단에 있던 표는 붙인 표와 구별한다.
        let existing_tables =
            Self::paragraph_table_keys(&self.document.sections[section_idx].paragraphs[para_idx]);

        let clip_count = parsed_paras.len();
        let first_inline_paragraph = Self::html_markup_len(html) <= Self::HTML_PASTE_MAX_BYTES
            && begins_with_inline_paragraph(html);

        if clip_count == 1 && parsed_paras[0].controls.is_empty() {
            // 단일 문단 텍스트 삽입 — 논리 위치를 글자 위치와 그 자리 개체의 앞뒤로 바꿔 넣는다.
            // 아래 다중 문단 경로의 split_at 도 논리 위치를 받는다.
            let clip_text = parsed_paras[0].text.clone();
            let clip_char_shapes = parsed_paras[0].char_shapes.clone();
            let clip_char_offsets = parsed_paras[0].char_offsets.clone();
            let new_chars = clip_text.chars().count();

            let para = &mut self.document.sections[section_idx].paragraphs[para_idx];
            let (text_offset, after_control) = logical_to_text_offset(para, char_offset);
            let text_offset = text_offset.min(para.text.chars().count());
            // 필드 경계에서는 활성 필드만 붙인 글을 품는다.
            let text_offset = if text_only {
                let inserted_at = text_offset.min(para.text.chars().count());
                super::text_editing::insert_body_text_with_field_affinity(
                    para,
                    self.active_field.as_ref(),
                    self.exited_field.as_ref(),
                    section_idx,
                    para_idx,
                    text_offset,
                    Some(char_offset),
                    &parsed_paras[0],
                );
                inserted_at
            } else {
                para.insert_text_at_caret(text_offset, &clip_text, after_control)
            };

            self.apply_clipboard_char_shapes(
                section_idx,
                para_idx,
                text_offset,
                &clip_char_shapes,
                &clip_char_offsets,
                new_chars,
            );

            // [Task #2299] 리셋 판별용 — reflow 이전 저장 흐름 end 캡처.
            let stored_end_for_reset = crate::renderer::composer::paragraph_flow_end(
                &self.document.sections[section_idx].paragraphs[para_idx],
            );
            self.reflow_paragraph(section_idx, para_idx);
            // [Task #2299] 삽입/변경 문단들의 vpos 를 흐름에 연결한다 — placeholder 를
            // 방치하면 이후 편집의 vpos 재계산이 저장 단/쪽 리셋으로 오인해 고착시킨다.
            let doc_hwp3_layout = self.document.layout_profile().hwp3_layout();
            crate::renderer::composer::recalculate_section_vpos(
                &mut self.document.sections[section_idx].paragraphs,
                para_idx,
                None,
                stored_end_for_reset,
                &self.styles,
                self.dpi,
                doc_hwp3_layout,
            );
            self.recompose_paragraph(section_idx, para_idx);
            self.paginate_if_needed();

            // 공개 붙이기는 논리 캐럿을, 글 조각 붙이기는 기존 계약대로 글자 위치를 돌려준다.
            let new_offset = if text_only {
                text_offset + new_chars
            } else {
                text_to_logical_offset(
                    &self.document.sections[section_idx].paragraphs[para_idx],
                    text_offset + new_chars,
                )
            };
            self.event_log.push(DocumentEvent::HtmlImported {
                section: section_idx,
                para: para_idx,
            });
            return Ok(format!(
                "{{\"ok\":true,\"paraIdx\":{},\"charOffset\":{}}}",
                para_idx, new_offset
            ));
        }

        // 글 없이 개체만 든 문단(표·단독 그림)이 있는지 확인한다.
        // 글 사이에 든 그림은 아래 다중 문단 경로가 글과 함께 캐럿 문단에 병합한다.
        let has_controls = parsed_paras.iter().enumerate().any(|(index, p)| {
            p.text.is_empty() && !p.controls.is_empty() && !(index == 0 && first_inline_paragraph)
        });

        if has_controls {
            // 컨트롤 포함 문단은 merge 불가 → 직접 삽입
            let right_half =
                self.document.sections[section_idx].paragraphs[para_idx].split_at(char_offset);

            // 현재 문단 (왼쪽 반)이 비어있으면 첫 번째 파싱 문단으로 대체
            let left_empty = self.document.sections[section_idx].paragraphs[para_idx]
                .text
                .is_empty();

            let insert_idx = if left_empty {
                let host = &mut self.document.sections[section_idx].paragraphs[para_idx];
                if host.controls.is_empty() {
                    // 빈 왼쪽 문단을 첫 번째 파싱 문단으로 대체
                    let replaced = std::mem::replace(host, parsed_paras[0].clone());
                    host.take_hidden_content(&replaced);
                } else {
                    // 구역 첫 문단처럼 구역·단 정의가 든 빈 문단을 갈아 끼우면 그 정의가 사라진다.
                    // 첫 파싱 문단을 병합하고 문단 모양만 그 문단을 따른다.
                    host.merge_from(&parsed_paras[0]);
                    host.para_shape_id = parsed_paras[0].para_shape_id;
                }
                let idx = para_idx + 1;
                for i in 1..clip_count {
                    self.document.sections[section_idx]
                        .paragraphs
                        .insert(idx + i - 1, parsed_paras[i].clone());
                }
                para_idx + clip_count
            } else {
                // 왼쪽 문단에 텍스트 → 파싱 문단들을 그 뒤에 삽입
                let idx = para_idx + 1;
                for i in 0..clip_count {
                    self.document.sections[section_idx]
                        .paragraphs
                        .insert(idx + i, parsed_paras[i].clone());
                }
                para_idx + 1 + clip_count
            };

            // 오른쪽 반에 글이나 개체가 있으면 새 문단으로 추가한다.
            // 글 없이 캐럿 뒤 그림·표만 든 오른쪽 반도 버리면 그 개체가 지워진다.
            let last_para_idx;
            let merge_point;
            if !right_half.text.is_empty() || !right_half.controls.is_empty() {
                self.document.sections[section_idx]
                    .paragraphs
                    .insert(insert_idx, right_half);
                last_para_idx = insert_idx;
                merge_point = 0;
            } else {
                last_para_idx = insert_idx - 1;
                // 마지막 문단이 컨트롤 문단이면 그 뒤 위치
                let last = &mut self.document.sections[section_idx].paragraphs[last_para_idx];
                last.take_hidden_content(&right_half);
                merge_point = last.text.chars().count();
            }

            for i in para_idx..=last_para_idx {
                let paragraph = &self.document.sections[section_idx].paragraphs[i];
                // 새 빈 블록 표에는 글줄을 합성하지 않고 공통 표 포맷 상자를 유지한다.
                if !crate::renderer::float_placement::is_unlined_table_host(paragraph) {
                    self.reflow_paragraph(section_idx, i);
                }
            }
            // [Task #2299] 삽입 문단들의 vpos 를 흐름에 연결한다 — 클론/placeholder
            // 좌표를 방치하면 이후 편집의 vpos 재계산이 저장 단/쪽 리셋으로 오인해
            // 고착시킨다. left_empty 면 host 자체가 클론이라 신규 구간에 포함한다.
            let fresh_start = if left_empty { para_idx } else { para_idx + 1 };
            let doc_hwp3_layout = self.document.layout_profile().hwp3_layout();
            // 띄운 표는 줄 높이에 들지 않는다. 표 상자를 임시 줄로 세워 뒤 문단이 한컴처럼 표 아래 자리를 갖게 한다.
            let boxes: Vec<usize> = (para_idx..=last_para_idx)
                .filter(|&index| {
                    let paragraph = &mut self.document.sections[section_idx].paragraphs[index];
                    let height = pasted_float_height(paragraph, &existing_tables);
                    if height > 0 {
                        let top = crate::renderer::composer::paragraph_flow_end(paragraph);
                        paragraph.line_segs.push(LineSeg {
                            vertical_pos: top.unwrap_or(0),
                            line_height: height,
                            text_height: height,
                            ..Default::default()
                        });
                    }
                    height > 0
                })
                .collect();
            let top = |para: &Paragraph| para.line_segs.first().map(|line| line.vertical_pos);
            let tops: Vec<_> = (self.document.sections[section_idx].paragraphs.iter())
                .map(top)
                .collect();
            crate::renderer::composer::recalculate_section_vpos(
                &mut self.document.sections[section_idx].paragraphs,
                para_idx,
                Some(fresh_start..last_para_idx + 1),
                None,
                &self.styles,
                self.dpi,
                doc_hwp3_layout,
            );
            if let Some(&first) = boxes.first() {
                let paragraphs = &mut self.document.sections[section_idx].paragraphs;
                for &index in &boxes {
                    paragraphs[index].line_segs.pop();
                }
                // 줄을 넣은 표처럼 옮긴 문단을 표시한다. 저장할 때 표가 끝난 쪽에서 잰 자리로 적는다.
                for (para, old) in paragraphs.iter_mut().zip(tops).skip(first + 1) {
                    para.stored_flow_shifted |= top(para) != old;
                }
            }

            self.mark_pasted_tables_reflowed(
                section_idx,
                para_idx..=last_para_idx,
                &existing_tables,
            )?;
            // 선택적 재구성: 원본 문단 재구성 + 삽입 문단 composed 추가
            self.recompose_paragraph(section_idx, para_idx);
            // 역순(.rev()) 삽입은 composed 길이가 paragraphs 보다 짧은 시점에
            // index > len 으로 panic(문단+표 혼합 붙여넣기) 하고, panic 이 안 나도 기존/신규 항목이
            // 교차돼 composed[i] != paragraphs[i] 가 된다. 텍스트 분기(아래)와 같이 정방향으로 append.
            for i in para_idx + 1..=last_para_idx {
                self.insert_composed_paragraph(section_idx, i);
            }
            self.paginate_if_needed();

            self.event_log.push(DocumentEvent::HtmlImported {
                section: section_idx,
                para: para_idx,
            });
            return Ok(format!(
                "{{\"ok\":true,\"paraIdx\":{},\"charOffset\":{}}}",
                last_para_idx, merge_point
            ));
        }

        // 다중 문단 삽입 (컨트롤 없는 텍스트만)
        let right_half =
            self.document.sections[section_idx].paragraphs[para_idx].split_at(char_offset);

        // 인라인 문단 표시가 있는 조각만 빈 본문 호스트의 문단 모양을 따른다.
        let host = &mut self.document.sections[section_idx].paragraphs[para_idx];
        if host.text.is_empty()
            && right_half.text.is_empty()
            && right_half.controls.is_empty()
            && host
                .controls
                .iter()
                .all(|control| matches!(control, Control::SectionDef(_) | Control::ColumnDef(_)))
            && first_inline_paragraph
        {
            host.para_shape_id = parsed_paras[0].para_shape_id;
        }

        self.document.sections[section_idx].paragraphs[para_idx].merge_from(&parsed_paras[0]);

        let mut insert_idx = para_idx + 1;
        for i in 1..clip_count {
            self.document.sections[section_idx]
                .paragraphs
                .insert(insert_idx, parsed_paras[i].clone());
            insert_idx += 1;
        }

        let last_para_idx = insert_idx - 1;
        // 표시한 인라인 조각의 끝 문단에 기존 오른쪽 글을 잇는 경우 원문 문단 모양을 유지한다.
        if first_inline_paragraph
            && last_para_idx != para_idx
            && (!right_half.text.is_empty() || !right_half.controls.is_empty())
        {
            self.document.sections[section_idx].paragraphs[last_para_idx].para_shape_id =
                right_half.para_shape_id;
            self.document.sections[section_idx].paragraphs[last_para_idx].style_id =
                right_half.style_id;
        }
        let merge_point =
            self.document.sections[section_idx].paragraphs[last_para_idx].merge_from(&right_half);

        for i in para_idx..=last_para_idx {
            self.reflow_paragraph(section_idx, i);
        }
        // [Task #2299] 삽입/변경 문단들의 vpos 를 흐름에 연결한다 — placeholder 를
        // 방치하면 이후 편집의 vpos 재계산이 저장 단/쪽 리셋으로 오인해 고착시킨다.
        let doc_hwp3_layout = self.document.layout_profile().hwp3_layout();
        crate::renderer::composer::recalculate_section_vpos(
            &mut self.document.sections[section_idx].paragraphs,
            para_idx,
            Some(para_idx + 1..last_para_idx + 1),
            None,
            &self.styles,
            self.dpi,
            doc_hwp3_layout,
        );

        self.mark_pasted_tables_reflowed(section_idx, para_idx..=last_para_idx, &existing_tables)?;
        // 선택적 재구성: 원본 문단 재구성 + 삽입 문단 composed 추가
        self.recompose_paragraph(section_idx, para_idx);
        for i in para_idx + 1..=last_para_idx {
            self.insert_composed_paragraph(section_idx, i);
        }
        self.paginate_if_needed();

        self.event_log.push(DocumentEvent::HtmlImported {
            section: section_idx,
            para: para_idx,
        });
        Ok(format!(
            "{{\"ok\":true,\"paraIdx\":{},\"charOffset\":{}}}",
            last_para_idx, merge_point
        ))
    }

    fn paragraph_table_keys(
        paragraph: &Paragraph,
    ) -> std::collections::HashSet<crate::document_core::TableTextReflowKey> {
        paragraph
            .controls
            .iter()
            .filter_map(|control| match control {
                Control::Table(table) => {
                    Some(crate::document_core::TableTextReflowKey::from_table(table))
                }
                _ => None,
            })
            .collect()
    }

    /// HTML에서 만든 표의 칸 글은 rhwp가 짠 줄이다. 셀 편집처럼 재조판한 표로 등록해
    /// 저장 때 넘친 높이를 표 크기에 적는다. 붙이기 전부터 있던 표는 건드리지 않는다.
    fn mark_pasted_tables_reflowed(
        &mut self,
        section_idx: usize,
        paragraphs: std::ops::RangeInclusive<usize>,
        existing: &std::collections::HashSet<crate::document_core::TableTextReflowKey>,
    ) -> Result<(), HwpError> {
        for para_idx in paragraphs {
            let pasted: Vec<usize> = self.document.sections[section_idx].paragraphs[para_idx]
                .controls
                .iter()
                .enumerate()
                .filter_map(|(index, control)| match control {
                    Control::Table(table)
                        if !existing.contains(
                            &crate::document_core::TableTextReflowKey::from_table(table),
                        ) =>
                    {
                        Some(index)
                    }
                    _ => None,
                })
                .collect();
            for control_idx in pasted {
                self.mark_table_text_reflowed_after_edit(section_idx, para_idx, control_idx)?;
            }
        }
        Ok(())
    }

    /// 셀에 붙일 문단의 글 폭. 한컴처럼 그림(data: URL)과 표도 셀 안에 넣고, 표는 이 폭에 맞춰 만든다.
    /// 셀을 찾지 못하면(글상자 글 등) 본문 기본 폭을 쓴다.
    fn html_cell_width(table: Option<&crate::model::table::Table>, cell_idx: usize) -> u32 {
        table
            .and_then(|table| {
                Self::table_cell_reflow_metrics(table)
                    .get(cell_idx)
                    .copied()
            })
            .map_or(42520, |metrics| {
                metrics
                    .width
                    .saturating_sub(metrics.horizontal_padding)
                    .max(1) as u32
            })
    }

    /// 각주·미주에 붙일 문단. 한/글 12.30처럼 다른 문서에서 복사한 그림도 주석에 넣는다. 글자처럼 둔 그림은
    /// 글자처럼, 떠 있는 그림은 떠 있는 채 문단 세로·단 가로 기준 자리 0에 둔다. 표 같은 다른 개체가 든
    /// HTML은 문서를 그대로 두고 거절한다.
    fn parse_html_to_note_paragraphs(&mut self, html: &str) -> Result<Vec<Paragraph>, HwpError> {
        let doc_info = self.document.doc_info.clone();
        let bin_count = self.document.bin_data_content.len();
        let mut parsed_paras = self.parse_html_to_paragraphs(html, 42520)?;
        if parsed_paras.iter().any(|paragraph| {
            paragraph
                .controls
                .iter()
                .any(|control| !matches!(control, Control::Picture(_)))
        }) {
            self.document.doc_info = doc_info;
            crate::model::bin_data::remove_appended(&mut self.document, bin_count);
            self.rebuild_resolved_styles();
            return Err(HwpError::RenderError(
                "주석에는 글과 그림만 붙일 수 있습니다".into(),
            ));
        }
        super::clipboard::place_floats_for_note(&mut parsed_paras);
        Ok(parsed_paras)
    }

    /// HTML 문자열을 파싱하여 셀 내부 캐럿 위치에 삽입한다. 셀 캐럿 `char_offset` 은 글자 위치다.
    pub fn paste_html_in_cell_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        control_idx: usize,
        cell_idx: usize,
        cell_para_idx: usize,
        char_offset: usize,
        html: &str,
    ) -> Result<String, HwpError> {
        let width = Self::html_cell_width(
            match self
                .document
                .sections
                .get(section_idx)
                .and_then(|section| section.paragraphs.get(parent_para_idx))
                .and_then(|para| para.controls.get(control_idx))
            {
                Some(Control::Table(table)) => Some(table),
                _ => None,
            },
            cell_idx,
        );
        let mut parsed_paras = self.parse_html_to_paragraphs(html, width)?;
        // 셀 안에 떠 있는 개체는 주석처럼 그 셀 문단 세로·단 가로 기준 자리 0에 둔다.
        super::clipboard::place_floats_for_note(&mut parsed_paras);
        if parsed_paras.is_empty() {
            return Ok("{\"ok\":false,\"error\":\"empty html\"}".to_string());
        }

        let before_object = self.paste_before_object;
        let (last_para_idx, merge_point) = {
            let section =
                self.document.sections.get_mut(section_idx).ok_or_else(|| {
                    HwpError::RenderError(format!("구역 {} 범위 초과", section_idx))
                })?;
            section.raw_stream = None;
            let para = section.paragraphs.get_mut(parent_para_idx).ok_or_else(|| {
                HwpError::RenderError(format!("문단 {} 범위 초과", parent_para_idx))
            })?;
            let control = para.controls.get_mut(control_idx).ok_or_else(|| {
                HwpError::RenderError(format!("컨트롤 {} 범위 초과", control_idx))
            })?;
            let table = match control {
                Control::Table(t) => t,
                _ => return Err(HwpError::RenderError("표가 아님".to_string())),
            };
            let cell_paras = &mut table
                .cells
                .get_mut(cell_idx)
                .ok_or_else(|| HwpError::RenderError(format!("셀 {} 범위 초과", cell_idx)))?
                .paragraphs;
            Self::paste_paragraphs_into_cell_paragraphs(
                cell_paras,
                cell_para_idx,
                CellCaret::Text(char_offset),
                &parsed_paras,
                before_object,
            )?
        };

        for i in cell_para_idx..=last_para_idx {
            self.reflow_cell_paragraph(section_idx, parent_para_idx, control_idx, cell_idx, i);
        }
        self.recalculate_cell_paragraph_vpos_native(
            section_idx,
            parent_para_idx,
            control_idx,
            cell_idx,
            cell_para_idx,
            None,
        );
        self.reflow_html_cell_host(section_idx, parent_para_idx, control_idx);
        self.mark_cell_control_dirty(section_idx, parent_para_idx, control_idx);
        self.mark_section_dirty(section_idx);
        self.paginate_if_needed();

        self.event_log.push(DocumentEvent::HtmlImported {
            section: section_idx,
            para: parent_para_idx,
        });
        Ok(format!(
            "{{\"ok\":true,\"cellParaIdx\":{},\"charOffset\":{}}}",
            last_para_idx, merge_point
        ))
    }

    /// HTML 문자열을 파싱하여 cellPath가 가리키는 중첩 표 셀에 삽입한다.
    pub fn paste_html_in_cell_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        char_offset: usize,
        html: &str,
    ) -> Result<String, HwpError> {
        self.paste_html_in_cell_by_path_at(
            section_idx,
            parent_para_idx,
            path,
            CellCaret::Text(char_offset),
            html,
        )
    }

    /// HTML을 cellPath가 가리키는 셀 문단의 논리 캐럿에 붙인다. 수식 같은 글자처럼 취급한 개체
    /// 바로 뒤 자리면 그 뒤에 붙인다.
    pub fn paste_html_in_cell_by_path_logical_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        logical_offset: usize,
        html: &str,
    ) -> Result<String, HwpError> {
        self.paste_html_in_cell_by_path_at(
            section_idx,
            parent_para_idx,
            path,
            CellCaret::Logical(logical_offset),
            html,
        )
    }

    fn paste_html_in_cell_by_path_at(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[(usize, usize, usize)],
        caret: CellCaret,
        html: &str,
    ) -> Result<String, HwpError> {
        if path.is_empty() {
            return Err(HwpError::RenderError("경로가 비어있습니다".to_string()));
        }

        let parsed_paras = if self.path_terminates_at_note(section_idx, parent_para_idx, path) {
            self.parse_html_to_note_paragraphs(html)?
        } else {
            let width = Self::html_cell_width(
                self.resolve_table_by_path(section_idx, parent_para_idx, path)
                    .ok(),
                path[path.len() - 1].1,
            );
            let mut parsed = self.parse_html_to_paragraphs(html, width)?;
            super::clipboard::place_floats_for_note(&mut parsed);
            parsed
        };
        if parsed_paras.is_empty() {
            return Ok("{\"ok\":false,\"error\":\"empty html\"}".to_string());
        }

        let cell_para_idx = path[path.len() - 1].2;
        let before_object = self.paste_before_object;
        let (last_para_idx, merge_point) = {
            let cell_paras =
                self.get_cell_paragraphs_mut_by_path(section_idx, parent_para_idx, path)?;
            Self::paste_paragraphs_into_cell_paragraphs(
                cell_paras,
                cell_para_idx,
                caret,
                &parsed_paras,
                before_object,
            )?
        };

        let outer_ctrl = path[0].0;
        for i in cell_para_idx..=last_para_idx {
            self.reflow_cell_paragraph_by_path(section_idx, parent_para_idx, path, i);
        }
        self.recalculate_cell_paragraph_vpos_by_path(
            section_idx,
            parent_para_idx,
            path,
            cell_para_idx,
            None,
        );
        self.reflow_html_cell_host(section_idx, parent_para_idx, outer_ctrl);
        self.mark_cell_control_dirty(section_idx, parent_para_idx, outer_ctrl);
        self.document.sections[section_idx].raw_stream = None;
        self.mark_section_dirty(section_idx);
        self.paginate_if_needed();

        self.event_log.push(DocumentEvent::HtmlImported {
            section: section_idx,
            para: parent_para_idx,
        });
        Ok(format!(
            "{{\"ok\":true,\"cellParaIdx\":{},\"charOffset\":{}}}",
            last_para_idx, merge_point
        ))
    }

    // === HTML 파서 ===

    /// HTML 문자열을 파싱하여 Paragraph 목록을 생성한다.
    /// `<div>`/`<p><table>` 재귀 하강 깊이 상한. Gmail 등 웹메일 클립보드는 서명·본문을
    /// 감싸는 wrapper `<div>`가 수십 겹인 경우가 흔하다(예: 실사용 리포트 — 서명 블록 하나에
    /// `</div>` 8개 이상 연속). 이 깊이만큼 매번 `find_closing_tag_chars`로 전체 구간을
    /// 다시 훑고 재귀하므로, 깊이가 무제한이면 붙여넣기 한 번이 브라우저를 "응답 없음"으로
    /// 멈춰 세울 만큼 느려진다(실사용 확인). 이 상한을 넘으면 태그 트리 파싱을 포기하고
    /// 태그만 제거한 평문 문단으로 폴백한다 — 서식은 잃어도 붙여넣기 자체는 항상 끝난다.
    const HTML_PASTE_MAX_RECURSION_DEPTH: u32 = 16;

    /// 파싱을 시도할 최대 HTML 바이트 크기. 이보다 크면 태그 트리 파싱 없이 평문으로
    /// 폴백한다 — 크기 자체가 계산량의 또 다른 축이라 깊이 상한과 별개로 방어한다.
    /// 400,000 은 실사용 한글 문서에 너무 빡빡하다 — 실측한 6쪽짜리 문서 하나가
    /// 정리 후 399,057바이트로 상한 바로 아래였고, 그림을 넣거나 문단이 조금만 늘면 넘겨
    /// 표·문단·그림이 통째로 평문이 됐다(실사용 신고). 실측 파싱 시간은 이 크기에서 1초 남짓이라
    /// 2MB(= 한글 본문 약 70만 자)로 올린다. data: URI 페이로드는 아래에서 따로 제외한다.
    const HTML_PASTE_MAX_BYTES: usize = 2_000_000;

    pub(crate) fn parse_html_to_paragraphs(
        &mut self,
        html: &str,
        width: u32,
    ) -> Result<Vec<Paragraph>, HwpError> {
        let (content, discard_empty_fallback) = visible_fragment(html)?;
        let html = content.as_ref();
        let metadata_count = crate::document_core::html_table_import::validate_html_common(html)?;
        let doc_info = self.document.doc_info.clone();
        let bin_count = self.document.bin_data_content.len();
        let result = self
            .parse_html_to_paragraphs_at_depth(html, 0, width)
            .and_then(|mut paragraphs| {
                // 한컴 12.30은 본문보다 넓은 표를 거절하지 않고 표 폭 그대로 본문 밖으로 넘겨 붙인다.
                let mut parsed_count = 0;
                crate::model::identity::walk::walk(&mut paragraphs, |node| {
                    if let crate::model::identity::walk::Node::Control(control) = node {
                        let (common, kind) = match control {
                            Control::Table(table) => (&mut table.common, 0x7462_6c20),
                            Control::Picture(picture) => (&mut picture.common, 0x6773_6f20),
                            Control::Equation(eq) => {
                                (&mut eq.common, crate::parser::tags::CTRL_EQUATION)
                            }
                            _ => return Ok(()),
                        };
                        if common.ctrl_id
                            == crate::document_core::html_table_import::HTML_COMMON_CTRL_MARKER
                        {
                            common.ctrl_id = kind;
                            parsed_count += 1;
                        }
                    }
                    Ok(())
                })?;
                // 표시 없는 외부 개체와 구분해 원문 개체의 누락·중복을 확인한다.
                if parsed_count != metadata_count {
                    return Err(HwpError::RenderError(
                        "개체를 모두 붙이지 못했습니다".into(),
                    ));
                }
                if metadata_count > 0 {
                    super::clone_identity::reidentify_clipboard(&self.document, &mut paragraphs)?;
                }
                // 읽을 수 없는 개체나 브라우저가 덧붙인 줄만 남으면 선택을 지우지 않고 평문으로 이어지게 한다.
                if matches!(paragraphs.as_slice(),[p] if p.text.is_empty() && p.controls.is_empty())
                    || (discard_empty_fallback
                        && paragraphs
                            .iter()
                            .all(|p| p.text.trim().is_empty() && p.controls.is_empty()))
                {
                    paragraphs.clear();
                }
                Ok(paragraphs)
            });
        if !matches!(&result, Ok(paragraphs) if !paragraphs.is_empty()) {
            self.document.doc_info = doc_info;
            crate::model::bin_data::remove_appended(&mut self.document, bin_count);
            self.rebuild_resolved_styles();
        }
        result
    }

    /// 크기 상한은 **태그 트리 복잡도**를 막으려는 것이므로 `data:` URI 로 실린
    /// 그림 바이트는 빼고 잰다. 안 그러면 그림이 있는 문서는 상한을 넘겨 평문으로 폴백해
    /// 표·문단·그림이 통째로 사라진다(한글 붙여넣기 실사용 신고 2026-09-03, 602KB 중 242KB 가 그림).
    fn html_markup_len(html: &str) -> usize {
        let mut payload = 0usize;
        let mut rest = html;
        while let Some(idx) = rest.find("data:") {
            let after = &rest[idx..];
            let end = after.find(['"', '\'', ' ', '>']).unwrap_or(after.len());
            payload += end;
            rest = &after[end..];
            if rest.is_empty() {
                break;
            }
        }
        html.len().saturating_sub(payload)
    }

    pub(crate) fn parse_html_to_paragraphs_at_depth(
        &mut self,
        html: &str,
        depth: u32,
        width: u32,
    ) -> Result<Vec<Paragraph>, HwpError> {
        if depth >= Self::HTML_PASTE_MAX_RECURSION_DEPTH
            || Self::html_markup_len(html) > Self::HTML_PASTE_MAX_BYTES
        {
            if html_fragment(html)
                .to_ascii_lowercase()
                .contains("data-rhwp-common-")
            {
                return Err(HwpError::RenderError(
                    "개체를 보존하기에는 HTML 조각이 너무 큽니다".into(),
                ));
            }
            let mut fallback_paragraphs = Vec::new();
            self.flush_text_to_paragraphs(
                &mut fallback_paragraphs,
                &html_strip_tags(html_fragment(html)),
            );
            return Ok(fallback_paragraphs);
        }

        let mut paragraphs: Vec<Paragraph> = Vec::new();

        // <!--StartFragment-->...<!--EndFragment--> 영역 추출 (없으면 전체 사용)
        let content = html_fragment(html);

        // 최상위 태그 파싱
        let mut pos = 0;
        let chars: Vec<char> = content.chars().collect();
        let len = chars.len();
        // 블록 밖 인라인 구간: 글과 <span>·<b> 등 서식 태그 원문
        let mut pending_text = String::new();
        let mut line_break = false;

        while pos < len {
            if chars[pos] == '<' {
                // 태그 시작
                let tag_start = pos;
                let tag_end = find_char(&chars, pos, '>');
                if tag_end >= len {
                    break;
                }

                let tag_str: String = chars[tag_start..=tag_end].iter().collect();
                let tag_lower = tag_str.to_lowercase();

                if opens_tag(&tag_lower, "table") {
                    self.flush_inline_run(&mut paragraphs, &mut pending_text);

                    // 표 전체 추출
                    let table_end = find_closing_tag_chars(&chars, pos, "table");
                    let table_html: String = chars[tag_start..table_end.min(len)].iter().collect();
                    if depth == 0 {
                        self.parse_table_html(&mut paragraphs, &table_html, width)?;
                    } else {
                        self.parse_table_html_at_depth(
                            &mut paragraphs,
                            &table_html,
                            width,
                            depth,
                            None,
                        )?;
                    }
                    pos = table_end;
                    continue;
                } else if opens_tag(&tag_lower, "img") {
                    self.flush_inline_run(&mut paragraphs, &mut pending_text);

                    self.parse_img_html(&mut paragraphs, &tag_str);
                    pos = tag_end + 1;
                    continue;
                } else if let Some(name) = ["p", "pre"]
                    .into_iter()
                    .find(|name| opens_tag(&tag_lower, name))
                {
                    self.flush_inline_run(&mut paragraphs, &mut pending_text);

                    // <p> 블록 추출
                    let p_content_start = tag_end + 1;
                    let p_end = find_closing_tag_chars(&chars, pos, name);
                    let p_inner: String = chars[p_content_start..p_end.min(len)].iter().collect();
                    // </p> 태그 제거
                    let close_tag = format!("</{name}>");
                    let p_inner = if let Some(idx) = p_inner.to_ascii_lowercase().rfind(&close_tag)
                    {
                        &p_inner[..idx]
                    } else {
                        &p_inner
                    };

                    // <pre> 의 줄바꿈은 글이다. 여는 태그 바로 뒤와 맨 끝의 하나는 HTML 이 보이지 않게 한다.
                    let pre;
                    let p_inner = if name == "pre" {
                        pre = p_inner.replace("\r\n", "\n");
                        let text = pre.strip_prefix('\n').unwrap_or(&pre);
                        text.strip_suffix('\n').unwrap_or(text)
                    } else {
                        p_inner
                    };

                    // <p> 내부에 <table>이 있으면 재귀적으로 처리
                    if find_open_tag(p_inner, 0, &["table"]).is_some() {
                        let sub_paras =
                            self.parse_html_to_paragraphs_at_depth(p_inner, depth + 1, width)?;
                        paragraphs.extend(sub_paras);
                        pos = p_end;
                        continue;
                    }

                    let para_style = parse_inline_style(&tag_str);
                    let para_shape_id = self.css_to_para_shape_id(&para_style);

                    let mut para = Paragraph::default();
                    para.para_shape_id = para_shape_id;
                    self.parse_inline_content(&mut para, p_inner, &para_style);
                    paragraphs.push(para);

                    pos = p_end;
                    continue;
                } else if opens_tag(&tag_lower, "div") {
                    self.flush_inline_run(&mut paragraphs, &mut pending_text);
                    // div 내부의 콘텐츠를 재귀적으로 처리
                    let div_content_start = tag_end + 1;
                    let div_end = find_closing_tag_chars(&chars, pos, "div");
                    let Some(div_chars) = chars.get(div_content_start..div_end.min(len)) else {
                        pos = tag_end + 1;
                        continue;
                    };
                    let div_inner: String = div_chars.iter().collect();
                    let div_closed = div_inner.to_lowercase().ends_with("</div>");
                    let div_inner = if div_closed {
                        &div_inner[..div_inner.len() - 6]
                    } else if let Some(idx) = div_inner.rfind("</div>") {
                        &div_inner[..idx]
                    } else {
                        &div_inner
                    };

                    if matches!(
                        extract_html_attr(&tag_str, "data-rhwp-paragraph").as_deref(),
                        Some("inline" | "objects")
                    ) && div_closed
                    {
                        if let Some(runs) = inline_paragraph_runs(div_inner) {
                            let css = parse_inline_style(&tag_str);
                            let mut para = Paragraph::default();
                            para.para_shape_id = self.css_to_para_shape_id(&css);
                            for (table, run) in runs {
                                if table {
                                    // 아직 문서에 넣지 않은 앞선 표도 개체 번호 할당에서 예약한다.
                                    let parsed_count = paragraphs.len();
                                    let para_shape_id = para.para_shape_id;
                                    paragraphs.push(para);
                                    // 앱이 글줄에 든 표로 적은 것이다. 배치 속성이 없어도 글자처럼 둔다.
                                    let in_body =
                                        std::mem::replace(&mut self.html_paste_in_body, false);
                                    let parsed = self.parse_table_html_at_depth(
                                        &mut paragraphs,
                                        &run,
                                        width,
                                        depth,
                                        Some(para_shape_id),
                                    );
                                    self.html_paste_in_body = in_body;
                                    parsed?;
                                    if paragraphs.len() != parsed_count + 2 {
                                        return Err(HwpError::RenderError(
                                            "문단 안 표의 내용이 올바르지 않습니다".to_string(),
                                        ));
                                    }
                                    let table_para = paragraphs.pop().unwrap();
                                    para = paragraphs.pop().unwrap();
                                    para.merge_from(&table_para);
                                } else {
                                    let mut inline = Paragraph::default();
                                    self.parse_inline_content(&mut inline, &run, &css);
                                    para.merge_from(&inline);
                                }
                            }
                            paragraphs.push(para);
                            pos = div_end;
                            continue;
                        }
                    }
                    let sub_paras =
                        self.parse_html_to_paragraphs_at_depth(div_inner, depth + 1, width)?;
                    paragraphs.extend(sub_paras);
                    pos = div_end;
                    continue;
                } else if opens_tag(&tag_lower, "ul") || opens_tag(&tag_lower, "ol") {
                    // [Gmail 등 웹메일 서명 붙여넣기가 raw 태그로 나오던 결함] 목록 태그
                    // 자체는 컨테이너일 뿐이라 <div>처럼 내부를 재귀 처리한다 — <li> 각각이
                    // 실제 항목 문단이 된다.
                    self.flush_inline_run(&mut paragraphs, &mut pending_text);
                    let list_tag_name = if opens_tag(&tag_lower, "ul") {
                        "ul"
                    } else {
                        "ol"
                    };
                    let list_content_start = tag_end + 1;
                    let list_end = find_closing_tag_chars(&chars, pos, list_tag_name);
                    let list_inner: String = chars[list_content_start..list_end.min(len)]
                        .iter()
                        .collect();
                    let close_marker = format!("</{list_tag_name}>");
                    let list_inner = if let Some(idx) = list_inner.rfind(&close_marker) {
                        &list_inner[..idx]
                    } else {
                        &list_inner
                    };
                    let sub_paras =
                        self.parse_html_to_paragraphs_at_depth(list_inner, depth + 1, width)?;
                    paragraphs.extend(sub_paras);
                    pos = list_end;
                    continue;
                } else if opens_tag(&tag_lower, "li") {
                    // <li> 내부 전체(중첩 span/strong 등 포함)를 한 문단으로 묶어
                    // parse_inline_content 로 서식까지 보존해 파싱하고, 글머리 기호를
                    // 앞에 붙인다. 표 없는 최상위 <p> 처리와 동일한 패턴.
                    self.flush_inline_run(&mut paragraphs, &mut pending_text);
                    let li_content_start = tag_end + 1;
                    let li_end = find_closing_tag_chars(&chars, pos, "li");
                    let li_inner: String =
                        chars[li_content_start..li_end.min(len)].iter().collect();
                    let li_inner = if let Some(idx) = li_inner.rfind("</li>") {
                        &li_inner[..idx]
                    } else {
                        &li_inner
                    };
                    let mut para = Paragraph::default();
                    self.parse_inline_content(&mut para, li_inner, &parse_inline_style(&tag_str));
                    // 그림만 든 항목도 버리지 않는다 — 버리면 등록한 그림 데이터만 문서에 남는다.
                    if !para.text.trim().is_empty() || !para.controls.is_empty() {
                        para.text = format!("• {}", para.text);
                        // 글머리 기호("• ")만큼 글자 위치와 스타일 구간을 오른쪽으로 민다.
                        // 다시 세지 않고 밀어야 글 사이 그림의 자리(8칸 갭)가 남는다.
                        // start_pos 는 UTF-16 코드유닛 단위(char_offsets 와 동일 축).
                        let bullet_len = "• ".encode_utf16().count() as u32;
                        para.char_offsets = (0..bullet_len)
                            .chain(para.char_offsets.iter().map(|off| off + bullet_len))
                            .collect();
                        para.char_count += bullet_len;
                        for cs in &mut para.char_shapes {
                            cs.start_pos += bullet_len;
                        }
                        paragraphs.push(para);
                    }
                    pos = li_end;
                    continue;
                } else if opens_tag(&tag_lower, "br") {
                    line_break = true;
                    // <br> → 문단 구분. 서식 태그만 든 구간(<b><br></b>)도 빈 줄이다.
                    let blank = pending_text.is_empty() || pending_text.contains('<');
                    let reopen = open_format_tags(&pending_text);
                    let before = paragraphs.len();
                    self.flush_inline_run(&mut paragraphs, &mut pending_text);
                    if blank && paragraphs.len() == before {
                        paragraphs.push(Paragraph::default());
                    }
                    // <b>가<br>나</b> 의 "나" 도 굵게 남도록 열린 서식을 다음 줄에 다시 연다.
                    pending_text = reopen;
                    pos = tag_end + 1;
                    continue;
                } else if opens_tag(&tag_lower, "span") {
                    // Chrome 은 문단 중간부터 고른 글을 <p> 없이 <span style>·<b style> 로 쓴다.
                    // 서식 태그를 앞뒤 글과 한 인라인 구간에 모아 한 문단으로 읽는다.
                    // span 은 안쪽 그림까지 통째로 넣는다.
                    let span_end = find_closing_tag_chars(&chars, pos, "span");
                    pending_text.extend(&chars[pos..span_end.min(len)]);
                    pos = span_end;
                    continue;
                } else if inline_format_tag(&tag_lower).is_some() {
                    pending_text.push_str(&tag_str);
                    pos = tag_end + 1;
                    continue;
                } else if tag_lower.starts_with("</") {
                    // 닫는 태그 무시
                    pos = tag_end + 1;
                    continue;
                } else {
                    // 기타 태그 무시
                    pos = tag_end + 1;
                    continue;
                }
            } else {
                // 일반 텍스트
                pending_text.push(chars[pos]);
                pos += 1;
            }
        }

        // 남은 텍스트 처리
        self.flush_inline_run(&mut paragraphs, &mut pending_text);
        // 바깥 조각에 줄바꿈만 있을 때는 마지막 줄도 남긴다. div 안의 빈 줄은 이미 문단 하나다.
        if depth == 0
            && line_break
            && paragraphs
                .iter()
                .all(|p| p.text.is_empty() && p.controls.is_empty())
        {
            paragraphs.push(Paragraph::default());
        }

        // 빈 결과 시 최소 처리 — flush_text_to_paragraphs 재사용으로 줄바꿈 분리와
        // 긴 줄 강제 절단(FLUSH_LINE_CHAR_CAP)을 여기도 동일하게 적용한다.
        // flush_text_to_paragraphs 가 자체적으로 decode_html_entities 를 수행하므로,
        // 여기서는 태그만 벗긴 원문(html_strip_tags)을 넘겨 엔티티 이중 디코딩을 피한다.
        if paragraphs.is_empty() {
            let stripped = html_strip_tags(content);
            if !stripped.trim().is_empty() {
                self.flush_text_to_paragraphs(&mut paragraphs, &stripped);
            }
        }

        // 표·그림 앵커와 줄바꿈으로 만든 빈 문단도 저장본과 같은 기본 글자 모양을 쓴다.
        for para in &mut paragraphs {
            if para.text.is_empty() && para.char_shapes.is_empty() {
                para.set_single_char_shape(self.css_to_char_shape_id(""));
            }
        }

        Ok(paragraphs)
    }

    /// 개행이 전혀 없는 한 "줄"을 이 길이(문자 수) 단위로 강제 절단해 별도 문단으로 만든다.
    ///
    /// [붙여넣기 화면 겹침 방지] 웹페이지 렌더 결과가 아니라 원본 소스(view-source 등)를
    /// 통째로 복사하면, 내부 텍스트에 실제 개행 문자가 전혀 없는 경우(예: 한 줄짜리 최소화
    /// JS/JSON 블록)가 있다 — 실사용 확인: Daum 홈페이지 전체 소스(HTML 598KB) 붙여넣기가
    /// 개행 없는 50만자 이상 단일 문단을 만들어 화면이 겹쳐 보이는 결과로 이어졌다. 문단
    /// 하나가 이 정도로 크면 줄바꿈 계산 등 조판 경로가 원래 가정하지 않은 크기라 무너진다.
    const FLUSH_LINE_CHAR_CAP: usize = 4000;

    /// 블록 밖 인라인 구간을 문단으로 만들고 비운다.
    /// 서식 태그가 있으면 `<p>` 안처럼 한 문단으로 읽어 서식을 살린다.
    /// 글뿐이면 종전처럼 줄마다 문단을 나눈다.
    fn flush_inline_run(&mut self, paragraphs: &mut Vec<Paragraph>, run: &mut String) {
        let run = std::mem::take(run);
        // 글 속 '<' 는 엔티티로 남으므로 '<' 가 있으면 서식 태그가 든 구간이다.
        if !run.contains('<') {
            self.flush_text_to_paragraphs(paragraphs, &run);
            return;
        }
        let mut para = Paragraph::default();
        self.parse_inline_content(&mut para, run.trim(), "");
        if !para.text.trim().is_empty() || !para.controls.is_empty() {
            // HTML 태그 분기도 plain paste와 같은 문자 수 제한을 지킨다.
            // 모델 분할은 UTF-16 서식 원점과 그림 소유를 함께 옮긴다.
            while para.text.chars().count() > Self::FLUSH_LINE_CHAR_CAP {
                let positions = para.control_text_positions();
                let pictures_before_cut = positions
                    .iter()
                    .filter(|position| **position < Self::FLUSH_LINE_CHAR_CAP)
                    .count();
                let pictures_at_cut = positions
                    .iter()
                    .filter(|position| **position == Self::FLUSH_LINE_CHAR_CAP)
                    .count();
                let mut tail = para.split_at(Self::FLUSH_LINE_CHAR_CAP + pictures_before_cut);
                // split_at의 문자 원점 뒤로 이동한 경계 그림은 새 문단 선두의
                // 확장 제어문자 공간을 보유해야 한다. 그림 수는 이미 char_count에 있다.
                tail.reserve_leading_extended_control_slots(pictures_at_cut);
                paragraphs.push(para);
                para = tail;
            }
            paragraphs.push(para);
        }
    }

    /// 텍스트를 문단으로 변환하여 추가한다 (줄바꿈 기준 분리, 개행 없는 긴 줄은 추가 절단).
    pub(crate) fn flush_text_to_paragraphs(&self, paragraphs: &mut Vec<Paragraph>, text: &str) {
        let decoded = decode_html_entities(text);
        for line in decoded.split('\n') {
            let trimmed = line.trim();
            if trimmed.is_empty() {
                continue;
            }
            let chars: Vec<char> = trimmed.chars().collect();
            for chunk in chars.chunks(Self::FLUSH_LINE_CHAR_CAP) {
                let mut para = Paragraph::default();
                para.text = chunk.iter().collect();
                // [#3494] char_count 는 문단 종결자를 포함한다 (model/paragraph.rs:1042).
                para.char_count = para.text.encode_utf16().count() as u32 + 1;
                para.char_offsets = para
                    .text
                    .chars()
                    .scan(0u32, |acc, c| {
                        let off = *acc;
                        *acc += c.len_utf16() as u32;
                        Some(off)
                    })
                    .collect();
                paragraphs.push(para);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::Document;
    use crate::model::style::{CharShape, ParaShape};

    /// 파싱을 거친 문서를 흉내낸다 — CharShape/ParaShape 가 원본 레코드 바이트를
    /// raw_data 로 들고 있는 상태(parser/doc_info.rs 가 하는 일).
    fn core_with_parsed_shapes() -> DocumentCore {
        let mut doc = Document::default();
        let mut cs = CharShape::default();
        cs.raw_data = Some(vec![0xAA; 72]);
        doc.doc_info.char_shapes.push(cs);
        let mut ps = ParaShape::default();
        ps.raw_data = Some(vec![0xBB; 54]);
        doc.doc_info.para_shapes.push(ps);
        let mut core = DocumentCore::new_empty();
        core.document = doc;
        core
    }

    // HTML 붙여넣기가 만드는 CharShape/ParaShape 는 char_shapes[0]/para_shapes[0] 의 clone
    // 이라 원본 raw_data 를 물고 온다. 직렬화기는 raw_data 가 있으면 필드 대신 그 바이트를
    // 그대로 쓰므로(serializer/doc_info.rs), 비우지 않으면 붙여넣은 서식이 저장 시 사라진다.
    // PartialEq 가 raw_data 를 제외하므로 중복 검색도 이를 걸러내지 못한다.

    #[test]
    fn clip_fragment_uses_only_actual_body_and_fragment_boundaries() {
        for (html, expected) in [
            (r#"<body title="갑 > 을"><img src="bad"></body>"#, r#"<img src="bad">"#),
            (r#"<BODY><span title="갑 </body> 을">정상</span></BODY>"#,r#"<span title="갑 </body> 을">정상</span>"#),
            (r#"<script>const s="<!--StartFragment-->예제<!--EndFragment-->";</script><body>표시</body>"#,"표시"),
            (r#"<style>p:after{content:"<body>"}</style><body>표시</body>"#,"표시"),
            ("<!-- <body>숨김</body> --><body>표시</body>", "표시"),
            ("<body>앞<!--StartFragment-->선택<!--EndFragment-->뒤</body>", "선택"),
            ("<body>앞<!--StartFragment--><b title='<!--EndFragment-->'>선택</b><!--EndFragment-->뒤</body>", "<b title='<!--EndFragment-->'>선택</b>"),
            ("<bodyx>내용</bodyx>", "<bodyx>내용</bodyx>"),
        ] {
            assert_eq!(super::html_fragment(html),expected,"{html}");
        }
    }

    #[test]
    fn hidden_clipboard_text_and_markers_do_not_escape_their_element() {
        for (html, expected) in [
            ("<span hidden>앞<span>안</span>뒤</span>표시", "표시"),
            (
                "<span title='hidden'>본문</span>",
                "<span title='hidden'>본문</span>",
            ),
            (
                "<span HIDDEN='false'><!--StartFragment-->삭제<!--EndFragment--></span>표시",
                "표시",
            ),
            (
                "<p style='display: block; DISPLAY : none !important;display:inline'>숨김</p>표시",
                "표시",
            ),
            ("<br hidden><img hidden src='z'><input hidden>글", "글"),
            ("<body hidden>숨김</body>", ""),
            (
                "<p style='display:none;display:inline'>글</p>",
                "<p style='display:none;display:inline'>글</p>",
            ),
            (
                "<span hidden><script>let a='</span>';</script>숨김</span><img>",
                "<img>",
            ),
        ] {
            assert_eq!(super::visible_fragment(html).unwrap().0, expected, "{html}");
        }
    }

    #[test]
    fn empty_clipboard_html_does_not_replace_the_selection_or_add_styles() {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().unwrap();
        doc.insert_text_native(0, 0, 0, "원문").unwrap();
        let shapes = doc.document.doc_info.para_shapes.len();
        for html in [
            r#"<p style="text-align:center"></p>"#,
            "<p><img></p>",
            r#"<p><img src="https://example.org/a.png"></p>"#,
            r#"<p><img src="data:image/png;base64,!"></p>"#,
            r#"<img src="data:image/png;base64,YWJj">"#,
            r#"<p><img src="data:image/png;base64,iVBORw0KGgo="></p><p>&nbsp;</p>"#,
            r#"<br class="Apple-interchange-newline"><img style="color: red">"#,
            r#"<br class="Apple-interchange-newline">"#,
            "<br class=Apple-interchange-newline>",
            "<table></table><p>&nbsp;</p>",
            r#"<img src="https://example.org/a.png">"#,
            "<head><style>p {color:red}</style></head><body><table></table></body>",
            "<style>p {color:red}</style><script>1 + 2</script><table></table>",
            r#"<img src="https://example.org/a.png"><br class=Apple-interchange-newline>"#,
            r#"<p><img alt="갑 > 을" src="https://example.org/a.png"></p>"#,
            "<!--[if gte mso 9]><xml><o:Author>작성자</o:Author></xml><![endif]--><table></table>",
            r#"<img src="data:image/webp;base64,UklGRjAwMDBXRUJQ">"#,
            r#"<img src="data:image/svg+xml;base64,PHN2ZyB3aWR0aD0nMTMwJz4=">"#,
            r#"<img src="data:image/x-pcx;base64,CgIB">"#,
            r#"<img src="data:image/x-wmf;base64,AQAJAAAAAAA=">"#,
            r#"<img src="data:image/x-emf;base64,AQAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAACBFTUY=">"#,
            r#"<img src="data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mP8/x8AAwMCAO+j0ioAAAAASUVORK5CYII=">"#,
        ] {
            let result = doc.paste_html_native(0, 0, 0, html).unwrap();
            assert!(result.contains(r#""ok":false"#), "{html}");
            assert_eq!(doc.document.sections[0].paragraphs[0].text, "원문");
            assert_eq!(doc.document.doc_info.para_shapes.len(), shapes);
        }
        assert_eq!(
            doc.parse_html_to_paragraphs("<br>", 42000).unwrap().len(),
            2
        );
        assert_eq!(
            doc.parse_html_to_paragraphs("<br><br>", 42000)
                .unwrap()
                .len(),
            3
        );
        assert_eq!(
            doc.parse_html_to_paragraphs("<p></p><p></p>", 42000)
                .unwrap()
                .len(),
            2
        );
    }

    #[test]
    fn markup_outside_text_keeps_the_surrounding_paragraphs() {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().unwrap();
        for middle in [
            "<style>p{color:red}</style >",
            r#"<script>let tag="<script>"</script>"#,
            "<!--<table><tr><td>숨김</td></tr></table>-->",
            "<template>머리<!--주석--><style>x</style>숨김</template >",
            "<img alt='갑 > 을' src='https://example.org/a.png'>",
        ] {
            let html = format!("<p>앞</p>{middle}<p>뒤</p>");
            let paragraphs = doc.parse_html_to_paragraphs(&html, 42000).unwrap();
            assert_eq!(
                paragraphs
                    .iter()
                    .map(|p| p.text.as_str())
                    .collect::<Vec<_>>(),
                ["앞", "뒤"],
                "{html}"
            );
        }
    }

    #[test]
    fn html_paste_char_shape_drops_stale_raw_data() {
        let mut core = core_with_parsed_shapes();
        let id = core.css_to_char_shape_id("font-weight:bold;color:#ff0000");
        let cs = &core.document.doc_info.char_shapes[id as usize];
        assert!(cs.bold, "전제: CSS 가 반영돼야 함");
        assert!(
            cs.raw_data.is_none(),
            "raw_data 가 남으면 저장 시 원본 서식 바이트가 나가 붙여넣은 서식이 사라진다"
        );
    }

    #[test]
    fn html_paste_para_shape_drops_stale_raw_data() {
        let mut core = core_with_parsed_shapes();
        let id = core.css_to_para_shape_id("text-align:center");
        let ps = &core.document.doc_info.para_shapes[id as usize];
        assert!(
            ps.raw_data.is_none(),
            "raw_data 가 남으면 정렬·줄간격 변경이 저장 시 사라진다"
        );
    }
}

#[cfg(test)]
mod textdecoline_tests {
    use super::*;
    use crate::model::document::Document;
    use crate::model::style::{CharShape, UnderlineType};

    #[test]
    fn css_underline_recognizes_text_decoration_line_with_space() {
        let mut doc = Document::default();
        doc.doc_info.char_shapes.push(CharShape::default());
        let mut core = DocumentCore::new_empty();
        core.document = doc;

        let id = core.css_to_char_shape_id("text-decoration-line: underline");
        let cs = &core.document.doc_info.char_shapes[id as usize];
        assert_ne!(
            cs.underline_type,
            UnderlineType::None,
            "콜론 뒤 공백이 있는 text-decoration-line: underline 도 밑줄로 인식돼야 함"
        );
    }
}
