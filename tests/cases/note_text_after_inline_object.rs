//! 관계형. 본문 각주·미주 문단의 글자처럼 취급한 개체 바로 뒤 캐럿에서 친 글은 그 개체 뒤에 들어간다.
//! 한/글 12.30(Mac)은 각주 글 끝에 그림·수식을 넣으면 캐럿을 그 개체 뒤에 두고, 이어 친 글은 개체 뒤에 선다.
//! 셀 경로 API `insertTextInCellByPathAt`이 표 칸 안 주석처럼 본문 주석 한 단계 경로도 받는다.

#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::wasm_api::HwpDocument;
use serde_json::Value;

fn number(json: &str, key: &str) -> usize {
    serde_json::from_str::<Value>(json).unwrap()[key]
        .as_u64()
        .unwrap() as usize
}

/// 본문 문단 0에 주석을 넣고 "주석글"을 친 뒤 그 끝에 수식을 글자처럼 넣는다. (주석 컨트롤 번호, 글 끝 자리)
fn note_with_equation(doc: &mut HwpDocument, endnote: bool) -> (usize, usize) {
    let note = if endnote {
        doc.insert_endnote_native(0, 0, 1).unwrap()
    } else {
        doc.insert_footnote_native(0, 0, 1).unwrap()
    };
    let control = number(&note, "controlIdx");
    // 새 주석 첫 문단의 번호 자리 글 뒤에 친다.
    let start = note_text(doc, control).0.chars().count();
    let typed = doc
        .insert_text_in_footnote_native(0, 0, control, 0, start, "주석글")
        .unwrap();
    let end = number(&typed, "charOffset");
    doc.insert_equation_by_path_native(0, 0, &[(control, 0, 0)], end, "a over b", 1000, 0)
        .unwrap();
    (control, end)
}

/// 주석 첫 문단의 글과 수식의 글자 자리(수식이 없으면 글 길이).
fn note_text(doc: &HwpDocument, control: usize) -> (String, usize) {
    let paragraphs = match &doc.document().sections[0].paragraphs[0].controls[control] {
        Control::Footnote(note) => &note.paragraphs,
        Control::Endnote(note) => &note.paragraphs,
        _ => panic!("주석이 아니다"),
    };
    let para = &paragraphs[0];
    let equation = para
        .controls
        .iter()
        .position(|c| matches!(c, Control::Equation(_)));
    let at = equation.map_or(para.text.chars().count(), |e| {
        para.control_text_positions()[e]
    });
    (para.text.clone(), at)
}

#[test]
fn body_note_text_after_inline_object_lands_after_it() {
    for endnote in [false, true] {
        let mut doc = HwpDocument::create_empty();
        doc.create_blank_document_native().unwrap();
        doc.insert_text_native(0, 0, 0, "본문").unwrap();
        let (control, _) = note_with_equation(&mut doc, endnote);
        let path = [(control, 0, 0)];
        // 수식은 친 글 끝에 선다. 주석 첫 문단 머리(번호 자리)는 엔진마다 다를 수 있어 그 자리를 기준으로 삼는다.
        let (text, end) = note_text(&doc, control);
        assert!(text.ends_with("주석글"), "endnote={endnote}: {text:?}");
        // 수식 뒤 캐럿: 글은 수식 뒤에 서고 수식은 제자리에 남는다.
        let after = doc
            .insert_text_in_cell_by_path_at(0, 0, &path, end, "X", true)
            .unwrap();
        assert_eq!(number(&after, "charOffset"), end + 1, "endnote={endnote}");
        assert_eq!(note_text(&doc, control).1, end, "endnote={endnote}");
        // 수식 앞 캐럿(기존 입력)은 수식을 뒤로 민다.
        doc.insert_text_in_cell_by_path_at(0, 0, &path, end, "Y", false)
            .unwrap();
        let (text, equation) = note_text(&doc, control);
        assert!(text.ends_with("주석글YX"), "endnote={endnote}: {text:?}");
        assert_eq!(equation, end + 1, "endnote={endnote}");
    }
}
