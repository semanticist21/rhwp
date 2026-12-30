//! 책갈피 추가·삭제는 보이지 않는 8유닛 슬롯만 넣고 빼며 본문·서식·이웃 필드를 보존한다.

use std::io::{Cursor, Read, Write};

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::RangeTag;
use serde_json::Value;

fn fields(core: &DocumentCore) -> Value {
    let mut values: Value = serde_json::from_str(&core.get_field_list_json()).unwrap();
    for value in values.as_array_mut().unwrap() {
        value.as_object_mut().unwrap().remove("startPos");
        value.as_object_mut().unwrap().remove("endPos");
        value.as_object_mut().unwrap().remove("controlIndex");
    }
    values
}

fn fixture(field_before: Option<bool>, value: &str, shapes: bool, title: bool) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let text = "왼쪽 ANCHOR🦦 가운데 오른쪽";
    core.insert_text_native(0, 0, 0, text).unwrap();
    if shapes {
        for y in [9000, 10000, 11000] {
            core.create_shape_control_native(
                0,
                0,
                9,
                4000,
                3000,
                7500,
                y,
                false,
                "InFrontOfText",
                "rectangle",
                false,
                false,
                &[],
            )
            .unwrap();
        }
    }
    if let Some(before) = field_before {
        core.insert_click_here_field_at(
            0,
            0,
            if before { 0 } else { 9 },
            "안내문",
            "메모",
            "남을 필드",
            true,
        )
        .unwrap();
        if !value.is_empty() {
            core.set_field_value_by_name("남을 필드", value).unwrap();
        }
    }
    let len = core.document().sections[0].paragraphs[0]
        .text
        .chars()
        .count();
    core.apply_char_format_native(0, 0, len - 3, len, r#"{"bold":true}"#)
        .unwrap();

    // add_bookmark의 별도 좌표 결함에 기대지 않는다. 공개 API의 저장본에 책갈피
    // XML 하나를 넣고 다시 파싱하여 유효한 입력의 삭제 계약만 검사한다.
    let bytes = core.export_hwpx_native().unwrap();
    let mut input = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..input.len() {
        let mut entry = input.by_index(i).unwrap();
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).unwrap();
        if entry.name().expect("ZIP 엔트리 이름") == "Contents/section0.xml" {
            let xml = String::from_utf8(bytes).unwrap();
            assert_eq!(xml.matches("ANCHOR").count(), 1);
            let replacement = if title {
                "<hp:titleMark ignore=\"1\"/></hp:t><hp:ctrl><hp:bookmark name=\"지울 책갈피\"/></hp:ctrl><hp:t>"
            } else {
                "</hp:t><hp:ctrl><hp:bookmark name=\"지울 책갈피\"/></hp:ctrl><hp:t>"
            };
            bytes = xml.replace("ANCHOR", replacement).into_bytes();
        }
        output
            .start_file(
                entry.name().expect("ZIP 엔트리 이름"),
                zip::write::SimpleFileOptions::default().compression_method(entry.compression()),
            )
            .unwrap();
        output.write_all(&bytes).unwrap();
    }
    let core = DocumentCore::from_bytes(&output.finish().unwrap().into_inner()).unwrap();
    let p = &core.document().sections[0].paragraphs[0];
    assert!(!p.text.contains("ANCHOR"));
    assert_eq!(
        fields(&core).as_array().unwrap().len(),
        usize::from(field_before.is_some())
    );
    if let Some(before) = field_before {
        assert_eq!(fields(&core)[0]["value"], value);
        assert_eq!(p.field_ranges[0].control_idx < bookmark(&core), before);
    }
    assert_eq!(!p.title_marks.is_empty(), title);
    core
}

fn bookmark(core: &DocumentCore) -> usize {
    core.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .position(|c| matches!(c, Control::Bookmark(_)))
        .unwrap()
}

fn formats(core: &DocumentCore) -> Vec<Value> {
    let p = &core.document().sections[0].paragraphs[0];
    (0..p.text.chars().count())
        .map(|i| {
            serde_json::to_value(
                &core.document().doc_info.char_shapes[p.char_shape_id_at(i).unwrap() as usize],
            )
            .unwrap()
        })
        .collect()
}

fn check_delete(field: bool, value: &str, shapes: bool) {
    let mut core = fixture(field.then_some(false), value, shapes, false);
    let text = core.document().sections[0].paragraphs[0].text.clone();
    let original = core.document().sections[0].paragraphs[0].clone();
    let original_fields = fields(&core);
    let original_formats = formats(&core);
    // HWP 파서는 raw_data·attr 비트를 채우므로 같은 형식으로 저장·재열기한 원본과 비교한다.
    let saved_formats = [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ]
    .map(|bytes| formats(&DocumentCore::from_bytes(&bytes).unwrap()));
    let snapshot = core.save_snapshot_native();
    let ci = bookmark(&core);
    core.delete_bookmark_native(0, 0, ci).unwrap();
    let after = &core.document().sections[0].paragraphs[0];
    assert_eq!(after.text, text);
    assert_eq!(after.controls.len(), original.controls.len() - 1);
    assert_eq!(fields(&core), original_fields);
    assert_eq!(formats(&core), original_formats);
    // secd/cold 16유닛과 '왼쪽 ' 3유닛 뒤의 책갈피 8유닛만 빠진다.
    assert_eq!(after.char_count, original.char_count - 8);
    assert_eq!(
        after.char_offsets,
        original
            .char_offsets
            .iter()
            .map(|&p| if p >= 27 { p - 8 } else { p })
            .collect::<Vec<_>>()
    );
    assert_eq!(
        after.control_text_positions(),
        original
            .control_text_positions()
            .into_iter()
            .enumerate()
            .filter_map(|(i, p)| (i != ci).then_some(p))
            .collect::<Vec<_>>()
    );
    for (bytes, saved_formats) in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ]
    .into_iter()
    .zip(saved_formats)
    {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(reopened.document().sections[0].paragraphs[0].text, text);
        assert_eq!(fields(&reopened), original_fields);
        assert_eq!(formats(&reopened), saved_formats);
        assert_eq!(
            reopened.document().sections[0].paragraphs[0].controls.len(),
            original.controls.len() - 1
        );
    }
    core.restore_snapshot_native(snapshot).unwrap();
    assert_eq!(fields(&core), original_fields);
    assert_eq!(formats(&core), original_formats);
    assert_eq!(
        serde_json::to_value(&core.document().sections[0].paragraphs[0]).unwrap(),
        serde_json::to_value(&original).unwrap()
    );
}

#[test]
fn bookmark_delete_preserves_raw_text_formats_and_following_shapes() {
    check_delete(false, "", true);
}

#[test]
fn bookmark_delete_preserves_empty_and_filled_following_fields() {
    for value in ["", "입력한 값"] {
        check_delete(true, value, false);
    }
}

#[test]
fn bookmark_delete_keeps_following_body_field_active() {
    let mut core = fixture(Some(false), "기존", false, false);
    let end = fields(&core)[0]["endCharIdx"].as_u64().unwrap() as usize;
    assert!(core.set_active_field(0, 0, end));
    core.delete_bookmark_native(0, 0, bookmark(&core)).unwrap();
    core.insert_text_native(0, 0, end, "이어 입력").unwrap();
    assert_eq!(fields(&core)[0]["value"], "기존이어 입력");
}

/// 앞에 누름틀(필드 끝 슬롯)이나 같은 갭의 제목 차례 표시가 있어도 책갈피 슬롯만 뺀다.
/// 한컴 입력 > 책갈피 > 지우기는 앞 조판 부호와 상관없이 지운다.
#[test]
fn bookmark_after_field_or_title_mark_is_deleted_keeping_neighbours() {
    for mut core in [
        fixture(Some(true), "기존", false, false),
        fixture(None, "", false, true),
    ] {
        let original = core.document().sections[0].paragraphs[0].clone();
        let original_fields = fields(&core);
        let r = core.delete_bookmark_native(0, 0, bookmark(&core)).unwrap();
        assert!(r.contains(r#""ok":true"#), "{r}");
        let after = core.document().sections[0].paragraphs[0].clone();
        assert_eq!(after.text, original.text);
        assert_eq!(after.controls.len(), original.controls.len() - 1);
        assert_eq!(after.char_count, original.char_count - 8);
        assert_eq!(after.title_marks.len(), original.title_marks.len());
        assert_eq!(fields(&core), original_fields);
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let reopened = DocumentCore::from_bytes(&bytes).unwrap();
            let p = &reopened.document().sections[0].paragraphs[0];
            assert_eq!(p.text, original.text);
            assert!(!p.controls.iter().any(|c| matches!(c, Control::Bookmark(_))));
            assert_eq!(p.title_marks.len(), original.title_marks.len());
            assert_eq!(fields(&reopened), original_fields);
        }
    }
}

/// 엔진 편집으로 넣은 누름틀·새 번호 지정 뒤의 책갈피도 지운다(실제 WASM 재현의 순서).
#[test]
fn bookmark_after_click_here_or_new_number_is_deleted() {
    type Insert = fn(&mut DocumentCore);
    let inserts: [Insert; 2] = [
        |core| {
            core.insert_click_here_field_at(0, 0, 1, "안내문", "메모", "앞 필드", true)
                .unwrap();
        },
        |core| {
            core.insert_new_number_native(0, 0, 1, 3).unwrap();
        },
    ];
    for insert in inserts {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "앞 뒤 끝").unwrap();
        insert(&mut core);
        let before = core.document().sections[0].paragraphs[0].clone();
        let before_fields = fields(&core);
        let r = core.add_bookmark_native(0, 0, 3, "지울 책갈피").unwrap();
        assert!(r.contains(r#""ok":true"#), "{r}");
        let r = core.delete_bookmark_native(0, 0, bookmark(&core)).unwrap();
        assert!(r.contains(r#""ok":true"#), "{r}");
        let after = &core.document().sections[0].paragraphs[0];
        assert_eq!(after.text, before.text);
        assert_eq!(after.char_count, before.char_count);
        assert_eq!(after.char_offsets, before.char_offsets);
        assert_eq!(
            after.control_text_positions(),
            before.control_text_positions()
        );
        assert_eq!(fields(&core), before_fields);
    }
}

#[test]
fn bookmark_delete_shifts_highlight_range_and_markpen_raw_positions() {
    let mut document = fixture(None, "", false, false).document().clone();
    let p = &mut document.sections[0].paragraphs[0];
    let start = p.char_offsets[3];
    p.range_tags.push(RangeTag {
        start,
        end: start + 2,
        tag: 0x0256_3412,
    });
    document.sections[0].raw_stream = None;
    // HWP5 영역 태그를 저장·파싱하면 대응하는 형광펜 표지 주소도 생긴다.
    let mut core =
        DocumentCore::from_bytes(&rhwp::serializer::serialize_document(&document).unwrap())
            .unwrap();
    let original = core.document().sections[0].paragraphs[0].clone();
    assert_eq!(original.range_tags.len(), 1);
    assert_eq!(original.markpen_marks.len(), 2);
    core.delete_bookmark_native(0, 0, bookmark(&core)).unwrap();
    let after = &core.document().sections[0].paragraphs[0];
    assert_eq!(after.range_tags[0].start, original.range_tags[0].start - 8);
    assert_eq!(after.range_tags[0].end, original.range_tags[0].end - 8);
    assert_eq!(after.range_tags[0].tag, original.range_tags[0].tag);
    for (before, after) in original.markpen_marks.iter().zip(&after.markpen_marks) {
        assert_eq!(after.utf16_pos, before.utf16_pos.map(|p| p - 8));
        assert_eq!(after.char_idx, before.char_idx);
        assert_eq!(after.color, before.color);
    }
    let expected = after.markpen_marks.clone();
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(
            reopened.document().sections[0].paragraphs[0].markpen_marks,
            expected
        );
    }
}

#[test]
fn bookmark_delete_counts_surrogate_and_tab_width_before_the_slot() {
    let mut core = fixture(None, "", false, false);
    core.insert_text_native(0, 0, 0, "🦦\t").unwrap();
    let original = core.document().sections[0].paragraphs[0].clone();
    // emoji 2유닛 + tab 8유닛이 기존 19유닛 앞부분에 더해졌다.
    assert_eq!(original.char_offsets[5], 37);
    core.delete_bookmark_native(0, 0, bookmark(&core)).unwrap();
    let after = &core.document().sections[0].paragraphs[0];
    assert_eq!(after.text, original.text);
    assert_eq!(after.char_count, original.char_count - 8);
    assert_eq!(
        after.char_offsets,
        original
            .char_offsets
            .iter()
            .map(|&p| if p >= 37 { p - 8 } else { p })
            .collect::<Vec<_>>()
    );
}

/// 책갈피를 넣을 4번 글자 앞에 surrogate·탭, 뒤에 누름틀·도형·굵은 글자가 있는 문단.
const ADD_AT: usize = 4;

fn add_fixture() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "🦦\t왼쪽 가운데 오른쪽")
        .unwrap();
    // 누름틀 삽입이 앞 도형의 갭을 지우고 도형 삽입은 뒤 누름틀 번호를 밀지 않는 별도
    // 결함에 기대지 않도록, 누름틀을 먼저 넣고 도형은 그 끝 뒤에 둔다.
    core.insert_click_here_field_at(0, 0, 9, "안내문", "메모", "남을 필드", true)
        .unwrap();
    core.set_field_value_by_name("남을 필드", "기존").unwrap();
    core.create_shape_control_native(
        0,
        0,
        12,
        4000,
        3000,
        7500,
        9000,
        false,
        "InFrontOfText",
        "rectangle",
        false,
        false,
        &[],
    )
    .unwrap();
    let len = core.document().sections[0].paragraphs[0]
        .text
        .chars()
        .count();
    core.apply_char_format_native(0, 0, len - 3, len, r#"{"bold":true}"#)
        .unwrap();
    // secd·cold 16유닛, 누름틀 시작(기 앞)·끝(오 앞)과 도형(른 앞)의 8유닛 갭
    assert_eq!(
        core.document().sections[0].paragraphs[0].char_offsets,
        [16, 18, 26, 27, 28, 29, 30, 31, 32, 41, 42, 51, 60, 61]
    );
    assert_eq!(fields(&core)[0]["value"], "기존");
    core
}

fn add_bookmark(core: &mut DocumentCore) -> usize {
    let r = core.add_bookmark_native(0, 0, ADD_AT, "새 책갈피").unwrap();
    assert!(r.contains(r#""ok":true"#), "{r}");
    bookmark(core)
}

#[test]
fn bookmark_add_records_raw_slot_for_live_hwp_and_hwpx() {
    let mut core = add_fixture();
    let before = core.document().sections[0].paragraphs[0].clone();
    let before_fields = fields(&core);
    let before_formats = formats(&core);
    // HWP 파서는 raw_data·attr 비트를 채우므로 같은 형식으로 저장·재열기한 원본과 비교한다.
    let saved_formats = [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ]
    .map(|bytes| formats(&DocumentCore::from_bytes(&bytes).unwrap()));
    let ci = add_bookmark(&mut core);
    let after = core.document().sections[0].paragraphs[0].clone();
    // 넣은 자리 뒤 글자의 원시 좌표만 8유닛 밀린다.
    let slot = before.char_offsets[ADD_AT];
    assert_eq!(after.text, before.text);
    assert_eq!(after.char_count, before.char_count + 8);
    assert_eq!(
        after.char_offsets,
        before
            .char_offsets
            .iter()
            .map(|&p| if p >= slot { p + 8 } else { p })
            .collect::<Vec<_>>()
    );
    let mut positions = before.control_text_positions();
    positions.insert(ci, ADD_AT);
    assert_eq!(after.control_text_positions(), positions);
    assert_eq!(fields(&core), before_fields);
    assert_eq!(formats(&core), before_formats);
    for (bytes, saved_formats) in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ]
    .into_iter()
    .zip(saved_formats)
    {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        let p = &reopened.document().sections[0].paragraphs[0];
        assert_eq!(p.text, after.text);
        assert_eq!(p.char_offsets, after.char_offsets);
        assert_eq!(p.control_text_positions(), positions);
        assert_eq!(bookmark(&reopened), ci);
        let listed: Value =
            serde_json::from_str(&reopened.get_bookmarks_native().unwrap()).unwrap();
        assert_eq!(listed[0]["name"], "새 책갈피");
        assert_eq!(listed[0]["charPos"], ADD_AT);
        assert_eq!(fields(&reopened), before_fields);
        assert_eq!(formats(&reopened), saved_formats);
    }
}

#[test]
fn bookmark_add_then_delete_in_one_session_restores_raw_positions() {
    let mut core = add_fixture();
    let before = core.document().sections[0].paragraphs[0].clone();
    let before_fields = fields(&core);
    let before_formats = formats(&core);
    let ci = add_bookmark(&mut core);
    let r = core.delete_bookmark_native(0, 0, ci).unwrap();
    assert!(r.contains(r#""ok":true"#), "{r}");
    let after = &core.document().sections[0].paragraphs[0];
    assert_eq!(after.text, before.text);
    assert_eq!(after.char_count, before.char_count);
    assert_eq!(after.char_offsets, before.char_offsets);
    assert_eq!(
        after.control_text_positions(),
        before.control_text_positions()
    );
    assert_eq!(fields(&core), before_fields);
    assert_eq!(formats(&core), before_formats);
}

#[test]
fn bookmark_add_keeps_following_body_field_active() {
    let mut core = add_fixture();
    let end = fields(&core)[0]["endCharIdx"].as_u64().unwrap() as usize;
    assert!(core.set_active_field(0, 0, end));
    add_bookmark(&mut core);
    core.insert_text_native(0, 0, end, "이어 입력").unwrap();
    assert_eq!(fields(&core)[0]["value"], "기존이어 입력");
}

/// 글 없이 표만 든 문단의 책갈피(앞 글자가 없다)도 지운다. 종전에는 앞 글자 좌표를 읽다 멈췄다.
#[test]
fn bookmark_in_table_only_paragraph_is_deleted() {
    let bytes = std::fs::read(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures/bookmarks/body-bookmarks.hwpx"),
    )
    .unwrap();
    let mut core = DocumentCore::from_bytes(&bytes).unwrap();
    let (para, ci) = core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(para, p)| {
            p.controls
                .iter()
                .position(|c| matches!(c, Control::Bookmark(b) if b.name == "표 바깥"))
                .map(|ci| (para, ci))
        })
        .expect("표 바깥 책갈피");
    let tables = |core: &DocumentCore| {
        core.document().sections[0].paragraphs[para]
            .controls
            .iter()
            .filter(|c| matches!(c, Control::Table(_)))
            .count()
    };
    let before = tables(&core);
    let r = core.delete_bookmark_native(0, para, ci).unwrap();
    assert!(r.contains(r#""ok":true"#), "{r}");
    assert_eq!(tables(&core), before);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        let listed: Value =
            serde_json::from_str(&reopened.get_bookmarks_native().unwrap()).unwrap();
        assert!(listed
            .as_array()
            .unwrap()
            .iter()
            .all(|b| b["name"] != "표 바깥"));
        assert_eq!(tables(&reopened), before);
    }
}

/// 문단 셋("가나다라마바사"·"아자차카타파하"·"끝")의 빈 문서.
fn block_fixture() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "가나다라마바사").unwrap();
    core.split_paragraph_native(0, 0, 7, None).unwrap();
    core.insert_text_native(0, 1, 0, "아자차카타파하").unwrap();
    core.split_paragraph_native(0, 1, 7, None).unwrap();
    core.insert_text_native(0, 2, 0, "끝").unwrap();
    core
}

fn listed(core: &DocumentCore) -> Vec<Value> {
    serde_json::from_str::<Value>(&core.get_bookmarks_native().unwrap())
        .unwrap()
        .as_array()
        .unwrap()
        .clone()
}

fn body(para: usize) -> rhwp::document_core::queries::BookmarkPlace {
    serde_json::from_value(serde_json::json!({"section": 0, "para": para})).unwrap()
}

#[test]
fn point_bookmarks_keep_their_side_of_inline_equations() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "글").unwrap();
    for script in ["x", "y"] {
        core.insert_equation_native(0, 0, 1, script, 1000, 0)
            .unwrap();
    }
    for (offset, name) in [(1, "앞"), (2, "사이"), (3, "뒤")] {
        core.add_bookmark_at_logical_native(&body(0), offset, name)
            .unwrap();
    }
    assert!(core
        .add_bookmark_at_logical_native(&body(0), 4, "범위 밖")
        .is_err());
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        let order: Vec<_> = reopened.document().sections[0].paragraphs[0]
            .controls
            .iter()
            .filter_map(|c| match c {
                Control::Bookmark(b) => Some(b.name.as_str()),
                Control::Equation(_) => Some("수식"),
                _ => None,
            })
            .collect();
        assert_eq!(order, ["앞", "수식", "사이", "수식", "뒤"]);
    }
}

#[test]
fn block_after_equations_in_a_footer_keeps_both_outside() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.create_header_footer_native(0, false, 0).unwrap();
    core.insert_text_in_header_footer_native(0, false, 0, 0, 0, "새꼬리")
        .unwrap();
    core.split_paragraph_in_header_footer_native(0, false, 0, 0, 0, None)
        .unwrap();
    let footer: Value =
        serde_json::from_str(&core.get_header_footer_native(0, false, 0).unwrap()).unwrap();
    let host = footer["paraIndex"].as_u64().unwrap() as usize;
    let ctrl = footer["controlIndex"].as_u64().unwrap() as usize;
    for script in ["x", "y"] {
        core.insert_equation_by_path_native(0, host, &[(ctrl, 0, 0)], 0, script, 1000, 0)
            .unwrap();
    }
    let place = serde_json::from_value(serde_json::json!({
        "section": 0, "para": 0, "headerFooter": {"isHeader": false, "applyTo": 0}
    }))
    .unwrap();
    let result = core
        .add_block_bookmark_native(&place, 0, 1, 1, "첫 글자")
        .unwrap();
    assert!(result.contains(r#""ok":true"#), "{result}");
    let check = |doc: &DocumentCore| {
        let item = &listed(doc)[0];
        assert_eq!(item["ctrlIdx"], 2);
        assert_eq!(item["endPara"], 1);
        assert_eq!(item["end"], 1);
    };
    check(&core);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
        check(&reopened);
        reopened.delete_bookmark_at_native(&place, 2).unwrap();
        assert!(listed(&reopened).is_empty());
    }
}

#[test]
fn typing_at_a_block_bookmark_edge_preserves_the_equation_slot() {
    use rhwp::wasm_api::HwpDocument;

    for multiple in [false, true] {
        for before in [false, true] {
            let mut doc = HwpDocument::create_empty();
            doc.create_blank_document_native().unwrap();
            let (start, paragraph, object) = if multiple {
                doc.insert_text_native(0, 0, 0, "앞").unwrap();
                doc.split_paragraph_native(0, 0, 1, None).unwrap();
                (0, 1, 0)
            } else {
                doc.insert_text_native(0, 0, 0, "가나").unwrap();
                (1, 0, 1)
            };
            doc.insert_equation_native(0, paragraph, object, "x", 1000, 0)
                .unwrap();
            let added = doc
                .add_block_bookmark_logical_native(&body(0), start, paragraph, object + 1, "수식")
                .unwrap();
            assert!(added.contains(r#""ok":true"#), "{added}");
            let offset = object + usize::from(!before);
            doc.insert_text_logical(0, paragraph as u32, offset as u32, "새")
                .unwrap();
            let at = object + usize::from(before);
            let check = |core: &DocumentCore| {
                let items = listed(core);
                assert_eq!(items.len(), 1);
                assert_eq!(items[0]["startLogical"], if multiple { 0 } else { at });
                assert_eq!(items[0]["endLogical"], at + 1);
                let p = &core.document().sections[0].paragraphs[paragraph];
                let ci = p
                    .controls
                    .iter()
                    .position(|c| matches!(c, Control::Equation(_)))
                    .unwrap();
                assert_eq!(p.control_text_positions()[ci], at);
                if multiple {
                    let next = p.char_offsets.get(at).copied();
                    assert_eq!(
                        p.orphan_field_ends[0].pos + 8,
                        next.unwrap_or(p.char_count - 1),
                        "책갈피 끝은 수식 뒤다"
                    );
                    assert_eq!(p.orphan_field_ends[0].char_idx, at);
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
}

#[test]
fn block_bookmarks_in_one_and_several_paragraphs_survive_hwp_and_hwpx() {
    let mut core = block_fixture();
    // 한컴 12.30: 고른 범위로 넣은 책갈피는 책갈피 창 종류가 "블록"이고 이동하면 그 범위를 고른다.
    let r = core
        .add_block_bookmark_native(&body(0), 2, 0, 5, "다라마")
        .unwrap();
    assert!(r.contains(r#""ok":true"#), "{r}");
    let r = core
        .add_block_bookmark_native(&body(0), 3, 1, 3, "여러 문단")
        .unwrap();
    assert!(r.contains(r#""ok":false"#), "엇갈린 블록은 거절한다: {r}");
    let r = core
        .add_block_bookmark_native(&body(0), 6, 1, 3, "여러 문단")
        .unwrap();
    assert!(r.contains(r#""ok":true"#), "{r}");
    let r = core.add_bookmark_at_native(&body(2), 0, "점").unwrap();
    assert!(r.contains(r#""ok":true"#), "{r}");
    let r = core
        .add_block_bookmark_native(&body(2), 0, 2, 1, "점")
        .unwrap();
    assert!(r.contains("같은 이름"), "{r}");
    let expect = |core: &DocumentCore| {
        let items = listed(core);
        let shape: Vec<_> = items
            .iter()
            .map(|b| {
                (
                    b["name"].as_str().unwrap().to_string(),
                    b["kind"].as_str().unwrap().to_string(),
                    b["place"]["para"].as_u64().unwrap(),
                    b["start"].as_u64().unwrap(),
                    b["endPara"].as_u64(),
                    b["end"].as_u64(),
                )
            })
            .collect();
        assert_eq!(
            shape,
            vec![
                ("다라마".into(), "block".into(), 0, 2, Some(0), Some(5)),
                ("여러 문단".into(), "block".into(), 0, 6, Some(1), Some(3)),
                ("점".into(), "point".into(), 2, 0, None, None),
            ]
        );
        let paragraphs = &core.document().sections[0].paragraphs;
        assert_eq!(paragraphs[0].text, "가나다라마바사");
        assert_eq!(paragraphs[1].text, "아자차카타파하");
    };
    expect(&core);
    // HWPX는 한컴 저장본(fieldBegin type="BOOKMARK" dirty="1", Prop 2)과 같은 꼴이다.
    let mut zip = zip::ZipArchive::new(Cursor::new(core.export_hwpx_native().unwrap())).unwrap();
    let mut xml = String::new();
    zip.by_name("Contents/section0.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    assert!(
        xml.contains(r#"type="BOOKMARK" name="다라마" editable="0" dirty="1""#),
        "{xml}"
    );
    assert!(xml.contains(r#"<hp:integerParam name="Prop">2</hp:integerParam>"#));
    assert_eq!(xml.matches("<hp:fieldEnd").count(), 2);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
        expect(&reopened);
        // 이름 바꾸기와 지우기도 블록에 닿고, 지워도 글은 남는다.
        let ctrl = |core: &DocumentCore, name: &str| {
            listed(core)
                .iter()
                .find(|b| b["name"] == name)
                .map(|b| b["ctrlIdx"].as_u64().unwrap() as usize)
                .unwrap()
        };
        let ci = ctrl(&reopened, "다라마");
        let r = reopened
            .rename_bookmark_at_native(&body(0), ci, "새 이름")
            .unwrap();
        assert!(r.contains(r#""ok":true"#), "{r}");
        let ci = ctrl(&reopened, "여러 문단");
        let r = reopened.delete_bookmark_at_native(&body(0), ci).unwrap();
        assert!(r.contains(r#""ok":true"#), "{r}");
        for bytes in [
            reopened.export_hwp_native().unwrap(),
            reopened.export_hwpx_native().unwrap(),
        ] {
            let again = DocumentCore::from_bytes(&bytes).unwrap();
            let names: Vec<_> = listed(&again)
                .iter()
                .map(|b| b["name"].as_str().unwrap().to_string())
                .collect();
            assert_eq!(names, ["새 이름", "점"]);
            let paragraphs = &again.document().sections[0].paragraphs;
            assert_eq!(paragraphs[0].text, "가나다라마바사");
            assert_eq!(paragraphs[1].text, "아자차카타파하");
            assert!(paragraphs[1].orphan_field_ends.is_empty());
        }
    }
}

#[test]
fn bookmarks_go_into_cells_notes_headers_and_master_pages() {
    let mut core = block_fixture();
    core.create_table_native(0, 2, 1, 1, 2).unwrap();
    let (table_para, table_ctrl) = core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(p, para)| {
            para.controls
                .iter()
                .position(|c| matches!(c, Control::Table(_)))
                .map(|c| (p, c))
        })
        .unwrap();
    core.insert_text_in_cell_native(0, table_para, table_ctrl, 1, 0, 0, "셀 글")
        .unwrap();
    core.insert_footnote_native(0, 0, 1).unwrap();
    core.create_header_footer_native(0, true, 0).unwrap();
    core.insert_text_in_header_footer_native(0, true, 0, 0, 0, "머리말 글")
        .unwrap();
    core.create_master_page_native(0, r#"{"applyTo":0}"#)
        .unwrap();
    core.insert_text_in_header_footer_native(0, false, 16, 0, 0, "바탕쪽 글")
        .unwrap();
    let note_ctrl = core.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .position(|c| matches!(c, Control::Footnote(_)))
        .unwrap();
    let place = |json: Value| -> rhwp::document_core::queries::BookmarkPlace {
        serde_json::from_value(json).unwrap()
    };
    let cell = place(serde_json::json!({
        "section": 0, "para": table_para, "cellPath": [[table_ctrl, 1, 0]]
    }));
    let note = place(serde_json::json!({
        "section": 0, "para": 0, "cellPath": [[note_ctrl, 0, 0]]
    }));
    let header = place(serde_json::json!({
        "section": 0, "para": 0, "headerFooter": {"isHeader": true, "applyTo": 0}
    }));
    let master = place(serde_json::json!({
        "section": 0, "para": 0, "headerFooter": {"isHeader": false, "applyTo": 16}
    }));
    for (target, name) in [(&cell, "셀"), (&note, "각주"), (&header, "머리말")] {
        let r = core.add_bookmark_at_native(target, 1, name).unwrap();
        assert!(r.contains(r#""ok":true"#), "{name}: {r}");
    }
    let r = core
        .add_block_bookmark_native(&master, 0, 0, 3, "바탕쪽")
        .unwrap();
    assert!(r.contains(r#""ok":true"#), "{r}");
    let check = |core: &DocumentCore| {
        let items = listed(core);
        let find = |name: &str| items.iter().find(|b| b["name"] == name).cloned().unwrap();
        assert_eq!(
            serde_json::from_value::<rhwp::document_core::queries::BookmarkPlace>(
                find("셀")["place"].clone()
            )
            .unwrap(),
            cell
        );
        assert_eq!(find("셀")["areas"], serde_json::json!(["table"]));
        assert_eq!(find("셀")["start"], 1);
        assert_eq!(find("각주")["areas"], serde_json::json!(["footnote"]));
        assert_eq!(
            serde_json::from_value::<rhwp::document_core::queries::BookmarkPlace>(
                find("머리말")["place"].clone()
            )
            .unwrap(),
            header
        );
        assert_eq!(find("바탕쪽")["kind"], "block");
        assert_eq!(
            serde_json::from_value::<rhwp::document_core::queries::BookmarkPlace>(
                find("바탕쪽")["place"].clone()
            )
            .unwrap(),
            master
        );
        assert_eq!(find("바탕쪽")["end"], 3);
    };
    check(&core);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
        check(&reopened);
        for (target, name) in [(&cell, "셀"), (&header, "머리말"), (&master, "바탕쪽")] {
            let ci = listed(&reopened)
                .iter()
                .find(|b| b["name"] == name)
                .map(|b| b["ctrlIdx"].as_u64().unwrap() as usize)
                .unwrap();
            let r = reopened.delete_bookmark_at_native(target, ci).unwrap();
            assert!(r.contains(r#""ok":true"#), "{name}: {r}");
        }
        let names: Vec<_> = listed(&reopened)
            .iter()
            .map(|b| b["name"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(names, ["각주"]);
    }
}
