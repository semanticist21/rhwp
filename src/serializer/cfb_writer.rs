//! CFB 컨테이너 조립 + 스트림 압축
//!
//! `parser::cfb_reader`의 역방향으로, 직렬화된 스트림을 CFB 컨테이너로 조립한다.
//!
//! 구조:
//! - /FileHeader (256바이트, 비압축)
//! - /DocInfo (레코드 바이트, 조건부 deflate)
//! - /BodyText/Section{N} (레코드 바이트, 조건부 deflate)
//! - /BinData/BIN{XXXX}.{ext} (바이너리 데이터)

use std::io::Write;

use crate::model::bin_data::BinDataContent;
use crate::model::bin_data::{BinData, BinDataType, MAX_BIN_DATA_BYTES};
use crate::model::document::{Document, Preview};
use crate::model::document_compatibility::DocumentCompatibility;
use crate::password_crypto::{encrypt_hwp5_stream, HWP5_ENCRYPT_VERSION};

use super::content_loss::{
    ContentLoss, ContentLossCode, ContentLossReason, ContentLossReport, ContentLossSubject,
    SerializedDocument, SerializedFormat,
};
use super::doc_info::{serialize_doc_info, surgical_update_section_count};
use super::header::serialize_file_header;
use super::mini_cfb;
use super::SerializeError;

mod validate;

#[derive(Clone, Copy)]
enum ContentLossWarningMode {
    ReportOnly,
    LegacyStderr,
}

/// Document IR을 HWP 5.0 CFB 바이너리로 직렬화
pub fn serialize_hwp(doc: &Document) -> Result<Vec<u8>, SerializeError> {
    let serialized = serialize_hwp_inner(doc, None, ContentLossWarningMode::LegacyStderr)?;
    Ok(serialized.into_bytes())
}

/// HWP 직렬화 바이트와 바로 그 산출물의 내용 손실을 함께 반환한다 (#4430).
pub fn serialize_hwp_with_report(doc: &Document) -> Result<SerializedDocument, SerializeError> {
    serialize_hwp_inner(doc, None, ContentLossWarningMode::ReportOnly)
}

/// Document IR을 HWP5 EncryptVersion 4 비밀번호 문서로 직렬화한다.
///
/// 암호 적용 범위는 한글의 HWP5 contract에 맞춰 DocInfo, BodyText, BinData,
/// Scripts 및 고아 BinData stream이다. 평문으로 남는 텍스트·그림 미리보기는 넣지 않는다.
pub fn serialize_hwp_with_password(
    doc: &Document,
    password: &[u8],
) -> Result<Vec<u8>, SerializeError> {
    let serialized =
        serialize_hwp_inner(doc, Some(password), ContentLossWarningMode::LegacyStderr)?;
    Ok(serialized.into_bytes())
}

/// 비밀번호 HWP 바이트와 바로 그 산출물의 내용 손실을 함께 반환한다 (#4430).
pub fn serialize_hwp_with_password_and_report(
    doc: &Document,
    password: &[u8],
) -> Result<SerializedDocument, SerializeError> {
    serialize_hwp_inner(doc, Some(password), ContentLossWarningMode::ReportOnly)
}

fn serialize_hwp_inner(
    doc: &Document,
    password: Option<&[u8]>,
    warning_mode: ContentLossWarningMode,
) -> Result<SerializedDocument, SerializeError> {
    serialize_hwp_inner_with_storage(
        doc,
        password,
        warning_mode,
        &crate::storage::Unbounded,
        usize::MAX,
    )
}

#[cfg(feature = "pdf-import")]
pub(crate) fn serialize_hwp_with_storage<S: crate::storage::Storage>(
    doc: &Document,
    storage: &S,
    maximum: usize,
) -> Result<Vec<u8>, SerializeError>
where
    S::Error: std::fmt::Display,
{
    Ok(serialize_hwp_inner_with_storage(
        doc,
        None,
        ContentLossWarningMode::LegacyStderr,
        storage,
        maximum,
    )?
    .into_bytes())
}

fn serialize_hwp_inner_with_storage<S: crate::storage::Storage>(
    doc: &Document,
    password: Option<&[u8]>,
    warning_mode: ContentLossWarningMode,
    storage: &S,
    maximum: usize,
) -> Result<SerializedDocument, SerializeError>
where
    S::Error: std::fmt::Display,
{
    let doc = &*crate::model::table_row_grid::for_save(doc);
    // 원본 바탕쪽 목록이 바탕쪽 모델과 어긋났으면 낡은 원본 대신 모델로 다시 쓴다.
    let rewritten;
    let doc = match crate::model::section_tail::validate_preservation(doc) {
        Ok(()) => doc,
        Err(_) => {
            rewritten = crate::model::section_tail::rewrite_stale_master_lists(doc);
            &rewritten
        }
    };
    let storage_error = |error| SerializeError::CfbError(format!("{error}"));
    storage
        .bytes(
            doc.header
                .raw_data
                .as_ref()
                .map_or(256, |raw| raw.len().max(256)),
        )
        .map_err(storage_error)?;
    // 1. FileHeader 직렬화
    // [Task #1768] 배포용/암호화 문서 강하: IR 은 이미 복호화된 평문이고 본 직렬화는
    // ViewText/DISTRIBUTE_DOC_DATA 를 생성하지 않으므로, 플래그를 유지하면 산출물
    // 재로드가 "암호 오류: DISTRIBUTE_DOC_DATA 레코드 없음" 으로 실패한다. 일반
    // 문서로 강하(배포용 0x04 · 암호화 0x02 클리어, raw_data 의 플래그와
    // EncryptVersion도 패치).
    // 배포용 저장: 본문을 ViewText에 배포용 레코드와 함께 암호화해 쓴다. 문서 암호와 함께 쓰지 않는다.
    let distribution = doc
        .doc_info
        .distribution
        .as_ref()
        .filter(|_| doc.doc_info.distribution_save && password.is_none());
    if distribution.is_some() && !doc.header.compressed {
        return Err(SerializeError::UnsupportedInput(
            "압축하지 않은 문서는 배포용으로 저장하지 않습니다".into(),
        ));
    }
    let header_bytes = if distribution.is_some() {
        let mut header = doc.header.clone();
        header.distribution = true;
        header.encrypted = false;
        header.flags = (header.flags | 0x04) & !0x02;
        if let Some(raw) = header.raw_data.as_mut() {
            if raw.len() >= 40 {
                let flags =
                    (u32::from_le_bytes([raw[36], raw[37], raw[38], raw[39]]) | 0x04) & !0x02u32;
                raw[36..40].copy_from_slice(&flags.to_le_bytes());
            }
            if raw.len() >= 48 {
                raw[44..48].fill(0);
            }
        }
        serialize_file_header(&header)
    } else if let Some(_) = password {
        let mut header = doc.header.clone();
        header.distribution = false;
        header.encrypted = true;
        // 한컴은 암호 스트림을 압축 형식으로 읽는다.
        header.compressed = true;
        header.flags = (header.flags | 0x03) & !0x04;
        if let Some(raw) = header.raw_data.as_mut() {
            if raw.len() >= 48 {
                raw[36..40].copy_from_slice(&header.flags.to_le_bytes());
                raw[44..48].copy_from_slice(&HWP5_ENCRYPT_VERSION.to_le_bytes());
            }
        }
        let mut bytes = serialize_file_header(&header);
        bytes[36..40].copy_from_slice(&header.flags.to_le_bytes());
        bytes[44..48].copy_from_slice(&HWP5_ENCRYPT_VERSION.to_le_bytes());
        bytes
    } else if doc.header.distribution || doc.header.encrypted {
        let mut header = doc.header.clone();
        header.distribution = false;
        header.encrypted = false;
        header.flags &= !0x06;
        if let Some(raw) = header.raw_data.as_mut() {
            if raw.len() >= 40 {
                let flags = u32::from_le_bytes([raw[36], raw[37], raw[38], raw[39]]) & !0x06u32;
                raw[36..40].copy_from_slice(&flags.to_le_bytes());
            }
            if doc.header.encrypted && raw.len() >= 48 {
                raw[44..48].fill(0);
            }
        }
        serialize_file_header(&header)
    } else {
        serialize_file_header(&doc.header)
    };
    // 저작권 표시는 HWP FileHeader 자리(속성 bit 11·15, 오프셋 40 조건, 48 언어)에 싣는다.
    // HWPX 원본은 머리 꼬리에 있어 HWP로 저장할 때 여기로 옮긴다.
    let mut header_bytes = header_bytes;
    // 변경 추적 기록이 있는 문서는 FileHeader 속성 bit 14(변경 추적 문서)를 세운다.
    if crate::model::track_change::has_changes(&doc.doc_info) && header_bytes.len() >= 40 {
        header_bytes[37] |= 0x40;
    }
    // 개인 정보 보호 필드가 있는 문서는 FileHeader 속성 bit 13(개인 정보 보안 문서)을 세운다.
    if header_bytes.len() >= 40 {
        if crate::document_core::document_has_private_info(doc) {
            header_bytes[37] |= 0x20;
        } else {
            header_bytes[37] &= !0x20;
        }
    }
    let license = doc.license_mark().and_then(|(kind, flag, lang)| {
        use crate::model::document::{LICENSE_CCL_BIT, LICENSE_KOGL_BIT};
        match kind.as_str() {
            "CCL" => Some((LICENSE_CCL_BIT, flag, lang)),
            "KOGL" => Some((LICENSE_KOGL_BIT, flag, lang)),
            _ => None,
        }
    });
    if let Some((bit, flag, lang)) = license {
        header_bytes.resize(header_bytes.len().max(256), 0);
        let props = u32::from_le_bytes(header_bytes[36..40].try_into().unwrap()) | bit;
        header_bytes[36..40].copy_from_slice(&props.to_le_bytes());
        header_bytes[40..44].copy_from_slice(&flag.to_le_bytes());
        header_bytes[48..52].copy_from_slice(&lang.to_le_bytes());
    }

    // raw FileHeader가 보존되면 모델의 version과 다를 수 있으므로 실제 출력값을 쓴다.
    let output_version = u32::from_le_bytes(header_bytes[32..36].try_into().unwrap());

    // 3. BodyText 섹션별 직렬화
    //
    // [#5142] HWPX 는 한 section 파일 안에 `<hp:secPr>` 를 여러 개 둘 수 있고,
    // 파서는 이를 IR 구역 하나(문단 중간 SectionDef 컨트롤들)로 읽는다. HWP5 로
    // 그대로 몰아 저장하면 한글이 개방을 거부한다(06544: 63 secPr → Open=false,
    // 0자·1쪽). 한글은 이런 문서를 구역을 나눠 저장하므로, 문단 중간의 SectionDef
    // 경계마다 별도 BodyText/SectionN 스트림으로 가른다. 원본 스트림 재사용이
    // 허용된 구역(HWP5 라운드트립)은 원본 바이트가 이미 한글이 수용한 형상이므로
    // 가르지 않는다. HWP5 출처(네이티브·marker-HWPX)도 가르지 않는다 — 한글은
    // HWP5 단일 스트림 안 다중 secd 를 수용하며(#505 계보), 가르면 rebuild 왕복의
    // IR 형상(구역 수)이 바뀐다. 거부는 순수 HWPX 출처(x2h)에서만 관측됐다.
    let split_multi_sec_pr = doc.layout_profile().hwpx_stored_layout();
    let mut section_bytes_list = Vec::new();
    let mut viewtext_history = Vec::new();
    // [#8939] rhwp 의미(bit 31 = 합성 줄)로 쓴 구역 레코드의 다이제스트. 원본 바이트를
    // 그대로 다시 쓰는 구역은 읽을 때의 의미(원본 표지의 인증 여부)를 이어 받는다.
    let previous_line_seg_sections = doc
        .extra_streams
        .iter()
        .find(|(path, _)| path == crate::model::line_seg_tags::HWP_STREAM)
        .map(|(_, bytes)| crate::model::line_seg_tags::decode(bytes))
        .unwrap_or_default();
    use crate::model::shape::shadow_margin_provenance as shadow_margins;
    let previous_shadow_sections = doc
        .extra_streams
        .iter()
        .find(|(path, _)| path == shadow_margins::STREAM)
        .map(|(_, bytes)| shadow_margins::decode(bytes))
        .unwrap_or_default();
    let mut shadow_sections = shadow_margins::Sections::new();
    let mut rhwp_line_seg_sections = Vec::new();
    let mut preserved_line_cache_sections = Vec::new();
    let mut record_section_metadata =
        |section: &crate::model::document::Section,
         original_index: usize,
         output_index: usize,
         bytes: &[u8],
         shadow_entries: Vec<shadow_margins::Entry>| {
            let digest = crate::model::line_seg_tags::section_digest(bytes);
            let reused_source = section.raw_stream.as_deref() == Some(bytes);
            if !reused_source || previous_line_seg_sections.contains(&digest) {
                rhwp_line_seg_sections.push(digest);
                if section
                    .raw_provenance
                    .as_ref()
                    .is_some_and(|seal| seal.preserves_source_line_cache)
                {
                    preserved_line_cache_sections.push(digest);
                }
            }
            if !shadow_entries.is_empty() {
                shadow_sections.insert(
                    (output_index, digest),
                    shadow_margins::SectionMargins::Explicit(shadow_entries),
                );
            } else if reused_source {
                if let Some(source) = previous_shadow_sections.get(&(original_index, digest)) {
                    shadow_sections.insert((output_index, digest), source.clone());
                }
            }
        };
    super::body_text::reset_generated_hyperlink_id(doc);
    let mut form_id_allocator = None;
    let mut content_loss = ContentLossReport::new(SerializedFormat::Hwp);
    // 구역을 나누면 같은 출처가 복제되고, 합치면 한쪽 출처가 사라질 수 있다.
    // 실제로 내보낸 원본 이력만 제외해야 편집 전 경로별로 한 번씩 보고할 수 있다.
    let mut lost_viewtext: std::collections::BTreeSet<_> = doc
        .doc_info
        .source_viewtext_sections
        .iter()
        .copied()
        .collect();
    let memos =
        crate::model::section_tail::collect(&doc.sections, storage).map_err(storage_error)?;
    for (section_idx, section) in doc.sections.iter().enumerate() {
        let source_viewtext = section
            .raw_provenance
            .as_ref()
            .filter(|seal| seal.from_viewtext);
        let tail: &[_] = if section_idx + 1 == doc.sections.len() {
            &memos
        } else {
            &[]
        };
        let split_starts: Vec<usize> =
            if !split_multi_sec_pr || section.raw_provenance_permits_reuse() {
                Vec::new()
            } else {
                section
                    .paragraphs
                    .iter()
                    .enumerate()
                    .skip(1)
                    .filter(|(_, p)| {
                        p.controls
                            .iter()
                            .any(|c| matches!(c, crate::model::control::Control::SectionDef(_)))
                    })
                    .map(|(i, _)| i)
                    .collect()
            };
        if split_starts.is_empty() {
            let prepared =
                super::form_identity::prepare_section(section, doc, &mut form_id_allocator)?;
            let prepared = super::hwpx_lineage_lines::prepare_section(prepared, doc);
            // 원본 스트림을 그대로 쓰는 구역은 고친 줄이 없다.
            let prepared = if prepared.raw_provenance_permits_reuse() {
                prepared
            } else {
                crate::renderer::cell_grid::stored_section(prepared, &doc.doc_info.para_shapes)
            };
            let shadow_capture = super::shadow_margin_metadata::Capture::start();
            let bytes = validate::serialize_section(&prepared, output_version, tail, storage)?;
            // 변경 추적 이력은 편집한 구역도 이력 스트림으로 썼다(`track_history`).
            let reusable = prepared.raw_provenance_permits_reuse();
            if reusable || crate::model::track_change::section_has_history(&prepared) {
                // 변경 추적 기록이 어긋난 문서는 열 때도 원문 그대로 읽는다. 저장도 그 내용으로 한다.
                let visible = crate::parser::tracked_viewtext::project(&bytes, &doc.doc_info)
                    .unwrap_or_else(|error| {
                        eprintln!("경고: 변경 추적을 적용하지 못해 원문으로 저장한다: {error}");
                        None
                    });
                // 편집하지 않은 ViewText 구역은 이력이 없어도 ViewText로 되쓴다.
                if (reusable && source_viewtext.is_some()) || visible.is_some() {
                    // An unedited review stream belongs in ViewText. Reusing it
                    // as BodyText alone loses the distinction between current
                    // content and review history in a Hancom round trip.
                    // 읽기는 ViewText 의 원본 바이트를 구역 레코드로 쓴다.
                    record_section_metadata(
                        section,
                        section_idx,
                        section_bytes_list.len(),
                        &bytes,
                        shadow_capture.entries(),
                    );
                    let visible = match visible {
                        Some(visible) => visible,
                        None => storage.copy_slice(&bytes).map_err(storage_error)?,
                    };
                    if let Some(index) =
                        source_viewtext.and_then(|seal| seal.viewtext_source_section)
                    {
                        lost_viewtext.remove(&index);
                    }
                    viewtext_history.push((section_bytes_list.len(), bytes));
                    section_bytes_list.push(visible);
                    continue;
                }
            }
            if source_viewtext.is_some_and(|seal| seal.viewtext_source_section.is_none()) {
                record_viewtext_loss(&mut content_loss, section_idx, storage)?;
            }
            record_section_metadata(
                section,
                section_idx,
                section_bytes_list.len(),
                &bytes,
                shadow_capture.entries(),
            );
            section_bytes_list.push(bytes);
            continue;
        }
        if source_viewtext.is_some_and(|seal| seal.viewtext_source_section.is_none()) {
            record_viewtext_loss(&mut content_loss, section_idx, storage)?;
        }
        let mut starts = Vec::with_capacity(split_starts.len() + 1);
        starts.push(0usize);
        starts.extend(split_starts);
        for (k, &start) in starts.iter().enumerate() {
            let end = starts
                .get(k + 1)
                .copied()
                .unwrap_or(section.paragraphs.len());
            let paragraphs = section.paragraphs[start..end].to_vec();
            let section_def = paragraphs
                .first()
                .and_then(|p| {
                    p.controls.iter().find_map(|c| match c {
                        crate::model::control::Control::SectionDef(sd) => Some((**sd).clone()),
                        _ => None,
                    })
                })
                .unwrap_or_else(|| section.section_def.clone());
            let sub = crate::model::document::Section {
                section_def,
                paragraphs,
                trailing_lists: if k + 1 == starts.len() {
                    section.trailing_lists.clone()
                } else {
                    None
                },
                raw_stream: None,
                raw_provenance: section.raw_provenance.clone(),
            };
            let prepared =
                super::form_identity::prepare_section(&sub, doc, &mut form_id_allocator)?;
            let prepared = super::hwpx_lineage_lines::prepare_section(prepared, doc);
            // 원본 스트림을 그대로 쓰는 구역은 고친 줄이 없다.
            let prepared = if prepared.raw_provenance_permits_reuse() {
                prepared
            } else {
                crate::renderer::cell_grid::stored_section(prepared, &doc.doc_info.para_shapes)
            };
            let shadow_capture = super::shadow_margin_metadata::Capture::start();
            let bytes = validate::serialize_section(
                &prepared,
                output_version,
                if k + 1 == starts.len() { tail } else { &[] },
                storage,
            )?;
            record_section_metadata(
                &sub,
                section_idx,
                section_bytes_list.len(),
                &bytes,
                shadow_capture.entries(),
            );
            section_bytes_list.push(bytes);
        }
    }

    for index in lost_viewtext {
        record_viewtext_loss(&mut content_loss, index as usize, storage)?;
    }

    // 2. DocInfo 직렬화 — DOCUMENT_PROPERTIES.section_count 는 **실제로 방출한
    // BodyText/SectionN 스트림 수**로 확정한다 (#6156).
    //
    // 한글은 이 값을 구역 스트림 탐색의 상한으로 읽으므로, 선언값이 실제보다
    // 크면 없는 구역에서 손상 판정을 내고(forceopen 도 실패) 작으면 뒤쪽 구역이
    // 렌더링되지 않는다. 어느 쪽이든 이 값의 권위는 입력 모델이 아니라 이 자리 —
    // "몇 개를 실제로 썼는가" 를 아는 유일한 지점이다.
    //
    // 종전에는 `section_bytes_list.len() != doc.sections.len()` 일 때만 보정해서
    // #5142 분할로 스트림이 늘어난 경우만 잡았고, 입력이 이미 어긋난 경우
    // (선언 2 / IR 구역 1)는 두 값이 같아 원본 선언값이 그대로 실려 나갔다.
    // HWP5 네이티브 왕복은 DOCUMENT_PROPERTIES 를 raw 로 통과시키므로 불일치가
    // 왕복해도 남는다 — 그래서 모델이 아니라 방출 바이트를 고친다.
    let emitted_sections = section_bytes_list.len().min(u16::MAX as usize) as u16;
    let mut doc_info_bytes = super::doc_info::try_serialize_doc_info(
        &doc.doc_info,
        &doc.doc_properties,
        Some(&doc.header.version),
        storage,
    )
    .map_err(storage_error)?;
    if doc.doc_properties.section_count != emitted_sections {
        // raw 통과(스트림·레코드) 경로에서도 다른 바이트를 건드리지 않도록 국소 패치.
        // 레코드가 없는 병리적 스트림에서만 모델 writer 로 재생성한다.
        if surgical_update_section_count(&mut doc_info_bytes, emitted_sections).is_err() {
            let mut props = doc.doc_properties.clone();
            props.section_count = emitted_sections;
            props.raw_data = None;
            doc_info_bytes = super::doc_info::try_serialize_doc_info(
                &doc.doc_info,
                &props,
                Some(&doc.header.version),
                storage,
            )
            .map_err(storage_error)?;
        }
    }

    if password.is_some() {
        // 구버전에서 암호를 풀고 저장한 문서에는 256바이트 영역이 남아 있을 수 있다.
        // 시작 번호와 캐럿은 뒤에서 읽고 실제로 내보내는 구역 수를 쓴다.
        if crate::parser::crypto::normalize_password_properties(&mut doc_info_bytes) {
            doc_info_bytes[4..6].copy_from_slice(&emitted_sections.to_le_bytes());
        }
        // 캐럿 필드가 일부 또는 전부 없는 짧은 속성도 26바이트로 맞춘다.
        if let Some(header) = doc_info_bytes.first_chunk::<4>() {
            let size = (u32::from_le_bytes(*header) >> 20) as usize;
            if matches!(size, 14 | 18 | 22)
                && doc_info_bytes.len() >= 4 + size
                && u32::from_le_bytes(*header) & 0xfffff
                    == u32::from(crate::parser::tags::HWPTAG_DOCUMENT_PROPERTIES)
            {
                storage
                    .reserve(&mut doc_info_bytes, 26 - size)
                    .map_err(storage_error)?;
                doc_info_bytes.splice(4 + size..4 + size, std::iter::repeat_n(0, 26 - size));
                doc_info_bytes[..4].copy_from_slice(&crate::parser::crypto::PROPERTIES);
            }
        }
    }

    // 4. 압축 여부 결정
    let compressed = doc.header.compressed || password.is_some();

    // 5. 미리보기 텍스트 보정
    //
    // preview 는 파싱 원본에서 그대로 실려 온다 (원본 보존 우선). 그러나 내장
    // 템플릿에서 만든 새 문서는 템플릿의 placeholder 미리보기("\r\n")를 물고
    // 나가 탐색기·한컴 미리보기에 빈 문서로 보인다. 원본 미리보기가 없거나
    // placeholder 이거나 원본 본문이 편집되었을 때 본문에서 새로 만든다.
    let preview = if password.is_some() {
        None
    } else {
        supplement_preview(doc)
    };

    // 6. CFB 컨테이너 조립
    let mut extra_streams = storage
        .clone_record(&doc.extra_streams)
        .map_err(storage_error)?;
    if let Some(summary) = crate::document_core::queries::document_info::missing_summary_stream(doc)
    {
        storage
            .push(&mut extra_streams, summary)
            .map_err(storage_error)?;
    }
    if let Some(link) = crate::model::document_link::converted_stream(doc)
        .map_err(SerializeError::UnsupportedInput)?
    {
        storage
            .push(&mut extra_streams, link)
            .map_err(storage_error)?;
    }
    if password.is_some() {
        extra_streams.retain_mut(|(path, data)| {
            path.truncate(path.trim_end_matches(['/', '\\']).len());
            if let Some(canonical) = crate::parser::crypto::password_extra_path(path) {
                *path = canonical;
                return !(data.is_empty() && path == "/Scripts/DefaultJScript");
            }
            // 루트 SectionN도 본문으로 읽는다. 원본을 부가 스트림으로 또 쓰면 평문이 남는다.
            let mut parts = path.split(['/', '\\']).filter(|part| !part.is_empty());
            let Some(root) = parts.next() else {
                return true;
            };
            match parts.next() {
                None => {
                    !["PrvText", "PrvImage", "FileHeader", "DocInfo"]
                        .iter()
                        .any(|name| root.eq_ignore_ascii_case(name))
                        && !section_stream_name(root)
                }
                Some(name) => {
                    !((root.eq_ignore_ascii_case("BodyText")
                        || root.eq_ignore_ascii_case("ViewText"))
                        && section_stream_name(name)
                        && parts.next().is_none())
                }
            }
        });
    }
    if let Some(tail) = doc.doc_info.hwpx_head_tail.as_deref() {
        extra_streams.retain(|(path, _)| path != DocumentCompatibility::HWP_STREAM);
        if let Some(bytes) = crate::parser::hwpx::header::explicit_layout(tail)
            .and_then(|layout| layout.xml_stream(&doc.doc_info))
        {
            let path = storage
                .string(DocumentCompatibility::HWP_STREAM)
                .map_err(storage_error)?;
            let data = storage.copy_slice(&bytes).map_err(storage_error)?;
            storage
                .push(&mut extra_streams, (path, data))
                .map_err(storage_error)?;
        }
    }
    // [#8374] Scripts 는 이 파일의 압축 비트를 따른다 — 원본과 형태가 다르면 맞춘다.
    for (path, bytes) in &mut extra_streams {
        crate::model::document_link::clear_path_padding(path, bytes);
        if let Some(part) = crate::model::xml_template::Part::ALL
            .into_iter()
            .find(|p| p.matches_stream(path))
        {
            if let Some(converted) = part
                .for_hwp(doc, compressed)
                .map_err(SerializeError::UnsupportedInput)?
            {
                *bytes = converted;
            }
        }
        let default_script = path.trim_start_matches('/') == "Scripts/DefaultJScript";
        if password.is_some() {
            let compress = if default_script {
                crate::model::form_script::needs_password_compression(doc, bytes)
            } else {
                (path.starts_with("/BinData/") && !doc.header.compressed)
                    || (path.starts_with("/Scripts/")
                        && !crate::model::form_script::script_stream_compressed(doc))
            };
            if compress && !bytes.is_empty() {
                *bytes = compress_stream_with_storage(bytes, storage)?;
            }
        } else if default_script {
            if let Some(converted) =
                crate::model::form_script::script_stream_for_hwp(doc, bytes, compressed)
                    .map_err(|error| SerializeError::UnsupportedInput(error.to_string()))?
            {
                *bytes = converted;
            }
        }
    }
    if let Some((_, marker)) = extra_streams
        .iter_mut()
        .find(|(path, _)| path == crate::model::document::HWP3_ORIGIN_STREAM_PATH)
    {
        *marker = crate::model::hwp3_page_ownership::PageOwnership::for_hwp(
            doc,
            &doc_info_bytes,
            &section_bytes_list,
        )
        .unwrap_or_else(|| b"1".to_vec());
    }
    extra_streams.retain(|(path, _)| path != crate::model::line_seg_tags::HWP_STREAM);
    if !rhwp_line_seg_sections.is_empty() {
        extra_streams.push((
            crate::model::line_seg_tags::HWP_STREAM.to_string(),
            crate::model::line_seg_tags::encode(&rhwp_line_seg_sections),
        ));
    }
    extra_streams.retain(|(path, _)| path != crate::model::line_seg_tags::PRESERVED_CACHE_STREAM);
    if !preserved_line_cache_sections.is_empty() {
        extra_streams.push((
            crate::model::line_seg_tags::PRESERVED_CACHE_STREAM.to_string(),
            crate::model::line_seg_tags::encode(&preserved_line_cache_sections),
        ));
    }
    extra_streams.retain(|(path, _)| path != shadow_margins::STREAM);
    if let Some(bytes) =
        shadow_margins::encode(shadow_sections).map_err(SerializeError::UnsupportedInput)?
    {
        storage
            .push(
                &mut extra_streams,
                (
                    storage
                        .string(shadow_margins::STREAM)
                        .map_err(storage_error)?,
                    bytes,
                ),
            )
            .map_err(storage_error)?;
    }
    extra_streams.retain(|(path, _)| path != crate::model::border_paint::HWP_STREAM);
    if let Some(bytes) = crate::model::border_paint::encode_with_storage(doc, storage)
        .map_err(SerializeError::UnsupportedInput)?
    {
        storage
            .push(
                &mut extra_streams,
                (
                    storage
                        .string(crate::model::border_paint::HWP_STREAM)
                        .map_err(storage_error)?,
                    bytes,
                ),
            )
            .map_err(storage_error)?;
    }
    extra_streams.retain(|(path, _)| path != crate::model::text_clip::HWP_STREAM);
    if let Some(bytes) = crate::model::text_clip::encode_with_storage(doc, storage)
        .map_err(SerializeError::UnsupportedInput)?
    {
        storage
            .push(
                &mut extra_streams,
                (
                    storage
                        .string(crate::model::text_clip::HWP_STREAM)
                        .map_err(storage_error)?,
                    bytes,
                ),
            )
            .map_err(storage_error)?;
        content_loss
            .record_with_storage(
                crate::model::text_clip::native_visibility_loss_with_storage(storage)
                    .map_err(storage_error)?,
                storage,
            )
            .map_err(storage_error)?;
    }
    extra_streams.retain(|(path, _)| path != crate::model::text_paint::HWP_STREAM);
    if let Some(bytes) = crate::model::text_paint::encode_with_storage(doc, storage)
        .map_err(SerializeError::UnsupportedInput)?
    {
        storage
            .push(
                &mut extra_streams,
                (
                    storage
                        .string(crate::model::text_paint::HWP_STREAM)
                        .map_err(storage_error)?,
                    bytes,
                ),
            )
            .map_err(storage_error)?;
        content_loss
            .record_with_storage(
                crate::model::text_paint::native_visibility_loss_with_storage(storage)
                    .map_err(storage_error)?,
                storage,
            )
            .map_err(storage_error)?;
    }
    // HWPX에 보존한 재정렬 요청도 HWP 저장·재열기에서 같은 계약을 유지한다.
    if doc.layout_profile().hwp3_external_realign()
        && !extra_streams
            .iter()
            .any(|(path, _)| path == crate::model::document::HWP3_EXTERNAL_REALIGN_STREAM_PATH)
    {
        extra_streams.push((
            crate::model::document::HWP3_EXTERNAL_REALIGN_STREAM_PATH.to_string(),
            b"1".to_vec(),
        ));
    }
    let path = crate::model::document::LEGACY_MARGIN_LINES_STREAM_PATH;
    if doc.legacy_margin_lines() && !extra_streams.iter().any(|(stream, _)| stream == path) {
        extra_streams.push((path.to_string(), b"1".to_vec()));
    }
    extra_streams.retain(|(path, _)| path != crate::model::native_font_program::HWP_STREAM);
    if let Some(bytes) = crate::model::native_font_program::encode_with_storage(
        &doc.doc_info,
        &doc_info_bytes,
        storage,
    )
    .map_err(SerializeError::UnsupportedInput)?
    {
        storage
            .push(
                &mut extra_streams,
                (
                    storage
                        .string(crate::model::native_font_program::HWP_STREAM)
                        .map_err(storage_error)?,
                    bytes,
                ),
            )
            .map_err(storage_error)?;
    }
    extra_streams.retain(|(path, _)| path != crate::model::hyperlink_format::HWP_STREAM);
    if let Some(bytes) = crate::model::hyperlink_format::encode_with_storage(doc, storage)
        .map_err(SerializeError::UnsupportedInput)?
    {
        storage
            .push(
                &mut extra_streams,
                (
                    storage
                        .string(crate::model::hyperlink_format::HWP_STREAM)
                        .map_err(storage_error)?,
                    bytes,
                ),
            )
            .map_err(storage_error)?;
    }
    if let Some(xml) = doc.hwpx_aux_entry(crate::model::bibliography::HWPX_ENTRY) {
        if crate::model::bibliography::source_text(xml).is_none() {
            return Err(SerializeError::UnsupportedInput(
                "참고 문헌을 읽을 수 없어 HWP로 변환할 수 없습니다.".into(),
            ));
        }
        let mut data = storage
            .vec(xml.len().saturating_add(4))
            .map_err(storage_error)?;
        let len = u32::try_from(xml.len())
            .map_err(|_| SerializeError::UnsupportedInput("참고 문헌이 너무 큽니다.".into()))?;
        data.extend_from_slice(&len.to_le_bytes());
        data.extend_from_slice(xml);
        let bytes = if compressed {
            compress_stream_with_storage(&data, storage)?
        } else {
            data
        };
        let path = storage
            .string(crate::model::bibliography::HWP_STREAM)
            .map_err(storage_error)?;
        extra_streams.retain(|(name, _)| name != &path);
        storage
            .push(&mut extra_streams, (path, bytes))
            .map_err(storage_error)?;
    }
    // 메모 댓글 관계는 문서에 남은 메모끼리만 쓴다. 읽지 못해 원본으로 둔 스트림은 관계가 없을 때만 남는다.
    let memo_links = crate::model::memo_extended::live_links(doc);
    if !memo_links.is_empty() {
        extra_streams.retain(|(path, _)| path != crate::model::memo_extended::HWP_STREAM);
        let record = crate::model::memo_extended::encode_hwp(&memo_links);
        let bytes = if compressed {
            compress_stream_with_storage(&record, storage)?
        } else {
            record
        };
        storage
            .push(
                &mut extra_streams,
                (
                    storage
                        .string(crate::model::memo_extended::HWP_STREAM)
                        .map_err(storage_error)?,
                    bytes,
                ),
            )
            .map_err(storage_error)?;
    }
    if password.is_some() {
        // 부가 스트림이 원본 속성의 해시를 사용하므로 압축 직전에만 영역을 추가한다.
        use crate::parser::crypto::{PASSWORD_PREFIX, PASSWORD_PROPERTIES, PROPERTIES};
        if !doc_info_bytes.starts_with(&PROPERTIES) || doc_info_bytes.len() < 30 {
            return Err(SerializeError::CryptoError(
                "문서 속성을 암호화할 수 없습니다.".into(),
            ));
        }
        storage
            .reserve(&mut doc_info_bytes, PASSWORD_PREFIX)
            .map_err(storage_error)?;
        doc_info_bytes[..4].copy_from_slice(&PASSWORD_PROPERTIES);
        doc_info_bytes.splice(4..4, [0; PASSWORD_PREFIX]);
    }
    let bytes = write_hwp_cfb_with_storage(
        &header_bytes,
        &doc_info_bytes,
        &section_bytes_list,
        &viewtext_history,
        &doc.doc_info.bin_data_list,
        &doc.bin_data_content,
        &preview,
        &extra_streams,
        compressed,
        password,
        distribution,
        &mut content_loss,
        storage,
        maximum,
    )?;
    if matches!(warning_mode, ContentLossWarningMode::LegacyStderr) {
        content_loss.write_warnings_to_stderr();
    }
    Ok(SerializedDocument::new(bytes, content_loss))
}

fn record_viewtext_loss<S: crate::storage::Storage>(
    report: &mut ContentLossReport,
    section: usize,
    storage: &S,
) -> Result<(), SerializeError>
where
    S::Error: std::fmt::Display,
{
    let storage_error = |error| SerializeError::CfbError(format!("{error}"));
    report
        .record_with_storage(
            ContentLoss {
                code: ContentLossCode::MetadataReduced,
                subject: ContentLossSubject::ReviewHistory,
                path: storage
                    .display(&format_args!("/ViewText/Section{section}"))
                    .map_err(storage_error)?,
                reason: ContentLossReason::RawPassthroughUnavailable,
                resource_id: None,
            },
            storage,
        )
        .map_err(storage_error)
}

/// 편집된 HWP5의 미리보기에는 이전 본문이 남지 않게 한다.
/// 무편집 원본의 미리보기는 그대로 보존한다.
fn supplement_preview(doc: &Document) -> Option<Preview> {
    if doc.provenance.format == crate::model::provenance::SourceFormat::Hwp5
        && doc.sections.iter().any(|section| {
            section.raw_provenance.is_some() && !section.raw_provenance_permits_reuse()
        })
    {
        let text = build_preview_text(doc);
        // An absent preview remains absent when there is no body text to
        // publish. Do not introduce an empty stream on a layout-only edit.
        return (!text.is_empty()).then_some(Preview {
            image: None,
            text: Some(text),
        });
    }
    let has_real_text = doc
        .preview
        .as_ref()
        .and_then(|p| p.text.as_ref())
        .map(|t| !t.trim().is_empty())
        .unwrap_or(false);

    if has_real_text {
        return doc.preview.clone();
    }

    let text = build_preview_text(doc);
    if text.trim().is_empty() {
        return doc.preview.clone();
    }

    Some(Preview {
        image: doc.preview.as_ref().and_then(|p| p.image.clone()),
        text: Some(text),
    })
}

/// 본문 문단에서 미리보기 텍스트를 만든다.
///
/// 한컴은 앞부분 일부만 담는다 (shortcut.hwp 실측 2044B ≈ 1022자).
/// 표/글상자 안 텍스트는 제외하고 본문 문단만 이어 붙인다.
fn build_preview_text(doc: &Document) -> String {
    const MAX_CHARS: usize = 1000;

    let mut out = String::new();
    for section in &doc.sections {
        for para in &section.paragraphs {
            let line = para.text.trim_end_matches('\u{0}');
            if line.is_empty() {
                continue;
            }
            out.push_str(line);
            out.push_str("\r\n");
            if out.chars().count() >= MAX_CHARS {
                return out.chars().take(MAX_CHARS).collect();
            }
        }
    }
    out
}

/// raw deflate 압축 (wbits=-15)
fn compress_stream(data: &[u8]) -> Result<Vec<u8>, SerializeError> {
    compress_stream_with_storage(data, &crate::storage::Unbounded)
}

fn compress_stream_with_storage<S: crate::storage::Storage>(
    data: &[u8],
    storage: &S,
) -> Result<Vec<u8>, SerializeError>
where
    S::Error: std::fmt::Display,
{
    use flate2::write::DeflateEncoder;
    use flate2::Compression;

    let mut encoder = DeflateEncoder::new(
        super::budget_cursor::BudgetCursor::new(storage, usize::MAX),
        Compression::default(),
    );
    encoder
        .write_all(data)
        .map_err(|e| SerializeError::CompressError(e.to_string()))?;
    encoder
        .finish()
        .map(|writer| writer.into_inner())
        .map_err(|e| SerializeError::CompressError(e.to_string()))
}

/// CFB 컨테이너를 인메모리로 생성하여 바이트 배열 반환
fn write_hwp_cfb(
    header_bytes: &[u8],
    doc_info_bytes: &[u8],
    section_bytes_list: &[Vec<u8>],
    viewtext_history: &[(usize, Vec<u8>)],
    bin_data_list: &[BinData],
    bin_data_content: &[BinDataContent],
    preview: &Option<Preview>,
    extra_streams: &[(String, Vec<u8>)],
    compressed: bool,
    password: Option<&[u8]>,
    content_loss: &mut ContentLossReport,
) -> Result<Vec<u8>, SerializeError> {
    write_hwp_cfb_with_storage(
        header_bytes,
        doc_info_bytes,
        section_bytes_list,
        viewtext_history,
        bin_data_list,
        bin_data_content,
        preview,
        extra_streams,
        compressed,
        password,
        None,
        content_loss,
        &crate::storage::Unbounded,
        usize::MAX,
    )
}

fn write_hwp_cfb_with_storage<S: crate::storage::Storage>(
    header_bytes: &[u8],
    doc_info_bytes: &[u8],
    section_bytes_list: &[Vec<u8>],
    viewtext_history: &[(usize, Vec<u8>)],
    bin_data_list: &[BinData],
    bin_data_content: &[BinDataContent],
    preview: &Option<Preview>,
    extra_streams: &[(String, Vec<u8>)],
    compressed: bool,
    password: Option<&[u8]>,
    distribution: Option<&crate::model::document::DistributionDoc>,
    content_loss: &mut ContentLossReport,
    storage: &S,
    maximum: usize,
) -> Result<Vec<u8>, SerializeError>
where
    S::Error: std::fmt::Display,
{
    let storage_error = |error| SerializeError::CfbError(format!("{error}"));
    storage.bytes(0).map_err(storage_error)?;
    // 스트림 목록 수집
    let mut streams: Vec<(String, Vec<u8>)> = Vec::new();

    // 1. /FileHeader (항상 비압축)
    storage
        .push(
            &mut streams,
            (
                storage.string("/FileHeader").map_err(storage_error)?,
                storage.copy_slice(header_bytes).map_err(storage_error)?,
            ),
        )
        .map_err(storage_error)?;

    // 2. /DocInfo (조건부 압축)
    let doc_info_data = if compressed {
        compress_stream_with_storage(doc_info_bytes, storage)?
    } else {
        storage.copy_slice(doc_info_bytes).map_err(storage_error)?
    };
    storage
        .push(
            &mut streams,
            (
                storage.string("/DocInfo").map_err(storage_error)?,
                encrypt_if_password(doc_info_data, Some(doc_info_bytes), password, storage)?,
            ),
        )
        .map_err(storage_error)?;

    // 3. /BodyText/Section{N} (조건부 압축). 배포용은 /ViewText/Section{N}에 암호화해 쓴다.
    for (i, section_bytes) in section_bytes_list.iter().enumerate() {
        let path = storage
            .display(&format_args!(
                "/{}/Section{}",
                if distribution.is_some() {
                    "ViewText"
                } else {
                    "BodyText"
                },
                i
            ))
            .map_err(storage_error)?;
        let data = if compressed {
            compress_stream_with_storage(section_bytes, storage)?
        } else {
            storage.copy_slice(section_bytes).map_err(storage_error)?
        };
        let data = match distribution {
            Some(value) => wrap_distribution(&data, value)?,
            None => encrypt_if_password(data, Some(section_bytes), password, storage)?,
        };
        storage
            .push(&mut streams, (path, data))
            .map_err(storage_error)?;
    }
    // 배포용 문서는 ViewText를 본문이 쓰므로 변경 추적 원본 구역은 싣지 않는다.
    for (index, bytes) in viewtext_history.iter().filter(|_| distribution.is_none()) {
        let data = if compressed {
            compress_stream_with_storage(bytes, storage)?
        } else {
            storage.copy_slice(bytes).map_err(storage_error)?
        };
        storage
            .push(
                &mut streams,
                (
                    storage
                        .display(&format_args!("/ViewText/Section{index}"))
                        .map_err(storage_error)?,
                    encrypt_if_password(data, Some(bytes), password, storage)?,
                ),
            )
            .map_err(storage_error)?;
    }

    // 4. /BinData/BIN{XXXX}.{ext}
    // BinData는 개별 압축 속성에 따라 재압축
    const CFB_MAGIC: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
    let mut batch_start = streams.len();
    let encrypt_batch = |items: &mut [(String, Vec<u8>)]| -> Result<(), SerializeError> {
        if let Some(key) = password.filter(|_| !items.is_empty()) {
            for (_, data) in items.iter_mut() {
                frame_password_stream(data, None, storage)?;
            }
            crate::password_crypto::encrypt_hwp5_streams(
                items.iter_mut().map(|(_, data)| data),
                key,
            );
        }
        Ok(())
    };
    for (index, content) in bin_data_content.iter().enumerate() {
        // 연결 그림과 자료가 없는 자리는 저장 스트림이 없다.
        if crate::model::bin_data::has_no_stream(content, index, bin_data_list) {
            continue;
        }
        let (storage_id, ext, mut should_compress) =
            find_bin_data_info_with_compress(bin_data_list, content, compressed);
        if password.is_some() {
            should_compress = compressed;
        }
        let storage_name = storage
            .display(&format_args!("BIN{:04X}.{}", storage_id, ext))
            .map_err(storage_error)?;
        let path = storage
            .display(&format_args!("/BinData/{}", storage_name))
            .map_err(storage_error)?;

        // 원본 HWP5 에서 바뀌지 않은 항목은 저장된 스트림을 그대로 쓴다. 압축을 풀었다가
        // 다시 압축하는 것과 내용이 같고(OLE 크기 prefix 도 원본 그대로다), 원본 바이트를
        // 보존한다. 편집·추가한 바이트는 저장 형태가 없어 아래 경로로 다시 만든다.
        // 저장 압축 상태가 이 문서가 기대하는 상태와 다르면(암호 저장의 압축 강제 등)
        // 통과시키지 않는다.
        // 같은 비밀번호로 연 암호 원본은 암호문을 그대로 옮긴다. 다시 암호화해도 같은 바이트다.
        if let Some(ciphertext) = password
            .and_then(|value| content.data.load_password_ciphertext(value))
            .filter(|stored| stored.compressed == should_compress)
        {
            // 재사용할 암호문은 앞뒤의 새 그림과 함께 다시 암호화하지 않는다.
            encrypt_batch(&mut streams[batch_start..])?;
            streams.push((path, ciphertext.bytes));
            batch_start = streams.len();
            continue;
        }
        if let Some(stored) = content.data.load_raw() {
            if stored.compressed == should_compress {
                streams.push((path, stored.bytes));
                continue;
            }
            if password.is_some() && !stored.compressed && should_compress {
                // 비압축 원본은 OLE 크기까지 갖췄다. 해제 상한으로 잘라내거나 크기를 다시 붙이지 않는다.
                let data = compress_stream_with_storage(&stored.bytes, storage)?;
                storage
                    .push(&mut streams, (path, data))
                    .map_err(storage_error)?;
                continue;
            }
        }

        // [#2550] 압축 해제 상한. 초과 항목(deflate bomb 포함)은 해제 없이 원본
        // 저장 바이트를 그대로 통과시킨다 — 재압축·OLE prefix 복원·매직 판정은
        // 해제된 바이트에만 의미가 있고, 원본 스트림은 이미 그 처리가 끝난
        // 형태이므로 전부 건너뛴다. 정상 대용량 개체는 무손실, 폭탄은 애초에
        // 해제하지 않으므로 OOM 이 없다.
        let bytes = match storage
            .bin_data(&content.data, MAX_BIN_DATA_BYTES)
            .map_err(storage_error)?
        {
            Some(bytes) => bytes,
            None => match content.data.load_raw() {
                // 저장 형태를 그대로 쓰려면 그 압축 상태가 이 문서에서 기대되는
                // 상태와 같아야 한다. 다르면(암호 저장의 압축 강제 등) 읽는 쪽이
                // 압축 바이트를 원본으로 오해해 조용히 깨지므로 통과시키지 않는다.
                Some(stored) if stored.compressed == should_compress => {
                    storage
                        .push(&mut streams, (path, stored.bytes))
                        .map_err(storage_error)?;
                    continue;
                }
                Some(_) => {
                    // 상한 초과 + 압축 상태 불일치 — 해제(OOM 위험)도, 그대로 쓰기
                    // (오독)도 안 된다. 렌더·클립보드와 같은 placeholder 로 접는다.
                    content_loss
                        .record_with_storage(
                            ContentLoss::binary_content_emptied(
                                storage_id,
                                storage.string(&path).map_err(storage_error)?,
                                ContentLossReason::StoredCompressionMismatch,
                            ),
                            storage,
                        )
                        .map_err(storage_error)?;
                    storage
                        .push(&mut streams, (path, Vec::new()))
                        .map_err(storage_error)?;
                    continue;
                }
                // 원본 HWP5 저장 형태가 없는 경우. HWPX 원본의 deflate ZIP 엔트리는 HWP5 압축
                // 스트림과 같은 raw deflate 이므로, 이 문서가 압축 스트림을 기대하면 풀지 않고 그
                // 압축 바이트를 옮긴다. 그 밖(인메모리 항목, 비압축 기대)은 `load()`로 되돌아가면
                // 폭탄이 무제한 materialize되므로 placeholder로 접는다. 이미 메모리에 있는
                // `Loaded` 값도 `load_limited()`에서 길이를 확인했으므로 같은 경로를 탄다.
                None => match content
                    .data
                    .load_deflated_zip_entry()
                    .filter(|_| should_compress)
                {
                    Some(entry) => {
                        storage
                            .push(&mut streams, (path, entry.compressed_bytes))
                            .map_err(storage_error)?;
                        continue;
                    }
                    None => {
                        content_loss
                            .record_with_storage(
                                ContentLoss::binary_content_emptied(
                                    storage_id,
                                    storage.string(&path).map_err(storage_error)?,
                                    ContentLossReason::RawPassthroughUnavailable,
                                ),
                                storage,
                            )
                            .map_err(storage_error)?;
                        storage
                            .push(&mut streams, (path, Vec::new()))
                            .map_err(storage_error)?;
                        continue;
                    }
                },
            },
        };

        // OLE Storage 복원: 파서(`load_bin_data_content`)는 내부 CFB 를 바로 노출하기 위해
        // 선두 4-byte LE size prefix 를 제거(`drain(..4)`)한다. 직렬화 시 이를 다시 붙이지
        // 않으면 한컴이 CFB 매직(D0CF11E0)을 OLE 개체 크기(~3.75GB)로 오인하여
        // "메모리 부족" 오류가 발생한다. 파서의 strip 조건을 그대로 미러링한다.
        let is_ole_storage = bytes.len() >= 8
            && bytes[..8] == CFB_MAGIC
            && bin_data_list
                .iter()
                .any(|bd| bd.data_type == BinDataType::Storage && bd.storage_id == content.id);
        let payload: Vec<u8> = if is_ole_storage {
            let mut v = storage
                .vec(bytes.len().saturating_add(4))
                .map_err(storage_error)?;
            v.extend_from_slice(&(bytes.len() as u32).to_le_bytes());
            v.extend_from_slice(&bytes);
            v
        } else {
            bytes
        };

        let data = if should_compress {
            match compress_stream_with_storage(&payload, storage) {
                Ok(bytes) => bytes,
                Err(_) => {
                    // A request failure must not become ordinary compression fallback.
                    storage.bytes(0).map_err(storage_error)?;
                    storage.copy_slice(&payload).map_err(storage_error)?
                }
            }
        } else {
            payload
        };
        storage
            .push(&mut streams, (path, data))
            .map_err(storage_error)?;
    }
    encrypt_batch(&mut streams[batch_start..])?;

    // 5. 미리보기 데이터 (PrvImage, PrvText)
    if let Some(ref prv) = preview {
        if let Some(ref image) = prv.image {
            storage
                .push(
                    &mut streams,
                    (
                        storage.string("/PrvImage").map_err(storage_error)?,
                        storage.copy_slice(&image.data).map_err(storage_error)?,
                    ),
                )
                .map_err(storage_error)?;
        }
        if let Some(ref text) = prv.text {
            // UTF-16LE로 인코딩
            let utf16 = text.encode_utf16();
            let count = text.encode_utf16().count().saturating_mul(2);
            let mut bytes = storage.vec(count).map_err(storage_error)?;
            for ch in utf16 {
                bytes.extend_from_slice(&ch.to_le_bytes());
            }
            storage
                .push(
                    &mut streams,
                    (storage.string("/PrvText").map_err(storage_error)?, bytes),
                )
                .map_err(storage_error)?;
        }
    }

    // 6. 추가 스트림 (Scripts, DocOptions 등 — 라운드트립 보존)
    for (path, data) in extra_streams {
        let payload = if let (Some(value), true) = (distribution, path.starts_with("/Scripts/")) {
            // 한컴은 Scripts의 배포용 레코드부터 읽으므로 스크립트도 같은 설정으로 감싼다.
            let plain = if data.len() >= 260
                && data[..4]
                    == (u32::from(crate::parser::tags::HWPTAG_DISTRIBUTE_DOC_DATA) | (256 << 20))
                        .to_le_bytes()
            {
                crate::parser::crypto::distribution_stream_payload(data)
                    .map_err(|error| SerializeError::UnsupportedInput(error.to_string()))?
            } else {
                data.clone()
            };
            wrap_distribution(&plain, value)?
        } else if password.is_some()
            && (path.starts_with("/Scripts/") || path.starts_with("/BinData/"))
        {
            // CFB에 같은 이름으로 쓰면 나중에 넣는 고아 스트림이 본문 그림을 덮어쓴다.
            if streams
                .iter()
                .any(|(name, _)| name.eq_ignore_ascii_case(path))
            {
                return Err(SerializeError::CfbError(format!(
                    "암호 문서의 스트림 이름이 겹칩니다: {path}"
                )));
            }
            encrypt_if_password(
                storage.copy_slice(data).map_err(storage_error)?,
                None,
                password,
                storage,
            )?
        } else {
            storage.copy_slice(data).map_err(storage_error)?
        };
        storage
            .push(
                &mut streams,
                (storage.string(path).map_err(storage_error)?, payload),
            )
            .map_err(storage_error)?;
    }

    // mini_cfb로 CFB 컨테이너 조립 (WASM 호환)
    let named_streams = storage
        .collect(
            streams
                .iter()
                .map(|(path, data)| (path.as_str(), data.as_slice())),
        )
        .map_err(storage_error)?;
    mini_cfb::build_cfb_with_storage(&named_streams, [0; 16], storage, maximum)
        .map_err(SerializeError::CfbError)
}

/// 저장 형태 스트림을 새 씨앗의 배포용 레코드로 감싼다.
fn wrap_distribution(
    data: &[u8],
    distribution: &crate::model::document::DistributionDoc,
) -> Result<Vec<u8>, SerializeError> {
    let mut seed = [0_u8; 4];
    getrandom::fill(&mut seed).map_err(|error| SerializeError::CfbError(error.to_string()))?;
    Ok(crate::parser::crypto::encrypt_distribution_stream(
        data,
        distribution,
        u32::from_le_bytes(seed),
    ))
}

fn section_stream_name(name: &str) -> bool {
    name.get(..7)
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case("Section"))
        && name.len() > 7
        && name[7..].bytes().all(|byte| byte.is_ascii_digit())
}

// 한컴은 압축 데이터 끝을 16바이트에 맞추고 검사값·길이 두 블록과 끝 8바이트를
// 제외하고 읽는다. 이 영역이 없으면 올바른 암호로도 빈 문서나 깨진 그림이 나온다.
fn frame_password_stream<S: crate::storage::Storage>(
    data: &mut Vec<u8>,
    raw: Option<&[u8]>,
    storage: &S,
) -> Result<(), SerializeError>
where
    S::Error: std::fmt::Display,
{
    use crate::parser::crypto::PASSWORD_TRAILER;
    if data.is_empty() {
        return Ok(());
    }
    let padding = (16 - data.len() % 16) % 16;
    storage
        .reserve(data, padding + PASSWORD_TRAILER)
        .map_err(|error| SerializeError::CfbError(error.to_string()))?;
    let start = data.len() + padding;
    data.resize(start + PASSWORD_TRAILER, 0);
    // 이미 압축된 그림과 스크립트는 이 값만 얻으려고 무제한으로 풀지 않는다.
    if let Some(bytes) = raw {
        data[start..start + 4].copy_from_slice(&crc32fast::hash(bytes).to_le_bytes());
        data[start + 16..start + 20].copy_from_slice(&(bytes.len() as u32).to_le_bytes());
    }
    Ok(())
}

fn encrypt_if_password<S: crate::storage::Storage>(
    mut data: Vec<u8>,
    raw: Option<&[u8]>,
    password: Option<&[u8]>,
    storage: &S,
) -> Result<Vec<u8>, SerializeError>
where
    S::Error: std::fmt::Display,
{
    if let Some(value) = password {
        frame_password_stream(&mut data, raw, storage)?;
        Ok(encrypt_hwp5_stream(&data, value))
    } else {
        Ok(data)
    }
}

/// BinDataContent에 대응하는 BinData 정보(storage_id, extension, should_compress) 찾기
///
/// should_compress: BinData의 압축 속성에 따라 재압축 여부 결정
/// - Default: 문서 전체 compressed 플래그 따름
/// - Compress: 항상 압축
/// - NoCompress: 비압축
fn find_bin_data_info_with_compress<'a>(
    bin_data_list: &'a [BinData],
    content: &'a BinDataContent,
    doc_compressed: bool,
) -> (u16, &'a str, bool) {
    use crate::model::bin_data::BinDataCompression;
    for bd in bin_data_list {
        if matches!(bd.data_type, BinDataType::Embedding | BinDataType::Storage)
            && bd.storage_id == content.id
        {
            let ext = bd.extension.as_deref().unwrap_or("dat");
            let should_compress = match bd.compression {
                BinDataCompression::Default => doc_compressed,
                BinDataCompression::Compress => true,
                BinDataCompression::NoCompress => false,
            };
            return (bd.storage_id, ext, should_compress);
        }
    }
    // 못 찾으면 content에서 직접 추출 (문서 압축 플래그 따름)
    (content.id, &content.extension, doc_compressed)
}

#[cfg(test)]
mod tests;
