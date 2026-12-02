//! 관계형. 한컴 색인 표시 넣기·고치기(`add_index_mark_at_native`·`set_index_mark_native`)와
//! 차례 필드로 넣기·새로 고침에 쓰는 차례 필드 감싸기·찾기·풀기(`*_table_of_contents_native`).
//! 한컴 도움말(색인 표시): 첫 번째 낱말과 두 번째 낱말을 적고, 낱말 앞뒤 빈칸도 다른 낱말로 본다.
//! 차례 필드 꼴은 한글 2022 저장본(`TABLEOFCONTENTS`, 매개변수 `Prop`·`Command`, 여러 문단에 걸침)이다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::queries::BookmarkPlace;
use rhwp::document_core::DocumentCore;
use rhwp::wasm_api::HwpDocument;

/// 줄마다 한 문단인 빈 문서.
fn lines(texts: &[&str]) -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    for (i, text) in texts.iter().enumerate() {
        if i > 0 {
            let end = texts[i - 1].chars().count();
            doc.split_paragraph_native(0, i - 1, end, None).unwrap();
        }
        if !text.is_empty() {
            doc.insert_text_native(0, i, 0, text).unwrap();
        }
    }
    doc
}

fn body(para: usize) -> BookmarkPlace {
    BookmarkPlace {
        section: 0,
        para,
        cell_path: Vec::new(),
        header_footer: None,
    }
}

/// 찾아보기 조판 부호의 (문단, 경로 깊이, 글자 자리, 낱말).
fn marks(core: &DocumentCore) -> Vec<(usize, usize, usize, (String, String))> {
    core.control_codes_native(&["찾아보기".to_string()])
        .into_iter()
        .map(|code| {
            (
                code.para,
                code.path.len(),
                code.offset,
                code.index_keys.expect("낱말"),
            )
        })
        .collect()
}

fn keys(first: &str, second: &str) -> (String, String) {
    (first.to_string(), second.to_string())
}

#[test]
fn index_marks_are_added_edited_and_saved_in_body_and_cells() {
    let mut doc = lines(&["한글 입력기", "표 앞"]);
    doc.add_index_mark_at_native(&body(0), 2, "한글", "")
        .unwrap();
    doc.add_index_mark_at_native(&body(0), 6, "입력기", "한글")
        .unwrap();
    doc.create_table_native(0, 1, 3, 1, 1).unwrap();
    let (para, control) = doc.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(p, para)| {
            para.controls
                .iter()
                .position(|c| matches!(c, rhwp::model::control::Control::Table(_)))
                .map(|c| (p, c))
        })
        .unwrap();
    doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, "셀 낱말")
        .unwrap();
    let cell = BookmarkPlace {
        cell_path: vec![(control, 0, 0)],
        ..body(para)
    };
    doc.add_index_mark_at_native(&cell, 1, "셀", " 낱말")
        .unwrap();
    assert!(doc.add_index_mark_at_native(&body(0), 1, "", "둘").is_err());
    assert!(doc
        .add_index_mark_at_native(&body(0), 99, "넘침", "")
        .is_err());
    let expected = vec![
        (0, 0, 2, keys("한글", "")),
        (0, 0, 6, keys("입력기", "한글")),
        (para, 1, 1, keys("셀", " 낱말")),
    ];
    assert_eq!(marks(&doc), expected);
    // 글은 그대로다.
    assert_eq!(doc.document().sections[0].paragraphs[0].text, "한글 입력기");

    let code = doc
        .control_codes_native(&["찾아보기".to_string()])
        .remove(2);
    let steps: Vec<_> = code
        .path
        .iter()
        .map(|s| (s.control_index, s.cell_index, s.cell_para_index))
        .collect();
    doc.set_index_mark_native(0, code.para, &steps, code.control.unwrap(), "칸", "")
        .unwrap();
    let edited = vec![
        expected[0].clone(),
        expected[1].clone(),
        (para, 1, 1, keys("칸", "")),
    ];
    assert_eq!(marks(&doc), edited);
    for bytes in [
        doc.export_hwpx_native().unwrap(),
        doc.export_hwp_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(marks(&reopened), edited);
        assert_eq!(
            reopened.document().sections[0].paragraphs[0].text,
            "한글 입력기"
        );
    }
}

#[test]
fn table_of_contents_field_wraps_paragraphs_and_survives_saving() {
    let mut doc = lines(&["앞", "T1\t1", "T2\t2", "T3\t3", "뒤"]);
    let command = r#"{"outlineLevel":3}"#;
    let id = doc.wrap_table_of_contents_native(0, 1, 3, command).unwrap();
    assert!(id > 0);
    let fields = |core: &DocumentCore| core.table_of_contents_fields_native();
    let want = serde_json::json!([
        {"section": 0, "para": 1, "control": 0, "endPara": 3, "command": command}
    ]);
    assert_eq!(fields(&doc), want);
    let texts = |core: &DocumentCore| -> Vec<String> {
        core.document().sections[0]
            .paragraphs
            .iter()
            .map(|p| p.text.clone())
            .collect()
    };
    for bytes in [
        doc.export_hwpx_native().unwrap(),
        doc.export_hwp_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(fields(&reopened), want);
        assert_eq!(texts(&reopened), texts(&doc));
        assert_eq!(
            reopened.control_codes_native(&["차례".to_string()]).len(),
            1
        );
    }
    // 한 문단만 감싼 차례도 같은 문단에서 닫힌다.
    let mut single = lines(&["T1\t1"]);
    single
        .wrap_table_of_contents_native(0, 0, 0, command)
        .unwrap();
    assert_eq!(single.table_of_contents_fields_native()[0]["endPara"], 0);

    doc.unwrap_table_of_contents_native(0, 1, 0).unwrap();
    assert_eq!(fields(&doc), serde_json::json!([]));
    assert_eq!(texts(&doc)[1..4], ["T1\t1", "T2\t2", "T3\t3"]);
    let reopened = DocumentCore::from_bytes(&doc.export_hwp_native().unwrap()).unwrap();
    assert_eq!(fields(&reopened), serde_json::json!([]));
}
