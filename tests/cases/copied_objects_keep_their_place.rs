//! 문단 가운데부터 복사한 글에서 개체와 표시는 원래 글자 사이에 그대로 놓인다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::hyperlink::HyperlinkTarget;
use rhwp::document_core::queries::BookmarkPlace;
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

fn blank(lines: &[&str]) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    for (index, line) in lines.iter().enumerate() {
        if index > 0 {
            let end = lines[index - 1].chars().count();
            core.split_paragraph_native(0, index - 1, end, None)
                .unwrap();
        }
        core.insert_text_native(0, index, 0, line).unwrap();
    }
    core
}

fn body() -> BookmarkPlace {
    BookmarkPlace {
        section: 0,
        para: 0,
        cell_path: Vec::new(),
        header_footer: None,
    }
}

/// 글과 개체가 놓인 차례
fn sequence(core: &DocumentCore, para: usize) -> String {
    let para = &core.document().sections[0].paragraphs[para];
    let chars: Vec<char> = para.text.chars().collect();
    let positions = para.control_text_positions();
    let mut out = String::new();
    for at in 0..=chars.len() {
        for (control, &position) in para.controls.iter().zip(&positions) {
            if position.min(chars.len()) == at {
                out += match control {
                    Control::IndexMark(_) => "<찾>",
                    Control::Header(_) => "<머>",
                    Control::Footer(_) => "<꼬>",
                    Control::Table(_) => "<표>",
                    Control::Footnote(_) => "<각>",
                    Control::Equation(_) => "<식>",
                    Control::Shape(_) => "<도>",
                    Control::NewNumber(_) => "<새>",
                    _ => "",
                };
            }
        }
        out.extend(chars.get(at));
    }
    out
}

fn reopened(core: &DocumentCore) -> [(&'static str, DocumentCore); 2] {
    [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ]
    .map(|(name, bytes)| (name, DocumentCore::from_bytes(&bytes).unwrap()))
}

/// 첫 문단의 `start`부터 `end`까지 복사해 같은 문서의 둘째 문단 `앞뒤`와 다른 문서의 `앞뒤` 가운데에 붙인다.
fn copy_and_check(mut core: DocumentCore, start: usize, end: usize, source: &str, want: &str) {
    assert_eq!(sequence(&core, 0), source);
    core.copy_selection_native(0, 0, start, 0, end).unwrap();
    let fragment = DocumentCore::from_bytes(&core.export_clipboard_native().unwrap()).unwrap();
    let mut other = blank(&["앞뒤"]);
    other.import_clipboard_native(fragment.document()).unwrap();
    other.paste_internal_native(0, 0, 1).unwrap();
    core.paste_internal_native(0, 1, 1).unwrap();
    // 같은 문서에는 똑같은 꼬리말이 이미 있다.
    let own = want.replace("<꼬>", "");
    for (doc, para, want, name) in [
        (&core, 1, own.as_str(), "같은 문서"),
        (&other, 0, want, "다른 문서"),
    ] {
        let want = format!("앞{want}뒤");
        assert_eq!(sequence(doc, para), want, "{source}, {name}, 화면");
        for (format, doc) in reopened(doc) {
            assert_eq!(sequence(&doc, para), want, "{source}, {name}, {format}");
        }
    }
    assert_eq!(sequence(&core, 0), source);
}

fn inline_table(core: &mut DocumentCore, at: usize) {
    core.create_table_ex_native(0, 0, at, 1, 1, true, None, None)
        .unwrap();
}

#[test]
fn marks_and_objects_stay_between_the_same_letters() {
    let mut core = blank(&["가나라마", "앞뒤"]);
    core.add_index_mark_at_native(&body(), 3, "말", "").unwrap();
    copy_and_check(core, 1, 4, "가나라<찾>마", "나라<찾>마");

    let mut core = blank(&["가라", "마바", "앞뒤"]);
    core.create_header_footer_native(0, false, 0).unwrap();
    inline_table(&mut core, 3);
    core.merge_paragraph_native(0, 1).unwrap();
    copy_and_check(core, 1, 4, "가라<꼬><표>마바", "라<꼬><표>마바");

    let mut core = blank(&["가아", "앞뒤"]);
    core.add_index_mark_at_native(&body(), 1, "말", "").unwrap();
    inline_table(&mut core, 1);
    inline_table(&mut core, 1);
    copy_and_check(core, 1, 2, "가<찾><표><표>아", "<찾><표><표>아");

    // 새 번호 뒤에서 끝나는 빈칸은 번호의 자리표가 아니라 글이다.
    let mut core = blank(&["가나 다라", "앞뒤"]);
    core.insert_new_number_native(0, 0, 2, 5).unwrap();
    copy_and_check(core, 1, 3, "가나<새> 다라", "나<새> ");
}

/// 메모·링크·블록 책갈피의 일부만 담은 조각에서도 개체는 제자리에 있다.
#[test]
fn objects_keep_their_place_in_a_part_of_a_marked_text() {
    for mark in ["메모", "링크", "블록 책갈피"] {
        for object in ["<각>", "<식>", "<도>"] {
            // 표시 안에서 시작하는 조각과, 표시와 함께 시작해 안에서 끝나는 조각
            for ((from, to), (start, end), want) in
                [((0, 5), (1, 5), "뒷{}마바글"), ((1, 4), (1, 3), "뒷{}마")]
            {
                let mut core = blank(&["가뒷마바글", "앞뒤"]);
                match mark {
                    "메모" => {
                        core.insert_memo_at(0, 0, from, to, "김", "메모").unwrap();
                    }
                    "링크" => {
                        core.insert_hyperlink_native(
                            &HyperlinkTarget::body(0, 0),
                            from,
                            to,
                            "https://example.com",
                        )
                        .unwrap();
                    }
                    _ => {
                        core.add_block_bookmark_native(&body(), from, 0, to, "블록")
                            .unwrap();
                    }
                }
                match object {
                    "<각>" => core.insert_footnote_native(0, 0, 2),
                    "<식>" => core.insert_equation_native(0, 0, 2, "x", 1000, 0),
                    _ => core.create_shape_control_native(
                        0,
                        0,
                        2,
                        3000,
                        3000,
                        0,
                        0,
                        false,
                        "InFrontOfText",
                        "rectangle",
                        false,
                        false,
                        &[],
                    ),
                }
                .unwrap();
                let source = format!("가뒷{object}마바글");
                copy_and_check(core, start, end, &source, &want.replace("{}", object));
            }
        }
    }
}
