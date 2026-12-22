//! 쪽 글 조각의 문서 자리.
//!
//! 머리말·꼬리말·주석·바탕쪽 글은 배치할 때 본문과 겹치지 않는 표지를 문단 번호로 쓴다. 조판 부호 목록
//! (`control_codes_deep_native`)과 같은 주소로 바꿔야 그 부호를 쪽에 그린 글과 이을 수 있다.
use crate::document_core::{DocumentCore, MASTER_PAGE_ROOT_PARA};
use crate::model::control::Control;
use crate::renderer::pagination::{MasterPageRef, PageContent};
use crate::renderer::render_tree::{RenderNode, RenderNodeType, TextRunNode};

type Step = (usize, usize, usize);

pub(super) struct RunSources<'a> {
    core: &'a DocumentCore,
    page: &'a PageContent,
    /// 이 쪽에 그린 바탕쪽(그린 차례).
    masters: Vec<&'a MasterPageRef>,
}

impl<'a> RunSources<'a> {
    pub(super) fn new(core: &'a DocumentCore, page: &'a PageContent) -> Self {
        let hidden = page
            .page_hide
            .as_ref()
            .is_some_and(|hide| hide.hide_master_page);
        let masters = page
            .active_master_page
            .iter()
            .filter(|_| !hidden)
            .chain(&page.extra_master_pages)
            .filter(|at| {
                // 배치가 그리지 않는 바탕쪽(`build_master_page`)은 노드가 없다.
                core.document
                    .sections
                    .get(at.section_index)
                    .and_then(|s| s.section_def.master_pages.get(at.master_page_index))
                    .is_some_and(|m| {
                        (m.text_width != 0 || m.text_height != 0) && !m.paragraphs.is_empty()
                    })
            })
            .collect();
        Self {
            core,
            page,
            masters,
        }
    }

    /// 쪽 바로 아래 노드마다 그 안의 글이 속한 바탕쪽.
    pub(super) fn masters_of(&self, root: &RenderNode) -> Vec<Option<&'a MasterPageRef>> {
        let mut masters = self.masters.iter().copied();
        root.children
            .iter()
            .map(|node| {
                matches!(node.node_type, RenderNodeType::MasterPage)
                    .then(|| masters.next())
                    .flatten()
            })
            .collect()
    }

    /// 조각의 `secIdx`·`paraIdx`·`charStart`·`cellPath`가 문서 글자 자리와 다르면 그 자리를 JSON으로 준다.
    /// `start`는 개체·주석 번호를 세지 않는 글자 자리다. 미주 번호처럼 문단에 없는 글이 앞에 붙으면 음수다.
    pub(super) fn json(
        &self,
        node: &RenderNode,
        run: &TextRunNode,
        master: Option<&MasterPageRef>,
    ) -> Option<String> {
        let (run_section, run_para, run_start) =
            (run.section_index?, run.para_index?, run.char_start?);
        let cell = run.cell_context.as_ref();
        let index = cell.map_or(run_para, |ctx| ctx.parent_para_index);
        // 머리말·바탕쪽 바로 안 글은 `usize::MAX - i`를, 그 안 표·글상자는 i를 싣는다.
        let inner = if index >= usize::MAX - 1024 {
            usize::MAX - index
        } else if cell.is_some() {
            index
        } else if node.header_footer_source.is_some() || master.is_some() {
            return None;
        } else {
            index
        };
        let mut shift = 0i64;
        let (section, para, mut path): (usize, usize, Vec<Step>) =
            if let Some((section, owner)) = &node.header_footer_source {
                (
                    *section,
                    owner.outer_para_index,
                    vec![(owner.outer_control_index, 0, inner)],
                )
            } else if let Some(at) = master {
                (
                    at.section_index,
                    MASTER_PAGE_ROOT_PARA,
                    vec![(at.master_page_index, 0, inner)],
                )
            } else if (usize::MAX - 3000..usize::MAX - 1000).contains(&index) {
                let note = self.page.footnotes.get(run_section)?;
                let (host, mut path, control) = note.source.note_owner();
                path.push((control, 0, usize::MAX - 2000 - index));
                (self.page.section_index, host, path)
            } else {
                let body = self.core.document.sections.get(run_section)?;
                match index.checked_sub(body.paragraphs.len()) {
                    None => (run_section, index, Vec::new()),
                    Some(local) => {
                        let note = self
                            .core
                            .pagination
                            .get(run_section)?
                            .endnote_para_sources
                            .get(local)?;
                        let mut path = Vec::new();
                        let mut control = note.control_index;
                        for entry in &note.cell_path {
                            path.push((control, entry.cell_index, entry.cell_para_index));
                            control = entry.control_index;
                        }
                        if note.note_para_index == 0 {
                            let host = self
                                .core
                                .resolve_control_para(note.section_index, note.para_index, &path)
                                .ok()?;
                            let Some(Control::Endnote(endnote)) = host.controls.get(control) else {
                                return None;
                            };
                            let end = endnote.paragraphs.first()?.text.chars().count();
                            shift = crate::renderer::typeset::endnote_first_para_render_offset(
                                endnote, end,
                            ) as i64
                                - end as i64;
                        }
                        path.push((control, 0, note.note_para_index));
                        (note.section_index, note.para_index, path)
                    }
                }
            };
        let same = section == run_section && para == index && path.is_empty();
        if let Some(ctx) = cell {
            path.extend(
                ctx.path
                    .iter()
                    .map(|e| (e.control_index, e.cell_index, e.cell_para_index)),
            );
        }
        // 조각의 글자 번호는 글자처럼 취급한 개체와 주석 번호도 한 칸으로 센다.
        let mut start = run_start as i64 - shift;
        if let Ok(logical) = usize::try_from(start) {
            if let Ok(text) = self.core.resolve_control_para(section, para, &path) {
                start = crate::document_core::helpers::logical_to_text_slot(text, logical).0 as i64;
            }
        }
        if same && start == run_start as i64 {
            return None;
        }
        let (para, master) = match path.first() {
            Some(&(slot, _, inner)) if para == MASTER_PAGE_ROOT_PARA => {
                path.remove(0);
                (inner, format!(",\"master\":{slot}"))
            }
            _ => (para, String::new()),
        };
        let path = path
            .iter()
            .map(|(control, cell, para)| {
                format!(
                    "{{\"controlIndex\":{control},\"cellIndex\":{cell},\"cellParaIndex\":{para}}}"
                )
            })
            .collect::<Vec<_>>()
            .join(",");
        Some(format!(
            "{{\"section\":{section},\"para\":{para},\"path\":[{path}],\"start\":{start}{master}}}"
        ))
    }
}
