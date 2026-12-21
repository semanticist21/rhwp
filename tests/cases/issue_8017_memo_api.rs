//! [#8017] Memo read/edit API: `getMemoList`, `insertMemo`, `insertMemoByPath`,
//! `setMemoText`, `removeMemo` through the native `DocumentCore` entries.

use rhwp::document_core::DocumentCore;
use rhwp::model::control::{Control, Field, Parameter};
use rhwp::model::paragraph::{CharShapeRef, Paragraph};
use serde_json::Value;

fn sample(rel: &str) -> Vec<u8> {
    let path = format!("{}/samples/{rel}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read(&path).unwrap_or_else(|e| panic!("read {path}: {e}"))
}

/// A blank document whose first paragraph holds `text`.
fn core_with(text: &str) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    if !text.is_empty() {
        core.insert_text_native(0, 0, 0, text).unwrap();
    }
    core
}

fn memo_list(core: &DocumentCore) -> Vec<Value> {
    serde_json::from_str::<Value>(&core.get_memo_list_json())
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

fn inserted_id(json: &str) -> u32 {
    let value: Value = serde_json::from_str(json).unwrap();
    assert_eq!(value["ok"], true, "{json}");
    value["id"].as_u64().unwrap() as u32
}

fn is_memo(field: &Field) -> bool {
    field.command.starts_with("MEMO/")
}

fn first_para(core: &DocumentCore) -> &Paragraph {
    &core.document().sections[0].paragraphs[0]
}

fn memo_fields(paragraphs: &[Paragraph]) -> Vec<&Field> {
    paragraphs
        .iter()
        .flat_map(|para| &para.controls)
        .filter_map(|ctrl| match ctrl {
            Control::Field(field) if is_memo(field) => Some(field),
            _ => None,
        })
        .collect()
}

fn first_memo_mut(core: &mut DocumentCore) -> &mut Field {
    core.document_mut().sections[0].paragraphs[0]
        .controls
        .iter_mut()
        .find_map(|ctrl| match ctrl {
            Control::Field(field) if is_memo(field) => Some(field),
            _ => None,
        })
        .expect("a memo field")
}

fn integer_param(field: &Field, key: &str) -> Option<i64> {
    field.parameters.items.iter().find_map(|item| match item {
        Parameter::Integer {
            name: Some(name),
            value,
        } if name == key => Some(*value),
        _ => None,
    })
}

fn string_param(field: &Field, key: &str) -> Option<String> {
    field.parameters.items.iter().find_map(|item| match item {
        Parameter::String {
            name: Some(name),
            value,
            ..
        } if name == key => Some(value.clone()),
        _ => None,
    })
}

#[test]
fn author_drops_command_separators_and_is_limited_to_64_units() {
    let mut core = core_with("abcdef");
    core.insert_memo_at(0, 0, 0, 1, "  A/B\\C;D\nE  ", "x")
        .unwrap();
    core.insert_memo_at(0, 0, 1, 2, "", "y").unwrap();
    let list = memo_list(&core);
    assert_eq!(list[0]["author"], "ABCDE");
    assert_eq!(list[1]["author"], "");

    let error = core
        .insert_memo_at(0, 0, 2, 3, &"가".repeat(65), "z")
        .unwrap_err();
    assert_eq!(error.code.as_str(), "memo_invalid_author");
    core.insert_memo_at(0, 0, 2, 3, &"가".repeat(64), "z")
        .unwrap();
    let author = memo_list(&core)[2]["author"].as_str().unwrap().to_string();
    assert_eq!(author.encode_utf16().count(), 64);
}

#[test]
fn the_memo_command_carries_shape_number_creation_time_and_author() {
    let mut core = core_with("anchor");
    let now = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as i64
    };
    let before = now();
    core.insert_memo_at(0, 0, 0, 6, "hancom", "body").unwrap();
    let after = now();
    let list = memo_list(&core);
    let field = memo_fields(std::slice::from_ref(first_para(&core)))[0];
    let tokens: Vec<&str> = field.command.split('/').collect();
    assert_eq!(tokens[0], "MEMO");
    // 한컴 12.30은 구역의 메모 모양을 가리키는 65535를 쓴다.
    assert_eq!(tokens[1], "65535");
    assert_eq!(tokens[2], list[0]["index"].to_string());
    // 두 id 칸은 만든 때의 FILETIME(UTC, 1601년부터 100ns) 아래·위 32비트다.
    let ticks = (tokens[4].parse::<u64>().unwrap() << 32) | tokens[3].parse::<u64>().unwrap();
    let written = (ticks / 10_000) as i64 - 11_644_473_600_000;
    assert!(
        (before..=after).contains(&written),
        "{written} ∉ {before}..={after}"
    );
    assert_eq!(list[0]["time"].as_i64(), Some(written));
    assert!(list[0]["date"].is_string());
    assert_eq!(tokens[5], "hancom");
    assert_eq!(tokens[6], "\\;;");
    assert_eq!(list[0]["author"], "hancom");
}

#[test]
fn memo_text_joins_body_paragraphs_with_newlines() {
    let mut core = core_with("anchor");
    core.insert_memo_at(0, 0, 0, 6, "t", "첫 줄\n\n끝").unwrap();
    assert_eq!(memo_list(&core)[0]["text"], "첫 줄\n\n끝");
}

#[test]
fn memo_body_splits_lines_and_keeps_a_trailing_empty_paragraph() {
    let mut core = core_with("anchor");
    core.insert_memo_at(0, 0, 0, 6, "t", "one\n\ntwo\n")
        .unwrap();
    let field = memo_fields(std::slice::from_ref(first_para(&core)))[0];
    let texts: Vec<&str> = field
        .memo_paragraphs
        .iter()
        .map(|para| para.text.as_str())
        .collect();
    assert_eq!(texts, ["one", "", "two", ""]);
}

#[test]
fn mixed_styles_are_editable_but_objects_are_protected() {
    let mut core = core_with("anchor");
    let id = inserted_id(&core.insert_memo_at(0, 0, 0, 6, "t", "한 줄").unwrap());
    assert_eq!(memo_list(&core)[0]["editable"], true);
    assert_eq!(memo_list(&core)[0]["readOnlyReason"], Value::Null);

    first_memo_mut(&mut core).memo_paragraphs[0].char_shapes = vec![
        CharShapeRef {
            start_pos: 0,
            char_shape_id: 1,
        },
        CharShapeRef {
            start_pos: 2,
            char_shape_id: 2,
        },
    ];
    let list = memo_list(&core);
    assert_eq!(list[0]["editable"], true);
    assert_eq!(list[0]["readOnlyReason"], Value::Null);
    core.set_memo_text(id, "new").unwrap();
    let line = &first_memo_mut(&mut core).memo_paragraphs[0];
    assert_eq!(line.text, "new");
    assert_eq!(line.char_shape_id_at(0), Some(1));
    assert_eq!(line.char_shape_id_at(1), Some(1));
    assert_eq!(line.char_shape_id_at(2), Some(2));

    first_memo_mut(&mut core).memo_paragraphs[0]
        .controls
        .push(Control::Table(Default::default()));
    assert_eq!(memo_list(&core)[0]["readOnlyReason"], "object");
    assert_eq!(
        core.set_memo_text(id, "바꿈").unwrap_err().code.as_str(),
        "memo_read_only"
    );
    assert_eq!(memo_list(&core)[0]["text"], "new");

    // A read-only memo can still be removed.
    core.remove_memo(id).unwrap();
    assert_eq!(core.get_memo_list_json(), "[]");
}

#[test]
fn insert_and_remove_keep_anchor_text_and_slots_consistent() {
    let mut core = core_with("앞뒤");
    let (ranges, controls, chars) = {
        let para = first_para(&core);
        (
            para.field_ranges.len(),
            para.controls.len(),
            para.char_count,
        )
    };
    let id = inserted_id(&core.insert_memo_at(0, 0, 1, 1, "t", "메모 본문").unwrap());
    {
        let para = first_para(&core);
        assert_eq!(para.text, "앞뒤");
        assert_eq!(para.field_ranges.len(), ranges + 1);
        let range = para.field_ranges.last().unwrap();
        assert_eq!((range.start_char_idx, range.end_char_idx), (1, 1));
        assert_eq!(para.controls.len(), controls + 1);
        // The begin slot is 8 code units, the end marker 8 more.
        assert_eq!(para.char_count, chars + 16);
    }
    core.remove_memo(id).unwrap();
    let para = first_para(&core);
    assert_eq!(para.text, "앞뒤");
    assert_eq!(para.field_ranges.len(), ranges);
    assert_eq!(para.controls.len(), controls);
    assert_eq!(para.char_count, chars);
}

#[test]
fn insert_rejects_overlap_but_allows_zero_length_anchors_on_the_boundary() {
    let mut core = core_with("abcdef");
    core.insert_memo_at(0, 0, 1, 3, "t", "a").unwrap();
    let error = core.insert_memo_at(0, 0, 2, 4, "t", "b").unwrap_err();
    assert_eq!(error.code.as_str(), "memo_overlap");
    core.insert_memo_at(0, 0, 1, 1, "t", "c").unwrap();
    core.insert_memo_at(0, 0, 3, 3, "t", "d").unwrap();
    assert_eq!(memo_list(&core).len(), 3);
}

#[test]
fn text_limit_counts_utf16_units() {
    const MAX: usize = 100_000;
    let mut core = core_with("abcd");
    core.insert_memo_at(0, 0, 0, 1, "t", &"가".repeat(MAX))
        .unwrap();
    let error = core
        .insert_memo_at(0, 0, 1, 2, "t", &"가".repeat(MAX + 1))
        .unwrap_err();
    assert_eq!(error.code.as_str(), "memo_text_too_long");
    // An emoji is two UTF-16 units.
    core.insert_memo_at(0, 0, 1, 2, "t", &"😀".repeat(MAX / 2))
        .unwrap();
    let error = core
        .insert_memo_at(0, 0, 2, 3, "t", &"😀".repeat(MAX / 2 + 1))
        .unwrap_err();
    assert_eq!(error.code.as_str(), "memo_text_too_long");
}

/// A document opened from a file keeps each section's original stream until an
/// edit marks it dirty; a memo text change that did not mark it was lost on save.
#[test]
fn set_memo_text_reaches_the_saved_file() {
    let mut core = core_with("anchor");
    core.insert_memo_at(0, 0, 0, 6, "tester", "body").unwrap();
    let saved = core.export_hwp_native().unwrap();

    let mut reopened = DocumentCore::from_bytes(&saved).unwrap();
    let id = memo_list(&reopened)[0]["id"].as_u64().unwrap() as u32;
    reopened.begin_batch_native().unwrap();
    reopened.set_memo_text(id, "new body").unwrap();
    reopened.end_batch_native().unwrap();
    let resaved = reopened.export_hwp_native().unwrap();

    let again = DocumentCore::from_bytes(&resaved).unwrap();
    assert_eq!(memo_list(&again)[0]["text"], "new body");
}

#[test]
fn inserting_a_style_after_a_memo_edit_keeps_the_new_body() {
    use rhwp::wasm_api::HwpDocument;

    let mut core = core_with("anchor");
    core.insert_memo_at(0, 0, 0, 6, "tester", "original")
        .unwrap();
    let mut doc = HwpDocument::new(&core.export_hwp_native().unwrap()).unwrap();
    let list: Value = serde_json::from_str(&doc.get_memo_list()).unwrap();
    let id = list[0]["id"].as_u64().unwrap() as u32;
    doc.set_memo_text(id, "edited").unwrap();
    assert_eq!(doc.create_style(r#"{"name":"Memo style","index":1}"#), 1);
    let saved = DocumentCore::from_bytes(&doc.export_hwp().unwrap()).unwrap();
    assert_eq!(memo_list(&saved)[0]["text"], "edited");
}

#[test]
fn deleting_the_whole_anchor_removes_the_memo_and_a_part_keeps_it() {
    let mut core = core_with("hello world");
    core.insert_memo_at(0, 0, 0, 5, "t", "body").unwrap();
    core.delete_text_native(0, 0, 0, 5).unwrap();
    assert_eq!(first_para(&core).text, " world");
    assert_eq!(
        core.get_memo_list_json(),
        "[]",
        "the memo went with its whole anchor"
    );

    let mut core = core_with("hello world");
    core.insert_memo_at(0, 0, 0, 5, "t", "body").unwrap();
    core.delete_text_native(0, 0, 1, 2).unwrap();
    assert_eq!(first_para(&core).text, "hlo world");
    let list = memo_list(&core);
    assert_eq!(list.len(), 1, "a shortened anchor keeps its memo");
    assert_eq!(
        (
            list[0]["startCharIdx"].clone(),
            list[0]["endCharIdx"].clone()
        ),
        (0.into(), 3.into())
    );
}

#[test]
fn native_replace_keeps_a_memo_until_its_whole_anchor_is_deleted() {
    let mut core = core_with("hello world");
    core.insert_memo_at(0, 0, 0, 5, "tester", "body").unwrap();
    core.replace_text_native(0, 0, 0, 5, "HELLO").unwrap();
    let list = memo_list(&core);
    assert_eq!(
        list[0]["text"], "body",
        "a replacement with text keeps the memo"
    );
    assert_eq!(
        (
            list[0]["startCharIdx"].clone(),
            list[0]["endCharIdx"].clone()
        ),
        (0.into(), 5.into())
    );

    core.replace_text_native(0, 0, 0, 5, "").unwrap();
    assert_eq!(core.get_memo_list_json(), "[]");
}

#[test]
fn replace_all_keeps_a_memo_over_replaced_text_and_drops_it_on_empty_text() {
    let mut core = core_with("hello world");
    core.insert_memo_at(0, 0, 0, 5, "tester", "body").unwrap();
    core.replace_all_native("hello", "HELLO!", true).unwrap();
    assert_eq!(first_para(&core).text, "HELLO! world");
    let list = memo_list(&core);
    assert_eq!(list.len(), 1, "text replacement keeps the memo");
    assert_eq!(
        (
            list[0]["startCharIdx"].clone(),
            list[0]["endCharIdx"].clone()
        ),
        (0.into(), 6.into())
    );

    core.replace_all_native("HELLO!", "", true).unwrap();
    assert_eq!(first_para(&core).text, " world");
    assert_eq!(core.get_memo_list_json(), "[]");
}

#[test]
fn the_hancom_hwp5_sample_reads_its_memo_body() {
    let doc = rhwp::parser::parse_document(&sample("issue5866/memo_field_hwp5.hwp"))
        .expect("parse the Hancom memo sample");
    let memos: Vec<&Field> = doc
        .sections
        .iter()
        .flat_map(|section| memo_fields(&section.paragraphs))
        .collect();
    assert_eq!(memos.len(), 1, "one memo in the Hancom sample");
    assert!(
        memos[0]
            .memo_paragraphs
            .iter()
            .any(|para| !para.text.trim().is_empty()),
        "the memo body paragraphs were assigned to the field"
    );
}

/// A memo copied and pasted in the same document gets a new number, and the HWPX
/// writer writes that number rather than the copied original parameters.
#[test]
fn a_pasted_hwpx_memo_is_written_with_its_new_number() {
    let mut core = DocumentCore::from_bytes(&sample("hwpx/aift.hwpx")).unwrap();
    let before = memo_list(&core);
    let next = before
        .iter()
        .map(|memo| memo["index"].as_u64().unwrap())
        .max()
        .expect("the sample has memos")
        + 1;
    let (section, para) = {
        let memo = &before[0];
        assert_eq!(memo["path"], Value::Null, "a body memo");
        (
            memo["sectionIndex"].as_u64().unwrap() as usize,
            memo["paraIndex"].as_u64().unwrap() as usize,
        )
    };
    let source_field = memo_fields(std::slice::from_ref(
        &core.document().sections[section].paragraphs[para],
    ))[0];
    let source_command = source_field.command.clone();
    let source_date = string_param(source_field, "CreateDateTime");
    let para_len = core.document().sections[section].paragraphs[para]
        .text
        .chars()
        .count();
    core.copy_selection_native(section, para, 0, para, para_len)
        .unwrap();
    let last = core.document().sections[section].paragraphs.len() - 1;
    let last_len = core.document().sections[section].paragraphs[last]
        .text
        .chars()
        .count();
    core.paste_internal_native(section, last, last_len).unwrap();

    let after = memo_list(&core);
    assert!(
        after
            .iter()
            .any(|memo| memo["index"].as_u64() == Some(next)),
        "the pasted memo takes number {next}"
    );

    let written = core.export_hwpx_native().unwrap();
    let reread = rhwp::parser::hwpx::parse_hwpx(&written).unwrap();
    let pasted: Vec<&Field> = reread
        .sections
        .iter()
        .flat_map(|section| memo_fields(&section.paragraphs))
        .filter(|field| integer_param(field, "Number") == Some(next as i64))
        .collect();
    assert_eq!(
        pasted.len(),
        1,
        "the written HWPX carries number {next} once"
    );
    assert_eq!(
        pasted[0].command.split('/').skip(3).collect::<Vec<_>>(),
        source_command.split('/').skip(3).collect::<Vec<_>>(),
        "복사해도 원래 생성 시각과 작성자가 보존된다"
    );
    assert!(before[0]["date"].is_string());
    assert_eq!(
        string_param(pasted[0], "CreateDateTime").as_deref(),
        source_date.as_deref()
    );
    let reloaded = DocumentCore::from_bytes(&written).unwrap();
    let pasted_memo = memo_list(&reloaded)
        .into_iter()
        .find(|memo| memo["index"].as_u64() == Some(next))
        .unwrap();
    assert_eq!(pasted_memo["date"], before[0]["date"]);
    assert_eq!(string_param(pasted[0], "ID"), Some(format!("memo{next}")));
    assert_eq!(
        string_param(pasted[0], "Command").as_deref(),
        Some(pasted[0].command.as_str())
    );
}

#[test]
fn the_insert_argument_is_read_as_json() {
    let mut core = core_with("abcdefgh");
    let id = inserted_id(
        &core
            .insert_memo_json_native(0, 0, 0, 1, r#"{"author": "AA", "text": "x\/y\b\fé"}"#)
            .unwrap(),
    );
    let list = memo_list(&core);
    assert_eq!(list[0]["id"].as_u64(), Some(id as u64));
    assert_eq!(list[0]["author"], "AA");
    // `\b` and `\f` decode to C0 controls, which a memo body does not keep.
    assert_eq!(list[0]["text"], "x/yé");

    core.insert_memo_json_native(0, 0, 1, 2, r#"{"text":"only"}"#)
        .unwrap();
    assert_eq!(memo_list(&core)[1]["author"], "");
    assert_eq!(memo_list(&core)[1]["text"], "only");

    for bad in [
        "[]",
        r#"{"text":1}"#,
        r#"{"author":null,"text":"x"}"#,
        "not json",
    ] {
        let error = core.insert_memo_json_native(0, 0, 2, 3, bad).unwrap_err();
        assert_eq!(error.code.as_str(), "memo_insert_failed", "{bad}");
    }
    assert_eq!(memo_list(&core).len(), 2);
}

#[test]
fn insert_by_path_reads_the_cell_path_and_json() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let table: Value =
        serde_json::from_str(&core.create_table_native(0, 0, 0, 1, 2).unwrap()).unwrap();
    let ppi = table["paraIdx"].as_u64().unwrap() as usize;
    let ci = table["controlIdx"].as_u64().unwrap() as usize;
    core.insert_text_in_cell_native(0, ppi, ci, 1, 0, 0, "칸 메모")
        .unwrap();
    let path = format!(r#"[{{"controlIndex":{ci},"cellIndex":1,"cellParaIndex":0}}]"#);
    core.insert_memo_by_path_json_native(0, ppi, &path, 2, 4, r#"{"author":"a","text":"b"}"#)
        .unwrap();
    let list = memo_list(&core);
    assert_eq!(list.len(), 1);
    assert_eq!(list[0]["place"], "tableCell");
    assert_eq!(list[0]["text"], "b");
    let error = core
        .insert_memo_by_path_json_native(0, ppi, "not a path", 0, 1, r#"{"text":"c"}"#)
        .unwrap_err();
    assert_eq!(error.code.as_str(), "memo_invalid_range");
}

#[test]
fn typing_at_a_zero_length_memo_does_not_grow_it() {
    let mut core = core_with("hello");
    core.insert_memo_at(0, 0, 2, 2, "tester", "body").unwrap();

    core.insert_text_native(0, 0, 2, "ab").unwrap();
    assert_eq!(first_para(&core).text, "heabllo");
    let list = memo_list(&core);
    assert_eq!(
        (
            list[0]["startCharIdx"].clone(),
            list[0]["endCharIdx"].clone()
        ),
        (2.into(), 2.into()),
        "typed text stays outside a zero-length memo"
    );

    core.delete_text_native(0, 0, 2, 2).unwrap();
    assert_eq!(
        memo_list(&core)[0]["text"],
        "body",
        "deleting the typed text keeps the memo"
    );
}

#[test]
fn memo_text_control_characters_are_normalized() {
    let mut core = core_with("hello");
    let id = inserted_id(
        &core
            .insert_memo_at(0, 0, 0, 5, "tester", "a\r\nb\rc\u{1}d\te")
            .unwrap(),
    );
    let body = |core: &DocumentCore| -> Vec<String> {
        memo_fields(std::slice::from_ref(first_para(core)))[0]
            .memo_paragraphs
            .iter()
            .map(|para| para.text.clone())
            .collect()
    };
    assert_eq!(body(&core), ["a", "b", "cd\te"]);

    core.set_memo_text(id, "x\ry\u{7}").unwrap();
    assert_eq!(body(&core), ["x", "y"]);

    let saved = core.export_hwp_native().unwrap();
    let reopened = DocumentCore::from_bytes(&saved).unwrap();
    assert_eq!(
        body(&reopened),
        ["x", "y"],
        "the memo body survives an HWP save"
    );
}

/// A password guards opening only: memos in an opened password document are
/// editable, for HWP5 and HWPX alike, and opening does not touch the header.
#[test]
fn memos_in_an_opened_password_document_are_editable() {
    for rel in [
        "HWP5-password-123456.hwpx",
        "hwp3-sample16-hwp5-2024-password-123456.hwp",
    ] {
        let mut core = DocumentCore::from_bytes_with_password(&sample(rel), b"123456")
            .unwrap_or_else(|e| panic!("open {rel}: {e}"));
        let encrypted = core.document().header.encrypted;
        let first_text = core.document().sections[0]
            .paragraphs
            .iter()
            .position(|para| para.text.chars().count() >= 2)
            .expect("a paragraph with text");
        let id = inserted_id(
            &core
                .insert_memo_at(0, first_text, 0, 2, "t", "body")
                .unwrap_or_else(|e| panic!("{rel}: {}", e.to_json())),
        );
        assert_eq!(memo_list(&core)[0]["editable"], true, "{rel}");
        core.set_memo_text(id, "new").unwrap();
        core.remove_memo(id).unwrap();
        assert_eq!(core.document().header.encrypted, encrypted, "{rel}");
    }
}

#[test]
fn memos_in_a_distribution_document_are_read_only() {
    let mut core = core_with("anchor");
    let id = inserted_id(&core.insert_memo_at(0, 0, 0, 6, "t", "body").unwrap());
    core.document_mut().header.distribution = true;
    let list = memo_list(&core);
    assert_eq!(list[0]["editable"], false);
    assert_eq!(list[0]["readOnlyReason"], "protected");
    for error in [
        core.set_memo_text(id, "x").unwrap_err(),
        core.remove_memo(id).unwrap_err(),
        core.insert_memo_at(0, 0, 0, 0, "t", "y").unwrap_err(),
    ] {
        assert_eq!(error.code.as_str(), "memo_read_only");
    }
}

/// 한컴 12.30이 쓴 메모 명령의 두 id 칸은 만든 때의 FILETIME이다. 서울에서 09:33:20에 단
/// 메모는 `MEMO/65535/1/1112218336/31288509/kkomi/\;;`, HWPX `CreateDateTime`은
/// `2026-11-05T09:33:20Z`(지역 시각 뒤에 Z)였다.
#[test]
fn the_memo_time_is_the_filetime_hancom_writes() {
    let mut core = core_with("anchor");
    // 2026-11-05 00:33:20.782 UTC, 서울(+9시간)
    let json = r#"{"author":"kkomi","text":"첫 메모","time":1793838800782,"offset":540}"#;
    core.insert_memo_json_native(0, 0, 0, 6, json).unwrap();
    let field = memo_fields(std::slice::from_ref(first_para(&core)))[0].clone();
    assert_eq!(field.command, r"MEMO/65535/1/1112218336/31288509/kkomi/\;;");
    assert_eq!(
        memo_list(&core)[0]["time"].as_i64(),
        Some(1_793_838_800_782)
    );
    // 새 메모의 HWPX 매개변수는 한컴처럼 일곱 개이고 만든 때는 쓴 사람의 지역 시각이다.
    let named = |name: &str| {
        field.parameters.items.iter().find_map(|item| match item {
            Parameter::String {
                name: Some(key),
                value,
                ..
            } if key == name => Some(value.clone()),
            Parameter::Integer {
                name: Some(key),
                value,
            } if key == name => Some(value.to_string()),
            _ => None,
        })
    };
    assert_eq!(field.parameters.items.len(), 7);
    assert_eq!(
        named("CreateDateTime").as_deref(),
        Some("2026-11-05T09:33:20Z")
    );
    assert_eq!(named("Author").as_deref(), Some("kkomi"));
    assert_eq!(named("ID").as_deref(), Some("memo1"));
    assert_eq!(named("Number").as_deref(), Some("1"));
    assert_eq!(named("MemoShapeIDRef").as_deref(), Some("65535"));
    let reopened = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    // 한컴식 지역 시각은 저장본의 CreateDateTime에 남고, 목록의 date는 devel #9404처럼 명령의
    // FILETIME이 가리키는 UTC 순간이다.
    let saved = memo_fields(std::slice::from_ref(first_para(&reopened)))[0].clone();
    assert!(saved.parameters.items.iter().any(|item| matches!(
        item,
        Parameter::String { name: Some(key), value, .. }
            if key == "CreateDateTime" && value == "2026-11-05T09:33:20Z"
    )));
    assert_eq!(memo_list(&reopened)[0]["date"], "2026-11-05T00:33:20.782Z");
    assert_eq!(
        memo_list(&reopened)[0]["time"].as_i64(),
        Some(1_793_838_800_782)
    );
}

/// 시각이 아닌 id 칸(옛 rhwp가 만든 메모)은 만든 때가 없다.
#[test]
fn a_memo_without_a_filetime_has_no_time() {
    let mut core = core_with("anchor");
    core.insert_memo_at(0, 0, 0, 6, "t", "body").unwrap();
    for control in &mut core.document_mut().sections[0].paragraphs[0].controls {
        if let Control::Field(field) = control {
            field.command = r"MEMO/65535/1/7/2654435762/t/\;;".to_string();
        }
    }
    core.set_memo_text(memo_list(&core)[0]["id"].as_u64().unwrap() as u32, "x")
        .unwrap();
    assert_eq!(memo_list(&core)[0]["time"], Value::Null);
}

/// FILETIME 두 칸에 담을 수 없는 만든 때는 받지 않는다(넘침으로 엉뚱한 시각을 쓰지 않는다).
#[test]
fn an_unreadable_creation_time_is_refused() {
    let mut core = core_with("anchor");
    for time in ["1e16", "-5", "1e300"] {
        let json = format!(r#"{{"author":"t","text":"x","time":{time}}}"#);
        assert!(
            core.insert_memo_json_native(0, 0, 0, 6, &json).is_err(),
            "{time}"
        );
    }
    assert!(memo_list(&core).is_empty());
}

#[test]
fn multiline_memo_retains_character_and_paragraph_styles() {
    let mut core = core_with("글");
    let id = inserted_id(&core.insert_memo_at(0, 0, 0, 1, "t", "가나\n다라").unwrap());
    let lines = &mut first_memo_mut(&mut core).memo_paragraphs;
    lines[0].para_shape_id = 1;
    lines[0].char_shapes = vec![
        CharShapeRef {
            start_pos: 0,
            char_shape_id: 4,
        },
        CharShapeRef {
            start_pos: 1,
            char_shape_id: 0,
        },
    ];
    lines[1].para_shape_id = 2;
    lines[1].set_single_char_shape(3);
    for text in [
        "가\n나\n다라",
        "가나\n다라",
        "가나다\n라",
        "가\n나다라",
        "가나\n다라",
        "🙂가나\n다라",
    ] {
        core.set_memo_text(id, text).unwrap();
        assert_eq!(memo_list(&core)[0]["text"], text);
        let lines = &first_memo_mut(&mut core).memo_paragraphs;
        let last = lines.last().unwrap();
        assert_eq!(lines[0].para_shape_id, 1);
        assert_eq!(last.para_shape_id, 2);
        assert_eq!(
            last.char_shape_id_at(last.text.chars().count() - 1),
            Some(3)
        );
        let shape = |target| {
            lines.iter().find_map(|line| {
                let at = line.text.chars().position(|c| c == target)?;
                line.char_shape_id_at(at)
            })
        };
        assert_eq!(shape('가'), Some(4));
        assert_eq!(shape('나'), Some(0));
        assert_eq!(shape('다'), Some(3));
    }
}

#[test]
fn joining_and_splitting_three_memo_lines_keeps_middle_style() {
    let mut core = core_with("글");
    let id = inserted_id(&core.insert_memo_at(0, 0, 0, 1, "t", "가\n나\n다").unwrap());
    for (line, shape) in first_memo_mut(&mut core)
        .memo_paragraphs
        .iter_mut()
        .zip([4, 1, 0])
    {
        line.set_single_char_shape(shape);
    }
    for text in [
        "가!\n나!\n다!",
        "가\n나\n다",
        "가나\n다!",
        "가\n나\n다",
        "!가\n나다",
        "가나다",
        "가\n나\n다",
        "가나다",
        "!가나\n다!",
    ] {
        core.set_memo_text(id, text).unwrap();
        let lines = &first_memo_mut(&mut core).memo_paragraphs;
        let shapes = lines
            .iter()
            .flat_map(|line| {
                line.text
                    .chars()
                    .enumerate()
                    .filter(|(_, c)| *c != '!')
                    .map(move |(at, _)| line.char_shape_id_at(at))
            })
            .collect::<Vec<_>>();
        assert_eq!(shapes, [Some(4), Some(1), Some(0)], "{text}");
    }
}

#[test]
fn logical_memo_range_wraps_the_inline_slot_and_follows_its_deletion() {
    let mut core = core_with("가나");
    core.insert_equation_native(0, 0, 1, "x", 1000, 0).unwrap();
    let id = inserted_id(
        &core
            .insert_memo_json_native(0, 0, 1, 2, r#"{"text":"메모","logical":true}"#)
            .unwrap(),
    );
    core.insert_memo_reply_json_native(id, r#"{"text":"댓글"}"#)
        .unwrap();
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let mut doc = DocumentCore::from_bytes(&bytes).unwrap();
        let list = memo_list(&doc);
        assert_eq!(list.len(), 2);
        let fields: Vec<Value> = serde_json::from_str(&doc.get_field_list_json()).unwrap();
        assert_eq!(fields.len(), 2);
        for memo in list.into_iter().chain(fields) {
            assert_eq!(memo["startLogical"], 1);
            assert_eq!(memo["endLogical"], 2);
            assert_eq!(memo["startCharIdx"], memo["endCharIdx"]);
        }
        doc.delete_range_logical_native(0, 0, 1, 0, 2).unwrap();
        assert!(memo_list(&doc).is_empty());
        assert_eq!(first_para(&doc).text, "가나");
        assert!(first_para(&doc).field_ranges.is_empty());
    }
}

#[test]
fn typing_before_or_after_the_only_anchored_object_keeps_the_memo_and_reply() {
    use rhwp::wasm_api::HwpDocument;

    for offset in [1, 2] {
        let mut doc = HwpDocument::from(core_with("가나"));
        doc.insert_equation_native(0, 0, 1, "x", 1000, 0).unwrap();
        let id = inserted_id(
            &doc.insert_memo_json_native(0, 0, 1, 2, r#"{"text":"메모","logical":true}"#)
                .unwrap(),
        );
        doc.insert_memo_reply_json_native(id, r#"{"text":"댓글"}"#)
            .unwrap();
        doc.insert_text_logical(0, 0, offset, "새").unwrap();
        let at = if offset == 1 { 2 } else { 1 };
        let check = |core: &DocumentCore| {
            let list = memo_list(core);
            assert_eq!(list.len(), 2);
            for item in list {
                assert_eq!(item["startLogical"], at);
                assert_eq!(item["endLogical"], at + 1);
                assert_eq!(item["startCharIdx"], item["endCharIdx"]);
            }
            let p = first_para(core);
            assert_eq!(p.text, "가새나");
            let positions = p.control_text_positions();
            for range in &p.field_ranges {
                let last = range.control_idx + range.inner_slot_count;
                assert!(matches!(p.controls[last], Control::Equation(_)));
                assert_eq!(positions[last], at);
            }
        };
        check(&doc);
        for bytes in [
            doc.export_hwp_native().unwrap(),
            doc.export_hwpx_native().unwrap(),
        ] {
            check(&DocumentCore::from_bytes(&bytes).unwrap());
        }
    }
}

#[test]
fn multi_paragraph_memo_and_reply_keep_both_ends() {
    let mut core = core_with("가나다라마바");
    core.split_paragraph_native(0, 0, 3, None).unwrap();
    for input in [
        r#"{"text":"메모","endParaIndex":2}"#,
        r#"{"text":"메모","endParaIndex":-1}"#,
        r#"{"text":"메모","logical":"true"}"#,
    ] {
        assert!(core.insert_memo_json_native(0, 0, 0, 1, input).is_err());
    }
    assert!(memo_list(&core).is_empty());
    assert!(first_para(&core).field_ranges.is_empty());
    let id = inserted_id(
        &core
            .insert_memo_json_native(
                0,
                0,
                2,
                1,
                r#"{"text":"메모","logical":true,"endParaIndex":1}"#,
            )
            .unwrap(),
    );
    core.insert_memo_reply_json_native(id, r#"{"text":"댓글"}"#)
        .unwrap();
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let mut doc = DocumentCore::from_bytes(&bytes).unwrap();
        let list = memo_list(&doc);
        assert_eq!(list.len(), 2);
        for memo in list {
            assert_eq!(memo["startLogical"], 2);
            assert_eq!(memo["endLogical"], 1);
            assert_eq!(memo["endParaIndex"], 1);
        }
        doc.delete_range_logical_native(0, 0, 2, 1, 1).unwrap();
        assert_eq!(first_para(&doc).text, "가나마바");
        assert!(memo_list(&doc).is_empty());
        assert!(first_para(&doc).field_ranges.is_empty());
        assert!(first_para(&doc).orphan_field_ends.is_empty());
    }
}
