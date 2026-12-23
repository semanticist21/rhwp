//! Reachable-only, detached resource delta. Existing target entries are never edited.
mod binary;
mod styles;

use super::super::{budget, invalid, validation::Resource};
use super::ImportParagraphBlockLimits;
use crate::document_core::commands::numbering_char_shape::map_para_head_char_refs;
use crate::{
    error::HwpError,
    model::{
        document::{DocInfo, Document},
        style::*,
    },
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ImportResourceCounts {
    pub added: usize,
    pub reused: usize,
    pub binaries_added: usize,
    pub binaries_reused: usize,
    pub metadata_bytes: usize,
    pub binary_bytes_read: usize,
}

pub(super) struct StyleShapes {
    pub para: Option<(u16, u16)>,
    pub chars: Option<(u32, u32)>,
}
pub(super) struct Resources {
    pub delta: DocInfo,
    pub binaries: Vec<crate::model::bin_data::BinDataContent>,
    pub map: BTreeMap<Resource, u32>,
    pub counts: ImportResourceCounts,
    pub style_shapes: BTreeMap<u8, StyleShapes>,
}

pub(super) struct Meter {
    left: usize,
    steps: usize,
}
impl Meter {
    pub fn tick(&mut self) -> Result<(), HwpError> {
        self.steps = self
            .steps
            .checked_sub(1)
            .ok_or_else(|| invalid("resource lookup budget exceeded"))?;
        Ok(())
    }
    pub fn charge<T: Serialize + ?Sized>(&mut self, value: &T) -> Result<(), HwpError> {
        self.tick()?;
        self.left -= budget::measure_value(value, self.left)?;
        Ok(())
    }
    pub fn key<T: Serialize>(&mut self, value: &T) -> Result<serde_json::Value, HwpError> {
        self.charge(value)?;
        let mut key = serde_json::to_value(value).map_err(|e| invalid(e.to_string()))?;
        if let Some(object) = key.as_object_mut() {
            object.remove("raw_data");
            canonical_font_reference(object);
            if let Some(substitute) = object
                .get_mut("subst_font")
                .and_then(serde_json::Value::as_object_mut)
            {
                canonical_font_reference(substitute);
            }
        }
        Ok(key)
    }
}

fn canonical_font_reference(object: &mut serde_json::Map<String, serde_json::Value>) {
    if object.get("is_embedded") == Some(&serde_json::Value::Bool(true))
        && object
            .get("resolved_bin_data_id")
            .is_some_and(serde_json::Value::is_number)
    {
        // Manifest spelling is source-local. The resolved target storage ID is the meaning.
        object.remove("bin_item_id_ref");
    }
}

/// 앞서 본 항목의 비교 키. 항목마다 한 번만 직렬화해 자원이 많은 문서도 견줄 수 있게 한다.
#[derive(Default)]
struct Seen {
    keys: std::collections::HashMap<String, usize>,
    count: usize,
}

/// Compare after references have been mapped. Checked ceilings precede append.
fn intern<T: Serialize>(
    existing: &[T],
    added: &mut Vec<T>,
    value: T,
    max_index: usize,
    meter: &mut Meter,
    counts: &mut ImportResourceCounts,
    seen: &mut Seen,
) -> Result<u32, HwpError> {
    for item in existing.iter().chain(added.iter()).skip(seen.count) {
        let key = meter.key(item)?.to_string();
        seen.keys.entry(key).or_insert(seen.count);
        seen.count += 1;
    }
    if let Some(&index) = seen.keys.get(&meter.key(&value)?.to_string()) {
        if index > max_index {
            return Err(invalid("reused resource ID exceeds encoding range"));
        }
        counts.reused += 1;
        return Ok(index as u32);
    }
    let index = existing
        .len()
        .checked_add(added.len())
        .ok_or_else(|| invalid("resource count overflow"))?;
    if index > max_index {
        return Err(invalid("new resource ID exceeds encoding range"));
    }
    added.push(value);
    counts.added += 1;
    Ok(index as u32)
}

/// 그림 글머리표가 가리키는 그림을 `id`로 바꾼다. 읽는 자리([`Bullet::image_reference`])와 HWPX 저장이 그대로
/// 다시 쓰는 원본 구간을 함께 고친다. 원본에 없던 그림(0)은 없는 채로 두어 글머리표 문자를 그린다.
fn set_bullet_image(bullet: &mut Bullet, id: u16) -> Result<(), HwpError> {
    // HWP는 그림 번호를 한 바이트에 담는다. 넘치는 번호를 들이면 HWP로 저장하지 못한다.
    let byte = u8::try_from(id)
        .map_err(|_| invalid("image bullet picture exceeds the 255th BinData entry"))?;
    let Some(raw) = &bullet.raw_para_head else {
        bullet.image_data[3] = byte;
        return Ok(());
    };
    const KEY: &str = "binaryItemIDRef=\"";
    let (before, rest) = raw
        .split_once(KEY)
        .filter(|(_, rest)| !rest.contains(KEY))
        .ok_or_else(|| invalid("image bullet picture reference is not unique"))?;
    let (_, after) = rest
        .split_once('"')
        .ok_or_else(|| invalid("image bullet picture reference is malformed"))?;
    bullet.raw_para_head = Some(format!("{before}{KEY}image{id}\"{after}"));
    bullet.image_bullet = i32::from(id);
    bullet.hwpx_image_without_ref = id == 0;
    Ok(())
}

impl Resources {
    pub fn id(&self, resource: Resource) -> Result<u32, HwpError> {
        self.map
            .get(&resource)
            .copied()
            .ok_or_else(|| invalid(format!("unmapped source {resource:?}")))
    }
    pub fn id16(&self, resource: Resource) -> Result<u16, HwpError> {
        u16::try_from(self.id(resource)?).map_err(|_| invalid(format!("{resource:?} exceeds u16")))
    }
    /// 문단 블록 검사는 원본에 없는 번호를 먼저 거절한다. 바탕쪽·클립보드 조각은 없는 테두리를 테두리 없음으로 둔다.
    pub fn border(&self, old: u16) -> Result<u16, HwpError> {
        let border = Resource::Border(old);
        if old == 0 || !self.map.contains_key(&border) {
            Ok(0)
        } else {
            self.id16(border)
        }
    }
    /// 원본에 없는 그림은 [`Self::border`]처럼 빈 그림으로 둔다.
    pub fn image(&self, old: u16) -> Result<u16, HwpError> {
        let image = Resource::Image(old);
        if self.map.contains_key(&image) {
            self.id16(image)
        } else {
            Ok(0)
        }
    }
    pub fn fill(&self, fill: &mut Fill) -> Result<(), HwpError> {
        if let Some(image) = &mut fill.image {
            image.bin_data_id = self.image(image.bin_data_id)?;
        }
        Ok(())
    }

    pub fn prepare(
        source: &Document,
        target: &Document,
        reachable: &BTreeSet<Resource>,
        outline: u16,
        limits: ImportParagraphBlockLimits,
        policy: Option<super::InsertStyles>,
    ) -> Result<Self, HwpError> {
        let mut result = Self {
            delta: DocInfo::default(),
            binaries: vec![],
            map: BTreeMap::new(),
            counts: ImportResourceCounts::default(),
            style_shapes: BTreeMap::new(),
        };
        let mut meter = Meter {
            left: limits.max_resource_metadata_bytes,
            steps: limits.block.max_document_nodes,
        };
        binary::prepare(
            &mut result,
            source,
            target,
            reachable,
            &mut meter,
            limits.max_binary_bytes,
        )?;
        // The non-style graph is acyclic: binary -> font/border/tab -> char ->
        // numbering/bullet -> paragraph. Styles are resolved separately as a graph.
        let mut seen: BTreeMap<(u8, usize), Seen> = BTreeMap::new();
        for phase in 0..5 {
            for &resource in reachable {
                meter.tick()?;
                let src = &source.doc_info;
                let dst = &target.doc_info;
                let index = match (phase, resource) {
                    (0, Resource::Font(language, id)) => {
                        meter.charge(&src.font_faces[language][id as usize])?;
                        let mut v = src.font_faces[language][id as usize].clone();
                        v.raw_data = None;
                        if v.is_embedded {
                            let mapped =
                                result
                                    .id16(Resource::Storage(v.resolved_bin_data_id.ok_or_else(
                                        || invalid("embedded font storage missing"),
                                    )?))?;
                            v.resolved_bin_data_id = Some(mapped);
                            v.bin_item_id_ref = format!("image{mapped}");
                        }
                        if let Some(sub) = &mut v.subst_font {
                            if sub.is_embedded {
                                let mapped = result.id16(Resource::Storage(
                                    sub.resolved_bin_data_id.ok_or_else(|| {
                                        invalid("embedded substitute font storage missing")
                                    })?,
                                ))?;
                                sub.resolved_bin_data_id = Some(mapped);
                                sub.bin_item_id_ref = format!("image{mapped}");
                            }
                        }
                        while result.delta.font_faces.len() <= language {
                            result.delta.font_faces.push(vec![]);
                        }
                        intern(
                            dst.font_faces.get(language).map_or(&[], Vec::as_slice),
                            &mut result.delta.font_faces[language],
                            v,
                            u16::MAX as usize,
                            &mut meter,
                            &mut result.counts,
                            seen.entry((0, language)).or_default(),
                        )?
                    }
                    (1, Resource::Border(id)) => {
                        meter.charge(&src.border_fills[id as usize - 1])?;
                        let mut v = src.border_fills[id as usize - 1].clone();
                        v.raw_data = None;
                        result.fill(&mut v.fill)?;
                        intern(
                            &dst.border_fills,
                            &mut result.delta.border_fills,
                            v,
                            u16::MAX as usize - 1,
                            &mut meter,
                            &mut result.counts,
                            seen.entry((1, 0)).or_default(),
                        )? + 1
                    }
                    (1, Resource::Tab(id)) => {
                        meter.charge(&src.tab_defs[id as usize])?;
                        let mut v = src.tab_defs[id as usize].clone();
                        v.raw_data = None;
                        intern(
                            &dst.tab_defs,
                            &mut result.delta.tab_defs,
                            v,
                            u16::MAX as usize,
                            &mut meter,
                            &mut result.counts,
                            seen.entry((2, 0)).or_default(),
                        )?
                    }
                    (2, Resource::Char(id)) => {
                        meter.charge(&src.char_shapes[id as usize])?;
                        let mut v = src.char_shapes[id as usize].clone();
                        v.raw_data = None;
                        for (language, font) in v.font_ids.iter_mut().enumerate() {
                            *font = result.id16(Resource::Font(language, *font))?;
                        }
                        v.border_fill_id = result.border(v.border_fill_id)?;
                        intern(
                            &dst.char_shapes,
                            &mut result.delta.char_shapes,
                            v,
                            u16::MAX as usize,
                            &mut meter,
                            &mut result.counts,
                            seen.entry((3, 0)).or_default(),
                        )?
                    }
                    (3, Resource::Number(id)) => {
                        let original = &src.numberings[id as usize - 1];
                        meter.charge(original)?;
                        let mut v = original.clone();
                        v.raw_data = None;
                        for h in &mut v.heads {
                            if h.char_shape_id != u32::MAX {
                                h.char_shape_id = result.id(Resource::Char(h.char_shape_id))?;
                            }
                        }
                        // HWPX 원본 수준 구간은 저장 때 그대로 다시 쓰므로 그 안의 글자 모양
                        // 참조도 대상 ID로 바꾼다. 읽은 수준 값과 다른 참조는 고치지 않고 거부한다.
                        if let Some(raw) = &original.raw_para_heads {
                            let mapped = v.heads;
                            let raw = map_para_head_char_refs(raw, |level, old| {
                                let index = level.checked_sub(1)?;
                                (original.heads.get(index)?.char_shape_id == old)
                                    .then_some(mapped[index].char_shape_id)
                            })
                            .ok_or_else(|| {
                                invalid(format!(
                                    "Number({id}): HWPX paraHead charPrIDRef differs from the parsed levels"
                                ))
                            })?;
                            v.raw_para_heads = Some(raw);
                        }
                        intern(
                            &dst.numberings,
                            &mut result.delta.numberings,
                            v,
                            u16::MAX as usize - 1,
                            &mut meter,
                            &mut result.counts,
                            seen.entry((4, 0)).or_default(),
                        )? + 1
                    }
                    (3, Resource::Bullet(id)) => {
                        let original = &src.bullets[id as usize - 1];
                        meter.charge(original)?;
                        let mut v = original.clone();
                        v.raw_data = None;
                        if v.char_shape_id != u32::MAX {
                            v.char_shape_id = result.id(Resource::Char(v.char_shape_id))?;
                        }
                        if let Some(id) = original.image_reference() {
                            let id = result.image(id)?;
                            set_bullet_image(&mut v, id)?;
                        }
                        if let Some(raw) = &v.raw_para_head {
                            let mapped = v.char_shape_id;
                            let raw = map_para_head_char_refs(raw, |_, old| {
                                (original.char_shape_id == old).then_some(mapped)
                            })
                            .ok_or_else(|| {
                                invalid(format!(
                                    "Bullet({id}): HWPX paraHead charPrIDRef differs from the parsed bullet"
                                ))
                            })?;
                            v.raw_para_head = Some(raw);
                        }
                        intern(
                            &dst.bullets,
                            &mut result.delta.bullets,
                            v,
                            u16::MAX as usize - 1,
                            &mut meter,
                            &mut result.counts,
                            seen.entry((5, 0)).or_default(),
                        )? + 1
                    }
                    (4, Resource::Para(id)) => {
                        meter.charge(&src.para_shapes[id as usize])?;
                        let mut v = src.para_shapes[id as usize].clone();
                        v.raw_data = None;
                        v.tab_def_id = result.id16(Resource::Tab(v.tab_def_id))?;
                        v.border_fill_id = result.border(v.border_fill_id)?;
                        let old = if v.head_type == HeadType::Outline && v.numbering_id == 0 {
                            outline
                        } else {
                            v.numbering_id
                        };
                        if old != 0 {
                            v.numbering_id = match v.head_type {
                                HeadType::Number | HeadType::Outline => {
                                    result.id16(Resource::Number(old))?
                                }
                                HeadType::Bullet => result.id16(Resource::Bullet(old))?,
                                HeadType::None => v.numbering_id,
                            };
                        }
                        intern(
                            &dst.para_shapes,
                            &mut result.delta.para_shapes,
                            v,
                            u16::MAX as usize,
                            &mut meter,
                            &mut result.counts,
                            seen.entry((6, 0)).or_default(),
                        )?
                    }
                    _ => continue,
                };
                result.map.insert(resource, index);
            }
        }
        styles::prepare(
            &mut result,
            &source.doc_info,
            &target.doc_info,
            reachable,
            &mut meter,
            policy,
        )?;
        result.counts.metadata_bytes = limits.max_resource_metadata_bytes - meter.left;
        Ok(result)
    }

    /// Reserve on target before any semantic mutation; capacity changes are not document edits.
    pub fn reserve(&self, target: &mut Document) -> Result<(), HwpError> {
        let d = &mut target.doc_info;
        let s = &self.delta;
        macro_rules! reserve { ($($field:ident),*) => { $(d.$field.try_reserve(s.$field.len()).map_err(|_| invalid("resource destination allocation failed"))?;)* }; }
        reserve!(
            bin_data_list,
            border_fills,
            char_shapes,
            tab_defs,
            numberings,
            bullets,
            para_shapes,
            styles
        );
        d.font_faces
            .try_reserve(s.font_faces.len().saturating_sub(d.font_faces.len()))
            .map_err(|_| invalid("font slot allocation failed"))?;
        for (dst, src) in d.font_faces.iter_mut().zip(&s.font_faces) {
            dst.try_reserve(src.len())
                .map_err(|_| invalid("font allocation failed"))?;
        }
        target
            .bin_data_content
            .try_reserve(self.binaries.len())
            .map_err(|_| invalid("binary destination allocation failed"))?;
        Ok(())
    }

    pub fn commit(self, target: &mut Document) {
        let d = &mut target.doc_info;
        let s = self.delta;
        macro_rules! append { ($($field:ident),*) => { $(d.$field.extend(s.$field);)* }; }
        append!(
            bin_data_list,
            border_fills,
            char_shapes,
            tab_defs,
            numberings,
            bullets,
            para_shapes,
            styles
        );
        for (language, fonts) in s.font_faces.into_iter().enumerate() {
            if let Some(dst) = d.font_faces.get_mut(language) {
                dst.extend(fonts);
            } else {
                d.font_faces.push(fonts);
            }
        }
        d.bullet_count = d.bullets.len() as u32;
        d.raw_stream_dirty = true;
        target.bin_data_content.extend(self.binaries);
    }
}
