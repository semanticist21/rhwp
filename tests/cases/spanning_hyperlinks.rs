//! 여러 문단을 골라 건 하이퍼링크. 한컴 12.30은 링크 하나를 만들어 첫 문단에 시작, 끝 문단에 끝 표지를 두고 문단은
//! 나뉜 채로 둔다. 사이에 든 표의 칸 글에는 링크를 걸지 않는다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::hyperlink::{HyperlinkDestination, HyperlinkInfo, HyperlinkTarget};
use rhwp::document_core::queries::BookmarkPlace;
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::shape::ShapeObject;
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

/// 여러 문단을 한 번에 지울 때 링크의 시작과 끝이 범위에 들면 링크도 사라진다(한컴 12.30 측정). 남으면 글 없는 링크가
/// 주소를 지닌 채 저장된다.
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

/// 다섯 문단에서 1번 문단 1글자부터 3번 문단 2글자까지 링크 하나를 건 글. 문단 사이는 줄바꿈 한 글자로 센다.
const SPREAD: [&str; 5] = ["처음", "가나다", "라마바", "사아자", "끝글"];
const SPREAD_LINK: ((usize, usize), (usize, usize)) = ((1, 1), (3, 2));

fn spread() -> HwpDocument {
    let mut doc = lines(&SPREAD);
    let ((para, start), end) = SPREAD_LINK;
    doc.insert_spanning_hyperlink_native(
        &HyperlinkTarget::body(0, para),
        start,
        end,
        &uri(URL),
        "",
        false,
    )
    .unwrap();
    doc
}

/// `SPREAD`의 모든 캐럿 자리.
fn spread_places() -> Vec<(usize, usize)> {
    (SPREAD.iter().enumerate())
        .flat_map(|(para, text)| (0..=text.chars().count()).map(move |at| (para, at)))
        .collect()
}

/// 범위를 지우고 남을 (문단마다 링크 글, 링크가 남는가).
fn spread_without(start: (usize, usize), end: (usize, usize)) -> (Vec<(usize, String)>, bool) {
    let (mut para, mut parts, mut left) = (0, vec![String::new()], false);
    for at in spread_places() {
        let linked = SPREAD_LINK.0 <= at && at < SPREAD_LINK.1;
        if at >= start && at < end {
            continue;
        }
        left |= linked;
        match SPREAD[at.0].chars().nth(at.1) {
            Some(ch) if linked => parts[para].push(ch),
            Some(_) => {}
            None => {
                para += 1;
                parts.push(String::new());
            }
        }
    }
    let parts = (parts.into_iter().enumerate())
        .filter(|(_, text)| !text.is_empty())
        .collect();
    (parts, left)
}

fn texts(links: Vec<(usize, HyperlinkInfo)>) -> Vec<(usize, String)> {
    (links.into_iter())
        .filter(|(_, link)| !link.text.is_empty())
        .map(|(para, link)| (para, link.text))
        .collect()
}

fn fields(core: &mut DocumentCore) -> Vec<(bool, String)> {
    (core.hyperlink_fields_native().into_iter())
        .map(|field| (field.shown, field.command))
        .collect()
}

/// 어디서 어디까지 지워도 남은 글은 그대로 링크이고 링크의 시작과 끝이 짝을 이룬다. 한컴 12.30은 범위가 링크의 시작이나
/// 끝을 넘으면 링크를 없애지만(측정), 우리는 한 문단 링크처럼 남은 글의 링크를 지킨다.
#[test]
fn deleting_any_range_keeps_the_link_on_the_remaining_text() {
    let places = spread_places();
    for &start in &places {
        for &end in places.iter().filter(|&&end| end > start) {
            let (parts, left) = spread_without(start, end);
            for way in 0..3 {
                let mut doc = spread();
                match way {
                    0 => doc.delete_range_logical_native(0, start.0, start.1, end.0, end.1),
                    1 => doc.delete_range_native(0, start.0, start.1, end.0, end.1, None),
                    _ => doc.delete_range_logical_keeping_floats_native(
                        0, start.0, start.1, end.0, end.1,
                    ),
                }
                .unwrap();
                let mut cores = vec![];
                // 저장은 느려 지우는 방법 하나에서만 본다.
                if way == 0 {
                    cores.extend(reopened(&doc));
                }
                for core in std::iter::once(&mut *doc).chain(&mut cores) {
                    let count = core.document().sections[0].paragraphs.len();
                    let links = (0..count)
                        .flat_map(|para| links(core, para).into_iter().map(move |l| (para, l)))
                        .collect();
                    assert_eq!(texts(links), parts, "{way} {start:?} {end:?}");
                    assert_eq!(loose_marks(core), 0, "{way} {start:?} {end:?}");
                    assert_eq!(fields(core).len(), usize::from(left), "{start:?} {end:?}");
                }
            }
        }
    }
}

/// 1×1 표의 칸에 `SPREAD`를 쓰고 같은 링크를 건다. 칸의 (문단, 컨트롤)을 함께 준다.
fn spread_in_cell() -> (HwpDocument, usize, usize) {
    let mut doc = lines(&["본문"]);
    let made: serde_json::Value =
        serde_json::from_str(&doc.create_table_native(0, 0, 0, 1, 1).unwrap()).unwrap();
    let para = made["paraIdx"].as_u64().unwrap() as usize;
    let control = made["controlIdx"].as_u64().unwrap() as usize;
    for (i, text) in SPREAD.iter().enumerate() {
        if i > 0 {
            let end = SPREAD[i - 1].chars().count();
            doc.split_paragraph_in_cell_native(0, para, control, 0, i - 1, end, None)
                .unwrap();
        }
        doc.insert_text_in_cell_native(0, para, control, 0, i, 0, text)
            .unwrap();
    }
    let ((first, start), end) = SPREAD_LINK;
    let cell = cell_target(para, control, first);
    doc.insert_spanning_hyperlink_native(&cell, start, end, &uri(URL), "", false)
        .unwrap();
    (doc, para, control)
}

fn cell_target(para: usize, control: usize, inner: usize) -> HyperlinkTarget {
    HyperlinkTarget {
        section: 0,
        para,
        cell_path: vec![(control, 0, inner)],
    }
}

/// 칸 문단마다 링크 글.
fn cell_links(doc: &DocumentCore, para: usize, control: usize) -> Vec<(usize, String)> {
    let Control::Table(table) = &doc.document().sections[0].paragraphs[para].controls[control]
    else {
        panic!("표가 없다");
    };
    let links = (0..table.cells[0].paragraphs.len())
        .flat_map(|inner| {
            let links = doc.hyperlinks_native(&cell_target(para, control, inner));
            links.unwrap().into_iter().map(move |link| (inner, link))
        })
        .collect();
    texts(links)
}

#[test]
fn deleting_any_range_in_a_cell_keeps_the_link_on_the_remaining_text() {
    let places = spread_places();
    let (original, para, control) = spread_in_cell();
    let bytes = original.export_hwp_native().unwrap();
    for &start in &places {
        for &end in places.iter().filter(|&&end| end > start) {
            let (parts, left) = spread_without(start, end);
            for by_path in [false, true] {
                let mut doc = DocumentCore::from_bytes(&bytes).unwrap();
                if by_path {
                    let path = [(control, 0, start.0)];
                    doc.delete_range_in_cell_logical_by_path(
                        0, para, &path, start.0, start.1, end.0, end.1,
                    )
                    .unwrap();
                } else {
                    let cell = Some((para, control, 0));
                    doc.delete_range_native(0, start.0, start.1, end.0, end.1, cell)
                        .unwrap();
                }
                let linked = cell_links(&doc, para, control);
                assert_eq!(linked, parts, "{by_path} {start:?} {end:?}");
                let shown: Vec<bool> = (fields(&mut doc).into_iter()).map(|(s, _)| s).collect();
                assert_eq!(
                    shown.len(),
                    usize::from(left),
                    "{by_path} {start:?} {end:?}"
                );
                assert_eq!(shown.contains(&true), !parts.is_empty());
            }
        }
    }
}

/// 글자처럼 놓인 개체가 든 칸 문단에서 시작하거나 끝나는 범위는 다른 길로 지운다.
#[test]
fn deleting_cell_objects_with_a_part_of_the_link_keeps_the_rest_linked() {
    for (object, start, end, left) in [
        ((0, 2), (0, 1), (2, 1), vec![(0, "마바"), (1, "사아")]),
        ((4, 0), (2, 1), (4, 1), vec![(1, "나다"), (2, "라")]),
    ] {
        let (mut doc, para, control) = spread_in_cell();
        doc.insert_equation_by_path_native(
            0,
            para,
            &[(control, 0, object.0)],
            object.1,
            "x",
            1000,
            0,
        )
        .unwrap();
        doc.delete_range_in_cell_by_path_logical_native(
            0,
            para,
            &[(control, 0, start.0)],
            start.0,
            start.1,
            end.0,
            end.1,
        )
        .unwrap();
        let expected: Vec<_> = (left.iter()).map(|&(p, t)| (p, t.to_string())).collect();
        assert_eq!(cell_links(&doc, para, control), expected, "{object:?}");
        assert_eq!(fields(&mut doc).len(), 1);
    }
}

/// 칸 문단을 통째로 들어내도 남은 글은 링크다.
#[test]
fn removing_whole_cell_paragraphs_keeps_the_link_on_the_rest() {
    for (gone, left) in [
        (3..5, vec![(1, "나다"), (2, "라마바")]),
        (0..2, vec![(0, "라마바"), (1, "사아")]),
        (2..3, vec![(1, "나다"), (2, "사아")]),
        (1..4, vec![]),
    ] {
        let (mut doc, para, control) = spread_in_cell();
        let path = [(control, 0, gone.start)];
        doc.remove_cell_paragraphs_by_path(0, para, &path, gone.start, gone.end)
            .unwrap();
        let expected: Vec<_> = (left.iter()).map(|&(p, t)| (p, t.to_string())).collect();
        assert_eq!(cell_links(&doc, para, control), expected, "{gone:?}");
        assert_eq!(fields(&mut doc).len(), usize::from(!left.is_empty()));
    }
}

/// 글자를 하나씩 지우고 문단을 합치면 링크가 글 없이 남는다. 한컴 12.30도 여러 문단 링크를 백스페이스로 모두 지우면 빈
/// 링크를 남긴다(측정).
#[test]
fn deleting_a_link_letter_by_letter_leaves_it_empty() {
    // 지우는 차례. 글자는 (문단, 자리), 합치기는 (문단, None)이다.
    let backspace = [
        (3, Some(1)),
        (3, Some(0)),
        (3, None),
        (2, Some(2)),
        (2, Some(1)),
        (2, Some(0)),
        (2, None),
        (1, Some(2)),
        (1, Some(1)),
    ];
    let delete = [
        (1, Some(1)),
        (1, Some(1)),
        (2, None),
        (1, Some(1)),
        (1, Some(1)),
        (1, Some(1)),
        (2, None),
        (1, Some(1)),
        (1, Some(1)),
    ];
    let joins_last = [
        (1, Some(1)),
        (1, Some(1)),
        (2, Some(0)),
        (2, Some(0)),
        (2, Some(0)),
        (3, Some(0)),
        (3, Some(0)),
        (2, None),
        (2, None),
    ];
    for order in [backspace, delete, joins_last] {
        let mut doc = spread();
        let (mut cell, para, control) = spread_in_cell();
        for (i, (p, at)) in order.into_iter().enumerate() {
            assert_eq!(
                (fields(&mut doc).len(), fields(&mut cell).len()),
                (1, 1),
                "{i}"
            );
            if let Some(at) = at {
                doc.delete_text_native(0, p, at, 1).unwrap();
                cell.delete_text_in_cell_native(0, para, control, 0, p, at, 1)
                    .unwrap();
            } else {
                doc.merge_paragraph_native(0, p).unwrap();
                cell.merge_paragraph_in_cell_native(0, para, control, 0, p)
                    .unwrap();
            }
        }
        assert_eq!(loose_marks(&doc), 0);
        let mut saved = reopened(&doc);
        for core in [&mut *doc, &mut *cell].into_iter().chain(&mut saved) {
            let left = fields(core);
            assert_eq!(left.len(), 1);
            assert!(!left[0].0, "글이 없는 링크");
        }
    }
}

/// 본문의 링크 문단을 바탕쪽과 묶음 안 글상자에 옮긴 HWPX와, 그것을 다시 저장한 HWP. `broken`이면 끝 문단이 없어 끝 표지도 없다.
fn links_in_hidden_places(broken: bool) -> [DocumentCore; 2] {
    let last = if broken { 3 } else { 4 };
    let list = spread().document().sections[0].paragraphs[1..last].to_vec();
    let mut doc = lines(&["본문"]);
    doc.create_master_page_native(0, r#"{"applyTo":0}"#)
        .unwrap();
    for x in [0, 20000] {
        doc.create_shape_control_native(
            0,
            0,
            0,
            14000,
            7000,
            x,
            3000,
            false,
            "InFrontOfText",
            "textbox",
            false,
            false,
            &[],
        )
        .unwrap();
    }
    let boxes: Vec<(usize, usize)> = (doc.document().sections[0].paragraphs[0].controls.iter())
        .enumerate()
        .filter(|(_, control)| matches!(control, Control::Shape(_)))
        .map(|(control, _)| (0, control))
        .collect();
    doc.group_shapes_native(0, &boxes).unwrap();
    let section = &mut doc.document_mut().sections[0];
    section.section_def.master_pages[0].paragraphs = list.clone();
    for control in &mut section.paragraphs[0].controls {
        let Control::Shape(shape) = control else {
            continue;
        };
        if let ShapeObject::Group(group) = shape.as_mut() {
            let drawing = group.children[1].drawing_mut().unwrap();
            drawing.text_box.as_mut().unwrap().paragraphs = list.clone();
        }
    }
    let [_, hwpx] = reopened(&doc);
    let [hwp, _] = reopened(&hwpx);
    [hwp, hwpx]
}

/// 바탕쪽과 묶은 글상자의 링크도 HWPX를 거쳐 HWP로 저장할 때 끝 표지를 지킨다.
#[test]
fn links_in_master_pages_and_groups_survive_hwpx_to_hwp() {
    for core in &mut links_in_hidden_places(false) {
        let shown: Vec<bool> = (fields(core).into_iter()).map(|(shown, _)| shown).collect();
        assert_eq!(shown, [true, true]);
    }
}

/// 조판 부호 지우기는 바탕쪽의 걸친 링크와 끝 표지를 잃은 링크도 푼다.
#[test]
fn erasing_links_works_on_spanning_and_broken_links_in_a_master_page() {
    let kinds = ["하이퍼링크".to_string()];
    for broken in [false, true] {
        for mut core in links_in_hidden_places(broken) {
            let master: Vec<usize> = (core.control_codes_deep_native(&kinds).iter())
                .enumerate()
                .filter(|(_, code)| code.master.is_some())
                .map(|(index, _)| index)
                .collect();
            assert_eq!(master.len(), 1);
            core.erase_control_codes_deep_native(&kinds, &master)
                .unwrap();
            let left = core.hyperlink_fields_native();
            assert!(left.iter().all(|field| field.master.is_none()));
            let masters = &core.document().sections[0].section_def.master_pages;
            assert!((masters[0].paragraphs.iter()).all(|p| p.orphan_field_ends.is_empty()));
        }
    }
}

/// 짝을 잃은 링크까지 목록에 나오고, 번호로 걷으면 저장한 파일에 주소가 남지 않는다.
#[test]
fn every_hyperlink_field_is_listed_and_removed() {
    for broken in [false, true] {
        for mut core in links_in_hidden_places(broken) {
            let listed = core.hyperlink_fields_native();
            let seen: Vec<_> = (listed.iter())
                .map(|field| (field.area, field.shown, field.locked))
                .collect();
            assert_eq!(
                seen,
                [(None, !broken, false), (Some("master"), !broken, false)]
            );
            assert!(listed
                .iter()
                .all(|field| field.command.contains("example.com")));
            assert!(core.remove_hyperlink_fields_native(&[0, 2]).is_err());
            assert_eq!(core.hyperlink_fields_native(), listed);
            core.remove_hyperlink_fields_native(&[1]).unwrap();
            assert_eq!(core.hyperlink_fields_native(), listed[..1]);
            core.remove_hyperlink_fields_native(&[0]).unwrap();
            for saved in &mut reopened(&core) {
                assert_eq!(fields(saved), []);
            }
        }
    }

    // 본문, 칸, 각주의 걸친 링크와 한 문단 링크도 고른 것만 사라지고 글은 남는다.
    let mut doc = spread();
    doc.insert_described_hyperlink_native(
        &HyperlinkTarget::body(0, 4),
        0,
        1,
        &uri("https://example.org/"),
        "",
        false,
    )
    .unwrap();
    doc.remove_hyperlink_fields_native(&[0]).unwrap();
    for core in std::iter::once(&*doc).chain(&reopened(&doc)) {
        assert_eq!(
            covered(core),
            expected(&[(4, "끝")], "https://example.org/")
        );
        assert_eq!(loose_marks(core), 0);
        let texts: Vec<_> = (core.document().sections[0].paragraphs.iter())
            .map(|p| p.text.as_str())
            .collect();
        assert_eq!(texts, SPREAD);
    }
}
