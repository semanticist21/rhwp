//! 관계형 — 한컴 문서모델(hwpjson) 한 문단 글을 본문 논리 캐럿에 붙이면 친 글과 같은 자리에 든다.
//! 각주·글자처럼 취급한 수식·그림의 바로 앞과 바로 뒤, 그 뒤 한 글자 다음, 빈 누름틀(활성 여부 둘 다)
//! 모두 HWP·HWPX 저장 후 다시 열어도 같다.
//! 시각 측정: 해당 없음 — 본문 문단의 글·개체 순서와 글자 자리·누름틀 범위만 견준다.
//!
//! 한 문단 글 붙이기가 논리 캐럿을 글자 자리로 읽어 캐럿 앞 개체마다 한 칸씩 오른쪽에 붙였고,
//! 누름틀을 모르는 삽입으로 빈 누름틀 뒤 그림이 누름틀 시작 자리로 읽혔다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::{Control, FieldType};
use serde_json::Value;

/// 1×1 PNG (투명 픽셀 하나).
const PNG: [u8; 65] = [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60,
    0x82,
];

/// 한컴 클립보드 조각처럼 구역·단 정의를 단 한 문단 글.
const MODEL: &str = r#"{
    "ro": {
        "hp": "p0",
        "p0": {"id": 0, "ru": [{"cp": "", "ch": [
            {"cc": 2, "ci": 1936024420, "co": "s0"},
            {"cc": 2, "ci": 1668246628, "co": "c0"},
            {"t": "대체"}]}]}
    },
    "cs": {"s0": {}, "c0": {}}
}"#;

const PARA: usize = 1;

/// (글, 컨트롤 순서대로 개체 종류와 글자 자리, 누름틀 범위)
type Summary = (String, Vec<(char, usize)>, Vec<(usize, usize)>);

#[derive(Clone, Copy, Debug)]
enum Object {
    Footnote,
    Equation,
    Picture,
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

/// 본문 문단 `가나다라`.
fn blank() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_paragraph_native(0, PARA).unwrap();
    core.insert_text_native(0, PARA, 0, "가나다라").unwrap();
    core
}

fn insert_inline_picture(core: &mut DocumentCore, at: usize) {
    let picture = json(
        &core
            .insert_picture_native(
                0,
                PARA,
                at,
                &[],
                &PNG,
                1000,
                1000,
                1,
                1,
                "png",
                "그림",
                None,
                None,
            )
            .unwrap(),
    );
    core.set_picture_properties_native(
        0,
        PARA,
        picture["controlIdx"].as_u64().unwrap() as usize,
        r#"{"treatAsChar":true}"#,
    )
    .unwrap();
}

fn summary(core: &DocumentCore) -> Summary {
    let paragraph = &core.document().sections[0].paragraphs[PARA];
    let objects = paragraph
        .controls
        .iter()
        .zip(paragraph.control_text_positions())
        .filter_map(|(control, at)| {
            let kind = match control {
                Control::Footnote(_) => 'F',
                Control::Equation(_) => 'E',
                Control::Picture(_) => 'P',
                _ => return None,
            };
            Some((kind, at))
        })
        .collect();
    let fields = paragraph
        .field_ranges
        .iter()
        .filter(|r| {
            matches!(
                paragraph.controls.get(r.control_idx),
                Some(Control::Field(f)) if f.field_type == FieldType::ClickHere
            )
        })
        .map(|r| (r.start_char_idx, r.end_char_idx))
        .collect();
    (paragraph.text.clone(), objects, fields)
}

/// 붙이고 결과·반환 글자 위치를 확인한 뒤 HWP·HWPX 로 저장해 다시 연 문단도 같은지 본다.
fn paste_and_check(
    mut core: DocumentCore,
    caret: usize,
    expected: &Summary,
    end: usize,
    case: &str,
) {
    let result = json(&core.paste_hwp_json_native(0, PARA, caret, MODEL).unwrap());
    assert_eq!(result["ok"], true, "{case}: {result}");
    assert_eq!(&summary(&core), expected, "{case}");
    assert_eq!(result["charOffset"], end, "{case}: {result}");
    for (format, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(&summary(&reopened), expected, "{case}: {format} 다시 열기");
    }
}

/// `가나[개체]다라` — 개체의 논리 자리는 2, 뒤 글자는 논리 3·4다.
fn object_fixture(object: Object) -> (DocumentCore, char) {
    let mut core = blank();
    let kind = match object {
        Object::Footnote => {
            core.insert_footnote_native(0, PARA, 2).unwrap();
            'F'
        }
        Object::Equation => {
            core.insert_equation_native(0, PARA, 2, "x", 1000, 0)
                .unwrap();
            'E'
        }
        Object::Picture => {
            insert_inline_picture(&mut core, 2);
            'P'
        }
    };
    assert_eq!(summary(&core), ("가나다라".into(), vec![(kind, 2)], vec![]));
    (core, kind)
}

#[test]
fn hwpjson_paste_lands_at_logical_caret_around_inline_objects() {
    for object in [Object::Footnote, Object::Equation, Object::Picture] {
        // (논리 캐럿, 글, 개체 글자 자리, 반환 글자 위치)
        for (caret, text, at, end) in [
            (2, "가나대체다라", 4, 4), // 개체 바로 앞
            (3, "가나대체다라", 2, 4), // 개체 바로 뒤
            (4, "가나다대체라", 2, 5), // 개체 뒤 한 글자 다음
        ] {
            let (core, kind) = object_fixture(object);
            paste_and_check(
                core,
                caret,
                &(text.into(), vec![(kind, at)], vec![]),
                end,
                &format!("{object:?} caret={caret}"),
            );
        }
    }
}

/// `가나[빈 누름틀]다[글자처럼 그림]라`. `active` 면 친 글처럼 그 누름틀을 활성으로 둔다.
fn click_here_fixture(active: bool) -> DocumentCore {
    let mut core = blank();
    core.insert_click_here_field_at(0, PARA, 2, "안내", "", "본문", true)
        .unwrap();
    insert_inline_picture(&mut core, 3);
    let paragraph = &core.document().sections[0].paragraphs[PARA];
    let field = paragraph
        .controls
        .iter()
        .position(|c| matches!(c, Control::Field(_)));
    let picture = paragraph
        .controls
        .iter()
        .position(|c| matches!(c, Control::Picture(_)));
    assert!(field < picture, "그림이 누름틀 뒤에 있어야 함");
    assert_eq!(
        summary(&core),
        ("가나다라".into(), vec![('P', 3)], vec![(2, 2)])
    );
    if active {
        assert!(core.set_active_field(0, PARA, 2), "빈 누름틀을 활성으로");
    }
    core
}

#[test]
fn hwpjson_paste_at_empty_body_click_here_matches_typing() {
    for active in [false, true] {
        let mut typed = click_here_fixture(active);
        typed.insert_text_native(0, PARA, 2, "대체").unwrap();
        let expected = summary(&typed);
        assert_eq!(
            expected,
            ("가나대체다라".into(), vec![('P', 5)], vec![(2, 4)]),
            "active={active}"
        );
        // 누름틀은 논리 칸을 차지하지 않으므로 논리 캐럿 2가 곧 누름틀 자리다.
        paste_and_check(
            click_here_fixture(active),
            2,
            &expected,
            4,
            &format!("active={active}"),
        );
    }
}
