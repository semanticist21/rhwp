//! 책갈피 조회/조작 기능
//!
//! 한컴 책갈피는 두 가지다. 보통 책갈피는 글자 사이의 `Control::Bookmark`(8유닛 `bokm`)이고,
//! 블록 책갈피는 고른 범위를 감싼 `%bmk` 필드(`Field{field_type: Bookmark}`)다. 블록이 여러
//! 문단에 걸치면 시작 문단에 필드가, 끝 문단에 고아 끝 표지(`OrphanFieldEnd`)가 든다.
//! 둘 다 본문뿐 아니라 표 셀·글상자·캡션·각주·미주·숨은 설명·머리말·꼬리말·바탕쪽에 놓일 수 있어,
//! `*At` API는 [`BookmarkPlace`] 주소로 그 문단을 가리킨다.

use super::field_slots::{field_anchor, wrap_field_slots, FieldPoint};
use crate::document_core::commands::ControlCodeStep;
use crate::document_core::helpers::logical_paragraph_length;
use crate::document_core::{header_footer_apply_from_u8, master_page_slot, DocumentCore};
use crate::error::HwpError;
use crate::model::control::{
    Bookmark, Control, Field, FieldType, IndexMark, Parameter, ParameterList,
};
use crate::model::paragraph::{FieldRange, OrphanFieldEnd, Paragraph};
use crate::model::shape::ObjectNumberingType;
use crate::parser::tags;

/// 책갈피가 든 문단의 주소.
///
/// `header_footer`가 없으면 `para`는 본문 문단이고 `cell_path`는 그 문단에서 시작하는
/// (컨트롤, 셀, 안쪽 문단) 경로다. `header_footer`가 있으면 `para`는 그 머리말·꼬리말
/// (`apply_to` 0~2)이나 바탕쪽(`apply_to` 16 이상)의 문단이고 경로는 그 문단에서 시작한다.
/// 셀 65534는 표·도형 캡션, 그림 캡션·각주·미주·숨은 설명·머리말·꼬리말은 셀 0이다.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BookmarkPlace {
    pub section: usize,
    pub para: usize,
    #[serde(default)]
    pub cell_path: Vec<(usize, usize, usize)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub header_footer: Option<BookmarkHeaderFooter>,
}

/// 구역의 머리말·꼬리말 정의(그 종류·적용 범위의 첫 컨트롤)나 바탕쪽.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BookmarkHeaderFooter {
    pub is_header: bool,
    pub apply_to: u8,
}

/// 책갈피 정보
#[derive(Debug, Clone)]
struct BookmarkInfo {
    name: String,
    sec: usize,
    /// 본문 책갈피면 그 문단, 셀·주석·머리말 안이면 그 영역을 가진 본문 문단(바탕쪽은 0)
    para: usize,
    ctrl_idx: usize,
    /// 텍스트 내 위치 (정렬용). 중첩 책갈피는 옛 계약대로 0이다.
    char_pos: usize,
    place: BookmarkPlace,
    /// 경로 항목마다 그 컨트롤이 품은 영역의 종류
    areas: Vec<&'static str>,
    /// 블록 책갈피의 끝: 같은 문단 목록 안의 (문단, 글자 자리). 보통 책갈피면 None이다.
    end: Option<FieldPoint>,
    start_logical: usize,
    /// 그 문단의 글자 자리. 블록이면 시작이다.
    start: usize,
}

impl DocumentCore {
    /// 문서 내 모든 책갈피 목록을 JSON으로 반환한다(문서 순서). 블록 책갈피(`kind: "block"`)도
    /// 함께 주며, `place`는 `*At` API가 받는 주소다.
    pub fn get_bookmarks_native(&self) -> Result<String, HwpError> {
        let bookmarks = self.collect_bookmarks();
        let items: Vec<String> = bookmarks
            .iter()
            .map(|b| {
                let end = b
                    .end
                    .map(|at| format!(",\"endPara\":{},\"end\":{},\"startLogical\":{},\"endLogical\":{}",at.paragraph,at.text,b.start_logical,at.logical))
                    .unwrap_or_default();
                format!(
                    "{{\"name\":{},\"sec\":{},\"para\":{},\"ctrlIdx\":{},\"charPos\":{},\"kind\":\"{}\",\"place\":{},\"areas\":{},\"start\":{}{}}}",
                    json_escape(&b.name),
                    b.sec,
                    b.para,
                    b.ctrl_idx,
                    b.char_pos,
                    if b.end.is_some() { "block" } else { "point" },
                    serde_json::to_string(&b.place).unwrap_or_else(|_| "null".into()),
                    serde_json::to_string(&b.areas).unwrap_or_else(|_| "[]".into()),
                    b.start,
                    end
                )
            })
            .collect();
        Ok(format!("[{}]", items.join(",")))
    }

    /// `addBookmarkAt`: 주소 문단의 글자 자리에 보통 책갈피를 넣는다.
    pub fn add_bookmark_at_native(
        &mut self,
        place: &BookmarkPlace,
        offset: usize,
        name: &str,
    ) -> Result<String, HwpError> {
        self.insert_point_at(place, offset, name, false)
    }

    /// 글자 자리가 같은 두 각주 사이처럼 논리 캐럿만 다른 자리에 책갈피를 넣는다.
    pub fn add_bookmark_at_logical_native(
        &mut self,
        place: &BookmarkPlace,
        logical_offset: usize,
        name: &str,
    ) -> Result<String, HwpError> {
        self.insert_point_at(place, logical_offset, name, true)
    }

    fn insert_point_at(
        &mut self,
        place: &BookmarkPlace,
        offset: usize,
        name: &str,
        logical: bool,
    ) -> Result<String, HwpError> {
        if let Some(error) = self.bookmark_name_error(name, None) {
            return Ok(error);
        }
        let (list, idx) = self.bookmark_list_mut(place)?;
        let paragraph = list.get_mut(idx).ok_or_else(|| invalid("문단 범위 초과"))?;
        let (offset, before) = if logical {
            use crate::document_core::helpers::{logical_paragraph_length, logical_to_text_slot};
            if offset > logical_paragraph_length(paragraph) {
                return Err(invalid("책갈피 자리가 문단 끝을 넘습니다"));
            }
            let (text, before) = logical_to_text_slot(paragraph, offset);
            (text, Some(before))
        } else {
            (offset, None)
        };
        if offset > paragraph.text.chars().count() {
            return Err(invalid("글자 자리가 문단 끝을 넘습니다"));
        }
        let insert_idx = insert_point_bookmark(paragraph, offset, before, name);
        self.shift_active_field(place, insert_idx, true);
        self.bookmark_edited(place);
        Ok(r#"{"ok":true}"#.to_string())
    }

    /// 한컴 색인 표시 넣기(Ctrl+K,I): 주소 문단의 글자 자리에 찾아보기 표시(`idxm`)를 넣고 그 컨트롤 번호를 돌려준다.
    /// 같은 자리의 개체·각주 뒤에 든다.
    pub fn add_index_mark_at_native(
        &mut self,
        place: &BookmarkPlace,
        offset: usize,
        first: &str,
        second: &str,
    ) -> Result<usize, HwpError> {
        let (first_key, second_key) = index_mark_keys(first, second)?;
        let (list, idx) = self.bookmark_list_mut(place)?;
        let paragraph = list.get_mut(idx).ok_or_else(|| invalid("문단 범위 초과"))?;
        if offset > paragraph.text.chars().count() {
            return Err(invalid("글자 자리가 문단 끝을 넘습니다"));
        }
        let mark = Control::IndexMark(IndexMark {
            first_key,
            second_key,
        });
        let insert_idx = find_control_insert_index(paragraph, offset);
        let insert_idx = insert_point_control(paragraph, insert_idx, offset, mark, None);
        self.shift_active_field(place, insert_idx, true);
        self.bookmark_edited(place);
        Ok(insert_idx)
    }

    /// 새 범위 교정 부호의 순번. 한컴처럼 문서에서 가장 큰 순번 다음이다.
    pub(crate) fn next_proof_order(&self) -> u32 {
        self.control_codes_native(&["교정 부호".to_string()])
            .iter()
            .filter_map(|code| code.proof.as_ref())
            .map(|proof| proof.order)
            .max()
            .unwrap_or(0)
            + 1
    }

    /// 한컴 교정 부호 넣기: 주소 문단의 `start`부터 같은 문단 목록의 `end_para` 문단 `end`까지를 교정 부호
    /// 필드로 감싼다. `mark`는 OWPML `type`에서 `PROOFREADING_MARKS_`를 뗀 이름이다. 글 자리 하나에 두는
    /// 부호(띄움표 묶음·나눔표)는 빈 범위를 준다. 다른 필드와 엇갈리면 넣지 않고 `None`, 넣으면 범위 부호의
    /// 순번(글 자리 부호는 0)이다. 나눔표 명령은 짝 부호의 순번으로 끝난다.
    pub fn insert_proof_mark_native(
        &mut self,
        place: &BookmarkPlace,
        start: usize,
        end_para: usize,
        end: usize,
        mark: &str,
        command: &str,
    ) -> Result<Option<u32>, HwpError> {
        let raw_type = format!("{}{mark}", tags::PROOFREADING_TYPE_PREFIX);
        let ctrl_id = tags::owpml_extra_field_ctrl_id(&raw_type)
            .ok_or_else(|| invalid("모르는 교정 부호입니다"))?;
        let field_id = self.next_click_here_field_id();
        let point = matches!(mark, "SIGN" | "SPLIT");
        let order = if point { 0 } else { self.next_proof_order() };
        let field = Field {
            memo_index: order,
            field_type: FieldType::Unknown,
            raw_type: Some(raw_type),
            ctrl_id,
            field_id,
            // 한컴이 `%unk`로 묶어 적는 부호도 `fieldid`는 종류마다 다르다.
            instance_id: Some(tags::revision_marker(command).unwrap_or(ctrl_id)),
            command: command.to_string(),
            // 한컴 12.30 저장본처럼 나눔표만 고침 표시(dirty) 없이 둔다.
            properties: if mark == "SPLIT" { 0 } else { 1 << 15 },
            parameters: ParameterList {
                name: Some(String::new()),
                items: vec![
                    Parameter::Integer {
                        name: Some("Prop".into()),
                        value: 0,
                    },
                    Parameter::String {
                        name: Some("Command".into()),
                        value: command.to_string(),
                        preserve_space: false,
                    },
                ],
            },
            ..Default::default()
        };
        if point {
            let (list, idx) = self.bookmark_list_mut(place)?;
            let paragraph = list.get_mut(idx).ok_or_else(|| invalid("문단 범위 초과"))?;
            if idx != end_para || start != end || start > paragraph.text.chars().count() {
                return Err(invalid("글 자리 하나에 두는 교정 부호입니다"));
            }
            let (_, control) = super::field_query::insert_field_in_para(paragraph, start, field)?;
            self.shift_active_field(place, control, true);
            self.bookmark_edited(place);
            return Ok(Some(order));
        }
        let wrapped = self.wrap_field(
            place,
            start,
            (end_para, end),
            false,
            field,
            ("교정 부호는", "교정 부호를"),
        )?;
        Ok(wrapped.then_some(order))
    }

    /// 색인 표시를 본문 또는 중첩 문단의 글자 위치에 삽입한다.
    pub fn insert_index_mark_native(
        &mut self,
        sec: usize,
        para: usize,
        offset: usize,
        first_key: &str,
        second_key: &str,
    ) -> Result<String, HwpError> {
        self.insert_index_mark_by_path_native(sec, para, &[], offset, first_key, second_key)
    }

    pub fn insert_index_mark_by_path_native(
        &mut self,
        sec: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        offset: usize,
        first_key: &str,
        second_key: &str,
    ) -> Result<String, HwpError> {
        if first_key.trim().is_empty()
            || [first_key, second_key]
                .iter()
                .any(|key| key.encode_utf16().count() > u16::MAX as usize)
        {
            return Err(invalid("색인 첫째 키가 비었거나 키가 너무 깁니다"));
        }
        let place = BookmarkPlace {
            section: sec,
            para,
            cell_path: path.to_vec(),
            header_footer: None,
        };
        let (list, idx) = self.bookmark_list_mut(&place)?;
        let paragraph = list.get_mut(idx).ok_or_else(|| invalid("문단 범위 초과"))?;
        if offset > paragraph.text.chars().count() {
            return Err(invalid("글자 자리가 문단 끝을 넘습니다"));
        }
        let control = Control::IndexMark(IndexMark {
            first_key: first_key.to_owned(),
            second_key: second_key.to_owned(),
        });
        let index = find_control_insert_index(paragraph, offset);
        let index = insert_point_control(paragraph, index, offset, control, None);
        self.shift_active_field(&place, index, true);
        self.bookmark_edited(&place);
        Ok(serde_json::json!({"ok": true, "controlIndex": index}).to_string())
    }

    pub fn remove_index_mark_native(
        &mut self,
        sec: usize,
        para: usize,
        offset: usize,
    ) -> Result<String, HwpError> {
        self.remove_index_mark_by_path_native(sec, para, &[], offset)
    }

    /// 같은 자리의 여러 색인 중 문서 순서 첫 표시 하나만 삭제한다.
    pub fn remove_index_mark_by_path_native(
        &mut self,
        sec: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        offset: usize,
    ) -> Result<String, HwpError> {
        let place = BookmarkPlace {
            section: sec,
            para,
            cell_path: path.to_vec(),
            header_footer: None,
        };
        let (list, idx) = self.bookmark_list_mut(&place)?;
        let paragraph = list.get_mut(idx).ok_or_else(|| invalid("문단 범위 초과"))?;
        let positions = paragraph.control_edit_positions();
        let Some(index) = paragraph
            .controls
            .iter()
            .enumerate()
            .position(|(i, control)| {
                matches!(control, Control::IndexMark(_)) && positions.get(i) == Some(&offset)
            })
        else {
            return Ok(r#"{"ok":false,"error":"해당 위치에 색인 표시가 없습니다."}"#.to_string());
        };
        remove_point_control(paragraph, index)?;
        self.shift_active_field(&place, index, false);
        self.bookmark_edited(&place);
        Ok(r#"{"ok":true}"#.to_string())
    }

    /// 저장된 색인 표시와 실제 글자 위치를 문서 순서로 조회한다. page는 0 기반이다.
    pub fn get_index_marks_native(&self) -> Result<String, HwpError> {
        let mut marks = Vec::new();
        for (sec, section) in self.document.sections.iter().enumerate() {
            for (para, paragraph) in section.paragraphs.iter().enumerate() {
                let place = BookmarkPlace {
                    section: sec,
                    para,
                    cell_path: Vec::new(),
                    header_footer: None,
                };
                self.index_marks_in_paragraph(paragraph, &place, &mut marks);
            }
            for (slot, master) in section.section_def.master_pages.iter().enumerate() {
                for (para, paragraph) in master.paragraphs.iter().enumerate() {
                    let place = BookmarkPlace {
                        section: sec,
                        para,
                        cell_path: Vec::new(),
                        header_footer: Some(BookmarkHeaderFooter {
                            is_header: false,
                            apply_to: crate::document_core::MASTER_PAGE_APPLY_BASE + slot as u8,
                        }),
                    };
                    self.index_marks_in_paragraph(paragraph, &place, &mut marks);
                }
            }
        }
        Ok(serde_json::Value::Array(marks).to_string())
    }

    fn index_marks_in_paragraph(
        &self,
        paragraph: &Paragraph,
        place: &BookmarkPlace,
        marks: &mut Vec<serde_json::Value>,
    ) {
        let positions = paragraph.control_edit_positions();
        for (index, control) in paragraph.controls.iter().enumerate() {
            if let Control::IndexMark(mark) = control {
                let offset = positions.get(index).copied().unwrap_or(0);
                let rect = if place.header_footer.is_some() {
                    None
                } else if place.cell_path.is_empty() {
                    self.get_cursor_rect_native(place.section, place.para, offset)
                        .ok()
                } else {
                    self.get_cursor_rect_by_path_native(
                        place.section,
                        place.para,
                        &Self::format_path_json(&place.cell_path),
                        offset,
                    )
                    .ok()
                };
                let page = rect
                    .and_then(|json| serde_json::from_str::<serde_json::Value>(&json).ok())
                    .and_then(|rect| rect.get("pageIndex").and_then(serde_json::Value::as_u64))
                    .or_else(|| {
                        if place.header_footer.is_some() || !place.cell_path.is_empty() {
                            return None;
                        }
                        let pages = self
                            .find_pages_for_paragraph(place.section, place.para)
                            .ok()?;
                        match pages.as_slice() {
                            [only] => Some(u64::from(*only)),
                            _ => None,
                        }
                    });
                marks.push(serde_json::json!({
                    "sec": place.section, "para": place.para, "offset": offset,
                    "firstKey": mark.first_key, "secondKey": mark.second_key,
                    "page": page, "controlIndex": index, "place": place,
                }));
            }
            for (cell, area, children) in child_lists(control) {
                for (inner, child) in children.iter().enumerate() {
                    let mut child_place = place.clone();
                    if place.cell_path.is_empty()
                        && place.header_footer.is_none()
                        && matches!(area, "header" | "footer")
                    {
                        let (is_header, apply_to) = match control {
                            Control::Header(header) => (true, header.apply_to),
                            Control::Footer(footer) => (false, footer.apply_to),
                            _ => unreachable!(),
                        };
                        if self.find_header_footer_control(place.section, is_header, apply_to)
                            == Some((place.para, index))
                        {
                            child_place.para = inner;
                            child_place.header_footer = Some(BookmarkHeaderFooter {
                                is_header,
                                apply_to: crate::document_core::header_footer_apply_to_u8(apply_to),
                            });
                        } else {
                            child_place.cell_path.push((index, cell, inner));
                        }
                    } else {
                        child_place.cell_path.push((index, cell, inner));
                    }
                    self.index_marks_in_paragraph(child, &child_place, marks);
                }
            }
        }
    }

    /// `addBlockBookmark`: 주소 문단의 `start`부터 같은 문단 목록의 `end_para` 문단 `end`까지를
    /// 한컴 블록 책갈피(`%bmk` 필드)로 감싼다. 글은 그대로 두고, 다른 필드와 엇갈리는 범위는 거절한다.
    pub fn add_block_bookmark_native(
        &mut self,
        place: &BookmarkPlace,
        start: usize,
        end_para: usize,
        end: usize,
        name: &str,
    ) -> Result<String, HwpError> {
        self.insert_block_at(place, start, (end_para, end), name, false)
    }

    /// 수식이나 그림 등 글자처럼 놓인 개체도 한 자리씩 센 선택 범위를 감싼다.
    pub fn add_block_bookmark_logical_native(
        &mut self,
        place: &BookmarkPlace,
        start: usize,
        end_para: usize,
        end: usize,
        name: &str,
    ) -> Result<String, HwpError> {
        self.insert_block_at(place, start, (end_para, end), name, true)
    }

    fn insert_block_at(
        &mut self,
        place: &BookmarkPlace,
        start: usize,
        end: (usize, usize),
        name: &str,
        logical: bool,
    ) -> Result<String, HwpError> {
        if let Some(error) = self.bookmark_name_error(name, None) {
            return Ok(error);
        }
        let field_id = self.next_click_here_field_id();
        let field = Field {
            field_type: FieldType::Bookmark,
            ctrl_id: tags::FIELD_BOOKMARK,
            field_id,
            ctrl_data_name: Some(name.to_string()),
            // 한컴 12.30 저장본처럼 수정됨 표식(dirty)과 매개변수 Prop=2를 둔다.
            properties: 1 << 15,
            parameters: ParameterList {
                name: Some(String::new()),
                items: vec![Parameter::Integer {
                    name: Some("Prop".into()),
                    value: 2,
                }],
            },
            ..Default::default()
        };
        if !self.wrap_field(
            place,
            start,
            end,
            logical,
            field,
            ("블록 책갈피는", "블록 책갈피를"),
        )? {
            return Ok(
                r#"{"ok":false,"error":"다른 블록 책갈피나 필드와 겹치는 범위에는 넣을 수 없습니다."}"#
                    .to_string(),
            );
        }
        Ok(r#"{"ok":true}"#.to_string())
    }

    /// 한컴 차례 만들기 '필드로 넣기': 주소 문단부터 같은 문단 목록의 `last` 끝까지를 차례 필드(`%toc`,
    /// HWPX `TABLEOFCONTENTS`)로 감싼다. `command`는 차례를 새로 고칠 때 다시 쓰는 만들기 선택이다.
    /// 한글 2022 저장본처럼 매개변수는 `Prop`과 `Command`다. 필드 ID를 돌려준다.
    pub fn wrap_table_of_contents_native(
        &mut self,
        place: &BookmarkPlace,
        last: usize,
        command: &str,
    ) -> Result<u32, HwpError> {
        let (list, first) = self.bookmark_list_mut(place)?;
        let end = list
            .get(last)
            .map(|p| p.text.chars().count())
            .ok_or_else(|| invalid("문단 범위 초과"))?;
        let field_id = self.next_click_here_field_id();
        let field = Field {
            field_type: FieldType::TableOfContents,
            ctrl_id: tags::FIELD_TOC,
            field_id,
            command: command.to_string(),
            parameters: ParameterList {
                name: Some(String::new()),
                items: vec![
                    Parameter::Integer {
                        name: Some("Prop".into()),
                        value: 8,
                    },
                    Parameter::String {
                        name: Some("Command".into()),
                        value: command.to_string(),
                        preserve_space: true,
                    },
                ],
            },
            ..Default::default()
        };
        if first == last && end == 0 {
            return Err(invalid("감쌀 차례가 비어 있습니다"));
        }
        if !self.wrap_field(place, 0, (last, end), false, field, ("차례는", "차례를"))? {
            return Err(HwpError::refusal(
                "다른 필드와 겹치는 범위는 차례로 감쌀 수 없습니다",
            ));
        }
        Ok(field_id)
    }

    /// 한컴 차례 만들기가 모으는 본문·칸·글상자의 표·그림·도형·수식을 문서 차례로 준다: 자리, 틀 번호와
    /// 그려지는 캡션 글(자동 번호 포함, 문단은 빈칸으로 잇는다). 캡션이 없으면 `caption`을 두지 않는다. 그림 번호를
    /// 쓰는 글상자에는 `numberedBox`가 있다.
    pub fn table_of_contents_objects_native(&mut self) -> serde_json::Value {
        let objects = crate::parser::body_object_numbers(self.document_mut());
        let caption_text = |caption: &crate::model::shape::Caption| {
            let texts = caption.paragraphs.iter().map(|para| {
                let mut composed = crate::renderer::composer::compose_paragraph(para);
                crate::renderer::composer::project_caption_auto_numbers(&mut composed, para);
                composed
                    .lines
                    .iter()
                    .flat_map(|line| &line.runs)
                    .map(|run| run.display_text.as_deref().unwrap_or(&run.text))
                    .collect::<String>()
            });
            texts.collect::<Vec<_>>()
        };
        let found = objects.iter().map(|object| {
            let para = if object.path.is_empty() {
                self.document
                    .sections
                    .get(object.section)
                    .and_then(|section| section.paragraphs.get(object.para))
            } else {
                self.resolve_paragraph_by_path(object.section, object.para, &object.path)
                    .ok()
            };
            let control = para.and_then(|para| para.controls.get(object.control));
            // 한컴 2024는 그림 번호를 쓰는 글상자도 그림 차례에 "그림 1"로 적는다. 글이 없는 도형은 재지 않았다.
            let numbered_box = matches!(control, Some(Control::Shape(shape))
                if shape.common().numbering_type == ObjectNumberingType::Picture
                    && shape.drawing().is_some_and(|drawing| drawing.text_box.is_some()));
            let caption = control.and_then(|control| match control {
                Control::Table(table) => table.caption.as_ref(),
                Control::Picture(picture) => picture.caption.as_ref(),
                Control::Equation(equation) => equation.caption.as_ref(),
                Control::Shape(shape) => Self::shape_caption_ref(shape),
                _ => None,
            });
            let mut value = serde_json::json!(object);
            if numbered_box {
                value["numberedBox"] = true.into();
            }
            if let Some(caption) = caption {
                let paragraphs = caption_text(caption);
                value["caption"] = paragraphs.join(" ").into();
                // 스타일·차례 표식으로 모을 때는 고른 문단의 자동 번호만 쓴다.
                value["captionTexts"] = paragraphs.into();
            }
            value
        });
        found.collect::<Vec<_>>().into()
    }

    /// 본문·표 칸·글상자의 차례 필드를 문서 차례로 준다. `para`는 본문 문단이고, 칸이나 글상자 안이면 `path`
    /// (조판 부호 자리와 같은 꼴)가 시작 문단까지 간다. `endPara`는 시작 문단과 같은 문단 목록의 번호다.
    /// 시작·끝 문단에는 차례 밖의 글도 있을 수 있어 논리 자리(`start`·`end`)까지 있어야 차례만 다시 만든다.
    pub fn table_of_contents_fields_native(&self) -> serde_json::Value {
        fn walk(
            paragraphs: &[Paragraph],
            section: usize,
            host: Option<usize>,
            path: &mut Vec<ControlCodeStep>,
            out: &mut Vec<serde_json::Value>,
        ) {
            for (para, p) in paragraphs.iter().enumerate() {
                if let Some(step) = path.last_mut() {
                    step.cell_para_index = para;
                }
                for (control, c) in p.controls.iter().enumerate() {
                    let field = match c {
                        Control::Field(field) => field,
                        _ => {
                            for (cell, kind, list) in child_lists(c) {
                                let area = match kind {
                                    "table" => "cell",
                                    "textBox" => kind,
                                    _ => continue,
                                };
                                path.push(ControlCodeStep {
                                    control_index: control,
                                    cell_index: cell,
                                    cell_para_index: 0,
                                    area,
                                    apply_to: None,
                                });
                                walk(list, section, host.or(Some(para)), path, out);
                                path.pop();
                            }
                            continue;
                        }
                    };
                    if field.field_type != FieldType::TableOfContents {
                        continue;
                    }
                    let anchor = field_anchor(paragraphs, para, control, field, || {
                        p.control_edit_positions()[control]
                    });
                    let Some(end) = anchor.end else { continue };
                    out.push(serde_json::json!({
                        "section": section,
                        "para": host.unwrap_or(para),
                        "path": path,
                        "start": anchor.start.logical,
                        "control": control,
                        "endPara": end.paragraph,
                        "end": end.logical,
                        "command": field.command,
                    }));
                }
            }
        }
        let mut out = Vec::new();
        for (section, s) in self.document.sections.iter().enumerate() {
            walk(&s.paragraphs, section, None, &mut Vec::new(), &mut out);
        }
        serde_json::Value::Array(out)
    }

    /// 주소 문단의 `control` 차례 필드를 풀고 감싼 글은 남긴다.
    pub fn unwrap_table_of_contents_native(
        &mut self,
        place: &BookmarkPlace,
        control: usize,
    ) -> Result<(), HwpError> {
        let (list, idx) = self.bookmark_list_mut(place)?;
        let paragraph = list.get(idx).ok_or_else(|| invalid("문단 범위 초과"))?;
        let Some(Control::Field(field)) = paragraph.controls.get(control) else {
            return Err(invalid("차례 필드가 아닙니다"));
        };
        if field.field_type != FieldType::TableOfContents {
            return Err(invalid("차례 필드가 아닙니다"));
        }
        let field_id = field.field_id;
        let closed = paragraph
            .field_ranges
            .iter()
            .any(|range| range.control_idx == control);
        let removed = if closed {
            list[idx].unwrap_field_control(control)
        } else {
            let end = (field_id != 0)
                .then(|| orphan_end_of(list, idx, field_id))
                .flatten()
                .ok_or_else(|| invalid("차례 필드의 끝을 찾을 수 없습니다"))?;
            let ok = list[idx].remove_unclosed_field_begin(control);
            if ok {
                list[end.0].remove_orphan_field_end(end.1);
                list[end.0].invalidate_layout_inputs();
            }
            ok
        };
        if !removed {
            return Err(invalid("차례 필드의 자리를 확인할 수 없습니다"));
        }
        self.shift_active_field(place, control, false);
        self.bookmark_edited(place);
        Ok(())
    }

    /// 주소 문단의 `start`부터 같은 문단 목록 `end_para` 문단의 `end`까지를 `field`로 감싼다. 글은 그대로 둔다.
    /// 다른 필드와 엇갈리면 바꾸지 않고 `false`다. 여러 문단에 걸치면 끝 문단에 고아 끝 표지를 둔다.
    fn wrap_field(
        &mut self,
        place: &BookmarkPlace,
        start: usize,
        (end_para, end): (usize, usize),
        logical: bool,
        field: Field,
        (topic, object): (&str, &str),
    ) -> Result<bool, HwpError> {
        let (list, idx) = self.bookmark_list_mut(place)?;
        let lengths = |p: &Paragraph| p.text.chars().count();
        if idx >= list.len() || end_para >= list.len() {
            return Err(invalid("문단 범위 초과"));
        }
        if end_para < idx || (end_para == idx && end <= start) {
            return Err(invalid(&format!(
                "{topic} 비어 있지 않은 앞에서 뒤로의 범위가 필요합니다"
            )));
        }
        let limit = |p: &Paragraph| {
            if logical {
                logical_paragraph_length(p)
            } else {
                lengths(p)
            }
        };
        if start > limit(&list[idx]) || end > limit(&list[end_para]) {
            return Err(invalid("글자 자리가 문단 끝을 넘습니다"));
        }
        // 글자별 원시 좌표가 없는 문단(HWP3 개체 표지)은 슬롯 자리를 셀 수 없다.
        if list[idx..=end_para]
            .iter()
            .any(|p| p.text.contains('\u{fffc}'))
        {
            return Err(invalid(&format!("이 문단에는 {object} 넣을 수 없습니다")));
        }
        // 그 밖에 좌표 수가 글자 수와 어긋나면 모델이 깨진 것이라 내부 오류다.
        if list[idx..=end_para]
            .iter()
            .any(|p| p.char_offsets.len() != lengths(p))
        {
            return Err(invalid("문단의 글자 좌표 수가 글자 수와 맞지 않습니다"));
        }
        let range = ((idx, start), (end_para, end));
        if field_spans(list, logical)
            .into_iter()
            .any(|span| crosses(span, range))
        {
            return Ok(false);
        }
        let insert_idx = wrap_field_slots(list, range.0, range.1, logical, field)?;
        self.shift_active_field(place, insert_idx, true);
        self.bookmark_edited(place);
        Ok(true)
    }

    /// `renameBookmarkAt`: 주소 문단의 `ctrl_idx` 책갈피(보통·블록)의 이름을 바꾼다.
    pub fn rename_bookmark_at_native(
        &mut self,
        place: &BookmarkPlace,
        ctrl_idx: usize,
        new_name: &str,
    ) -> Result<String, HwpError> {
        if let Some(error) = self.bookmark_name_error(new_name, Some((place, ctrl_idx))) {
            return Ok(error);
        }
        let (_, host, path, lists) = self.place_lists(place)?;
        for (depth, &(control, cell, _)) in path.iter().enumerate() {
            let para = if depth == 0 { host } else { path[depth - 1].2 };
            if let Control::Table(table) = &lists[depth].0[para].controls[control] {
                if table.cells.get(cell).is_some_and(|c| c.cell_protect()) {
                    return Err(HwpError::refusal(
                        "보호한 셀의 책갈피 이름은 바꿀 수 없습니다",
                    ));
                }
            }
        }
        let para = path.last().map_or(host, |step| step.2);
        let old = match lists[path.len()].0[para].controls.get(ctrl_idx) {
            Some(Control::Bookmark(bookmark)) => bookmark.name.clone(),
            Some(Control::Field(field)) if field.field_type == FieldType::Bookmark => {
                field.ctrl_data_name.clone().unwrap_or_default()
            }
            _ => {
                return Ok(r#"{"ok":false,"error":"해당 컨트롤이 책갈피가 아닙니다."}"#.to_string())
            }
        };
        self.rename_with_bookmark_references(&old, new_name, |core| {
            let (list, idx) = core.bookmark_list_mut(place)?;
            let paragraph = list.get_mut(idx).ok_or_else(|| invalid("문단 범위 초과"))?;
            let data = match paragraph.controls.get_mut(ctrl_idx) {
                Some(Control::Bookmark(bookmark)) => {
                    bookmark.name = new_name.to_string();
                    Some(build_bookmark_ctrl_data(new_name))
                }
                Some(Control::Field(field)) if field.field_type == FieldType::Bookmark => {
                    field.ctrl_data_name = Some(new_name.to_string());
                    // 저장기가 새 이름으로 CTRL_DATA를 다시 만든다.
                    None
                }
                _ => return Err(invalid("해당 컨트롤이 책갈피가 아닙니다.")),
            };
            if let Some(record) = paragraph.ctrl_data_records.get_mut(ctrl_idx) {
                *record = data;
            }
            core.bookmark_edited(place);
            Ok(())
        })?;
        Ok(r#"{"ok":true}"#.to_string())
    }

    /// `deleteBookmarkAt`: 주소 문단의 `ctrl_idx` 책갈피를 지운다. 블록은 감싼 글을 남긴다.
    pub fn delete_bookmark_at_native(
        &mut self,
        place: &BookmarkPlace,
        ctrl_idx: usize,
    ) -> Result<String, HwpError> {
        let (list, idx) = self.bookmark_list_mut(place)?;
        let paragraph = list.get(idx).ok_or_else(|| invalid("문단 범위 초과"))?;
        match paragraph.controls.get(ctrl_idx) {
            Some(Control::Bookmark(_)) => remove_point_control(&mut list[idx], ctrl_idx)?,
            Some(Control::Field(field)) if field.field_type == FieldType::Bookmark => {
                let field_id = field.field_id;
                let closed = paragraph
                    .field_ranges
                    .iter()
                    .any(|range| range.control_idx == ctrl_idx);
                let removed = if closed {
                    list[idx].unwrap_field_control(ctrl_idx)
                } else {
                    let end = (field_id != 0)
                        .then(|| orphan_end_of(list, idx, field_id))
                        .flatten()
                        .ok_or_else(|| invalid("블록 책갈피의 끝을 찾을 수 없습니다"))?;
                    let ok = list[idx].remove_unclosed_field_begin(ctrl_idx);
                    if ok {
                        list[end.0].remove_orphan_field_end(end.1);
                        list[end.0].invalidate_layout_inputs();
                    }
                    ok
                };
                if !removed {
                    return Err(invalid("블록 책갈피의 자리를 확인할 수 없습니다"));
                }
            }
            _ => {
                return Ok(r#"{"ok":false,"error":"해당 컨트롤이 책갈피가 아닙니다."}"#.to_string())
            }
        }
        self.shift_active_field(place, ctrl_idx, false);
        self.bookmark_edited(place);
        Ok(r#"{"ok":true}"#.to_string())
    }

    /// 이름이 비었거나 다른 책갈피가 이미 쓰면 응답 JSON을 준다. `except`는 이름을 바꾸는 그 책갈피다.
    fn bookmark_name_error(
        &self,
        name: &str,
        except: Option<(&BookmarkPlace, usize)>,
    ) -> Option<String> {
        if name.trim().is_empty() {
            return Some(r#"{"ok":false,"error":"책갈피 이름을 입력하세요."}"#.to_string());
        }
        self.collect_bookmarks()
            .iter()
            .any(|b| b.name == name && except != Some((&b.place, b.ctrl_idx)))
            .then(|| {
                r#"{"ok":false,"error":"같은 이름의 책갈피가 이미 등록되어 있습니다."}"#.to_string()
            })
    }

    /// 주소가 가리키는 문단 목록과 그 안의 문단 번호.
    fn bookmark_list_mut(
        &mut self,
        place: &BookmarkPlace,
    ) -> Result<(&mut Vec<Paragraph>, usize), HwpError> {
        let section = place.section;
        if section >= self.document.sections.len() {
            return Err(invalid("구역 범위 초과"));
        }
        let Some(hf) = place.header_footer else {
            let Some(&(_, _, inner)) = place.cell_path.last() else {
                return Ok((&mut self.document.sections[section].paragraphs, place.para));
            };
            let list =
                self.get_cell_paragraphs_mut_by_path(section, place.para, &place.cell_path)?;
            return Ok((list, inner));
        };
        let (host, path) = self.header_footer_path(place, hf)?;
        let inner = path.last().map_or(place.para, |entry| entry.2);
        let list = self.get_cell_paragraphs_mut_by_path(section, host, &path)?;
        Ok((list, inner))
    }

    /// 머리말·꼬리말 주소를 그 컨트롤을 가진 본문 문단과 본문에서 시작하는 경로로 바꾼다.
    fn header_footer_path(
        &self,
        place: &BookmarkPlace,
        hf: BookmarkHeaderFooter,
    ) -> Result<(usize, Vec<(usize, usize, usize)>), HwpError> {
        if let Some(slot) = master_page_slot(hf.apply_to) {
            let mut path = vec![(slot, 0, place.para)];
            path.extend_from_slice(&place.cell_path);
            return Ok((crate::document_core::MASTER_PAGE_ROOT_PARA, path));
        }
        let (host, control) = self
            .find_header_footer_control(
                place.section,
                hf.is_header,
                header_footer_apply_from_u8(hf.apply_to),
            )
            .ok_or_else(|| invalid("머리말/꼬리말 정의를 찾을 수 없음"))?;
        let mut path = vec![(control, 0, place.para)];
        path.extend_from_slice(&place.cell_path);
        Ok((host, path))
    }

    /// 책갈피를 넣거나 빼면 같은 문단 또는 그 문단의 개체 안에 있는 활성 누름틀의 컨트롤 번호를 맞춘다.
    fn shift_active_field(&mut self, place: &BookmarkPlace, ctrl_idx: usize, inserted: bool) {
        let (host, path) = match place.header_footer {
            None => (place.para, place.cell_path.clone()),
            Some(hf) => match self.header_footer_path(place, hf) {
                Ok(address) => address,
                Err(_) => return,
            },
        };
        let Some(active) = self.active_field.as_mut() else {
            return;
        };
        if active.section_idx != place.section || active.para_idx != host {
            return;
        }
        let shift = |index: &mut usize| {
            if inserted && *index >= ctrl_idx {
                *index += 1;
            } else if !inserted && *index > ctrl_idx {
                *index -= 1;
            }
        };
        let active_path = active.cell_path.clone().unwrap_or_default();
        if !active_path.starts_with(&path) {
            return;
        }
        if active_path.len() == path.len() {
            shift(&mut active.control_idx);
        } else if let Some(entry) = active
            .cell_path
            .as_mut()
            .and_then(|cells| cells.get_mut(path.len()))
        {
            shift(&mut entry.0);
        }
    }

    /// 책갈피 편집 뒤 저장 원본을 버리고 다시 조판한다.
    fn bookmark_edited(&mut self, place: &BookmarkPlace) {
        let section = place.section;
        match place.header_footer {
            Some(hf) if master_page_slot(hf.apply_to).is_some() => {
                self.sync_section_def_controls_from_section(section);
            }
            Some(hf) => {
                if let Ok((host, path)) = self.header_footer_path(place, hf) {
                    self.mark_cell_control_dirty(section, host, path[0].0);
                }
            }
            None => {
                if let Some(&(control, _, _)) = place.cell_path.first() {
                    self.mark_cell_control_dirty(section, place.para, control);
                }
            }
        }
        // 원본 스트림 무효화 — 비우지 않으면 저장기가 원본 바이트를 그대로 내 편집이 사라진다.
        self.document.sections[section].raw_stream = None;
        self.recompose_section(section);
        // 쪽은 머리말·꼬리말을 문단 안 컨트롤 번호로 가리킨다. 넣거나 지운 컨트롤만큼 그 번호가 밀리므로
        // 쪽을 다시 나누지 않으면 같은 문단의 머리말이 사라진다.
        self.paginate_if_needed();
    }

    /// 책갈피 추가
    ///
    /// 지정 위치에 Bookmark 컨트롤을 삽입한다.
    /// 중복 이름은 거부한다.
    pub fn add_bookmark_native(
        &mut self,
        sec: usize,
        para: usize,
        char_offset: usize,
        name: &str,
    ) -> Result<String, HwpError> {
        self.add_bookmark_at_native(
            &BookmarkPlace {
                section: sec,
                para,
                cell_path: Vec::new(),
                header_footer: None,
            },
            char_offset,
            name,
        )
    }

    /// 책갈피 삭제
    pub fn delete_bookmark_native(
        &mut self,
        sec: usize,
        para: usize,
        ctrl_idx: usize,
    ) -> Result<String, HwpError> {
        let section = self
            .document
            .sections
            .get(sec)
            .ok_or_else(|| HwpError::RenderError("구역 범위 초과".into()))?;
        let paragraph = section
            .paragraphs
            .get(para)
            .ok_or_else(|| HwpError::RenderError("문단 범위 초과".into()))?;

        if ctrl_idx >= paragraph.controls.len() {
            return Ok(r#"{"ok":false,"error":"컨트롤 인덱스 범위 초과"}"#.to_string());
        }

        // Bookmark인지 확인
        if !matches!(&paragraph.controls[ctrl_idx], Control::Bookmark(_)) {
            return Ok(r#"{"ok":false,"error":"해당 컨트롤이 책갈피가 아닙니다."}"#.to_string());
        }

        self.delete_bookmark_at_native(
            &BookmarkPlace {
                section: sec,
                para,
                cell_path: Vec::new(),
                header_footer: None,
            },
            ctrl_idx,
        )
    }

    /// 책갈피 이름 변경
    pub fn rename_bookmark_native(
        &mut self,
        sec: usize,
        para: usize,
        ctrl_idx: usize,
        new_name: &str,
    ) -> Result<String, HwpError> {
        let paragraph = self
            .document
            .sections
            .get(sec)
            .ok_or_else(|| HwpError::RenderError("구역 범위 초과".into()))?
            .paragraphs
            .get(para)
            .ok_or_else(|| HwpError::RenderError("문단 범위 초과".into()))?;
        match paragraph.controls.get(ctrl_idx) {
            Some(Control::Bookmark(_)) => self.rename_bookmark_at_native(
                &BookmarkPlace {
                    section: sec,
                    para,
                    cell_path: Vec::new(),
                    header_footer: None,
                },
                ctrl_idx,
                new_name,
            ),
            Some(_) => Ok(r#"{"ok":false,"error":"해당 컨트롤이 책갈피가 아닙니다."}"#.to_string()),
            None => Ok(r#"{"ok":false,"error":"컨트롤 인덱스 범위 초과"}"#.to_string()),
        }
    }

    /// 하이퍼링크 대상 검사: 점 책갈피 컨트롤과 블록 책갈피 필드(`%bmk`) 이름을 모두 본다.
    pub(crate) fn has_bookmark_named(&self, name: &str) -> bool {
        self.collect_bookmarks().iter().any(|b| b.name == name)
            || self.collect_all_fields().iter().any(|f| {
                f.field.field_type == crate::model::control::FieldType::Bookmark
                    && f.field.ctrl_data_name.as_deref() == Some(name)
            })
    }

    /// 내부: 모든 책갈피 수집(문서 순서). 구역마다 본문(그 안의 표·글상자·캡션·각주·미주·
    /// 숨은 설명·머리말·꼬리말 포함) 뒤에 바탕쪽을 훑는다.
    fn collect_bookmarks(&self) -> Vec<BookmarkInfo> {
        let mut result = vec![];
        for (sec_idx, section) in self.document.sections.iter().enumerate() {
            let mut walk = BookmarkWalk {
                core: self,
                place: BookmarkPlace {
                    section: sec_idx,
                    para: 0,
                    cell_path: Vec::new(),
                    header_footer: None,
                },
                areas: Vec::new(),
                host: None,
                out: &mut result,
            };
            walk.list(&section.paragraphs);
            for (slot, master) in section.section_def.master_pages.iter().enumerate() {
                walk.place.header_footer = Some(BookmarkHeaderFooter {
                    is_header: false,
                    apply_to: crate::document_core::MASTER_PAGE_APPLY_BASE + slot as u8,
                });
                walk.host = Some(0);
                walk.list(&master.paragraphs);
            }
        }
        result
    }
}

/// 책갈피 슬롯의 원시 시작 위치. 책갈피는 놓인 글자 앞 갭의 8유닛 슬롯 하나다.
///
/// 갭 안 슬롯(필드 끝·제목 차례 표시·번호·개체)의 차례는 원본이 남기지 않지만, 어느 슬롯을 빼도
/// 갭 뒤 글자부터 8유닛씩 당겨지는 결과는 같다. 그래서 갭의 마지막 슬롯 자리를 쓴다. 갭은
/// [`Paragraph::control_text_positions`]가 필드 끝·번호 자리표·제목 차례 표시를 세어 찾는다.
fn bookmark_raw_start(paragraph: &Paragraph, control_idx: usize) -> Result<u32, HwpError> {
    let invalid = || HwpError::InvalidField("책갈피의 원시 슬롯 위치를 확인할 수 없습니다.".into());
    // HWP3 개체 표지와 글자 좌표가 없는 문단은 갭을 셀 수 없다.
    if paragraph.text.contains('\u{fffc}')
        || paragraph.char_offsets.len() != paragraph.text.chars().count()
    {
        return Err(invalid());
    }
    let position = *paragraph
        .control_edit_positions()
        .get(control_idx)
        .ok_or_else(invalid)?;
    // 문단 끝 갭은 문단 끝 표시(마지막 1유닛) 앞에서 끝난다.
    let gap_end = match paragraph.char_offsets.get(position) {
        Some(&offset) => offset,
        None => paragraph.char_count.checked_sub(1).ok_or_else(invalid)?,
    };
    let start = gap_end.checked_sub(8).ok_or_else(invalid)?;
    // 슬롯은 앞 글자보다 뒤에 있어야 한다.
    // 글 없는 문단(개체만 든 문단)은 앞 글자가 없다.
    if position
        .checked_sub(1)
        .and_then(|previous| paragraph.char_offsets.get(previous))
        .is_some_and(|&previous| start <= previous)
    {
        return Err(invalid());
    }
    Ok(start)
}

/// 책갈피 수집의 현재 문단 목록 주소. `place.para`·경로 마지막 항목의 문단 번호는 훑는 동안 바뀐다.
struct BookmarkWalk<'a, 'b> {
    core: &'a DocumentCore,
    place: BookmarkPlace,
    areas: Vec<&'static str>,
    /// 옛 계약의 본문 문단(셀·주석·머리말 안이면 그 영역을 가진 본문 문단). None이면 본문 목록이다.
    host: Option<usize>,
    out: &'b mut Vec<BookmarkInfo>,
}

impl BookmarkWalk<'_, '_> {
    fn list(&mut self, paragraphs: &[Paragraph]) {
        for (para_idx, para) in paragraphs.iter().enumerate() {
            match self.place.cell_path.last_mut() {
                Some(entry) => entry.2 = para_idx,
                None => self.place.para = para_idx,
            }
            let host = self.host.unwrap_or(para_idx);
            let positions = para.control_edit_positions();
            for (ctrl_idx, ctrl) in para.controls.iter().enumerate() {
                let position = positions.get(ctrl_idx).copied().unwrap_or(0);
                let (name, start, start_logical, end) = match ctrl {
                    Control::Bookmark(bm) => (bm.name.clone(), position, 0, None),
                    Control::Field(field) if field.field_type == FieldType::Bookmark => {
                        let anchor =
                            field_anchor(paragraphs, para_idx, ctrl_idx, field, || position);
                        (
                            field.ctrl_data_name.clone().unwrap_or_default(),
                            anchor.start.text,
                            anchor.start.logical,
                            anchor.end,
                        )
                    }
                    _ => {
                        self.children(ctrl_idx, ctrl, host);
                        continue;
                    }
                };
                self.out.push(BookmarkInfo {
                    name,
                    sec: self.place.section,
                    para: host,
                    ctrl_idx,
                    char_pos: if self.host.is_some() { 0 } else { start },
                    place: self.place.clone(),
                    areas: self.areas.clone(),
                    end,
                    start,
                    start_logical,
                });
            }
        }
    }

    /// 컨트롤이 품은 문단 목록을 훑는다. 본문의 머리말·꼬리말 정의는 그 머리말 주소로 가리킨다.
    fn children(&mut self, ctrl_idx: usize, ctrl: &Control, host: usize) {
        let body = self.place.cell_path.is_empty() && self.place.header_footer.is_none();
        if let (true, Control::Header(_) | Control::Footer(_)) = (body, ctrl) {
            let (is_header, apply) = match ctrl {
                Control::Header(h) => (true, h.apply_to),
                Control::Footer(f) => (false, f.apply_to),
                _ => unreachable!(),
            };
            let canonical =
                self.core
                    .find_header_footer_control(self.place.section, is_header, apply)
                    == Some((self.place.para, ctrl_idx));
            if canonical {
                let saved = self.place.para;
                self.place.header_footer = Some(BookmarkHeaderFooter {
                    is_header,
                    apply_to: crate::document_core::header_footer_apply_to_u8(apply),
                });
                let previous_host = self.host.replace(host);
                if let Some(paragraphs) = ctrl.header_footer_paragraphs() {
                    self.list(paragraphs);
                }
                self.host = previous_host;
                self.place.header_footer = None;
                self.place.para = saved;
                return;
            }
        }
        for (cell, area, paragraphs) in child_lists(ctrl) {
            self.place.cell_path.push((ctrl_idx, cell, 0));
            self.areas.push(area);
            let previous_host = self.host.replace(host);
            self.list(paragraphs);
            self.host = previous_host;
            self.areas.pop();
            self.place.cell_path.pop();
        }
    }
}

/// 컨트롤이 품은 문단 목록과 그 경로 셀 번호·영역 종류.
fn child_lists(ctrl: &Control) -> Vec<(usize, &'static str, &[Paragraph])> {
    let mut lists: Vec<(usize, &'static str, &[Paragraph])> = Vec::new();
    match ctrl {
        Control::Table(table) => {
            for (cell, content) in table.cells.iter().enumerate() {
                lists.push((cell, "table", &content.paragraphs));
            }
            if let Some(caption) = &table.caption {
                lists.push((65534, "caption", &caption.paragraphs));
            }
        }
        Control::Shape(shape) => {
            for index in 0..shape.textbox_shape_count() {
                if let Some(text_box) = crate::document_core::helpers::get_textbox_at(shape, index)
                {
                    lists.push((index, "textBox", &text_box.paragraphs));
                }
            }
            if let Some(caption) = DocumentCore::shape_caption_ref(shape) {
                lists.push((65534, "caption", &caption.paragraphs));
            }
        }
        Control::Picture(picture) => {
            if let Some(caption) = &picture.caption {
                lists.push((0, "caption", &caption.paragraphs));
            }
        }
        Control::Equation(picture) => {
            if let Some(caption) = &picture.caption {
                lists.push((0, "caption", &caption.paragraphs));
            }
        }
        Control::Footnote(note) => lists.push((0, "footnote", &note.paragraphs)),
        Control::Endnote(note) => lists.push((0, "endnote", &note.paragraphs)),
        Control::Header(header) => lists.push((0, "header", &header.paragraphs)),
        Control::Footer(footer) => lists.push((0, "footer", &footer.paragraphs)),
        Control::HiddenComment(comment) => lists.push((0, "hiddenComment", &comment.paragraphs)),
        _ => {}
    }
    lists
}

/// `start` 문단에서 연 다단락 필드의 고아 끝 표지: (문단, 그 문단의 고아 끝 번호).
fn orphan_end_of(paragraphs: &[Paragraph], start: usize, field_id: u32) -> Option<(usize, usize)> {
    paragraphs
        .iter()
        .enumerate()
        .skip(start + 1)
        .find_map(|(para_idx, para)| {
            para.orphan_field_ends
                .iter()
                .position(|end| end.begin_id_ref == field_id)
                .map(|end_idx| (para_idx, end_idx))
        })
}

/// 문단 목록의 모든 필드 범위 ((시작 문단, 글자), (끝 문단, 글자)). 끝을 모르는 필드는 시작 자리에서 끝난다.
fn field_spans(paragraphs: &[Paragraph], logical: bool) -> Vec<((usize, usize), (usize, usize))> {
    let mut spans = Vec::new();
    for (para_idx, para) in paragraphs.iter().enumerate() {
        let positions = para.control_edit_positions();
        for (ctrl_idx, ctrl) in para.controls.iter().enumerate() {
            let Control::Field(field) = ctrl else {
                continue;
            };
            let anchor = field_anchor(paragraphs, para_idx, ctrl_idx, field, || {
                positions.get(ctrl_idx).copied().unwrap_or(0)
            });
            let key = |point: FieldPoint| {
                (
                    point.paragraph,
                    if logical { point.logical } else { point.text },
                )
            };
            spans.push((key(anchor.start), key(anchor.end.unwrap_or(anchor.start))));
        }
    }
    spans
}

/// 필드 하나와 새 범위가 엇갈리는가. 같은 자리에서 다른 필드가 끝나면 그 END가 새 BEGIN보다,
/// 새 END가 같은 자리에서 시작하는 필드의 BEGIN보다 먼저 저장되므로 맞닿음은 엇갈림이 아니다.
/// 새 범위는 다른 필드를 품거나 그 안에 들 수 있다. 새 BEGIN은 같은 자리의 BEGIN 뒤에 놓이므로
/// 같은 범위는 안에 드는 것이고, 시작이 같고 더 멀리 끝나는 범위는 엇갈린다.
fn crosses(
    (start, end): ((usize, usize), (usize, usize)),
    (new_start, new_end): ((usize, usize), (usize, usize)),
) -> bool {
    let apart = end <= new_start || start >= new_end;
    let outer = start <= new_start && end >= new_end;
    let inner = start > new_start && end <= new_end;
    !(apart || outer || inner)
}

/// 캐럿이 지나온 개체 수가 주어지면 그 다음 개체 앞에 둔다. 글자 좌표만 있으면 같은 자리 개체 뒤다.
fn insert_point_bookmark(
    paragraph: &mut Paragraph,
    char_offset: usize,
    before: Option<usize>,
    name: &str,
) -> usize {
    let insert_idx = before
        .and_then(|count| {
            let len = paragraph.text.chars().count();
            paragraph
                .controls
                .iter()
                .zip(paragraph.control_edit_positions())
                .enumerate()
                .filter(|(_, (ctrl, at))| ctrl.is_logical_inline() && (*at).min(len) == char_offset)
                .nth(count)
                .map(|(i, _)| i)
                // 글이 없으면 원시 제어 위치 0, 1, … 모두 같은 글자 자리다.
                // 다음 개체가 없는 마지막 칸은 글자 0으로 되돌리지 않는다.
                .or_else(|| (len == 0 && count > 0).then_some(paragraph.controls.len()))
        })
        .unwrap_or_else(|| find_control_insert_index(paragraph, char_offset));
    insert_point_control(
        paragraph,
        insert_idx,
        char_offset,
        Control::Bookmark(Bookmark {
            name: name.to_owned(),
        }),
        Some(build_bookmark_ctrl_data(name)),
    )
}

/// 본문의 글자를 소비하지 않는 8유닛 표지 컨트롤 삽입.
fn insert_point_control(
    paragraph: &mut Paragraph,
    insert_idx: usize,
    char_offset: usize,
    control: Control,
    ctrl_data: Option<Vec<u8>>,
) -> usize {
    paragraph.controls.insert(insert_idx, control);
    if paragraph.ctrl_data_records.len() >= insert_idx {
        paragraph.ctrl_data_records.insert(insert_idx, ctrl_data);
    }
    // 원시 스트림과 같은 축의 참조를 함께 옮기고 현재 조판에서 새 줄 경계를 구한다.
    paragraph.shift_for_inline_control_insert(insert_idx, char_offset);
    paragraph.char_count += 8;
    paragraph.invalidate_stored_text_partition();
    insert_idx
}

/// 문단의 점 표지를 그 8유닛 자리와 함께 지운다.
fn remove_point_control(paragraph: &mut Paragraph, ctrl_idx: usize) -> Result<(), HwpError> {
    // 글자별 배열에서 컨트롤 번호의 항목을 빼면 글자 하나의 원시 좌표가 사라진다.
    // 변경 전에 8유닛 슬롯 위치를 확인하고 같은 축의 참조를 함께 당긴다.
    let start = bookmark_raw_start(paragraph, ctrl_idx)?;
    let shift = |position: &mut u32| {
        if *position > start {
            *position = position.saturating_sub(8).max(start);
        }
    };
    for position in &mut paragraph.char_offsets {
        shift(position);
    }
    for shape in &mut paragraph.char_shapes {
        shift(&mut shape.start_pos);
    }
    for range in &mut paragraph.range_tags {
        shift(&mut range.start);
        shift(&mut range.end);
    }
    for mark in &mut paragraph.markpen_marks {
        if let Some(position) = &mut mark.utf16_pos {
            shift(position);
        }
    }
    if let Some(tracking) = &mut paragraph.tracking {
        tracking.delete(start, start + 8);
    }
    paragraph.char_count -= 8;
    // 저장 줄 경계는 HWPX 별도 축일 수 있으므로 새 조판 결과를 사용한다.
    paragraph.invalidate_stored_text_partition();
    paragraph.controls.remove(ctrl_idx);
    if ctrl_idx < paragraph.ctrl_data_records.len() {
        paragraph.ctrl_data_records.remove(ctrl_idx);
    }
    for range in &mut paragraph.field_ranges {
        if range.control_idx > ctrl_idx {
            range.control_idx -= 1;
        }
    }
    paragraph.forget_para_text_if_emptied();
    Ok(())
}

/// `*At` WASM API의 주소 JSON을 읽는다.
pub fn parse_bookmark_place(json: &str) -> Result<BookmarkPlace, HwpError> {
    serde_json::from_str(json).map_err(|error| invalid(&format!("책갈피 주소: {error}")))
}

/// F11·Shift+F11이 고르는 컨트롤 종류. 본문 검색(`find_nearest_control_*_native`)과 같은 갈래다.
fn nearest_kind(ctrl: &Control) -> Option<&'static str> {
    match ctrl {
        Control::Table(_) => Some("table"),
        Control::Picture(_) => Some("picture"),
        Control::Shape(_) => Some("shape"),
        Control::Equation(_) => Some("equation"),
        Control::Field(_) => Some("field"),
        Control::Bookmark(_) => Some("bookmark"),
        _ => None,
    }
}

/// 주소가 지나는 문단 목록들. 첫째는 본문(또는 바탕쪽) 목록이고, 다음은 경로 항목마다 그 컨트롤이 연 목록과 영역 종류다.
type PlaceLists<'a> = Vec<(&'a [Paragraph], &'static str)>;

/// 주소를 푼 결과: (바탕쪽 번호, 바탕 문단, 바탕 문단에서 시작하는 경로, 경로가 지나는 문단 목록).
type PlaceWalk<'a> = (
    Option<usize>,
    usize,
    Vec<(usize, usize, usize)>,
    PlaceLists<'a>,
);

impl DocumentCore {
    /// 주소를 본문(또는 바탕쪽)에서 시작하는 (바탕쪽 번호, 바탕 문단, 경로)로 바꾸고 경로가 지나는 문단 목록을 모은다.
    /// 머리말·꼬리말은 그 정의 컨트롤을 가진 본문 문단에서 시작하는 경로가 된다.
    fn place_lists(&self, place: &BookmarkPlace) -> Result<PlaceWalk<'_>, HwpError> {
        let section = self
            .document
            .sections
            .get(place.section)
            .ok_or_else(|| invalid("구역 범위 초과"))?;
        let master = place
            .header_footer
            .and_then(|hf| master_page_slot(hf.apply_to));
        let (base, host, path): (&[Paragraph], usize, Vec<(usize, usize, usize)>) =
            match (place.header_footer, master) {
                (Some(_), Some(slot)) => (
                    &section
                        .section_def
                        .master_pages
                        .get(slot)
                        .ok_or_else(|| invalid("바탕쪽을 찾을 수 없음"))?
                        .paragraphs,
                    place.para,
                    place.cell_path.clone(),
                ),
                (Some(hf), None) => {
                    let (host, path) = self.header_footer_path(place, hf)?;
                    (&section.paragraphs, host, path)
                }
                _ => (&section.paragraphs, place.para, place.cell_path.clone()),
            };
        let mut lists: PlaceLists<'_> = vec![(base, "")];
        for (depth, &(ctrl_idx, cell, _)) in path.iter().enumerate() {
            let para_idx = match depth {
                0 => host,
                _ => path[depth - 1].2,
            };
            let ctrl = lists[depth]
                .0
                .get(para_idx)
                .and_then(|para| para.controls.get(ctrl_idx))
                .ok_or_else(|| invalid("주소의 컨트롤을 찾을 수 없음"))?;
            let (_, area, paragraphs) = child_lists(ctrl)
                .into_iter()
                .find(|(index, _, _)| *index == cell)
                .ok_or_else(|| invalid("주소의 문단 목록을 찾을 수 없음"))?;
            lists.push((paragraphs, area));
        }
        let last = path.last().map_or(host, |entry| entry.2);
        if lists.last().is_none_or(|(list, _)| last >= list.len()) {
            return Err(invalid("문단 범위 초과"));
        }
        Ok((master, host, path, lists))
    }

    /// 주소의 마지막 문단 목록과 그 안에서의 문단 번호. 머리말·꼬리말과 셀도 같은 주소로 찾는다.
    pub(crate) fn paragraphs_at_place(
        &self,
        place: &BookmarkPlace,
    ) -> Result<(&[Paragraph], usize), HwpError> {
        let (_, host, path, lists) = self.place_lists(place)?;
        let index = path.last().map_or(host, |entry| entry.2);
        let (paragraphs, _) = lists
            .last()
            .ok_or_else(|| invalid("주소의 문단 목록을 찾을 수 없음"))?;
        Ok((paragraphs, index))
    }

    /// 주소 문단을 담은 가장 안쪽 영역의 이름(`footnote`·`table`·`textBox` 등). 본문은 빈 문자열이다.
    pub(crate) fn area_at_place(&self, place: &BookmarkPlace) -> Result<&'static str, HwpError> {
        let (_, _, _, lists) = self.place_lists(place)?;
        Ok(lists.last().map_or("", |(_, area)| *area))
    }

    /// `findNearestControlAt`: 주소 문단(`getBookmarks`의 `place` 꼴)의 글자 자리에서 앞(`forward`면 뒤)으로
    /// 가장 가까운 표·그림·도형·수식·필드·책갈피를 찾는다.
    ///
    /// 표 셀·글상자·캡션·각주·미주·머리말·꼬리말 안이면 그 문단 목록을 먼저 훑고, 다 훑으면 그 영역을 가진
    /// 컨트롤로 나온다. 한/글 12.30 F11처럼 앞으로 찾을 때는 그 컨트롤이 표·그림·도형·수식·각주·미주·머리말·꼬리말이면
    /// 그것을 돌려주고(`type`은 `footnote`·`endnote`·`header`·`footer`도 된다), 다른 영역이면 그 컨트롤 앞에서 잇는다.
    /// 본문에서는 본문 검색처럼 셀 안으로 들어가지 않는다.
    ///
    /// `from_control`이 있으면 글자 자리 대신 주소 문단의 그 컨트롤을 경계로 삼아, 같은 글자 자리의 앞(뒤) 형제부터 잇는다.
    ///
    /// 반환: `{"type","sec","para","ci","charPos","place","areas"}`. `para`는 그 영역을 가진 본문 문단,
    /// `place`·`areas`는 `getBookmarks`와 같은 꼴의 그 컨트롤 문단 주소다. 필드면 `fieldId`·`start`·`end`(그
    /// 문단의 글자 범위)를 더한다. 없으면 `{"type":"none"}`.
    pub fn find_nearest_control_at_native(
        &self,
        place: &BookmarkPlace,
        offset: usize,
        from_control: Option<usize>,
        forward: bool,
    ) -> Result<String, HwpError> {
        let (master, host, path, lists) = self.place_lists(place)?;
        let hit = |section: usize,
                   depth: usize,
                   para_idx: usize,
                   ci: usize,
                   kind: &str|
         -> String {
            let list = if section == place.section {
                lists[depth].0
            } else {
                &self.document.sections[section].paragraphs
            };
            let para = &list[para_idx];
            let char_pos = para.control_edit_positions().get(ci).copied().unwrap_or(0);
            let mut cell_path = path[..depth].to_vec();
            if let Some(last) = cell_path.last_mut() {
                last.2 = para_idx;
            }
            let mut areas: Vec<&str> = lists[1..=depth].iter().map(|(_, area)| *area).collect();
            let body_para = if depth == 0 { para_idx } else { host };
            let (out_para, header_footer) = match place.header_footer {
                // 머리말·꼬리말 안: 주소는 그 머리말 문단에서 시작한다.
                Some(hf) if master.is_none() && depth > 0 => {
                    areas.remove(0);
                    (cell_path.remove(0).2, Some(hf))
                }
                Some(hf) if master.is_some() => (body_para, Some(hf)),
                _ => (body_para, None),
            };
            let out = BookmarkPlace {
                section,
                para: out_para,
                cell_path,
                header_footer,
            };
            let field = para
                .field_ranges
                .iter()
                .find(|range| range.control_idx == ci)
                .and_then(|range| match &para.controls[ci] {
                    Control::Field(field) => Some(format!(
                        ",\"fieldId\":{},\"fieldType\":\"{}\",\"start\":{},\"end\":{}",
                        field.field_id,
                        field.field_type_str(),
                        range.start_char_idx,
                        range.end_char_idx
                    )),
                    _ => None,
                })
                .unwrap_or_default();
            format!(
                "{{\"type\":\"{kind}\",\"sec\":{section},\"para\":{body_para},\"ci\":{ci},\"charPos\":{char_pos},\"place\":{},\"areas\":{}{field}}}",
                serde_json::to_string(&out).unwrap_or_else(|_| "null".into()),
                serde_json::to_string(&areas).unwrap_or_else(|_| "[]".into()),
            )
        };
        // 한 문단에서 조건에 맞는 첫 컨트롤(앞으로 찾으면 마지막부터).
        let pick = |para: &Paragraph, accept: &dyn Fn(usize, usize) -> bool| {
            let positions = para.control_edit_positions();
            let mut order: Vec<usize> = (0..para.controls.len()).collect();
            if !forward {
                order.reverse();
            }
            order.into_iter().find_map(|ci| {
                let kind = nearest_kind(&para.controls[ci])?;
                accept(ci, positions.get(ci).copied().unwrap_or(0)).then_some((ci, kind))
            })
        };

        let mut depth = path.len();
        // 나온 영역 컨트롤의 번호. 없으면 캐럿 글자 자리를 경계로 쓴다.
        let mut bound: Option<usize> = from_control;
        loop {
            let list = lists[depth].0;
            let start = if depth == 0 { host } else { path[depth - 1].2 };
            let paras: Vec<usize> = if forward {
                (start..list.len()).collect()
            } else {
                (0..=start).rev().collect()
            };
            for para_idx in paras {
                let accept = |ci: usize, pos: usize| {
                    para_idx != start
                        || match (bound, forward) {
                            (Some(b), true) => ci > b,
                            (Some(b), false) => ci < b,
                            (None, true) => pos > offset,
                            (None, false) => pos < offset,
                        }
                };
                if let Some((ci, kind)) = pick(&list[para_idx], &accept) {
                    return Ok(hit(place.section, depth, para_idx, ci, kind));
                }
            }
            if depth == 0 {
                if master.is_some() {
                    return Ok(r#"{"type":"none"}"#.to_string());
                }
                let sections: Vec<usize> = if forward {
                    (place.section + 1..self.document.sections.len()).collect()
                } else {
                    (0..place.section).rev().collect()
                };
                for section in sections {
                    let list = &self.document.sections[section].paragraphs;
                    let mut paras: Vec<usize> = (0..list.len()).collect();
                    if !forward {
                        paras.reverse();
                    }
                    for para_idx in paras {
                        if let Some((ci, kind)) = pick(&list[para_idx], &|_, _| true) {
                            return Ok(hit(section, 0, para_idx, ci, kind));
                        }
                    }
                }
                return Ok(r#"{"type":"none"}"#.to_string());
            }
            // 영역을 다 훑었으면 그 영역을 가진 컨트롤로 나온다.
            let host_ci = path[depth - 1].0;
            depth -= 1;
            let parent = if depth == 0 { host } else { path[depth - 1].2 };
            if !forward {
                // 각주·미주·머리말·꼬리말은 한/글 12.30처럼 그 조판 부호 자체에 멈춘다.
                let kind = match &lists[depth].0[parent].controls[host_ci] {
                    Control::Footnote(_) => Some("footnote"),
                    Control::Endnote(_) => Some("endnote"),
                    Control::Header(_) => Some("header"),
                    Control::Footer(_) => Some("footer"),
                    ctrl => nearest_kind(ctrl)
                        .filter(|kind| matches!(*kind, "table" | "picture" | "shape" | "equation")),
                };
                if let Some(kind) = kind {
                    return Ok(hit(place.section, depth, parent, host_ci, kind));
                }
            }
            bound = Some(host_ci);
        }
    }

    /// 같은 자리에 여러 누름틀이 있어도 명시적으로 고른 컨트롤의 현재 범위를 조회한다.
    pub fn field_info_for_control_at(
        &self,
        place: &BookmarkPlace,
        control_idx: usize,
        char_offset: usize,
    ) -> String {
        let result = self
            .place_lists(place)
            .ok()
            .and_then(|(_, host, path, lists)| {
                let para = lists
                    .last()?
                    .0
                    .get(path.last().map_or(host, |entry| entry.2))?;
                super::field_query::click_here_info(para, Some(control_idx), char_offset)
            });
        result.unwrap_or_else(|| r#"{"inField":false}"#.into())
    }

    /// 같은 자리에 겹친 누름틀이나 셀 안 블록 책갈피를 컨트롤 번호로 골라 입력한다.
    pub fn set_active_field_at(
        &mut self,
        place: &BookmarkPlace,
        control_idx: usize,
    ) -> Result<bool, HwpError> {
        let (_, host, path, lists) = self.place_lists(place)?;
        let para_idx = path.last().map_or(host, |entry| entry.2);
        let Some(para) = lists.last().and_then(|(list, _)| list.get(para_idx)) else {
            return Ok(false);
        };
        let editable = match para.controls.get(control_idx) {
            Some(Control::Field(field)) => {
                field.field_type == FieldType::ClickHere
                    || field.is_form_code()
                    || (field.field_type == FieldType::Bookmark
                        && !path.is_empty()
                        && para.field_ranges.iter().any(|r| {
                            r.control_idx == control_idx && r.start_char_idx < r.end_char_idx
                        }))
            }
            _ => false,
        };
        if !editable {
            return Ok(false);
        }
        let info = self.field_info_address(place, control_idx)?;
        if self.active_field.as_ref() == Some(&info) {
            return Ok(false);
        }
        self.active_field = Some(info);
        self.invalidate_page_tree_cache();
        Ok(true)
    }
}

impl DocumentCore {
    /// 캐럿이 주소 문단 누름틀의 끝 바깥에 섰다고 표시한다. 활성 누름틀은 해제하고, 그 자리에 친 글은
    /// 한컴처럼 빈 누름틀에도 들지 않는다. 다음 활성 누름틀 해제가 표시를 지운다.
    pub fn mark_field_end_outside_at(
        &mut self,
        place: &BookmarkPlace,
        control_idx: usize,
    ) -> Result<bool, HwpError> {
        let (_, host, path, lists) = self.place_lists(place)?;
        let para_idx = path.last().map_or(host, |entry| entry.2);
        let is_click_here = lists
            .last()
            .and_then(|(list, _)| list.get(para_idx))
            .is_some_and(|para| {
                matches!(para.controls.get(control_idx),
                    Some(Control::Field(field)) if field.field_type == FieldType::ClickHere)
            });
        self.clear_active_field();
        if !is_click_here {
            return Ok(false);
        }
        self.exited_field = Some(self.field_info_address(place, control_idx)?);
        Ok(true)
    }

    /// 주소 문단의 누름틀을 입력 API가 견주는 주소로 바꾼다. 바탕쪽은 바탕쪽 뿌리에서 시작한다.
    fn field_info_address(
        &self,
        place: &BookmarkPlace,
        control_idx: usize,
    ) -> Result<crate::document_core::ActiveFieldInfo, HwpError> {
        let (para_idx, path) = match place.header_footer {
            Some(hf) => self.header_footer_path(place, hf)?,
            None => (place.para, place.cell_path.clone()),
        };
        Ok(crate::document_core::ActiveFieldInfo {
            section_idx: place.section,
            para_idx,
            control_idx,
            cell_path: (!path.is_empty()).then_some(path),
        })
    }
}

fn invalid(message: &str) -> HwpError {
    HwpError::InvalidField(message.to_string())
}

/// 문단 내 char_offset에 해당하는 컨트롤 삽입 위치를 결정
fn find_control_insert_index(
    para: &crate::model::paragraph::Paragraph,
    char_offset: usize,
) -> usize {
    crate::document_core::helpers::inline_control_insert_index(para, char_offset)
}

/// 책갈피 CTRL_DATA 바이너리 생성 (ParameterSet 형식)
///
/// 구조: ps_id(2) + count(2) + dummy(2) + item_id(2) + item_type(2) + name_len(2) + name(UTF-16LE)
fn build_bookmark_ctrl_data(name: &str) -> Vec<u8> {
    let utf16: Vec<u16> = name.encode_utf16().collect();
    let mut data = Vec::with_capacity(12 + utf16.len() * 2);
    data.extend_from_slice(&0x021Bu16.to_le_bytes()); // ps_id
    data.extend_from_slice(&1i16.to_le_bytes()); // count = 1
    data.extend_from_slice(&0u16.to_le_bytes()); // dummy
    data.extend_from_slice(&0x4000u16.to_le_bytes()); // item_id
    data.extend_from_slice(&1u16.to_le_bytes()); // item_type = String
    data.extend_from_slice(&(utf16.len() as u16).to_le_bytes()); // name_len
    for &ch in &utf16 {
        data.extend_from_slice(&ch.to_le_bytes());
    }
    data
}

/// JSON 문자열 이스케이프
fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// 한컴 색인 표시 넣기 창의 두 낱말. 첫 번째 낱말은 비울 수 없고, 한컴처럼 앞뒤 빈칸도 낱말로 본다.
pub(crate) fn index_mark_keys(first: &str, second: &str) -> Result<(String, String), HwpError> {
    if first.is_empty() {
        return Err(HwpError::refusal("첫 번째 낱말을 입력해 주세요"));
    }
    if first.chars().chain(second.chars()).any(char::is_control) {
        return Err(HwpError::refusal("낱말은 한 줄로 입력해 주세요"));
    }
    Ok((first.to_string(), second.to_string()))
}

#[cfg(test)]
mod tests {
    //! 책갈피 추가/삭제/이름변경의 raw_stream 무효화 회귀 테스트.
    //!
    //! serialize_section(serializer/body_text.rs)은 raw_stream 이 Some 이면 IR 을 무시하고
    //! 원본 바이트를 그대로 반환한다. HWP5 파서는 모든 섹션에 raw_stream 을 채우므로
    //! (parser/mod.rs), 세 뮤테이터가 raw_stream 을 비우지 않으면 — 책갈피 추가·삭제·
    //! 이름변경만 하고 저장하는 워크플로에서 — 편집이 저장 시 통째로 유실된다.
    //! recompose_section 은 화면만 갱신할 뿐 raw_stream 을 건드리지 않는다.
    //! 누름틀 set_field_value_*(field_query.rs)·양식 set_form_value_*(form_query.rs)는
    //! 같은 불변식을 이미 지킨다.

    use crate::document_core::DocumentCore;
    use crate::model::control::{Bookmark, Control};
    use crate::model::document::{Document, Section};
    use crate::model::paragraph::Paragraph;
    use crate::serializer::body_text::serialize_section;

    const SENTINEL: u8 = 0xAB;

    fn core_from(doc: Document) -> DocumentCore {
        let mut core = DocumentCore::new_empty();
        core.document = doc;
        core.composed = vec![Vec::new()];
        core.dirty_sections = vec![true];
        core.dirty_paragraphs = vec![None];
        core
    }

    /// 파싱된 문서를 흉내낸다 — 섹션이 원본 스트림 바이트를 물고 있는 상태.
    fn doc_with_raw_stream(paragraphs: Vec<Paragraph>) -> Document {
        let mut doc = Document::default();
        doc.sections.push(Section {
            paragraphs,
            raw_stream: Some(vec![SENTINEL; 64]),
            ..Default::default()
        });
        doc
    }

    fn text_para(text: &str) -> Paragraph {
        let mut p = Paragraph {
            text: text.to_string(),
            char_offsets: (0..text.chars().count() as u32).collect(),
            char_count: text.chars().count() as u32,
            ..Default::default()
        };
        p.has_para_text = true;
        p
    }

    fn para_with_bookmark(name: &str) -> Paragraph {
        let mut p = Paragraph {
            // 책갈피 8유닛 + 문단 끝 1유닛
            char_count: 9,
            ..Default::default()
        };
        p.controls.push(Control::Bookmark(Bookmark {
            name: name.to_string(),
        }));
        p
    }

    #[test]
    fn add_bookmark_invalidates_raw_stream() {
        let mut core = core_from(doc_with_raw_stream(vec![text_para("안녕하세요")]));
        let r = core
            .add_bookmark_native(0, 0, 2, "중간지점")
            .expect("호출 성공");
        assert!(r.contains(r#""ok":true"#), "전제: 책갈피 추가 성공 ({r})");

        assert!(
            core.document.sections[0].raw_stream.is_none(),
            "raw_stream 이 남으면 추가한 책갈피가 저장 시 사라진다"
        );
        let out = serialize_section(&core.document.sections[0]);
        assert_ne!(
            out,
            vec![SENTINEL; 64],
            "직렬화가 원본 바이트를 반환하면 유실"
        );
    }

    #[test]
    fn block_bookmark_on_adjacent_notes_distinguishes_touching_and_crossing() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        let place = super::BookmarkPlace {
            section: 0,
            para: 0,
            cell_path: Vec::new(),
            header_footer: None,
        };
        for _ in 0..3 {
            core.insert_footnote_native(0, 0, 0).unwrap();
        }
        // 글자는 한 자도 없지만 각주 2개와 다음 각주 1개의 범위는 겹치지 않는다.
        for (start, end, name, ok) in [
            (0, 2, "앞", true),
            (1, 3, "겹침", false),
            (2, 3, "뒤", true),
            (1, 2, "안", true),
        ] {
            let result: serde_json::Value = serde_json::from_str(
                &core
                    .add_block_bookmark_logical_native(&place, start, 0, end, name)
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(result["ok"], ok, "{name}");
        }
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let copy = DocumentCore::from_bytes(&bytes).unwrap();
            let items: Vec<serde_json::Value> =
                serde_json::from_str(&copy.get_bookmarks_native().unwrap()).unwrap();
            assert_eq!(items.len(), 3);
            for (item, (name, start, end)) in
                items.iter().zip([("앞", 0, 2), ("안", 1, 2), ("뒤", 2, 3)])
            {
                assert_eq!(item["name"], name);
                assert_eq!(item["startLogical"], start);
                assert_eq!(item["endLogical"], end);
            }
        }
    }

    #[test]
    fn point_bookmark_after_adjacent_notes_without_text() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        let place = super::BookmarkPlace {
            section: 0,
            para: 0,
            cell_path: Vec::new(),
            header_footer: None,
        };
        for _ in 0..3 {
            core.insert_footnote_native(0, 0, 0).unwrap();
        }
        for slot in 0..=3 {
            core.add_bookmark_at_logical_native(&place, slot, &format!("표지{slot}"))
                .unwrap();
        }
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let copy = DocumentCore::from_bytes(&bytes).unwrap();
            let p = &copy.document.sections[0].paragraphs[0];
            let mut seen = 0;
            let mut names = Vec::new();
            for control in &p.controls {
                if let Control::Bookmark(bookmark) = control {
                    names.push((bookmark.name.clone(), seen));
                }
                seen += usize::from(control.is_logical_inline());
            }
            assert_eq!(
                names,
                (0..=3)
                    .map(|slot| (format!("표지{slot}"), slot))
                    .collect::<Vec<_>>()
            );
        }
    }

    #[test]
    fn point_bookmarks_stay_on_each_side_of_a_note() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가나").unwrap();
        core.insert_footnote_native(0, 0, 1).unwrap();
        let place = super::BookmarkPlace {
            section: 0,
            para: 0,
            cell_path: Vec::new(),
            header_footer: None,
        };
        let mut core = DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
        assert!(core.document.sections[0].raw_stream.is_some());
        for (slot, name) in [(1, "앞"), (2, "뒤")] {
            core.add_bookmark_at_logical_native(&place, slot, name)
                .unwrap();
            assert!(core.document.sections[0].raw_stream.is_none());
            core = DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
        }
        let p = &core.document.sections[0].paragraphs[0];
        let offsets = p.logical_control_positions();
        let marks: Vec<_> = p
            .controls
            .iter()
            .zip(offsets)
            .filter_map(|(c, at)| {
                if let Control::Bookmark(b) = c {
                    Some((b.name.as_str(), at))
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(marks, [("앞", 1), ("뒤", 2)]);
        core.delete_bookmark_at_native(&place, 2).unwrap();
        assert_eq!(core.document.sections[0].paragraphs[0].text, "가나");
    }

    #[test]
    fn bookmark_before_active_cell_updates_its_host_control() {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.add_bookmark_native(0, 0, 0, "칸 앞").unwrap();
        let table: serde_json::Value =
            serde_json::from_str(&core.create_table_native(0, 0, 0, 1, 1).unwrap()).unwrap();
        let para = table["paraIdx"].as_u64().unwrap() as usize;
        let control = table["controlIdx"].as_u64().unwrap() as usize;
        let path = [(control, 0, 0)];
        core.insert_click_here_field_at_by_path(0, para, &path, 0, "안내", "", "칸", true)
            .unwrap();
        assert!(core.set_active_field_by_path(0, para, &path, 0));
        let index = core.document.sections[0].paragraphs[para]
            .controls
            .iter()
            .position(|control| matches!(control, Control::Bookmark(_)))
            .unwrap();
        assert!(index < control);
        core.delete_bookmark_native(0, para, index).unwrap();
        assert_eq!(
            core.active_field.as_ref().unwrap().cell_path.as_deref(),
            Some([(control - 1, 0, 0)].as_slice())
        );
    }

    #[test]
    fn delete_bookmark_invalidates_raw_stream() {
        let mut core = core_from(doc_with_raw_stream(vec![para_with_bookmark("삭제대상")]));
        let r = core.delete_bookmark_native(0, 0, 0).expect("호출 성공");
        assert!(r.contains(r#""ok":true"#), "전제: 책갈피 삭제 성공 ({r})");

        assert!(
            core.document.sections[0].raw_stream.is_none(),
            "raw_stream 이 남으면 삭제한 책갈피가 저장 시 되살아난다"
        );
    }

    #[test]
    fn rename_bookmark_invalidates_raw_stream() {
        let mut core = core_from(doc_with_raw_stream(vec![para_with_bookmark("옛이름")]));
        let r = core
            .rename_bookmark_native(0, 0, 0, "새이름")
            .expect("호출 성공");
        assert!(r.contains(r#""ok":true"#), "전제: 이름 변경 성공 ({r})");

        // 이름은 IR 에 반영됐고,
        match &core.document.sections[0].paragraphs[0].controls[0] {
            Control::Bookmark(b) => assert_eq!(b.name, "새이름"),
            _ => panic!("책갈피여야 함"),
        }
        // raw_stream 은 무효화돼야 한다 — 남으면 저장 시 옛 이름으로 되돌아간다.
        assert!(
            core.document.sections[0].raw_stream.is_none(),
            "raw_stream 이 남으면 이름 변경이 저장 시 옛 이름으로 되돌아간다"
        );
    }

    #[test]
    fn rename_bookmark_refuses_protected_reference_or_ancestor_before_any_edit() {
        use crate::model::control::{Field, FieldType};
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        let table: serde_json::Value =
            serde_json::from_str(&core.create_table_native(0, 0, 0, 1, 1).unwrap()).unwrap();
        let host = table["paraIdx"].as_u64().unwrap() as usize;
        let control = table["controlIdx"].as_u64().unwrap() as usize;
        let inner: serde_json::Value = serde_json::from_str(
            &core
                .create_table_in_cell_by_path_native(
                    0,
                    host,
                    &[(control, 0, 0)],
                    0,
                    1,
                    1,
                    None,
                    None,
                    true,
                )
                .unwrap(),
        )
        .unwrap();
        let path: Vec<_> = inner["cellPath"]
            .as_array()
            .unwrap()
            .iter()
            .map(|step| {
                let index = |key: &str| step[key].as_u64().unwrap() as usize;
                (
                    index("controlIndex"),
                    index("cellIndex"),
                    index("cellParaIndex"),
                )
            })
            .collect();
        assert_eq!(path.len(), 2);
        let body = core.document.sections[0].paragraphs.len() - 1;
        core.add_bookmark_native(0, body, 0, "원본").unwrap();
        let reference = |id, content| Field {
            field_type: FieldType::CrossRef,
            ctrl_id: crate::parser::tags::FIELD_CROSSREF,
            field_id: id,
            command: format!("?원본;6;{content};1;0;"),
            ..Field::default()
        };
        core.insert_field_by_path(0, body, &[], 0, reference(51, 1), "원본")
            .unwrap();
        // 쪽 번호는 표시 글이 안 바뀌어도 경로를 고쳐야 하므로 보호 검사 대상이다.
        core.insert_field_by_path(0, host, &path, 0, reference(52, 0), "1")
            .unwrap();
        let bookmark = core.collect_bookmarks().remove(0);
        for depth in [2, 1] {
            let protect = |core: &mut DocumentCore, on: bool| {
                core.set_cell_properties_by_cell_path_native(
                    0,
                    host,
                    &path[..depth],
                    0,
                    &format!(r#"{{"cellProtect":{on}}}"#),
                )
                .unwrap();
            };
            protect(&mut core, true);
            let before = serialize_section(&core.document.sections[0]);
            let error = core
                .rename_bookmark_at_native(&bookmark.place, bookmark.ctrl_idx, "새이름")
                .unwrap_err();
            assert!(error.to_string().contains("보호한 셀"));
            assert!(core
                .rename_bookmark_native(0, body, bookmark.ctrl_idx, "새이름")
                .is_err());
            assert_eq!(serialize_section(&core.document.sections[0]), before);
            protect(&mut core, false);
        }
        core.rename_bookmark_at_native(&bookmark.place, bookmark.ctrl_idx, "새이름")
            .unwrap();
        assert_eq!(core.collect_bookmarks()[0].name, "새이름");
        let fields = core.field_targets_native();
        assert_eq!(fields.len(), 2);
        assert!(fields.iter().all(|f| f.command.starts_with("?새이름;6;")));
        assert_eq!(
            fields.iter().find(|f| f.field_id == 51).unwrap().value,
            "새이름"
        );
    }

    #[test]
    fn repair_bookmark_reference_keeps_extra_xml_and_rename_updates_only_top_level_paths() {
        use crate::model::control::{Field, FieldType};

        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "대상").unwrap();
        core.split_paragraph_native(0, 0, logical(&core, 0, 2), None)
            .unwrap();
        core.add_bookmark_native(0, 0, 0, "#가&나").unwrap();
        let xml = r#"<hp:parameters cnt="3" name="" extra="유지"><hp:stringParam name="Command" custom="그대로">?#가&amp;나;6;1;1;0;</hp:stringParam><hp:stringParam name="RefPath" custom="유지"/><hp:listParam name="기타" cnt="2"><hp:stringParam name="Command">?다른대상;6;1;1;0;</hp:stringParam><hp:stringParam name="RefPath">?#가&amp;나;</hp:stringParam></hp:listParam></hp:parameters>"#;
        let field = Field {
            field_type: FieldType::CrossRef,
            ctrl_id: crate::parser::tags::FIELD_CROSSREF,
            field_id: 51,
            command: "?#가&나;6;1;1;0;".into(),
            raw_parameters_xml: Some(xml.into()),
            ..Field::default()
        };
        core.insert_field_by_path(0, 1, &[], 0, field, "?").unwrap();
        let mut core = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
        core.repair_bookmark_reference(0, 1, &[], 51, "#가&나", "#가&나")
            .unwrap();
        let check = |core: &DocumentCore, path: &str, value: &str| {
            let copy = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
            let field = copy.document.sections[0].paragraphs[1]
                .controls
                .iter()
                .find_map(|c| match c {
                    Control::Field(f) if f.field_id == 51 => Some(f),
                    _ => None,
                })
                .unwrap();
            assert_eq!(
                field.raw_parameters_xml.as_ref().unwrap(),
                &xml.replacen("?#가&amp;나", path, 1).replace(
                    r#"custom="유지"/>"#,
                    &format!(r#"custom="유지">{path};</hp:stringParam>"#),
                )
            );
            assert_eq!(
                copy.field_targets_native()
                    .iter()
                    .find(|f| f.field_id == 51)
                    .unwrap()
                    .value,
                value
            );
        };
        check(&core, r"?\#가&amp;나", "#가&나");
        let bookmark = core
            .collect_bookmarks()
            .into_iter()
            .find(|b| b.name == "#가&나")
            .unwrap();
        core.rename_bookmark_at_native(&bookmark.place, bookmark.ctrl_idx, "새&이름")
            .unwrap();
        check(&core, "?새&amp;이름", "새&이름");
    }

    #[test]
    fn rename_bookmark_updates_local_cross_references_and_saved_parameters() {
        use crate::model::control::{Field, FieldType, Parameter, ParameterList};

        let mut core = two_blocks();
        let bookmark = core
            .collect_bookmarks()
            .into_iter()
            .find(|b| b.name == "한")
            .unwrap();
        core.rename_bookmark_at_native(&bookmark.place, bookmark.ctrl_idx, "#42")
            .unwrap();
        let param = |key: &str, value: &str| Parameter::String {
            name: Some(key.into()),
            value: value.into(),
            preserve_space: false,
        };
        for (id, path, content, text) in [
            (51, r"?\#42;", 1, "#42"),
            (52, "?#42;", 0, "1"),
            (53, "other.hwp?\\#42;", 1, "한"),
        ] {
            let command = format!("{path}6;{content};1;0;");
            let field = Field {
                field_type: FieldType::CrossRef,
                ctrl_id: crate::parser::tags::FIELD_CROSSREF,
                field_id: id,
                parameters: ParameterList {
                    name: Some(String::new()),
                    items: vec![param("Command", &command), param("RefPath", path)],
                },
                command,
                ..Field::default()
            };
            let end = core.document.sections[0].paragraphs[1].text.chars().count();
            core.insert_field_by_path(0, 1, &[], end, field, text)
                .unwrap();
        }
        // 한 번 저장해 읽으면 원문 매개변수 캐시도 생긴다.
        let mut core = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
        let bookmark = core
            .collect_bookmarks()
            .into_iter()
            .find(|b| b.name == "#42")
            .unwrap();
        core.rename_bookmark_at_native(&bookmark.place, bookmark.ctrl_idx, "#새;이름")
            .unwrap();
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let copy = DocumentCore::from_bytes(&bytes).unwrap();
            let fields = copy.field_targets_native();
            for (id, command, value) in [
                (51, r"?\#새\;이름;6;1;1;0;", "#새;이름"),
                (52, r"?\#새\;이름;6;0;1;0;", "1"),
                (53, "other.hwp?\\#42;6;1;1;0;", "한"),
            ] {
                let field = fields.iter().find(|f| f.field_id == id).unwrap();
                assert_eq!(field.command, command);
                assert_eq!(field.value, value);
            }
        }
        let copy = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
        let fields = &copy.document.sections[0].paragraphs[1].controls;
        assert!(fields
            .iter()
            .any(|c| matches!(c, Control::Field(f) if f.field_id == 51
            && f.parameters.items.contains(&param("RefPath", r"?\#새\;이름;")))));
    }

    /// 두 블록 책갈피의 문서: 한 문단 블록 "한"(0,2)-(0,5)과 두 문단에 걸친 "여러"(0,6)-(1,3).
    fn two_blocks() -> DocumentCore {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가나다라마바사").unwrap();
        core.split_paragraph_native(0, 0, logical(&core, 0, 7), None)
            .unwrap();
        core.insert_text_native(0, 1, 0, "아자차카타파하").unwrap();
        let body = super::BookmarkPlace {
            section: 0,
            para: 0,
            cell_path: Vec::new(),
            header_footer: None,
        };
        for (start, end_para, end, name) in [(2, 0, 5, "한"), (6, 1, 3, "여러")] {
            let r = core
                .add_block_bookmark_native(&body, start, end_para, end, name)
                .unwrap();
            assert!(r.contains(r#""ok":true"#), "{r}");
        }
        core
    }

    fn logical(core: &DocumentCore, para: usize, text: usize) -> usize {
        crate::document_core::helpers::text_to_logical_offset(
            &core.document.sections[0].paragraphs[para],
            text,
        )
    }

    /// (이름, 종류, 시작 문단, 시작, 끝 문단, 끝)
    fn listed(core: &DocumentCore) -> Vec<(String, String, u64, u64, Option<u64>, Option<u64>)> {
        let items: Vec<serde_json::Value> =
            serde_json::from_str(&core.get_bookmarks_native().unwrap()).unwrap();
        items
            .iter()
            .map(|b| {
                (
                    b["name"].as_str().unwrap().to_string(),
                    b["kind"].as_str().unwrap().to_string(),
                    b["place"]["para"].as_u64().unwrap(),
                    b["start"].as_u64().unwrap(),
                    b["endPara"].as_u64(),
                    b["end"].as_u64(),
                )
            })
            .collect()
    }

    /// 지금 목록이 두 저장 형식을 거쳐도 같고 글도 같은가.
    fn survives_save(core: &DocumentCore) {
        let texts = |core: &DocumentCore| -> Vec<String> {
            core.document.sections[0]
                .paragraphs
                .iter()
                .map(|p| p.text.clone())
                .collect()
        };
        for hwpx in [false, true] {
            let bytes = if hwpx {
                core.export_hwpx_native().unwrap()
            } else {
                core.export_hwp_native().unwrap()
            };
            let saved = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(listed(&saved), listed(core), "hwpx={hwpx}");
            assert_eq!(texts(&saved), texts(core), "hwpx={hwpx}");
        }
    }

    fn block(
        name: &str,
        para: u64,
        start: u64,
        end_para: u64,
        end: u64,
    ) -> (String, String, u64, u64, Option<u64>, Option<u64>) {
        (
            name.into(),
            "block".into(),
            para,
            start,
            Some(end_para),
            Some(end),
        )
    }

    #[test]
    fn splitting_inside_a_block_makes_it_span_both_paragraphs() {
        let mut core = two_blocks();
        // 한컴 HWPX의 끝 표지 fieldid는 나누고 합쳐도 남는다.
        let paragraphs = &mut core.document.sections[0].paragraphs;
        paragraphs[0].field_ranges[0].end_field_id = 777;
        // "가나다|라마바사": 한(2..5)은 두 문단에 걸치고, 여러는 둘째 문단으로 간다.
        core.split_paragraph_native(0, 0, logical(&core, 0, 3), None)
            .unwrap();
        assert_eq!(
            listed(&core),
            vec![block("한", 0, 2, 1, 2), block("여러", 1, 3, 2, 3)]
        );
        assert_eq!(
            core.document.sections[0].paragraphs[1].orphan_field_ends[0].field_id,
            777
        );
        survives_save(&core);
        // 나눈 문단을 다시 합치면 처음 범위로 돌아온다.
        core.merge_paragraph_native(0, 1).unwrap();
        assert_eq!(
            listed(&core),
            vec![block("한", 0, 2, 0, 5), block("여러", 0, 6, 1, 3)]
        );
        assert!(core.document.sections[0].paragraphs[0]
            .field_ranges
            .iter()
            .any(|range| range.end_field_id == 777));
        survives_save(&core);
    }

    #[test]
    fn splitting_after_a_spanning_block_end_moves_the_end_with_the_text() {
        let mut core = two_blocks();
        // "아|자차카타파하": 여러의 끝 표지(3)는 새 문단의 2로 간다.
        core.split_paragraph_native(0, 1, logical(&core, 1, 1), None)
            .unwrap();
        assert_eq!(
            listed(&core),
            vec![block("한", 0, 2, 0, 5), block("여러", 0, 6, 2, 2)]
        );
        survives_save(&core);
        core.merge_paragraph_native(0, 2).unwrap();
        assert_eq!(
            listed(&core),
            vec![block("한", 0, 2, 0, 5), block("여러", 0, 6, 1, 3)]
        );
        survives_save(&core);
    }

    #[test]
    fn typing_at_block_edges_stays_outside_and_moves_later_edges() {
        let mut core = two_blocks();
        // 한컴 12.30: 블록 시작·끝 경계에서 친 글은 블록 밖이다. "가나|다라마|바사" → "가나X다라마Y바사"
        core.insert_text_native(0, 0, 5, "Y").unwrap();
        core.insert_text_native(0, 0, 2, "X").unwrap();
        // 두 문단에 걸친 블록의 시작(여러, 이제 "사" 앞 8) 경계와 끝 문단의 끝 앞에도 친다.
        core.insert_text_native(0, 0, 8, "Z").unwrap();
        core.insert_text_native(0, 1, 0, "W").unwrap();
        assert_eq!(
            core.document.sections[0].paragraphs[0].text,
            "가나X다라마Y바Z사"
        );
        assert_eq!(
            listed(&core),
            vec![block("한", 0, 3, 0, 6), block("여러", 0, 9, 1, 4)]
        );
        survives_save(&core);
    }

    #[test]
    fn deleting_text_pulls_block_edges_and_keeps_an_emptied_block() {
        let mut core = two_blocks();
        // 끝 문단의 끝 앞 글 하나("아")를 지우면 여러의 끝이 당겨진다.
        core.delete_text_native(0, 1, 0, 1).unwrap();
        // 한의 글("다라마")을 모두 지워도 한컴처럼 빈 블록으로 남는다.
        core.delete_text_native(0, 0, 2, 3).unwrap();
        assert_eq!(
            listed(&core),
            vec![block("한", 0, 2, 0, 2), block("여러", 0, 3, 1, 2)]
        );
        survives_save(&core);
    }

    #[test]
    fn typing_into_an_emptied_block_fills_it_and_keeps_later_edges() {
        let mut core = two_blocks();
        core.delete_text_native(0, 0, 2, 3).unwrap();
        // 한컴 12.30처럼 블록 글을 모두 지운 자리에 친 글은 그 블록에 든다. 뒤 블록 시작도 글과 함께 민다.
        core.insert_text_native(0, 0, 2, "새").unwrap();
        assert_eq!(core.document.sections[0].paragraphs[0].text, "가나새바사");
        assert_eq!(
            listed(&core),
            vec![block("한", 0, 2, 0, 3), block("여러", 0, 4, 1, 3)]
        );
        survives_save(&core);

        // 문단 끝의 빈 블록도 친 글을 품는다.
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가나다").unwrap();
        let body = super::BookmarkPlace {
            section: 0,
            para: 0,
            cell_path: Vec::new(),
            header_footer: None,
        };
        let r = core
            .add_block_bookmark_native(&body, 1, 0, 3, "끝")
            .unwrap();
        assert!(r.contains(r#""ok":true"#), "{r}");
        core.delete_text_native(0, 0, 1, 2).unwrap();
        core.insert_text_native(0, 0, 1, "새").unwrap();
        assert_eq!(core.document.sections[0].paragraphs[0].text, "가새");
        assert_eq!(listed(&core), vec![block("끝", 0, 1, 0, 2)]);
        survives_save(&core);
    }

    #[test]
    fn splitting_at_an_emptied_block_spans_the_paragraph_break() {
        // 한컴 12.30: 블록 글을 모두 지운 자리(또는 블록 전체를 고른 채)에서 Enter를 치면
        // 블록 시작은 앞 문단 끝에 남고 끝은 새 문단 맨 앞으로 가 블록이 문단 나누기를 품는다.
        let mut core = two_blocks();
        core.delete_text_native(0, 0, 2, 3).unwrap();
        core.split_paragraph_native(0, 0, logical(&core, 0, 2), None)
            .unwrap();
        let texts: Vec<String> = core.document.sections[0]
            .paragraphs
            .iter()
            .map(|p| p.text.clone())
            .collect();
        assert_eq!(texts, ["가나", "바사", "아자차카타파하"]);
        assert_eq!(
            listed(&core),
            vec![block("한", 0, 2, 1, 0), block("여러", 1, 1, 2, 3)]
        );
        survives_save(&core);
        // 다시 합치면 빈 블록으로 돌아온다.
        core.merge_paragraph_native(0, 1).unwrap();
        assert_eq!(
            listed(&core),
            vec![block("한", 0, 2, 0, 2), block("여러", 0, 3, 1, 3)]
        );
        survives_save(&core);

        // 문단 끝의 빈 블록도 같다.
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가나다").unwrap();
        let body = super::BookmarkPlace {
            section: 0,
            para: 0,
            cell_path: Vec::new(),
            header_footer: None,
        };
        let r = core
            .add_block_bookmark_native(&body, 1, 0, 3, "끝")
            .unwrap();
        assert!(r.contains(r#""ok":true"#), "{r}");
        core.delete_text_native(0, 0, 1, 2).unwrap();
        core.split_paragraph_native(0, 0, logical(&core, 0, 1), None)
            .unwrap();
        assert_eq!(listed(&core), vec![block("끝", 0, 1, 1, 0)]);
        survives_save(&core);
    }

    #[test]
    fn copying_up_to_an_emptied_block_leaves_the_block_out() {
        // 빈 블록에서 끝나는 범위를 복사해 붙여도 짝 없는 블록 시작이 따라오지 않는다.
        // 문단 나누기의 빈 블록 규칙은 Enter에만 쓰고, 복사의 조각 자르기는 범위 밖 블록을 뺀다.
        let mut core = two_blocks();
        core.delete_text_native(0, 0, 2, 3).unwrap();
        let before = listed(&core);
        core.copy_selection_native(0, 0, 0, 0, 2).unwrap();
        core.paste_internal_native(0, 1, 7).unwrap();
        assert_eq!(
            core.document.sections[0].paragraphs[1].text,
            "아자차카타파하가나"
        );
        assert_eq!(listed(&core), before);
        survives_save(&core);
    }

    #[test]
    fn plain_split_keeps_an_emptied_block_whole() {
        // 복사·지우기·합치기 되돌리기가 쓰는 공용 나누기는 빈 블록을 통째로 뒤 조각에 둔다.
        let mut core = two_blocks();
        core.delete_text_native(0, 0, 2, 3).unwrap();
        let at = logical(&core, 0, 2);
        let mut para = core.document.sections[0].paragraphs[0].clone();
        let tail = para.split_at(at);
        assert!(para.field_ranges.is_empty(), "{:?}", para.field_ranges);
        assert!(para.orphan_field_ends.is_empty());
        assert_eq!(tail.field_ranges.len(), 1, "{:?}", tail.field_ranges);
        assert_eq!(tail.field_ranges[0].start_char_idx, 0);
        assert_eq!(tail.field_ranges[0].end_char_idx, 0);
    }

    #[test]
    fn enter_between_two_adjacent_emptied_blocks_keeps_them_whole() {
        // 붙은 빈 블록 둘은 저장 스트림에서 [시작1][끝1][시작2][끝2]로 놓여 한쪽 끝만 넘길 수 없다.
        // 둘 다 통째로 새 문단으로 보내 두 문단과 저장본이 같은 블록을 가리키게 한다.
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가나다라").unwrap();
        let body = super::BookmarkPlace {
            section: 0,
            para: 0,
            cell_path: Vec::new(),
            header_footer: None,
        };
        for (start, end, name) in [(1, 2, "앞"), (2, 3, "뒤")] {
            let r = core
                .add_block_bookmark_native(&body, start, 0, end, name)
                .unwrap();
            assert!(r.contains(r#""ok":true"#), "{r}");
        }
        core.delete_text_native(0, 0, 1, 2).unwrap();
        core.split_paragraph_native(0, 0, logical(&core, 0, 1), None)
            .unwrap();
        let texts: Vec<String> = core.document.sections[0]
            .paragraphs
            .iter()
            .map(|p| p.text.clone())
            .collect();
        assert_eq!(texts, ["가", "라"]);
        assert_eq!(
            listed(&core),
            vec![block("앞", 1, 0, 1, 0), block("뒤", 1, 0, 1, 0)]
        );
        survives_save(&core);
    }

    #[test]
    fn undoing_a_merge_at_an_emptied_block_keeps_it_whole() {
        // 합치기를 되돌리는 나누기(지운 문단 정보를 넘긴다)는 Enter가 아니므로 빈 블록이 문단 나누기를
        // 품게 하지 않고, 예전처럼 통째로 한 문단에 둔다.
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가나다").unwrap();
        core.split_paragraph_native(0, 0, logical(&core, 0, 3), None)
            .unwrap();
        core.insert_text_native(0, 1, 0, "라마").unwrap();
        let body = super::BookmarkPlace {
            section: 0,
            para: 0,
            cell_path: Vec::new(),
            header_footer: None,
        };
        let r = core
            .add_block_bookmark_native(&body, 2, 0, 3, "끝")
            .unwrap();
        assert!(r.contains(r#""ok":true"#), "{r}");
        core.delete_text_native(0, 0, 2, 1).unwrap();
        let merged = core.merge_paragraph_native(0, 1).unwrap();
        assert_eq!(listed(&core), vec![block("끝", 0, 2, 0, 2)]);
        let meta = crate::document_core::helpers::removed_para_meta_of(&merged);
        core.split_paragraph_native(0, 0, logical(&core, 0, 2), Some(meta))
            .unwrap();
        assert_eq!(listed(&core), vec![block("끝", 1, 0, 1, 0)]);
        survives_save(&core);
    }

    #[test]
    fn typing_after_a_spanning_block_that_ends_the_paragraph_stays_outside() {
        let mut core = two_blocks();
        let body = super::BookmarkPlace {
            section: 0,
            para: 0,
            cell_path: Vec::new(),
            header_footer: None,
        };
        let (place, ctrl) = {
            let items: Vec<serde_json::Value> =
                serde_json::from_str(&core.get_bookmarks_native().unwrap()).unwrap();
            let item = items.iter().find(|b| b["name"] == "여러").unwrap().clone();
            (
                item["place"].clone(),
                item["ctrlIdx"].as_u64().unwrap() as usize,
            )
        };
        let place: super::BookmarkPlace = serde_json::from_value(place).unwrap();
        core.delete_bookmark_at_native(&place, ctrl).unwrap();
        // 둘째 문단 끝("아자차카타파하" 끝)에서 끝나는 두 문단 블록을 넣고 그 끝에 친다.
        let r = core
            .add_block_bookmark_native(&body, 6, 1, 7, "끝까지")
            .unwrap();
        assert!(r.contains(r#""ok":true"#), "{r}");
        core.insert_text_native(0, 1, 7, "밖").unwrap();
        let last = &core.document.sections[0].paragraphs[1];
        assert_eq!(last.text, "아자차카타파하밖");
        // 원시 축에서도 끝 표지(8유닛)는 "하"와 "밖" 사이에 있다.
        assert_eq!(last.char_offsets[7] - last.char_offsets[6], 1 + 8);
        assert_eq!(
            listed(&core),
            vec![block("한", 0, 2, 0, 5), block("끝까지", 0, 6, 1, 7)]
        );
        survives_save(&core);
    }

    #[test]
    fn unsupported_object_marker_and_offset_desync_are_errors() {
        let body = super::BookmarkPlace {
            section: 0,
            para: 0,
            cell_path: Vec::new(),
            header_footer: None,
        };
        // 개체 표지(HWP3) 문단의 블록 책갈피는 엔진이 아직 처리하지 못한다.
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가나다").unwrap();
        core.document.sections[0].paragraphs[0].text = "가\u{fffc}다".into();
        assert!(matches!(
            core.add_block_bookmark_native(&body, 0, 0, 3, "끝"),
            Err(crate::error::HwpError::InvalidField(_))
        ));
        // 글자 좌표 수가 어긋난 것은 모델이 깨진 것이라 내부 오류로 남긴다.
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가나다").unwrap();
        core.document.sections[0].paragraphs[0].char_offsets.pop();
        assert!(matches!(
            core.add_block_bookmark_native(&body, 0, 0, 3, "끝"),
            Err(crate::error::HwpError::InvalidField(_))
        ));
    }
}
