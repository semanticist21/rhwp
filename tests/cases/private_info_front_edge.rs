//! 관계형. 보호한 글의 앞뒤 경계에 넣는 글·개체·붙인 글.
//!
//! 보호 필드가 앞 경계에 친 글을 품으면 보호를 풀 때 원래 글이 필드 전체를 덮어 새 글이 사라지고 보호
//! 문자가 남는다. 경계에 넣은 것은 모두 필드 밖에 있어야 한다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::inline_control::{
    InlineControlAddress, InlineControlCaret, InlineControlOwner,
};
use rhwp::document_core::{DocumentCore, PrivateInfoRange};
use rhwp::model::control::{Control, FieldType};
use rhwp::model::paragraph::{FieldRange, Paragraph};
use rhwp::wasm_api::HwpDocument;

const PASSWORD: &str = "secret1";
/// "연락 "(3) 뒤 전화번호 11글자.
const TEXT: &str = "연락 01012345678 끝";
const START: usize = 3;
const LEN: usize = 11;

type Path = Vec<(usize, usize, usize)>;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Area {
    Body,
    Cell,
    NestedCell,
    TextBox,
    Note,
    Header,
}

fn blank() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core
}

fn number(json: &str, key: &str) -> usize {
    let value: serde_json::Value = serde_json::from_str(json).unwrap();
    value[key].as_u64().unwrap() as usize
}

/// 영역의 문단에 `TEXT`를 넣고 그 번호를 보호한 문서와 그 문단의 주소.
fn protected(area: Area) -> (DocumentCore, usize, Path) {
    let mut core = blank();
    let (mut para, mut path) = (0, Path::new());
    match area {
        Area::Body => {}
        Area::Cell | Area::NestedCell => {
            let table = core.create_table_native(0, 0, 0, 1, 1).unwrap();
            para = number(&table, "paraIdx");
            path = vec![(number(&table, "controlIdx"), 0, 0)];
            if area == Area::NestedCell {
                let nested = core
                    .create_table_in_cell_by_path_native(0, para, &path, 0, 1, 1, None, None, false)
                    .unwrap();
                let nested: serde_json::Value = serde_json::from_str(&nested).unwrap();
                path = nested["cellPath"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|step| {
                        let at = |key: &str| step[key].as_u64().unwrap() as usize;
                        (at("controlIndex"), at("cellIndex"), at("cellParaIndex"))
                    })
                    .collect();
            }
        }
        Area::TextBox => {
            let shape = core
                .create_shape_control_native(
                    0,
                    0,
                    0,
                    20000,
                    6000,
                    0,
                    0,
                    false,
                    "InFrontOfText",
                    "textbox",
                    false,
                    false,
                    &[],
                )
                .unwrap();
            para = number(&shape, "paraIdx");
            path = vec![(number(&shape, "controlIdx"), 0, 0)];
        }
        Area::Note => {
            let note = core.insert_footnote_native(0, 0, 0).unwrap();
            para = number(&note, "paraIdx");
            path = vec![(number(&note, "controlIdx"), 0, 0)];
        }
        Area::Header => {
            core.create_header_footer_native(0, true, 0).unwrap();
        }
    }
    insert(&mut core, area, para, &path, 0, TEXT);
    protect(&mut core, &[(START, LEN)]);
    (core, para, path)
}

fn insert(
    core: &mut DocumentCore,
    area: Area,
    para: usize,
    path: &[(usize, usize, usize)],
    at: usize,
    text: &str,
) {
    match area {
        Area::Body => core.insert_text_native(0, para, at, text),
        Area::Cell | Area::NestedCell | Area::TextBox => {
            core.insert_text_in_cell_by_path(0, para, path, at, text)
        }
        Area::Note => core.insert_text_in_footnote_native(0, para, path[0].0, 0, at, text),
        Area::Header => core.insert_text_in_header_footer_native(0, true, 0, 0, at, text),
    }
    .unwrap();
}

/// 번호가 든 문단에서 `(시작, 길이)`마다 보호한다.
fn protect(core: &mut DocumentCore, spans: &[(usize, usize)]) {
    let owner = core
        .private_info_paragraphs_native()
        .into_iter()
        .find(|p| p.text.contains("0101"))
        .unwrap();
    let ranges: Vec<PrivateInfoRange> = spans
        .iter()
        .map(|(offset, length)| {
            serde_json::from_value(serde_json::json!({
                "section": owner.section, "para": owner.para, "path": owner.path,
                "offset": offset, "length": length
            }))
            .unwrap()
        })
        .collect();
    let count = core
        .protect_private_info_native(&ranges, PASSWORD, '*')
        .unwrap();
    assert_eq!(count, spans.len());
}

/// 글이 있는 문단을 줄마다 잇고, 보호한 범위를 차례로 준다.
fn read(core: &DocumentCore) -> (String, Vec<[usize; 2]>) {
    let listed = core.private_info_paragraphs_native();
    let lines: Vec<&str> = listed
        .iter()
        .map(|p| p.text.trim_end())
        .filter(|line| !line.is_empty())
        .collect();
    let spans = listed.iter().flat_map(|p| p.protected.clone()).collect();
    (lines.join("\n"), spans)
}

/// 보호한 범위가 `spans`이고, 편집한 문서와 저장해 다시 연 문서 모두 보호를 풀면 `text`가 된다.
fn assert_kept(core: &mut DocumentCore, spans: &[[usize; 2]], text: &str, case: &str) {
    assert_eq!(read(core).1, spans, "{case}");
    let saved = [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ];
    for (format, bytes) in saved {
        let mut opened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(read(&opened).1, spans, "{case} {format}");
        opened.unprotect_private_info_native(PASSWORD).unwrap();
        assert_eq!(read(&opened).0, text, "{case} {format}");
    }
    let snapshot = core.save_snapshot_native();
    core.unprotect_private_info_native(PASSWORD).unwrap();
    assert_eq!(read(core).0, text, "{case} 편집");
    core.restore_snapshot_native(snapshot).unwrap();
}

fn body(core: &DocumentCore) -> &Paragraph {
    &core.document().sections[0].paragraphs[0]
}

fn range_of(core: &DocumentCore, kind: FieldType) -> &FieldRange {
    let para = body(core);
    para.field_ranges
        .iter()
        .find(
            |r| matches!(&para.controls[r.control_idx], Control::Field(f) if f.field_type == kind),
        )
        .unwrap()
}

fn extent(core: &DocumentCore, kind: FieldType) -> (usize, usize) {
    let range = range_of(core, kind);
    (range.start_char_idx, range.end_char_idx)
}

#[test]
fn text_typed_right_before_protected_text_stays_outside_in_every_area() {
    for area in [
        Area::Body,
        Area::Cell,
        Area::NestedCell,
        Area::TextBox,
        Area::Note,
        Area::Header,
    ] {
        for batch in [false, true] {
            let case = format!("{area:?} batch={batch}");
            let (mut core, para, path) = protected(area);
            let before = core.save_snapshot_native();
            if batch {
                core.begin_batch_native().unwrap();
            }
            insert(&mut core, area, para, &path, START, "가");
            insert(&mut core, area, para, &path, START + 1, "나");
            if batch {
                core.end_batch_native().unwrap();
            }
            let typed = "연락 가나01012345678 끝";
            let moved = [[START + 2, START + 2 + LEN]];
            assert_kept(&mut core, &moved, typed, &case);
            let after = core.save_snapshot_native();
            core.restore_snapshot_native(before).unwrap();
            assert_kept(
                &mut core,
                &[[START, START + LEN]],
                TEXT,
                &format!("{case} 되돌리기"),
            );
            core.restore_snapshot_native(after).unwrap();
            assert_kept(&mut core, &moved, typed, &format!("{case} 다시 실행"));
        }
    }
}

#[test]
fn text_typed_right_after_protected_text_stays_outside() {
    for area in [Area::Body, Area::Cell, Area::Header] {
        let (mut core, para, path) = protected(area);
        insert(&mut core, area, para, &path, START + LEN, "가");
        assert_kept(
            &mut core,
            &[[START, START + LEN]],
            "연락 01012345678가 끝",
            &format!("{area:?}"),
        );
    }
}

/// 문단이 보호한 글로 시작해도 새 글은 밖에 있고 첫 글자의 모양을 잇는다.
#[test]
fn text_typed_before_a_protection_at_the_paragraph_start_keeps_its_look() {
    let mut core = blank();
    core.insert_text_native(0, 0, 0, "01012345678 끝").unwrap();
    core.apply_char_format_native(0, 0, 0, LEN, r#"{"bold":true}"#)
        .unwrap();
    protect(&mut core, &[(0, LEN)]);
    let bold = body(&core).char_shape_id_at(0);
    core.insert_text_native(0, 0, 0, "가나").unwrap();
    let shapes = [0, 1, 2, 1 + LEN].map(|at| body(&core).char_shape_id_at(at));
    assert_eq!(shapes, [bold; 4]);
    assert_ne!(body(&core).char_shape_id_at(2 + LEN), bold);
    assert_kept(
        &mut core,
        &[[2, 2 + LEN]],
        "가나01012345678 끝",
        "문단 처음",
    );
}

#[test]
fn text_pasted_right_before_protected_text_stays_outside() {
    // (이름, 붙인 줄, HTML). HTML이 없으면 문서 안에서 복사한다.
    let cases = [
        ("서식 글", "새 글", None),
        ("두 문단", "새 글\n둘째", None),
        ("HTML", "새 글", Some("<p><b>새</b> 글</p>")),
        (
            "HTML 두 문단",
            "새 글\n둘째",
            Some("<p><b>새</b> 글</p><p>둘째</p>"),
        ),
    ];
    for area in [Area::Body, Area::Cell] {
        for (name, pasted, html) in cases {
            let case = format!("{area:?} {name}");
            let (mut core, para, path) = protected(area);
            // 복사할 글은 뒤 본문 문단에 둔다.
            for text in ["새 글", "둘째"] {
                let last = core.document().sections[0].paragraphs.len() - 1;
                let end = core.document().sections[0].paragraphs[last]
                    .text
                    .chars()
                    .count();
                core.split_paragraph_native(0, last, end, None).unwrap();
                core.insert_text_native(0, last + 1, 0, text).unwrap();
            }
            let source = core.document().sections[0].paragraphs.len() - 2;
            let result = match (html, area) {
                (Some(html), Area::Body) => core.paste_html_native(0, para, START, html),
                (Some(html), _) => {
                    core.paste_html_in_cell_by_path_native(0, para, &path, START, html)
                }
                (None, _) => {
                    let (to, end) = if pasted.contains('\n') {
                        (source + 1, 2)
                    } else {
                        (source, 3)
                    };
                    core.copy_selection_native(0, source, 0, to, end).unwrap();
                    if area == Area::Body {
                        core.paste_internal_native(0, para, START)
                    } else {
                        core.paste_internal_in_cell_by_path_native(0, para, &path, START)
                    }
                }
            };
            assert!(result.unwrap().contains("\"ok\":true"), "{case}");
            let start = match pasted.split_once('\n') {
                Some((_, last)) => last.chars().count(),
                None => START + pasted.chars().count(),
            };
            assert_kept(
                &mut core,
                &[[start, start + LEN]],
                &format!("연락 {pasted}01012345678 끝\n새 글\n둘째"),
                &case,
            );
        }
    }
}

/// 보호한 글 바로 앞 글을 바꾸면 새 글은 밖에 있고, 보호한 글의 일부를 바꾸면 보호가 그대로 남는다.
#[test]
fn replacing_beside_or_inside_protected_text_keeps_the_original() {
    let replace = |at: usize, count: usize, text: &str| {
        let (mut core, ..) = protected(Area::Body);
        core.replace_text_inheriting_char_shapes_native(0, 0, at, count, text)
            .unwrap();
        core
    };
    assert_kept(
        &mut replace(1, START - 1, "새 글"),
        &[[4, 4 + LEN]],
        "연새 글01012345678 끝",
        "앞 글",
    );
    for at in [START, START + 4, START + LEN - 1] {
        assert_kept(
            &mut replace(at, 1, "#"),
            &[[START, START + LEN]],
            TEXT,
            &format!("보호한 글 {at}"),
        );
    }
}

/// 메모는 시작에 친 글을 품는다. 보호와 메모 가운데 무엇을 먼저 만들었든 같다.
#[test]
fn a_memo_over_the_protection_takes_the_text_but_the_protection_does_not() {
    for memo_first in [true, false] {
        for memo_end in [START + LEN, START + LEN + 2] {
            let case = format!("메모 먼저={memo_first} 끝={memo_end}");
            let mut core = blank();
            core.insert_text_native(0, 0, 0, TEXT).unwrap();
            for memo in [memo_first, !memo_first] {
                if memo {
                    core.insert_memo_at(0, 0, START, memo_end, "쓴이", "메모")
                        .unwrap();
                } else {
                    protect(&mut core, &[(START, LEN)]);
                }
            }
            core.insert_text_native(0, 0, START, "가").unwrap();
            assert_eq!(
                extent(&core, FieldType::Memo),
                (START, memo_end + 1),
                "{case}"
            );
            assert_kept(
                &mut core,
                &[[START + 1, START + 1 + LEN]],
                "연락 가01012345678 끝",
                &case,
            );
        }
    }
}

/// 활성 누름틀만 제 경계의 글을 품고, 보호는 어느 쪽에서도 품지 않는다.
#[test]
fn a_click_here_field_beside_the_protection_keeps_its_own_rule() {
    for active in [true, false] {
        // 보호한 글 앞에 새로 넣은 빈 누름틀.
        let (mut core, ..) = protected(Area::Body);
        core.insert_click_here_field_at(0, 0, START, "안내", "", "틀", true)
            .unwrap();
        core.clear_active_field();
        if active {
            assert!(core.set_active_field(0, 0, START));
        }
        core.insert_text_native(0, 0, START, "가").unwrap();
        core.insert_text_native(0, 0, START + 1, "나").unwrap();
        // 빈 누름틀은 활성이 아니어도 첫 글을 품는다.
        assert_eq!(
            extent(&core, FieldType::ClickHere),
            (START, START + 1 + usize::from(active)),
            "빈 누름틀 활성={active}"
        );
        assert_kept(
            &mut core,
            &[[START + 2, START + 2 + LEN]],
            "연락 가나01012345678 끝",
            &format!("빈 누름틀 활성={active}"),
        );

        // 값 전체를 보호한 누름틀.
        let mut core = blank();
        core.insert_text_native(0, 0, 0, "연락  끝").unwrap();
        core.insert_click_here_field_at(0, 0, START, "안내", "", "틀", true)
            .unwrap();
        core.set_field_value_by_name("틀", "01012345678").unwrap();
        protect(&mut core, &[(START, LEN)]);
        core.clear_active_field();
        if active {
            assert!(core.set_active_field(0, 0, START));
        }
        core.insert_text_native(0, 0, START, "가").unwrap();
        assert_eq!(
            extent(&core, FieldType::ClickHere),
            (START + usize::from(!active), START + 1 + LEN),
            "값을 보호한 누름틀 활성={active}"
        );
        assert_kept(
            &mut core,
            &[[START + 1, START + 1 + LEN]],
            "연락 가01012345678 끝",
            &format!("값을 보호한 누름틀 활성={active}"),
        );
    }
}

#[test]
fn text_between_two_adjacent_protections_belongs_to_neither() {
    let second = START + LEN;
    for together in [true, false] {
        for (at, spans) in [
            (START, [[4, 15], [15, 26]]),
            (second, [[3, 14], [15, 26]]),
            (second + LEN, [[3, 14], [14, 25]]),
        ] {
            let case = format!("함께={together} {at}");
            let mut core = blank();
            let text = "연락 0101234567801087654321 끝";
            core.insert_text_native(0, 0, 0, text).unwrap();
            if together {
                protect(&mut core, &[(START, LEN), (second, LEN)]);
            } else {
                // 뒤 번호를 먼저 보호해야 앞 번호로 문단을 찾는다.
                protect(&mut core, &[(second, LEN)]);
                protect(&mut core, &[(START, LEN)]);
            }
            core.insert_text_native(0, 0, at, "가").unwrap();
            let mut chars: Vec<char> = text.chars().collect();
            chars.insert(at, '가');
            let expected: String = chars.into_iter().collect();
            assert_kept(&mut core, &spans, &expected, &case);
        }
    }
}

/// 보호한 글 앞 경계에 넣은 컨트롤은 보호 필드 앞에 서고, 그 앞뒤에 친 글도 필드 밖에 있다.
#[test]
fn controls_inserted_right_before_protected_text_stay_outside() {
    type Add = fn(&mut DocumentCore);
    let adds: [(&str, Add, fn(&Control) -> bool); 6] = [
        (
            "각주",
            |core| {
                core.insert_footnote_native(0, 0, START).unwrap();
            },
            |c| matches!(c, Control::Footnote(_)),
        ),
        (
            "수식",
            |core| {
                core.insert_equation_native(0, 0, START, "x", 1000, 0)
                    .unwrap();
            },
            |c| matches!(c, Control::Equation(_)),
        ),
        (
            "새 번호",
            |core| {
                core.insert_new_number_native(0, 0, START, 5).unwrap();
            },
            |c| matches!(c, Control::NewNumber(_)),
        ),
        (
            "책갈피",
            |core| {
                core.add_bookmark_native(0, 0, START, "표시").unwrap();
            },
            |c| matches!(c, Control::Bookmark(_)),
        ),
        (
            "숨은 설명",
            |core| {
                core.insert_hidden_comment_native(0, 0, &[], START).unwrap();
            },
            |c| matches!(c, Control::HiddenComment(_)),
        ),
        (
            "옮긴 수식",
            |core| {
                core.insert_equation_native(0, 0, TEXT.chars().count(), "x", 1000, 0)
                    .unwrap();
                let owner = InlineControlOwner::Body {
                    section_index: 0,
                    paragraph_index: 0,
                    cell_path: vec![],
                };
                let source = InlineControlAddress {
                    owner: owner.clone(),
                    control_index: body(core)
                        .controls
                        .iter()
                        .position(|c| matches!(c, Control::Equation(_)))
                        .unwrap(),
                };
                let caret = InlineControlCaret {
                    owner,
                    char_offset: START,
                };
                let moved = core.move_inline_control_native(&source, &caret).unwrap();
                assert!(moved.changed);
            },
            |c| matches!(c, Control::Equation(_)),
        ),
    ];
    for (name, add, is_added) in adds {
        for protect_first in [true, false] {
            let case = format!("{name} 보호 먼저={protect_first}");
            let mut core = blank();
            core.insert_text_native(0, 0, 0, TEXT).unwrap();
            if protect_first {
                protect(&mut core, &[(START, LEN)]);
                add(&mut core);
            } else {
                add(&mut core);
                protect(&mut core, &[(START, LEN)]);
            }
            core.insert_text_native(0, 0, START, "가").unwrap();
            let check = |core: &DocumentCore, format: &str| {
                let range = range_of(core, FieldType::PrivateInfoSecurity);
                let added = body(core).controls.iter().position(is_added).unwrap();
                assert!(added < range.control_idx, "{case} {format}");
                let index = (body(core).field_ranges.iter())
                    .position(|r| r.control_idx == range.control_idx)
                    .unwrap();
                assert!(
                    body(core).controls_within(index).is_empty(),
                    "{case} {format}"
                );
            };
            check(&core, "편집");
            for (format, bytes) in [
                ("HWP", core.export_hwp_native().unwrap()),
                ("HWPX", core.export_hwpx_native().unwrap()),
            ] {
                check(&DocumentCore::from_bytes(&bytes).unwrap(), format);
            }
            assert_kept(
                &mut core,
                &[[START + 1, START + 1 + LEN]],
                "연락 가01012345678 끝",
                &case,
            );
        }
    }
}

/// 보호한 글 바로 앞 각주의 뒤에 선 캐럿에서 친 글.
#[test]
fn text_typed_between_a_note_and_the_protection_stays_between_them() {
    for protect_first in [true, false] {
        let case = format!("보호 먼저={protect_first}");
        let mut doc = HwpDocument::create_empty();
        doc.create_blank_document_native().unwrap();
        doc.insert_text_native(0, 0, 0, TEXT).unwrap();
        if protect_first {
            protect(&mut doc, &[(START, LEN)]);
        }
        doc.insert_footnote_native(0, 0, START).unwrap();
        if !protect_first {
            protect(&mut doc, &[(START, LEN)]);
        }
        // 논리 자리는 각주도 한 칸으로 센다.
        doc.insert_text_logical(0, 0, START as u32 + 1, "가")
            .unwrap();
        let para = body(&doc);
        let note = para
            .controls
            .iter()
            .position(|c| matches!(c, Control::Footnote(_)))
            .unwrap();
        assert_eq!(para.control_text_positions()[note], START, "{case}");
        assert_kept(
            &mut doc,
            &[[START + 1, START + 1 + LEN]],
            "연락 가01012345678 끝",
            &case,
        );
    }
}

/// 변경 내용으로 기록한 글도 보호한 글 바로 앞에서는 필드 밖에 남고, 앞 글에 기록하면 보호도 함께 밀린다.
#[test]
fn recorded_text_never_enters_the_protection() {
    let (mut core, ..) = protected(Area::Body);
    let mut record = |at: usize| {
        core.record_text_edit(
            0,
            0,
            &[],
            at,
            at,
            "가",
            "검토자",
            "2026-01-02T03:04:05Z",
            true,
        )
    };
    record(START).unwrap();
    record(1).unwrap();
    assert_kept(
        &mut core,
        &[[START + 2, START + 2 + LEN]],
        "연가락 가01012345678 끝",
        "기록",
    );
}
