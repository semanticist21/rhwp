//! 로드 조판 상태가 실제로 복원됐을 때 역사적인 재조판 표식만 해제한다.

use std::sync::Arc;

use super::{DocumentCore, TableTextReflowKey};
use crate::model::control::Control;
use crate::model::document::{DocInfo, Document, Section};
use crate::model::paragraph::{CharShapeRef, LineSeg, Paragraph, SpaceMetric};
use crate::model::raw_provenance::{
    bytes_digest, doc_info_model_digest, record_digest, section_model_digest,
};
use crate::model::shape::{Caption, ShapeObject};
use crate::model::table::TablePageBreak;
use crate::renderer::layout::LayoutEngine;

struct LoadedSection {
    body: Vec<BodyOrigin>,
    model: [u8; 32],
    persistence: [u8; 32],
    characters: usize,
    text_fingerprint: [u8; 32],
    // 후보를 줄이는 힌트다. 이 수치만으로 원본 복원을 판정하지 않는다.
    cell_text_delta: Option<i128>,
    text_delta: [u8; 32],
    source_stream: Option<(Vec<u8>, [u8; 32])>,
    restore_pending: bool,
}

pub(crate) struct LoadedFrames {
    doc_info: [u8; 32],
    sections: Vec<LoadedSection>,
}

#[derive(Default)]
struct PersistenceInputs<'a> {
    paragraphs: Vec<(bool, bool, Option<&'a [i32]>)>,
    characters: usize,
    text_fingerprint: [u8; 32],
}

fn mix_text_fingerprint(target: &mut [u8; 32], value: &[u8; 32]) {
    for (target, value) in target.iter_mut().zip(value) {
        *target ^= value;
    }
}

impl<'a> PersistenceInputs<'a> {
    fn visit_with_storage<S: crate::storage::Storage>(
        &mut self,
        paragraphs: &'a [Paragraph],
        storage: &S,
    ) -> Result<(), S::Error> {
        for paragraph in paragraphs {
            storage.push(
                &mut self.paragraphs,
                (
                    paragraph.stored_text_partition_dirty,
                    paragraph.cell_format_vpos_dirty,
                    paragraph.source_line_seg_vertical_pos.as_deref(),
                ),
            )?;
            self.characters += paragraph.text.chars().count();
            mix_text_fingerprint(
                &mut self.text_fingerprint,
                &bytes_digest(paragraph.text.as_bytes()),
            );
            for control in &paragraph.controls {
                match control {
                    Control::Table(table) => {
                        for cell in &table.cells {
                            self.visit_with_storage(&cell.paragraphs, storage)?;
                        }
                        self.caption_with_storage(table.caption.as_ref(), storage)?;
                    }
                    Control::Picture(picture) => {
                        self.caption_with_storage(picture.caption.as_ref(), storage)?
                    }
                    Control::Equation(picture) => {
                        self.caption_with_storage(picture.caption.as_ref(), storage)?
                    }
                    Control::Shape(shape) => self.shape_with_storage(shape, storage)?,
                    Control::Header(header) => {
                        self.visit_with_storage(&header.paragraphs, storage)?
                    }
                    Control::Footer(footer) => {
                        self.visit_with_storage(&footer.paragraphs, storage)?
                    }
                    Control::Footnote(note) => {
                        self.visit_with_storage(&note.paragraphs, storage)?
                    }
                    Control::Endnote(note) => self.visit_with_storage(&note.paragraphs, storage)?,
                    Control::HiddenComment(comment) => {
                        self.visit_with_storage(&comment.paragraphs, storage)?
                    }
                    Control::Field(field) => {
                        self.visit_with_storage(&field.memo_paragraphs, storage)?
                    }
                    Control::SectionDef(definition) => {
                        for master in &definition.master_pages {
                            self.visit_with_storage(&master.paragraphs, storage)?;
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    fn caption_with_storage<S: crate::storage::Storage>(
        &mut self,
        caption: Option<&'a Caption>,
        storage: &S,
    ) -> Result<(), S::Error> {
        if let Some(caption) = caption {
            self.visit_with_storage(&caption.paragraphs, storage)?;
        }
        Ok(())
    }

    fn shape_with_storage<S: crate::storage::Storage>(
        &mut self,
        shape: &'a ShapeObject,
        storage: &S,
    ) -> Result<(), S::Error> {
        if let Some(drawing) = shape.drawing() {
            if let Some(textbox) = &drawing.text_box {
                self.visit_with_storage(&textbox.paragraphs, storage)?;
            }
            self.caption_with_storage(drawing.caption.as_ref(), storage)?;
        }
        match shape {
            ShapeObject::Picture(picture) => {
                self.caption_with_storage(picture.caption.as_ref(), storage)?
            }
            ShapeObject::Group(group) => {
                for child in &group.children {
                    self.shape_with_storage(child, storage)?;
                }
                self.caption_with_storage(group.caption.as_ref(), storage)?;
            }
            ShapeObject::Chart(chart) => {
                self.caption_with_storage(chart.caption.as_ref(), storage)?
            }
            ShapeObject::Ole(ole) => self.caption_with_storage(ole.caption.as_ref(), storage)?,
            _ => {}
        }
        Ok(())
    }

    fn section(section: &'a Section) -> Self {
        match Self::section_with_storage(section, &crate::storage::Unbounded) {
            Ok(value) => value,
            Err(never) => match never {},
        }
    }
    fn section_with_storage<S: crate::storage::Storage>(
        section: &'a Section,
        storage: &S,
    ) -> Result<Self, S::Error> {
        let mut inputs = Self::default();
        inputs.visit_with_storage(&section.paragraphs, storage)?;
        for master in &section.section_def.master_pages {
            inputs.visit_with_storage(&master.paragraphs, storage)?;
        }
        Ok(inputs)
    }
}

impl LoadedFrames {
    fn capture(document: &Document) -> Self {
        match Self::capture_with_storage(document, &crate::storage::Unbounded) {
            Ok(value) => value,
            Err(never) => match never {},
        }
    }
    fn capture_with_storage<S: crate::storage::Storage>(
        document: &Document,
        storage: &S,
    ) -> Result<Self, S::Error> {
        Ok(Self {
            doc_info: doc_info_model_digest(&document.doc_info, &document.doc_properties),
            sections: storage.try_collect(document.sections.iter().map(|section| {
                let inputs = PersistenceInputs::section_with_storage(section, storage)?;
                Ok(LoadedSection {
                    body: Vec::new(),
                    model: section_model_digest(section),
                    persistence: record_digest(&inputs.paragraphs),
                    characters: inputs.characters,
                    text_fingerprint: inputs.text_fingerprint,
                    cell_text_delta: Some(0),
                    text_delta: [0; 32],
                    source_stream: None,
                    restore_pending: false,
                })
            }))?,
        })
    }

    fn note_cell_edit(
        &mut self,
        section: usize,
        old_chars: usize,
        new_chars: usize,
        old_text: &[u8; 32],
        new_text: &[u8; 32],
    ) -> bool {
        let Some(source) = self.sections.get_mut(section) else {
            return false;
        };
        source.cell_text_delta = source
            .cell_text_delta
            .and_then(|delta| delta.checked_add(new_chars as i128 - old_chars as i128));
        source.restore_pending = false;
        mix_text_fingerprint(&mut source.text_delta, old_text);
        mix_text_fingerprint(&mut source.text_delta, new_text);
        // 같은 길이의 IME 교체도 편집 문단의 지문만 갱신한다. 이 XOR는 순서·
        // 소유를 입증하지 않으며, 일치한 후보의 전체 모델 digest로 최종 판정한다.
        new_chars <= old_chars && source.cell_text_delta == Some(0) && source.text_delta == [0; 32]
    }

    fn matches(&self, document: &Document, section: usize) -> bool {
        let Some(source) = self.sections.get(section) else {
            return false;
        };
        let Some(current) = document.sections.get(section) else {
            return false;
        };
        source.model == section_model_digest(current)
            && self.doc_info == doc_info_model_digest(&document.doc_info, &document.doc_properties)
            && source.persistence == record_digest(&PersistenceInputs::section(current).paragraphs)
    }
}

/// 본문·칸·글상자·머리말·주석의 모든 표에 불러온 때의 지문을 적는다.
fn capture_table_frames(paragraphs: &mut [Paragraph]) {
    use crate::model::identity::walk::{walk, Node};
    walk(paragraphs, |node| {
        if let Node::Control(Control::Table(table)) = node {
            table.capture_loaded_frame();
        }
        Ok(())
    })
    .expect("표 지문은 실패하지 않는다");
    // 첫 쪽 조각의 높이로 저장하는 것은 본문에 놓인 표뿐이다(`saved_table_heights`).
    for control in paragraphs.iter_mut().flat_map(|para| &mut para.controls) {
        if let Control::Table(table) = control {
            table.loaded_split = !table.common.treat_as_char
                && table.layout_page_break() == TablePageBreak::RowBreak
                && LayoutEngine::stored_row_boxes_exceed_object_frame(table);
        }
    }
}

impl DocumentCore {
    /// 모든 표를 불러온 그대로로 적는다. 쪽을 나누기 전에 적어야 저장된 높이를 다시 정하지 않는다.
    pub(crate) fn capture_loaded_table_frames(&mut self) {
        for section in &mut self.document.sections {
            capture_table_frames(&mut section.paragraphs);
            for master in &mut section.section_def.master_pages {
                capture_table_frames(&mut master.paragraphs);
            }
        }
    }

    /// 로드 픽스업·첫 페이지 구성 또는 명시적인 문서 교체를 완료한 지점만 호출한다.
    pub(crate) fn capture_loaded_source_frames(&mut self) {
        match self.capture_loaded_source_frames_with_storage(&crate::storage::Unbounded) {
            Ok(()) => (),
            Err(never) => match never {},
        }
    }
    pub(crate) fn capture_loaded_source_frames_with_storage<S: crate::storage::Storage>(
        &mut self,
        storage: &S,
    ) -> Result<(), S::Error> {
        self.capture_loaded_table_frames();
        self.render_normalization.loaded_frames =
            Some(LoadedFrames::capture_with_storage(&self.document, storage)?);
        // [#8941] 같은 "불러온 원본" 시점에 참조 없는 BinData 도 기록한다.
        self.loaded_unreferenced_bin_data =
            crate::document_core::commands::bin_data_prune::unreferenced_bin_data_retention_keys(
                &mut self.document,
            )
            .into();
        self.split_when_loaded = self.split_body_tables();
        Ok(())
    }

    /// 스냅샷 등 전체 파생 상태 재구성은 저비용 후보 힌트도 현재 원본에 동기화한다.
    pub(crate) fn sync_loaded_frame_text_balance(&mut self) {
        let Some(frames) = &mut self.render_normalization.loaded_frames else {
            return;
        };
        for (source, current) in frames.sections.iter_mut().zip(&self.document.sections) {
            let inputs = PersistenceInputs::section(current);
            source.cell_text_delta = Some(inputs.characters as i128 - source.characters as i128);
            source.text_delta = inputs.text_fingerprint;
            mix_text_fingerprint(&mut source.text_delta, &source.text_fingerprint);
            source.restore_pending = false;
        }
    }

    pub(crate) fn restore_loaded_frames_after_cell_text_edit(
        &mut self,
        section: usize,
        old_chars: usize,
        new_chars: usize,
        old_text: [u8; 32],
        new_text: [u8; 32],
    ) -> bool {
        let Some(frames) = &mut self.render_normalization.loaded_frames else {
            return false;
        };
        let candidate = frames.note_cell_edit(section, old_chars, new_chars, &old_text, &new_text);
        let saved_stream = frames
            .sections
            .get(section)
            .is_some_and(|source| source.source_stream.is_some());
        if !candidate
            || !(saved_stream
                || self.document.sections[section].raw_stream.is_some()
                || self
                    .render_normalization
                    .text_reflowed_tables
                    .has_cell_text())
        {
            return false;
        }
        if !frames.matches(&self.document, section) {
            return false;
        }
        frames.sections[section].restore_pending = true;
        // 구역 전체가 원래 모델·스타일·저장 캐시 계약으로 돌아왔다. 다른 구역과
        // 아직 실제 변경이 남은 모델은 이 판정으로 해제하지 않는다.
        let mut changed = false;
        for paragraph in &self.document.sections[section].paragraphs {
            for control in &paragraph.controls {
                if let Control::Table(table) = control {
                    changed |= self
                        .render_normalization
                        .text_reflowed_tables
                        .restore_cell_text(&TableTextReflowKey::from_table(table));
                }
            }
        }
        // raw 캐시 복원은 렌더 경로의 변경이다. 줄 프레임·유닛 점유가 그대로인
        // 편집까지 cellFlowChanged로 승격해 owner 전체를 재구성하지 않는다.
        changed
    }

    /// 개체 편집도 원본 모델·스타일·저장 프레임이 모두 복원됐을 때만 로드 캐시를 돌린다.
    /// offset만 복원한 뒤 구역을 영구적인 편집 상태로 남기면, 관계없는 표의 저장 높이까지
    /// 다시 해석되어 Undo 전후 표시 위치가 달라질 수 있다.
    pub(crate) fn finish_loaded_source_cache_after_object_edit(&mut self, section: usize) {
        let restored = self
            .render_normalization
            .loaded_frames
            .as_ref()
            .is_some_and(|frames| frames.matches(&self.document, section));
        if let Some(source) = self
            .render_normalization
            .loaded_frames
            .as_mut()
            .and_then(|frames| frames.sections.get_mut(section))
        {
            source.restore_pending = restored;
        }
        self.finish_loaded_source_cache_after_cell_edit(section, true);
    }

    /// 기존 무효화 지점에서 원본 raw 캐시를 복사하지 않고 이동해 보존한다.
    /// 모델·DocInfo·저장 guard 복원을 입증한 같은 명령만 원래 봉인과 대조해 되돌린다.
    pub(crate) fn finish_loaded_source_cache_after_cell_edit(
        &mut self,
        section: usize,
        render_reset: bool,
    ) -> bool {
        let current = &mut self.document.sections[section];
        let had_source_cache = current.raw_stream.is_some();
        if let Some(source) = self
            .render_normalization
            .loaded_frames
            .as_mut()
            .and_then(|frames| frames.sections.get_mut(section))
        {
            if source.restore_pending {
                source.restore_pending = false;
                let valid_current = current.raw_stream.as_ref().is_some_and(|raw| {
                    current.raw_provenance.as_ref().is_some_and(|seal| {
                        seal.model_digest == source.model && bytes_digest(raw) == seal.raw_digest
                    })
                });
                if valid_current {
                    source.source_stream = None;
                } else {
                    current.raw_stream = None;
                    let valid_saved = source.source_stream.as_ref().is_some_and(|(_, digest)| {
                        current.raw_provenance.as_ref().is_some_and(|seal| {
                            seal.model_digest == source.model && seal.raw_digest == *digest
                        })
                    });
                    if valid_saved {
                        current.raw_stream = source.source_stream.take().map(|(bytes, _)| bytes);
                    }
                }
            } else if let Some(raw) = current.raw_stream.take() {
                if source.source_stream.is_none() {
                    if let Some(seal) = &current.raw_provenance {
                        if seal.model_digest == source.model
                            && bytes_digest(&raw) == seal.raw_digest
                        {
                            source.source_stream = Some((raw, seal.raw_digest));
                        }
                    }
                }
            }
        } else {
            current.raw_stream = None;
        }
        let source_cache_restored = !had_source_cache && current.raw_stream.is_some();
        if render_reset {
            self.layout_engine.clear_layout_caches();
            self.recompose_section(section);
        }
        source_cache_restored
    }
}

/// 새 글을 지우면 같은 본문으로 돌아와도 재조판만으로는 파일에 있던 임의의
/// 줄 나눔·쪽 원점·빈 줄을 되찾을 수 없다. 바뀐 문단의 줄과 뒤 줄의 좌표만 기억한다.
struct BodyOrigin {
    index: usize,
    bytes: usize,
    model: [u8; 32],
    lines: Vec<LineSeg>,
    shapes: Vec<CharShapeRef>,
    styles: [u8; 32],
    following: Arc<FollowingLines>,
    band_sources: Vec<(usize, Vec<i32>, bool)>,
    axis_shift: u32,
    spaces: Vec<(u32, i16)>,
    metrics: Vec<(u32, SpaceMetric)>,
    fill: usize,
    source: Option<Vec<i32>>,
    rebuilt: bool,
    mask: u32,
    count: u32,
    records: usize,
}

// 그림 둘레는 편집하며 폭과 기준선도 바뀐다.
#[derive(Clone)]
enum FollowingLines {
    Positions(Vec<i32>),
    Frames(Vec<LineSeg>),
}

impl BodyOrigin {
    fn retained_bytes(&self) -> usize {
        use std::mem::size_of_val;
        let following = match self.following.as_ref() {
            FollowingLines::Positions(v) => size_of_val(v.as_slice()),
            FollowingLines::Frames(v) => size_of_val(v.as_slice()),
        };
        following.div_ceil(Arc::strong_count(&self.following))
            + size_of_val(self.band_sources.as_slice())
            + self
                .band_sources
                .iter()
                .map(|(_, source, _)| size_of_val(source.as_slice()))
                .sum::<usize>()
            + size_of_val(self.lines.as_slice())
            + size_of_val(self.shapes.as_slice())
            + size_of_val(self.spaces.as_slice())
            + size_of_val(self.metrics.as_slice())
            + self.source.as_deref().map_or(0, size_of_val)
    }
}

fn body_styles(info: &DocInfo, para: &Paragraph, shapes: &[CharShapeRef]) -> [u8; 32] {
    record_digest(&(
        info.para_shapes.get(para.para_shape_id as usize),
        shapes
            .iter()
            .map(|r| info.char_shapes.get(r.char_shape_id as usize))
            .collect::<Vec<_>>(),
    ))
}

impl DocumentCore {
    pub(crate) fn remember_body_origin(&mut self, section: usize, index: usize) {
        let Some(loaded) = self
            .render_normalization
            .loaded_frames
            .as_mut()
            .and_then(|frames| frames.sections.get_mut(section))
        else {
            return;
        };
        let section = &self.document.sections[section];
        let para = &section.paragraphs[index];
        if para.text.is_empty()
            || para.stored_text_partition_is_dirty()
            || loaded.body.last().is_some_and(|o| o.index == index)
        {
            return;
        }
        let band = para.layout_float_band
            || para
                .controls
                .iter()
                .any(crate::renderer::composer::control_owns_edited_band);
        let following = section.paragraphs[index + 1..]
            .iter()
            .flat_map(|p| &p.line_segs);
        // 두 문단을 오가며 타자해도 뒤쪽 줄이 그대로라면 좌표를 한 번만 보관한다.
        let following = loaded
            .body
            .iter()
            .rev()
            .find(|o| o.index == index)
            .filter(|o| match o.following.as_ref() {
                FollowingLines::Frames(v) => band && following.clone().eq(v),
                FollowingLines::Positions(v) => {
                    !band && following.clone().map(|l| &l.vertical_pos).eq(v)
                }
            })
            .map(|o| Arc::clone(&o.following))
            .unwrap_or_else(|| {
                Arc::new(if band {
                    FollowingLines::Frames(following.cloned().collect())
                } else {
                    FollowingLines::Positions(following.map(|l| l.vertical_pos).collect())
                })
            });
        loaded.body.push(BodyOrigin {
            index,
            bytes: para.text.len(),
            // 봉인과 스트림이 남은 원본은 읽을 때 계산한 값으로 빠르게 거른다.
            // 복원할 때는 항상 실제 구역을 다시 검사한다.
            model: if section.raw_stream.is_some()
                && section
                    .raw_provenance
                    .as_ref()
                    .is_some_and(|seal| seal.model_digest == loaded.model)
            {
                loaded.model
            } else {
                section_model_digest(section)
            },
            lines: para.line_segs.clone(),
            shapes: para.char_shapes.clone(),
            styles: body_styles(&self.document.doc_info, para, &para.char_shapes),
            following,
            // 그림 옆 줄을 다시 짜면 저장 좌표의 출처도 사라진다. 출처가 필요한
            // 혼합 구역에서는 이를 돌려야 HWPX로 저장할 때 해당 줄이 빠지지 않는다.
            band_sources: if band {
                section
                    .paragraphs
                    .iter()
                    .enumerate()
                    .skip(index + 1)
                    .filter_map(|(i, p)| {
                        Some((
                            i,
                            p.source_line_seg_vertical_pos.clone()?,
                            p.rebuilt_source_line_frame,
                        ))
                    })
                    .collect()
            } else {
                Vec::new()
            },
            axis_shift: para.hwpx_axis_shift,
            spaces: para.hwp3_saved_space_corrections.clone(),
            metrics: para.layout_space_metrics.clone(),
            fill: para.layout_only_fill_lines,
            source: para.source_line_seg_vertical_pos.clone(),
            rebuilt: para.rebuilt_source_line_frame,
            mask: para.control_mask,
            count: para.char_count,
            records: para.ctrl_data_records.len(),
        });
        // 큰 구역은 바로 전 입력 하나를 남기고, 그 이전 줄 기록부터 비운다.
        const MAX_BODY_HISTORY_BYTES: usize = 8 * 1024 * 1024;
        while loaded.body.len() > 1
            && (loaded.body.len() > Self::MAX_SNAPSHOTS
                || loaded
                    .body
                    .iter()
                    .map(BodyOrigin::retained_bytes)
                    .sum::<usize>()
                    > MAX_BODY_HISTORY_BYTES)
        {
            loaded.body.remove(0);
        }
    }

    pub(crate) fn restore_body_origin(&mut self, section: usize, index: usize) -> bool {
        let Some(loaded) = self
            .render_normalization
            .loaded_frames
            .as_mut()
            .and_then(|frames| frames.sections.get_mut(section))
        else {
            return false;
        };
        let current = &mut self.document.sections[section];
        let para = &current.paragraphs[index];
        let Some(slot) = loaded
            .body
            .iter()
            .rposition(|o| o.index == index && o.bytes == para.text.len())
        else {
            return false;
        };
        let origin = &mut loaded.body[slot];
        // 나누고 다시 합치면 내용이 같은 구역도 머리 레코드가 재계산되고 빈 CTRL_DATA
        // 자리가 추가된다. 실제 레코드와 본문·개체·서식의 변경은 절대 덮어쓰지 않는다.
        // 나눌 때 새 문단에 상속한 모양이 합친 뒤 불필요한 경계로 남을 수 있다.
        // UTF-16 위치별로 실제로 적용되는 모양이 같은 경우에만 원래 경계를 돌린다.
        fn changes(shapes: &[CharShapeRef]) -> impl Iterator<Item = (u32, u32)> + '_ {
            shapes
                .iter()
                .enumerate()
                .filter(|(i, r)| *i == 0 || r.char_shape_id != shapes[*i - 1].char_shape_id)
                .map(|(_, r)| (r.start_pos, r.char_shape_id))
        }
        if !changes(&para.char_shapes).eq(changes(&origin.shapes))
            || body_styles(&self.document.doc_info, para, &origin.shapes) != origin.styles
        {
            return false;
        }
        let n = para.ctrl_data_records.len();
        if n < origin.records
            || para.ctrl_data_records[origin.records..]
                .iter()
                .any(Option::is_some)
            || current.paragraphs[index + 1..]
                .iter()
                .map(|p| p.line_segs.len())
                .sum::<usize>()
                != match origin.following.as_ref() {
                    FollowingLines::Positions(v) => v.len(),
                    FollowingLines::Frames(v) => v.len(),
                }
        {
            return false;
        }
        let swap = |current: &mut Section, origin: &mut BodyOrigin| {
            let para = &mut current.paragraphs[index];
            std::mem::swap(&mut para.line_segs, &mut origin.lines);
            std::mem::swap(&mut para.char_shapes, &mut origin.shapes);
            std::mem::swap(&mut para.char_count, &mut origin.count);
            std::mem::swap(&mut para.control_mask, &mut origin.mask);
            std::mem::swap(&mut para.hwpx_axis_shift, &mut origin.axis_shift);
            let following = current.paragraphs[index + 1..]
                .iter_mut()
                .flat_map(|p| &mut p.line_segs);
            match Arc::make_mut(&mut origin.following) {
                FollowingLines::Positions(v) => {
                    for (line, pos) in following.zip(v) {
                        std::mem::swap(&mut line.vertical_pos, pos);
                    }
                }
                FollowingLines::Frames(v) => {
                    for (line, frame) in following.zip(v) {
                        std::mem::swap(line, frame);
                    }
                }
            }
        };
        current.paragraphs[index]
            .ctrl_data_records
            .truncate(origin.records);
        // 대조 중 임시로 분리한 줄은 실패하면 원래 공유본으로 되돌린다.
        let shared =
            (Arc::strong_count(&origin.following) > 1).then(|| Arc::clone(&origin.following));
        swap(current, origin);
        if section_model_digest(current) != origin.model {
            swap(current, origin);
            if let Some(shared) = shared {
                origin.following = shared;
            }
            current.paragraphs[index].ctrl_data_records.resize(n, None);
            return false;
        }
        let para = &mut current.paragraphs[index];
        para.source_line_seg_vertical_pos = origin.source.take();
        para.rebuilt_source_line_frame = origin.rebuilt;
        para.hwp3_saved_space_corrections = std::mem::take(&mut origin.spaces);
        para.layout_space_metrics = std::mem::take(&mut origin.metrics);
        para.layout_only_fill_lines = origin.fill;
        para.stored_text_partition_dirty = false;
        for (i, positions, rebuilt) in std::mem::take(&mut origin.band_sources) {
            let following = &mut current.paragraphs[i];
            following.source_line_seg_vertical_pos = Some(positions);
            following.rebuilt_source_line_frame = rebuilt;
        }
        loaded.body.truncate(slot);
        self.recompose_section(section);
        self.paginate_if_needed();
        true
    }
}
