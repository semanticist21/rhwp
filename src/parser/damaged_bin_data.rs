//! 파일 안에 있어도 풀 수 없는 그림·개체를 없는 자료로 다룬다.
//!
//! 그림은 화면이나 저장에 쓸 때 풀기 때문에(#2263) 그대로 두면 빈 틀만 보이고, 원본에 덮어써도 막지 못한다.
//! 그림이 많은 문서를 모두 풀어 보면 여는 시간이 몇 배가 되므로, 무엇을 볼지만 열 때 정하고 확인은 연 뒤에
//! 조금씩 한다. 저장은 확인을 마친 뒤에 한다([`BinDataCheck`]).
//!
//! 화면에 나오는 자료만 확인한다. 보이지 않는 그림이 깨진 문서는 저장해도 그 바이트를 옮기므로 알리지 않는다.

use std::collections::{BTreeSet, VecDeque};

use crate::model::bin_data::{
    content_index, BinDataBytes, BinDataInflate, BinDataProbe, BinDataResolver, BinDataStates,
};
use crate::model::document::Document;
use crate::model::style::HeadType;
use crate::parser::ole_container::damaged_ole;

/// 화면에 나오는 자료 가운데 아직 풀리는지 확인하지 않은 것과 풀 수 없던 것의 이름.
#[derive(Default)]
pub struct BinDataCheck {
    queue: VecDeque<BinDataBytes>,
    current: Option<Box<BinDataInflate>>,
    lost: Vec<String>,
}

impl BinDataCheck {
    pub(super) fn new(doc: &mut Document) -> Self {
        let indexes: BTreeSet<usize> = (seen_ids(doc).into_iter())
            .filter_map(|id| content_index(&doc.bin_data_content, id))
            .collect();
        Self {
            queue: (indexes.into_iter())
                .map(|index| &doc.bin_data_content[index].data)
                .filter(|data| matches!(data, BinDataBytes::Lazy { .. }))
                .cloned()
                .collect(),
            ..Self::default()
        }
    }

    /// 바이트를 `budget`만큼 풀어 본다. 남은 것이 없으면 `true`다.
    pub fn step(&mut self, mut budget: usize) -> bool {
        while let Some(BinDataBytes::Lazy { resolver, key }) = self.queue.front() {
            let probe = match self.current.take() {
                Some(inflate) => BinDataProbe::Inflate(inflate),
                None if budget == 0 => return false,
                None => resolver.probe(key, &mut budget),
            };
            let folder = if key.contains('/') { "" } else { "BinData/" };
            let damaged = match probe {
                BinDataProbe::Known { damaged } => damaged,
                BinDataProbe::Inflate(mut inflate) => match inflate.step(&mut budget) {
                    Some(true) => true,
                    Some(false) => {
                        // 내용만 깨진 것은 남은 것을 그리고 바이트를 그대로 저장하도록 빼지 않고 알리기만 한다.
                        if let Some(bytes) = inflate.kept() {
                            budget = budget.saturating_sub(bytes.len());
                            if let Some(part) = damaged_ole(bytes) {
                                self.lost.push(format!("{folder}{key}{part}"));
                            }
                        }
                        false
                    }
                    None => {
                        self.current = Some(inflate);
                        return false;
                    }
                },
            };
            if damaged {
                resolver.set_lost(key);
                self.lost.push(format!("{folder}{key}"));
            }
            self.queue.pop_front();
        }
        true
    }

    /// 남은 것을 모두 확인하고 풀 수 없던 자료의 이름을 준다.
    pub fn finish(&mut self) -> &[String] {
        self.step(usize::MAX);
        &self.lost
    }
}

/// 화면에 나오는 자료의 번호.
fn seen_ids(doc: &mut Document) -> BTreeSet<u16> {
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
    seen
}

/// 압축했다고 적혀 있어도 압축하지 않고 담은 그림·OLE인가. 풀리지 않아도 손상이 아니다.
pub(super) fn is_stored(raw: &[u8]) -> bool {
    const CFB_MAGIC: &[u8] = &[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    raw.is_empty()
        || raw.starts_with(CFB_MAGIC)
        || raw.get(4..).is_some_and(|rest| rest.starts_with(CFB_MAGIC))
        || crate::renderer::image_resolver::detect_image_mime_type(raw)
            != "application/octet-stream"
}

/// 복구해 여는 HWP에서 풀지 못한 스트림. 나중에 다시 읽을 컨테이너가 없어 읽은 바이트를 함께 둔다.
#[derive(Debug)]
pub(super) struct DamagedStream {
    raw: Vec<u8>,
    states: BinDataStates,
}

impl DamagedStream {
    pub(super) fn new(raw: Vec<u8>) -> Self {
        Self {
            raw,
            states: BinDataStates::default(),
        }
    }
}

impl BinDataResolver for DamagedStream {
    fn resolve(&self, _key: &str) -> Vec<u8> {
        self.raw.clone()
    }

    fn resolve_limited(&self, _key: &str, max_bytes: usize) -> Option<Vec<u8>> {
        (self.raw.len() <= max_bytes).then(|| self.raw.clone())
    }

    fn probe(&self, _key: &str, _budget: &mut usize) -> BinDataProbe {
        BinDataProbe::Known { damaged: true }
    }

    fn set_lost(&self, key: &str) {
        self.states.set_lost(key);
    }

    fn is_lost(&self, key: &str) -> bool {
        self.states.is_lost(key)
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;
    use crate::model::bin_data::{CompressedStream, DecryptedStream};
    use crate::password_crypto::Hwp5Key;
    use std::sync::{Arc, Mutex};

    fn result(raw: Vec<u8>, password: Option<Hwp5Key>) -> (bool, usize) {
        let stream = match password {
            None => CompressedStream::Plain(raw),
            Some(key) => {
                CompressedStream::Encrypted(Arc::new(Mutex::new(DecryptedStream::new(raw, key))))
            }
        };
        let mut inflate = BinDataInflate::hwp(stream, is_stored);
        for step in 1.. {
            if let Some(damaged) = inflate.step(&mut 40_000) {
                return (damaged, step);
            }
        }
        unreachable!()
    }

    #[test]
    fn decrypting_uses_up_the_budget_of_a_step() {
        // 압축되지 않는 그림이라 푼 크기와 암호문 크기가 같다.
        let mut seed = 1u32;
        let pixels: Vec<u8> = std::iter::repeat_with(|| {
            seed = seed.wrapping_mul(214013).wrapping_add(2531011);
            (seed >> 16) as u8
        })
        .take(64 * 1024)
        .collect();
        let mut raw = flate2::write::DeflateEncoder::new(Vec::new(), Default::default());
        raw.write_all(&pixels).unwrap();
        let raw = raw.finish().unwrap();
        let key = Hwp5Key::new(b"123456");
        assert!(result(raw.clone(), None).1 < 5);
        // 한 번에 1KB만 푼다. WASM에서 1ms가 되지 않는다.
        assert!(result(key.encrypt(&raw), Some(key)).1 >= raw.len() / 1024);
    }

    #[test]
    fn a_stream_is_checked_in_steps_whether_or_not_it_has_a_password() {
        let plain: Vec<u8> = (0..300_000u32)
            .map(|i| (i.wrapping_mul(i) >> 7) as u8)
            .collect();
        let level = flate2::Compression::default();
        let mut raw = flate2::write::DeflateEncoder::new(Vec::new(), level);
        raw.write_all(&plain).unwrap();
        let mut zlib = flate2::write::ZlibEncoder::new(Vec::new(), level);
        zlib.write_all(&plain).unwrap();
        for compressed in [raw.finish().unwrap(), zlib.finish().unwrap()] {
            for key in [
                None,
                Some(Hwp5Key::new(b"123456")),
                Hwp5Key::before_hwp70(b"123456"),
            ] {
                let stored = |plain: &[u8]| key.map_or(plain.to_vec(), |key| key.encrypt(plain));
                let (damaged, steps) = result(stored(&compressed), key);
                assert!(!damaged && steps > 3, "{steps}");
                assert!(result(stored(&compressed[..compressed.len() / 2]), key).0);
                assert!(!result(stored(b"\x89PNG\r\n\x1a\n-pixels"), key).0);
            }
        }
    }
}
