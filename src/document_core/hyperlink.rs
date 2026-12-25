//! 본문·표 셀·글상자 단일 문단의 텍스트 하이퍼링크 편집 계약 (#6963).
//! offset은 UTF-16/바이트가 아닌 Unicode scalar 인덱스이며 범위는 [start, end)다.
//! 링크는 한 문단 안의 글 범위에 건다. 다른 필드·제목 차례 표시가 든 문단과 여러 문단 필드 안 문단도 같다.

use super::DocumentCore;
use crate::error::HwpError;
use crate::model::control::{Control, Field, FieldType, Parameter, ParameterList};
use crate::model::event::DocumentEvent;
use crate::model::hyperlink::{
    bookmark_command, classify_destination, command_bookmark, command_uri, destination_command,
    file_link, file_link_command, hwp_link, hwp_link_command, proof_link_command, HwpLink,
    LinkDestinationKind, LINK_TARGET_EQUATION, LINK_TARGET_FIGURE, LINK_TARGET_OUTLINE,
    LINK_TARGET_TABLE,
};
use crate::model::paragraph::{FieldRange, Paragraph};
use crate::model::style::CharShapeMods;
use crate::parser::tags;

/// 문단 주소. 빈 cell_path는 본문이며 각 경로 항목은 (컨트롤, 셀, 내부 문단)이다.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HyperlinkTarget {
    pub section: usize,
    pub para: usize,
    pub cell_path: Vec<(usize, usize, usize)>,
}

impl HyperlinkTarget {
    pub fn body(section: usize, para: usize) -> Self {
        Self {
            section,
            para,
            cell_path: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct HyperlinkInfo {
    pub field_id: u32,
    pub start: usize,
    pub end: usize,
    pub text: String,
    pub uri: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tooltip: Option<String>,
    /// 문서 내부 책갈피 링크의 대상 이름. `uri`에는 원문 주소(`?<이름>`)가 그대로 남는다.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bookmark: Option<String>,
    /// 한글 문서 링크(지금·다른 문서의 처음·책갈피·개요·표·그림·수식)의 대상.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hwp: Option<HwpLink>,
    /// 외부 파일 링크의 파일 경로.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub file: Option<String>,
}

/// 한글 문서 링크가 가리킬 지금 문서의 개요 문단(`control` 없음)이나 표·그림·수식 컨트롤 자리.
/// 문단 주소는 [`HyperlinkTarget`]과 같다.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LinkObjectAddress {
    pub section: usize,
    pub para: usize,
    #[serde(default)]
    pub cell_path: Vec<(usize, usize, usize)>,
    #[serde(default)]
    pub control: Option<usize>,
}

/// 그림·도형·글자에 공통인 연결 대상.
#[derive(serde::Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum HyperlinkDestination {
    Uri {
        uri: String,
    },
    Bookmark {
        bookmark: String,
    },
    File {
        file: String,
    },
    Document {
        hwp: HwpLink,
        at: Option<LinkObjectAddress>,
    },
}

struct PreparedLink<'a> {
    command: String,
    assign: Option<(u8, &'a LinkObjectAddress, u32)>,
}

pub(crate) fn drawing_href(control: &Control) -> Option<&str> {
    match control {
        Control::Picture(pic) => pic.href.as_deref(),
        Control::Shape(shape) => shape.common().drawing_href.as_deref(),
        _ => None,
    }
}

/// 다른 용도의 CTRL_DATA가 있는 자리는 건드리지 않는다.
pub(crate) fn set_drawing_href(
    p: &mut Paragraph,
    control: usize,
    href: Option<String>,
) -> Result<(), HwpError> {
    p.align_ctrl_data_records();
    let (header, slot) = match p.controls.get_mut(control) {
        Some(Control::Picture(pic)) => (&mut pic.common.hwp5_header_ctrl_data, &mut pic.href),
        Some(Control::Shape(shape)) => {
            let c = shape.common_mut();
            (&mut c.hwp5_header_ctrl_data, &mut c.drawing_href)
        }
        _ => return Err(invalid("링크를 고칠 수 있는 그림이나 도형을 선택해 주세요")),
    };
    let data = href.as_deref().map(|s| {
        match crate::document_core::converters::hwpx_to_hwp::build_picture_href_ctrl_data(
            s,
            &crate::storage::Unbounded,
        ) {
            Ok(bytes) => bytes,
            Err(never) => match never {},
        }
    });
    let component = &mut p.ctrl_data_records[control];
    let available = |slot: Option<&[u8]>| {
        slot.is_none_or(|bytes| crate::model::image::plain_href_ctrl_data(bytes).is_some())
    };
    if !available(header.as_deref()) && !available(component.as_deref()) {
        return Err(invalid(
            "개체의 다른 속성을 보존하면서 링크를 바꿀 수 없습니다",
        ));
    }
    if available(header.as_deref()) {
        *header = data.clone().map(Vec::into_boxed_slice);
    }
    if available(component.as_deref()) {
        *component = data;
    }
    *slot = href;

    Ok(())
}

fn sync_tooltip(field: &mut Field, label: Option<&str>) {
    field
        .parameters
        .items
        .retain(|item| !matches!(item, Parameter::String { name:Some(n),..} if n=="ToolTip"));
    if let Some(value) = label.filter(|s| !s.is_empty()) {
        if field.parameters.is_empty() {
            field.parameters.items.push(Parameter::String {
                name: Some("Command".into()),
                value: field.command.clone(),
                preserve_space: false,
            });
        }
        field.parameters.items.push(Parameter::String {
            name: Some("ToolTip".into()),
            value: value.into(),
            preserve_space: false,
        });
    }
}

struct LinkEditTarget {
    range_index: usize,
    control_index: usize,
    // The UTF-16 boundaries immediately after FIELD_BEGIN and FIELD_END.
    picture_marker_ends: Option<(u32, u32)>,
}

impl DocumentCore {
    /// 지정 문단의 링크를 조회한다. 미지원 scheme도 원문 주소 그대로 반환한다.
    pub fn hyperlinks_native(
        &self,
        target: &HyperlinkTarget,
    ) -> Result<Vec<HyperlinkInfo>, HwpError> {
        let p = self.hyperlink_paragraph(target)?;
        Ok(p.field_ranges
            .iter()
            .filter_map(|range| {
                let Control::Field(field) = p.controls.get(range.control_idx)? else {
                    return None;
                };
                (field.field_type == FieldType::Hyperlink).then(|| HyperlinkInfo {
                    field_id: field.field_id,
                    start: range.start_char_idx,
                    end: range.end_char_idx,
                    text: p
                        .text
                        .chars()
                        .skip(range.start_char_idx)
                        .take(range.end_char_idx.saturating_sub(range.start_char_idx))
                        .collect(),
                    uri: command_uri(&field.command),
                    tooltip: crate::model::hyperlink::tooltip(&field.command),
                    bookmark: command_bookmark(&field.command),
                    hwp: hwp_link(&field.command),
                    file: file_link(&field.command),
                })
            })
            .collect())
    }

    /// 그림·도형은 텍스트 필드를 만들지 않는다. 주소 종류와 안전한 열기 정책은 글자 링크와 같다.
    pub fn object_hyperlink_native(
        &self,
        target: &HyperlinkTarget,
        control: usize,
    ) -> Result<Option<serde_json::Value>, HwpError> {
        let p = self.hyperlink_paragraph(target)?;
        let href = match p.controls.get(control) {
            Some(c @ (Control::Picture(_) | Control::Shape(_))) => drawing_href(c),
            _ => return Err(invalid("링크를 걸 그림이나 도형을 찾을 수 없습니다")),
        };
        Ok(href.map(|command| {
            let mut result = serde_json::json!({"uri": command_uri(command)});
            if let Some(name) = command_bookmark(command) {
                result["bookmark"] = name.into();
            }
            if let Some(link) = hwp_link(command) {
                result["hwp"] = serde_json::json!(link);
            }
            if let Some(file) = file_link(command) {
                result["file"] = file.into();
            }
            if let Some(label) = crate::model::hyperlink::tooltip(command) {
                result["tooltip"] = label.into();
            }
            result
        }))
    }

    fn prepare_link<'a>(
        &self,
        destination: &'a HyperlinkDestination,
        tooltip: &str,
        mail_as_web: bool,
    ) -> Result<PreparedLink<'a>, HwpError> {
        use HyperlinkDestination::*;
        let new = |command| PreparedLink {
            command,
            assign: None,
        };
        let mut link = match destination {
            Document { hwp, at } => self.hwp_destination(hwp, at.as_ref())?,
            Uri { uri } => new(crate::model::hyperlink::destination_command_with_mail_form(
                uri,
                !mail_as_web,
            )?),
            File { file } => new(file_link_command(file)?),
            Bookmark { bookmark } => new(self.existing_bookmark_command(bookmark)?),
        };
        if !tooltip.is_empty() {
            link.command = proof_link_command(&link.command, tooltip)?;
        }
        Ok(link)
    }

    /// 한컴 저장본처럼 개체 헤더와 구성 요소 양쪽에 같은 링크를 둔다.
    pub fn set_object_hyperlink_native(
        &mut self,
        target: &HyperlinkTarget,
        control: usize,
        destination: Option<&HyperlinkDestination>,
        tooltip: &str,
    ) -> Result<(), HwpError> {
        let mut p = self.hyperlink_paragraph(target)?.clone();
        match p.controls.get(control) {
            Some(Control::Picture(pic)) if !pic.is_locked() => {}
            Some(Control::Shape(shape)) if !shape.common().locked => {}
            _ => return Err(invalid("링크를 고칠 수 있는 그림이나 도형을 선택해 주세요")),
        }
        let link = destination
            .map(|d| self.prepare_link(d, tooltip, false))
            .transpose()?;
        let assign = link.as_ref().and_then(|l| l.assign);
        set_drawing_href(&mut p, control, link.map(|l| l.command))?;
        self.commit_hyperlink_paragraph(target, p, 0)?;
        if let Some((kind, at, id)) = assign {
            self.set_link_object_id(kind, at, id)?;
        }
        Ok(())
    }

    /// 설명까지 먼저 검사하고 한 번에 넣는다.
    pub fn insert_described_hyperlink_native(
        &mut self,
        target: &HyperlinkTarget,
        start: usize,
        end: usize,
        destination: &HyperlinkDestination,
        tooltip: &str,
        mail_as_web: bool,
    ) -> Result<u32, HwpError> {
        let link = self.prepare_link(destination, tooltip, mail_as_web)?;
        self.insert_prepared_link(target, start, end, link)
    }

    pub fn insert_hyperlink_native(
        &mut self,
        target: &HyperlinkTarget,
        start: usize,
        end: usize,
        uri: &str,
    ) -> Result<u32, HwpError> {
        self.insert_hyperlink_command(target, start, end, destination_command(uri)?)
    }

    /// [`Self::insert_hyperlink_native`] 에서 `mailto:` 주소를 웹 주소 꼴로 적는 변형.
    /// 한컴이 입력어 자동 실행으로 `mailto:` 를 직접 친 주소를 거는 꼴이다.
    pub fn insert_hyperlink_mail_as_web_native(
        &mut self,
        target: &HyperlinkTarget,
        start: usize,
        end: usize,
        uri: &str,
    ) -> Result<u32, HwpError> {
        let command = crate::model::hyperlink::destination_command_with_mail_form(uri, false)?;
        self.insert_hyperlink_command(target, start, end, command)
    }

    /// 선택한 표시 문자열에 문서 내부 책갈피 링크를 붙인다. 책갈피가 문서에 있어야 한다.
    pub fn insert_bookmark_hyperlink_native(
        &mut self,
        target: &HyperlinkTarget,
        start: usize,
        end: usize,
        bookmark: &str,
    ) -> Result<u32, HwpError> {
        let command = self.existing_bookmark_command(bookmark)?;
        self.insert_hyperlink_command(target, start, end, command)
    }

    /// 한컴 한글 문서 링크를 붙인다. 지금 문서(`link.path` 빈 값)의 개요·표·그림·수식 대상은
    /// `at`의 문단·컨트롤을 가리키며, 그 대상의 인스턴스 ID가 없거나 겹치면 한컴처럼 새로 매긴 뒤
    /// `#번호`로 잇는다. 지금 문서의 책갈피는 문서에 있어야 한다. 다른 문서 대상은 그대로 적는다.
    pub fn insert_hwp_hyperlink_native(
        &mut self,
        target: &HyperlinkTarget,
        start: usize,
        end: usize,
        link: &HwpLink,
        at: Option<&LinkObjectAddress>,
    ) -> Result<u32, HwpError> {
        let prepared = self.hwp_destination(link, at)?;
        self.insert_prepared_link(target, start, end, prepared)
    }

    fn hwp_destination<'a>(
        &self,
        link: &HwpLink,
        at: Option<&'a LinkObjectAddress>,
    ) -> Result<PreparedLink<'a>, HwpError> {
        let mut link = link.clone();
        let mut assign = None;
        if link.path.is_empty() && link.target_type != 0 {
            let at = at.ok_or_else(|| HwpError::refusal("연결할 대상을 골라 주세요"))?;
            let (id, fresh) = self.link_object_id(link.target_type, at)?;
            link.anchor = format!("#{id}");
            assign = fresh.then_some((link.target_type, at, id));
        } else if link.path.is_empty()
            && !link.anchor.is_empty()
            && !self.has_bookmark_named(&link.anchor)
        {
            return Err(invalid("문서에 없는 책갈피입니다"));
        }
        Ok(PreparedLink {
            command: hwp_link_command(&link)?,
            assign,
        })
    }

    /// 상호 참조가 가리킬 지금 문서 대상의 인스턴스 ID. `kind`는 한컴 상호 참조 대상 종류
    /// (`table`·`figure`·`equation`·`footnote`·`endnote`·`outline`)이고 `at`은 그 개체(개요는 문단)
    /// 자리다. 한컴 링크처럼 ID가 없거나 겹치면 새로 매겨 적는다. 상호 참조 Command는 `?#번호`로 잇는다.
    pub fn cross_reference_target_id_native(
        &mut self,
        kind: &str,
        at: &LinkObjectAddress,
    ) -> Result<u32, HwpError> {
        let target_type = match kind {
            "outline" => LINK_TARGET_OUTLINE,
            "table" => LINK_TARGET_TABLE,
            "figure" => LINK_TARGET_FIGURE,
            "equation" => LINK_TARGET_EQUATION,
            "footnote" => XREF_TARGET_FOOTNOTE,
            "endnote" => XREF_TARGET_ENDNOTE,
            _ => return Err(invalid("상호 참조 대상 종류를 확인해 주세요")),
        };
        if (target_type == LINK_TARGET_OUTLINE) != at.control.is_none() {
            return Err(invalid("연결할 대상을 골라 주세요"));
        }
        let (id, fresh) = self.link_object_id(target_type, at)?;
        if fresh {
            self.set_link_object_id(target_type, at, id)?;
        }
        Ok(id)
    }

    // 다른 문서에서 참조할 수 있으므로 저장 순서와 무관하게 문단을 만들 때 번호를 정한다.
    pub(crate) fn missing_outline_id(&self, para: &Paragraph) -> Result<Option<u32>, HwpError> {
        if paragraph_instance_id(para) != 0 || !is_outline(&self.document, para) {
            return Ok(None);
        }
        self.next_instance_id().map(Some)
    }

    pub(crate) fn identify_outline(
        &mut self,
        section: usize,
        host: usize,
        path: &[(usize, usize, usize)],
    ) -> Result<(), HwpError> {
        let p = self.resolve_control_para(section, host, path)?;
        if let Some(id) = self.missing_outline_id(p)? {
            let para = if path.is_empty() {
                &mut self.document.sections[section].paragraphs[host]
            } else {
                self.get_cell_paragraph_mut_by_path(section, host, path)?
            };
            set_paragraph_instance_id(para, id);
        }
        Ok(())
    }

    /// 한컴 하이퍼링크 창 한글 문서 탭의 대상 목록: 개요 문단(번호·제목)과 표·그림·수식을 문서 순서로
    /// 주소·인스턴스 ID와 함께 준다. 링크를 따라갈 때도 `#번호`를 이 목록에서 찾는다.
    pub fn link_destinations_native(&self) -> serde_json::Value {
        use crate::document_core::queries::navigation::build_outline_navigation;
        let outline =
            build_outline_navigation(&self.document, &Default::default(), &Default::default());
        let outlines: Vec<_> = outline
            .outline
            .iter()
            .filter_map(|item| {
                let cell_path: Vec<(usize, usize, usize)> = item
                    .cell
                    .as_ref()
                    .map(|c| {
                        c.cell_path
                            .iter()
                            .map(|e| (e.control_index, e.cell_index, e.cell_para_index))
                            .collect()
                    })
                    .unwrap_or_default();
                let p = self
                    .hyperlink_paragraph(&HyperlinkTarget {
                        section: item.section,
                        para: item.paragraph,
                        cell_path: cell_path.clone(),
                    })
                    .ok()?;
                Some(serde_json::json!({
                    "section": item.section,
                    "para": item.paragraph,
                    "cellPath": cell_path,
                    "id": paragraph_instance_id(p),
                    "number": item.number,
                    "title": item.title,
                }))
            })
            .collect();
        let mut objects: [Vec<serde_json::Value>; 5] = Default::default();
        for (section, sec) in self.document.sections.iter().enumerate() {
            for (para, p) in sec.paragraphs.iter().enumerate() {
                collect_link_objects(p, section, para, &mut Vec::new(), &mut objects);
            }
        }
        let [tables, figures, equations, footnotes, endnotes] = objects;
        serde_json::json!({
            "outlines": outlines,
            "tables": tables,
            "figures": figures,
            "equations": equations,
            "footnotes": footnotes,
            "endnotes": endnotes,
        })
    }

    /// 외부 파일 링크(한컴 파일 탭의 기존 파일)를 붙인다.
    pub fn insert_file_hyperlink_native(
        &mut self,
        target: &HyperlinkTarget,
        start: usize,
        end: usize,
        path: &str,
    ) -> Result<u32, HwpError> {
        self.insert_hyperlink_command(target, start, end, file_link_command(path)?)
    }

    /// 대상의 인스턴스 ID와 새로 매겨야 하는지. 0이거나 문서의 다른 대상과 겹치면 새 번호다.
    fn link_object_id(
        &self,
        target_type: u8,
        at: &LinkObjectAddress,
    ) -> Result<(u32, bool), HwpError> {
        let mut ids = Vec::new();
        for sec in &self.document.sections {
            walk_paragraphs(&sec.paragraphs, &mut |p| {
                if target_type == LINK_TARGET_OUTLINE {
                    ids.push(paragraph_instance_id(p));
                } else {
                    ids.extend(p.controls.iter().filter_map(object_instance_id));
                }
            });
        }
        let current = self.link_object(target_type, at)?;
        let shared = ids.iter().filter(|&&id| id == current).count() > 1;
        if current != 0 && !shared {
            return Ok((current, false));
        }
        let next = self
            .target_ids
            .allocate(&self.document, target_type == LINK_TARGET_EQUATION)?;
        Ok((next, true))
    }

    /// 주소가 가리키는 대상의 지금 인스턴스 ID. 대상 종류와 맞지 않으면 오류다.
    fn link_object(&self, target_type: u8, at: &LinkObjectAddress) -> Result<u32, HwpError> {
        let p = self.hyperlink_paragraph(&HyperlinkTarget {
            section: at.section,
            para: at.para,
            cell_path: at.cell_path.clone(),
        })?;
        match (target_type, at.control) {
            (LINK_TARGET_OUTLINE, None) => {
                let is_outline = self
                    .document
                    .doc_info
                    .para_shapes
                    .get(p.para_shape_id as usize)
                    .is_some_and(|shape| shape.head_type == crate::model::style::HeadType::Outline);
                if !is_outline {
                    return Err(invalid("개요 문단이 아닙니다"));
                }
                Ok(paragraph_instance_id(p))
            }
            (_, Some(idx)) => match (target_type, p.controls.get(idx)) {
                (LINK_TARGET_TABLE, Some(c @ Control::Table(_)))
                | (LINK_TARGET_FIGURE, Some(c @ (Control::Picture(_) | Control::Shape(_))))
                | (LINK_TARGET_EQUATION, Some(c @ Control::Equation(_)))
                | (XREF_TARGET_FOOTNOTE, Some(c @ Control::Footnote(_)))
                | (XREF_TARGET_ENDNOTE, Some(c @ Control::Endnote(_))) => {
                    Ok(object_instance_id(c).unwrap_or(0))
                }
                _ => Err(invalid("연결할 개체를 찾을 수 없습니다")),
            },
            // 앱이 종류에 맞는 주소를 보내므로 어긋남은 내부 오류다.
            _ => Err(invalid("연결할 대상의 종류와 주소가 맞지 않습니다")),
        }
    }

    fn set_link_object_id(
        &mut self,
        target_type: u8,
        at: &LinkObjectAddress,
        id: u32,
    ) -> Result<(), HwpError> {
        let p = if at.cell_path.is_empty() {
            self.document
                .sections
                .get_mut(at.section)
                .and_then(|s| s.paragraphs.get_mut(at.para))
                .ok_or_else(|| invalid("문단 인덱스 초과"))?
        } else {
            self.get_cell_paragraph_mut_by_path(at.section, at.para, &at.cell_path)?
        };
        if target_type == LINK_TARGET_OUTLINE {
            set_paragraph_instance_id(p, id);
        } else {
            match at.control.and_then(|idx| p.controls.get_mut(idx)) {
                Some(Control::Table(t)) => t.common.instance_id = id,
                Some(Control::Picture(pic)) => pic.common.instance_id = id,
                Some(Control::Shape(shape)) => shape.common_mut().instance_id = id,
                Some(Control::Equation(eq)) => eq.common.instance_id = id,
                Some(Control::Footnote(note)) => note.instance_id = id,
                Some(Control::Endnote(note)) => note.instance_id = id,
                _ => return Err(invalid("연결할 개체를 찾을 수 없습니다")),
            }
        }
        self.document.sections[at.section].raw_stream = None;
        self.mark_section_dirty(at.section);
        Ok(())
    }

    fn insert_hyperlink_command(
        &mut self,
        target: &HyperlinkTarget,
        start: usize,
        end: usize,
        command: String,
    ) -> Result<u32, HwpError> {
        self.insert_prepared_link(
            target,
            start,
            end,
            PreparedLink {
                command,
                assign: None,
            },
        )
    }

    fn insert_prepared_link(
        &mut self,
        target: &HyperlinkTarget,
        start: usize,
        end: usize,
        link: PreparedLink<'_>,
    ) -> Result<u32, HwpError> {
        let PreparedLink { command, assign } = link;
        self.validate_hyperlink_paragraph(target, start, end)?;
        let mut candidate = self.hyperlink_paragraph(target)?.clone();
        let len = candidate.text.chars().count();
        if start >= end || end > len {
            return Err(invalid(
                "하이퍼링크는 문단 안의 비어 있지 않은 범위가 필요합니다",
            ));
        }
        // 필드는 서로 안에 들 수만 있다. 한쪽 끝만 다른 필드 안에 든 범위는 필드 표지가 엇갈려 저장할 수 없다.
        if candidate.field_ranges.iter().any(|r| {
            let inside = r.start_char_idx <= start && end <= r.end_char_idx;
            let around = start <= r.start_char_idx && r.end_char_idx <= end;
            start < r.end_char_idx && r.start_char_idx < end && !inside && !around
        }) {
            return Err(invalid(
                "다른 필드의 한쪽 끝에 걸친 글에는 하이퍼링크를 넣을 수 없습니다. 필드 전체나 필드 안의 글을 골라 주세요",
            ));
        }
        let mut max_id = 0;
        for s in &self.document.sections {
            for p in &s.paragraphs {
                super::queries::field_query::collect_max_field_id(p, &mut max_id);
            }
        }
        let field_id = max_id
            .checked_add(1)
            .ok_or_else(|| invalid("필드 ID 공간이 소진되었습니다"))?;
        // FieldRange가 정확한 위치 정본이다. END 갭을 controls[] 슬롯으로 오인하지 않는다.
        let positions = candidate.control_text_positions();
        let insert_idx = candidate
            .controls
            .iter()
            .enumerate()
            .position(|(idx, _)| {
                match candidate.field_ranges.iter().find(|r| r.control_idx == idx) {
                    // 같은 자리에서 시작하는 필드를 감싸는 링크는 그 필드보다 먼저 연다.
                    Some(r) => {
                        r.start_char_idx > start
                            || (r.start_char_idx == start && r.end_char_idx < end)
                    }
                    // 자동 번호는 자기 자리표 글자 앞에 놓인다. 그 글자에서 시작하는 링크를 번호
                    // 뒤에 열면 번호와 자리표가 갈라진다(#9982).
                    None => {
                        positions[idx] > start
                            || (positions[idx] == start
                                && matches!(candidate.controls[idx], Control::AutoNumber(_)))
                    }
                }
            })
            .unwrap_or(candidate.controls.len());
        let mut expected_positions = None;
        if candidate
            .controls
            .iter()
            .any(|control| matches!(control, Control::Picture(_)))
        {
            super::queries::field_query::raw_slot_gaps(&candidate)?;
            let mut positions = positions;
            positions.insert(insert_idx, start);
            expected_positions = Some(positions);
        }
        let original_format = crate::model::hyperlink_format::OriginalFormat::capture(
            &candidate,
            &self.document.doc_info.char_shapes,
            start,
            end,
        );
        let end_raw = raw_boundary(&candidate, end);
        let start_raw = raw_boundary(&candidate, start);
        if let Some(tracking) = &mut candidate.tracking {
            tracking.wrap(start_raw, end_raw, 8);
        }
        shift_axis(&mut candidate, end_raw, 8)?;
        shift_axis(&mut candidate, start_raw, 8)?;
        // 첫 글자의 모양은 링크의 시작 표지부터 적용한다. 구역·단 정의 뒤에서 시작하는 문단에서도 링크 앞에 친 글이
        // 그 모양을 잇는다.
        if start == 0 {
            let mut shapes = candidate.char_shapes.iter_mut();
            if let Some(shape) = shapes.find(|s| s.start_pos == start_raw + 8) {
                shape.start_pos = start_raw;
            }
        }
        for r in &mut candidate.field_ranges {
            if r.control_idx >= insert_idx {
                r.control_idx += 1;
            }
        }
        let mut field = Field {
            field_type: FieldType::Hyperlink,
            command,
            ctrl_id: tags::FIELD_HYPERLINK,
            field_id,
            hyperlink_format: original_format.map(Box::new),
            ..Default::default()
        };
        let tooltip = crate::model::hyperlink::tooltip(&field.command);
        sync_tooltip(&mut field, tooltip.as_deref());
        candidate.controls.insert(insert_idx, Control::Field(field));
        candidate
            .ctrl_data_records
            .resize(candidate.controls.len() - 1, None);
        candidate.ctrl_data_records.insert(insert_idx, None);
        candidate.field_ranges.push(FieldRange {
            start_char_idx: start,
            end_char_idx: end,
            control_idx: insert_idx,
            ..Default::default()
        });
        candidate
            .field_ranges
            .sort_by_key(|r| (r.start_char_idx, r.control_idx));
        if let Some(expected) = expected_positions {
            self.check_link_positions(
                "insert",
                target,
                &candidate,
                &expected,
                Some((insert_idx, start, end)),
            );
        }
        self.commit_hyperlink_paragraph(target, candidate, field_id)?;
        if let Some((kind, at, id)) = assign {
            // 시작 필드를 끼운 문단에서만 뒤쪽 개체나 하위 경로의 첫 개체 번호가 밀린다.
            let mut at = at.clone();
            if at.section == target.section
                && at.para == target.para
                && at.cell_path.starts_with(&target.cell_path)
            {
                let shifted = match at.cell_path.get_mut(target.cell_path.len()) {
                    Some(step) => Some(&mut step.0),
                    None => at.control.as_mut(),
                };
                if let Some(index) = shifted.filter(|index| **index >= insert_idx) {
                    *index += 1;
                }
            }
            self.set_link_object_id(kind, &at, id)?;
        }
        Ok(field_id)
    }

    /// 주소만 바꾼다. 동일 주소는 캐시/이벤트를 건드리지 않고 false를 반환한다.
    pub fn update_hyperlink_native(
        &mut self,
        target: &HyperlinkTarget,
        field_id: u32,
        uri: &str,
    ) -> Result<bool, HwpError> {
        let command = destination_command(uri)?;
        self.update_hyperlink_command(target, field_id, command, Some(uri), None)
    }

    /// 책갈피 링크의 대상 책갈피만 바꾼다. 동일 대상은 false를 반환한다.
    pub fn update_bookmark_hyperlink_native(
        &mut self,
        target: &HyperlinkTarget,
        field_id: u32,
        bookmark: &str,
    ) -> Result<bool, HwpError> {
        let command = self.existing_bookmark_command(bookmark)?;
        self.update_hyperlink_command(target, field_id, command, None, None)
    }

    pub fn update_described_hyperlink_native(
        &mut self,
        target: &HyperlinkTarget,
        field_id: u32,
        destination: &HyperlinkDestination,
        tooltip: Option<&str>,
    ) -> Result<bool, HwpError> {
        match destination {
            HyperlinkDestination::Uri { uri } => self.update_hyperlink_command(
                target,
                field_id,
                destination_command(uri)?,
                Some(uri),
                tooltip,
            ),
            HyperlinkDestination::Bookmark { bookmark } => self.update_hyperlink_command(
                target,
                field_id,
                self.existing_bookmark_command(bookmark)?,
                None,
                tooltip,
            ),
            _ => Err(invalid("하이퍼링크의 종류를 확인해 주세요")),
        }
    }

    /// `path`는 웹 링크의 `Path` 파라미터 값이다. 책갈피 링크는 `Path`를 쓰지 않는다.
    fn update_hyperlink_command(
        &mut self,
        target: &HyperlinkTarget,
        field_id: u32,
        command: String,
        path: Option<&str>,
        tooltip: Option<&str>,
    ) -> Result<bool, HwpError> {
        let idx = self.validate_existing_link(target, field_id)?.control_index;
        let p = self.hyperlink_paragraph(target)?;
        let Control::Field(field) = &p.controls[idx] else {
            unreachable!()
        };
        // 링크 종류(웹/책갈피)를 암묵적으로 바꾸지 않는다. Category/TargetType 파라미터가 어긋난다.
        // 외부 목적지는 종류를 보존하고 책갈피 링크와 구별한다.
        let same_kind = match path {
            Some(_) => {
                destination_command(&command_uri(&field.command)).is_ok()
                    && command_bookmark(&field.command).is_none()
            }
            None => command_bookmark(&field.command).is_some(),
        };
        // 앱은 고친 링크의 종류대로 주소를 보내므로 어긋남은 내부 오류다.
        if !same_kind {
            return Err(invalid(
                "다른 종류의 하이퍼링크는 이 주소로 수정할 수 없습니다",
            ));
        }
        let old = crate::model::hyperlink::tooltip(&field.command);
        let label = tooltip.or(old.as_deref()).unwrap_or("");
        let same_address = command_uri(&field.command) == command_uri(&command);
        if same_address && label == old.as_deref().unwrap_or("") {
            return Ok(false);
        }
        let mut candidate = p.clone();
        let Control::Field(field) = &mut candidate.controls[idx] else {
            unreachable!()
        };
        let command = crate::model::hyperlink::with_tooltip(
            if same_address {
                &field.command
            } else {
                &command
            },
            label,
        )?;
        field.command = command.clone();
        field.raw_parameters_xml = None;
        let mut has_command = false;
        for item in &mut field.parameters.items {
            if let Parameter::String {
                name: Some(name),
                value,
                ..
            } = item
            {
                match name.as_str() {
                    "Command" => {
                        *value = command.clone();
                        has_command = true;
                    }
                    "Path" => {
                        if let Some(path) = path {
                            *value = path.to_string();
                        }
                    }
                    // 한컴은 웹 주소를 URL, 메일 주소를 EMAIL 종류로 적는다. 둘 사이로 바뀌면 따라 고친다.
                    "Category"
                        if matches!(
                            value.as_str(),
                            "HWPHYPERLINK_TYPE_URL" | "HWPHYPERLINK_TYPE_EMAIL"
                        ) =>
                    {
                        match path.and_then(classify_destination) {
                            Some(LinkDestinationKind::Web) => {
                                *value = "HWPHYPERLINK_TYPE_URL".into()
                            }
                            Some(LinkDestinationKind::Mail) => {
                                *value = "HWPHYPERLINK_TYPE_EMAIL".into()
                            }
                            _ => {}
                        }
                    }
                    _ => {}
                }
            }
        }
        if !has_command && !field.parameters.is_empty() {
            field.parameters.items.push(Parameter::String {
                name: Some("Command".into()),
                value: command,
                preserve_space: false,
            });
        }
        sync_tooltip(field, Some(label));
        // HWP5 command는 CTRL_HEADER에 따로 저장된다. 해석하지 않는 CTRL_DATA는 보존한다.
        self.commit_hyperlink_paragraph(target, candidate, field_id)?;
        Ok(true)
    }

    /// 방금 건 하이퍼링크를 한컴 교정 부호 `자료 연결`로 바꾼다. `label`은 글 아래에 보일 설명이다.
    /// 종류만 바꾸므로 글과 자리는 그대로다. 돌려주는 값은 부호의 순번이다.
    pub fn mark_hyperlink_as_proof_native(
        &mut self,
        target: &HyperlinkTarget,
        field_id: u32,
        label: &str,
    ) -> Result<u32, HwpError> {
        let order = self.next_proof_order();
        let idx = self.validate_existing_link(target, field_id)?.control_index;
        let mut candidate = self.hyperlink_paragraph(target)?.clone();
        let Control::Field(field) = &mut candidate.controls[idx] else {
            unreachable!()
        };
        let command = proof_link_command(&field.command, label)?;
        *field = Field {
            field_type: FieldType::Unknown,
            raw_type: Some("PROOFREADING_MARKS_HYPERLINK".into()),
            ctrl_id: tags::FIELD_PROOFREADING_HYPERLINK,
            instance_id: Some(tags::FIELD_PROOFREADING_HYPERLINK),
            field_id,
            memo_index: order,
            properties: 1 << 15,
            parameters: ParameterList {
                name: Some(String::new()),
                items: vec![
                    Parameter::Integer {
                        name: Some("Prop".into()),
                        value: 0,
                    },
                    Parameter::String {
                        name: Some("Command".into()),
                        value: command.clone(),
                        preserve_space: false,
                    },
                ],
            },
            command,
            ..Default::default()
        };
        self.commit_hyperlink_paragraph(target, candidate, field_id)?;
        Ok(order)
    }

    /// 표시 문자열만 교체한다. 필드 ID·주소·부가 정보와 인접 필드 범위를 보존한다.
    pub fn replace_hyperlink_text_native(
        &mut self,
        target: &HyperlinkTarget,
        field_id: u32,
        text: &str,
    ) -> Result<bool, HwpError> {
        if text.trim().is_empty() || text.chars().any(char::is_control) {
            return Err(HwpError::refusal("표시할 글자를 한 줄로 입력해 주세요"));
        }
        let edit = self.validate_existing_link(target, field_id)?;
        let mut candidate = self.hyperlink_paragraph(target)?.clone();
        let (range_idx, ctrl_idx) = (edit.range_index, edit.control_index);
        let mut original_format = match &candidate.controls[ctrl_idx] {
            Control::Field(f) => f.hyperlink_format.clone(),
            _ => None,
        };
        let ranges = candidate.field_ranges.clone();
        let range = &ranges[range_idx];
        let start = range.start_char_idx;
        let end = range.end_char_idx;
        let old: String = candidate
            .text
            .chars()
            .skip(start)
            .take(end - start)
            .collect();
        if old == text {
            return Ok(false);
        }
        // 링크를 감싼 필드는 끝을 함께 옮긴다. 안쪽 필드를 덮어버리는 교체는 원본을 보존하고 실패로 보고한다.
        if ranges.iter().enumerate().any(|(idx, r)| {
            idx != range_idx
                && start < r.end_char_idx
                && r.start_char_idx < end
                && !(r.start_char_idx <= start && end <= r.end_char_idx)
        }) {
            return Err(invalid(
                "표시할 글자 안에 있는 다른 필드를 보존하면서 글을 바꿀 수 없습니다",
            ));
        }
        let raw_start = raw_boundary(&candidate, start);
        let shape = candidate
            .char_shapes
            .iter()
            .rev()
            .find(|s| s.start_pos <= raw_start)
            .cloned();
        let new_len = text.chars().count();
        // 표시 글자 사이의 수식·그림은 같은 글자 뒤에 둔다. 글이 짧아지면 끝에서 멈춘다.
        let positions: Vec<usize> = candidate
            .control_text_positions()
            .into_iter()
            .map(|at| match at {
                _ if at <= start => at,
                _ if at < end => at.min(start + new_len),
                _ => at - (end - start) + new_len,
            })
            .collect();
        // 먼저 삽입하여 빈 필드로 축소되는 중간 상태를 피한다.
        let replaced = candidate.replaced_text(start, end - start);
        candidate.insert_text_at(start, text);
        candidate.delete_text_at(start + new_len, end - start);
        candidate.keep_shared_marks(replaced, text);
        // 경계 삽입의 일반 규칙이 이전 링크 끝까지 늘리지 않도록 정본에서 복원한다.
        for (idx, original) in ranges.into_iter().enumerate() {
            let mut adjusted = original;
            if idx == range_idx
                || (adjusted.start_char_idx <= start && adjusted.end_char_idx >= end)
            {
                adjusted.end_char_idx = adjusted.end_char_idx - (end - start) + new_len;
            } else if adjusted.start_char_idx >= end {
                adjusted.start_char_idx = adjusted.start_char_idx - (end - start) + new_len;
                adjusted.end_char_idx = adjusted.end_char_idx - (end - start) + new_len;
            }
            candidate.field_ranges[idx] = adjusted;
        }
        if let Some(format) = &mut original_format {
            format.repeat_first(new_len);
        }
        if let Control::Field(f) = &mut candidate.controls[ctrl_idx] {
            f.hyperlink_format = original_format;
        }
        candidate.rebuild_char_offsets(&positions);
        if edit.picture_marker_ends.is_some() {
            self.check_link_positions(
                "edit",
                target,
                &candidate,
                &positions,
                Some((ctrl_idx, start, start + new_len)),
            );
        }
        // 새 글자는 기존 링크 첫 글자의 서식을 이어받는다.
        if let Some(mut shape) = shape {
            let new_start = raw_boundary(&candidate, start);
            shape.start_pos = new_start;
            candidate.char_shapes.retain(|s| s.start_pos != new_start);
            candidate.char_shapes.push(shape);
            candidate.char_shapes.sort_by_key(|s| s.start_pos);
        }
        candidate.invalidate_stored_text_partition();
        self.commit_hyperlink_paragraph(target, candidate, field_id)?;
        Ok(true)
    }

    /// 링크의 시작/끝 마커만 제거한다. 표시 문자열과 글자 서식은 남긴다.
    pub fn remove_hyperlink_native(
        &mut self,
        target: &HyperlinkTarget,
        field_id: u32,
    ) -> Result<(), HwpError> {
        self.remove_hyperlink_with_format_native(target, field_id, false)
    }

    /// Studio 속성 해제: 링크로 덮은 색/밑줄만 복원한다. 정보 없는 외부 링크는 현재 서식 유지.
    pub fn remove_hyperlink_with_format_native(
        &mut self,
        target: &HyperlinkTarget,
        field_id: u32,
        restore_format: bool,
    ) -> Result<(), HwpError> {
        let edit = self.validate_existing_link(target, field_id)?;
        let mut candidate = self.hyperlink_paragraph(target)?.clone();
        let (range_idx, ctrl_idx) = (edit.range_index, edit.control_index);
        let range = candidate.field_ranges[range_idx].clone();
        let neighbor_positions = edit.picture_marker_ends.map(|_| {
            let mut positions = candidate.control_text_positions();
            positions.remove(ctrl_idx);
            positions
        });
        let formats = if restore_format {
            original_link_formats(&candidate, &range)
        } else {
            Vec::new()
        };
        let (start_raw, end_raw) = match edit.picture_marker_ends {
            Some(ends) => ends,
            None => {
                let end = raw_boundary(&candidate, range.end_char_idx);
                let start = if range.start_char_idx == range.end_char_idx {
                    end.checked_sub(8)
                        .ok_or_else(|| invalid("빈 필드 마커 좌표 오류"))?
                } else {
                    raw_boundary(&candidate, range.start_char_idx)
                };
                (start, end)
            }
        };
        if start_raw < 8 || end_raw.saturating_sub(start_raw) < 8 {
            return Err(invalid("필드 마커 좌표가 올바르지 않습니다"));
        }
        if let Some(tracking) = &mut candidate.tracking {
            tracking.delete(end_raw - 8, end_raw);
            tracking.delete(start_raw - 8, start_raw);
        }
        shift_axis(&mut candidate, end_raw, -8)?;
        shift_axis(&mut candidate, start_raw, -8)?;
        candidate.field_ranges.remove(range_idx);
        candidate.controls.remove(ctrl_idx);
        if ctrl_idx < candidate.ctrl_data_records.len() {
            candidate.ctrl_data_records.remove(ctrl_idx);
        }
        for range in &mut candidate.field_ranges {
            if range.control_idx > ctrl_idx {
                range.control_idx -= 1;
            }
        }
        if let Some(expected) = neighbor_positions {
            self.check_link_positions("remove", target, &candidate, &expected, None);
        }
        candidate.forget_para_text_if_emptied();
        self.restore_link_format(&mut candidate, formats)?;
        self.rebuild_resolved_styles();
        self.commit_hyperlink_paragraph(target, candidate, field_id)?;
        Ok(())
    }

    fn restore_link_format(
        &mut self,
        candidate: &mut Paragraph,
        formats: Vec<(usize, usize, CharShapeMods)>,
    ) -> Result<(), HwpError> {
        for (start, end, mods) in formats {
            let ids = self
                .document
                .modified_char_shape_ids(candidate.char_shape_ids_in_range(start, end), &mods);
            candidate.try_map_char_shape_range(start, end, |id| {
                ids.get(&id)
                    .copied()
                    .ok_or_else(|| invalid("원래 링크 글자 모양을 복원할 수 없습니다"))
            })?;
        }
        Ok(())
    }

    /// 셀에서 링크 한쪽과 인라인 개체를 함께 지울 때는 선택 밖의 그림도 링크 안에 남아 있을 수 있다.
    /// 먼저 실제 필드 부호만 걷고 범위 삭제가 고른 개체만 지운다.
    pub(super) fn unwrap_cell_links_for_edit(
        &mut self,
        target: &HyperlinkTarget,
        candidate: &mut Paragraph,
        ids: &[u32],
    ) -> Result<(), HwpError> {
        validate_link_ranges(candidate)?;
        for &id in ids {
            let (range, control) = find_link(candidate, id)?;
            let formats = original_link_formats(candidate, &candidate.field_ranges[range]);
            let mut positions = candidate.control_edit_positions();
            positions.remove(control);
            if !candidate.unwrap_field_control(control) {
                return Err(invalid("링크의 시작과 끝을 찾을 수 없습니다"));
            }
            self.check_link_positions("erase", target, candidate, &positions, None);
            self.restore_link_format(candidate, formats)?;
        }
        for &field_id in ids {
            self.event_log.push(DocumentEvent::HyperlinkChanged {
                section: target.section,
                para: target.para,
                cell_path: target.cell_path.clone(),
                field_id,
            });
        }
        self.rebuild_resolved_styles();
        Ok(())
    }

    fn existing_bookmark_command(&self, bookmark: &str) -> Result<String, HwpError> {
        let command = bookmark_command(bookmark)?;
        if !self.has_bookmark_named(bookmark) {
            return Err(invalid("문서에 없는 책갈피입니다"));
        }
        Ok(command)
    }

    pub(crate) fn hyperlink_paragraph(
        &self,
        target: &HyperlinkTarget,
    ) -> Result<&Paragraph, HwpError> {
        let (paragraphs, idx) = self.hyperlink_paragraph_list(target)?;
        paragraphs
            .get(idx)
            .ok_or_else(|| invalid("문단 인덱스 초과"))
    }

    fn hyperlink_paragraph_list(
        &self,
        target: &HyperlinkTarget,
    ) -> Result<(&[Paragraph], usize), HwpError> {
        let mut paragraphs = self
            .document
            .sections
            .get(target.section)
            .ok_or_else(|| invalid("구역 인덱스 초과"))?
            .paragraphs
            .as_slice();
        let mut para_idx = target.para;
        for &(ctrl_idx, cell_idx, child_para) in &target.cell_path {
            let p = paragraphs
                .get(para_idx)
                .ok_or_else(|| invalid("상위 문단 인덱스 초과"))?;
            paragraphs = p
                .controls
                .get(ctrl_idx)
                .and_then(|control| path_paragraphs(control, cell_idx))
                .ok_or_else(|| invalid("지원하지 않는 셀/글상자 경로"))?;
            para_idx = child_para;
        }
        Ok((paragraphs, para_idx))
    }

    /// 문서의 모든 링크 문단 주소. 본문·표 셀·글상자·캡션·머리말·꼬리말·각주·미주를
    /// 문서 순서로 훑어 하이퍼링크 필드가 범위로 든 문단만 돌려준다(한컴 하이퍼링크
    /// 글자 모양의 문서 전체 적용 대상). 주소는 [`Self::hyperlinks_native`]가 받는 꼴이다.
    pub fn hyperlink_targets_native(&self) -> Vec<HyperlinkTarget> {
        let mut out = Vec::new();
        for (section, sec) in self.document.sections.iter().enumerate() {
            for (para, p) in sec.paragraphs.iter().enumerate() {
                collect_hyperlink_targets(p, section, para, &mut Vec::new(), &mut out);
            }
        }
        out
    }

    fn validate_existing_link(
        &self,
        target: &HyperlinkTarget,
        field_id: u32,
    ) -> Result<LinkEditTarget, HwpError> {
        let p = self.hyperlink_paragraph(target)?;
        let (range_index, control_index) = find_link(p, field_id)?;
        let range = &p.field_ranges[range_index];
        let (start, end) = (range.start_char_idx, range.end_char_idx);
        self.validate_hyperlink_paragraph(target, start, end)?;
        let picture_marker_ends = if p.controls.iter().any(|c| matches!(c, Control::Picture(_))) {
            let bad_markers = || invalid("그림 옆 링크의 시작·끝 마커를 확인할 수 없습니다");
            if start == end || !p.markpen_marks.is_empty() {
                return Err(bad_markers());
            }
            if p.controls.iter().filter(|control| {
                matches!(control, Control::Field(field) if field.field_id == field_id)
            }).count() != 1 {
                return Err(invalid("같은 ID의 필드를 구분할 수 없습니다"));
            }
            let gaps = super::queries::field_query::raw_slot_gaps(p)?;
            let positions = p.control_text_positions();
            validate_link_picture_boundary(p, &positions, control_index, start, end)?;
            let begin = crate::serializer::body_text::control_stream_slots(p)[control_index]
                .map(|(slot, _)| slot)
                .ok_or_else(bad_markers)?;
            let close = crate::serializer::body_text::field_stream_ends(p)[range_index]
                .ok_or_else(bad_markers)?;
            let check_slot = |slot: u32, gap: usize| {
                let (lower, upper) = gaps[gap];
                slot.checked_add(8)
                    .filter(|after| {
                        slot >= lower && *after <= upper && (slot - lower).is_multiple_of(8)
                    })
                    .ok_or_else(bad_markers)
            };
            Some((check_slot(begin, start)?, check_slot(close, end)?))
        } else {
            None
        };
        Ok(LinkEditTarget {
            range_index,
            control_index,
            picture_marker_ends,
        })
    }

    /// 그림이 있는 문단의 링크 편집 뒤, 다른 개체의 글자 위치·원시 슬롯·링크 경계 그림의 저장
    /// 순서가 예상과 다르면 진단 한 줄을 남긴다. 편집은 거절하지 않는다 — 위치 장부가 맞는지는
    /// 테스트가 확인한다. `link` 는 (링크 컨트롤, 시작, 끝) 글자 위치다.
    fn check_link_positions(
        &self,
        op: &str,
        target: &HyperlinkTarget,
        candidate: &Paragraph,
        expected: &[usize],
        link: Option<(usize, usize, usize)>,
    ) {
        let check = if super::queries::field_query::raw_slot_gaps(candidate).is_err() {
            "raw-slots"
        } else if candidate.control_edit_positions() != expected {
            "positions"
        } else if link.is_some_and(|(control, start, end)| {
            validate_link_picture_boundary(candidate, expected, control, start, end).is_err()
        }) {
            "picture-boundary"
        } else {
            return;
        };
        self.record_diagnostic(format!(
            "hyperlink-positions-mismatch op={op} section={} para={} depth={} check={check}",
            target.section,
            target.para,
            target.cell_path.len()
        ));
    }

    fn validate_hyperlink_paragraph(
        &self,
        target: &HyperlinkTarget,
        start: usize,
        end: usize,
    ) -> Result<(), HwpError> {
        let p = self.hyperlink_paragraph(target)?;
        validate_link_ranges(p)?;
        // 각주·개체·여러 문단 필드가 함께 있어도 링크를 편집한다. 그림은 링크 밖에
        // 남길 수 있는지 확인하고, 경계에 걸린 그림의 저장 순서는 따로 검사한다.
        if p.controls.iter().any(|c| matches!(c, Control::Picture(_))) {
            let positions = p.control_edit_positions();
            for (idx, control) in p.controls.iter().enumerate() {
                if let Control::Picture(picture) = control {
                    if picture.image_attr.bin_data_id == 0
                        || (start < positions[idx] && positions[idx] < end)
                    {
                        return Err(invalid(
                            "링크 안에 있거나 원본을 확인할 수 없는 그림이 있습니다",
                        ));
                    }
                }
            }
        }
        Ok(())
    }

    fn commit_hyperlink_paragraph(
        &mut self,
        target: &HyperlinkTarget,
        candidate: Paragraph,
        field_id: u32,
    ) -> Result<(), HwpError> {
        let section = target.section;
        let para = target.para;
        let axis_changed = candidate.stored_text_partition_dirty;
        if target.cell_path.is_empty() {
            let stored_end = crate::renderer::composer::paragraph_flow_end(
                &self.document.sections[section].paragraphs[para],
            );
            self.document.sections[section].paragraphs[para] = candidate;
            if axis_changed {
                self.reflow_paragraph(section, para);
                let hwp3_layout = self.document.layout_profile().hwp3_layout();
                crate::renderer::composer::recalculate_section_vpos(
                    &mut self.document.sections[section].paragraphs,
                    para,
                    None,
                    stored_end,
                    &self.styles,
                    self.dpi,
                    hwp3_layout,
                );
                self.recompose_paragraph(section, para);
            }
        } else {
            *self.get_cell_paragraph_mut_by_path(section, para, &target.cell_path)? = candidate;
            let path = &target.cell_path;
            if axis_changed {
                let inner_para = path.last().unwrap().2;
                self.reflow_cell_paragraph_by_path(section, para, path, inner_para);
                self.recalculate_cell_paragraph_vpos_by_path(section, para, path, inner_para, None);
            }
            self.mark_cell_control_dirty(section, para, path[0].0);
        }
        self.document.sections[section].raw_stream = None;
        self.mark_section_dirty(section);
        self.paginate_if_needed();
        self.invalidate_page_tree_cache();
        self.event_log.push(DocumentEvent::HyperlinkChanged {
            section,
            para,
            cell_path: target.cell_path.clone(),
            field_id,
        });
        Ok(())
    }
}

/// 경로 항목 (컨트롤, 셀) 이 가리키는 문단 목록. 셀 65534는 표·도형 캡션, 그림 캡션·
/// 머리말·꼬리말·각주·미주는 셀 0이다(`get_cell_paragraphs_mut_by_path`와 같은 꼴).
fn path_paragraphs(control: &Control, cell_idx: usize) -> Option<&[Paragraph]> {
    match control {
        Control::Table(table) if cell_idx == 65534 => Some(&table.caption.as_ref()?.paragraphs),
        Control::Table(table) => Some(&table.cells.get(cell_idx)?.paragraphs),
        Control::Shape(shape) if cell_idx == 65534 => {
            Some(&DocumentCore::shape_caption_ref(shape)?.paragraphs)
        }
        Control::Shape(shape) => Some(&super::helpers::get_textbox_at(shape, cell_idx)?.paragraphs),
        Control::Picture(picture) if cell_idx == 0 => Some(&picture.caption.as_ref()?.paragraphs),
        Control::Equation(picture) if cell_idx == 0 => Some(&picture.caption.as_ref()?.paragraphs),
        Control::Footnote(note) if cell_idx == 0 => Some(&note.paragraphs),
        Control::Endnote(note) if cell_idx == 0 => Some(&note.paragraphs),
        Control::HiddenComment(comment) if cell_idx == 0 => Some(&comment.paragraphs),
        _ if cell_idx == 0 => control.header_footer_paragraphs().map(Vec::as_slice),
        _ => None,
    }
}

/// 컨트롤이 품은 문단 목록들(표 셀·글상자·캡션·머리말·꼬리말·각주·미주)과 그 경로 셀 번호.
/// 숨은 설명은 따로 문서로 열어 고치므로 경로로만 짚고 이 목록에는 넣지 않는다.
pub(crate) fn child_lists(control: &Control) -> Vec<(usize, &[Paragraph])> {
    let cells: Vec<usize> = match control {
        Control::Table(table) => (0..table.cells.len()).chain([65534]).collect(),
        Control::Shape(shape) => (0..shape.textbox_shape_count()).chain([65534]).collect(),
        Control::HiddenComment(_) => Vec::new(),
        _ => vec![0],
    };
    cells
        .into_iter()
        .filter_map(|cell| Some((cell, path_paragraphs(control, cell)?)))
        .collect()
}

/// 문단과 그 안 문단을 문서 순서로 모두 훑는다.
pub(crate) fn walk_paragraphs<'a>(paragraphs: &'a [Paragraph], f: &mut dyn FnMut(&'a Paragraph)) {
    for p in paragraphs {
        f(p);
        for control in &p.controls {
            for (_, inner) in child_lists(control) {
                walk_paragraphs(inner, f);
            }
        }
    }
}

/// 문단 `p`와 그 안의 표·그림(그리기 개체 포함)·수식·각주·미주를 [표, 그림, 수식, 각주, 미주]
/// 목록에 문서 순서로 더한다.
fn collect_link_objects(
    p: &Paragraph,
    section: usize,
    para: usize,
    path: &mut Vec<(usize, usize, usize)>,
    out: &mut [Vec<serde_json::Value>; 5],
) {
    for (ctrl_idx, control) in p.controls.iter().enumerate() {
        let kind = match control {
            Control::Table(_) => Some(0),
            Control::Picture(_) | Control::Shape(_) => Some(1),
            Control::Equation(_) => Some(2),
            Control::Footnote(_) => Some(3),
            Control::Endnote(_) => Some(4),
            _ => None,
        };
        if let Some(kind) = kind {
            out[kind].push(serde_json::json!({
                "section": section,
                "para": para,
                "cellPath": path.clone(),
                "control": ctrl_idx,
                "id": object_instance_id(control).unwrap_or(0),
            }));
        }
        for (cell_idx, paragraphs) in child_lists(control) {
            for (child, inner) in paragraphs.iter().enumerate() {
                path.push((ctrl_idx, cell_idx, child));
                collect_link_objects(inner, section, para, path, out);
                path.pop();
            }
        }
    }
}

pub(crate) fn is_outline(doc: &crate::model::document::Document, p: &Paragraph) -> bool {
    doc.doc_info
        .para_shapes
        .get(p.para_shape_id as usize)
        .is_some_and(|s| s.head_type == crate::model::style::HeadType::Outline)
}

/// 문단 인스턴스 ID(HWP5 PARA_HEADER instanceId, HWPX `hp:p id`). 없으면 0이다.
pub(crate) fn paragraph_instance_id(p: &Paragraph) -> u32 {
    p.raw_header_extra
        .get(6..10)
        .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

pub(crate) fn set_paragraph_instance_id(p: &mut Paragraph, id: u32) {
    if p.raw_header_extra.len() < 10 {
        p.raw_header_extra.resize(10, 0);
    }
    p.raw_header_extra[6..10].copy_from_slice(&id.to_le_bytes());
}

/// 링크·상호 참조 대상이 되는 개체(표·그림·도형·수식·각주·미주)의 인스턴스 ID.
fn object_instance_id(control: &Control) -> Option<u32> {
    match control {
        Control::Table(t) => Some(t.common.instance_id),
        Control::Picture(p) => Some(p.common.instance_id),
        Control::Equation(e) => Some(e.common.instance_id),
        Control::Shape(s) => Some(s.common().instance_id),
        Control::Footnote(n) => Some(n.instance_id),
        Control::Endnote(n) => Some(n.instance_id),
        _ => None,
    }
}

/// 상호 참조 Command(`?#번호;종류;내용;링크;열기;`)의 대상 종류 번호(한컴 표·그림·수식·각주·미주·
/// 개요·책갈피 차례)에서 개요. 하이퍼링크 대상 번호와는 다른 차례다.
const XREF_COMMAND_OUTLINE: &str = "5";
/// 상호 참조 대상 ID를 매길 때만 쓰는 각주·미주 종류(하이퍼링크 대상 번호 밖의 값).
pub(crate) const XREF_TARGET_FOOTNOTE: u8 = 101;
pub(crate) const XREF_TARGET_ENDNOTE: u8 = 102;

/// 다른 문서가 참조하는지 알 수 없으므로 모든 개요 번호를 보존한다.
/// 개요 서식을 바꿔도 이 문서의 링크와 상호 참조가 가리키는 번호는 남긴다.
pub(crate) fn reserved_outline_ids(
    doc: &crate::model::document::Document,
) -> std::collections::HashSet<u32> {
    let mut ids = std::collections::HashSet::new();
    for sec in &doc.sections {
        walk_paragraphs(&sec.paragraphs, &mut |p| {
            if is_outline(doc, p) {
                let id = paragraph_instance_id(p);
                if id != 0 {
                    ids.insert(id);
                }
            }
            for c in &p.controls {
                let command = match c {
                    Control::Field(f) if f.field_type == FieldType::CrossRef => {
                        let mut parts = f.command.split(';');
                        if let (Some(path), Some(XREF_COMMAND_OUTLINE)) =
                            (parts.next(), parts.next())
                        {
                            if let Some(id) = path.strip_prefix("?#").and_then(|n| n.parse().ok()) {
                                ids.insert(id);
                            }
                        }
                        continue;
                    }
                    Control::Field(f) => &f.command,
                    _ => match drawing_href(c) {
                        Some(href) => href,
                        None => continue,
                    },
                };
                if let Some(link) = hwp_link(command) {
                    if link.path.is_empty() && link.target_type == LINK_TARGET_OUTLINE {
                        if let Some(id) = link.anchor.strip_prefix('#').and_then(|n| n.parse().ok())
                        {
                            ids.insert(id);
                        }
                    }
                }
            }
        });
    }
    ids
}

/// 문단 `p`에 링크가 있으면 그 주소를 더하고, 컨트롤 안 문단 목록으로 내려간다.
fn collect_hyperlink_targets(
    p: &Paragraph,
    section: usize,
    para: usize,
    path: &mut Vec<(usize, usize, usize)>,
    out: &mut Vec<HyperlinkTarget>,
) {
    if p.field_ranges.iter().any(|r| {
        matches!(
            p.controls.get(r.control_idx),
            Some(Control::Field(field)) if field.field_type == FieldType::Hyperlink
        )
    }) {
        out.push(HyperlinkTarget {
            section,
            para,
            cell_path: path.clone(),
        });
    }
    for (ctrl_idx, control) in p.controls.iter().enumerate() {
        for (cell_idx, paragraphs) in child_lists(control) {
            // 경로 마지막 항목의 문단 번호가 지금 문단 `p`다. 그 컨트롤 안으로 한 겹 더 간다.
            for (child, inner) in paragraphs.iter().enumerate() {
                path.push((ctrl_idx, cell_idx, child));
                collect_hyperlink_targets(inner, section, para, path, out);
                path.pop();
            }
        }
    }
}

fn invalid(message: &str) -> HwpError {
    HwpError::InvalidField(message.into())
}

fn validate_link_ranges(p: &Paragraph) -> Result<(), HwpError> {
    let len = p.text.chars().count();
    if p.field_ranges.iter().any(|r| {
        r.start_char_idx > r.end_char_idx
            || r.end_char_idx > len
            || r.control_idx >= p.controls.len()
    }) || p.char_offsets.len() != len
    {
        return Err(invalid("필드 범위가 문단과 일치하지 않습니다"));
    }
    Ok(())
}

fn original_link_formats(p: &Paragraph, range: &FieldRange) -> Vec<(usize, usize, CharShapeMods)> {
    match &p.controls[range.control_idx] {
        Control::Field(f) => f
            .hyperlink_format
            .as_ref()
            .filter(|f| f.valid_for(range.end_char_idx - range.start_char_idx))
            .map(|f| f.edits(range.start_char_idx))
            .unwrap_or_default(),
        _ => Vec::new(),
    }
}

pub(super) fn crossed_cell_links(p: &Paragraph, start: usize, end: usize) -> Vec<u32> {
    use super::helpers::{logical_objects_at, text_to_logical_offset};
    p.field_ranges
        .iter()
        .filter_map(|range| {
            let Control::Field(field) = p.controls.get(range.control_idx)? else {
                return None;
            };
            if field.field_type != FieldType::Hyperlink
                || range.start_char_idx >= range.end_char_idx
                || range.end_char_idx > p.char_offsets.len()
            {
                return None;
            }
            // 시작 글자 앞의 개체와 끝 글자 뒤의 개체는 링크 바깥이다.
            let from = text_to_logical_offset(p, range.start_char_idx)
                + logical_objects_at(p, range.start_char_idx);
            let to = text_to_logical_offset(p, range.end_char_idx);
            ((start < from && from < end && end <= to) || (from <= start && start < to && to < end))
                .then_some(field.field_id)
        })
        .collect()
}

fn find_link(p: &Paragraph, id: u32) -> Result<(usize, usize), HwpError> {
    let mut matches = p.field_ranges.iter().enumerate().filter_map(|(idx, r)| {
        match p.controls.get(r.control_idx) {
            Some(Control::Field(f)) if f.field_type == FieldType::Hyperlink && f.field_id == id => {
                Some((idx, r.control_idx))
            }
            _ => None,
        }
    });
    let first = matches
        .next()
        .ok_or_else(|| invalid("하이퍼링크 필드를 찾을 수 없습니다"))?;
    if matches.next().is_some() {
        return Err(invalid("하이퍼링크 필드 ID가 중복되어 편집할 수 없습니다"));
    }
    Ok(first)
}

/// 같은 글자 경계의 그림이 링크 안쪽으로 들어가지 않았는지 실제 저장 순서로 확인한다.
fn validate_link_picture_boundary(
    paragraph: &Paragraph,
    positions: &[usize],
    link_control: usize,
    start: usize,
    end: usize,
) -> Result<(), HwpError> {
    let boundary_pictures = paragraph
        .controls
        .iter()
        .enumerate()
        .filter(|&(index, control)| {
            matches!(control, Control::Picture(_))
                && (positions[index] == start || positions[index] == end)
        });
    let mut boundary_pictures = boundary_pictures.peekable();
    if boundary_pictures.peek().is_none() {
        return Ok(());
    }

    let bad_order = || invalid("링크 경계의 그림이 링크 밖에 남는지 확인할 수 없습니다");
    let slots = crate::serializer::body_text::control_stream_slots(paragraph);
    let (begin, _) = slots[link_control].ok_or_else(bad_order)?;
    let range_index = paragraph
        .field_ranges
        .iter()
        .position(|range| range.control_idx == link_control)
        .ok_or_else(bad_order)?;
    let close = crate::serializer::body_text::field_stream_ends(paragraph)[range_index]
        .ok_or_else(bad_order)?;
    for (index, _) in boundary_pictures {
        let (picture, _) = slots[index].ok_or_else(bad_order)?;
        if (positions[index] == start && picture >= begin)
            || (positions[index] == end && picture <= close)
        {
            return Err(bad_order());
        }
    }
    Ok(())
}

fn raw_boundary(p: &Paragraph, offset: usize) -> u32 {
    p.char_offsets
        .get(offset)
        .copied()
        .unwrap_or(p.char_count.saturating_sub(1))
}

/// 8-unit 마커를 넣거나 빼며 모든 raw UTF-16 참조 축을 함께 옮긴다.
/// 첫 글자 서식의 0 anchor는 그대로 둔다. 표시 문자 인덱스는 변하지 않는다.
fn shift_axis(p: &mut Paragraph, boundary: u32, delta: i32) -> Result<(), HwpError> {
    let shift = |v: &mut u32| -> Result<(), HwpError> {
        if *v >= boundary {
            *v = v
                .checked_add_signed(delta)
                .ok_or_else(|| invalid("필드 좌표 범위 초과"))?;
        }
        Ok(())
    };
    for v in &mut p.char_offsets {
        shift(v)?;
    }
    for shape in &mut p.char_shapes {
        if shape.start_pos != 0 {
            shift(&mut shape.start_pos)?;
        }
    }
    for range in &mut p.range_tags {
        shift(&mut range.start)?;
        shift(&mut range.end)?;
    }
    // 형광펜 표지는 저장의 정본이라 그려지는 RangeTag 와 함께 옮긴다.
    for mark in &mut p.markpen_marks {
        if let Some(pos) = &mut mark.utf16_pos {
            shift(pos)?;
        }
    }
    // 기존 저장 줄 경계는 HWPX 별도 축일 수 있으므로 재조판한다.
    p.invalidate_stored_text_partition();
    p.char_count = p
        .char_count
        .checked_add_signed(delta)
        .ok_or_else(|| invalid("문단 길이 범위 초과"))?;
    Ok(())
}
