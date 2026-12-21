//! 관계형. 문자열을 표로가 쓰는 블록 복사(`copy_selection_for_table_native`)를 수식이 든 각주 글에 한다.
//! 기준: 각주 글의 캐럿 자리(수식 한 칸 포함)로 준 범위를 받아 수식까지 복사하고, 본문에 붙이면 글과 수식이
//! 그 차례로 든다. 수식 앞에서 끝난 범위는 수식을 담지 않는다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::queries::BookmarkPlace;
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use serde_json::Value;

fn number(json: &str, key: &str) -> usize {
    serde_json::from_str::<Value>(json).unwrap()[key]
        .as_u64()
        .unwrap() as usize
}

/// 각주 글 "가⇥[수식]나"를 만든다. 반환: (문서, 각주 문단 주소, 번호 뒤 글이 시작하는 자리).
fn note_with_equation() -> (DocumentCore, BookmarkPlace, usize) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "본문").unwrap();
    core.split_paragraph_native(0, 0, 2, None).unwrap();
    let note = core.insert_footnote_native(0, 0, 1).unwrap();
    let (para, ctrl) = (number(&note, "paraIdx"), number(&note, "controlIdx"));
    let path = [(ctrl, 0, 0)];
    let lead = {
        let Control::Footnote(note) = &core.document().sections[0].paragraphs[para].controls[ctrl]
        else {
            panic!("각주")
        };
        note.paragraphs[0].text.chars().count()
    };
    core.insert_text_in_cell_by_path(0, para, &path, lead, "가\t나")
        .unwrap();
    core.insert_equation_by_path_native(0, para, &path, lead + 2, "a+b", 1000, 0)
        .unwrap();
    let place = BookmarkPlace {
        section: 0,
        para,
        cell_path: path.to_vec(),
        header_footer: None,
    };
    (core, place, lead)
}

/// 각주 글의 캐럿 범위를 복사해 본문 둘째 문단에 붙인 글과 수식 개수.
fn pasted(from: usize, to: usize) -> (String, usize) {
    let (mut core, place, lead) = note_with_equation();
    core.copy_selection_for_table_native(&place, lead + from, 0, lead + to)
        .unwrap();
    core.paste_internal_native(0, 1, 0).unwrap();
    let para = &core.document().sections[0].paragraphs[1];
    let equations = para
        .controls
        .iter()
        .filter(|control| matches!(control, Control::Equation(_)))
        .count();
    (para.text.clone(), equations)
}

#[test]
fn note_block_with_an_equation_is_copied_by_caret_positions() {
    // 캐럿 자리는 [가][⇥][수식][나]다. 끝 자리 4는 글자 수(3)보다 한 칸 크다.
    assert_eq!(pasted(0, 4), ("가\t나".to_string(), 1));
    // 수식 앞에서 끝나면 수식을 담지 않고, 수식 뒤에서 시작하면 뒤 글만 담는다.
    assert_eq!(pasted(0, 2), ("가\t".to_string(), 0));
    assert_eq!(pasted(3, 4), ("나".to_string(), 0));
    assert_eq!(pasted(2, 3), (String::new(), 1));
}
