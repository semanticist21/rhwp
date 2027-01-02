//! 여러 문단을 골라 건 하이퍼링크. 한컴 12.30은 링크 하나를 만들어 첫 문단에 시작, 끝 문단에 끝 표지를 두고 문단은
//! 나뉜 채로 둔다. 사이에 든 표의 칸 글에는 링크를 걸지 않는다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::hyperlink::{HyperlinkDestination, HyperlinkInfo, HyperlinkTarget};
use rhwp::document_core::queries::BookmarkPlace;
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::paint::RenderProfile;
use rhwp::wasm_api::HwpDocument;
use rhwp::HwpError;

const URL: &str = "https://example.com/";

fn lines(texts: &[&str]) -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    for (i, text) in texts.iter().enumerate() {
        if i > 0 {
            let end = texts[i - 1].chars().count();
            doc.split_paragraph_native(0, i - 1, end, None).unwrap();
        }
        doc.insert_text_native(0, i, 0, text).unwrap();
    }
    doc
}

fn uri(uri: &str) -> HyperlinkDestination {
    HyperlinkDestination::Uri { uri: uri.into() }
}

fn links(core: &DocumentCore, para: usize) -> Vec<HyperlinkInfo> {
    core.hyperlinks_native(&HyperlinkTarget::body(0, para))
        .unwrap()
}

/// 본문 문단마다 링크가 덮은 글과 주소.
fn covered(core: &DocumentCore) -> Vec<(usize, String, String)> {
    (0..core.document().sections[0].paragraphs.len())
        .flat_map(|para| {
            links(core, para)
                .into_iter()
                .map(move |link| (para, link.text, link.uri))
        })
        .collect()
}

fn expected(parts: &[(usize, &str)], uri: &str) -> Vec<(usize, String, String)> {
    (parts.iter())
        .map(|&(para, text)| (para, text.to_string(), uri.to_string()))
        .collect()
}

fn reopened(core: &DocumentCore) -> [DocumentCore; 2] {
    [
        DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap(),
        DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap(),
    ]
}

#[test]
fn a_link_over_three_paragraphs_is_one_link_everywhere() {
    let mut doc = lines(&["가나다", "라마바", "사아자", "차카타"]);
    let id = doc
        .insert_spanning_hyperlink_native(
            &HyperlinkTarget::body(0, 0),
            1,
            (2, 2),
            &uri(URL),
            "",
            false,
        )
        .unwrap();
    let parts = expected(&[(0, "나다"), (1, "라마바"), (2, "사아")], URL);
    assert_eq!(doc.document().sections[0].paragraphs.len(), 4);
    for core in std::iter::once(&*doc).chain(&reopened(&doc)) {
        assert_eq!(covered(core), parts);
        for para in 0..3 {
            let link = &links(core, para)[0];
            assert_eq!(link.paragraphs, Some((0, 2)));
            assert_eq!(link.field_id, links(core, 0)[0].field_id);
        }
        let targets: Vec<_> = (core.hyperlink_targets_native().into_iter())
            .map(|target| target.para)
            .collect();
        assert_eq!(targets, [0, 1, 2]);
        // 쪽에서 누를 자리와 PDF 링크는 같은 조각에서 나온다.
        let areas: Vec<_> = core
            .page_hyperlinks_native(0, RenderProfile::Screen)
            .unwrap()
            .into_iter()
            .map(|area| (area.target.para, area.start, area.end, area.uri))
            .collect();
        assert_eq!(
            areas,
            [
                (0, 1, 3, URL.to_string()),
                (1, 0, 3, URL.to_string()),
                (2, 0, 2, URL.to_string())
            ]
        );
    }

    // 가운데 문단에서 고치고 끝 문단에서 푼다.
    let middle = HyperlinkTarget::body(0, 1);
    assert!(doc
        .update_described_hyperlink_native(&middle, id, &uri("https://example.org/"), None)
        .unwrap());
    let changed = expected(
        &[(0, "나다"), (1, "라마바"), (2, "사아")],
        "https://example.org/",
    );
    for core in &reopened(&doc) {
        assert_eq!(covered(core), changed);
    }
    doc.remove_hyperlink_with_format_native(&HyperlinkTarget::body(0, 2), id, true)
        .unwrap();
    for core in std::iter::once(&*doc).chain(&reopened(&doc)) {
        assert!(covered(core).is_empty());
        let texts: Vec<_> = (core.document().sections[0].paragraphs.iter())
            .map(|p| p.text.as_str())
            .collect();
        assert_eq!(texts, ["가나다", "라마바", "사아자", "차카타"]);
        assert!(core.document().sections[0]
            .paragraphs
            .iter()
            .all(|p| p.orphan_field_ends.is_empty()));
    }
}

#[test]
fn cells_between_the_linked_paragraphs_stay_out_of_the_link() {
    let mut doc = lines(&["앞글", "", "뒷글"]);
    let made: serde_json::Value =
        serde_json::from_str(&doc.create_table_native(0, 1, 0, 1, 1).unwrap()).unwrap();
    let (para, control) = (
        made["paraIdx"].as_u64().unwrap() as usize,
        made["controlIdx"].as_u64().unwrap() as usize,
    );
    doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, "칸")
        .unwrap();
    let last = (doc.document().sections[0].paragraphs.iter())
        .position(|p| p.text == "뒷글")
        .unwrap();
    doc.insert_spanning_hyperlink_native(
        &HyperlinkTarget::body(0, 0),
        0,
        (last, 2),
        &uri(URL),
        "",
        false,
    )
    .unwrap();
    for core in std::iter::once(&*doc).chain(&reopened(&doc)) {
        let found = covered(core);
        assert_eq!(found.first().unwrap().1, "앞글");
        assert_eq!(found.last().unwrap().1, "뒷글");
        assert!(core
            .hyperlink_targets_native()
            .iter()
            .all(|target| target.cell_path.is_empty()));
    }
}

#[test]
fn a_link_over_paragraphs_of_one_cell() {
    let mut doc = lines(&["본문"]);
    let made: serde_json::Value =
        serde_json::from_str(&doc.create_table_native(0, 0, 0, 1, 1).unwrap()).unwrap();
    let (para, control) = (
        made["paraIdx"].as_u64().unwrap() as usize,
        made["controlIdx"].as_u64().unwrap() as usize,
    );
    doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, "가나다라")
        .unwrap();
    doc.split_paragraph_in_cell_native(0, para, control, 0, 0, 2, None)
        .unwrap();
    let cell = |inner| HyperlinkTarget {
        section: 0,
        para,
        cell_path: vec![(control, 0, inner)],
    };
    let id = doc
        .insert_spanning_hyperlink_native(&cell(0), 1, (1, 1), &uri(URL), "", false)
        .unwrap();
    for core in std::iter::once(&*doc).chain(&reopened(&doc)) {
        for (inner, text) in [(0, "나"), (1, "다")] {
            let found = core.hyperlinks_native(&cell(inner)).unwrap();
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].text, text);
        }
    }
    doc.remove_hyperlink_native(&cell(1), id).unwrap();
    assert!(doc.hyperlinks_native(&cell(0)).unwrap().is_empty());
}

#[test]
fn a_range_that_cuts_another_link_or_is_empty_changes_nothing() {
    let mut doc = lines(&["가나다", "라마바", "사아자"]);
    doc.insert_hyperlink_native(&HyperlinkTarget::body(0, 0), 0, 2, URL)
        .unwrap();
    let before = doc.export_hwpx_native().unwrap();
    for (start, end) in [(1, (1, 2)), (3, (1, 0)), (3, (9, 0))] {
        assert!(doc
            .insert_spanning_hyperlink_native(
                &HyperlinkTarget::body(0, 0),
                start,
                end,
                &uri(URL),
                "",
                false
            )
            .is_err());
    }
    assert_eq!(doc.export_hwpx_native().unwrap(), before);
}

/// HWP5 끝 표지에는 짝의 번호가 없어, 엇갈린 두 링크는 다시 열 때 글과 주소가 바뀐다.
#[test]
fn a_link_in_one_paragraph_does_not_cut_a_longer_link() {
    let mut doc = lines(&["가나다라마바", "사아자차카"]);
    let at = HyperlinkTarget::body;
    doc.insert_spanning_hyperlink_native(&at(0, 0), 4, (1, 2), &uri(URL), "", false)
        .unwrap();
    let before = doc.export_hwpx_native().unwrap();
    for (para, start, end) in [(0, 2, 5), (0, 2, 6), (1, 1, 4), (1, 0, 4)] {
        let error = doc
            .insert_hyperlink_native(&at(0, para), start, end, URL)
            .unwrap_err();
        assert!(
            error.to_string().starts_with("다른 필드의"),
            "{para}:{start}-{end}: {error}"
        );
    }
    assert_eq!(doc.export_hwpx_native().unwrap(), before);

    // 맞닿거나 안에 드는 링크는 걸린다.
    const OTHER: &str = "https://example.org/";
    for (para, start, end) in [(0, 0, 4), (1, 2, 5), (0, 4, 6), (1, 0, 2)] {
        doc.insert_hyperlink_native(&at(0, para), start, end, OTHER)
            .unwrap();
    }
    for core in reopened(&doc) {
        assert_eq!(covered(&core), covered(&doc));
    }
}

#[test]
fn a_range_that_ends_before_it_starts_is_an_error() {
    let mut doc = lines(&["가나다", "라마바", "사아자"]);
    let before = doc.export_hwpx_native().unwrap();
    for end in [(1, 1), (0, 1)] {
        assert!(doc
            .insert_spanning_hyperlink_native(
                &HyperlinkTarget::body(0, 2),
                1,
                end,
                &uri(URL),
                "",
                false
            )
            .is_err());
    }
    assert_eq!(doc.export_hwpx_native().unwrap(), before);
}

/// 짝 없이 남은 링크 표지의 수.
fn loose_marks(core: &DocumentCore) -> usize {
    (core.document().sections.iter())
        .map(|section| {
            let ids: Vec<u32> = (section.paragraphs.iter())
                .flat_map(|p| {
                    (0..p.controls.len())
                        .filter(|&i| !p.field_ranges.iter().any(|r| r.control_idx == i))
                        .filter_map(|i| match &p.controls[i] {
                            Control::Field(field) => Some(field.field_id),
                            _ => None,
                        })
                })
                .collect();
            let ends: Vec<u32> = (section.paragraphs.iter())
                .flat_map(|p| p.orphan_field_ends.iter().map(|end| end.begin_id_ref))
                .collect();
            ids.iter().filter(|id| !ends.contains(id)).count()
                + ends.iter().filter(|id| !ids.contains(id)).count()
        })
        .sum()
}

/// 한컴 12.30: 링크를 모두 품은 범위를 복사해 붙이면 번호가 새로운 링크 하나가 온다.
#[test]
fn copying_a_whole_link_pastes_one_new_link() {
    let parts = expected(&[(0, "나다"), (1, "라마바"), (2, "사아")], URL);
    for logical in [true, false] {
        for (start, end) in [((0, 0), (2, 3)), ((0, 1), (2, 2))] {
            let mut doc = lines(&["가나다", "라마바", "사아자", "끝"]);
            let id = doc
                .insert_spanning_hyperlink_native(
                    &HyperlinkTarget::body(0, 0),
                    1,
                    (2, 2),
                    &uri(URL),
                    "",
                    false,
                )
                .unwrap();
            if logical {
                doc.copy_selection_logical_native(0, start.0, start.1, end.0, end.1)
            } else {
                doc.copy_selection_native(0, start.0, start.1, end.0, end.1)
            }
            .unwrap();
            doc.paste_internal_native(0, 3, 1).unwrap();
            let mut all = parts.clone();
            all.extend(parts.iter().map(|(p, t, u)| (p + 3, t.clone(), u.clone())));
            for core in std::iter::once(&*doc).chain(&reopened(&doc)) {
                assert_eq!(covered(core), all, "{logical} {start:?}");
                assert_eq!(loose_marks(core), 0);
            }
            let pasted = links(&doc, 3)[0].clone();
            assert_ne!(pasted.field_id, id);
            assert_eq!(pasted.paragraphs, Some((3, 5)));
        }
    }
}

#[test]
fn copying_part_of_a_link_leaves_no_loose_mark() {
    for (start, end) in [
        ((0, 0), (1, 2)),
        ((1, 1), (3, 1)),
        ((1, 0), (1, 3)),
        ((0, 2), (3, 1)),
    ] {
        let mut doc = lines(&["가나다", "라마바", "사아자", "끝"]);
        doc.insert_spanning_hyperlink_native(
            &HyperlinkTarget::body(0, 0),
            1,
            (2, 2),
            &uri(URL),
            "",
            false,
        )
        .unwrap();
        let before = covered(&doc);
        doc.copy_selection_logical_native(0, start.0, start.1, end.0, end.1)
            .unwrap();
        doc.paste_internal_native(0, 3, 1).unwrap();
        for core in std::iter::once(&*doc).chain(&reopened(&doc)) {
            assert_eq!(covered(core), before, "{start:?} {end:?}");
            assert_eq!(loose_marks(core), 0, "{start:?} {end:?}");
        }
    }
}

#[test]
fn copying_a_whole_link_between_cells() {
    for logical in [true, false] {
        let mut doc = lines(&["본문"]);
        let made: serde_json::Value =
            serde_json::from_str(&doc.create_table_native(0, 0, 0, 1, 2).unwrap()).unwrap();
        let (para, control) = (
            made["paraIdx"].as_u64().unwrap() as usize,
            made["controlIdx"].as_u64().unwrap() as usize,
        );
        doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, "가나다라")
            .unwrap();
        doc.split_paragraph_in_cell_native(0, para, control, 0, 0, 2, None)
            .unwrap();
        let cell = |cell, inner| HyperlinkTarget {
            section: 0,
            para,
            cell_path: vec![(control, cell, inner)],
        };
        doc.insert_spanning_hyperlink_native(&cell(0, 0), 1, (1, 1), &uri(URL), "", false)
            .unwrap();
        let path = [(control, 0, 0)];
        if logical {
            doc.copy_selection_in_cell_by_path_logical_native(0, para, &path, 0, 0, 1, 2)
        } else {
            doc.copy_selection_in_cell_by_path_native(0, para, &path, 0, 0, 1, 2)
        }
        .unwrap();
        doc.paste_internal_in_cell_by_path_native(0, para, &[(control, 1, 0)], 0)
            .unwrap();
        for core in std::iter::once(&*doc).chain(&reopened(&doc)) {
            for (inner, text) in [(0, "나"), (1, "다")] {
                let found = core.hyperlinks_native(&cell(1, inner)).unwrap();
                assert_eq!(found.len(), 1);
                assert_eq!(found[0].text, text);
            }
        }
    }
}

/// 표로 옮긴 글은 문단마다 다른 칸에 들어가 링크 하나가 칸을 넘을 수 없다.
#[test]
fn copying_for_a_table_gives_every_paragraph_its_own_link() {
    let mut doc = lines(&["가나다", "라마바", "사아자", "끝"]);
    doc.insert_spanning_hyperlink_native(
        &HyperlinkTarget::body(0, 0),
        1,
        (2, 2),
        &uri(URL),
        "",
        false,
    )
    .unwrap();
    let place = BookmarkPlace {
        section: 0,
        para: 0,
        cell_path: Vec::new(),
        header_footer: None,
    };
    doc.copy_selection_for_table_native(&place, 0, 2, 3)
        .unwrap();
    doc.paste_internal_native(0, 3, 1).unwrap();
    for (para, text) in [(3, "나다"), (4, "라마바"), (5, "사아")] {
        let found = links(&doc, para);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].text.as_str(), found[0].paragraphs), (text, None));
    }
    assert_eq!(loose_marks(&doc), 0);
}

/// 한컴 12.30은 시작을 앞 구역에, 끝을 뒤 구역에 둬 링크가 두 구역을 덮는다. 우리는 구역마다 여닫는다.
#[test]
fn splitting_a_section_inside_a_link_keeps_every_part_linked() {
    for (offset, first, second) in [
        (0, vec![(0, "나다")], vec![(0, "라마바"), (1, "사아")]),
        (
            1,
            vec![(0, "나다"), (1, "라")],
            vec![(0, "마바"), (1, "사아")],
        ),
        (3, vec![(0, "나다"), (1, "라마바")], vec![(0, "사아")]),
    ] {
        let mut doc = lines(&["가나다", "라마바", "사아자", "끝"]);
        doc.insert_spanning_hyperlink_native(
            &HyperlinkTarget::body(0, 0),
            1,
            (2, 2),
            &uri(URL),
            "",
            false,
        )
        .unwrap();
        doc.split_section_native(0, 1, offset).unwrap();
        for core in std::iter::once(&*doc).chain(&reopened(&doc)) {
            assert_eq!(core.document().sections.len(), 2);
            assert_eq!(loose_marks(core), 0, "{offset}");
            for (section, parts) in [&first, &second].into_iter().enumerate() {
                let found: Vec<_> = (0..core.document().sections[section].paragraphs.len())
                    .flat_map(|para| {
                        core.hyperlinks_native(&HyperlinkTarget::body(section, para))
                            .unwrap()
                            .into_iter()
                            .map(move |link| (para, link.text, link.uri))
                    })
                    .collect();
                assert_eq!(found, expected(parts, URL), "{offset} {section}");
            }
        }
    }
}

/// 개인 정보 가리기는 링크가 덮은 모든 문단에서 주소를 찾아야 한다.
#[test]
fn every_covered_paragraph_lists_its_part_of_the_link() {
    let mut doc = lines(&["가나다", "라마바", "사아자"]);
    let note: serde_json::Value =
        serde_json::from_str(&doc.insert_footnote_native(0, 2, 3).unwrap()).unwrap();
    let note = note["controlIdx"].as_u64().unwrap() as usize;
    let place = |inner| HyperlinkTarget {
        section: 0,
        para: 2,
        cell_path: vec![(note, 0, inner)],
    };
    doc.insert_text_in_footnote_native(0, 2, note, 0, 0, "차카타파")
        .unwrap();
    doc.split_paragraph_in_footnote_native(0, 2, note, 0, 2, None)
        .unwrap();
    doc.insert_spanning_hyperlink_native(&place(0), 1, (1, 1), &uri(URL), "", false)
        .unwrap();
    doc.insert_spanning_hyperlink_native(
        &HyperlinkTarget::body(0, 0),
        1,
        (1, 2),
        &uri(URL),
        "",
        false,
    )
    .unwrap();
    assert!(doc.field_targets_native().is_empty());
    for core in std::iter::once(&*doc).chain(&reopened(&doc)) {
        let parts: Vec<_> = (core.field_targets_with_link_parts_native().into_iter())
            .map(|part| {
                assert!(part.command.contains("example.com"));
                let inner = part.cell_path.first().map(|step| step.2);
                (part.para, inner, part.value, part.opener_para)
            })
            .collect();
        assert_eq!(
            parts,
            [
                (0, None, "나다".to_string(), Some(0)),
                (1, None, "라마".to_string(), Some(0)),
                (2, Some(0), "카".to_string(), Some(0)),
                (2, Some(1), "타".to_string(), Some(0)),
            ]
        );
    }
}

/// 걸친 문단의 차례를 바꾸면 링크의 범위를 지킬 수 없다. 사용자가 고칠 수 있는 거절이라 앱이 까닭을 보인다.
#[test]
fn sorting_across_a_link_is_refused() {
    let mut doc = lines(&["다", "나", "가"]);
    doc.insert_spanning_hyperlink_native(
        &HyperlinkTarget::body(0, 0),
        0,
        (1, 1),
        &uri(URL),
        "",
        false,
    )
    .unwrap();
    let before = doc.export_hwpx_native().unwrap();
    let error = doc
        .reorder_paragraphs_by_path_native(0, 0, &[], 0, &[2, 1, 0])
        .unwrap_err();
    assert!(matches!(error, HwpError::Refusal(_)), "{error:?}");
    assert_eq!(doc.export_hwpx_native().unwrap(), before);
}

/// 한 문단 링크처럼, 링크 글을 모두 지우면 링크도 사라진다. 남으면 글 없는 링크가 주소를 지닌 채 저장된다.
#[test]
fn deleting_all_text_of_a_link_removes_it() {
    for (start, end, left) in [
        ((0, 0), (2, 3), vec![]),
        ((0, 1), (2, 2), vec![]),
        ((0, 2), (2, 2), vec![(0, "나")]),
        ((0, 1), (2, 1), vec![(0, "아")]),
    ] {
        for logical in [true, false] {
            let mut doc = lines(&["가나다", "라마바", "사아자", "끝"]);
            doc.insert_spanning_hyperlink_native(
                &HyperlinkTarget::body(0, 0),
                1,
                (2, 2),
                &uri(URL),
                "",
                false,
            )
            .unwrap();
            if logical {
                doc.delete_range_logical_native(0, start.0, start.1, end.0, end.1)
                    .unwrap();
            } else {
                doc.delete_range_native(0, start.0, start.1, end.0, end.1, None)
                    .unwrap();
            }
            for core in std::iter::once(&*doc).chain(&reopened(&doc)) {
                assert_eq!(covered(core), expected(&left, URL), "{start:?} {end:?}");
                assert_eq!(loose_marks(core), 0);
                let fields = (core.document().sections[0].paragraphs.iter())
                    .flat_map(|p| &p.controls)
                    .filter(|control| matches!(control, Control::Field(_)))
                    .count();
                assert_eq!(fields, left.len(), "{start:?} {end:?}");
            }
        }
    }

    let mut doc = lines(&["본문"]);
    let made: serde_json::Value =
        serde_json::from_str(&doc.create_table_native(0, 0, 0, 1, 1).unwrap()).unwrap();
    let (para, control) = (
        made["paraIdx"].as_u64().unwrap() as usize,
        made["controlIdx"].as_u64().unwrap() as usize,
    );
    doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, "가나다라")
        .unwrap();
    doc.split_paragraph_in_cell_native(0, para, control, 0, 0, 2, None)
        .unwrap();
    let cell = HyperlinkTarget {
        section: 0,
        para,
        cell_path: vec![(control, 0, 0)],
    };
    doc.insert_spanning_hyperlink_native(&cell, 1, (1, 1), &uri(URL), "", false)
        .unwrap();
    doc.delete_range_native(0, 0, 0, 1, 2, Some((para, control, 0)))
        .unwrap();
    assert!(doc.hyperlinks_native(&cell).unwrap().is_empty());
}
