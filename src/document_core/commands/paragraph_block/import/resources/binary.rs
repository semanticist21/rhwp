use super::{invalid, Meter, Resource, Resources};
use crate::{
    error::HwpError,
    model::{
        bin_data::{
            append_index, link_content_matches_record, link_slot, BinData, BinDataBytes,
            BinDataContent, BinDataType,
        },
        document::Document,
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

pub(super) fn prepare(
    result: &mut Resources,
    source: &Document,
    target: &Document,
    reachable: &BTreeSet<Resource>,
    meter: &mut Meter,
    byte_limit: usize,
) -> Result<(), HwpError> {
    let mut pool = Pool {
        source,
        target,
        meter,
        base: append_index(&target.bin_data_content, &target.doc_info.bin_data_list),
        remaining: byte_limit,
        source_map: BTreeMap::new(),
        target_bytes: BTreeMap::new(),
    };
    for &resource in reachable {
        let source_index = match resource {
            Resource::Image(id) => source
                .bin_data_content
                .get(id as usize - 1)
                .map(|_| id as usize - 1)
                .or_else(|| source.bin_data_content.iter().position(|c| c.id == id)),
            Resource::Storage(id) => source.bin_data_content.iter().position(|c| c.id == id),
            _ => continue,
        }
        .ok_or_else(|| invalid(format!("missing {resource:?}")))?;
        let (ordinal, storage) = pool.import(source_index, result)?;
        result.map.insert(
            resource,
            u32::from(if matches!(resource, Resource::Storage(_)) {
                storage
            } else {
                ordinal
            }),
        );
    }
    result.counts.binary_bytes_read = byte_limit - pool.remaining;
    Ok(())
}

struct Pool<'a> {
    source: &'a Document,
    target: &'a Document,
    meter: &'a mut Meter,
    /// 새로 덧붙일 자료의 첫 자리.
    base: usize,
    remaining: usize,
    source_map: BTreeMap<usize, (u16, u16)>,
    target_bytes: BTreeMap<usize, Arc<[u8]>>,
}

impl Pool<'_> {
    fn record(
        &mut self,
        document: &Document,
        content: &BinDataContent,
    ) -> Result<BinData, HwpError> {
        // DocInfo contains storage IDs; image references are a different namespace.
        let mut found = None;
        for record in &document.doc_info.bin_data_list {
            self.meter.tick()?;
            if record.storage_id == content.id {
                if found.is_some() {
                    return Err(invalid("ambiguous BinData storage metadata"));
                }
                found = Some(record);
            }
        }
        let record =
            found.ok_or_else(|| invalid(format!("missing metadata for storage {}", content.id)))?;
        if record.data_type == BinDataType::Link {
            return Err(invalid("linked BinData does not match its slot"));
        }
        self.meter.charge(record)?;
        let mut value = record.clone();
        value.raw_data = None;
        value.storage_id = 0; // only for semantic comparison, assigned before commit
        value.fill_hwp_attributes();
        Ok(value)
    }

    fn read(&mut self, content: &BinDataContent) -> Result<Arc<[u8]>, HwpError> {
        let bytes = content.data.load_limited_shared(self.remaining)
            .ok_or_else(|| invalid(format!("storage {}: binary byte budget exceeded, unavailable bytes, or resolver lacks bounded reads", content.id)))?;
        self.remaining -= bytes.len();
        Ok(bytes)
    }

    fn load(&mut self, content: &BinDataContent) -> Result<Arc<[u8]>, HwpError> {
        let bytes = self.read(content)?;
        if bytes.is_empty() {
            return Err(invalid(format!(
                "storage {} has empty binary payload",
                content.id
            )));
        }
        Ok(bytes)
    }

    /// 새로 덧붙일 자료의 순번. 저장 번호로도 쓴다.
    fn next_ordinal(&mut self, result: &Resources) -> Result<u16, HwpError> {
        // Appending both lists preserves every old ordinal; do not repair or reorder target entries.
        if self.base != self.target.doc_info.bin_data_list.len() {
            return Err(invalid("target BinData lists are not aligned for append"));
        }
        let ordinal = u16::try_from(self.base + result.binaries.len() + 1)
            .map_err(|_| invalid("image ordinal exceeds u16"))?;
        for id in self
            .target
            .bin_data_content
            .iter()
            .map(|c| c.id)
            .chain(
                self.target
                    .doc_info
                    .bin_data_list
                    .iter()
                    .map(|b| b.storage_id),
            )
            .chain(result.binaries.iter().map(|c| c.id))
        {
            self.meter.tick()?;
            if id == ordinal {
                return Err(invalid(
                    "new image ordinal collides with an existing storage ID",
                ));
            }
        }
        Ok(ordinal)
    }

    /// 연결 그림은 한컴처럼 연결한 채 들이고 경로를 지킨다. 원본이 읽어 둔 그림이 있으면 함께 들여 붙인 뒤에도
    /// 보인다. 읽어 둔 그림은 저장하지 않는다.
    fn import_link(
        &mut self,
        link: &BinData,
        content: &BinDataContent,
        result: &mut Resources,
    ) -> Result<(u16, u16), HwpError> {
        self.meter.charge(link)?;
        // 읽어 둔 바이트만 메모리에 있다. 읽지 못한 연결의 자리는 비어 있다.
        let bytes = match &content.data {
            BinDataBytes::Loaded(bytes) if bytes.is_empty() => None,
            _ => Some(self.load(content)?),
        };
        for (i, own) in self.target.doc_info.bin_data_list.iter().enumerate() {
            self.meter.tick()?;
            let ordinal = u16::try_from(i + 1).unwrap_or(0);
            if own.data_type == BinDataType::Link
                && (&own.abs_path, &own.rel_path) == (&link.abs_path, &link.rel_path)
                && self.target.external_image_content_index(ordinal).is_some()
                && (bytes.is_none() || self.target.external_image_loaded(ordinal))
            {
                result.counts.binaries_reused += 1;
                return Ok((ordinal, self.target.bin_data_content[i].id));
            }
        }
        let ordinal = self.next_ordinal(result)?;
        let mut record = link.clone();
        record.raw_data = None;
        record.storage_id = ordinal;
        result.delta.bin_data_list.push(record);
        result.binaries.push(match bytes {
            Some(bytes) => BinDataContent {
                id: ordinal,
                extension: content.extension.clone(),
                data: BinDataBytes::from_shared(bytes),
            },
            None => link_slot(),
        });
        result.counts.binaries_added += 1;
        Ok((ordinal, ordinal))
    }

    fn import(&mut self, index: usize, result: &mut Resources) -> Result<(u16, u16), HwpError> {
        if let Some(ids) = self.source_map.get(&index) {
            return Ok(*ids);
        }
        let content = &self.source.bin_data_content[index];
        self.meter.charge(&content.extension)?;
        // 연결 그림은 저장 번호가 없을 수 있어 레코드 순번으로 찾는다.
        let link = self.source.doc_info.bin_data_list.get(index);
        if let Some(link) = link.filter(|link| link_content_matches_record(content, index, link)) {
            let ids = self.import_link(link, content, result)?;
            self.source_map.insert(index, ids);
            return Ok(ids);
        }
        let mut record = self.record(self.source, content)?;
        let key = self.meter.key(&record)?;
        let bytes = self.load(content)?;
        let mut matched = None;
        for (i, target_content) in self.target.bin_data_content.iter().enumerate() {
            self.meter.tick()?;
            // Renderer resolves image ordinals first, HWPX writer uses storage IDs.
            // Only reuse an entry whose reference has the same meaning on both paths.
            if usize::from(target_content.id) != i + 1 {
                continue;
            }
            if content.extension != target_content.extension {
                continue;
            }
            // 이 문서가 읽어 둔 연결 그림은 넣은 그림과 같은 자료가 아니다.
            let own = self.target.doc_info.bin_data_list.get(i);
            if own.is_some_and(|own| own.data_type == BinDataType::Link) {
                continue;
            }
            let candidate = self.record(self.target, target_content)?;
            if self.meter.key(&candidate)? != key {
                continue;
            }
            let existing = if let Some(existing) = self.target_bytes.get(&i) {
                existing.clone()
            } else {
                // 자료가 없는 자리는 비어 있어 들일 그림과 같지 않다.
                let existing = self.read(target_content)?;
                self.target_bytes.insert(i, existing.clone());
                existing
            };
            if existing == bytes {
                matched = Some((i, target_content.id));
                break;
            }
        }
        if matched.is_none() {
            for (i, candidate) in result.binaries.iter().enumerate() {
                self.meter.tick()?;
                let mut metadata = result.delta.bin_data_list[i].clone();
                metadata.storage_id = 0;
                if candidate.extension == content.extension
                    && self.meter.key(&metadata)? == key
                    && candidate.data.load_limited_shared(bytes.len()).as_deref()
                        == Some(bytes.as_ref())
                {
                    matched = Some((self.base + i, candidate.id));
                    break;
                }
            }
        }
        let ids = if let Some((i, storage)) = matched {
            result.counts.binaries_reused += 1;
            (
                u16::try_from(i + 1).map_err(|_| invalid("image ordinal exceeds u16"))?,
                storage,
            )
        } else {
            let ordinal = self.next_ordinal(result)?;
            let storage = ordinal;
            record.storage_id = storage;
            result.delta.bin_data_list.push(record);
            result.binaries.push(BinDataContent {
                id: storage,
                extension: content.extension.clone(),
                data: BinDataBytes::from_shared(bytes),
            });
            result.counts.binaries_added += 1;
            (ordinal, storage)
        };
        self.source_map.insert(index, ids);
        Ok(ids)
    }
}
