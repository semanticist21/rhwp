//! 관계형 검사. 선택한 누름틀의 글자 소유, 인라인 표 뒤 실제 삽입 위치, 머리말·꼬리말의 글줄과 표의 배치를 검증한다.
//! 2026-11-24 15:55 KST 갱신. 직전 파일 변경은 2026-11-23 16:45:02 KST의 fc4e2cf07a1439760d2cfb67c8230cb3140e2a78이다.
//! 2026-11-24 한컴 2024 Print, 96 DPI의 보정 전 2px 실루엣으로 측정했다. 줄 너비 표가 있는 머리말·꼬리말,
//! 누름틀을 뺀 머리말, 한컴에서 재저장한 머리말 및 좁은 표로 바꾼 머리말·꼬리말은 각각 1쪽이다.
//! 여섯 원본 각각의 전쪽 최저는 Native와 fresh WASM 모두 100.00%다.
//! 쪽별 시각 근거는 `mydocs/pr/assets/semanticist21-9337-9354-9377/focus-pages.tsv`에 있다.
//!
//! 본문·표 셀 입력은 활성 누름틀과 누름틀 슬롯 규칙을 따르지만, 각주·머리말 입력은 일반 삽입을 써서 같은 자리의
//! 빈 누름틀이 모두 친 글을 품고(겹친 필드로 저장된다) 활성 누름틀도 보지 않았다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use serde_json::Value;

fn blank(text: &str) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, text).unwrap();
    core
}

fn json(raw: &str) -> Value {
    serde_json::from_str(raw).unwrap()
}

/// 각주·머리말 첫 문단의 누름틀 범위: (컨트롤 번호, 시작, 끝).
fn ranges(core: &DocumentCore, para: usize, control: usize) -> Vec<(usize, usize, usize)> {
    let paragraphs = match &core.document().sections[0].paragraphs[para].controls[control] {
        Control::Footnote(note) => &note.paragraphs,
        Control::Header(header) => &header.paragraphs,
        _ => panic!("각주·머리말이 아니다"),
    };
    paragraphs[0]
        .field_ranges
        .iter()
        .map(|range| (range.control_idx, range.start_char_idx, range.end_char_idx))
        .collect()
}

/// 저장한 HWP·HWPX를 다시 열어도 같은 범위인지 본다.
fn assert_saved(core: &DocumentCore, para: usize, control: usize) {
    let expected = ranges(core, para, control);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(ranges(&reopened, para, control), expected);
    }
}

#[test]
fn footnote_typing_fills_only_the_first_same_place_empty_field() {
    let mut core = blank("각주 뒤");
    let note = json(&core.insert_footnote_native(0, 0, 2).unwrap());
    let nc = note["controlIdx"].as_u64().unwrap() as usize;
    core.insert_text_in_footnote_native(0, 0, nc, 0, 0, "주석 끝")
        .unwrap();
    for name in ["가", "나"] {
        core.insert_click_here_field_at_by_path(0, 0, &[(nc, 0, 0)], 3, "안내", "", name, true)
            .unwrap();
    }
    let [(a, _, _), (b, _, _)] = ranges(&core, 0, nc)[..] else {
        panic!("누름틀 둘이 있어야 한다");
    };
    core.insert_text_in_footnote_native(0, 0, nc, 0, 3, "값")
        .unwrap();
    assert_eq!(ranges(&core, 0, nc), vec![(a, 3, 4), (b, 4, 4)]);
    assert_saved(&core, 0, nc);
}

#[test]
fn header_typing_keeps_the_active_field_and_fills_one_empty_field() {
    let mut core = blank("본문");
    let header = json(&core.create_header_footer_native(0, true, 0).unwrap());
    let (hp, hc) = (
        header["paraIndex"].as_u64().unwrap() as usize,
        header["controlIndex"].as_u64().unwrap() as usize,
    );
    core.insert_text_in_header_footer_native(0, true, 0, 0, 0, "머리 끝")
        .unwrap();
    for name in ["다", "라"] {
        core.insert_click_here_field_at_by_path(0, hp, &[(hc, 0, 0)], 3, "안내", "", name, true)
            .unwrap();
    }
    let [(c, _, _), (d, _, _)] = ranges(&core, hp, hc)[..] else {
        panic!("누름틀 둘이 있어야 한다");
    };
    // 같은 자리의 빈 누름틀 둘 가운데 첫 것만 친 글을 품는다.
    core.insert_text_in_header_footer_native(0, true, 0, 0, 3, "값")
        .unwrap();
    assert_eq!(ranges(&core, hp, hc), vec![(c, 3, 4), (d, 4, 4)]);

    // 활성으로 둔 다의 끝에서 친 글은 그 자리의 빈 라가 아니라 다에 든다.
    assert!(core.set_active_field_by_path(0, hp, &[(hc, 0, 0)], 3));
    core.insert_text_in_header_footer_native(0, true, 0, 0, 4, "더")
        .unwrap();
    assert_eq!(ranges(&core, hp, hc), vec![(c, 3, 5), (d, 5, 5)]);
    assert_saved(&core, hp, hc);
}

#[test]
fn typing_after_a_trailing_inline_table_returns_the_actual_text_end() {
    for (header, source) in [
        (
            true,
            include_bytes!("../fixtures/issue9354/trailing-header.hwpx").as_slice(),
        ),
        (
            false,
            include_bytes!("../fixtures/issue9354/trailing-footer.hwpx").as_slice(),
        ),
    ] {
        let mut core = DocumentCore::from_bytes(source).expect("누름틀 둘과 끝 표가 있는 원본");
        let read = |doc: &DocumentCore| {
            json(
                &doc.get_header_footer_para_info_native(0, header, 0, 0)
                    .unwrap(),
            )["text"]
                .as_str()
                .unwrap()
                .to_owned()
        };
        let original = read(&core);
        let text_end = original.chars().count();
        let caret_after_table = text_end + 1;
        for typed in ["한", "😀"] {
            let inserted = json(
                &core
                    .insert_text_in_header_footer_native(0, header, 0, 0, caret_after_table, typed)
                    .unwrap(),
            );
            assert_eq!(read(&core), format!("{original}{typed}"));
            let end = inserted["charOffset"].as_u64().unwrap() as usize;
            assert_eq!(end, text_end + typed.chars().count());
            core.delete_text_in_header_footer_native(
                0,
                header,
                0,
                0,
                end - typed.chars().count(),
                typed.chars().count(),
            )
            .unwrap();
            assert_eq!(read(&core), original);
        }
    }
}

#[test]
fn header_footer_text_and_table_share_the_printed_line_layout() {
    use rhwp::renderer::render_tree::{BoundingBox, RenderNode, RenderNodeType};

    fn collect<'a>(
        node: &'a RenderNode,
        text: &mut Vec<(&'a str, BoundingBox)>,
        tables: &mut Vec<BoundingBox>,
    ) {
        match &node.node_type {
            RenderNodeType::Table(_) => {
                tables.push(node.bbox);
                return;
            }
            RenderNodeType::TextRun(run) if !run.text.is_empty() => {
                text.push((&run.text, node.bbox));
            }
            _ => {}
        }
        for child in &node.children {
            collect(child, text, tables);
        }
    }

    for (header, wraps, bytes) in [
        (
            true,
            true,
            include_bytes!("../fixtures/issue9354/trailing-header.hwpx").as_slice(),
        ),
        (
            false,
            true,
            include_bytes!("../fixtures/issue9354/trailing-footer.hwpx").as_slice(),
        ),
        (
            true,
            true,
            include_bytes!("../fixtures/issue9354/wide-no-fields.hwpx").as_slice(),
        ),
        (
            true,
            true,
            include_bytes!("../fixtures/issue9354/wide-hancom-saved.hwpx").as_slice(),
        ),
        (
            true,
            false,
            include_bytes!("../fixtures/issue9354/short-header.hwpx").as_slice(),
        ),
        (
            false,
            false,
            include_bytes!("../fixtures/issue9354/short-footer.hwpx").as_slice(),
        ),
    ] {
        let core = DocumentCore::from_bytes(bytes).unwrap();
        let page = core.build_page_render_tree(0).unwrap();
        let area = page
            .root
            .children
            .iter()
            .find(|n| {
                if header {
                    matches!(n.node_type, RenderNodeType::Header)
                } else {
                    matches!(n.node_type, RenderNodeType::Footer)
                }
            })
            .expect("표가 있는 머리말 또는 꼬리말");
        let mut text = Vec::new();
        let mut tables = Vec::new();
        collect(area, &mut text, &mut tables);
        let [table] = tables.as_slice() else {
            panic!("표 한 개")
        };
        assert_eq!(
            text.iter().map(|(value, _)| *value).collect::<String>(),
            "앞뒤"
        );
        let first = text.first().unwrap().1;
        let last = text.last().unwrap().1;
        assert!((first.y - last.y).abs() < 1.0, "두 글자는 같은 줄 소속");
        let last_right = last.x + last.width;
        if wraps {
            assert!(
                first.y + first.height <= table.y + 1.0,
                "표는 두 글자 다음 줄에 놓인다"
            );
            assert!(
                (last_right - (area.bbox.x + area.bbox.width)).abs() < first.height,
                "양쪽 정렬한 앞줄의 마지막 글자는 오른쪽 끝에 놓인다"
            );
        } else {
            assert!(
                last_right <= table.x + 1.0,
                "좁은 표는 글자 오른쪽에 놓인다"
            );
            assert!(
                first.y < table.y + table.height && table.y < first.y + first.height,
                "글자와 표가 같은 줄을 차지한다"
            );
        }
    }
}

/// 한컴 12.30은 누름틀을 넣은 뒤 끝 바깥 캐럿에서 친 글을 모두 빈 누름틀 뒤에 둔다.
/// 끝 바깥 표시가 없으면 같은 자리의 빈 누름틀이 첫 글자를 품었다.
#[test]
fn typing_at_an_exited_empty_field_end_stays_after_the_field() {
    let place = |value: Value| -> rhwp::document_core::queries::BookmarkPlace {
        serde_json::from_value(value).unwrap()
    };
    let body_range = |core: &DocumentCore| {
        let para = &core.document().sections[0].paragraphs[0];
        (
            para.text.clone(),
            para.field_ranges[0].start_char_idx,
            para.field_ranges[0].end_char_idx,
        )
    };
    let mut core = blank("앞");
    core.insert_click_here_field_at(0, 0, 1, "안내", "", "", true)
        .unwrap();
    let control = core.document().sections[0].paragraphs[0].field_ranges[0].control_idx;
    assert!(core
        .mark_field_end_outside_at(
            &place(serde_json::json!({"section": 0, "para": 0})),
            control
        )
        .unwrap());
    core.insert_text_native(0, 0, 1, "a").unwrap();
    core.insert_text_native(0, 0, 2, "b").unwrap();
    assert_eq!(body_range(&core), ("앞ab".to_string(), 1, 1));
    // 활성 누름틀 해제가 표시를 지우면 다시 빈 누름틀이 친 글을 품는다.
    core.clear_active_field();
    core.insert_text_native(0, 0, 1, "c").unwrap();
    assert_eq!(body_range(&core), ("앞cab".to_string(), 1, 2));

    let mut core = blank("");
    let table = json(&core.create_table_native(0, 0, 0, 1, 1).unwrap());
    let (pi, ci) = (
        table["paraIdx"].as_u64().unwrap() as usize,
        table["controlIdx"].as_u64().unwrap() as usize,
    );
    let path = [(ci, 0, 0)];
    core.insert_click_here_field_at_by_path(0, pi, &path, 0, "안내", "", "", true)
        .unwrap();
    let cell_para = |core: &DocumentCore| {
        let Control::Table(table) = &core.document().sections[0].paragraphs[pi].controls[ci] else {
            panic!("표가 아니다");
        };
        table.cells[0].paragraphs[0].clone()
    };
    let control = cell_para(&core).field_ranges[0].control_idx;
    assert!(core
        .mark_field_end_outside_at(
            &place(serde_json::json!({"section": 0, "para": pi, "cellPath": path})),
            control,
        )
        .unwrap());
    core.insert_text_in_cell_native(0, pi, ci, 0, 0, 0, "a")
        .unwrap();
    let cell = cell_para(&core);
    assert_eq!(
        (
            cell.text.as_str(),
            cell.field_ranges[0].start_char_idx,
            cell.field_ranges[0].end_char_idx
        ),
        ("a", 0, 0)
    );
}

/// 각주·미주·머리말·꼬리말·바탕쪽도 본문처럼 활성 누름틀은 친 글을 이어 품고, 끝 바깥에 선 누름틀은 품지 않는다.
/// 끝 바깥 표시를 보지 않아 첫 글자만 빈 누름틀에 들었고, 바탕쪽은 활성 누름틀도 보지 않았다.
#[test]
fn area_typing_follows_the_active_and_exited_click_here() {
    use rhwp::document_core::{MASTER_PAGE_APPLY_BASE, MASTER_PAGE_ROOT_PARA};
    for area in ["footnote", "endnote", "header", "footer", "master"] {
        for inside in [true, false] {
            let mut core = blank("본문");
            let note = |raw: String| (0, json(&raw)["controlIdx"].as_u64().unwrap() as usize);
            let (host, control) = match area {
                "footnote" => note(core.insert_footnote_native(0, 0, 1).unwrap()),
                "endnote" => note(core.insert_endnote_native(0, 0, 1).unwrap()),
                "master" => {
                    core.create_master_page_native(0, r#"{"applyTo":0}"#)
                        .unwrap();
                    (MASTER_PAGE_ROOT_PARA, 0)
                }
                _ => {
                    let made = json(
                        &core
                            .create_header_footer_native(0, area == "header", 0)
                            .unwrap(),
                    );
                    (
                        made["paraIndex"].as_u64().unwrap() as usize,
                        made["controlIndex"].as_u64().unwrap() as usize,
                    )
                }
            };
            let path = [(control, 0, 0)];
            let type_at = |core: &mut DocumentCore, offset: usize, text: &str| match area {
                "footnote" | "endnote" => core
                    .insert_text_in_footnote_native(0, host, control, 0, offset, text)
                    .unwrap(),
                _ => {
                    let apply = if area == "master" {
                        MASTER_PAGE_APPLY_BASE
                    } else {
                        0
                    };
                    core.insert_text_in_header_footer_native(
                        0,
                        area != "footer",
                        apply,
                        0,
                        offset,
                        text,
                    )
                    .unwrap()
                }
            };
            let range = |core: &DocumentCore| {
                let info = json(&core.get_field_info_at_by_path(0, host, &path, 1));
                (
                    info["startCharIdx"].as_u64().unwrap(),
                    info["endCharIdx"].as_u64().unwrap(),
                    info["controlIndex"].as_u64().unwrap() as usize,
                )
            };
            type_at(&mut core, 0, "앞뒤");
            core.insert_click_here_field_at_by_path(0, host, &path, 1, "안내", "", "", true)
                .unwrap();
            let field = range(&core).2;
            let place = serde_json::from_value(match area {
                "footnote" | "endnote" => {
                    serde_json::json!({"section": 0, "para": host, "cellPath": path})
                }
                _ => serde_json::json!({"section": 0, "para": 0, "headerFooter": {
                    "isHeader": area != "footer",
                    "applyTo": if area == "master" { MASTER_PAGE_APPLY_BASE } else { 0 },
                }}),
            })
            .unwrap();
            if inside {
                assert!(core.set_active_field_at(&place, field).unwrap(), "{area}");
            } else {
                assert!(
                    core.mark_field_end_outside_at(&place, field).unwrap(),
                    "{area}"
                );
            }
            // 본문처럼 캐럿이 안에 들면 안내문을 숨기고, 끝 바깥이면 보인다.
            let pages: String = (0..core.page_count())
                .map(|page| core.render_page_svg_native(page).unwrap())
                .collect();
            assert_eq!(pages.contains(">안<"), !inside, "{area} inside={inside}");
            type_at(&mut core, 1, "가");
            type_at(&mut core, 2, "나");
            let expected = if inside { (1, 3, field) } else { (1, 1, field) };
            assert_eq!(range(&core), expected, "{area} inside={inside}");
            for bytes in [
                core.export_hwp_native().unwrap(),
                core.export_hwpx_native().unwrap(),
            ] {
                let saved = DocumentCore::from_bytes(&bytes).unwrap();
                let targets = serde_json::to_value(saved.field_targets_native()).unwrap();
                assert_eq!(
                    targets[0]["value"].as_str().unwrap(),
                    if inside { "가나" } else { "" },
                    "{area} inside={inside}"
                );
            }
        }
    }
}

/// 가져온 문서는 본문과 각주·머리말의 필드 번호가 겹칠 수 있다. 활성 누름틀의 안내문만 숨긴다.
#[test]
fn active_area_field_keeps_the_guide_of_a_body_field_with_the_same_id() {
    for area in ["footnote", "endnote", "header"] {
        let mut core = blank("본문");
        core.insert_click_here_field_at(0, 0, 0, "밖", "", "", true)
            .unwrap();
        let (host, control) = if area == "header" {
            let made = json(&core.create_header_footer_native(0, true, 0).unwrap());
            (
                made["paraIndex"].as_u64().unwrap() as usize,
                made["controlIndex"].as_u64().unwrap() as usize,
            )
        } else {
            let made = if area == "footnote" {
                core.insert_footnote_native(0, 0, 1)
            } else {
                core.insert_endnote_native(0, 0, 1)
            };
            (
                0,
                json(&made.unwrap())["controlIdx"].as_u64().unwrap() as usize,
            )
        };
        let path = [(control, 0, 0)];
        core.insert_click_here_field_at_by_path(0, host, &path, 0, "속", "", "", true)
            .unwrap();
        let id = json(&core.get_field_info_at_by_path(0, host, &path, 0))["fieldId"]
            .as_u64()
            .unwrap() as u32;
        for control in &mut core.document_mut().sections[0].paragraphs[0].controls {
            if let Control::Field(field) = control {
                field.field_id = id;
            }
        }
        assert!(core.set_active_field_by_path(0, host, &path, 0), "{area}");
        let pages: String = (0..core.page_count())
            .map(|page| core.render_page_svg_native(page).unwrap())
            .collect();
        assert!(pages.contains(">밖<"), "{area}");
        assert!(!pages.contains(">속<"), "{area}");
    }
}
