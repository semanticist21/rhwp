//! HWPX의 미리보기와 스크립트를 한컴 HWP 스트림으로 옮긴다.
//! 문서 요약은 저장 시점의 content.hpf를 기준으로 cfb_writer가 만든다.

use super::reader::HwpxReader;
use crate::model::document::DocInfo;
use crate::model::document_link;

/// `saved/blank2010.hwp`의 `_LinkDoc`(524 B). 구버전 변환본 판별용으로만 사용한다.
const LEGACY_LINK_DOC: &[u8] = include_bytes!("blank2010_assets/doc_options_link_doc.bin");
pub(crate) const FALLBACK_SCRIPTS_JSCRIPT_VERSION: &[u8] =
    include_bytes!("blank2010_assets/scripts_jscript_version.bin");
/// [Task #852 Stage 2.2] HWPX 컨테이너에 `Scripts/sourceScripts` 가 없는 경우
/// (form-002.hwpx 등 다수 케이스) 의 빈 스크립트 fallback. `saved/blank2010.hwp`
/// 추출 — 한컴 정답지가 모든 HWP 에 Scripts/DefaultJScript 요구하므로 contract
/// 보장용. 16 byte 빈 스크립트.
const FALLBACK_SCRIPTS_DEFAULT_JSCRIPT: &[u8] =
    include_bytes!("blank2010_assets/scripts_default_jscript.bin");
/// HWPX 컨테이너에 `Preview/PrvText.txt` 가 없을 때 fallback (4 byte).
const FALLBACK_PRV_TEXT: &[u8] = include_bytes!("blank2010_assets/prvtext.bin");
/// HWPX 컨테이너에 `Preview/PrvImage.png` 가 없을 때 fallback (5126 byte, blank PNG).
const FALLBACK_PRV_IMAGE: &[u8] = include_bytes!("blank2010_assets/prvimage.bin");

/// v0.9.3까지의 rhwp HWPX 변환본은 blank2010의 고정 스트림과
/// DOC_DATA의 두 인쇄 항목에 대신 기록한 이어받기 값을 함께 갖는다.
/// 출처 마커와 고정 스트림이 둘 다 있는 이전 저장본에만 적용한다. 우리 저장은 종료 문자 뒤의
/// 옛 경로를 지우므로(`clear_path_padding`) 고정 스트림이 빈 스트림이 된 저장본도 함께 받는다.
pub(in crate::parser) fn restore_legacy_link(streams: &mut [(String, Vec<u8>)], info: &DocInfo) {
    let cleared = document_link::inheritance_stream(false, false);
    let Some((_, bytes)) = streams.iter_mut().find(|(path, data)| {
        path == document_link::STREAM && (data.as_slice() == LEGACY_LINK_DOC || *data == cleared)
    }) else {
        return;
    };
    let Some(data) = info
        .extra_records
        .iter()
        .find(|r| r.tag_id == crate::parser::tags::HWPTAG_DOC_DATA && r.level == 0)
        .map(|r| &r.data)
    else {
        return;
    };
    use crate::parser::doc_info::doc_data_value;
    let (Some(page @ 0..=1), Some(footnote @ 0..=1)) = (
        doc_data_value(data, crate::model::document::HWP5_DOC_DATA_KEY_PRINT_METHOD),
        doc_data_value(data, 0x0007_4010),
    ) else {
        return;
    };
    if *data != super::header::print_data(page, footnote) {
        return;
    }
    *bytes = document_link::inheritance_stream(page != 0, footnote != 0);
}

/// HWPX 컨테이너 → HWP OLE 스트림 매핑 결과
pub(super) struct ContractStreams {
    /// `Vec<(path, data)>` 형태 — Document::extra_streams 에 그대로 주입 가능
    pub streams: Vec<(String, Vec<u8>)>,
}

pub(super) fn extract_contract_streams(
    reader: &mut HwpxReader,
    max_preview_image_bytes: usize,
) -> ContractStreams {
    let mut streams = Vec::new();

    // PrvText.txt (UTF-8) → /PrvText (UTF-16 LE, HWP5 spec).
    // HWPX 에 Preview 가 없으면 fallback (blank2010 추출).
    let prv_text = match reader.read_file("Preview/PrvText.txt") {
        Ok(utf8) => utf8.encode_utf16().flat_map(|c| c.to_le_bytes()).collect(),
        Err(_) => FALLBACK_PRV_TEXT.to_vec(),
    };
    streams.push(("/PrvText".to_string(), prv_text));

    // PrvImage.png → /PrvImage (PNG passthrough). 미존재 시 blank2010 fallback.
    let prv_image = reader
        .read_file_bytes_limited("Preview/PrvImage.png", max_preview_image_bytes)
        .unwrap_or_else(|_| FALLBACK_PRV_IMAGE.to_vec());
    streams.push(("/PrvImage".to_string(), prv_image));

    // [Task #852 Stage 2.5] HWPX Scripts/{headerScripts, sourceScripts} →
    // /Scripts/DefaultJScript (HWP5 spec, raw deflate).
    //
    // 정답지 (samples/form-01.hwp) reverse engineering 결과 구조 (raw uncompressed):
    //   0..4        u32 LE = headerScripts wchar count
    //   4..L1+4     headerScripts (UTF-16 LE, L1 bytes) — HWPX 와 byte-identical
    //   L1+4..L1+8  u32 LE = sourceScripts wchar count
    //   L1+8..L1+L2+8  sourceScripts (UTF-16 LE, L2 bytes) — HWPX 와 byte-identical
    //   tail        zero(8) + 0xffffffff(4) = 12 bytes
    //
    // 압축은 raw deflate (zlib 헤더 없음). Stage 2.1 의 단순 zlib_deflate(sourceScripts) 는
    // 한컴이 받아들이지만 var 선언 부재로 Form 컨트롤 JS 핸들러 미동작.
    let header_scripts = reader.read_file_bytes("Scripts/headerScripts").ok();
    let source_scripts = reader.read_file_bytes("Scripts/sourceScripts").ok();
    let scripts_default_jscript = match (header_scripts, source_scripts) {
        (Some(hs), Some(ss)) if !hs.is_empty() || !ss.is_empty() => {
            let mut combined = Vec::with_capacity(4 + hs.len() + 4 + ss.len() + 12);
            combined.extend_from_slice(&((hs.len() / 2) as u32).to_le_bytes());
            combined.extend_from_slice(&hs);
            combined.extend_from_slice(&((ss.len() / 2) as u32).to_le_bytes());
            combined.extend_from_slice(&ss);
            combined.extend_from_slice(&[0u8; 8]);
            combined.extend_from_slice(&[0xff, 0xff, 0xff, 0xff]);
            raw_deflate(&combined).unwrap_or_else(|| FALLBACK_SCRIPTS_DEFAULT_JSCRIPT.to_vec())
        }
        _ => FALLBACK_SCRIPTS_DEFAULT_JSCRIPT.to_vec(),
    };
    streams.push((
        "/Scripts/DefaultJScript".to_string(),
        scripts_default_jscript,
    ));

    streams.push((
        "/Scripts/JScriptVersion".to_string(),
        FALLBACK_SCRIPTS_JSCRIPT_VERSION.to_vec(),
    ));

    ContractStreams { streams }
}

/// 단순 zlib deflate 헬퍼. 실패 시 None.
#[allow(dead_code)]
fn zlib_deflate(input: &[u8]) -> Option<Vec<u8>> {
    use flate2::write::ZlibEncoder;
    use flate2::Compression;
    use std::io::Write;

    let mut encoder = ZlibEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(input).ok()?;
    encoder.finish().ok()
}

/// Raw deflate 헬퍼 (zlib 헤더 없음). HWP5 의 Scripts/DefaultJScript 압축에 사용.
fn raw_deflate(input: &[u8]) -> Option<Vec<u8>> {
    use flate2::write::DeflateEncoder;
    use flate2::Compression;
    use std::io::Write;

    let mut encoder = DeflateEncoder::new(Vec::new(), Compression::default());
    encoder.write_all(input).ok()?;
    encoder.finish().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zlib_deflate_roundtrip() {
        use flate2::read::ZlibDecoder;
        use std::io::Read;

        let input = b"hello rhwp scripts test";
        let compressed = zlib_deflate(input).expect("zlib deflate failed");
        let mut decoder = ZlibDecoder::new(&compressed[..]);
        let mut decoded = Vec::new();
        decoder
            .read_to_end(&mut decoded)
            .expect("zlib inflate failed");
        assert_eq!(decoded, input);
    }
}
