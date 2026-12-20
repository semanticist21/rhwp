//! 공개 삽입/캡션 API의 번호 소유와 HWP/HWPX 저장 재열기.
//! 독립 Hancom2020 Print / Native+fresh WASM 전쪽 및 px 선정 근거: stage24 보고서.
//! 빈 문서 원형에서 공개 API로 편집하며 parser의 저장 번호 캐시를 덮지 않는다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::{model::control::Control, wasm_api::HwpDocument, DocumentCore};

fn fresh() -> HwpDocument {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("samples/hwpx/hancom-hwp/blank_hwpx.hwp");
    HwpDocument::from_bytes(&std::fs::read(path).unwrap()).unwrap()
}
fn owners(doc: &HwpDocument, picture: bool) -> Vec<usize> {
    doc.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .enumerate()
        .filter_map(|(i, c)| match c {
            Control::Picture(_) if picture => Some(i),
            Control::Table(_) if !picture => Some(i),
            _ => None,
        })
        .collect()
}
fn numbers(doc: &HwpDocument, picture: bool) -> Vec<(u16, u16)> {
    owners(doc, picture)
        .into_iter()
        .flat_map(|i| {
            let caption = match &doc.document().sections[0].paragraphs[0].controls[i] {
                Control::Picture(p) => &p.caption,
                Control::Table(t) => &t.caption,
                _ => unreachable!(),
            };
            caption
                .iter()
                .flat_map(|c| &c.paragraphs)
                .flat_map(|p| &p.controls)
                .filter_map(|c| {
                    if let Control::AutoNumber(a) = c {
                        Some((a.assigned_number, a.number))
                    } else {
                        None
                    }
                })
                .collect::<Vec<_>>()
        })
        .collect()
}
fn painted(core: &DocumentCore) -> Vec<u16> {
    use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
    fn walk(n: &RenderNode, caption: bool, out: &mut Vec<u16>) {
        let caption = if let RenderNodeType::TextLine(l) = &n.node_type {
            l.caption_owner.is_some()
        } else {
            caption
        };
        if caption {
            if let RenderNodeType::TextRun(r) = &n.node_type {
                if let Some(value) = r.display_text.as_deref().and_then(|s| s.parse().ok()) {
                    out.push(value)
                }
            }
        }
        for child in &n.children {
            walk(child, caption, out)
        }
    }
    let mut out = Vec::new();
    for page in 0..core.page_count() {
        walk(
            &core.build_page_render_tree(page).unwrap().root,
            false,
            &mut out,
        )
    }
    out
}
fn assert_table_caption_flow(core: &DocumentCore) {
    use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
    fn walk(
        n: &RenderNode,
        tables: &mut Vec<(usize, f64, f64)>,
        captions: &mut Vec<(usize, f64, f64)>,
    ) {
        match &n.node_type {
            RenderNodeType::Table(t) => {
                if let Some(ci) = t.control_index {
                    tables.push((ci, n.bbox.y, n.bbox.y + n.bbox.height))
                }
            }
            RenderNodeType::TextLine(l) => {
                if let Some(o) = &l.caption_owner {
                    captions.push((o.control_idx, n.bbox.y, n.bbox.y + n.bbox.height))
                }
            }
            _ => {}
        }
        for c in &n.children {
            walk(c, tables, captions)
        }
    }
    let mut tables = Vec::new();
    let mut captions = Vec::new();
    for page in 0..core.page_count() {
        walk(
            &core.build_page_render_tree(page).unwrap().root,
            &mut tables,
            &mut captions,
        )
    }
    assert_eq!(tables.len(), 3);
    // 전쪽/완료 페이지 qualification 후 보호하는 독립 Print의 둘째 표 윗선.
    // 96dpi y=193.228 CSSpx±2에서 실제 Native PNG의 긴 잉크를 검사한다.
    #[cfg(feature = "native-skia")]
    {
        let bytes = core
            .render_page_png_native_with_profile_and_export_options(
                0,
                rhwp::paint::RenderProfile::Print,
                &rhwp::document_core::queries::rendering::PngExportOptions {
                    dpi: Some(96.),
                    ..Default::default()
                },
            )
            .unwrap();
        let png = image::load_from_memory(&bytes).unwrap().to_rgb8();
        let y = 193.228_f64;
        let columns = 118..676;
        let ink = columns
            .clone()
            .filter(|&x| {
                ((y - 2.).ceil() as u32..=(y + 2.).floor() as u32).any(|row| {
                    let p = png.get_pixel(x, row);
                    p[0].max(p[1]).max(p[2]) <= 220
                })
            })
            .count();
        assert!(
            ink * 10 >= columns.len() * 9,
            "독립 Print 둘째 표 윗선±2CSSpx의 잉크가 부족하다: {ink}/{}",
            columns.len()
        );
    }
    for (i, &(ci, top, bottom)) in tables.iter().enumerate() {
        for &(owner, cap_top, cap_bottom) in &captions {
            if owner != ci {
                continue;
            }
            assert!(cap_top>=bottom,"아래 캡션이 자기 표 본체 아래에 속한다: table={top}..{bottom}, caption={cap_top}..{cap_bottom}");
            if let Some(next) = tables.get(i + 1) {
                assert!(cap_bottom<=next.1,
                "이전 표의 캡션 상자에 다음 표가 진입하지 않는다: caption end={cap_bottom}, next start={}",next.1)
            }
        }
    }
}
fn assert_roundtrip(doc: &HwpDocument, picture: bool, expected: &[u16]) {
    assert_eq!(
        numbers(doc, picture)
            .iter()
            .map(|n| n.0)
            .collect::<Vec<_>>(),
        expected
    );
    if !picture {
        assert_table_caption_flow(doc)
    }
    assert_eq!(
        painted(doc),
        expected,
        "실제 캡션 paint의 내용 소유·순서·누락/중복"
    );
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let reopened = HwpDocument::from_bytes(&bytes).unwrap();
        assert_eq!(
            owners(&reopened, picture).len(),
            3,
            "캡션 없는 원문 개체도 보존한다"
        );
        assert_eq!(
            numbers(&reopened, picture)
                .iter()
                .map(|n| n.0)
                .collect::<Vec<_>>(),
            expected,
            "저장·재열기 뒤에도 같은 원문 개체가 같은 번호를 소유한다"
        );
        if !picture {
            assert_table_caption_flow(&reopened)
        }
        assert_eq!(
            painted(&reopened),
            expected,
            "저장된 원시 번호 범주를 실제 paint까지 전달한다"
        );
    }
}
// 독립 Print 생산 입력과 같은 1px 투명 원본. 번호 검사는 그림 픽셀에 의존하지 않는다.
const IMAGE: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0, 0, 0, 0x0D, 0x49, 0x48, 0x44, 0x52, 0, 0, 0,
    1, 0, 0, 0, 1, 8, 6, 0, 0, 0, 0x1F, 0x15, 0xC4, 0x89, 0, 0, 0, 0x0A, 0x49, 0x44, 0x41, 0x54,
    0x78, 0x9C, 0x63, 0, 1, 0, 0, 0, 5, 0, 1, 0x0D, 0x0A, 0x2D, 0xB4, 0, 0, 0, 0, 0x49, 0x45, 0x4E,
    0x44, 0xAE, 0x42, 0x60, 0x82,
];

fn captioned_block(picture: bool) -> HwpDocument {
    let mut doc = fresh();
    doc.insert_text_native(0, 0, 0, "첫").unwrap();
    doc.split_paragraph_native(0, 0, 1, None).unwrap();
    if picture {
        doc.insert_picture_native(
            0,
            1,
            0,
            &[],
            IMAGE,
            3000,
            3000,
            1,
            1,
            "png",
            "그림",
            None,
            None,
        )
        .unwrap();
        doc.set_picture_properties_native(0, 1, 0, r#"{"hasCaption":true,"treatAsChar":true}"#)
            .unwrap();
    } else {
        doc.create_table_ex_native(0, 1, 0, 1, 1, true, None, None)
            .unwrap();
        doc.set_table_properties_native(0, 1, 0, r#"{"hasCaption":true}"#)
            .unwrap();
    }
    doc
}

fn copy_captioned_block(doc: &mut HwpDocument) -> Result<String, rhwp::error::HwpError> {
    doc.apply_template_operation_json_native(&serde_json::json!({
        "operation":{"action":"repeat_and_fill_paragraph_block",
            "request":{"block":{"sectionIndex":0,"sourceStart":1,"sourceEnd":2,"insertBefore":1,"count":1},
                       "bindings":[],"records":[{}]}}
    }).to_string())
}

fn assert_painted_after_edit_and_save(doc: &HwpDocument, expected: &[u16]) {
    assert_eq!(painted(doc), expected, "편집 직후");
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        assert_eq!(painted(&HwpDocument::from_bytes(&bytes).unwrap()), expected);
    }
}

// 첫 개체는 캡션이 없어도 번호를 소비한다. 둘째 캡션의 표시 번호만 관찰한다.
fn copy_first_without_caption(picture: bool) -> HwpDocument {
    let mut doc = captioned_block(picture);
    copy_captioned_block(&mut doc).unwrap();
    if picture {
        doc.set_picture_properties_native(0, 1, 0, r#"{"hasCaption":false,"treatAsChar":false}"#)
            .unwrap();
    } else {
        doc.set_table_properties_native(0, 1, 0, r#"{"hasCaption":false}"#)
            .unwrap();
    }
    doc.copy_control_native(0, 1, &[], 0).unwrap();
    assert_eq!(painted(&doc), [2]);
    doc
}

#[test]
fn paste_into_cell_counts_nested_table_before_next_caption() {
    for by_path in [false, true] {
        let mut doc = copy_first_without_caption(false);
        if by_path {
            doc.paste_internal_in_cell_by_path_native(0, 1, &[(0, 0, 0)], 0)
                .unwrap();
        } else {
            doc.paste_internal_in_cell_native(0, 1, 0, 0, 0, 0).unwrap();
        }
        assert_painted_after_edit_and_save(&doc, &[3]);
        doc.delete_cell_table_control_by_path_native(
            0,
            1,
            r#"[{"controlIndex":0,"cellIndex":0,"cellParaIndex":0}]"#,
            0,
        )
        .unwrap();
        assert_painted_after_edit_and_save(&doc, &[2]);
    }
}

#[test]
fn deleting_a_pasted_inline_table_selection_renumbers_the_next_caption() {
    for in_cell in [false, true] {
        let mut doc = copy_first_without_caption(false);
        let path = [(0, 0, 0)];
        if in_cell {
            doc.paste_internal_in_cell_by_path_logical_native(0, 1, &path, 0)
                .unwrap();
        } else {
            doc.paste_internal_logical_native(0, 0, 1).unwrap();
        }
        assert_eq!(painted(&doc), [3]);
        // 본문 '첫' 뒤 또는 빈 셀 첫 자리에 붙인 표의 논리 한 칸만 고른다.
        if in_cell {
            doc.delete_range_in_cell_logical_by_path(0, 1, &path, 0, 0, 0, 1)
                .unwrap();
        } else {
            doc.delete_range_logical_native(0, 0, 1, 0, 2).unwrap();
        }
        assert_eq!(doc.document().sections[0].paragraphs[0].text, "첫");
        assert_painted_after_edit_and_save(&doc, &[2]);
    }
}

fn first_cell_at_depth(depth: usize) -> (HwpDocument, Vec<(usize, usize, usize)>) {
    let mut doc = copy_first_without_caption(false);
    let path = vec![(0, 0, 0); depth];
    for level in 1..depth {
        doc.paste_internal_in_cell_by_path_logical_native(0, 1, &path[..level], 0)
            .unwrap();
    }
    (doc, path)
}

#[test]
fn deleting_text_around_a_pasted_table_in_a_cell_renumbers_the_next_caption() {
    for depth in [1, 2] {
        let (mut doc, path) = first_cell_at_depth(depth);
        doc.insert_text_in_cell_by_path(0, 1, &path, 0, "앞뒤")
            .unwrap();
        doc.paste_internal_in_cell_by_path_logical_native(0, 1, &path, 1)
            .unwrap();
        assert_eq!(painted(&doc), [depth as u16 + 2]);
        // 글자 자리로는 두 글자를 고르면 그 사이의 표도 함께 지워진다.
        if depth == 1 {
            doc.delete_range_native(0, 0, 0, 0, 2, Some((1, 0, 0)))
                .unwrap();
        } else {
            doc.delete_range_in_cell_by_path(0, 1, &path, 0, 0, 0, 2)
                .unwrap();
        }
        assert_painted_after_edit_and_save(&doc, &[depth as u16 + 1]);
    }
}

#[test]
fn deleting_a_row_or_column_with_a_pasted_table_renumbers_the_next_caption() {
    for depth in [1, 2] {
        for row in [true, false] {
            let (mut doc, path) = first_cell_at_depth(depth);
            doc.edit_table_lines_by_path(0, 1, &path, row, false, 0, true)
                .unwrap();
            doc.paste_internal_in_cell_by_path_logical_native(0, 1, &path, 0)
                .unwrap();
            assert_eq!(painted(&doc), [depth as u16 + 2]);
            doc.edit_table_lines_by_path(0, 1, &path, row, true, 0, false)
                .unwrap();
            assert_painted_after_edit_and_save(&doc, &[depth as u16 + 1]);
        }
    }
}

#[test]
fn deleting_a_row_reorders_captions_in_surviving_merged_and_lower_cells() {
    fn numbers_by_column(doc: &HwpDocument, left_row: u16) -> [u16; 2] {
        let Control::Table(outer) = &doc.document().sections[0].paragraphs[1].controls[0] else {
            panic!("바깥 표 없음")
        };
        [(left_row, 0), (0, 1)].map(|(row, col)| {
            let cell = outer.cell_at(row, col).unwrap();
            let Control::Table(inner) = &cell.paragraphs[0].controls[0] else {
                panic!("안쪽 표 없음")
            };
            let Control::AutoNumber(number) =
                &inner.caption.as_ref().unwrap().paragraphs[0].controls[0]
            else {
                panic!("캡션 번호 없음")
            };
            number.assigned_number
        })
    }

    let mut doc = copy_first_without_caption(false);
    doc.insert_table_row_native(0, 1, 0, 0, true).unwrap();
    doc.insert_table_column_native(0, 1, 0, 0, true).unwrap();
    doc.merge_table_cells_native(0, 1, 0, 0, 1, 1, 1).unwrap();
    doc.copy_control_native(0, 2, &[], 0).unwrap();
    // 오른쪽 병합 셀과 왼쪽 아래 셀에 각각 표를 붙인다. 지울 왼쪽 위 셀은 비어 있다.
    for cell in [1, 2] {
        doc.paste_internal_in_cell_by_path_logical_native(0, 1, &[(0, cell, 0)], 0)
            .unwrap();
    }
    assert_eq!(numbers_by_column(&doc, 1), [3, 2]);
    doc.delete_table_row_native(0, 1, 0, 0).unwrap();
    assert_eq!(numbers_by_column(&doc, 0), [2, 3]);
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let reopened = HwpDocument::from_bytes(&bytes).unwrap();
        assert_eq!(numbers_by_column(&reopened, 0), [2, 3]);
    }
}

fn paste_into_header_or_footer(doc: &mut HwpDocument, header: bool) {
    let created: serde_json::Value =
        serde_json::from_str(&doc.create_header_footer_native(0, header, 0).unwrap()).unwrap();
    let control = created["controlIndex"].as_u64().unwrap() as usize;
    doc.paste_internal_in_cell_by_path_logical_native(0, 0, &[(control, 0, 0)], 0)
        .unwrap();
}

#[test]
fn footer_table_edits_refresh_the_independent_body_number_and_its_caption() {
    fn check(doc: &HwpDocument, expected: u16) {
        assert_eq!(painted(doc), [expected]);
        let text = (0..doc.page_count())
            .map(|page| doc.extract_page_text_native(page).unwrap())
            .collect::<String>();
        assert!(
            text.split_whitespace()
                .collect::<String>()
                .contains(&format!("값{expected}")),
            "본문 독립 표 번호가 캡션과 다릅니다. {text}"
        );
    }

    fn check_after_edit(doc: &HwpDocument, expected: u16) {
        check(doc, expected);
        let Control::AutoNumber(number) = &doc.document().sections[0].paragraphs[3].controls[0]
        else {
            panic!("자동 번호 없음")
        };
        assert_eq!(number.number, 73, "원본 저장 번호를 바꾸지 않는다");
        for bytes in [
            doc.export_hwp_native().unwrap(),
            doc.export_hwpx_native().unwrap(),
        ] {
            check(&HwpDocument::from_bytes(&bytes).unwrap(), expected);
        }
    }

    let mut doc = copy_first_without_caption(false);
    // 표 뒤에 같은 종류의 독립 번호를 둔다. 번호 필드 자신은 순번을 소비하지 않는다.
    let mut input = doc.document().clone();
    let paras = &mut input.sections[0].paragraphs;
    let Control::Table(table) = &paras[2].controls[0] else {
        panic!("표 없음")
    };
    let mut field = table.caption.as_ref().unwrap().paragraphs[0].clone();
    field.text = field.text.replacen('표', "값", 1);
    let Control::AutoNumber(number) = &mut field.controls[0] else {
        panic!("자동 번호 없음")
    };
    number.number = 73;
    paras.push(field);
    doc.set_document(input);
    doc.copy_control_native(0, 1, &[], 0).unwrap();
    check(&doc, 2);
    paste_into_header_or_footer(&mut doc, false);
    check_after_edit(&doc, 3);
    doc.delete_header_footer_native(0, false, 0).unwrap();
    check_after_edit(&doc, 2);
}

#[test]
fn erasing_header_or_footer_codes_renumbers_the_body_table_before_save() {
    for (header, kind) in [(true, "머리말"), (false, "꼬리말")] {
        let mut doc = captioned_block(false);
        // 머리말·꼬리말에 붙일 복사본은 번호만 차지하고, 본문 표에만 캡션을 보인다.
        doc.set_table_properties_native(0, 1, 0, r#"{"hasCaption":false}"#)
            .unwrap();
        doc.copy_control_native(0, 1, &[], 0).unwrap();
        doc.set_table_properties_native(0, 1, 0, r#"{"hasCaption":true}"#)
            .unwrap();
        paste_into_header_or_footer(&mut doc, header);
        assert_painted_after_edit_and_save(&doc, &[2]);
        let kinds = [kind.to_string()];
        let removed = if header {
            doc.erase_control_codes_native(&kinds, Some(&[0]))
        } else {
            doc.erase_control_codes_deep_native(&kinds, &[0])
        };
        assert_eq!(removed.unwrap(), 1);
        assert_painted_after_edit_and_save(&doc, &[1]);
    }
}

#[test]
fn erasing_restart_and_table_codes_updates_the_current_and_following_sections() {
    use rhwp::model::control::AutoNumberType;
    let mut doc = captioned_block(false);
    copy_captioned_block(&mut doc).unwrap();
    copy_captioned_block(&mut doc).unwrap();
    // 첫 구역의 표 2개에 이어 둘째 구역의 표도 같은 번호를 이어 받는다.
    doc.split_section_native(0, 3, 0).unwrap();
    doc.insert_new_number_of_kind_native(0, 0, 1, 7, AutoNumberType::Table)
        .unwrap();
    assert_eq!(painted(&doc), [7, 8, 9]);

    let removed = doc.erase_control_codes_native(&["새 표 번호".into()], None);
    assert_eq!(removed.unwrap(), 1);
    assert_painted_after_edit_and_save(&doc, &[1, 2, 3]);

    let removed = doc.erase_control_codes_deep_native(&["표".into()], &[0]);
    assert_eq!(removed.unwrap(), 1);
    assert_painted_after_edit_and_save(&doc, &[1, 2]);
}

#[test]
fn replacing_or_removing_header_table_restores_following_caption_number() {
    for (header, template) in [
        (true, Some(0)),
        (false, Some(2)),
        (true, None),
        (false, None),
    ] {
        let mut doc = copy_first_without_caption(false);
        paste_into_header_or_footer(&mut doc, header);
        assert_painted_after_edit_and_save(&doc, &[3]);
        if let Some(id) = template {
            doc.apply_hf_template_native(0, header, 0, id).unwrap();
        } else if header {
            doc.replace_range_in_header_footer_native(0, header, 0, 0, 0, 0, 1, "글")
                .unwrap();
        } else {
            doc.delete_header_footer_native(0, header, 0).unwrap();
        }
        assert_painted_after_edit_and_save(&doc, &[2]);
    }
}

#[test]
fn pasting_only_a_number_restart_updates_the_following_table() {
    use rhwp::model::control::AutoNumberType;
    let mut doc = fresh();
    doc.insert_text_native(0, 0, 0, "앞뒤가나").unwrap();
    for _ in 0..2 {
        doc.split_paragraph_native(0, 0, 2, None).unwrap();
    }
    doc.create_table_ex_native(0, 1, 0, 1, 1, true, None, None)
        .unwrap();
    doc.set_table_properties_native(0, 1, 0, r#"{"hasCaption":true}"#)
        .unwrap();
    doc.insert_new_number_of_kind_native(0, 2, 1, 7, AutoNumberType::Table)
        .unwrap();
    assert_eq!(painted(&doc), [1]);
    doc.copy_selection_native(0, 2, 0, 2, 2).unwrap();
    doc.paste_internal_logical_native(0, 0, 1).unwrap();
    assert_painted_after_edit_and_save(&doc, &[7]);
}

#[test]
fn pasting_floating_picture_counts_it_before_next_caption() {
    for in_place in [false, true] {
        let mut doc = copy_first_without_caption(true);
        let result = if in_place {
            doc.paste_control_in_place_native(0, 0, 1)
        } else {
            doc.paste_control_native(0, 0, 1)
        }
        .unwrap();
        let inserted: serde_json::Value = serde_json::from_str(&result).unwrap();
        assert_painted_after_edit_and_save(&doc, &[3]);
        doc.delete_picture_control_native(
            0,
            inserted["paraIdx"].as_u64().unwrap() as usize,
            inserted["controlIdx"].as_u64().unwrap() as usize,
        )
        .unwrap();
        assert_painted_after_edit_and_save(&doc, &[2]);
    }
}

#[test]
fn clipboard_renumbers_pasted_table_and_picture_before_save() {
    for picture in [false, true] {
        let mut doc = captioned_block(picture);
        assert_eq!(painted(&doc), [1]);
        doc.copy_selection_native(0, 0, 1, 1, 0).unwrap();
        doc.paste_internal_native(0, 0, 1).unwrap();
        assert_painted_after_edit_and_save(&doc, &[1, 2]);
    }
}

#[test]
fn repeat_captioned_table_and_picture_renumbers_the_following_object() {
    for picture in [false, true] {
        let mut doc = captioned_block(picture);
        assert_eq!(painted(&doc), [1]);
        copy_captioned_block(&mut doc).unwrap();
        assert_painted_after_edit_and_save(&doc, &[1, 2]);
        if picture {
            doc.delete_picture_control_native(0, 1, 0).unwrap();
        } else {
            doc.delete_table_control_native(0, 1, 0).unwrap();
        }
        assert_painted_after_edit_and_save(&doc, &[1]);
    }
}

#[test]
fn repeat_and_import_reject_a_caption_number_for_a_different_owner() {
    use rhwp::document_core::{ImportParagraphBlockLimits, ImportParagraphBlockRequest};
    use rhwp::model::control::AutoNumberType;
    let request = ImportParagraphBlockRequest {
        source_section: 0,
        source_start: 1,
        source_end: 2,
        target_section: 0,
        insert_before: 1,
        count: 1,
        limits: ImportParagraphBlockLimits::default(),
    };
    let mut doc = captioned_block(false);
    let mut target = fresh();
    target
        .import_paragraph_block_native(doc.document(), &request)
        .unwrap();
    let imported = target.document().sections[0].paragraphs.len();
    let Control::Table(table) = &mut doc.document_mut().sections[0].paragraphs[1].controls[0]
    else {
        panic!("표 없음")
    };
    let Control::AutoNumber(number) =
        &mut table.caption.as_mut().unwrap().paragraphs[0].controls[0]
    else {
        panic!("캡션 번호 없음")
    };
    number.number_type = AutoNumberType::Picture;
    let count = doc.document().sections[0].paragraphs.len();
    assert!(copy_captioned_block(&mut doc)
        .unwrap_err()
        .to_string()
        .contains("AutoNumber"));
    assert_eq!(doc.document().sections[0].paragraphs.len(), count);
    assert!(target
        .import_paragraph_block_native(doc.document(), &request)
        .unwrap_err()
        .to_string()
        .contains("AutoNumber"));
    assert_eq!(target.document().sections[0].paragraphs.len(), imported);
}

fn exercise(picture: bool) {
    let mut doc = fresh();
    if picture {
        for i in 0..3 {
            doc.insert_picture_native(
                0,
                0,
                0,
                &[],
                IMAGE,
                5000,
                5000,
                1,
                1,
                "png",
                &format!("picture{i}"),
                Some(3000 + i * 7000),
                Some(3000),
            )
            .unwrap();
        }
    } else {
        for _ in 0..3 {
            doc.create_table_ex_native(0, 0, 0, 1, 1, true, None, None)
                .unwrap();
        }
    }
    let owned = owners(&doc, picture);
    assert_eq!(owned.len(), 3);
    for &i in &owned {
        if picture {
            doc.set_picture_properties_native(0, 0, i, r#"{"hasCaption":true}"#)
                .unwrap();
        } else {
            doc.set_table_properties_native(0, 0, i, r#"{"hasCaption":true}"#)
                .unwrap();
        }
    }
    assert_roundtrip(&doc, picture, &[1, 2, 3]);
    let cached = numbers(&doc, picture)
        .iter()
        .map(|n| n.1)
        .collect::<Vec<_>>();
    if picture {
        doc.set_picture_properties_native(0, 0, owned[1], r#"{"hasCaption":false}"#)
            .unwrap();
    } else {
        doc.set_table_properties_native(0, 0, owned[1], r#"{"hasCaption":false}"#)
            .unwrap();
    }
    assert_eq!(
        numbers(&doc, picture)
            .iter()
            .map(|n| n.1)
            .collect::<Vec<_>>(),
        [cached[0], cached[2]],
        "표시 번호를 재계산하더라도 원본 캐시를 인위적으로 덮지 않는다"
    );
    assert_roundtrip(&doc, picture, &[1, 3]);
}
#[test]
fn authored_table_caption_numbers_survive_caption_removal_and_hwp_hwpx_save() {
    exercise(false)
}
#[test]
fn authored_picture_caption_numbers_survive_caption_removal_and_hwp_hwpx_save() {
    exercise(true)
}

#[test]
fn side_caption_keeps_its_source_owned_row_in_live_and_saved_paint() {
    let mut doc = fresh();
    for _ in 0..3 {
        doc.create_table_ex_native(0, 0, 0, 1, 1, true, None, None)
            .unwrap();
    }
    let ids = owners(&doc, false);
    for &ci in &ids {
        doc.set_table_properties_native(0, 0, ci, r#"{"hasCaption":true}"#)
            .unwrap();
    }
    doc.set_table_properties_native(0, 0, ids[1], r#"{"hasCaption":false}"#)
        .unwrap();
    doc.set_table_properties_native(
        0,
        0,
        ids[2],
        r#"{"captionDirection":0,"captionVertAlign":1,"captionWidth":2400,"captionSpacing":600}"#,
    )
    .unwrap();
    // Independent Hancom2020 Print p1: third-table upper edge y=671.625pt,
    // MediaBox top841pt ->225.833333CSSpx at96dpi. Do not derive from engine layout.
    fn check(doc: &HwpDocument, kind: &str) -> serde_json::Value {
        assert_eq!(
            painted(doc),
            [1, 3],
            "source owners remain after side-caption editing"
        );
        #[cfg(feature = "native-skia")]
        {
            let bytes = doc
                .render_page_png_native_with_profile_and_export_options(
                    0,
                    rhwp::paint::RenderProfile::Print,
                    &rhwp::document_core::queries::rendering::PngExportOptions {
                        dpi: Some(96.),
                        ..Default::default()
                    },
                )
                .unwrap();
            let png = image::load_from_memory(&bytes).unwrap().to_rgb8();
            let y = 225.833333_f64;
            let columns = 159..714;
            let ink = columns
                .clone()
                .filter(|&x| {
                    ((y - 2.).ceil() as u32..=(y + 2.).floor() as u32).any(|row| {
                        let p = png.get_pixel(x, row);
                        p[0].max(p[1]).max(p[2]) <= 220
                    })
                })
                .count();
            assert!(
                ink * 10 >= columns.len() * 9,
                "{kind}: independent Print side-caption table top ±2CSSpx ink={ink}/{}",
                columns.len()
            );
        }
        let layout: serde_json::Value =
            serde_json::from_str(&doc.get_page_control_layout_native(0).unwrap()).unwrap();
        assert_eq!(
            layout["controls"].as_array().unwrap().len(),
            3,
            "{kind}: each original table remains owned once"
        );
        layout
    }
    let live = check(&doc, "live");
    for (kind, bytes) in [
        ("HWP", doc.export_hwp_native().unwrap()),
        ("HWPX", doc.export_hwpx_native().unwrap()),
    ] {
        assert_eq!(
            check(&HwpDocument::from_bytes(&bytes).unwrap(), kind),
            live,
            "same source-owned rows retain positions after save/reopen"
        );
    }
}
