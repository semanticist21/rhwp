//! Read-only, reachable DocInfo graph. No style import, repair or image loading.
use super::{
    reject, Located, ParagraphBlockPathStep as Step, ParagraphBlockValidationError as Error,
    SourceNode,
};
use crate::document_core::commands::paragraph_block::RepeatParagraphBlockRequest;
use crate::model::{
    control::Control,
    document::Document,
    identity::walk::{walk_ref, RefNode},
    paragraph::Paragraph,
    shape::ShapeObject,
    style::{Fill, HeadType},
};
use std::collections::BTreeSet;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Resource {
    Style(u8),
    Para(u16),
    Char(u32),
    Border(u16),
    Tab(u16),
    Number(u16),
    Bullet(u16),
    Font(usize, u16),
    Image(u16),
    Storage(u16),
}

pub(super) fn validate(
    doc: &Document,
    nodes: &[Located<'_>],
    request: &RepeatParagraphBlockRequest,
) -> Result<(), Error> {
    collect(doc, nodes, request).map(|_| ())
}

pub(super) fn collect(
    doc: &Document,
    nodes: &[Located<'_>],
    request: &RepeatParagraphBlockRequest,
) -> Result<BTreeSet<Resource>, Error> {
    let mut scan = Scan {
        doc,
        outline: doc.sections[request.section_index]
            .section_def
            .outline_numbering_id,
        remaining: request.limits.max_document_nodes,
        seen: BTreeSet::new(),
        pending: Vec::new(),
        keep_missing: false,
    };
    for located in nodes {
        scan.node(located.node, &located.path)?;
    }
    Ok(scan.seen)
}

/// 문단 블록 검사를 거치지 않은 문단 묶음(바탕쪽·클립보드 조각)이 주석·머리말·메모 안까지 가리키는 공유 자원.
pub(crate) fn detached_resources(
    doc: &Document,
    outline: u16,
    paragraphs: &[Paragraph],
    limit: usize,
) -> Result<BTreeSet<Resource>, Error> {
    let mut scan = Scan {
        doc,
        outline,
        remaining: limit,
        seen: BTreeSet::new(),
        pending: Vec::new(),
        keep_missing: true,
    };
    let mut failed = None;
    // 걷는 쪽의 오류 형식이 달라 첫 오류를 따로 담는다.
    let _ = walk_ref(paragraphs, &crate::storage::Unbounded, |node| {
        if failed.is_none() {
            let node = match node {
                RefNode::Paragraphs(_) => return Ok(()),
                RefNode::Paragraph(p) => SourceNode::Paragraph(p),
                RefNode::Control(c) => SourceNode::Control(c),
                RefNode::Shape(s) => SourceNode::Shape(s),
            };
            failed = scan.node(node, &[]).err();
        }
        Ok(())
    });
    match failed {
        Some(error) => Err(error),
        None => Ok(scan.seen),
    }
}

/// 구역 정의가 가리키는 개요 번호와 쪽 테두리·배경의 글꼴·그림까지 검사한다.
pub(crate) fn layout_resources(
    doc: &Document,
    section: usize,
    limit: usize,
) -> Result<BTreeSet<Resource>, Error> {
    let def = &doc.sections[section].section_def;
    let mut scan = Scan {
        doc,
        outline: def.outline_numbering_id,
        remaining: limit,
        seen: BTreeSet::new(),
        pending: Vec::new(),
        keep_missing: false,
    };
    if def.outline_numbering_id != 0 {
        scan.add(Resource::Number(def.outline_numbering_id), &[])?;
    }
    for fill in std::iter::once(&def.page_border_fill).chain(&def.extra_page_border_fills) {
        scan.border(fill.border_fill_id, &[])?;
    }
    if let Some(show) = &def.presentation {
        scan.fill(&show.fill, &[])?;
        // 효과음도 그림과 같은 BinData 순번을 쓴다. 저장소 ID와는 다르다.
        if let Some(id) = show.sound_bin_id() {
            scan.add(Resource::Image(id), &[])?;
        } else if !show.sound_id_ref.is_empty() {
            return Err(reject(
                &[],
                "missingResource",
                "프레젠테이션 효과음을 찾지 못했습니다",
            ));
        }
    }
    scan.drain(&[])?;
    Ok(scan.seen)
}

struct Scan<'a> {
    doc: &'a Document,
    outline: u16,
    remaining: usize,
    seen: BTreeSet<Resource>,
    pending: Vec<Resource>,
    /// 원본에도 없는 그림·테두리를 거절하지 않고 없는 채로 둔다.
    keep_missing: bool,
}
impl Scan<'_> {
    fn node(&mut self, node: SourceNode<'_>, path: &[Step]) -> Result<(), Error> {
        match node {
            SourceNode::Paragraph(p) => {
                self.add(Resource::Style(p.style_id), path)?;
                for tag in p.range_tags.iter().filter(|r| r.tag >> 24 == 1) {
                    let id = u8::try_from(tag.tag & 0x00ff_ffff).map_err(|_| {
                        reject(path, "unsupportedInput", "character style exceeds u8")
                    })?;
                    self.add(Resource::Style(id), path)?;
                }
                self.add(Resource::Para(p.para_shape_id), path)?;
                // Empty runs use the existing character-shape zero fallback.
                if p.char_shapes.is_empty() {
                    self.add(Resource::Char(0), path)?;
                }
                for run in &p.char_shapes {
                    self.add(Resource::Char(run.char_shape_id), path)?;
                }
            }
            SourceNode::Control(Control::Table(t)) => {
                self.border(t.border_fill_id, path)?;
                for zone in &t.zones {
                    self.border(zone.border_fill_id, path)?;
                }
                self.drain(path)?;
                for (i, cell) in t.cells.iter().enumerate() {
                    let mut cell_path = path.to_vec();
                    cell_path.push(Step::Cell(i));
                    self.border(cell.border_fill_id, &cell_path)?;
                    self.drain(&cell_path)?;
                }
            }
            SourceNode::Control(Control::Picture(p))
            | SourceNode::Shape(ShapeObject::Picture(p)) => {
                for id in p.bin_refs() {
                    self.add(Resource::Image(id), path)?;
                }
            }
            SourceNode::Shape(s) => {
                if let Some(d) = s.drawing() {
                    self.fill(&d.fill, path)?;
                }
            }
            SourceNode::Control(Control::Field(f)) => {
                if let Some(residue) = &f.guide_residue {
                    self.add(Resource::Char(residue.char_shape_id), path)?;
                }
            }
            SourceNode::Control(Control::CharOverlap(overlap)) => {
                // u32::MAX 는 '글자 모양 없음' 표지다.
                for &id in overlap.char_shape_ids.iter().filter(|&&id| id != u32::MAX) {
                    self.add(Resource::Char(id), path)?;
                }
            }
            // 덧말 스타일은 option 셋째 비트(4)를 켰을 때만 쓴다(renderer::char_overlap).
            SourceNode::Control(Control::Ruby(ruby)) if ruby.option & 4 != 0 => {
                let style = u8::try_from(ruby.style_id_ref)
                    .map_err(|_| reject(path, "missingResource", "ruby style exceeds u8"))?;
                self.add(Resource::Style(style), path)?;
            }
            SourceNode::Control(_) => {} // Support profile was checked before this pass.
        }
        self.drain(path)
    }
    fn tick(&mut self, path: &[Step]) -> Result<(), Error> {
        self.remaining = self.remaining.checked_sub(1).ok_or_else(|| {
            reject(
                path,
                "budgetOrAddress",
                "shared resource edge/lookup budget exceeded",
            )
        })?;
        Ok(())
    }
    fn add(&mut self, resource: Resource, path: &[Step]) -> Result<(), Error> {
        self.tick(path)?;
        if self.seen.insert(resource) {
            self.pending.push(resource);
        }
        Ok(())
    }
    fn border(&mut self, id: u16, path: &[Step]) -> Result<(), Error> {
        if id != 0 {
            self.add(Resource::Border(id), path)?;
        } else {
            self.tick(path)?;
        }
        Ok(())
    }
    fn fill(&mut self, fill: &Fill, path: &[Step]) -> Result<(), Error> {
        if let Some(image) = &fill.image {
            self.add(Resource::Image(image.bin_data_id), path)?;
        }
        Ok(())
    }
    fn embedded(&mut self, embedded: bool, id: Option<u16>, path: &[Step]) -> Result<(), Error> {
        if embedded {
            let id = id.ok_or_else(|| {
                reject(
                    path,
                    "missingResource",
                    "embedded font has no resolved storage ID",
                )
            })?;
            self.add(Resource::Storage(id), path)?;
        }
        Ok(())
    }
    fn drain(&mut self, path: &[Step]) -> Result<(), Error> {
        while let Some(resource) = self.pending.pop() {
            let missing = || reject(path, "missingResource", format!("unresolved {resource:?}"));
            let info = &self.doc.doc_info;
            let absent = match resource {
                Resource::Border(id) => info.border_fills.len() < usize::from(id),
                Resource::Image(id) => {
                    crate::model::bin_data::content_index(&self.doc.bin_data_content, id).is_none()
                }
                _ => false,
            };
            if self.keep_missing && absent {
                self.seen.remove(&resource);
                continue;
            }
            match resource {
                Resource::Style(id) => {
                    let s = info.styles.get(usize::from(id)).ok_or_else(missing)?;
                    self.add(Resource::Style(s.next_style_id), path)?;
                    self.add(Resource::Para(s.para_shape_id), path)?;
                    self.add(Resource::Char(u32::from(s.char_shape_id)), path)?;
                }
                Resource::Para(id) => {
                    let p = info.para_shapes.get(usize::from(id)).ok_or_else(missing)?;
                    self.add(Resource::Tab(p.tab_def_id), path)?;
                    self.border(p.border_fill_id, path)?;
                    let id = if p.head_type == HeadType::Outline && p.numbering_id == 0 {
                        self.outline
                    } else {
                        p.numbering_id
                    };
                    // Zero is the built-in/no explicit definition, not index zero.
                    if id != 0 {
                        match p.head_type {
                            HeadType::Number | HeadType::Outline => {
                                self.add(Resource::Number(id), path)?
                            }
                            HeadType::Bullet => self.add(Resource::Bullet(id), path)?,
                            HeadType::None => {}
                        }
                    }
                }
                Resource::Char(id) => {
                    let c = info.char_shapes.get(id as usize).ok_or_else(missing)?;
                    self.border(c.border_fill_id, path)?;
                    for (language, id) in c.font_ids.iter().enumerate() {
                        self.add(Resource::Font(language, *id), path)?;
                    }
                }
                Resource::Font(language, id) => {
                    let f = info
                        .font_faces
                        .get(language)
                        .and_then(|fonts| fonts.get(usize::from(id)))
                        .ok_or_else(missing)?;
                    self.embedded(f.is_embedded, f.resolved_bin_data_id, path)?;
                    if let Some(s) = &f.subst_font {
                        self.embedded(s.is_embedded, s.resolved_bin_data_id, path)?;
                    }
                }
                Resource::Border(id) => {
                    let b = info
                        .border_fills
                        .get(usize::from(id) - 1)
                        .ok_or_else(missing)?;
                    self.fill(&b.fill, path)?;
                }
                Resource::Tab(id) => {
                    info.tab_defs.get(usize::from(id)).ok_or_else(missing)?;
                }
                Resource::Number(id) => {
                    let n = info
                        .numberings
                        .get(usize::from(id) - 1)
                        .ok_or_else(missing)?;
                    for head in &n.heads {
                        // HWP's signed -1 means use the paragraph character shape.
                        if head.char_shape_id != u32::MAX {
                            self.add(Resource::Char(head.char_shape_id), path)?;
                        }
                    }
                }
                Resource::Bullet(id) => {
                    let b = info.bullets.get(usize::from(id) - 1).ok_or_else(missing)?;
                    if b.char_shape_id != u32::MAX {
                        self.add(Resource::Char(b.char_shape_id), path)?;
                    }
                    if let Some(id) = b.image_reference() {
                        // HWPX 글머리표 그림에는 이 효과를 적을 값이 없다. 들이면 그 문서를 HWPX로 저장하지 못한다.
                        if b.raw_para_head.is_none() && b.image_data[2] == 3 {
                            return Err(reject(
                                path,
                                "unsupportedInput",
                                "picture bullet uses the 8x8 pattern effect",
                            ));
                        }
                        self.add(Resource::Image(id), path)?;
                    }
                }
                Resource::Image(id) => {
                    if id == 0 {
                        return Err(missing());
                    }
                    // Same ordinal-first lookup as renderer::layout::utils::find_bin_data_index.
                    // Content.id is a storage ID, so an in-range slot need not have id == ref.
                    if self.doc.bin_data_content.get(usize::from(id) - 1).is_none() {
                        self.storage(id, path)?;
                    }
                }
                Resource::Storage(id) => self.storage(id, path)?,
            }
        }
        Ok(())
    }
    fn storage(&mut self, id: u16, path: &[Step]) -> Result<(), Error> {
        // Charge each examined metadata entry, never call data.len/is_empty/load.
        for content in &self.doc.bin_data_content {
            self.tick(path)?;
            if id != 0 && content.id == id {
                return Ok(());
            }
        }
        Err(reject(
            path,
            "missingResource",
            format!("unresolved BinData storage ID {id}"),
        ))
    }
}
