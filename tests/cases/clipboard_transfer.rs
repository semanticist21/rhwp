//! 문서 사이 붙이기 — 내부 클립보드 조각을 작은 문서로 건네 다른 문서의 번호로 들인다.
//! 각주 안 글자 모양과 책갈피 이름처럼 문서 번호·원본 레코드에 기대는 값이 남는지 본다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::wasm_api::HwpDocument;

fn blank(text: &str) -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, text).unwrap();
    doc
}

/// `from`의 첫 문단을 모두 복사해 `to`의 `at` 글자 자리에 붙인다.
fn carry(from: &mut HwpDocument, to: &mut HwpDocument, at: usize) {
    let end = from.document().sections[0].paragraphs[0]
        .text
        .chars()
        .count();
    from.copy_selection_native(0, 0, 0, 0, end).unwrap();
    let fragment = from.export_clipboard_native().unwrap();
    let source = HwpDocument::from_bytes(&fragment).unwrap();
    to.import_clipboard_native(source.document()).unwrap();
    to.paste_internal_native(0, 0, at).unwrap();
}

#[test]
fn a_fragment_keeps_notes_bookmarks_and_their_shapes_in_another_document() {
    let mut from = blank("가나다라");
    from.apply_char_format_native(0, 0, 0, 2, r#"{"bold":true}"#)
        .unwrap();
    from.insert_footnote_native(0, 0, 1).unwrap();
    from.add_bookmark_native(0, 0, 3, "표시").unwrap();
    let shapes = from.document().doc_info.char_shapes.len();
    assert!(shapes > 0);

    for hwpx in [false, true] {
        let mut to = blank("앞뒤");
        // 대상 문서의 번호를 어긋나게 해 두어야 번호를 그대로 쓴 조각이 드러난다.
        to.apply_char_format_native(0, 0, 0, 2, r#"{"italic":true}"#)
            .unwrap();
        carry(&mut from, &mut to, 1);
        let bytes = if hwpx {
            to.export_hwpx_native().unwrap()
        } else {
            to.export_hwp_native().unwrap()
        };
        let saved = HwpDocument::from_bytes(&bytes).unwrap();
        let doc = saved.document();
        let paragraph = &doc.sections[0].paragraphs[0];
        assert_eq!(paragraph.text, "앞가나다라뒤");
        assert!(paragraph
            .controls
            .iter()
            .any(|control| matches!(control, Control::Bookmark(b) if b.name == "표시")));
        let note = paragraph
            .controls
            .iter()
            .find_map(|control| match control {
                Control::Footnote(note) => Some(note),
                _ => None,
            })
            .expect("각주");
        assert!(!note.paragraphs.is_empty());
        for paragraph in note.paragraphs.iter() {
            assert!(usize::from(paragraph.para_shape_id) < doc.doc_info.para_shapes.len());
            assert!(usize::from(paragraph.style_id) < doc.doc_info.styles.len());
            for run in &paragraph.char_shapes {
                assert!((run.char_shape_id as usize) < doc.doc_info.char_shapes.len());
            }
        }
        let shape = |offset: usize| {
            let id = paragraph.char_shape_id_at(offset).unwrap();
            &doc.doc_info.char_shapes[id as usize]
        };
        assert!(shape(0).italic && !shape(0).bold);
        assert!(shape(1).bold && !shape(1).italic);
        assert!(!shape(4).bold);
    }
}

#[test]
fn an_empty_clipboard_has_no_fragment() {
    let mut doc = blank("가");
    assert!(matches!(
        doc.export_clipboard_native(),
        Err(rhwp::HwpError::Refusal(_))
    ));
    let source = blank("나");
    // 구역 정의 문단만 있는 문서는 조각이 아니다.
    assert!(matches!(
        doc.import_clipboard_native(source.document()),
        Err(rhwp::HwpError::InvalidFile(_))
    ));
    assert!(!doc.has_internal_clipboard_native());
}

/// HWPX에서 온 그림 기록은 HWP 속성이 비어 있어, 그대로 HWP로 저장하면 외부 파일 연결로 읽혔다.
#[test]
fn a_picture_from_hwpx_stays_embedded_in_an_hwp_document() {
    const PNG: &[u8] = &[
        0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d, b'I', b'H', b'D', b'R', 0,
        0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1f, 0x15, 0xc4, 0x89, 0, 0, 0, 0x0d, b'I', b'D',
        b'A', b'T', 0x78, 0x9c, 0x63, 0xf8, 0xcf, 0xc0, 0xf0, 0x1f, 0, 5, 0, 1, 0xff, 0x89, 0x99,
        0x3d, 0x1d, 0, 0, 0, 0, b'I', b'E', b'N', b'D', 0xae, 0x42, 0x60, 0x82,
    ];
    let mut made = blank("그림");
    made.insert_picture_native(0, 0, 1, &[], PNG, 3000, 3000, 1, 1, "png", "점", None, None)
        .unwrap();
    let mut from = HwpDocument::from_bytes(&made.export_hwpx_native().unwrap()).unwrap();
    let mut to = blank("앞뒤");
    carry(&mut from, &mut to, 1);
    let saved = HwpDocument::from_bytes(&to.export_hwp_native().unwrap()).unwrap();
    let doc = saved.document();
    let picture = doc.sections[0].paragraphs[0]
        .controls
        .iter()
        .find_map(|control| match control {
            Control::Picture(picture) => Some(picture),
            _ => None,
        })
        .expect("그림");
    let index = usize::from(picture.image_attr.bin_data_id) - 1;
    assert_eq!(
        doc.doc_info.bin_data_list[index].data_type,
        rhwp::model::bin_data::BinDataType::Embedding
    );
    assert!(!doc.bin_data_content[index].data.load().is_empty());
}

/// 한/글이 쓴 문서의 본문 전체가 빠짐없이 새 문서로 넘어간다. 차례로 음수 바깥 여백 표, 변경 추적, 개체 번호 칸이
/// 없는 그림, 하이퍼링크 필드, 원본에 없는 그림을 담은 문서다.
#[test]
fn whole_bodies_written_by_hancom_move_to_a_new_document() {
    for name in [
        "issue7198/156403546_negative_spacing_host_after_table.hwp",
        "issue5169_viewtext_changetracking.hwp",
        "issue5524_hangul2024_compat_letterhead.hwp",
        "basic/Hyper(hwp2010).hwp",
        "hwpx/issue1948_cross_para_fieldend.hwpx",
    ] {
        let bytes = std::fs::read(format!("samples/{name}")).unwrap();
        let mut from = HwpDocument::from_bytes(&bytes).unwrap();
        let paragraphs = &from.document().sections[0].paragraphs;
        let last = paragraphs.len() - 1;
        let end = paragraphs[last].text.chars().count();
        from.copy_selection_native(0, 0, 0, last, end).unwrap();
        let fragment = from.export_clipboard_native().unwrap();
        let source = HwpDocument::from_bytes(&fragment).unwrap();
        let mut to = HwpDocument::create_empty();
        to.create_blank_document_native().unwrap();
        to.import_clipboard_native(source.document())
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        to.paste_internal_native(0, 0, 0).unwrap();
        assert_eq!(
            to.get_clipboard_text_native(),
            from.get_clipboard_text_native(),
            "{name}"
        );
    }
}

/// 글줄에 놓인 표로 시작하는 조각은 빈 본문에서 제 문단 모양을 지키고, 글이 있는 문단은 그대로 둔다.
#[test]
fn a_fragment_starting_with_an_inline_table_brings_its_paragraph_shape_to_an_empty_body() {
    let mut from = HwpDocument::create_empty();
    from.create_blank_document_native().unwrap();
    from.create_table_ex_native(0, 0, 0, 1, 1, true, None, None)
        .unwrap();
    from.apply_para_format_native(0, 0, r#"{"alignment":"center"}"#)
        .unwrap();
    from.copy_selection_native(0, 0, 0, 0, 1).unwrap();
    let fragment = from.export_clipboard_native().unwrap();
    let source = HwpDocument::from_bytes(&fragment).unwrap();
    for (text, centered) in [("", true), ("앞", false)] {
        let mut to = blank(text);
        to.import_clipboard_native(source.document()).unwrap();
        to.paste_internal_native(0, 0, text.chars().count())
            .unwrap();
        let doc = to.document();
        let paragraph = &doc.sections[0].paragraphs[0];
        assert!(paragraph
            .controls
            .iter()
            .any(|control| matches!(control, Control::Table(_))));
        let shape = &doc.doc_info.para_shapes[usize::from(paragraph.para_shape_id)];
        assert_eq!(
            shape.alignment == rhwp::model::style::Alignment::Center,
            centered,
            "{text:?}"
        );
    }
}

#[test]
fn selected_drawings_paste_together_or_not_at_all() {
    let mut from = blank("앞뒤");
    let mut targets = Vec::new();
    for offset in [9000, 19000] {
        let made: serde_json::Value = serde_json::from_str(
            &from
                .create_shape_control_native(
                    0,
                    0,
                    1,
                    6000,
                    3000,
                    offset,
                    15000,
                    false,
                    "InFrontOfText",
                    "rectangle",
                    false,
                    false,
                    &[],
                )
                .unwrap(),
        )
        .unwrap();
        targets.push((0, made["controlIdx"].as_u64().unwrap() as usize));
    }
    from.copy_controls_native(0, &targets).unwrap();
    let original = from.export_hwp_native().unwrap();
    assert!(from
        .copy_controls_native(0, &[targets[0], (0, 99)])
        .is_err());
    assert!(from.paste_controls_in_place_native(0, 0, 99).is_err());
    assert_eq!(from.export_hwp_native().unwrap(), original);
    let source = HwpDocument::from_bytes(&from.export_clipboard_native().unwrap()).unwrap();
    let mut to = blank("여기");
    to.import_clipboard_native(source.document()).unwrap();
    for step in 1..=2 {
        let result: serde_json::Value =
            serde_json::from_str(&to.paste_controls_in_place_native(0, 0, 1).unwrap()).unwrap();
        assert_eq!(result["count"], 2);
        let first = result["controlIdx"].as_u64().unwrap() as usize;
        let para = &to.document().sections[0].paragraphs[0];
        assert_eq!(para.text, "여기");
        for (i, x) in [9000, 19000].into_iter().enumerate() {
            let Control::Shape(shape) = &para.controls[first + i] else {
                panic!("도형 없음")
            };
            assert_eq!(shape.common().horizontal_offset, x + 567 * step);
            assert_eq!(shape.common().vertical_offset, 15000 + 567 * step);
        }
    }
    for bytes in [
        to.export_hwp_native().unwrap(),
        to.export_hwpx_native().unwrap(),
    ] {
        let saved = HwpDocument::from_bytes(&bytes).unwrap();
        let para = &saved.document().sections[0].paragraphs[0];
        assert_eq!(para.text, "여기");
        assert_eq!(
            para.controls
                .iter()
                .filter(|c| matches!(c, Control::Shape(_)))
                .count(),
            4
        );
    }
}

/// 문서 끼워 넣기의 스타일 선택을 받아 들이면, 이 문서에도 있는 이름의 스타일은 그 스타일로 잇고 고르지 않은
/// 글자 모양은 이 문서 스타일의 모양을 쓴다. 선택이 없으면 붙이기처럼 모양이 다른 스타일을 새로 들인다.
#[test]
fn a_fragment_imported_with_insert_styles_follows_same_name_styles() {
    let mut from = blank("가나");
    assert!(from.update_style_shapes(0, r#"{"fontSize":1600}"#, "{}"));
    from.copy_selection_native(0, 0, 0, 0, 2).unwrap();
    let fragment = from.export_clipboard_native().unwrap();
    let source = HwpDocument::from_bytes(&fragment).unwrap();
    for (styles, size, added) in [
        (None, 1600, true),
        (Some(false), 1150, false),
        (Some(true), 1600, false),
    ] {
        let mut to = HwpDocument::create_empty();
        to.create_blank_document_native().unwrap();
        assert!(to.update_style_shapes(0, r#"{"fontSize":1150}"#, "{}"));
        let count = to.document().doc_info.styles.len();
        let json = styles.map(|keep| {
            format!(
                r#"{{"keepChar":{keep},"keepPara":false,"copy":false,"initialStyleCount":{count}}}"#
            )
        });
        to.import_clipboard_with_styles_native(source.document(), json.as_deref())
            .unwrap();
        to.paste_internal_native(0, 0, 0).unwrap();
        let doc = to.document();
        let paragraph = &doc.sections[0].paragraphs[0];
        assert_eq!(paragraph.text, "가나", "{styles:?}");
        let id = paragraph.char_shape_id_at(0).unwrap();
        assert_eq!(
            doc.doc_info.char_shapes[id as usize].base_size, size,
            "{styles:?}"
        );
        assert_eq!(doc.doc_info.styles.len() > count, added, "{styles:?}");
    }
    let mut to = HwpDocument::create_empty();
    to.create_blank_document_native().unwrap();
    assert!(to
        .import_clipboard_with_styles_native(source.document(), Some(r#"{"keepChar":true}"#))
        .is_err());
}

/// 글 없는 첫 문단부터 다음 문단까지 복사하면 떠 있는 표 뒤 머리말도 조각에 담겨 다른 문서로 넘어간다.
/// (개체뿐인 문단에서 끝나는 복사는 양 끝 머리말을 원래 구역에 두므로 끝 문단에 글이 있게 고른다.)
#[test]
fn a_header_after_a_table_in_an_empty_paragraph_moves_with_the_paragraph() {
    let bytes = std::fs::read("samples/clipboard_header_after_table.hwp").unwrap();
    let mut from = HwpDocument::from_bytes(&bytes).unwrap();
    let headers = |doc: &rhwp::model::document::Document| {
        doc.sections[0]
            .paragraphs
            .iter()
            .flat_map(|paragraph| &paragraph.controls)
            .filter(|control| matches!(control, Control::Header(_)))
            .count()
    };
    assert_eq!(headers(from.document()), 1);
    assert!(from.document().sections[0].paragraphs[0].text.is_empty());
    let end = from.document().sections[0].paragraphs[1]
        .text
        .chars()
        .count();
    assert!(end > 0);
    from.copy_selection_native(0, 0, 0, 1, end).unwrap();
    let fragment = HwpDocument::from_bytes(&from.export_clipboard_native().unwrap()).unwrap();
    let mut to = blank("앞뒤");
    to.import_clipboard_native(fragment.document()).unwrap();
    to.paste_internal_native(0, 0, 1).unwrap();
    assert_eq!(headers(to.document()), 1);
}

/// 조각 문서에는 빈 문서의 바탕글과 원본 바탕글이 함께 들어 있다. 스타일 사본을 고르면 쓰는 바탕글이 사본(1)이 된다.
#[test]
fn a_fragment_imported_as_a_style_copy_takes_the_first_copy_number() {
    let mut from = blank("가나");
    assert!(from.update_style_shapes(0, r#"{"fontSize":1600}"#, "{}"));
    from.copy_selection_native(0, 0, 0, 0, 2).unwrap();
    let fragment = from.export_clipboard_native().unwrap();
    let source = HwpDocument::from_bytes(&fragment).unwrap();
    let mut to = HwpDocument::create_empty();
    to.create_blank_document_native().unwrap();
    let count = to.document().doc_info.styles.len();
    let base = to.document().doc_info.styles[0].local_name.clone();
    let json =
        format!(r#"{{"keepChar":false,"keepPara":false,"copy":true,"initialStyleCount":{count}}}"#);
    to.import_clipboard_with_styles_native(source.document(), Some(&json))
        .unwrap();
    // 붙이기는 첫 문단을 캐럿 문단에 이으므로 문단이 아니라 들인 스타일 목록을 본다.
    let names: Vec<_> = to.document().doc_info.styles[count..]
        .iter()
        .map(|style| style.local_name.clone())
        .collect();
    assert!(names.contains(&format!("{base} 사본(1)")), "{names:?}");
    assert!(!names.contains(&format!("{base} 사본(2)")), "{names:?}");
}

/// 구역마다 따로 들인 조각이 같은 영문 별칭의 스타일을 사본으로 들이면, 앞 조각의 사본과 별칭이 겹치지 않게
/// 다음 번호를 쓴다.
#[test]
fn style_copies_from_separate_fragments_take_distinct_aliases() {
    let mut to = HwpDocument::create_empty();
    to.create_blank_document_native().unwrap();
    to.create_style(r#"{"name":"표 설명","englishName":"Report","type":0,"nextStyleId":0}"#);
    to.create_style(r#"{"name":"보고서 제목","englishName":"Heading","type":0,"nextStyleId":0}"#);
    let count = to.document().doc_info.styles.len();
    let json =
        format!(r#"{{"keepChar":false,"keepPara":false,"copy":true,"initialStyleCount":{count}}}"#);
    for name in ["보고서 제목", "표 설명"] {
        let mut from = blank("가");
        let id = from.create_style(&format!(
            r#"{{"name":"{name}","englishName":"Report","type":0,"nextStyleId":0}}"#
        ));
        from.apply_style_native(0, 0, id as usize).unwrap();
        from.copy_selection_native(0, 0, 0, 0, 1).unwrap();
        let fragment = from.export_clipboard_native().unwrap();
        let source = HwpDocument::from_bytes(&fragment).unwrap();
        to.import_clipboard_with_styles_native(source.document(), Some(&json))
            .unwrap();
    }
    let names: Vec<_> = to.document().doc_info.styles[count..]
        .iter()
        .map(|style| (style.local_name.as_str(), style.english_name.as_str()))
        .collect();
    assert!(
        names.contains(&("보고서 제목 사본(1)", "Report 사본(1)")),
        "{names:?}"
    );
    assert!(
        names.contains(&("표 설명 사본(2)", "Report 사본(2)")),
        "{names:?}"
    );
}

/// 그림 글머리표 문단은 제 그림째 옮겨 간다. 대상 문서에 다른 그림이 먼저 있어 그림 번호가 어긋나는 때와,
/// 번호를 원본 구간(HWPX `paraHead`)에도 적는 문서끼리도 같은 그림을 가리켜야 한다.
#[test]
fn a_picture_bullet_brings_its_picture_to_another_document() {
    // 엔진은 그림을 풀지 않고 바이트를 옮기므로 서로 다르기만 하면 된다.
    const OTHER: &[u8] = b"\x89PNG\r\n\x1a\nother";
    const MARK: &[u8] = b"\x89PNG\r\n\x1a\nbullet";
    let picture_of = |doc: &rhwp::model::document::Document, paragraph: usize| {
        let paragraph = &doc.sections[0].paragraphs[paragraph];
        let shape = &doc.doc_info.para_shapes[usize::from(paragraph.para_shape_id)];
        assert_eq!(shape.head_type, rhwp::model::style::HeadType::Bullet);
        let bullet = &doc.doc_info.bullets[usize::from(shape.numbering_id) - 1];
        let id = bullet.image_reference().expect("글머리표 그림");
        doc.bin_data_content[usize::from(id) - 1]
            .data
            .load()
            .to_vec()
    };
    let reopen = |doc: &HwpDocument, hwpx: bool| {
        let bytes = if hwpx {
            doc.export_hwpx_native().unwrap()
        } else {
            doc.export_hwp_native().unwrap()
        };
        HwpDocument::from_bytes(&bytes).unwrap()
    };
    let mut made = blank("글머리");
    let bullet = made
        .create_bullet_native(r#"{"char":"●"}"#, Some((MARK, "png")))
        .unwrap();
    made.apply_para_format_native(
        0,
        0,
        &format!(r#"{{"headType":"Bullet","numberingId":{bullet},"paraLevel":0}}"#),
    )
    .unwrap();
    // 문단 끝까지 골라야 문단 모양이 함께 간다.
    made.split_paragraph_native(0, 0, 3, None).unwrap();
    for from_hwpx in [false, true] {
        for to_hwpx in [false, true] {
            let mut from = reopen(&made, from_hwpx);
            let mut target = blank("그림");
            target
                .insert_picture_native(
                    0,
                    0,
                    0,
                    &[],
                    OTHER,
                    3000,
                    3000,
                    1,
                    1,
                    "png",
                    "점",
                    None,
                    None,
                )
                .unwrap();
            let mut to = reopen(&target, to_hwpx);
            to.split_paragraph_native(0, 0, 2, None).unwrap();
            from.copy_selection_native(0, 0, 0, 1, 0).unwrap();
            let fragment = from.export_clipboard_native().unwrap();
            let source = HwpDocument::from_bytes(&fragment).unwrap();
            // 두 번 붙여도 정의와 그림은 한 벌이다.
            for _ in 0..2 {
                to.import_clipboard_native(source.document()).unwrap();
            }
            to.paste_internal_native(0, 1, 0).unwrap();
            let doc = to.document();
            assert_eq!(doc.sections[0].paragraphs[1].text, "글머리");
            assert_eq!(picture_of(doc, 1), MARK, "{from_hwpx} {to_hwpx}");
            assert_eq!(doc.bin_data_content.len(), 2);
            for saved_hwpx in [false, true] {
                let saved = reopen(&to, saved_hwpx);
                assert_eq!(
                    picture_of(saved.document(), 1),
                    MARK,
                    "{from_hwpx} {to_hwpx} {saved_hwpx}"
                );
            }
        }
    }
}

fn bullet_picture(doc: &rhwp::model::document::Document, para_shape: u16) -> Vec<u8> {
    let shape = &doc.doc_info.para_shapes[usize::from(para_shape)];
    let bullet = &doc.doc_info.bullets[usize::from(shape.numbering_id) - 1];
    let id = bullet.image_reference().expect("글머리표 그림");
    doc.bin_data_content[usize::from(id) - 1]
        .data
        .load()
        .to_vec()
}

/// 그림이 다른 글머리표 `others`개 뒤에 `mark` 글머리표를 만들어 첫 문단에 건 문서.
fn picture_bullets(others: usize, mark: &[u8]) -> HwpDocument {
    let mut doc = blank("글머리");
    for n in 0..others {
        let other = [b"\x89PNG\r\n\x1a\n".as_slice(), &(n as u32).to_le_bytes()].concat();
        doc.create_bullet_native(r#"{"char":"●"}"#, Some((&other, "png")))
            .unwrap();
    }
    let bullet = doc
        .create_bullet_native(r#"{"char":"●"}"#, Some((mark, "png")))
        .unwrap();
    doc.apply_para_format_native(
        0,
        0,
        &format!(r#"{{"headType":"Bullet","numberingId":{bullet},"paraLevel":0}}"#),
    )
    .unwrap();
    doc.split_paragraph_native(0, 0, 3, None).unwrap();
    doc
}

fn saved(doc: &HwpDocument) -> [HwpDocument; 2] {
    [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ]
    .map(|bytes| HwpDocument::from_bytes(&bytes).unwrap())
}

/// HWP 글머리표의 그림 번호는 두 바이트다. 아랫바이트만 읽으면 300번째 그림이 44번째 그림으로 바뀐다.
#[test]
fn a_picture_bullet_past_the_255th_picture_keeps_its_picture() {
    const MARK: &[u8] = b"\x89PNG\r\n\x1a\nbullet";
    let shape =
        |doc: &HwpDocument, p: usize| doc.document().sections[0].paragraphs[p].para_shape_id;
    let made = picture_bullets(299, MARK);
    for mut from in saved(&made) {
        assert_eq!(bullet_picture(from.document(), shape(&from, 0)), MARK);
        from.copy_selection_native(0, 0, 0, 1, 0).unwrap();
        let fragment = from.export_clipboard_native().unwrap();
        let source = HwpDocument::from_bytes(&fragment).unwrap();
        for others in [0, 298] {
            for mut to in saved(&picture_bullets(others, b"\x89PNG\r\n\x1a\nown")) {
                to.import_clipboard_native(source.document()).unwrap();
                to.paste_internal_native(0, 1, 0).unwrap();
                for back in saved(&to) {
                    assert_eq!(back.document().sections[0].paragraphs[1].text, "글머리");
                    assert_eq!(bullet_picture(back.document(), shape(&back, 1)), MARK);
                }
            }
        }
    }
}

/// HWPX 글머리표 그림에는 8×8 패턴 효과를 적을 값이 없다. 들이면 그 문서를 HWPX로 저장하지 못하므로 거절한다.
#[test]
fn a_picture_bullet_with_a_pattern_effect_is_refused() {
    let mut from = picture_bullets(0, b"\x89PNG\r\n\x1a\nbullet");
    from.document_mut().doc_info.bullets[0].image_data[2] = 3;
    let mut to = blank("대상");
    assert!(to.import_clipboard_native(from.document()).is_err());
    assert!(to.document().doc_info.bullets.is_empty());
    to.export_hwpx_native().unwrap();
}

/// 스타일 가져오기도 그림 글머리표의 그림을 함께 들인다. 번호만 옮기면 이 문서의 다른 그림을 가리킨다.
#[test]
fn an_imported_style_brings_its_bullet_picture() {
    const MARK: &[u8] = b"\x89PNG\r\n\x1a\nbullet";
    let mut made = picture_bullets(0, MARK);
    let shape = made.document().sections[0].paragraphs[0].para_shape_id;
    let id = made.create_style(r#"{"name":"그림 목록","englishName":"","type":0,"nextStyleId":0}"#);
    let style = &mut made.document_mut().doc_info.styles[id as usize];
    style.para_shape_id = shape;
    style.raw_data = None;
    made.document_mut().doc_info.raw_stream_dirty = true;
    for (from_at, from) in saved(&made).iter().enumerate() {
        for (to_at, mut to) in saved(&picture_bullets(1, b"\x89PNG\r\n\x1a\nown"))
            .into_iter()
            .enumerate()
        {
            to.import_styles_native(from.document(), &["그림 목록".into()], false)
                .unwrap();
            for (back_at, back) in saved(&to).iter().enumerate() {
                let styles = &back.document().doc_info.styles;
                let style = styles.iter().find(|s| s.local_name == "그림 목록").unwrap();
                assert_eq!(
                    bullet_picture(back.document(), style.para_shape_id),
                    MARK,
                    "{from_at} {to_at} {back_at}"
                );
            }
        }
    }
}

/// `ids` 순번(0부터) 그림을 본문에서 지우고 HWP로 저장해 다시 연다. 저장 번호에는 구멍이 남는다.
fn with_deleted_pictures(pictures: u8, deleted: &[usize]) -> HwpDocument {
    let mut doc = blank("그림");
    for n in 0..pictures {
        let bytes = [b"\x89PNG\r\n\x1a\nown".as_slice(), &[n]].concat();
        doc.insert_picture_native(
            0,
            0,
            0,
            &[],
            &bytes,
            3000,
            3000,
            1,
            1,
            "png",
            "점",
            None,
            None,
        )
        .unwrap();
    }
    let mut doc = HwpDocument::from_bytes(&doc.export_hwp_native().unwrap()).unwrap();
    for &n in deleted {
        let mark = [b"\x89PNG\r\n\x1a\nown".as_slice(), &[n as u8]].concat();
        let document = doc.document();
        let (paragraph, control) = document.sections[0]
            .paragraphs
            .iter()
            .enumerate()
            .flat_map(|(p, paragraph)| (0..paragraph.controls.len()).map(move |c| (p, c)))
            .find(|&(p, c)| {
                matches!(&document.sections[0].paragraphs[p].controls[c], Control::Picture(picture)
                    if document.bin_data_content[usize::from(picture.image_attr.bin_data_id) - 1].data.load() == mark)
            })
            .unwrap();
        doc.delete_picture_control_native(0, paragraph, control)
            .unwrap();
    }
    let doc = HwpDocument::from_bytes(&doc.export_hwp_native().unwrap()).unwrap();
    assert_eq!(
        doc.document().bin_data_content.len(),
        usize::from(pictures) - deleted.len()
    );
    doc
}

/// 숨은 설명을 고칠 때마다 글머리표와 그림이 한 벌씩 늘던 결함.
#[test]
fn editing_a_hidden_comment_keeps_one_copy_of_a_picture_bullet() {
    const MARK: &[u8] = b"\x89PNG\r\n\x1a\nbullet";
    for (at, mut doc) in saved(&picture_bullets(1, MARK)).into_iter().enumerate() {
        let shape = doc.document().sections[0].paragraphs[0].para_shape_id;
        let counts = |doc: &HwpDocument| {
            let document = doc.document();
            (
                document.doc_info.bullets.len(),
                document.bin_data_content.len(),
                document.doc_info.bin_data_list.len(),
            )
        };
        let before = counts(&doc);
        doc.insert_hidden_comment_native(0, 0, &[], 0).unwrap();
        let control = doc.document().sections[0].paragraphs[0]
            .controls
            .iter()
            .position(|control| matches!(control, Control::HiddenComment(_)))
            .unwrap();
        for _ in 0..3 {
            let mut edited = doc.hidden_comment_document(0, 0, &[], control).unwrap();
            edited.insert_text_native(0, 0, 0, "글").unwrap();
            doc.set_hidden_comment_from(0, 0, &[], control, edited.document())
                .unwrap();
        }
        assert_eq!(counts(&doc), before, "{at}");
        for back in saved(&doc) {
            assert_eq!(bullet_picture(back.document(), shape), MARK, "{at}");
        }
    }
}

/// 앞 그림을 지우면 HWPX 매니페스트 이름의 번호와 자리가 어긋난다. 번호를 두 번 고치면 다른 그림이 된다.
#[test]
fn a_picture_bullet_keeps_its_picture_after_an_earlier_picture_is_deleted() {
    const MARK: &[u8] = b"\x89PNG\r\n\x1a\nbullet";
    let mut made = picture_bullets(0, MARK);
    for n in 0..2u8 {
        let bytes = [b"\x89PNG\r\n\x1a\nown".as_slice(), &[n]].concat();
        made.insert_picture_native(
            0,
            0,
            0,
            &[],
            &bytes,
            3000,
            3000,
            1,
            1,
            "png",
            "점",
            None,
            None,
        )
        .unwrap();
    }
    // 글머리표 그림이 맨 뒤로 가도록 목록을 돌린다.
    let document = made.document_mut();
    document.bin_data_content.rotate_left(1);
    document.doc_info.bin_data_list.rotate_left(1);
    for (n, (content, record)) in document
        .bin_data_content
        .iter_mut()
        .zip(&mut document.doc_info.bin_data_list)
        .enumerate()
    {
        content.id = n as u16 + 1;
        record.storage_id = n as u16 + 1;
        record.raw_data = None;
    }
    document.doc_info.bullets[0].image_data[3] = 3;
    document.doc_info.bullets[0].raw_data = None;
    for control in document.sections[0]
        .paragraphs
        .iter_mut()
        .flat_map(|p| &mut p.controls)
    {
        if let Control::Picture(picture) = control {
            picture.image_attr.bin_data_id -= 1;
        }
    }
    document.doc_info.raw_stream_dirty = true;
    document.sections[0].raw_stream = None;
    for (at, mut doc) in saved(&made).into_iter().enumerate() {
        let shape = |doc: &HwpDocument| {
            let paragraphs = &doc.document().sections[0].paragraphs;
            paragraphs
                .iter()
                .find(|p| p.text.contains("글머리"))
                .unwrap()
                .para_shape_id
        };
        assert_eq!(bullet_picture(doc.document(), shape(&doc)), MARK);
        let first = doc.document().sections[0]
            .paragraphs
            .iter()
            .enumerate()
            .find_map(|(p, paragraph)| {
                let c = paragraph.controls.iter().position(
                    |c| matches!(c, Control::Picture(p) if p.image_attr.bin_data_id == 1),
                )?;
                Some((p, c))
            })
            .unwrap();
        doc.delete_picture_control_native(0, first.0, first.1)
            .unwrap();
        for back in saved(&doc) {
            assert_eq!(bullet_picture(back.document(), shape(&back)), MARK, "{at}");
            for again in saved(&back) {
                assert_eq!(
                    bullet_picture(again.document(), shape(&again)),
                    MARK,
                    "{at}"
                );
            }
        }
    }
}

/// 저장 번호에 구멍이 있는 문서로 스타일을 가져와도 글머리표는 제 그림을, 글꼴은 제 파일을 가리킨다.
/// 덮어쓰기를 되풀이해도 그림은 한 벌이다.
#[test]
fn styles_imported_into_a_document_with_missing_picture_numbers_keep_their_files() {
    const MARK: &[u8] = b"\x89PNG\r\n\x1a\nbullet";
    const FONT: &[u8] = b"\0\x01\0\0font";
    let mut made = picture_bullets(0, MARK);
    let shape = made.document().sections[0].paragraphs[0].para_shape_id;
    let id = made.create_style(r#"{"name":"그림 목록","englishName":"","type":0,"nextStyleId":0}"#);
    let document = made.document_mut();
    document
        .bin_data_content
        .push(rhwp::model::bin_data::BinDataContent {
            id: 2,
            data: FONT.to_vec().into(),
            extension: "ttf".into(),
        });
    document
        .doc_info
        .bin_data_list
        .push(rhwp::model::bin_data::BinData {
            storage_id: 2,
            extension: Some("ttf".into()),
            ..document.doc_info.bin_data_list[0].clone()
        });
    let font = rhwp::model::style::Font {
        name: "담은 글꼴".into(),
        is_embedded: true,
        resolved_bin_data_id: Some(2),
        alt_type: 1,
        ..Default::default()
    };
    document.doc_info.font_faces[0].push(font);
    let mut char_shape = document.doc_info.char_shapes[0].clone();
    char_shape.raw_data = None;
    char_shape.font_ids[0] = document.doc_info.font_faces[0].len() as u16 - 1;
    document.doc_info.char_shapes.push(char_shape);
    let style = &mut document.doc_info.styles[id as usize];
    style.para_shape_id = shape;
    style.char_shape_id = document.doc_info.char_shapes.len() as u16 - 1;
    style.raw_data = None;
    document.doc_info.raw_stream_dirty = true;
    let from = HwpDocument::from_bytes(&made.export_hwpx_native().unwrap()).unwrap();
    let font_bytes = |doc: &HwpDocument| {
        let document = doc.document();
        let font = document.doc_info.font_faces[0]
            .iter()
            .find(|font| font.name == "담은 글꼴")
            .unwrap();
        let id = font.resolved_bin_data_id.unwrap();
        let content = document.bin_data_content.iter().find(|c| c.id == id);
        content.unwrap().data.load().to_vec()
    };
    assert_eq!(font_bytes(&from), FONT);
    for (pictures, deleted) in [(3, vec![0]), (5, vec![0, 2, 3])] {
        let mut to = with_deleted_pictures(pictures, &deleted);
        for _ in 0..3 {
            to.import_styles_native(from.document(), &["그림 목록".into()], true)
                .unwrap();
        }
        assert_eq!(font_bytes(&to), FONT, "{pictures}");
        assert_eq!(
            to.document().bin_data_content.len(),
            usize::from(pictures) - deleted.len() + 2
        );
        let [hwp, hwpx] = saved(&to);
        assert_eq!(font_bytes(&hwpx), FONT, "{pictures}");
        for back in [to, hwp, hwpx] {
            let styles = &back.document().doc_info.styles;
            let style = styles.iter().find(|s| s.local_name == "그림 목록").unwrap();
            assert_eq!(bullet_picture(back.document(), style.para_shape_id), MARK);
        }
    }
}
