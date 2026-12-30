//! 파일 안에 있어도 풀 수 없는 그림·개체를 없는 자료로 다룬다.
//!
//! 그림은 화면이나 저장에 쓸 때 풀기 때문에(#2263) 그대로 두면 빈 틀만 보이고, 원본에 덮어써도 막지 못한다.
//! 화면에 나오는 자료만 확인한다. 보이지 않는 그림이 깨진 문서는 저장해도 그 바이트를 옮기므로 알리지 않는다.

use std::collections::BTreeSet;

use super::{cfb_reader, partial_read};
use crate::model::bin_data::{
    content_index, missing_slot, BinDataBytes, BinDataResolver, MAX_BIN_DATA_BYTES,
};
use crate::model::document::Document;
use crate::model::style::HeadType;

/// 화면에 나오는데 풀 수 없는 자료를 알리고 자료가 없는 자리로 바꾼다.
pub(super) fn drop_seen(doc: &mut Document) {
    let mut seen = BTreeSet::new();
    crate::document_core::visit_seen_bin_data_refs(doc, &mut |id| {
        seen.insert(id);
    });
    // 테두리/배경과 글머리표는 쓰지 않는 모양도 목록에 남아 있다.
    let info = &doc.doc_info;
    if info.border_fills.iter().any(|f| f.fill.image.is_some()) {
        let used = crate::document_core::used_border_fills(doc);
        let fills = (1..).zip(&info.border_fills);
        seen.extend(
            fills
                .filter(|(number, _)| used.contains(number))
                .filter_map(|(_, fill)| Some(fill.fill.image.as_ref()?.bin_data_id)),
        );
    }
    let used_bullets: BTreeSet<u16> = (info.para_shapes.iter())
        .filter(|shape| shape.head_type == HeadType::Bullet)
        .map(|shape| shape.numbering_id)
        .collect();
    let bullets = (1..).zip(&info.bullets);
    seen.extend(
        bullets
            .filter(|(number, _)| used_bullets.contains(number))
            .filter_map(|(_, bullet)| bullet.image_reference()),
    );
    let lost: BTreeSet<usize> = seen.iter().filter_map(|&id| damaged(doc, id)).collect();
    for index in lost {
        let content = &mut doc.bin_data_content[index];
        if let BinDataBytes::Lazy { key, .. } = &content.data {
            let folder = if key.contains('/') { "" } else { "BinData/" };
            partial_read::mark_missing(&format!("{folder}{key}"), &"풀 수 없다");
        }
        *content = missing_slot(content.id, &content.extension);
    }
}

/// `id`가 가리키는 자료가 풀리지 않으면 그 자리.
fn damaged(doc: &Document, id: u16) -> Option<usize> {
    let index = content_index(&doc.bin_data_content, id)?;
    doc.bin_data_content[index]
        .data
        .is_damaged()
        .then_some(index)
}

/// 압축했다고 적힌 HWP 스트림을 풀 수 없는가. 압축하지 않고 담은 그림·OLE와 상한을 넘는 자료는 손상이 아니다.
pub(super) fn is_damaged_stream(raw: &[u8], compressed: bool) -> bool {
    const CFB_MAGIC: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    compressed
        && !raw.is_empty()
        && matches!(
            cfb_reader::decompressed_len_capped(raw, MAX_BIN_DATA_BYTES),
            Err(cfb_reader::CfbError::DecompressError(_))
        )
        && !raw.starts_with(CFB_MAGIC)
        && !raw.get(4..).is_some_and(|rest| rest.starts_with(CFB_MAGIC))
        && crate::renderer::image_resolver::detect_image_mime_type(raw)
            == "application/octet-stream"
}

/// 복구해 여는 HWP에서 풀지 못한 스트림. 나중에 다시 읽을 컨테이너가 없어 읽은 바이트를 함께 둔다.
#[derive(Debug)]
pub(super) struct DamagedStream(pub(super) Vec<u8>);

impl BinDataResolver for DamagedStream {
    fn resolve(&self, _key: &str) -> Vec<u8> {
        self.0.clone()
    }

    fn resolve_limited(&self, _key: &str, max_bytes: usize) -> Option<Vec<u8>> {
        (self.0.len() <= max_bytes).then(|| self.0.clone())
    }

    fn is_damaged(&self, _key: &str) -> bool {
        true
    }
}
