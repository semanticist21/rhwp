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
    let id = doc
        .wrap_table_of_contents_native(&body(1), 3, command)
        .unwrap();
    assert!(id > 0);
    let fields = |core: &DocumentCore| core.table_of_contents_fields_native();
    let want = serde_json::json!([
        {
            "section": 0, "para": 1, "path": [], "start": 0, "control": 0,
            "endPara": 3, "end": 4, "command": command
        }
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
        .wrap_table_of_contents_native(&body(0), 0, command)
        .unwrap();
    let single = &single.table_of_contents_fields_native()[0];
    assert_eq!((&single["endPara"], &single["end"]), (&0.into(), &4.into()));

    doc.unwrap_table_of_contents_native(&body(1), 0).unwrap();
    assert_eq!(fields(&doc), serde_json::json!([]));
    assert_eq!(texts(&doc)[1..4], ["T1\t1", "T2\t2", "T3\t3"]);
    let reopened = DocumentCore::from_bytes(&doc.export_hwp_native().unwrap()).unwrap();
    assert_eq!(fields(&reopened), serde_json::json!([]));
}

/// 차례의 시작·끝 자리는 그 문단에 차례 밖의 글이 함께 있어도 감싼 글만 가리킨다.
/// 끝 문단 번호만 주면 새로 고침이 끝 줄 뒤에 친 글과 그 줄에 붙인 다음 문단까지 지운다.
#[test]
fn table_of_contents_range_leaves_out_text_sharing_its_paragraphs() {
    let mut doc = lines(&["앞", "T1\t1", "T2\t2", "뒤 문단"]);
    doc.wrap_table_of_contents_native(&body(1), 2, "{}")
        .unwrap();
    let range = |core: &DocumentCore| {
        let fields = core.table_of_contents_fields_native();
        let at = |key: &str| fields[0][key].as_u64().unwrap() as usize;
        ((at("para"), at("start")), (at("endPara"), at("end")))
    };
    assert_eq!(range(&doc), ((1, 0), (2, 4)));

    // 끝 줄 뒤에 친 글.
    doc.insert_text_native(0, 2, 4, " 메모").unwrap();
    assert_eq!(range(&doc), ((1, 0), (2, 4)));
    // 다음 문단 맨 앞에서 Backspace로 끝 줄에 붙인 문단.
    doc.merge_paragraph_native(0, 3).unwrap();
    assert_eq!(range(&doc), ((1, 0), (2, 4)));
    // 첫 줄을 앞 문단에 붙이면 차례는 그 글 뒤에서 시작한다.
    doc.merge_paragraph_native(0, 1).unwrap();
    assert_eq!(range(&doc), ((0, 1), (1, 4)));

    let texts = |core: &DocumentCore| -> Vec<String> {
        let paragraphs = &core.document().sections[0].paragraphs;
        paragraphs.iter().map(|p| p.text.clone()).collect()
    };
    assert_eq!(texts(&doc), ["앞T1\t1", "T2\t2 메모뒤 문단"]);
    for bytes in [
        doc.export_hwpx_native().unwrap(),
        doc.export_hwp_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(range(&reopened), ((0, 1), (1, 4)));
        assert_eq!(texts(&reopened), texts(&doc));
    }
}

/// 두 차례 사이의 문단 끝을 지웠다가 다시 나눠도 뒤 차례는 제 첫 줄에서 시작한다. 시작 표지가 앞 문단에 남으면 뒤
/// 차례가 앞 차례의 끝 줄까지 품어, 새로 고칠 때 두 차례가 겹친다.
#[test]
fn splitting_two_joined_contents_lists_keeps_each_to_its_own_lines() {
    for close in ["", "A2"] {
        let len = close.chars().count();
        let mut doc = lines(&["앞", "A1", close, "B1", "B2", "뒤"]);
        doc.wrap_table_of_contents_native(&body(1), 2, "A").unwrap();
        doc.wrap_table_of_contents_native(&body(3), 4, "B").unwrap();
        let ranges = |core: &DocumentCore| -> Vec<(String, u64, u64, u64, u64)> {
            let fields = core.table_of_contents_fields_native();
            let at = |field: &serde_json::Value, key: &str| field[key].as_u64().unwrap();
            let list = fields.as_array().unwrap().iter().map(|field| {
                (
                    field["command"].as_str().unwrap().to_string(),
                    at(field, "para"),
                    at(field, "start"),
                    at(field, "endPara"),
                    at(field, "end"),
                )
            });
            list.collect()
        };
        let apart = ranges(&doc);
        let end = len as u64;
        assert_eq!(
            apart,
            [("A".into(), 1, 0, 2, end), ("B".into(), 3, 0, 4, 2)]
        );
        doc.merge_paragraph_native(0, 3).unwrap();
        let joined = [("A".into(), 1, 0, 2, end), ("B".into(), 2, end, 3, 2)];
        assert_eq!(ranges(&doc), joined, "{close:?}");

        // 이은 자리보다 앞에서 나눠도 뒤 차례의 시작은 제 글을 따라간다.
        if len > 0 {
            let mut early = HwpDocument::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
            early.split_paragraph_native(0, 2, 1, None).unwrap();
            assert_eq!(
                ranges(&early),
                [("A".into(), 1, 0, 3, 1), ("B".into(), 3, 1, 4, 2)]
            );
        }

        doc.split_paragraph_native(0, 2, len, None).unwrap();
        assert_eq!(ranges(&doc), apart, "{close:?}");
        doc.check_position_marks_native().unwrap();
        for bytes in [
            doc.export_hwpx_native().unwrap(),
            doc.export_hwp_native().unwrap(),
        ] {
            let reopened = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(ranges(&reopened), apart, "{close:?}");
        }

        // 앞 차례만 풀고 줄을 지워도 뒤 차례는 남는다.
        doc.merge_paragraph_native(0, 3).unwrap();
        doc.unwrap_table_of_contents_native(&body(1), 0).unwrap();
        doc.split_paragraph_native(0, 2, len, None).unwrap();
        assert_eq!(ranges(&doc), apart[1..], "{close:?}");
    }
}

/// 차례를 닫는 빈 줄에 표를 넣거나 붙여도 차례는 남고, 표는 차례 뒤에 놓인다.
#[test]
fn a_table_on_the_closing_line_of_a_contents_list_stays_behind_it() {
    let range = |core: &DocumentCore| {
        let fields = core.table_of_contents_fields_native();
        let at = |key: &str| fields[0][key].as_u64();
        (at("para"), at("start"), at("endPara"), at("end"))
    };
    let kept = (Some(1), Some(0), Some(2), Some(0));
    type Insert = fn(&mut HwpDocument);
    let inserts: [(&str, Insert); 3] = [
        ("만들기", |doc| {
            doc.create_table_native(0, 2, 0, 1, 1).unwrap();
        }),
        ("개체 붙이기", |doc| {
            doc.create_table_native(0, 3, 1, 1, 1).unwrap();
            doc.copy_control_native(0, 4, &[], 0).unwrap();
            doc.paste_control_native(0, 2, 0).unwrap();
        }),
        ("HTML 붙이기", |doc| {
            doc.paste_html_native(0, 2, 0, "<table><tr><td>가</td></tr></table>")
                .unwrap();
        }),
    ];
    for (name, insert) in inserts {
        let mut doc = lines(&["앞", "T1", "", "뒤"]);
        doc.wrap_table_of_contents_native(&body(1), 2, "{}")
            .unwrap();
        assert_eq!(range(&doc), kept);
        insert(&mut doc);
        doc.check_position_marks_native().unwrap();
        let check = |core: &DocumentCore| {
            assert_eq!(range(core), kept, "{name}");
            let host = &core.document().sections[0].paragraphs[2];
            assert!(
                matches!(host.controls[..], [rhwp::model::control::Control::Table(_)]),
                "{name}: {:?}",
                host.controls
            );
        };
        check(&doc);
        for bytes in [
            doc.export_hwpx_native().unwrap(),
            doc.export_hwp_native().unwrap(),
        ] {
            check(&DocumentCore::from_bytes(&bytes).unwrap());
        }
    }
}

/// 한컴 2024가 표 칸과 글상자에 '필드로 넣기'로 만든 차례를 찾고, 풀고, 같은 자리에 다시 감싼다.
#[test]
fn contents_lists_in_cells_and_text_boxes_are_listed_unwrapped_and_wrapped() {
    let files: [(&str, &[u8]); 4] = [
        (
            "cell.hwpx",
            include_bytes!("../fixtures/nested_contents_list/cell.hwpx"),
        ),
        (
            "cell.hwp",
            include_bytes!("../fixtures/nested_contents_list/cell.hwp"),
        ),
        (
            "box.hwpx",
            include_bytes!("../fixtures/nested_contents_list/box.hwpx"),
        ),
        (
            "box.hwp",
            include_bytes!("../fixtures/nested_contents_list/box.hwp"),
        ),
    ];
    for (name, bytes) in files {
        let mut core = DocumentCore::from_bytes(bytes).unwrap();
        let fields = core.table_of_contents_fields_native();
        assert_eq!(fields.as_array().unwrap().len(), 1, "{name}: {fields}");
        let field = &fields[0];
        let number = |value: &serde_json::Value| value.as_u64().unwrap() as usize;
        let steps = field["path"].as_array().unwrap();
        let step = |key: &str| number(&steps[0][key]);
        assert_eq!(steps.len(), 1, "{name}");
        // 첫 줄은 CELL 또는 BOX이고 차례는 그 아래 줄부터 목록 끝까지다.
        assert_eq!(step("cellParaIndex"), 1, "{name}");
        let area = if name.starts_with("cell") {
            "cell"
        } else {
            "textBox"
        };
        assert_eq!(steps[0]["area"], area, "{name}");
        assert_eq!(field["start"], 0, "{name}");
        let place = BookmarkPlace {
            cell_path: vec![(step("controlIndex"), step("cellIndex"), 1)],
            ..body(number(&field["para"]))
        };
        let last = number(&field["endPara"]);
        let texts = |core: &DocumentCore| -> Vec<String> {
            let host = &core.document().sections[0].paragraphs[place.para];
            let (control, cell, _) = place.cell_path[0];
            let list = match &host.controls[control] {
                rhwp::model::control::Control::Table(table) => &table.cells[cell].paragraphs,
                rhwp::model::control::Control::Shape(shape) => {
                    let drawing = shape.drawing().unwrap();
                    &drawing.text_box.as_ref().unwrap().paragraphs
                }
                other => panic!("{name}: {other:?}"),
            };
            list.iter().map(|p| p.text.clone()).collect()
        };
        let before = texts(&core);
        assert_eq!(last, before.len() - 1, "{name}: {before:?}");
        assert_eq!(before[1], "<제목 차례>", "{name}");

        let saved = |core: &DocumentCore, want: &serde_json::Value| {
            core.check_position_marks_native().unwrap();
            for bytes in [
                core.export_hwpx_native().unwrap(),
                core.export_hwp_native().unwrap(),
            ] {
                let reopened = DocumentCore::from_bytes(&bytes).unwrap();
                assert_eq!(&reopened.table_of_contents_fields_native(), want, "{name}");
                assert_eq!(texts(&reopened), before, "{name}");
            }
        };
        saved(&core, &fields);
        core.unwrap_table_of_contents_native(&place, number(&field["control"]))
            .unwrap();
        saved(&core, &serde_json::json!([]));
        core.wrap_table_of_contents_native(&place, last, field["command"].as_str().unwrap())
            .unwrap();
        saved(&core, &fields);
    }
}
