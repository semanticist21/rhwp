//! 관계형: 머리말·꼬리말 범위 바꾸기(`replaceRangeInHeaderFooter`)는 본문·칸 논리 지우기와 같은 경계로
//! 떠 있는 개체를 남기거나 지우고, HWP·HWPX 저장 뒤에도 같다.
//! 주석 갱신 2026-12-16T15:00:00+09:00. 새 파일.
//! 입력은 메모리에서 공개 편집 API로 만든 머리말 문단이며 독립 Print의 실물 px 좌표나 golden을 고정하지 않는다.
//! 시각 raw 측정은 이 합성 편집 API 검사에 비해당이다.
//!
//! 기준(한/글 규칙): 글이 있는 문단의 논리 끝에서 시작한 범위는 그 끝 개체를 남기고, 거기서 끝난 범위는
//! 담는다. 개체만 든 빈 문단의 0은 개체 앞이라, 그 앞 문단 나누기만 지우면 개체가 남고 그 문단부터 고르면
//! 함께 지운다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use serde_json::Value;

fn ok(text: &str) -> Value {
    let value: Value = serde_json::from_str(text).unwrap();
    assert_eq!(value["ok"], true, "{value}");
    value
}

/// 머리말 문단을 `texts`대로 만들고 `(문단, 글자 자리)`마다 앞에 떠 있는 사각형을 둔다.
fn header(texts: &[&str], shapes: &[(usize, usize)]) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let owner = ok(&core.create_header_footer_native(0, true, 0).unwrap());
    let host = owner["paraIndex"].as_u64().unwrap() as usize;
    let hf = owner["controlIndex"].as_u64().unwrap() as usize;
    for (index, text) in texts.iter().enumerate() {
        if index > 0 {
            let previous = texts[index - 1].chars().count();
            ok(&core
                .split_paragraph_in_header_footer_native(0, true, 0, index - 1, previous, None)
                .unwrap());
        }
        if !text.is_empty() {
            ok(&core
                .insert_text_in_header_footer_native(0, true, 0, index, 0, text)
                .unwrap());
        }
    }
    for &(para, offset) in shapes {
        ok(&core
            .create_shape_control_by_path_native(
                0,
                host,
                &[(hf, 0, para)],
                offset,
                (3000, 2000),
                (10000, 0),
                false,
                "InFrontOfText",
                "rectangle",
                (false, false),
                &[],
                None,
            )
            .unwrap());
    }
    core
}

fn paragraphs(core: &DocumentCore) -> &[Paragraph] {
    core.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .find_map(|control| match control {
            Control::Header(h) => Some(h.paragraphs.as_slice()),
            _ => None,
        })
        .unwrap()
}

/// 머리말 문단마다 글 사이에 개체를 놓인 글자 자리와 저장 차례대로 끼워 읽는다.
fn snapshot(core: &DocumentCore) -> Vec<String> {
    paragraphs(core)
        .iter()
        .map(|para| {
            let positions = para.control_text_positions();
            let chars: Vec<char> = para.text.chars().collect();
            let mut out = String::new();
            for at in 0..=chars.len() {
                for (control, &position) in para.controls.iter().zip(&positions) {
                    if position == at {
                        out.push_str(match control {
                            Control::Shape(_) => "[도형~]",
                            Control::HiddenComment(_) => "[설명]",
                            _ => "[기타]",
                        });
                    }
                }
                out.extend(chars.get(at));
            }
            out
        })
        .collect()
}

fn check(
    texts: &[&str],
    shapes: &[(usize, usize)],
    (start, end): ((usize, usize), (usize, usize)),
    replacement: &str,
    expected: &[&str],
) {
    let mut core = header(texts, shapes);
    let label = format!("{texts:?} {start:?}-{end:?} {replacement:?}");
    ok(&core
        .replace_range_in_header_footer_native(
            0,
            true,
            0,
            start.0,
            start.1,
            end.0,
            end.1,
            replacement,
        )
        .unwrap());
    assert_eq!(snapshot(&core), expected, "{label} 지운 직후");
    for (format, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(snapshot(&reopened), expected, "{label} {format} 다시 열기");
    }
}

#[test]
fn header_paste_preserves_the_object_after_the_insertion_point() {
    check(
        &["머리"],
        &[(0, 2)],
        ((0, 2), (0, 2)),
        "붙인글",
        &["머리붙인글[도형~]"],
    );
    check(
        &["가나"],
        &[(0, 1)],
        ((0, 1), (0, 1)),
        "앞\n뒤",
        &["가앞", "뒤[도형~]나"],
    );
    check(
        &["가나"],
        &[(0, 1)],
        ((0, 0), (0, 1)),
        "앞\n뒤",
        &["앞", "뒤[도형~]나"],
    );
    check(
        &["가", "나머지"],
        &[(0, 1), (1, 1)],
        ((0, 1), (1, 1)),
        "붙임",
        &["가[도형~]붙임[도형~]머지"],
    );
}

#[test]
fn header_paste_extends_the_selected_field() {
    use rhwp::document_core::queries::{BookmarkHeaderFooter, BookmarkPlace};
    for paste in ["나", "나\n다"] {
        let mut core = header(&[""], &[]);
        let hf = core.document().sections[0].paragraphs[0]
            .controls
            .iter()
            .position(|c| matches!(c, Control::Header(_)))
            .unwrap();
        ok(&core
            .insert_click_here_field_at_by_path(0, 0, &[(hf, 0, 0)], 0, "안내", "", "누름틀", true)
            .unwrap());
        let place = BookmarkPlace {
            section: 0,
            para: 0,
            cell_path: vec![],
            header_footer: Some(BookmarkHeaderFooter {
                is_header: true,
                apply_to: 0,
            }),
        };
        assert!(core.set_active_field_at(&place, 0).unwrap());
        ok(&core
            .insert_text_in_header_footer_native(0, true, 0, 0, 0, "가")
            .unwrap());
        ok(&core
            .replace_range_in_header_footer_native(0, true, 0, 0, 1, 0, 1, paste)
            .unwrap());
        let check = |doc: &DocumentCore| {
            assert_eq!(paragraphs(doc)[0].text, "가나");
            let fields = doc.field_targets_native();
            assert_eq!(fields.len(), 1);
            assert_eq!(fields[0].value, "가나", "{paste:?}");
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

#[test]
fn header_paste_before_equation_keeps_the_field_with_its_control() {
    for (initial, at, paste, value) in [
        ("", 1, "붙임", "붙임"),
        ("", 1, "앞\n뒤", "앞"),
        ("다라", 2, "붙임", "다붙임라"),
    ] {
        let mut core = header(&["가나"], &[]);
        let hf = core.document().sections[0].paragraphs[0]
            .controls
            .iter()
            .position(|control| matches!(control, Control::Header(_)))
            .unwrap();
        let path = [(hf, 0, 0)];
        ok(&core
            .insert_click_here_field_at_by_path(0, 0, &path, 1, "안내", "", "누름틀", true)
            .unwrap());
        if !initial.is_empty() {
            ok(&core
                .insert_text_in_header_footer_native(0, true, 0, 0, 1, initial)
                .unwrap());
        }
        ok(&core
            .insert_equation_by_path_native(0, 0, &path, at, "x", 1000, 0)
            .unwrap());
        ok(&core
            .replace_range_in_header_footer_native(0, true, 0, 0, at, 0, at, paste)
            .unwrap());
        let check = |doc: &DocumentCore| {
            let paras = paragraphs(doc);
            let first = &paras[0];
            assert_eq!(first.field_ranges.len(), 1, "{initial:?} {paste:?}");
            let field = &first.field_ranges[0];
            let targets = doc.field_targets_native();
            assert_eq!(targets.len(), 1);
            assert_eq!(targets[0].control_index, field.control_idx);
            assert!(matches!(
                first.controls.get(field.control_idx),
                Some(Control::Field(_))
            ));
            assert_eq!(
                first
                    .text
                    .chars()
                    .skip(field.start_char_idx)
                    .take(field.end_char_idx - field.start_char_idx)
                    .collect::<String>(),
                value
            );
            let last = paras.last().unwrap();
            let eq = last
                .controls
                .iter()
                .position(|c| matches!(c, Control::Equation(_)))
                .unwrap();
            assert_eq!(
                last.control_text_positions()[eq],
                if paste.contains('\n') { 1 } else { at + 2 }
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

#[test]
fn header_paste_before_object_does_not_fill_the_field_after_it() {
    for inline in [true, false] {
        let mut core = header(&["가나"], if inline { &[] } else { &[(0, 1)] });
        let hf = core.document().sections[0].paragraphs[0]
            .controls
            .iter()
            .position(|control| matches!(control, Control::Header(_)))
            .unwrap();
        let path = [(hf, 0, 0)];
        if inline {
            core.insert_equation_by_path_native(0, 0, &path, 1, "x", 1000, 0)
                .unwrap();
        }
        core.insert_click_here_field_at_by_path(0, 0, &path, 1, "안내", "", "뒤", true)
            .unwrap();
        let field = &core.field_targets_native()[0];
        assert_eq!((field.control_index, field.start, field.end), (1, 1, 1));
        core.replace_range_in_header_footer_native(0, true, 0, 0, 1, 0, 1, "붙임")
            .unwrap();
        let check = |doc: &DocumentCore| {
            let field = &doc.field_targets_native()[0];
            assert_eq!((field.start, field.end), (3, 3));
            assert_eq!(field.value, "");
            let para = &paragraphs(doc)[0];
            assert_eq!(para.text, "가붙임나");
            assert_eq!(para.control_text_positions(), [3, 3]);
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

#[test]
fn header_paste_keeps_mark_after_shape() {
    for (text, expected) in [
        ("붙임", vec!["가붙임[도형~]나[설명]다"]),
        ("앞\n뒤", vec!["가앞", "뒤[도형~]나[설명]다"]),
    ] {
        let mut core = header(&["가나다"], &[(0, 1)]);
        let hf = core.document().sections[0].paragraphs[0]
            .controls
            .iter()
            .position(|control| matches!(control, Control::Header(_)))
            .unwrap();
        ok(&core
            .insert_hidden_comment_native(0, 0, &[(hf, 0, 0)], 2)
            .unwrap());
        assert_eq!(snapshot(&core), ["가[도형~]나[설명]다"]);
        ok(&core
            .replace_range_in_header_footer_native(0, true, 0, 0, 1, 0, 1, text)
            .unwrap());
        assert_eq!(snapshot(&core), expected);
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            assert_eq!(
                snapshot(&DocumentCore::from_bytes(&bytes).unwrap()),
                expected
            );
        }
    }
}

#[test]
fn header_cut_and_copy_have_the_same_endpoints() {
    let mut core = header(&["가", "나"], &[(0, 1)]);
    ok(&core
        .copy_selection_in_header_footer_native(0, true, 0, 0, 1, 1, 1)
        .unwrap());
    assert!(!core.clipboard_has_control_native());
    ok(&core
        .copy_selection_in_header_footer_native(0, true, 0, 0, 0, 0, 1)
        .unwrap());
    assert!(core.clipboard_has_control_native());
    let mut core = header(&["가", "", "나"], &[(1, 0)]);
    ok(&core
        .copy_selection_in_header_footer_native(0, true, 0, 1, 0, 2, 0)
        .unwrap());
    assert!(core.clipboard_has_control_native());
    ok(&core
        .copy_selection_in_header_footer_native(0, true, 0, 1, 0, 1, 0)
        .unwrap());
    assert!(!core.clipboard_has_control_native());
}

#[test]
fn header_footer_range_follows_the_body_boundary_rule() {
    // 문단 논리 끝에서 시작한 범위는 그 끝 개체를 남긴다.
    check(
        &["가나다", "라마"],
        &[(0, 3)],
        ((0, 3), (1, 1)),
        "",
        &["가나다[도형~]마"],
    );
    // 논리 끝에서 끝난 범위는 문단 끝 개체를 담는다.
    check(&["가나다"], &[(0, 3)], ((0, 1), (0, 3)), "", &["가"]);
    // 개체만 든 빈 문단 앞 문단 나누기만 지우면 개체가 남는다.
    check(
        &["가나", "", "다"],
        &[(1, 0)],
        ((0, 2), (1, 0)),
        "",
        &["가나[도형~]", "다"],
    );
    // 그 빈 문단 0부터 고르면 개체도 지운다.
    check(
        &["가나", "", "다"],
        &[(1, 0)],
        ((1, 0), (2, 0)),
        "",
        &["가나", "다"],
    );
    // 바꿀 글의 줄바꿈은 새 문단이 되고 선택 뒤 글은 마지막 줄에 붙는다.
    check(
        &["가나다라"],
        &[],
        ((0, 1), (0, 3)),
        "X\nY",
        &["가X", "Y라"],
    );
}

/// 머리말의 마지막 문단이 떠 있는 개체만 들었으면 그 0이 머리말 끝이라 개체 뒤다. 모두 선택이나 거기까지
/// 고른 범위는 개체도 지운다(마지막이 아닌 그런 문단의 0은 위처럼 개체 앞이다).
#[test]
fn a_range_to_the_header_end_takes_the_last_paragraph_object() {
    check(&["가나", ""], &[(1, 0)], ((0, 0), (1, 0)), "", &[""]);
    check(&["가나", ""], &[(1, 0)], ((0, 2), (1, 0)), "", &["가나"]);
}
