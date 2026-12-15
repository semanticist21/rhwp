//! 관계형 — 칸의 빈 누름틀 자리에 HTML 글 조각을 붙이면 친 글과 같이 누름틀이 글을 품고,
//! 그 뒤 글자처럼 취급한 그림은 붙인 글만큼 뒤로 간다. 일반 칸과 중첩 칸 모두 HWP 저장 후에도 같다.
//! 시각 측정: 해당 없음 — 칸 문단의 글·그림 글자 자리·누름틀 범위만 견준다.
//!
//! 글자 캐럿 붙이기가 누름틀을 모르는 `insert_text_at` 으로 글을 누름틀 끝 슬롯 뒤에 넣고 범위만
//! 늘려, 뒤 그림이 누름틀 시작 자리(2)로 읽혔다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::{Control, FieldType};
use rhwp::model::document::Document;
use rhwp::model::paragraph::Paragraph;
use serde_json::Value;

type Path = Vec<(usize, usize, usize)>;

/// 1×1 PNG (투명 픽셀 하나).
const PNG: [u8; 65] = [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60,
    0x82,
];

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

/// 칸 문단 `가나[누름틀]다[그림]라`를 만든다. (표 문단, 칸 경로)
fn fixture(nested: bool) -> (DocumentCore, usize, Path) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let table = json(&core.create_table_native(0, 0, 0, 1, 1).unwrap());
    let para = table["paraIdx"].as_u64().unwrap() as usize;
    let ctrl = table["controlIdx"].as_u64().unwrap() as usize;
    let mut path = vec![(ctrl, 0, 0)];
    if nested {
        let made = json(
            &core
                .create_table_in_cell_by_path_native(0, para, &path, 0, 1, 1, None, None, true)
                .unwrap(),
        );
        path = made["cellPath"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                let n = |k: &str| e[k].as_u64().unwrap() as usize;
                (n("controlIndex"), n("cellIndex"), n("cellParaIndex"))
            })
            .collect();
    }
    core.insert_text_in_cell_by_path(0, para, &path, 0, "가나다라")
        .unwrap();
    core.insert_click_here_field_at_by_path(0, para, &path, 2, "안내", "", "칸", true)
        .unwrap();
    core.insert_picture_in_cell_native(
        0, para, 3, &path, &PNG, 1000, 1000, 1, 1, "png", "그림", None, None,
    )
    .unwrap();
    let depth = path.len();
    let target = target_mut(core.document_mut(), depth);
    for control in &mut target.controls {
        if let Control::Picture(picture) = control {
            picture.common.treat_as_char = true;
        }
    }
    let target = self::target(core.document(), depth);
    let field = control_index(target, |c| matches!(c, Control::Field(_)));
    let picture = control_index(target, |c| matches!(c, Control::Picture(_)));
    assert!(field < picture, "그림이 누름틀 뒤에 있어야 함");
    assert_eq!(summary(target), ("가나다라".into(), 3, (2, 2)));
    (core, para, path)
}

fn control_index(paragraph: &Paragraph, f: impl Fn(&Control) -> bool) -> usize {
    paragraph.controls.iter().position(f).unwrap()
}

/// 컨트롤 번호 대신 표를 따라 내려가 깊이 `depth` 의 첫 칸 문단을 찾는다(저장본 번호와 무관).
fn target(doc: &Document, depth: usize) -> &Paragraph {
    let mut paragraph = doc.sections[0]
        .paragraphs
        .iter()
        .find(|p| p.controls.iter().any(|c| matches!(c, Control::Table(_))))
        .unwrap();
    for _ in 0..depth {
        let Some(Control::Table(table)) = paragraph
            .controls
            .iter()
            .find(|c| matches!(c, Control::Table(_)))
        else {
            panic!("표가 없습니다");
        };
        paragraph = &table.cells[0].paragraphs[0];
    }
    paragraph
}

fn target_mut(doc: &mut Document, depth: usize) -> &mut Paragraph {
    let mut paragraph = doc.sections[0]
        .paragraphs
        .iter_mut()
        .find(|p| p.controls.iter().any(|c| matches!(c, Control::Table(_))))
        .unwrap();
    for _ in 0..depth {
        let Some(Control::Table(table)) = paragraph
            .controls
            .iter_mut()
            .find(|c| matches!(c, Control::Table(_)))
        else {
            panic!("표가 없습니다");
        };
        paragraph = &mut table.cells[0].paragraphs[0];
    }
    paragraph
}

/// (글, 그림 글자 자리, 누름틀 범위)
fn summary(paragraph: &Paragraph) -> (String, usize, (usize, usize)) {
    let positions = paragraph.control_text_positions();
    let picture = paragraph
        .controls
        .iter()
        .zip(&positions)
        .find_map(|(c, &at)| matches!(c, Control::Picture(_)).then_some(at))
        .unwrap();
    let field = paragraph
        .field_ranges
        .iter()
        .find(|r| {
            matches!(
                paragraph.controls.get(r.control_idx),
                Some(Control::Field(f)) if f.field_type == FieldType::ClickHere
            )
        })
        .map(|r| (r.start_char_idx, r.end_char_idx))
        .unwrap();
    (paragraph.text.clone(), picture, field)
}

#[test]
fn html_paste_at_empty_click_here_matches_typing_in_plain_and_nested_cells() {
    for nested in [false, true] {
        let (mut typed, para, path) = fixture(nested);
        typed
            .insert_text_in_cell_by_path(0, para, &path, 2, "대체")
            .unwrap();
        let expected = summary(target(typed.document(), path.len()));
        assert_eq!(
            expected,
            ("가나대체다라".into(), 5, (2, 4)),
            "nested={nested}"
        );

        let (mut pasted, para, path) = fixture(nested);
        let result = json(
            &pasted
                .paste_html_in_cell_by_path_native(0, para, &path, 2, "<p>대체</p>")
                .unwrap(),
        );
        assert_eq!(result["ok"], true, "{result}");
        assert_eq!(
            summary(target(pasted.document(), path.len())),
            expected,
            "nested={nested}"
        );

        let reopened = DocumentCore::from_bytes(&pasted.export_hwp_native().unwrap()).unwrap();
        assert_eq!(
            summary(target(reopened.document(), path.len())),
            expected,
            "HWP 다시 열기 nested={nested}"
        );
    }
}
