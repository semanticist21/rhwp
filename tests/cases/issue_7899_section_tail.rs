//! #7899: 본문 편집은 독립된 구역 끝 목록의 저장 소유를 무효화하지 않는다.
//! 기대값은 한컴 저장 원본의 tag/level/payload와 목록 순서다. 조판 golden은 아니다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::parser::cfb_reader::CfbReader;
use rhwp::serializer::serialize_hwp;

// 기존 samples/aift.hwp와 SHA-256이 같은 정본 보존 경로다.
const AIFT: &str = "mydocs/pr/assets/issue7445/aift74/aift.hwp";

type RecordTuple = (u16, u16, Vec<u8>);

fn sample(name: &str) -> Vec<u8> {
    std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(name))
        .expect("공개 한컴 저장 원본")
}

// 구현의 tail 모델·경계 helper를 사용하지 않고 파일 레코드 헤더를 직접 해독한다.
fn section_records(bytes: &[u8], section: usize) -> Vec<RecordTuple> {
    let mut reader = CfbReader::open(bytes).expect("CFB");
    let header = reader.read_file_header().unwrap();
    let compressed = u32::from_le_bytes(header[36..40].try_into().unwrap()) & 1 != 0;
    let stream = reader
        .read_body_text_section(section as u32, compressed, false)
        .unwrap();
    let mut cursor = 0;
    let mut records = Vec::new();
    while cursor < stream.len() {
        let head = u32::from_le_bytes(stream[cursor..cursor + 4].try_into().unwrap());
        cursor += 4;
        let mut size = (head >> 20) as usize;
        if size == 4095 {
            size = u32::from_le_bytes(stream[cursor..cursor + 4].try_into().unwrap()) as usize;
            cursor += 4;
        }
        records.push((
            (head & 1023) as u16,
            ((head >> 10) & 1023) as u16,
            stream[cursor..cursor + size].to_vec(),
        ));
        cursor += size;
    }
    records
}

fn tail(bytes: &[u8], section: usize) -> Vec<RecordTuple> {
    let records = section_records(bytes, section);
    let last = records.iter().rposition(|r| r.0 == 66 && r.1 == 0).unwrap();
    let start = records
        .iter()
        .enumerate()
        .skip(last + 1)
        .find(|(_, r)| r.1 == 1 && matches!(r.0, 72 | 93))
        .map(|(i, _)| i);
    start.map_or_else(Vec::new, |i| records[i..].to_vec())
}

fn edit(bytes: &[u8], section: usize, text: &str) -> Vec<u8> {
    let mut core = DocumentCore::from_bytes(bytes).unwrap();
    core.insert_text_native(section, 0, 0, text).unwrap();
    let saved = core.export_hwp_native().expect("본문 편집 저장");
    let reopened = DocumentCore::from_bytes(&saved).unwrap();
    assert!(
        reopened.document().sections[section].paragraphs[0]
            .text
            .starts_with(text),
        "원본 스트림을 반환해 본문 편집을 버리면 안 된다"
    );
    saved
}

#[test]
fn master_only_tail_projects_each_source_list_once() {
    let source = sample("samples/exam_math_8.hwp");
    let expected = tail(&source, 0)
        .iter()
        .filter(|r| r.0 == 72 && r.1 == 1)
        .count();
    assert_eq!(expected, 1);
    for bytes in [&source, &edit(&source, 0, "A")] {
        let doc = rhwp::parser::parse_hwp(bytes).unwrap();
        assert_eq!(
            doc.sections[0]
                .section_def
                .master_pages
                .iter()
                .filter(|p| p.is_extension)
                .count(),
            expected
        );
    }
}

#[test]
fn memo_in_first_section_owns_body_in_final_section() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "first anchor. next section")
        .unwrap();
    core.split_section_native(0, 0, 13).unwrap();
    core.insert_memo_at(0, 0, 6, 12, "Reviewer", "first note")
        .unwrap();
    let mut bytes = core.export_hwp_native().unwrap();
    for expected in ["first note", "edited note"] {
        assert!(!section_records(&bytes, 0).iter().any(|r| r.0 == 93));
        assert_eq!(tail(&bytes, 1).iter().filter(|r| r.0 == 93).count(), 1);
        let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
        let list: serde_json::Value = serde_json::from_str(&reopened.get_memo_list_json()).unwrap();
        assert_eq!(list[0]["text"], expected);
        assert_eq!(list[0]["sectionIndex"], 0);
        assert_eq!(list[0]["startCharIdx"], 6);
        assert_eq!(list[0]["endCharIdx"], 12);
        let id = list[0]["id"].as_u64().unwrap() as u32;
        if expected == "first note" {
            reopened.set_memo_text(id, "edited note").unwrap();
        } else {
            reopened.remove_memo(id).unwrap();
        }
        bytes = reopened.export_hwp_native().unwrap();
    }
    assert!(!section_records(&bytes, 1).iter().any(|r| r.0 == 93));
    assert_eq!(
        DocumentCore::from_bytes(&bytes)
            .unwrap()
            .get_memo_list_json(),
        "[]"
    );
}

#[test]
fn direct_hwp_parser_preserves_tail_without_core_load_fixups() {
    for name in [
        "samples/exam_math_8.hwp",
        "samples/hwpctl_ParameterSetID_Item_v1.2.hwp",
    ] {
        let original = sample(name);
        let mut doc = rhwp::parser::parse_hwp(&original).unwrap();
        let saved = serialize_hwp(&doc).expect("직접 parse_hwp 반환값도 그대로 저장할 수 있다");
        for section in 0..doc.sections.len() {
            assert_eq!(tail(&saved, section), tail(&original, section));
        }
        doc.sections[0].paragraphs[0].text.insert(0, 'A');
        let edited = serialize_hwp(&doc).expect("본문 변경은 목록의 의미를 바꾸지 않는다");
        assert_eq!(tail(&edited, 0), tail(&original, 0));
    }
    let mut doc = rhwp::parser::parse_hwp(&sample("samples/exam_math_8.hwp")).unwrap();
    assert!(!doc.sections[0].section_def.master_pages.is_empty());
    doc.sections[0].section_def.master_pages.clear();
    // 바탕쪽 모델이 원본 목록과 어긋나면 낡은 원본 대신 모델(바탕쪽 없음)로 다시 쓴다.
    let saved = serialize_hwp(&doc).expect("바탕쪽 모델로 다시 쓴다");
    assert!(rhwp::parser::parse_hwp(&saved).unwrap().sections[0]
        .section_def
        .master_pages
        .is_empty());
}

#[test]
fn extension_master_lists_survive_body_edit_in_source_order() {
    for name in ["samples/exam_math_8.hwp", "samples/exam_science.hwp"] {
        let original = sample(name);
        let expected = tail(&original, 0);
        assert!(!expected.is_empty());
        let kinds: Vec<_> = expected
            .iter()
            .filter(|r| r.0 == 72 && r.1 == 1)
            .map(|r| u16::from_le_bytes(r.2[18..20].try_into().unwrap()))
            .collect();
        assert!(kinds.contains(&4), "독립 원본에 유실된 종류 4가 있다");
        if name == "samples/exam_science.hwp" {
            assert!(kinds.contains(&5) && kinds.contains(&6) && kinds.contains(&7));
        }
        assert_eq!(
            tail(&edit(&original, 0, "A"), 0),
            expected,
            "{name}: 목록 본문·미해석 레코드·소속·순서를 모두 보존"
        );
    }
}

#[test]
fn native_memo_numbers_and_contents_survive_body_edit() {
    for name in [AIFT, "samples/issue5866/memo_field_hwp5.hwp"] {
        let original = sample(name);
        let core = DocumentCore::from_bytes(&original).unwrap();
        let section = core.document().sections.len() - 1;
        let expected = tail(&original, section);
        let numbers: Vec<_> = expected
            .iter()
            .filter(|r| r.0 == 93)
            .map(|r| u32::from_le_bytes(r.2[..4].try_into().unwrap()))
            .collect();
        assert_eq!(numbers, if name == AIFT { vec![1, 2] } else { vec![1] });
        assert_eq!(
            tail(&edit(&original, section, "A"), section),
            expected,
            "메모 번호·목록 본문이 각각 한 번만 저장된다"
        );
    }
}

fn memo_begin_markers(bytes: &[u8], section: usize) -> Vec<Vec<u8>> {
    section_records(bytes, section)
        .into_iter()
        .filter(|r| r.0 == 67)
        .flat_map(|(_, _, payload)| {
            (0..payload.len().saturating_sub(15))
                .step_by(2)
                .filter(|&i| payload[i..i + 6] == [3, 0, 0x65, 0x6d, 0x25, 0x25])
                .map(|i| payload[i..i + 16].to_vec())
                .collect::<Vec<_>>()
        })
        .collect()
}

#[test]
fn unknown_header_memo_keeps_distinct_begin_slot_identity() {
    for name in [AIFT, "samples/issue5866/memo_field_hwp5.hwp"] {
        let original = sample(name);
        let count = DocumentCore::from_bytes(&original)
            .unwrap()
            .document()
            .sections
            .len();
        let section = count - 1;
        let saved = edit(&original, section, "A");
        let expected: Vec<_> = (0..count)
            .flat_map(|s| memo_begin_markers(&original, s))
            .collect();
        assert!(!expected.is_empty(), "원본 본문에는 %%me 시작 슬롯이 있다");
        let actual: Vec<_> = (0..count)
            .flat_map(|s| memo_begin_markers(&saved, s))
            .collect();
        assert_eq!(
            actual, expected,
            "%unk CTRL_HEADER를 본문 %%me 슬롯의 대용으로 쓰면 메모 참조가 끊긴다"
        );
        // command·번호·ID가 담긴 %unk header도 동시에 보존한다.
        let headers = |bytes: &[u8]| -> Vec<_> {
            (0..count)
                .flat_map(|s| section_records(bytes, s))
                .filter(|r| r.0 == 71 && r.2.windows(8).any(|w| w == b"M\0E\0M\0O\0"))
                .collect()
        };
        assert_eq!(headers(&saved), headers(&original));
    }
}

#[test]
fn repeated_save_does_not_duplicate_tail_and_preserves_both_edits() {
    let original = sample("samples/exam_math_8.hwp");
    let first = edit(&original, 0, "A");
    let second = edit(&first, 0, "B");
    assert_eq!(tail(&second, 0), tail(&original, 0));
    assert!(DocumentCore::from_bytes(&second)
        .unwrap()
        .document()
        .sections[0]
        .paragraphs[0]
        .text
        .starts_with("BA"));
}

#[test]
fn editing_other_section_keeps_memo_owner_and_ordinary_master_controls() {
    let original = sample(AIFT);
    let count = DocumentCore::from_bytes(&original)
        .unwrap()
        .document()
        .sections
        .len();
    let saved = edit(&original, 0, "A");
    for section in 1..count {
        assert_eq!(
            section_records(&saved, section),
            section_records(&original, section),
            "다른 구역의 저장 소유를 옮기거나 재작성하면 안 된다"
        );
    }
    for name in ["samples/exam_kor.hwp", "samples/exam_eng.hwp"] {
        let original = sample(name);
        let before = DocumentCore::from_bytes(&original).unwrap();
        let saved = edit(&original, 0, "A");
        let after = DocumentCore::from_bytes(&saved).unwrap();
        assert_eq!(
            serde_json::to_value(&before.document().sections[0].section_def.master_pages).unwrap(),
            serde_json::to_value(&after.document().sections[0].section_def.master_pages).unwrap(),
            "정상 바탕쪽의 적용 의미와 본문 보존: {name}"
        );
        assert_eq!(tail(&saved, 0), tail(&original, 0));
    }
}

#[test]
fn changed_master_model_rewrites_stale_tail_from_model() {
    let core = DocumentCore::from_bytes(&sample("samples/exam_math_8.hwp")).unwrap();
    let mut model = core.document().clone();
    let masters = &mut model.sections[0].section_def.master_pages;
    assert!(!masters.is_empty());
    // 원본 끝 목록이 저장하던 확장 바탕쪽을 모델에서 뺀다.
    masters.retain(|m| !m.is_extension);
    let base = masters.len();
    assert!(base > 0);
    // 낡은 원본 목록을 다시 쓰지 않고 바뀐 바탕쪽 모델로 목록을 다시 쓴다.
    let saved = serialize_hwp(&model).expect("바탕쪽 모델로 다시 쓴다");
    assert!(
        tail(&saved, 0).is_empty(),
        "뺀 확장 바탕쪽 목록을 다시 쓰지 않는다"
    );
    let reopened = DocumentCore::from_bytes(&saved).unwrap();
    let masters = &reopened.document().sections[0].section_def.master_pages;
    assert_eq!(masters.len(), base);
    assert!(masters.iter().all(|m| !m.is_extension));
}

fn extension_masters(core: &DocumentCore, section: usize) -> usize {
    core.document().sections[section]
        .section_def
        .master_pages
        .iter()
        .filter(|master| master.is_extension)
        .count()
}

#[test]
fn split_and_merge_keep_extension_master_lists() {
    let original = sample("samples/exam_math_8.hwp");
    let expected = tail(&original, 0);
    let mut core = DocumentCore::from_bytes(&original).unwrap();
    let masters = extension_masters(&core, 0);
    assert!(masters > 0);
    core.split_section_native(0, 1, 0)
        .expect("바탕쪽 목록이 있는 구역도 나눈다");
    let saved = core.export_hwp_native().expect("나눈 문서 저장");
    assert_eq!(
        tail(&saved, 0),
        expected,
        "앞 구역은 원본 목록을 그대로 쓴다"
    );
    let reopened = DocumentCore::from_bytes(&saved).unwrap();
    assert_eq!(reopened.document().sections.len(), 2);
    assert_eq!(extension_masters(&reopened, 0), masters);
    assert_eq!(
        extension_masters(&reopened, 1),
        masters,
        "새 구역은 바탕쪽을 잇는다"
    );
    core.merge_section_native(1)
        .expect("바탕쪽 목록이 있는 구역도 합친다");
    let saved = core.export_hwp_native().expect("합친 문서 저장");
    assert_eq!(tail(&saved, 0), expected);
    let reopened = DocumentCore::from_bytes(&saved).unwrap();
    assert_eq!(reopened.document().sections.len(), 1);
    assert_eq!(extension_masters(&reopened, 0), masters);
}

#[test]
fn split_and_merge_move_memo_lists_with_the_last_section() {
    let original = sample("samples/issue5866/memo_field_hwp5.hwp");
    let mut core = DocumentCore::from_bytes(&original).unwrap();
    let last = core.document().sections.len() - 1;
    let expected = tail(&original, last);
    assert!(expected.iter().any(|r| r.0 == 93));
    core.split_section_native(last, 0, 1).unwrap();
    let saved = core.export_hwp_native().unwrap();
    assert!(tail(&saved, last).is_empty());
    assert_eq!(
        tail(&saved, last + 1),
        expected,
        "새 마지막 구역이 메모 목록을 그대로 쓴다"
    );
    core.merge_section_native(last + 1).unwrap();
    let saved = core.export_hwp_native().unwrap();
    assert_eq!(tail(&saved, last), expected);
}

#[test]
fn removed_memo_anchor_cannot_replay_orphan_tail() {
    let core = DocumentCore::from_bytes(&sample("samples/issue5866/memo_field_hwp5.hwp")).unwrap();
    let mut model = core.document().clone();
    let mut removed = false;
    for para in &mut model.sections[0].paragraphs {
        para.controls.retain(|c| {
            let memo = matches!(c, Control::Field(f) if f.command.starts_with("MEMO/"));
            removed |= memo;
            !memo
        });
    }
    assert!(removed, "원본의 실제 본문 MEMO anchor를 제거한다");
    // #8017부터 HWP5 메모 목록은 원본 tail이 아니라 메모 필드(`memo_paragraphs`)가 소유한다.
    // anchor를 지우면 본문 목록도 함께 사라지므로 저장은 성공하고, 사라진 목록을 다시 쓰지 않는다.
    let saved = serialize_hwp(&model).expect("모델이 소유한 메모 목록은 anchor와 함께 저장된다");
    let last = CfbReader::open(&saved).unwrap().section_count() as usize - 1;
    assert!(
        tail(&saved, last).iter().all(|r| r.0 != 93),
        "소유 anchor가 사라진 메모 목록(MEMO_LIST)을 원본 그대로 다시 쓰면 안 된다"
    );
    assert!(
        (0..=last).all(|s| memo_begin_markers(&saved, s).is_empty()),
        "지운 메모의 시작 표식도 남지 않는다"
    );
}

#[test]
fn synthesized_section_definition_does_not_take_tail_owned_masters() {
    let core = DocumentCore::from_bytes(&sample("samples/exam_math_8.hwp")).unwrap();
    let mut model = core.document().clone();
    let expected = serde_json::to_value(&model.sections[0].section_def.master_pages).unwrap();
    model.sections[0].paragraphs[0]
        .controls
        .retain(|c| !matches!(c, Control::SectionDef(_)));
    let saved = serialize_hwp(&model).expect("구역 정의 보강 경로");
    let reopened = DocumentCore::from_bytes(&saved).unwrap();
    assert_eq!(
        serde_json::to_value(&reopened.document().sections[0].section_def.master_pages).unwrap(),
        expected,
        "독립 tail 저장 소유를 secd 안에 다시 생성하면 중복된다"
    );
}

#[test]
fn hwpx_without_native_tail_keeps_existing_memo_materialization() {
    let original = sample("samples/hwpx/aift.hwpx");
    let core = DocumentCore::from_bytes(&original).unwrap();
    let saved = core
        .export_hwp_with_adapter_snapshot()
        .expect("기존 HWPX→HWP 생성 경로");
    let reader = CfbReader::open(&saved).unwrap();
    let count = reader.section_count() as usize;
    let numbers: Vec<_> = (0..count)
        .flat_map(|s| section_records(&saved, s))
        .filter(|r| r.0 == 93)
        .map(|r| u32::from_le_bytes(r.2[..4].try_into().unwrap()))
        .collect();
    assert_eq!(
        numbers,
        vec![1, 2],
        "원본 없는 HWPX 메모 목록 생성은 유지한다"
    );
    let markers: Vec<_> = (0..count)
        .flat_map(|s| memo_begin_markers(&saved, s))
        .collect();
    assert_eq!(
        markers.len(),
        2,
        "목록과 연결되는 시작 슬롯도 각각 존재한다"
    );
    assert!(DocumentCore::from_bytes(&saved).is_ok());
}

/// 구역 정의 자식에 바탕쪽 둘(양 쪽·홀수 쪽)을 두고, 그 사이에 영역 0×0 목록(바탕쪽이 아닌 원본 목록)을 끼운
/// HWP. 0×0 목록은 첫 바탕쪽 목록을 그대로 복제하고 영역만 0으로 바꾼다. (저장본, 끼운 레코드)를 돌려준다.
fn hwp_with_zero_area_list_between_masters() -> (Vec<u8>, Vec<RecordTuple>) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "첫 문단").unwrap();
    core.split_paragraph_native(0, 0, 4, None).unwrap();
    core.insert_text_native(0, 1, 0, "둘째 문단").unwrap();
    core.create_master_page_native(0, r#"{"applyTo":0}"#)
        .unwrap();
    core.create_master_page_native(0, r#"{"applyTo":2}"#)
        .unwrap();
    let mut doc = rhwp::parser::parse_hwp(&core.export_hwp_native().unwrap()).unwrap();
    let section = &mut doc.sections[0];
    let records = &section.section_def.extra_child_records;
    let top = records
        .iter()
        .filter(|r| r.tag_id == 72)
        .map(|r| r.level)
        .min()
        .unwrap();
    let starts: Vec<usize> = records
        .iter()
        .enumerate()
        .filter(|(_, r)| r.tag_id == 72 && r.level == top)
        .map(|(i, _)| i)
        .collect();
    assert_eq!(starts.len(), 2, "바탕쪽 목록 둘");
    let mut zero: Vec<_> = records[starts[0]..starts[1]].to_vec();
    zero[0].data[8..16].fill(0);
    let inserted: Vec<RecordTuple> = zero
        .iter()
        .map(|r| (r.tag_id, r.level, r.data.clone()))
        .collect();
    let mut with_zero = records[..starts[1]].to_vec();
    with_zero.extend(zero);
    with_zero.extend_from_slice(&records[starts[1]..]);
    section.section_def.extra_child_records = with_zero.clone();
    // HWP 저장은 첫 문단의 구역 정의 컨트롤을 쓴다.
    for control in &mut section.paragraphs[0].controls {
        if let Control::SectionDef(def) = control {
            def.extra_child_records = with_zero.clone();
        }
    }
    section.raw_stream = None;
    (serialize_hwp(&doc).unwrap(), inserted)
}

/// 구역 레코드 안에 `group`이 그대로(같은 차례·태그·수준·바이트) 들어 있는지.
fn contains_group(records: &[RecordTuple], group: &[RecordTuple]) -> bool {
    records.windows(group.len()).any(|window| window == group)
}

#[test]
fn zero_area_section_def_list_survives_split_merge_and_master_rewrite_byte_for_byte() {
    let (bytes, zero) = hwp_with_zero_area_list_between_masters();
    assert!(contains_group(&section_records(&bytes, 0), &zero));
    let masters = |core: &DocumentCore| core.document().sections[0].section_def.master_pages.len();
    let mut core = DocumentCore::from_bytes(&bytes).unwrap();
    assert_eq!(masters(&core), 2, "0×0 목록은 바탕쪽이 아니다");

    core.split_section_native(0, 1, 0)
        .expect("0×0 목록이 있는 구역도 나눈다");
    core.merge_section_native(1)
        .expect("0×0 목록이 있는 구역도 합친다");
    let saved = core.export_hwp_native().expect("나누고 합친 문서 저장");
    assert!(
        contains_group(&section_records(&saved, 0), &zero),
        "0×0 목록은 원본 그대로 남는다"
    );
    let reopened = DocumentCore::from_bytes(&saved).unwrap();
    assert_eq!(masters(&reopened), 2);

    // 바탕쪽을 고쳐 원본 바탕쪽 목록을 모델이 다시 써도 0×0 목록은 원본 그대로 남는다.
    core.delete_master_page_native(0, 17)
        .expect("바탕쪽을 지운다");
    let saved = core
        .export_hwp_native()
        .expect("0×0 목록이 있어도 바탕쪽을 다시 써 저장한다");
    assert!(contains_group(&section_records(&saved, 0), &zero));
    let reopened = DocumentCore::from_bytes(&saved).unwrap();
    assert_eq!(masters(&reopened), 1, "남은 바탕쪽 하나");
}
