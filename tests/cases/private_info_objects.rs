//! 개인 정보 찾기의 개체 글 목록(`private_info_objects_native`)과 가리기(`mask_private_info_objects_native`).
//!
//! 한컴 Windows 도구 > 개인 정보 바꾸기의 모두 바꾸기는 문서 전체를 다룬다. 문단 글이 아닌 덧말·글자 겹침·
//! 글맵시·책갈피 이름·찾아보기 표시·양식 개체·누름틀 안내문·메모 안 표·메모 지은이의 글도 찾아 가리고, HWP·HWPX로
//! 저장한 파일에 원래 글이 남지 않는다. 입력은 빈 문서에 만든 합성 문서다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::queries::BookmarkPlace;
use rhwp::model::control::{Control, FormObject, FormType};
use rhwp::model::document::Document;
use rhwp::wasm_api::HwpDocument;

const OVERLAP: &str = "9.8.7.6";

fn phone(n: usize) -> String {
    format!("010-1111-{n:04}")
}

fn place(para: usize) -> BookmarkPlace {
    BookmarkPlace {
        section: 0,
        para,
        cell_path: Vec::new(),
        header_footer: None,
    }
}

fn shape(doc: &mut HwpDocument) -> (usize, usize) {
    let made = doc
        .create_shape_control_native(
            0,
            0,
            0,
            9000,
            4000,
            0,
            0,
            false,
            "InFrontOfText",
            "rectangle",
            false,
            false,
            &[],
        )
        .unwrap();
    let made: serde_json::Value = serde_json::from_str(&made).unwrap();
    let at = |key: &str| made[key].as_u64().unwrap() as usize;
    (at("paraIdx"), at("controlIdx"))
}

fn form(doc: &mut HwpDocument, form_type: FormType, caption: &str, text: &str, item: &str) {
    let (p, c) = shape(doc);
    let mut form = FormObject {
        form_type,
        caption: caption.into(),
        text: text.into(),
        width: 9000,
        height: 2000,
        enabled: true,
        ..Default::default()
    };
    if !item.is_empty() {
        form.properties.insert("listItem0".into(), item.into());
        form.properties
            .insert("listItemDisplay0".into(), format!("보임 {item}"));
    }
    form.common.width = 9000;
    form.common.height = 2000;
    form.common.treat_as_char = true;
    doc.document_mut().sections[0].paragraphs[p].controls[c] = Control::Form(Box::new(form));
}

/// 자리마다 다른 번호를 둔 문서와 (갈래, 글) 목록.
fn document() -> (HwpDocument, Vec<String>) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "본문입니다").unwrap();
    doc.insert_ruby_native(
        0,
        0,
        1,
        &format!(r#"{{"mainText":"{}","rubyText":"{}"}}"#, phone(1), phone(2)),
    )
    .unwrap();
    doc.insert_char_overlap_native(0, 0, 1, &format!(r#"{{"text":"{OVERLAP}","shape":1}}"#))
        .unwrap();
    for (offset, name) in [(2, phone(3)), (3, phone(4))] {
        let made = doc
            .add_bookmark_at_native(&place(0), offset, &name)
            .unwrap();
        assert!(made.contains("true"), "{made}");
    }
    let made = doc
        .add_block_bookmark_native(&place(0), 0, 0, 1, &phone(5))
        .unwrap();
    assert!(made.contains("true"), "{made}");
    doc.add_index_mark_at_native(&place(0), 4, &phone(6), &phone(7))
        .unwrap();
    doc.insert_click_here_field_at(0, 0, 5, &phone(8), &phone(9), "이름", true)
        .unwrap();
    let (p, c) = shape(&mut doc);
    doc.set_text_art_native(0, p, c, &format!(r#"{{"text":"글맵시\n{}"}}"#, phone(10)))
        .unwrap();
    form(&mut doc, FormType::CheckBox, &phone(11), "", "");
    form(&mut doc, FormType::Edit, "", &phone(12), "");
    form(&mut doc, FormType::ComboBox, "", "", &phone(13));

    // 메모 본문의 글은 메모로 찾는다. 메모에 붙인 표 칸의 글만 개체 글이다.
    doc.insert_memo_at(0, 0, 0, 1, &phone(14), "메모")
        .unwrap_or_else(|_| panic!("메모"));
    let mut table = HwpDocument::create_empty();
    table.create_blank_document_native().unwrap();
    table.create_table_native(0, 0, 0, 1, 1).unwrap();
    let host = table.document().sections[0]
        .paragraphs
        .iter()
        .position(|p| p.controls.iter().any(|c| matches!(c, Control::Table(_))))
        .unwrap();
    let control = table.document().sections[0].paragraphs[host]
        .controls
        .iter()
        .position(|c| matches!(c, Control::Table(_)))
        .unwrap();
    table
        .insert_text_in_cell_native(0, host, control, 0, 0, 0, &phone(15))
        .unwrap();
    let mut with_table = table.document().sections[0].paragraphs[host].clone();
    while !matches!(with_table.controls.first(), Some(Control::Table(_))) {
        with_table.controls.remove(0);
        with_table.ctrl_data_records.clear();
    }
    for p in &mut doc.document_mut().sections[0].paragraphs {
        for control in &mut p.controls {
            if let Control::Field(f) = control {
                if f.command.starts_with("MEMO/") {
                    f.memo_paragraphs.push(with_table.clone());
                }
            }
        }
    }
    let mut texts: Vec<String> = (1..=15).map(phone).collect();
    texts.push(OVERLAP.into());
    (doc, texts)
}

/// 문서 모델 전체에 글이 남았는지. 저장본은 다시 읽은 모델로 본다.
fn holds(document: &Document, text: &str) -> bool {
    let model = format!("{:?}", document.sections);
    // 글자 겹침은 글자 배열로, 원본 레코드는 UTF-16 바이트 배열로 실린다.
    let chars = format!("{:?}", text.chars().collect::<Vec<_>>());
    let bytes: Vec<u8> = text.encode_utf16().flat_map(u16::to_le_bytes).collect();
    let bytes = format!("{bytes:?}");
    let inner = |list: &str| list[1..list.len() - 1].to_string();
    model.contains(text) || model.contains(&inner(&chars)) || model.contains(&inner(&bytes))
}

fn edits(doc: &mut HwpDocument, texts: &[String]) -> Vec<(usize, usize, String)> {
    let mut out = Vec::new();
    for (index, slot) in doc.private_info_objects_native().iter().enumerate() {
        for text in texts {
            if let Some(at) = slot.text.find(text.as_str()) {
                out.push((index, slot.text[..at].chars().count(), text.clone()));
            }
        }
    }
    out
}

fn kinds(doc: &mut HwpDocument) -> Vec<&'static str> {
    let mut kinds: Vec<_> = doc
        .private_info_objects_native()
        .into_iter()
        .filter(|slot| !slot.text.is_empty())
        .map(|slot| slot.kind)
        .collect();
    kinds.sort_unstable();
    kinds.dedup();
    kinds
}

#[test]
fn every_object_text_is_masked_and_saved_files_keep_no_original() {
    let (mut doc, texts) = document();
    assert_eq!(
        kinds(&mut doc),
        [
            "bookmark",
            "form",
            "guide",
            "index",
            "memoAuthor",
            "memoObject",
            "overlap",
            "ruby",
            "wordArt"
        ]
    );
    let save = |doc: &mut HwpDocument| {
        [
            ("HWP", doc.export_hwp_native().unwrap()),
            ("HWPX", doc.export_hwpx_native().unwrap()),
        ]
    };
    // 만든 문서와, 저장해 다시 연 두 문서(원본 스트림·매개변수 원문이 있는 문서)에서 모두 가린다.
    let mut sources = vec![("만든 문서", None)];
    sources.extend(save(&mut doc).map(|(label, bytes)| (label, Some(bytes))));
    for (label, bytes) in sources {
        let mut doc = match bytes {
            Some(bytes) => HwpDocument::from_bytes(&bytes).unwrap(),
            None => document().0,
        };
        let missing: Vec<_> = texts
            .iter()
            .filter(|text| !holds(doc.document(), text))
            .collect();
        let found = edits(&mut doc, &texts);
        let seen = texts
            .iter()
            .filter(|text| found.iter().any(|(_, _, t)| t == *text))
            .count();
        assert_eq!(seen + missing.len(), texts.len(), "{label} {missing:?}");
        // HWP는 콤보 상자 항목을 싣지 않는다. 그 밖의 글은 저장본에도 있어야 검사가 뜻이 있다.
        assert!(
            missing.is_empty() || (label == "HWP" && missing.len() == 1),
            "{label}: {missing:?}"
        );
        doc.mask_private_info_objects_native(&found, '*').unwrap();
        doc.check_position_marks_native().unwrap();
        assert!(edits(&mut doc, &texts).is_empty(), "{label}");
        for (format, bytes) in save(&mut doc) {
            let mut back = HwpDocument::from_bytes(&bytes).unwrap();
            for text in &texts {
                assert!(!holds(back.document(), text), "{label}→{format}: {text}");
            }
            assert!(edits(&mut back, &texts).is_empty(), "{label}→{format}");
            let names: Vec<_> = back
                .private_info_objects_native()
                .into_iter()
                .filter(|slot| slot.kind == "bookmark")
                .map(|slot| slot.text)
                .collect();
            let masked = "*".repeat(13);
            let mut sorted = names.clone();
            sorted.sort();
            assert_eq!(
                sorted,
                [masked.clone(), format!("{masked} 2"), format!("{masked} 3")],
                "이름이 겹치면 번호를 붙인다: {label}→{format}"
            );
        }
    }
}

#[test]
fn a_changed_original_leaves_the_document_alone() {
    let (mut doc, texts) = document();
    let mut wanted = edits(&mut doc, &texts);
    wanted.last_mut().unwrap().1 += 1;
    let before = doc.private_info_objects_native();
    assert!(doc.mask_private_info_objects_native(&wanted, '*').is_err());
    assert_eq!(doc.private_info_objects_native(), before);
    let beyond = [(before.len(), 0, "없음".to_string())];
    assert!(doc.mask_private_info_objects_native(&beyond, '*').is_err());
    // 메모 지은이는 `/`로 나눈 명령에 들어 그 문자로 가릴 수 없다.
    let author = before.iter().position(|s| s.kind == "memoAuthor").unwrap();
    let edit = [(author, 0, before[author].text.clone())];
    assert!(doc.mask_private_info_objects_native(&edit, '/').is_err());
    assert_eq!(doc.private_info_objects_native(), before);
}

/// 상호 참조 하나가 든 문단. 숨은 설명과 본문에 같은 것을 둔다.
fn reference(name: &str) -> rhwp::model::paragraph::Paragraph {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let field = rhwp::model::control::Field {
        field_type: rhwp::model::control::FieldType::CrossRef,
        command: format!("?{name};6;1;0;0;"),
        ctrl_id: rhwp::parser::tags::FIELD_CROSSREF,
        field_id: 77,
        ..Default::default()
    };
    doc.insert_field_by_path(0, 0, &[], 0, field, name).unwrap();
    let mut p = doc.document().sections[0].paragraphs[0].clone();
    while !matches!(p.controls.first(), Some(Control::Field(_))) {
        p.controls.remove(0);
        p.ctrl_data_records.clear();
        for range in &mut p.field_ranges {
            range.control_idx -= 1;
        }
    }
    p
}

#[test]
fn references_inside_hidden_comments_follow_a_masked_bookmark() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "본문").unwrap();
    doc.add_bookmark_at_native(&place(0), 1, &phone(1)).unwrap();
    doc.insert_hidden_comment_native(0, 0, &[], 1).unwrap();
    for p in &mut doc.document_mut().sections[0].paragraphs {
        for control in &mut p.controls {
            if let Control::HiddenComment(comment) = control {
                comment.paragraphs = vec![reference(&phone(1))];
            }
        }
    }
    let texts = [phone(1)];
    // 참조가 보이는 글은 문단 목록이 찾는다. 개체 글로는 책갈피 이름만 찾는다.
    let found = edits(&mut doc, &texts);
    assert_eq!(found.len(), 1);
    doc.mask_private_info_objects_native(&found, '*').unwrap();
    assert!(!holds(doc.document(), &texts[0]));
    let masked = format!("?{};6;1;0;0;", "*".repeat(13));
    assert!(format!("{:?}", doc.document().sections).contains(&masked));
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        assert!(!holds(
            HwpDocument::from_bytes(&bytes).unwrap().document(),
            &texts[0]
        ));
    }
}

#[test]
fn script_texts_keep_their_code_and_escapes() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let items = |n: usize| format!(r#"["{}","둘 \\ \"셋\"",".Text = 넷"]"#, phone(n));
    doc.set_combo_box_items_native("목록", &items(1)).unwrap();
    doc.set_combo_box_items_native("다른", &items(2)).unwrap();
    let texts = [phone(1), phone(2)];
    let found = edits(&mut doc, &texts);
    assert_eq!(found.len(), 2);
    // 따옴표로 가려도 스크립트 문자열이 깨지지 않는다.
    doc.mask_private_info_objects_native(&found, '"').unwrap();
    let expected = serde_json::json!(["\"".repeat(13), "둘 \\ \"셋\"", ".Text = 넷"]);
    let read = |doc: &HwpDocument, name: &str| -> serde_json::Value {
        serde_json::from_str(&doc.combo_box_items_native(name)).unwrap()
    };
    for name in ["목록", "다른"] {
        assert_eq!(read(&doc, name), expected);
    }
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let mut back = HwpDocument::from_bytes(&bytes).unwrap();
        assert_eq!(read(&back, "목록"), expected);
        assert!(edits(&mut back, &texts).is_empty());
    }
}

/// 손으로 짠 스크립트. 글 밖의 코드와 뒤쪽 파트, BOM은 한 바이트도 바뀌지 않아야 한다.
#[test]
fn hand_written_scripts_keep_everything_outside_the_masked_text() {
    use std::io::Write;
    let source = |text: &str| {
        format!(
            "목록 . InsertString (\"{text}\", 0);\r\n목록.Text += '{text}'; // '\r\n목록.Caption = (\"{text}\");\r\nif (목록.Text == \"{text}\") {{}}\r\n"
        )
    };
    let stream = |source: &str| {
        let parts = ["\u{feff}var a = 1;", source, "var pre=1;", "var post=2;"];
        let mut raw = Vec::new();
        for part in parts {
            let units: Vec<u16> = part.encode_utf16().collect();
            raw.extend((units.len() as u32).to_le_bytes());
            raw.extend(units.iter().flat_map(|unit| unit.to_le_bytes()));
        }
        raw.extend([255; 4]);
        raw
    };
    let mut document = rhwp::parse_document(include_bytes!("../../saved/blank2010.hwp")).unwrap();
    let mut encoder = flate2::write::DeflateEncoder::new(Vec::new(), Default::default());
    encoder.write_all(&stream(&source(&phone(1)))).unwrap();
    let stored = encoder.finish().unwrap();
    let path = "/Scripts/DefaultJScript";
    document.extra_streams.retain(|(name, _)| name != path);
    document.extra_streams.push((path.into(), stored));
    let bytes = rhwp::serializer::serialize_hwp(&document).unwrap();
    let mut doc = HwpDocument::from_bytes(&bytes).unwrap();
    let texts = [phone(1)];
    let found = edits(&mut doc, &texts);
    assert_eq!(found.len(), 3);
    doc.mask_private_info_objects_native(&found, '*').unwrap();
    let saved = rhwp::parse_document(&doc.export_hwp_native().unwrap()).unwrap();
    let (_, stored) = saved
        .extra_streams
        .iter()
        .find(|(name, _)| name == path)
        .unwrap();
    let mut raw = Vec::new();
    std::io::Read::read_to_end(
        &mut flate2::read::DeflateDecoder::new(&stored[..]),
        &mut raw,
    )
    .unwrap();
    // 견주는 식의 글은 화면에 보이지 않아 그대로 둔다.
    let masked = source(&"*".repeat(13));
    let (shown, compared) = masked.split_once("if (").unwrap();
    let compared = compared.replace(&"*".repeat(13), &phone(1));
    assert_eq!(raw, stream(&format!("{shown}if ({compared}")));
}

#[test]
fn script_texts_with_escapes_and_joined_lines_are_found() {
    let text = phone(1);
    let (head, tail) = text.split_at(4);
    for written in [
        format!("\\ud83d\\ude00{text}"),
        format!("{head}\\\r\n{tail}"),
        format!("{head}\\\n{tail}"),
        format!("\\x30{}", &text[1..]),
    ] {
        let mut document =
            rhwp::parse_document(include_bytes!("../../saved/blank2010.hwp")).unwrap();
        document
            .hwpx_aux_entries
            .retain(|(path, _)| !path.starts_with("Scripts/"));
        let utf16 =
            |text: &str| -> Vec<u8> { text.encode_utf16().flat_map(u16::to_le_bytes).collect() };
        document
            .hwpx_aux_entries
            .push(("Scripts/headerScripts".into(), utf16("")));
        document.hwpx_aux_entries.push((
            "Scripts/sourceScripts".into(),
            utf16(&format!("목록.Text = \"{written}\";")),
        ));
        let bytes = rhwp::serializer::hwpx::serialize_hwpx(&document).unwrap();
        let mut doc = HwpDocument::from_bytes(&bytes).unwrap();
        let found = edits(&mut doc, std::slice::from_ref(&text));
        assert_eq!(found.len(), 1, "{written}");
        doc.mask_private_info_objects_native(&found, '*').unwrap();
        for bytes in [
            doc.export_hwp_native().unwrap(),
            doc.export_hwpx_native().unwrap(),
        ] {
            let mut back = HwpDocument::from_bytes(&bytes).unwrap();
            assert!(edits(&mut back, std::slice::from_ref(&text)).is_empty());
        }
    }
}
