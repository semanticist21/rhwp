//! 변경을 기록한 문단에 조판 부호를 넣거나 빼도 저장한 파일의 글과 기록이 그대로다. 기록이 옛 자리에 남으면 HWP에서는
//! 숨은 원문이 조판 부호를 갈라 문단의 글이 사라진다.
use rhwp::document_core::inline_control::{
    InlineControlAddress, InlineControlCaret, InlineControlOwner,
};
use rhwp::document_core::DocumentCore;
use rhwp::model::control::{Control, PageHide};
use rhwp::model::track_change;

const DATE: &str = "2026-12-24T06:15:00Z";

type Edit = fn(&mut DocumentCore);

fn texts(core: &DocumentCore) -> Vec<String> {
    (core.document().sections[0].paragraphs.iter())
        .map(|para| para.text.clone())
        .collect()
}

/// 본문에 든 조판 부호의 종류.
fn kinds(core: &DocumentCore) -> Vec<String> {
    (core.document().sections[0].paragraphs.iter())
        .flat_map(|para| &para.controls)
        .map(|control| {
            let name = format!("{control:?}");
            name[..name.find(['(', ' ']).unwrap_or(name.len())].to_string()
        })
        .collect()
}

fn find(core: &DocumentCore, wanted: fn(&Control) -> bool) -> usize {
    let para = &core.document().sections[0].paragraphs[0];
    para.controls.iter().position(wanted).unwrap()
}

fn is_equation(control: &Control) -> bool {
    matches!(control, Control::Equation(_))
}

fn number_pages(core: &mut DocumentCore) {
    core.set_page_number_position_native(0, 5, 0, true).unwrap();
}

fn put_equation(core: &mut DocumentCore) {
    let end = core.document().sections[0].paragraphs[0]
        .text
        .chars()
        .count();
    core.insert_equation_native(0, 0, end, "x", 1000, 0)
        .unwrap();
}

/// 문단 앞의 기록 앞으로 수식을 옮긴다.
fn move_equation(core: &mut DocumentCore) {
    let owner = || InlineControlOwner::Body {
        section_index: 0,
        paragraph_index: 0,
        cell_path: vec![],
    };
    let source = InlineControlAddress {
        owner: owner(),
        control_index: find(core, is_equation),
    };
    let to = InlineControlCaret {
        owner: owner(),
        char_offset: 0,
    };
    assert!(
        core.move_inline_control_native(&source, &to)
            .unwrap()
            .changed
    );
}

/// (이름, 기록하기 전에 할 일, 기록한 뒤에 할 일)
const CASES: [(&str, Edit, Edit); 14] = [
    ("그대로", |_| {}, |_| {}),
    ("쪽 번호", |_| {}, number_pages),
    ("쪽 번호 바꾸기", number_pages, number_pages),
    (
        "감추기",
        |_| {},
        |core| {
            core.set_page_hide_native(0, 0, true, false, false, false, false, false)
                .unwrap();
        },
    ),
    (
        "캐럿 자리 감추기",
        |_| {},
        |core| {
            let hide = PageHide {
                hide_header: true,
                ..Default::default()
            };
            core.set_page_hide_on_page_native(0, 0, &[], 0, hide)
                .unwrap();
        },
    ),
    (
        "숨은 설명",
        |_| {},
        |core| {
            core.insert_hidden_comment_native(0, 0, &[], 0).unwrap();
        },
    ),
    (
        "글자처럼 취급한 표",
        |_| {},
        |core| {
            core.create_table_ex_native(0, 0, 0, 1, 1, true, None, None)
                .unwrap();
        },
    ),
    ("수식 앞으로 옮기기", put_equation, move_equation),
    (
        "앞의 수식을 뒤로 옮기기",
        |core| {
            core.insert_equation_native(0, 0, 0, "x", 1000, 0).unwrap();
        },
        |core| {
            let owner = InlineControlOwner::Body {
                section_index: 0,
                paragraph_index: 0,
                cell_path: vec![],
            };
            let char_offset = texts(core)[0].chars().count() + 1;
            let source = InlineControlAddress {
                owner: owner.clone(),
                control_index: find(core, is_equation),
            };
            core.move_inline_control_native(&source, &InlineControlCaret { owner, char_offset })
                .unwrap();
        },
    ),
    (
        "그림 여러 개를 제자리에 붙이기",
        |_| {},
        |core| {
            let mut from = DocumentCore::new_empty();
            from.create_blank_document_native().unwrap();
            for offset in [9000, 19000] {
                from.create_shape_control_native(
                    0,
                    0,
                    0,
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
                .unwrap();
            }
            let shapes: Vec<_> = (from.document().sections[0].paragraphs[0].controls.iter())
                .enumerate()
                .filter(|(_, control)| matches!(control, Control::Shape(_)))
                .map(|(index, _)| (0, index))
                .collect();
            from.copy_controls_native(0, &shapes).unwrap();
            let file = DocumentCore::from_bytes(&from.export_clipboard_native().unwrap()).unwrap();
            core.import_clipboard_native(file.document()).unwrap();
            core.paste_controls_in_place_native(0, 0, 0).unwrap();
        },
    ),
    (
        "책갈피 지우기",
        |core| {
            core.add_bookmark_native(0, 0, 0, "책").unwrap();
        },
        |core| {
            let at = find(core, |control| matches!(control, Control::Bookmark(_)));
            core.delete_bookmark_native(0, 0, at).unwrap();
        },
    ),
    (
        "누름틀 지우기",
        |core| {
            core.insert_click_here_field_at(0, 0, 0, "안내", "", "이름", true)
                .unwrap();
        },
        |core| {
            core.remove_field_at(0, 0, 0).unwrap();
        },
    ),
    (
        "앞의 각주 지우기",
        |core| {
            core.insert_footnote_native(0, 0, 0).unwrap();
        },
        |core| {
            let at = find(core, |control| matches!(control, Control::Footnote(_)));
            core.delete_footnote_native(0, 0, at).unwrap();
        },
    ),
    (
        "끝의 각주 지우기",
        |core| {
            core.insert_footnote_native(0, 0, 4).unwrap();
        },
        |core| {
            let at = find(core, |control| matches!(control, Control::Footnote(_)));
            core.delete_footnote_native(0, 0, at).unwrap();
        },
    ),
];

/// (이름, 기록하기, 화면의 글)
const CHANGES: [(&str, Edit, &[&str]); 5] = [
    (
        "가운데 지우기",
        |core| record(core, 0, 1, 3, ""),
        &["가라", "마바사"],
    ),
    (
        "앞에서 지우기",
        |core| record(core, 0, 0, 2, ""),
        &["다라", "마바사"],
    ),
    (
        "다음 문단까지 지우기",
        |core| {
            record(core, 1, 0, 1, "");
            record(core, 0, 2, 4, "");
            core.record_boundary_before_merge(0, 0, &[], 2, "김", DATE)
                .unwrap();
            core.merge_paragraph_native(0, 1).unwrap();
        },
        &["가나바사"],
    ),
    (
        "가운데 넣기",
        |core| record(core, 0, 2, 2, "새글"),
        &["가나새글다라", "마바사"],
    ),
    (
        "바꾸기",
        |core| record(core, 0, 1, 3, "새"),
        &["가새라", "마바사"],
    ),
];

fn record(core: &mut DocumentCore, para: usize, from: usize, to: usize, text: &str) {
    core.record_text_edit(0, para, &[], from, to, text, "김", DATE, true)
        .unwrap();
}

fn blank(before: Edit) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "가나다라").unwrap();
    core.split_paragraph_native(0, 0, 4, None).unwrap();
    core.insert_text_native(0, 1, 0, "마바사").unwrap();
    before(&mut core);
    core
}

fn saved(core: &DocumentCore) -> [(&'static str, DocumentCore); 2] {
    [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ]
    .map(|(format, bytes)| (format, DocumentCore::from_bytes(&bytes).unwrap()))
}

#[test]
fn controls_put_in_or_taken_out_beside_a_change_keep_the_text_and_the_change() {
    let mut wrong = Vec::new();
    for (control, before, after) in CASES {
        for (change, record, shown) in CHANGES {
            let mut core = blank(before);
            record(&mut core);
            after(&mut core);
            let left = kinds(&core);
            let count = track_change::change_records(&core.document().doc_info).count();
            let files = saved(&core).into_iter().chain([("화면", core)]);
            for (format, mut core) in files {
                let case = format!("{control}, {change}, {format}");
                if texts(&core) != shown || kinds(&core) != left {
                    wrong.push(format!("{case}: {:?} {:?}", texts(&core), kinds(&core)));
                    continue;
                }
                if track_change::change_records(&core.document().doc_info).count() != count {
                    wrong.push(format!("{case}: 기록 수"));
                }
                let mut refused = None;
                for id in (1..=count as u32).rev() {
                    refused = refused.or(core.decide_text_change(id, false).err());
                }
                if refused.is_some()
                    || texts(&core) != ["가나다라", "마바사"]
                    || kinds(&core) != left
                {
                    let (texts, kinds) = (texts(&core), kinds(&core));
                    wrong.push(format!("{case} 거절: {texts:?} {kinds:?} {refused:?}"));
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// 쪽 번호는 구역의 것이라, 글 앞머리에 넣은 글을 거절해도 함께 사라지지 않는다.
#[test]
fn page_numbers_stay_when_text_put_in_at_the_front_is_rejected() {
    let mut core = blank(|_| {});
    record(&mut core, 0, 0, 0, "새글");
    number_pages(&mut core);
    let left = kinds(&core);
    for (format, mut core) in saved(&core).into_iter().chain([("화면", core)]) {
        assert_eq!(texts(&core), ["새글가나다라", "마바사"], "{format}");
        core.decide_text_change(1, false).unwrap();
        assert_eq!(texts(&core), ["가나다라", "마바사"], "{format}");
        assert_eq!(kinds(&core), left, "{format}");
    }
}

/// 기록의 자리가 조판 부호 가운데를 가리키는 문서도 HWP로 저장하면 보이는 글이 모두 남는다.
#[test]
fn a_misplaced_change_does_not_cost_the_paragraph_its_text_in_hwp() {
    for by in 1..8 {
        let mut core = blank(number_pages);
        record(&mut core, 0, 1, 3, "");
        let para = &mut core.document_mut().sections[0].paragraphs[0];
        for item in &mut para.tracking.as_mut().unwrap().items {
            item.pos -= by + 1;
        }
        let before = texts(&core);
        let [(_, core), _] = saved(&core);
        assert_eq!(texts(&core), before, "{by}");
    }
}
