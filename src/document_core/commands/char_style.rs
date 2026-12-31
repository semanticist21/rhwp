//! 글자 스타일을 글자 범위에 주거나 푼다. 한컴처럼 글자 모양과 함께 글자별 글자 스타일
//! 참조(`model::paragraph::char_style`)를 고쳐, 스타일을 준 뒤 모양을 바꾼 글자도 그
//! 스타일로 남는다.

use crate::document_core::DocumentCore;
use crate::error::HwpError;
use crate::model::control::Control;
use crate::model::paragraph::Paragraph;

impl DocumentCore {
    fn char_style_paragraph(
        &mut self,
        sec: usize,
        para: usize,
        path: &[(usize, usize, usize)],
    ) -> Result<&mut Paragraph, HwpError> {
        if path.is_empty() {
            self.document
                .sections
                .get_mut(sec)
                .and_then(|s| s.paragraphs.get_mut(para))
                .ok_or_else(|| HwpError::RenderError(format!("문단 {sec}/{para} 범위 초과")))
        } else {
            self.get_cell_paragraph_mut_by_path(sec, para, path)
        }
    }

    /// 글자 `[start, end)` 에 글자 스타일 `style_id` 를 준다. `None` 이면 그 안에서 글자 스타일을
    /// 쓴 글자만 풀고 문단 스타일의 글자 모양으로 덮어 쓴다(한컴 "글자 스타일 해제", 다른 글은
    /// 그대로). `path` 가 비면 본문 문단, 아니면 셀·글상자 경로다. 바꾼 글자 수를 돌려준다.
    pub fn set_char_style_range_by_path(
        &mut self,
        sec: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        start: usize,
        end: usize,
        style_id: Option<u32>,
    ) -> Result<String, HwpError> {
        let paragraph = self.char_style_paragraph(sec, para, path)?;
        let para_style = paragraph.style_id;
        let runs = char_style_runs(paragraph, start, end, style_id);
        let shape = char_style_shape(&self.document.doc_info.styles, para_style, style_id)?;
        for &(from, to) in &runs {
            if path.is_empty() {
                self.set_char_shape_id_native(sec, para, from, to, shape)?;
            } else {
                self.set_char_shape_id_in_cell_by_path(sec, para, path, from, to, shape)?;
            }
            self.char_style_paragraph(sec, para, path)?
                .set_char_style_range(from, to, style_id);
        }
        if !runs.is_empty() {
            self.document.sections[sec].raw_stream = None;
        }
        let changed: usize = runs.iter().map(|(from, to)| to - from).sum();
        Ok(format!("{{\"ok\":true,\"changed\":{changed}}}"))
    }

    /// 머리말·꼬리말·바탕쪽 문단 글자 `[start, end)` 에 글자 스타일을 주거나 푼다
    /// ([`Self::set_char_style_range_by_path`]와 같은 규칙). 바탕쪽은 `apply_to = MASTER_PAGE_APPLY_BASE + n`
    /// 으로 짚고 HWP 저장이 읽는 구역 정의에도 옮긴다. 바꾼 글자 수를 돌려준다.
    #[allow(clippy::too_many_arguments)]
    pub fn set_char_style_range_in_header_footer_native(
        &mut self,
        sec: usize,
        is_header: bool,
        apply_to: u8,
        para: usize,
        start: usize,
        end: usize,
        style_id: Option<u32>,
    ) -> Result<String, HwpError> {
        let paragraph = self
            .get_hf_paragraph_ref(sec, is_header, apply_to, para)
            .ok_or_else(|| HwpError::RenderError("머리말/꼬리말 문단을 찾을 수 없음".into()))?;
        let runs = char_style_runs(paragraph, start, end, style_id);
        let shape = char_style_shape(&self.document.doc_info.styles, paragraph.style_id, style_id)?;
        if !runs.is_empty() {
            let paragraph = self.get_hf_paragraph_mut(sec, is_header, apply_to, para)?;
            for &(from, to) in &runs {
                paragraph.apply_char_shape_range(from, to, shape);
                paragraph.set_char_style_range(from, to, style_id);
            }
            self.reflow_hf_paragraph(sec, is_header, apply_to, para);
            self.sync_master_page_edit(sec, apply_to);
            self.document.sections[sec].raw_stream = None;
            self.rebuild_section(sec);
        }
        let changed: usize = runs.iter().map(|(from, to)| to - from).sum();
        Ok(format!("{{\"ok\":true,\"changed\":{changed}}}"))
    }

    /// 글자 `char_offset` 의 글자 스타일 번호. 없으면 -1.
    pub fn get_char_style_at_by_path(
        &self,
        sec: usize,
        para: usize,
        path: &[(usize, usize, usize)],
        char_offset: usize,
    ) -> Result<i64, HwpError> {
        let paragraph = if path.is_empty() {
            self.document
                .sections
                .get(sec)
                .and_then(|s| s.paragraphs.get(para))
                .ok_or_else(|| HwpError::RenderError(format!("문단 {sec}/{para} 범위 초과")))?
        } else {
            self.resolve_paragraph_by_path(sec, para, path)?
        };
        Ok(paragraph
            .char_style_id_at(char_offset)
            .map_or(-1, i64::from))
    }

    /// 글자 스타일 정의의 글자 모양이 `old` 에서 `new` 로 바뀌었을 때, 그 스타일을 쓴 글자를
    /// 문서 어디서나(본문·표·글상자·캡션·머리말·꼬리말·주석) 새 모양으로 바꾼다.
    pub(crate) fn replace_char_style_shapes(&mut self, style_id: u32, old: u32, new: u32) {
        for sec in 0..self.document.sections.len() {
            let mut body = Vec::new();
            let mut nested = false;
            for (pi, para) in self.document.sections[sec]
                .paragraphs
                .iter_mut()
                .enumerate()
            {
                if para.replace_char_style_shape(style_id, old, new) {
                    body.push(pi);
                }
                visit_nested_paragraphs(&mut para.controls, &mut |p, _| {
                    if p.replace_char_style_shape(style_id, old, new) {
                        // ponytail: 안쪽 문단은 줄을 다시 짜게 표시만 한다. 셀 높이가 어긋나면
                        // 셀 경로 리플로우(reflow_cell_paragraph_by_path)로 바꾼다.
                        p.invalidate_layout_inputs();
                        nested = true;
                    }
                });
            }
            for pi in &body {
                self.reflow_body_paragraph(sec, *pi);
            }
            if nested || !body.is_empty() {
                self.document.sections[sec].raw_stream = None;
            }
        }
    }
}

/// 글자 스타일로 바꿀 글자 구간. 줄 때(`Some`)는 범위 전체, 풀 때(`None`)는 글자 스타일을 쓴 글자만.
fn char_style_runs(
    paragraph: &Paragraph,
    start: usize,
    end: usize,
    style_id: Option<u32>,
) -> Vec<(usize, usize)> {
    let mut runs: Vec<(usize, usize)> = Vec::new();
    for i in start..end.min(paragraph.char_offsets.len()) {
        if style_id.is_none() && paragraph.char_style_id_at(i).is_none() {
            continue;
        }
        match runs.last_mut() {
            Some(run) if run.1 == i => run.1 = i + 1,
            _ => runs.push((i, i + 1)),
        }
    }
    runs
}

/// 글자 스타일을 줄 때 쓸 글자 모양. 풀 때는 문단 스타일(`para_style`)의 글자 모양으로 덮어 쓴다.
fn char_style_shape(
    styles: &[crate::model::style::Style],
    para_style: u8,
    style_id: Option<u32>,
) -> Result<u32, HwpError> {
    Ok(match style_id {
        Some(id) => {
            let style = styles
                .get(id as usize)
                .filter(|s| s.style_type == 1)
                .ok_or_else(|| HwpError::RenderError(format!("{id}번은 글자 스타일이 아닙니다")))?;
            style.char_shape_id as u32
        }
        None => styles
            .get(para_style as usize)
            .map(|s| s.char_shape_id as u32)
            .ok_or_else(|| HwpError::RenderError("문단 스타일이 없습니다".into()))?,
    })
}

/// 컨트롤 안의 문단 목록(표 셀·캡션·글상자·묶음·머리말·꼬리말·각주·미주)을 깊이 우선으로 훑는다.
/// `f`의 둘째 인자는 그 문단이 세로로 흐르는 칸에 들었는가다.
pub(crate) fn visit_nested_paragraphs(
    controls: &mut [crate::model::control::Control],
    f: &mut dyn FnMut(&mut Paragraph, bool),
) {
    use crate::model::shape::ShapeObject;
    fn list(paragraphs: &mut [Paragraph], vertical: bool, f: &mut dyn FnMut(&mut Paragraph, bool)) {
        for p in paragraphs {
            f(p, vertical);
            visit_nested_paragraphs(&mut p.controls, f);
        }
    }
    fn shape(s: &mut ShapeObject, f: &mut dyn FnMut(&mut Paragraph, bool)) {
        if let ShapeObject::Group(group) = s {
            for child in &mut group.children {
                shape(child, f);
            }
        }
        if let Some(c) = DocumentCore::shape_caption_mut(s) {
            list(&mut c.paragraphs, false, f);
        }
        if let Some(text_box) = s.drawing_mut().and_then(|d| d.text_box.as_mut()) {
            let vertical = text_box.list_attr & 0x07 != 0;
            list(&mut text_box.paragraphs, vertical, f);
        }
    }
    for control in controls {
        match control {
            Control::Table(t) => {
                for cell in &mut t.cells {
                    list(&mut cell.paragraphs, cell.text_direction != 0, f);
                }
                if let Some(c) = &mut t.caption {
                    list(&mut c.paragraphs, false, f);
                }
            }
            Control::Picture(pic) => {
                if let Some(c) = &mut pic.caption {
                    list(&mut c.paragraphs, false, f);
                }
            }
            Control::Equation(pic) => {
                if let Some(c) = &mut pic.caption {
                    list(&mut c.paragraphs, false, f);
                }
            }
            Control::Shape(s) => shape(s, f),
            Control::Header(h) => list(&mut h.paragraphs, false, f),
            Control::Footer(h) => list(&mut h.paragraphs, false, f),
            Control::Footnote(n) => list(&mut n.paragraphs, false, f),
            Control::Endnote(n) => list(&mut n.paragraphs, false, f),
            _ => {}
        }
    }
}

/// 셀 경로 한 마디(컨트롤, 셀, 셀 안 문단).
type PathEntry = (usize, usize, usize);

impl DocumentCore {
    /// 본문 문단의 컨트롤 안(표 셀·캡션·글상자·머리말·꼬리말·각주·미주와 그 안의 표)에서 `matches` 를
    /// 만족하는 문단을 (구역, 본문 문단, 셀 경로)로 모은다. 경로는 `get_cell_paragraph_mut_by_path` 가 받는 꼴이다.
    pub(crate) fn nested_paragraph_paths(
        &self,
        matches: &dyn Fn(&Control, &[PathEntry], &Paragraph) -> bool,
    ) -> Vec<(usize, usize, Vec<PathEntry>)> {
        let mut found = Vec::new();
        for (sec, section) in self.document.sections.iter().enumerate() {
            for (pi, para) in section.paragraphs.iter().enumerate() {
                collect_paragraph_paths(
                    &para.controls,
                    &mut Vec::new(),
                    false,
                    matches,
                    &mut |path| found.push((sec, pi, path)),
                );
            }
        }
        found
    }

    /// `nested_paragraph_paths` 에 도형 캡션과 바탕쪽을 더한 것. 바탕쪽은 뿌리 문단이 `MASTER_PAGE_ROOT_PARA` 이고
    /// 경로 첫 마디가 (바탕쪽 번호, 0, 바탕쪽 문단)이다.
    pub(crate) fn nested_paragraph_paths_everywhere(
        &self,
        matches: &dyn Fn(&Control, &[PathEntry], &Paragraph) -> bool,
    ) -> Vec<(usize, usize, Vec<PathEntry>)> {
        let mut found = Vec::new();
        for (sec, section) in self.document.sections.iter().enumerate() {
            let body = (section.paragraphs.iter().enumerate()).map(|(pi, para)| (pi, None, para));
            let masters =
                (section.section_def.master_pages.iter().enumerate()).flat_map(|(slot, master)| {
                    (master.paragraphs.iter().enumerate()).map(move |(pi, para)| {
                        let root = crate::document_core::MASTER_PAGE_ROOT_PARA;
                        (root, Some((slot, 0, pi)), para)
                    })
                });
            for (root, first, para) in body.chain(masters) {
                let mut path = first.into_iter().collect();
                collect_paragraph_paths(&para.controls, &mut path, true, matches, &mut |path| {
                    found.push((sec, root, path))
                });
            }
        }
        found
    }
}

fn collect_paragraph_paths(
    controls: &[crate::model::control::Control],
    path: &mut Vec<PathEntry>,
    shape_captions: bool,
    matches: &dyn Fn(&Control, &[PathEntry], &Paragraph) -> bool,
    found: &mut dyn FnMut(Vec<PathEntry>),
) {
    use crate::document_core::helpers::get_textbox_at;
    for (ci, control) in controls.iter().enumerate() {
        // (셀 번호, 문단 목록). 셀 65534는 표·도형 캡션, 그 밖의 컨테이너는 셀 0(글상자는 묶음 안 순번)이다.
        let mut lists: Vec<(usize, &[Paragraph])> = Vec::new();
        match control {
            Control::Table(t) => {
                lists.extend(
                    t.cells
                        .iter()
                        .enumerate()
                        .map(|(i, c)| (i, &c.paragraphs[..])),
                );
                if let Some(c) = &t.caption {
                    lists.push((65534, &c.paragraphs));
                }
            }
            Control::Picture(p) => {
                if let Some(c) = &p.caption {
                    lists.push((0, &c.paragraphs));
                }
            }
            Control::Equation(p) => {
                if let Some(c) = &p.caption {
                    lists.push((0, &c.paragraphs));
                }
            }
            Control::Shape(s) => {
                for i in 0..s.textbox_shape_count() {
                    if let Some(tb) = get_textbox_at(s, i) {
                        lists.push((i, &tb.paragraphs));
                    }
                }
                if let Some(c) = DocumentCore::shape_caption_ref(s).filter(|_| shape_captions) {
                    lists.push((65534, &c.paragraphs));
                }
            }
            Control::Header(h) => lists.push((0, &h.paragraphs)),
            Control::Footer(h) => lists.push((0, &h.paragraphs)),
            Control::Footnote(n) => lists.push((0, &n.paragraphs)),
            Control::Endnote(n) => lists.push((0, &n.paragraphs)),
            _ => {}
        }
        for (cell, paragraphs) in lists {
            for (p_i, p) in paragraphs.iter().enumerate() {
                path.push((ci, cell, p_i));
                if matches(control, path, p) {
                    found(path.clone());
                }
                collect_paragraph_paths(&p.controls, path, shape_captions, matches, found);
                path.pop();
            }
        }
    }
}
