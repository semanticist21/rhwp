//! 관계형 — 본문 범위 경계(시작·끝 같은 규칙). 글이 있는 문단의 논리 끝에서 시작한 범위는 그 문단 끝에
//! 붙은 떠 있는 개체를 담지 않고, 거기서 끝나는 범위는 담는다. 논리 끝이 0인 문단(떠 있는 표·그림·
//! 글상자만 든 빈 문단)의 0은 문단 처음이기도 해서 개체 앞 경계다. 거기서 시작하면 개체를 담고, 거기서
//! 끝나면(앞 문단 끝의 문단 나누기만 고르면) 담지 않아 문단 합치기처럼 개체가 남는다.
//! 지우기(`deleteRangeLogical`)와 복사(`copySelectionLogical`, 개체만 든 문단을 캐럿으로 자르는
//! 갈래 포함) 모두 같고, HWP·HWPX 저장 후 다시 열어도 같다. 셀은 `cell_logical_range_delete`.
//! 시각 측정: 해당 없음 — 문단 글과 개체 종류·개수만 견준다.
//!
//! 경계를 글자 자리로만 바꿔 시작은 "abc" 끝 개체까지, 끝은 개체만 든 빈 문단의 개체까지 골랐다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::document::Document;

const PNG: &[u8] = include_bytes!("../../assets/logo/logo-16.png");

/// 문단마다 (글, 개체 종류: T 표 · S 도형 · E 수식 · P 그림)
type Layout = Vec<(String, String)>;

fn layout(doc: &Document) -> Layout {
    doc.sections[0]
        .paragraphs
        .iter()
        .map(|p| {
            let kinds = p
                .controls
                .iter()
                .filter_map(|c| match c {
                    Control::Table(_) => Some('T'),
                    Control::Shape(_) => Some('S'),
                    Control::Equation(_) => Some('E'),
                    Control::Picture(_) => Some('P'),
                    _ => None,
                })
                .collect();
            (p.text.clone(), kinds)
        })
        .collect()
}

fn expected(rows: &[(&str, &str)]) -> Layout {
    rows.iter()
        .map(|&(text, kinds)| (text.into(), kinds.into()))
        .collect()
}

/// 개체 종류별 개수(문서 전체).
fn count(layout: &Layout, kind: char) -> usize {
    layout
        .iter()
        .map(|(_, kinds)| kinds.chars().filter(|&k| k == kind).count())
        .sum()
}

/// 글만 든 문단들로 시작하는 빈 문서.
fn paragraphs(texts: &[&str]) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    for (index, text) in texts.iter().enumerate() {
        if index > 0 {
            let before = texts[index - 1].chars().count();
            core.split_paragraph_native(0, index - 1, before, None)
                .unwrap();
        }
        if !text.is_empty() {
            core.insert_text_native(0, index, 0, text).unwrap();
        }
    }
    core
}

/// "abc" | 떠 있는 표만 든 문단 | "" | "xyz"
fn table_between() -> DocumentCore {
    let mut core = paragraphs(&["abc", "", "xyz"]);
    core.create_table_native(0, 1, 0, 2, 2).unwrap();
    assert_eq!(
        layout(core.document()),
        expected(&[("abc", ""), ("", "T"), ("", ""), ("xyz", "")])
    );
    core
}

/// "abc" | 떠 있는 그림만 든 문단 | "xyz"
fn picture_between() -> DocumentCore {
    let mut core = paragraphs(&["abc", "", "xyz"]);
    core.insert_picture_native(0, 1, 0, &[], PNG, 1200, 1400, 16, 16, "png", "", None, None)
        .unwrap();
    assert_eq!(
        layout(core.document()),
        expected(&[("abc", ""), ("", "P"), ("xyz", "")])
    );
    core
}

/// "가" | 떠 있는 `kind`(T 표 · P 그림 · S 글상자)만 든 빈 문단 | "나"
fn float_between(kind: char) -> DocumentCore {
    let mut core = paragraphs(&["가", "", "나"]);
    match kind {
        'T' => {
            core.create_table_native(0, 1, 0, 1, 1).unwrap();
            // 표 만들기가 표 뒤에 덧붙인 빈 문단에 "나"를 합친다.
            core.merge_paragraph_native(0, 3).unwrap();
        }
        'P' => {
            core.insert_picture_native(
                0,
                1,
                0,
                &[],
                PNG,
                1200,
                1400,
                16,
                16,
                "png",
                "",
                None,
                None,
            )
            .unwrap();
        }
        _ => {
            core.create_shape_control_native(
                0,
                1,
                0,
                3000,
                3000,
                5000,
                5000,
                false,
                "Square",
                "textbox",
                false,
                false,
                &[],
            )
            .unwrap();
        }
    }
    let kinds = kind.to_string();
    assert_eq!(
        layout(core.document()),
        expected(&[("가", ""), ("", kinds.as_str()), ("나", "")]),
        "{kind}"
    );
    core
}

#[test]
fn copying_a_textless_table_at_the_end_keeps_the_section_header_only_once() {
    for (is_header, end) in [(true, 0), (false, 0), (true, 1), (false, 1)] {
        let mut core = paragraphs(if end == 0 { &[""] } else { &["앞", ""] });
        core.create_header_footer_native(0, is_header, 0).unwrap();
        core.create_table_native(0, end, 0, 1, 1).unwrap();
        core.copy_selection_native(0, 0, 0, end, 0).unwrap();
        core.paste_internal_native(0, end + 1, 0).unwrap();
        let check = |doc: &DocumentCore| {
            let list: serde_json::Value =
                serde_json::from_str(&doc.get_header_footer_list_native(0, is_header, 0).unwrap())
                    .unwrap();
            assert_eq!(list["items"].as_array().unwrap().len(), 1);
            assert_eq!(
                layout(doc.document())
                    .iter()
                    .map(|(_, kinds)| kinds.as_str())
                    .collect::<String>(),
                "TT"
            );
        };
        check(&core);
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            check(&DocumentCore::from_bytes(&bytes).unwrap());
        }
    }
}

/// 떠 있는 표만 든 첫 문단 | "xyz"
fn table_first() -> DocumentCore {
    let mut core = paragraphs(&[""]);
    core.create_table_native(0, 0, 0, 2, 2).unwrap();
    core.insert_text_native(0, 1, 0, "xyz").unwrap();
    assert_eq!(layout(core.document()), expected(&[("", "T"), ("xyz", "")]));
    core
}

/// "abc" 끝에 떠 있는 도형 | "xyz". `equation` 이면 사이에 글자처럼 취급한 수식만 든 문단을 둔다.
fn shape_at_end(equation: bool) -> DocumentCore {
    let mut core = if equation {
        let mut core = paragraphs(&["abc", "", "xyz"]);
        core.insert_equation_native(0, 1, 0, "x", 1000, 0).unwrap();
        core
    } else {
        paragraphs(&["abc", "xyz"])
    };
    core.create_shape_control_native(
        0,
        0,
        3,
        3000,
        3000,
        5000,
        5000,
        false,
        "Square",
        "rectangle",
        false,
        false,
        &[],
    )
    .unwrap();
    let first = &core.document().sections[0].paragraphs[0];
    let at = first
        .controls
        .iter()
        .zip(first.control_text_positions())
        .find_map(|(c, at)| matches!(c, Control::Shape(_)).then_some(at));
    assert_eq!(at, Some(3), "도형은 abc 끝 글자 자리에 붙는다");
    let rows: &[(&str, &str)] = if equation {
        &[("abc", "S"), ("", "E"), ("xyz", "")]
    } else {
        &[("abc", "S"), ("xyz", "")]
    };
    assert_eq!(layout(core.document()), expected(rows));
    core
}

fn reopened(core: &DocumentCore) -> [(&'static str, Layout); 2] {
    let open = |bytes: Vec<u8>| layout(DocumentCore::from_bytes(&bytes).unwrap().document());
    [
        ("HWP", open(core.export_hwp_native().unwrap())),
        ("HWPX", open(core.export_hwpx_native().unwrap())),
    ]
}

type Range = (usize, usize, usize, usize);

#[test]
fn deleting_from_a_paragraph_end_takes_trailing_objects_only_when_the_paragraph_has_no_slots() {
    // (경우, 문서, 지울 범위, 지운 뒤 문단들)
    type Case = (
        &'static str,
        fn() -> DocumentCore,
        Range,
        &'static [(&'static str, &'static str)],
    );
    let cases: [Case; 8] = [
        // 논리 끝이 0인 문단은 처음을 따라 그 개체를 담는다.
        (
            "표만 든 빈 문단 처음에서 다음 문단 앞까지",
            table_between,
            (1, 0, 2, 0),
            &[("abc", ""), ("", ""), ("xyz", "")],
        ),
        (
            "표만 든 빈 문단 처음에서 두 문단 뒤 x 까지",
            table_between,
            (1, 0, 3, 1),
            &[("abc", ""), ("yz", "")],
        ),
        (
            "그림만 든 빈 문단 처음에서 x 까지",
            picture_between,
            (1, 0, 2, 1),
            &[("abc", ""), ("yz", "")],
        ),
        ("모두 선택", table_first, (0, 0, 1, 3), &[("", "")]),
        // 글이 있는 문단의 논리 끝에서 시작하면 문단 끝 개체를 남긴다.
        (
            "abc 끝에서 다음 문단 앞까지",
            || shape_at_end(false),
            (0, 3, 1, 0),
            &[("abcxyz", "S")],
        ),
        (
            "abc 끝에서 xyz 끝까지",
            || shape_at_end(false),
            (0, 3, 1, 3),
            &[("abc", "S")],
        ),
        // 개체만 든 빈 문단의 0에서 끝나면 문단 나누기만 지워 표가 남는다.
        (
            "abc 끝에서 표만 든 문단 0까지",
            table_between,
            (0, 3, 1, 0),
            &[("abc", "T"), ("", ""), ("xyz", "")],
        ),
        // 맞선 경우: 글이 있는 문단의 논리 끝에서 끝나는 범위는 그 문단 개체를 담는다.
        (
            "abc 전체",
            || shape_at_end(false),
            (0, 0, 0, 3),
            &[("", ""), ("xyz", "")],
        ),
    ];
    for (case, fixture, (sp, so, ep, eo), rows) in cases {
        let mut core = fixture();
        core.delete_range_logical_native(0, sp, so, ep, eo).unwrap();
        let want = expected(rows);
        assert_eq!(layout(core.document()), want, "{case}");
        for (format, saved) in reopened(&core) {
            assert_eq!(saved, want, "{case}: {format} 다시 열기");
        }
    }
}

#[test]
fn copying_from_a_paragraph_end_takes_trailing_objects_only_when_the_paragraph_has_no_slots() {
    // (경우, 문서, 복사 범위, 붙일 자리, 붙인 뒤 문서 전체의 (표, 도형, 수식, 그림) 수)
    type Case = (
        &'static str,
        fn() -> DocumentCore,
        Range,
        (usize, usize),
        (usize, usize, usize, usize),
    );
    let cases: [Case; 7] = [
        // 논리 끝이 0인 문단은 처음을 따라 그 개체를 담는다.
        (
            "표만 든 빈 문단 처음에서 다음 문단 앞까지",
            table_between,
            (1, 0, 2, 0),
            (3, 3),
            (2, 0, 0, 0),
        ),
        (
            "그림만 든 빈 문단 처음에서 다음 문단 앞까지",
            picture_between,
            (1, 0, 2, 0),
            (2, 3),
            (0, 0, 0, 2),
        ),
        ("모두 선택", table_first, (0, 0, 1, 3), (1, 3), (2, 0, 0, 0)),
        // 글이 있는 문단의 논리 끝에서 시작하면 문단 끝 개체를 담지 않는다.
        (
            "abc 끝에서 다음 문단 앞까지",
            || shape_at_end(false),
            (0, 3, 1, 0),
            (1, 3),
            (0, 1, 0, 0),
        ),
        (
            "abc 끝에서 수식만 든 문단 끝까지(캐럿으로 자르는 갈래)",
            || shape_at_end(true),
            (0, 3, 1, 1),
            (2, 3),
            (0, 1, 2, 0),
        ),
        (
            "abc 끝에서 표만 든 문단 0까지",
            table_between,
            (0, 3, 1, 0),
            (3, 3),
            (1, 0, 0, 0),
        ),
        // 맞선 경우: 글이 있는 문단의 논리 끝에서 끝나는 범위는 그 문단 개체를 담는다.
        (
            "abc 전체",
            || shape_at_end(false),
            (0, 0, 0, 3),
            (1, 3),
            (0, 2, 0, 0),
        ),
    ];
    for (case, fixture, (sp, so, ep, eo), (pp, po), want) in cases {
        let mut core = fixture();
        core.copy_selection_logical_native(0, sp, so, ep, eo)
            .unwrap();
        core.paste_internal_native(0, pp, po).unwrap();
        let counts = |layout: &Layout| {
            (
                count(layout, 'T'),
                count(layout, 'S'),
                count(layout, 'E'),
                count(layout, 'P'),
            )
        };
        assert_eq!(counts(&layout(core.document())), want, "{case}");
        for (format, saved) in reopened(&core) {
            assert_eq!(counts(&saved), want, "{case}: {format} 다시 열기");
        }
    }
}

/// 개체만 든 빈 문단 앞의 문단 나누기만 고른 범위는 문단 합치기처럼 개체를 남기고 복사하지 않는다.
/// 그 문단을 통째로 고르면 개체도 지우고 복사한다.
#[test]
fn a_range_ending_at_an_objects_only_paragraph_leaves_its_object() {
    for kind in ['T', 'P', 'S'] {
        let k = kind.to_string();
        let k = k.as_str();
        // (경우, 범위, 지운 뒤 문단들, 복사해 "나" 끝에 붙인 뒤 그 개체 수)
        let cases: [(&str, Range, Layout, usize); 3] = [
            (
                "가 끝에서 다음 문단 처음까지",
                (0, 1, 1, 0),
                expected(&[("가", k), ("나", "")]),
                1,
            ),
            (
                "가 처음에서 다음 문단 처음까지",
                (0, 0, 1, 0),
                expected(&[("", k), ("나", "")]),
                1,
            ),
            (
                "가 끝에서 나 처음까지",
                (0, 1, 2, 0),
                expected(&[("가나", "")]),
                2,
            ),
        ];
        for (case, (sp, so, ep, eo), want, copies) in cases {
            let case = format!("{kind} {case}");
            let mut core = float_between(kind);
            core.delete_range_logical_native(0, sp, so, ep, eo).unwrap();
            assert_eq!(layout(core.document()), want, "{case} 지우기");
            for (format, saved) in reopened(&core) {
                assert_eq!(saved, want, "{case} 지우기: {format} 다시 열기");
            }
            let mut core = float_between(kind);
            core.copy_selection_logical_native(0, sp, so, ep, eo)
                .unwrap();
            core.paste_internal_native(0, 2, 1).unwrap();
            assert_eq!(count(&layout(core.document()), kind), copies, "{case} 복사");
            for (format, saved) in reopened(&core) {
                assert_eq!(
                    count(&saved, kind),
                    copies,
                    "{case} 복사: {format} 다시 열기"
                );
            }
        }
    }
}

/// 글자 없는 한 문단에 표를 나란히 놓고, 표 내용이 바뀌어 다시 조판한 뒤 범위를 지운다.
fn adjacent_tables(inline: &[bool]) -> DocumentCore {
    let mut core = paragraphs(&["앞", ""]);
    for (i, &as_char) in inline.iter().enumerate() {
        core.create_table_native(0, i + 1, 0, 1, 1).unwrap();
        if as_char {
            core.set_table_properties_native(0, i + 1, 0, r#"{"treatAsChar":true}"#)
                .unwrap();
        }
        core.insert_text_in_cell_native(0, i + 1, 0, 0, 0, 0, ["가", "나", "다"][i])
            .unwrap();
    }
    for _ in 1..inline.len() {
        core.merge_paragraph_native(0, 2).unwrap();
    }
    core.insert_text_native(0, 2, 0, "뒤").unwrap();
    assert_eq!(
        layout(core.document()),
        expected(&[("앞", ""), ("", &"T".repeat(inline.len())), ("뒤", "")])
    );
    core
}

#[test]
fn inserting_a_table_keeps_bookmarks_with_the_following_text() {
    let mut core = paragraphs(&["앞끝"]);
    core.add_bookmark_native(0, 0, 2, "뒤").unwrap();
    core.create_table_native(0, 0, 1, 1, 1).unwrap();
    let check = |doc: &DocumentCore| {
        let tail = doc.document().sections[0].paragraphs.last().unwrap();
        assert_eq!(tail.text, "끝");
        assert!(matches!(tail.controls.as_slice(), [Control::Bookmark(mark)] if mark.name == "뒤"));
        assert_eq!(tail.control_text_positions(), vec![1]);
    };
    check(&core);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        check(&DocumentCore::from_bytes(&bytes).unwrap());
    }
}

/// 수식만 든 문단을 통째로 오리면 그 뒤 책갈피도 범위 안이라 지우기가 걷고 복사가 담아 한 번만 남는다.
#[test]
fn ordinary_cut_moves_the_bookmark_after_an_equation_once() {
    let mut core = paragraphs(&["앞", "", "뒤"]);
    core.insert_equation_native(0, 1, 0, "x", 1000, 0).unwrap();
    core.add_bookmark_native(0, 1, 0, "표시").unwrap();
    core.copy_selection_logical_native(0, 1, 0, 1, 1).unwrap();
    core.delete_range_logical_native(0, 1, 0, 1, 1).unwrap();
    core.paste_internal_native(0, 2, 0).unwrap();
    let paras = &core.document().sections[0].paragraphs;
    assert!(paras[1].controls.is_empty());
    assert!(matches!(
        paras[2].controls.as_slice(),
        [Control::Equation(_), Control::Bookmark(_)]
    ));
}

#[test]
fn table_insertion_keeps_the_bookmark_behind_the_inline_equation() {
    let mut core = paragraphs(&["앞끝"]);
    core.insert_equation_native(0, 0, 1, "x", 1000, 0).unwrap();
    core.add_bookmark_native(0, 0, 1, "뒤").unwrap();
    core.create_table_native(0, 0, 1, 1, 1).unwrap();
    let check = |doc: &DocumentCore| {
        let tail = doc.document().sections[0].paragraphs.last().unwrap();
        assert_eq!(tail.text, "끝");
        assert!(
            matches!(tail.controls.as_slice(), [Control::Equation(_),Control::Bookmark(mark)] if mark.name == "뒤")
        );
    };
    check(&core);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        check(&DocumentCore::from_bytes(&bytes).unwrap());
    }
}

#[test]
fn copying_an_equation_only_paragraph_keeps_its_trailing_bookmark() {
    let mut core = paragraphs(&["앞", "", "뒤"]);
    core.insert_equation_native(0, 1, 0, "x", 1000, 0).unwrap();
    core.add_bookmark_native(0, 1, 0, "표시").unwrap();
    let check = |doc: &DocumentCore, index: usize| {
        let para = &doc.document().sections[0].paragraphs[index];
        assert!(
            matches!(para.controls.as_slice(), [Control::Equation(_), Control::Bookmark(mark)] if mark.name == "표시")
        );
    };
    check(&core, 1);
    let place = rhwp::document_core::queries::BookmarkPlace {
        section: 0,
        para: 1,
        cell_path: vec![],
        header_footer: None,
    };
    core.copy_selection_for_table_native(&place, 0, 1, 1)
        .unwrap();
    check(&core, 1);
    core.paste_internal_native(0, 2, 0).unwrap();
    check(&core, 2);
}

#[test]
fn copying_up_to_a_table_does_not_duplicate_the_hidden_comment_after_it() {
    let mut core = adjacent_tables(&[true]);
    core.insert_hidden_comment_native(0, 1, &[], 0).unwrap();
    core.copy_selection_logical_native(0, 0, 0, 1, 0).unwrap();
    core.paste_internal_native(0, 2, 0).unwrap();
    let comments: Vec<_> = core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .flat_map(|(i, para)| para.controls.iter().map(move |control| (i, control)))
        .filter_map(|(i, control)| matches!(control, Control::HiddenComment(_)).then_some(i))
        .collect();
    assert_eq!(comments, [1]);
}

#[test]
fn delete_adjacent_tables_without_text_uses_each_caret_slot_once() {
    for inline in [[false, false], [true, false], [false, true], [true, true]] {
        let mut core = adjacent_tables(&inline);
        core.delete_range_logical_native(0, 1, 0, 2, 0).unwrap();
        let want = expected(&[("앞", ""), ("뒤", "")]);
        assert_eq!(layout(core.document()), want, "{inline:?}");
        for (format, saved) in reopened(&core) {
            assert_eq!(saved, want, "{inline:?} {format}");
        }
    }
}

#[test]
fn delete_adjacent_tables_without_text_keeps_the_unselected_cell() {
    for (start, remaining) in [(0, "나"), (1, "가")] {
        let mut core = adjacent_tables(&[true, true]);
        core.delete_range_logical_native(0, 1, start, 1, start + 1)
            .unwrap();
        let check = |doc: &Document| {
            let [Control::Table(table)] = doc.sections[0].paragraphs[1].controls.as_slice() else {
                panic!("고르지 않은 표 하나만 남아야 한다");
            };
            assert_eq!(table.cells[0].paragraphs[0].text, remaining);
        };
        check(core.document());
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            check(DocumentCore::from_bytes(&bytes).unwrap().document());
        }
    }
}

#[test]
fn cut_adjacent_tables_without_text_includes_the_float_between_two_slots() {
    let mut core = adjacent_tables(&[true, false, true]);
    core.copy_selection_logical_native(0, 1, 1, 1, 2).unwrap();
    core.delete_range_logical_native(0, 1, 1, 1, 2).unwrap();
    let check = |doc: &Document, expected: &[&str]| {
        let texts: Vec<_> = doc.sections[0]
            .paragraphs
            .iter()
            .flat_map(|para| &para.controls)
            .filter_map(|ctrl| match ctrl {
                Control::Table(table) => Some(table.cells[0].paragraphs[0].text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(texts, expected);
    };
    check(core.document(), &["가"]);
    core.paste_internal_native(0, 2, 0).unwrap();
    let all = ["가", "나", "다"];
    check(core.document(), &all);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        check(DocumentCore::from_bytes(&bytes).unwrap().document(), &all);
    }
}
