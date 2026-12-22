//! 문서 끼워 넣기는 구역 첫 문단 밖의 머리말·꼬리말·쪽 번호도 문단과 함께 옮긴다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::{DocumentCore, ImportParagraphBlockRequest, RepeatParagraphBlockRequest};
use rhwp::model::control::{AutoNumber, AutoNumberType, Control};

fn blank(text: &str) -> DocumentCore {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, text).unwrap();
    doc
}

fn request() -> ImportParagraphBlockRequest {
    ImportParagraphBlockRequest {
        source_section: 0,
        source_start: 1,
        source_end: 2,
        target_section: 0,
        insert_before: 1,
        count: 1,
        limits: Default::default(),
    }
}

fn source_with_codes() -> DocumentCore {
    let mut doc = blank("앞");
    doc.split_paragraph_native(0, 0, 1, None).unwrap();
    doc.insert_text_native(0, 1, 0, "다음문단").unwrap();
    for (header, text) in [(true, "머리"), (false, "꼬리")] {
        doc.create_header_footer_native(0, header, 0).unwrap();
        doc.insert_text_in_header_footer_native(0, header, 0, 0, 0, text)
            .unwrap();
    }
    doc.set_page_number_position_native(0, 5, 0, true).unwrap();
    // 첫 문단의 뒤부터 꼬리말·머리말은 문두, 쪽 번호는 두 글자 뒤로 옮긴다.
    for offset in [0, 0, 2] {
        let index = doc.document().sections[0].paragraphs[0]
            .controls
            .iter()
            .rposition(|ctrl| {
                matches!(
                    ctrl,
                    Control::Header(_) | Control::Footer(_) | Control::PageNumberPos(_)
                )
            })
            .unwrap();
        doc.copy_control_native(0, 0, &[], index).unwrap();
        doc.delete_control_native(0, 0, index).unwrap();
        doc.paste_internal_logical_native(0, 1, offset).unwrap();
    }
    for ctrl in &mut doc.document_mut().sections[0].paragraphs[1].controls {
        match ctrl {
            Control::Header(h) => h.raw_ctrl_extra = 2u32.to_le_bytes().to_vec(),
            Control::Footer(f) => f.raw_ctrl_extra = 1u32.to_le_bytes().to_vec(),
            _ => {}
        }
    }
    doc
}

fn check_codes(doc: &DocumentCore) {
    let p = &doc.document().sections[0].paragraphs[1];
    assert_eq!(p.text, "다음문단");
    assert_eq!(p.controls.len(), 3);
    let mut labels = vec![];
    for (control, position) in p.controls.iter().zip(p.control_text_positions()) {
        match control {
            Control::Header(h) => {
                assert_eq!(h.raw_ctrl_extra, 2u32.to_le_bytes());
                assert_eq!(h.paragraphs[0].text, "머리");
                labels.push(("head", position));
            }
            Control::Footer(f) => {
                assert_eq!(f.raw_ctrl_extra, 1u32.to_le_bytes());
                assert_eq!(f.paragraphs[0].text, "꼬리");
                labels.push(("foot", position));
            }
            Control::PageNumberPos(n) => {
                assert_eq!(n.position, 5);
                labels.push(("pgnp", position));
            }
            _ => panic!("예상하지 못한 조판 부호"),
        }
    }
    labels.sort_unstable();
    assert_eq!(labels, [("foot", 0), ("head", 0), ("pgnp", 2)]);
}

#[test]
fn import_keeps_the_original_paragraph_and_positions() {
    let source = source_with_codes();
    check_codes(&source);
    for bytes in [
        source.export_hwp_native().unwrap(),
        source.export_hwpx_native().unwrap(),
    ] {
        let source = DocumentCore::from_bytes(&bytes).unwrap();
        check_codes(&source);
        let mut target = blank("기존");
        let mut req = request();
        // 사전 검사에서 알려 준 한도를 그대로 쓰면 같은 원본을 옮길 수 있어야 한다.
        let preview = target
            .inspect_paragraph_block_import_native(source.document(), &req)
            .unwrap();
        req.limits.block.max_mapping_bytes = preview.mapping_bytes;
        req.limits.block.max_nodes = preview.added_nodes;
        target
            .import_paragraph_block_native(source.document(), &req)
            .unwrap();
        check_codes(&target);
        for saved in [
            target.export_hwp_native().unwrap(),
            target.export_hwpx_native().unwrap(),
        ] {
            check_codes(&DocumentCore::from_bytes(&saved).unwrap());
        }
    }
}

fn footer(doc: &mut DocumentCore) -> &mut rhwp::model::paragraph::Paragraph {
    doc.document_mut().sections[0].paragraphs[1]
        .controls
        .iter_mut()
        .find_map(|c| match c {
            Control::Footer(f) => Some(&mut f.paragraphs[0]),
            _ => None,
        })
        .unwrap()
}

#[test]
fn point_bookmark_stays_in_the_imported_footer() {
    let mut source = source_with_codes();
    let place = serde_json::from_value(serde_json::json!({
        "section": 0, "para": 0, "headerFooter": {"isHeader": false, "applyTo": 0}
    }))
    .unwrap();
    source.add_bookmark_at_native(&place, 1, "꼬리표").unwrap();
    // HWP는 책갈피 이름을 CTRL_DATA에도 담는다. 다시 읽은 원본에서 가져온다.
    let mut source = DocumentCore::from_bytes(&source.export_hwp_native().unwrap()).unwrap();
    let mut target = blank("문서");
    target
        .import_paragraph_block_native(source.document(), &request())
        .unwrap();
    for bytes in [
        target.export_hwp_native().unwrap(),
        target.export_hwpx_native().unwrap(),
    ] {
        let copy = DocumentCore::from_bytes(&bytes).unwrap();
        let marks: serde_json::Value =
            serde_json::from_str(&copy.get_bookmarks_native().unwrap()).unwrap();
        assert_eq!(marks[0]["place"]["headerFooter"]["isHeader"], false);
        assert_eq!(marks[0]["name"], "꼬리표");
        assert_eq!(marks[0]["start"], 1);
    }
    // 이름이 다르거나 추가 데이터가 붙은 경우까지 허용하지 않는다.
    let mut blank_target = blank("원문");
    footer(&mut source).ctrl_data_records[0].as_mut().unwrap()[12] ^= 1;
    assert!(blank_target
        .import_paragraph_block_native(source.document(), &request())
        .is_err());
    let data = footer(&mut source).ctrl_data_records[0].as_mut().unwrap();
    data[12] ^= 1;
    data.push(0);
    assert!(blank_target
        .import_paragraph_block_native(source.document(), &request())
        .is_err());
    assert_eq!(blank_target.document().sections[0].paragraphs.len(), 1);
}

#[test]
fn bookmark_in_a_table_cell_is_refused_as_a_bookmark_in_both_formats() {
    let mut source = blank("앞");
    source.split_paragraph_native(0, 0, 1, None).unwrap();
    source.create_table_native(0, 1, 0, 1, 2).unwrap();
    let body = &source.document().sections[0].paragraphs;
    let (para, control) = body
        .iter()
        .enumerate()
        .find_map(|(i, p)| {
            let control = p
                .controls
                .iter()
                .position(|c| matches!(c, Control::Table(_)))?;
            Some((i, control))
        })
        .unwrap();
    let place = serde_json::from_value(serde_json::json!({
        "section": 0, "para": para, "cellPath": [[control, 1, 0]]
    }))
    .unwrap();
    source.add_bookmark_at_native(&place, 0, "칸표").unwrap();
    let request = ImportParagraphBlockRequest {
        source_start: para,
        source_end: para + 1,
        ..request()
    };
    let target = blank("문서");
    let refusal = |source: &DocumentCore| {
        target
            .inspect_paragraph_block_import_native(source.document(), &request)
            .unwrap_err()
            .to_string()
    };
    // HWP는 책갈피 이름을 CTRL_DATA에도 담는다. 이름뿐이면 HWPX와 같이 책갈피로 알린다.
    let hwpx = DocumentCore::from_bytes(&source.export_hwpx_native().unwrap()).unwrap();
    let mut hwp = DocumentCore::from_bytes(&source.export_hwp_native().unwrap()).unwrap();
    for source in [&hwpx, &hwp] {
        let error = refusal(source);
        assert!(error.ends_with(": Bookmark"), "{error}");
    }
    // 이름 말고 다른 데이터가 붙었거나 책갈피가 아닌 것의 데이터는 해석하지 못한 데이터로 알린다.
    let mut table = |change: &dyn Fn(&mut rhwp::model::paragraph::Paragraph)| {
        change(&mut hwp.document_mut().sections[0].paragraphs[para]);
        refusal(&hwp)
    };
    let error = table(&|p| {
        let Control::Table(table) = &mut p.controls[control] else {
            unreachable!()
        };
        let records = &mut table.cells[1].paragraphs[0].ctrl_data_records;
        records[0].as_mut().unwrap().push(0);
    });
    assert!(error.contains("uninterpreted CTRL_DATA payload"), "{error}");
    let error = table(&|p| {
        p.ctrl_data_records.resize(p.controls.len(), None);
        p.ctrl_data_records[control] = Some(vec![0x1b, 2, 0, 0, 0, 0]);
    });
    assert!(error.contains("uninterpreted CTRL_DATA payload"), "{error}");
}

#[test]
fn a_footer_after_a_page_break_is_not_active_before_it() {
    let source = source_with_codes();
    let mut doc = blank("첫쪽");
    doc.insert_page_break_native(0, 0, 2).unwrap();
    doc.import_paragraph_block_native(
        source.document(),
        &ImportParagraphBlockRequest {
            insert_before: 2,
            ..request()
        },
    )
    .unwrap();
    for page in [0, 1] {
        let target: serde_json::Value = serde_json::from_str(
            &doc.get_header_footer_edit_target_native(page, false)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(target["active"], page == 1);
        assert_eq!(target["applyTo"], 0);
    }
    assert!(doc.create_header_footer_native(0, false, 0).is_err());
    doc.set_header_footer_edit_page_native(Some(0));
    doc.create_header_footer_native(0, false, 0).unwrap();
    doc.insert_text_in_header_footer_native(0, false, 0, 0, 0, "앞쪽")
        .unwrap();
    assert!(doc.create_header_footer_native(0, false, 0).is_err());
    for saved in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let mut copy = DocumentCore::from_bytes(&saved).unwrap();
        for (page, expected) in [(0, "앞쪽"), (1, "꼬리")] {
            copy.set_header_footer_edit_page_native(Some(page));
            let json = copy.get_header_footer_native(0, false, 0).unwrap();
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&json).unwrap()["text"],
                expected
            );
        }
    }
}

#[test]
fn distinguish_hidden_first_page_controls_from_controls_that_start_later() {
    let source = source_with_codes();
    let mut hidden = blank("표지");
    hidden
        .import_paragraph_block_native(source.document(), &request())
        .unwrap();
    hidden.insert_page_break_native(0, 1, 4).unwrap();
    hidden
        .set_section_def_native(0, r#"{"hideFooter":true}"#)
        .unwrap();
    hidden.set_header_footer_edit_page_native(Some(0));
    assert!(hidden.create_header_footer_native(0, false, 0).is_err());

    let mut later = blank("표지");
    later.insert_page_break_native(0, 0, 2).unwrap();
    for insert_before in [2, 3] {
        later
            .import_paragraph_block_native(
                source.document(),
                &ImportParagraphBlockRequest {
                    insert_before,
                    ..request()
                },
            )
            .unwrap();
    }
    later.set_header_footer_edit_page_native(Some(0));
    later.create_header_footer_native(0, false, 0).unwrap();
    later
        .insert_text_in_header_footer_native(0, false, 0, 0, 0, "표지꼬리")
        .unwrap();
    let texts = later.document().sections[0]
        .paragraphs
        .iter()
        .flat_map(|p| &p.controls)
        .filter_map(|ctrl| match ctrl {
            Control::Footer(f) => Some(f.paragraphs[0].text.as_str()),
            _ => None,
        })
        .collect::<Vec<_>>();
    assert_eq!(texts, ["표지꼬리", "꼬리", "꼬리"]);
}

#[test]
fn a_new_both_footer_starts_on_the_page_masked_by_an_even_footer() {
    let mut source = source_with_codes();
    source.create_header_footer_native(0, false, 1).unwrap();
    source
        .insert_text_in_header_footer_native(0, false, 1, 0, 0, "짝수")
        .unwrap();
    let index = source.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .position(|c| matches!(c, Control::Footer(_)))
        .unwrap();
    source.copy_control_native(0, 0, &[], index).unwrap();
    source.delete_control_native(0, 0, index).unwrap();
    source.paste_internal_logical_native(0, 1, 0).unwrap();
    let mut doc = blank("기존");
    doc.create_header_footer_native(0, false, 0).unwrap();
    doc.insert_text_in_header_footer_native(0, false, 0, 0, 0, "처음")
        .unwrap();
    doc.insert_page_break_native(0, 0, 2).unwrap();
    doc.insert_text_native(0, 1, 0, "둘").unwrap();
    doc.insert_page_break_native(0, 1, 1).unwrap();
    doc.import_paragraph_block_native(
        source.document(),
        &ImportParagraphBlockRequest {
            insert_before: 2,
            ..request()
        },
    )
    .unwrap();
    let read = |doc: &DocumentCore, apply| {
        let info = doc.get_header_footer_native(0, false, apply).unwrap();
        serde_json::from_str::<serde_json::Value>(&info).unwrap()["text"].clone()
    };
    doc.set_header_footer_edit_page_native(Some(1));
    assert_eq!(read(&doc, 1), "짝수");
    assert_eq!(read(&doc, 0), "꼬리");
    let list: serde_json::Value =
        serde_json::from_str(&doc.get_header_footer_list_native(0, false, 0).unwrap()).unwrap();
    let current = list["currentIndex"].as_u64().unwrap() as usize;
    assert_eq!(list["items"][current]["pageIndex"], 2);
    // 짝수 쪽 부호를 물려받은 다음 구역에서도 양쪽 마당의 대상은 셋째 쪽에 보이는 부호다.
    let last = doc.document().sections[0].paragraphs.len() - 1;
    doc.split_section_native(0, last, 0).unwrap();
    doc.set_header_footer_edit_page_native(Some(3));
    assert_eq!(read(&doc, 1), "짝수");
    assert_eq!(read(&doc, 0), "꼬리");
    doc.apply_hf_template_native(0, false, 0, 0).unwrap();
    assert_eq!(read(&doc, 1), "짝수");
    doc.set_header_footer_edit_page_native(Some(0));
    assert_eq!(read(&doc, 0), "처음");
    doc.set_header_footer_edit_page_native(Some(2));
    assert_eq!(read(&doc, 0), "");
}

#[test]
fn editing_matches_the_footer_shown_on_each_page() {
    let source = source_with_codes();
    let mut doc = blank("기존");
    doc.create_header_footer_native(0, false, 0).unwrap();
    doc.insert_text_in_header_footer_native(0, false, 0, 0, 0, "기존꼬리")
        .unwrap();
    doc.insert_page_break_native(0, 0, 2).unwrap();
    doc.import_paragraph_block_native(
        source.document(),
        &ImportParagraphBlockRequest {
            insert_before: 2,
            ..request()
        },
    )
    .unwrap();
    let text = |doc: &DocumentCore| {
        let json = doc.get_header_footer_native(0, false, 0).unwrap();
        serde_json::from_str::<serde_json::Value>(&json).unwrap()["text"].clone()
    };
    assert_eq!(doc.set_header_footer_edit_page_native(Some(1)), None);
    assert_eq!(text(&doc), "꼬리");
    doc.insert_text_in_header_footer_native(0, false, 0, 0, 0, "바꾼")
        .unwrap();
    assert_eq!(text(&doc), "바꾼꼬리");
    assert_eq!(doc.set_header_footer_edit_page_native(Some(0)), Some(1));
    assert_eq!(text(&doc), "기존꼬리");
    for saved in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let mut other = DocumentCore::from_bytes(&saved).unwrap();
        other.set_header_footer_edit_page_native(Some(0));
        assert_eq!(text(&other), "기존꼬리");
        other.set_header_footer_edit_page_native(Some(1));
        assert_eq!(text(&other), "바꾼꼬리");
        let list: serde_json::Value =
            serde_json::from_str(&other.get_header_footer_list_native(0, false, 0).unwrap())
                .unwrap();
        let current = list["currentIndex"].as_u64().unwrap() as usize;
        assert_eq!(list["items"][current]["pageIndex"], 1);
        assert_eq!(list["items"][current]["isHeader"], false);
        assert_eq!(list["items"][0]["pageIndex"], 0);
        other.apply_hf_template_native(0, false, 0, 2).unwrap();
        assert_eq!(text(&other), "\u{15}");
        other.set_header_footer_edit_page_native(Some(0));
        assert_eq!(text(&other), "기존꼬리");
        other.apply_hf_template_native(0, false, 0, 0).unwrap();
        assert_eq!(text(&other), "");
        other.set_header_footer_edit_page_native(Some(1));
        assert_eq!(text(&other), "\u{15}");
    }
}

#[test]
fn validate_nested_page_numbers_and_resources_before_inserting() {
    let mut source = source_with_codes();
    let mut target = blank("기존");
    for kind in [AutoNumberType::Page, AutoNumberType::TotalPage] {
        footer(&mut source)
            .controls
            .push(Control::AutoNumber(AutoNumber {
                number_type: kind,
                ..Default::default()
            }));
    }
    target
        .inspect_paragraph_block_import_native(source.document(), &request())
        .unwrap();
    footer(&mut source).para_shape_id = u16::MAX;
    assert!(target
        .import_paragraph_block_native(source.document(), &request())
        .is_err());
    assert_eq!(target.document().sections[0].paragraphs.len(), 1);
    assert_eq!(target.document().sections[0].paragraphs[0].text, "기존");
}

#[test]
fn only_single_imports_accept_body_section_codes() {
    let mut source = source_with_codes();
    let target = blank("기존");
    let repeat = RepeatParagraphBlockRequest {
        section_index: 0,
        source_start: 1,
        source_end: 2,
        insert_before: 2,
        count: 1,
        limits: Default::default(),
    };
    assert!(source.validate_paragraph_block_native(&repeat).is_err());
    assert!(target
        .inspect_paragraph_block_import_native(
            source.document(),
            &ImportParagraphBlockRequest {
                count: 2,
                ..request()
            }
        )
        .is_err());
    for invalid in [
        Control::PageNumberPos(Default::default()),
        Control::Header(Default::default()),
        Control::Bookmark(Default::default()),
    ] {
        footer(&mut source).controls.push(invalid);
        let error = target
            .inspect_paragraph_block_import_native(source.document(), &request())
            .unwrap_err();
        assert!(error.to_string().contains("HeaderFooter"), "{error}");
        footer(&mut source).controls.pop();
    }
    let Control::Footer(f) = source.document_mut().sections[0].paragraphs[1]
        .controls
        .iter_mut()
        .find(|c| matches!(c, Control::Footer(_)))
        .unwrap()
    else {
        unreachable!()
    };
    f.raw_ctrl_extra.push(1);
    let error = target
        .inspect_paragraph_block_import_native(source.document(), &request())
        .unwrap_err();
    assert!(
        error.to_string().contains("header/footer extension"),
        "{error}"
    );
}
