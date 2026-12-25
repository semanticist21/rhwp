//! 한컴 태그 넣기(셀·셀 블록·표·그림·도형의 HWPX 태그)와 컨테이너 문단 정렬.
//!
//! 한컴 12.30은 셀 태그를 `<hp:subList metatag='{"name":"#이름"}'>`에, 개체 태그를
//! `<hp:metaTag>{"name":"#이름"}</hp:metaTag>`에 쓴다. HWP5에는 자리가 없어 한컴도 HWP로 저장하면 지운다.

use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::control::Control;
use crate::model::paragraph::Paragraph;

type PathEntry = (usize, usize, usize);

/// 태그 JSON의 이름. 없으면 빈 문자열이다.
fn tag_name(json: Option<&str>) -> String {
    json.and_then(|json| serde_json::from_str::<serde_json::Value>(json).ok())
        .and_then(|value| value.get("name")?.as_str().map(str::to_owned))
        .unwrap_or_default()
}

/// 태그 JSON의 이름만 바꾼다. 다른 키는 남기고, 빈 이름은 태그를 지운다.
fn with_tag_name(json: Option<&str>, name: &str) -> Option<String> {
    if name.is_empty() {
        return None;
    }
    let mut object = json
        .and_then(|json| {
            serde_json::from_str::<serde_json::Map<String, serde_json::Value>>(json).ok()
        })
        .unwrap_or_default();
    object.insert("name".into(), serde_json::Value::String(name.into()));
    serde_json::to_string(&object).ok()
}

fn control_meta_tag(control: &Control) -> Option<&Option<String>> {
    match control {
        Control::Table(table) => Some(&table.common.meta_tag),
        Control::Picture(picture) => Some(&picture.common.meta_tag),
        Control::Shape(shape) => Some(&shape.common().meta_tag),
        _ => None,
    }
}

fn control_meta_tag_mut(control: &mut Control) -> Option<&mut Option<String>> {
    match control {
        Control::Table(table) => Some(&mut table.common.meta_tag),
        Control::Picture(picture) => Some(&mut picture.common.meta_tag),
        Control::Shape(shape) => Some(&mut shape.common_mut().meta_tag),
        _ => None,
    }
}

fn paragraph_has_meta_tag(paragraph: &Paragraph) -> bool {
    paragraph.controls.iter().any(|control| {
        control_meta_tag(control).is_some_and(Option::is_some)
            || matches!(control, Control::Table(table)
            if table.cells.iter().any(|cell| {
                cell.meta_tag.as_deref().is_some_and(|tag| !tag.is_empty())
            }))
    })
}

const NOT_TAGGABLE: &str = "태그를 붙일 수 있는 개체가 아닙니다";

impl DocumentCore {
    /// 셀 경로의 마지막 표에서 `cell_idx` 셀의 태그 이름. 없으면 빈 문자열이다.
    pub fn cell_meta_tag_by_path_native(
        &self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[PathEntry],
        cell_idx: usize,
    ) -> Result<String, HwpError> {
        let table = self.resolve_table_by_path(section_idx, parent_para_idx, path)?;
        let cell = table
            .cells
            .get(cell_idx)
            .ok_or_else(|| HwpError::RenderError(format!("셀 {} 범위 초과", cell_idx)))?;
        Ok(tag_name(cell.meta_tag.as_deref()))
    }

    /// 셀 태그 이름을 바꾼다. 빈 이름은 태그를 지운다.
    pub fn set_cell_meta_tag_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[PathEntry],
        cell_idx: usize,
        name: &str,
    ) -> Result<(), HwpError> {
        let table = self.resolve_table_mut_by_cell_path(section_idx, parent_para_idx, path)?;
        let cell = table
            .cells
            .get_mut(cell_idx)
            .ok_or_else(|| HwpError::RenderError(format!("셀 {} 범위 초과", cell_idx)))?;
        cell.meta_tag = with_tag_name(cell.meta_tag.as_deref(), name);
        // HWP 원본 스트림에는 태그가 없지만 IR을 고쳤으니 패스스루를 끈다(#2724).
        self.document.sections[section_idx].raw_stream = None;
        Ok(())
    }

    /// 표·그림·도형의 태그 이름. 경로가 비면 본문 문단의 컨트롤이고, 아니면 경로 끝 문단의 컨트롤이다.
    pub fn object_meta_tag_native(
        &self,
        section_idx: usize,
        para_idx: usize,
        path: &[PathEntry],
        control_idx: usize,
    ) -> Result<String, HwpError> {
        let paragraph = if path.is_empty() {
            self.document
                .sections
                .get(section_idx)
                .and_then(|section| section.paragraphs.get(para_idx))
                .ok_or_else(|| HwpError::RenderError(format!("문단 {} 범위 초과", para_idx)))?
        } else {
            self.resolve_paragraph_by_path(section_idx, para_idx, path)?
        };
        let tag = paragraph
            .controls
            .get(control_idx)
            .and_then(control_meta_tag)
            .ok_or_else(|| HwpError::RenderError(NOT_TAGGABLE.into()))?;
        Ok(tag_name(tag.as_deref()))
    }

    /// 표·그림·도형의 태그 이름을 바꾼다. 빈 이름은 태그를 지운다.
    pub fn set_object_meta_tag_native(
        &mut self,
        section_idx: usize,
        para_idx: usize,
        path: &[PathEntry],
        control_idx: usize,
        name: &str,
    ) -> Result<(), HwpError> {
        let paragraph = if path.is_empty() {
            self.document
                .sections
                .get_mut(section_idx)
                .and_then(|section| section.paragraphs.get_mut(para_idx))
                .ok_or_else(|| HwpError::RenderError(format!("문단 {} 범위 초과", para_idx)))?
        } else {
            self.get_cell_paragraph_mut_by_path(section_idx, para_idx, path)?
        };
        let tag = paragraph
            .controls
            .get_mut(control_idx)
            .and_then(control_meta_tag_mut)
            .ok_or_else(|| HwpError::RenderError(NOT_TAGGABLE.into()))?;
        *tag = with_tag_name(tag.as_deref(), name);
        // HWP 원본 스트림에는 태그가 없지만 IR을 고쳤으니 패스스루를 끈다(#2724).
        self.document.sections[section_idx].raw_stream = None;
        Ok(())
    }

    /// 문서 어디든(본문, 표 셀, 글상자, 머리말·꼬리말, 각주·미주) 태그가 있는가.
    /// 한컴은 태그가 있는 문서를 HWP로 저장할 때 태그가 지워진다고 묻는다.
    pub fn has_meta_tags_native(&self) -> bool {
        self.document
            .sections
            .iter()
            .any(|section| section.paragraphs.iter().any(paragraph_has_meta_tag))
            || !self
                .nested_paragraph_paths(&|_, _, p| paragraph_has_meta_tag(p))
                .is_empty()
    }

    /// 정렬로 양끝이 뒤집히거나 범위 안의 문단이 달라지는 표시만 돌려준다.
    pub fn paragraph_sort_marks(
        &self,
        place: &crate::document_core::queries::BookmarkPlace,
        first: usize,
        order: &[usize],
    ) -> Result<String, HwpError> {
        let (paragraphs, _) = self.paragraphs_at_place(place)?;
        check_paragraph_order(first, order, paragraphs.len())?;
        let marks = displaced_fields(paragraphs, first, order)?;
        serde_json::to_string(&marks).map_err(|err| HwpError::RenderError(err.to_string()))
    }

    /// 본문(빈 경로)·셀·글상자·머리말·꼬리말·각주·미주 문단 목록에서 `first`부터 `order.len()`개 문단을 `order`(원래 순번)
    /// 차례로 다시 늘어놓는다. 한컴 정렬처럼 문단을 통째로 옮겨 글자·문단 모양과 개체를 지킨다.
    /// 경로의 마지막 항목이 그 목록을 담은 컨테이너다(문단 번호는 쓰지 않는다).
    pub fn reorder_paragraphs_by_path_native(
        &mut self,
        section_idx: usize,
        parent_para_idx: usize,
        path: &[PathEntry],
        first: usize,
        order: &[usize],
    ) -> Result<(), HwpError> {
        if path.is_empty() {
            let section =
                self.document.sections.get_mut(section_idx).ok_or_else(|| {
                    HwpError::RenderError(format!("구역 {section_idx} 범위 초과"))
                })?;
            check_paragraph_order(first, order, section.paragraphs.len())?;
            if order.iter().copied().eq(0..order.len()) {
                return Ok(());
            }
            // 본문도 문단 단위로 옮긴다. 문단 나눔을 잘라 붙이면 이웃 문단의 모양과 개요 번호까지 옮겨진다.
            let paragraphs = &mut section.paragraphs;
            reorder_paragraph_run(paragraphs, first, order)?;
            if first == 0 && order[0] != 0 {
                let displaced = order
                    .iter()
                    .position(|n| *n == 0)
                    .expect("확인한 문단 순열");
                let (head, rest) = paragraphs.split_at_mut(displaced);
                head[0].take_section_start_from(&mut rest[0]);
            }
            section.raw_stream = None;
            self.reflow_moved_paragraphs(section_idx, first..first + order.len());
            return Ok(());
        }
        let count = self
            .get_cell_paragraphs_mut_by_path(section_idx, parent_para_idx, path)?
            .len();
        check_paragraph_order(first, order, count)?;
        if order
            .iter()
            .enumerate()
            .all(|(index, &value)| index == value)
        {
            return Ok(());
        }
        let note = first == 0
            && order[0] != 0
            && matches!(
                self.innermost_path_control(section_idx, parent_para_idx, path),
                Some((Control::Footnote(_) | Control::Endnote(_), _))
            );
        let paragraphs =
            self.get_cell_paragraphs_mut_by_path(section_idx, parent_para_idx, path)?;
        let last_marker = paragraphs.last().is_some_and(|p| p.char_count_msb);
        reorder_paragraph_run(paragraphs, first, order)?;
        if note {
            let index = order
                .iter()
                .position(|n| *n == 0)
                .expect("확인한 문단 순열");
            let (head, rest) = paragraphs.split_at_mut(index);
            move_note_prefix(&mut head[0], &mut rest[0]);
            let last = paragraphs.len() - 1;
            for (i, p) in paragraphs.iter_mut().enumerate().take(order.len()) {
                p.char_count_msb = last_marker && i == last;
            }
            for i in [0, index] {
                self.reflow_cell_paragraph_by_path(section_idx, parent_para_idx, path, i);
            }
        }
        self.recalculate_cell_paragraph_vpos_by_path(
            section_idx,
            parent_para_idx,
            path,
            first,
            None,
        );
        self.mark_cell_control_dirty(section_idx, parent_para_idx, path[0].0);
        self.document.sections[section_idx].raw_stream = None;
        self.mark_section_dirty(section_idx);
        self.paginate_if_needed();
        Ok(())
    }
}

/// 주석 번호와 뒤 공백은 첫 줄에 고정하고 문단 모양과 표시 범위는 글과 함께 옮긴다.
fn move_note_prefix(first: &mut Paragraph, previous: &mut Paragraph) {
    use crate::model::control::AutoNumberType;
    if !matches!(previous.controls.first(), Some(Control::AutoNumber(number))
        if matches!(number.number_type, AutoNumberType::Footnote | AutoNumberType::Endnote))
    {
        return;
    }
    // 자동 번호는 여덟 단위다. 바로 뒤의 한 칸만 떼어 사용자가 쓴 들여쓰기는 남긴다.
    let end = if previous.text.starts_with("  ") && previous.char_offsets.get(1) == Some(&8) {
        9
    } else {
        8
    };
    let tail = previous.split_at_stream(end);
    let mut prefix = std::mem::replace(previous, tail);
    std::mem::swap(&mut prefix.raw_header_extra, &mut previous.raw_header_extra);
    prefix.raw_header_extra = std::mem::take(&mut first.raw_header_extra);
    prefix.para_shape_id = first.para_shape_id;
    prefix.style_id = first.style_id;
    prefix.column_type = first.column_type;
    prefix.raw_break_type = first.raw_break_type;
    prefix.merge_from(first);
    *first = prefix;
}

/// 정렬 차례가 문단 순번의 순열이고 `first`부터 그만큼의 문단이 목록(`count`개) 안에 있는가.
pub(crate) fn check_paragraph_order(
    first: usize,
    order: &[usize],
    count: usize,
) -> Result<(), HwpError> {
    let mut sorted = order.to_vec();
    sorted.sort_unstable();
    if sorted
        .iter()
        .enumerate()
        .any(|(index, &value)| index != value)
    {
        return Err(HwpError::RenderError(
            "정렬 차례가 문단 순번의 순열이 아닙니다".into(),
        ));
    }
    let end = first.saturating_add(order.len());
    if end > count {
        return Err(HwpError::RenderError(format!(
            "문단 {}..{} 범위 초과 (총 {}개)",
            first, end, count
        )));
    }
    Ok(())
}

#[derive(Default, serde::Serialize)]
struct SortMarks {
    bookmarks: Vec<(usize, usize)>,
    memos: Vec<u32>,
}

/// 두 끝과 그 안의 문단이 함께 이동할 때만 문단에 붙은 원래 필드 표시를 그대로 쓸 수 있다.
/// 블록 밖에서 시작하거나 끝나는 필드도 있으므로 시작·끝은 문단 목록 전체에서 찾는다.
fn displaced_fields(
    paragraphs: &[Paragraph],
    first: usize,
    order: &[usize],
) -> Result<SortMarks, HwpError> {
    use crate::model::control::FieldType;
    let mut marks = SortMarks::default();
    if !paragraphs.iter().any(|p| !p.orphan_field_ends.is_empty()) {
        return Ok(marks);
    }
    let mut to = (0..paragraphs.len()).collect::<Vec<_>>();
    for (new, &old) in order.iter().enumerate() {
        to[first + old] = first + new;
    }
    let mut ends = std::collections::HashMap::new();
    for (end, para) in paragraphs.iter().enumerate() {
        for marker in &para.orphan_field_ends {
            ends.entry(marker.begin_id_ref).or_insert(end);
        }
    }
    for (start, para) in paragraphs.iter().enumerate() {
        for (ci, ctrl) in para.controls.iter().enumerate() {
            let Control::Field(field) = ctrl else {
                continue;
            };
            let Some(&end) = ends.get(&field.field_id) else {
                continue;
            };
            if start >= end || para.field_ranges.iter().any(|r| r.control_idx == ci) {
                continue;
            }
            if to[end].checked_sub(to[start]) == Some(end - start)
                && to[start + 1..end]
                    .iter()
                    .all(|n| (to[start]..to[end]).contains(n))
            {
                continue;
            }
            if field.field_id != 0 && field.field_type == FieldType::Bookmark {
                marks.bookmarks.push((start, ci));
            } else if field.field_id != 0 && field.is_memo() {
                marks.memos.push(field.field_id);
            } else {
                return Err(HwpError::RenderError(
                    "여러 문단에 걸친 필드의 범위를 유지할 수 없어 정렬하지 못했습니다.".into(),
                ));
            }
        }
    }
    Ok(marks)
}

/// 문단 목록의 `first`부터 `order`(원래 순번, 검사한 순열) 차례로 다시 늘어놓는다.
pub(crate) fn reorder_paragraph_run(
    paragraphs: &mut Vec<Paragraph>,
    first: usize,
    order: &[usize],
) -> Result<(), HwpError> {
    let marks = displaced_fields(paragraphs, first, order)?;
    if !marks.bookmarks.is_empty() || !marks.memos.is_empty() {
        return Err(HwpError::RenderError(
            "책갈피나 메모가 가리키는 글이 달라져 정렬하지 않았습니다.".into(),
        ));
    }
    let end = first + order.len();
    let mut moved: Vec<Option<Paragraph>> = paragraphs.drain(first..end).map(Some).collect();
    let reordered: Vec<Paragraph> = order
        .iter()
        .map(|&index| moved[index].take().expect("순열이라 한 번씩만 꺼낸다"))
        .collect();
    paragraphs.splice(first..first, reordered);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sort_checks_both_field_ends_before_moving_any_paragraph() {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().unwrap();
        for (i, text) in ["다라", "가나", "마바"].iter().enumerate() {
            if i > 0 {
                doc.split_paragraph_native(0, i - 1, 2, None).unwrap();
            }
            doc.insert_text_native(0, i, 0, text).unwrap();
        }
        let body = crate::document_core::queries::BookmarkPlace {
            section: 0,
            para: 0,
            cell_path: vec![],
            header_footer: None,
        };
        doc.add_block_bookmark_native(&body, 1, 1, 1, "구간")
            .unwrap();
        let before = doc.get_bookmarks_native().unwrap();
        for (first, order) in [(0, &[1, 0][..]), (0, &[0, 2, 1][..]), (1, &[1, 0][..])] {
            let marks: serde_json::Value =
                serde_json::from_str(&doc.paragraph_sort_marks(&body, first, order).unwrap())
                    .unwrap();
            assert_eq!(marks["bookmarks"].as_array().unwrap().len(), 1);
            assert!(doc
                .reorder_paragraphs_by_path_native(0, 0, &[], first, order)
                .is_err());
            assert_eq!(doc.get_bookmarks_native().unwrap(), before);
            assert_eq!(doc.document.sections[0].paragraphs[0].text, "다라");
        }
        doc.reorder_paragraphs_by_path_native(0, 0, &[], 0, &[2, 0, 1])
            .unwrap();
        let paras = &doc.document.sections[0].paragraphs;
        assert_eq!(paras[0].text, "마바");
        assert_eq!(paras[1].text, "다라");
        assert_eq!(paras[2].text, "가나");
        assert_eq!(paras[2].orphan_field_ends.len(), 1);
    }

    #[test]
    fn reads_hancom_picture_and_shape_tags() {
        // 한컴 12.30이 사각형 태그를 쓴 꼴(설명 뒤 마지막 자식).
        let xml = concat!(
            r#"<?xml version="1.0" encoding="UTF-8"?>"#,
            r#"<hs:sec xmlns:hp="http://www.hancom.co.kr/hwpml/2011/paragraph""#,
            r#" xmlns:hs="http://www.hancom.co.kr/hwpml/2011/section">"#,
            r#"<hp:p id="0" paraPrIDRef="0" styleIDRef="0"><hp:run charPrIDRef="0">"#,
            r#"<hp:rect id="1" zOrder="0" numberingType="NONE" textWrap="TOP_AND_BOTTOM" textFlow="BOTH_SIDES" lock="0" dropcapstyle="None" instid="1" ratio="0">"#,
            r#"<hp:sz width="8000" widthRelTo="ABSOLUTE" height="3000" heightRelTo="ABSOLUTE" protect="0"/>"#,
            r#"<hp:pos treatAsChar="1" affectLSpacing="0" flowWithText="0" allowOverlap="0" holdAnchorAndSO="0" vertRelTo="PARA" horzRelTo="PARA" vertAlign="TOP" horzAlign="LEFT" vertOffset="0" horzOffset="0"/>"#,
            r#"<hp:outMargin left="0" right="0" top="0" bottom="0"/>"#,
            r##"<hp:shapeComment>사각형입니다.</hp:shapeComment><hp:metaTag>{"name":"#rectR"}</hp:metaTag></hp:rect>"##,
            r#"<hp:t/></hp:run></hp:p></hs:sec>"#
        );
        let section = crate::parser::hwpx::section::parse_hwpx_section(xml).unwrap();
        let Control::Shape(shape) = &section.paragraphs[0].controls[0] else {
            panic!("사각형이어야 한다");
        };
        assert_eq!(shape.common().description, "사각형입니다.");
        assert_eq!(tag_name(shape.common().meta_tag.as_deref()), "#rectR");
    }

    #[test]
    fn tag_name_keeps_other_keys() {
        let json = with_tag_name(Some(r##"{"name":"#a","other":1}"##), "#b").unwrap();
        assert_eq!(tag_name(Some(&json)), "#b");
        assert!(json.contains("\"other\":1"));
        assert_eq!(with_tag_name(Some(&json), ""), None);
    }
}
