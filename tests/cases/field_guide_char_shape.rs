//! 관계형 검사. 미기입 누름틀 안내문은 누름틀 자리의 글자 모양으로 그린다.
//!
//! 한컴 공문서 서식의 제목 누름틀은 안내문 「제목 영역 (HY헤드라인M, 30pt)」을 30pt
//! HY헤드라인M run 으로 저장한다. 적재 정규화가 그 안내문을 값에서 지운 뒤 rhwp 는
//! 안내문을 줄의 마지막 run(문단 기본 모양, 10pt)으로 그렸다. 한컴은 지운 run 의 모양 그대로
//! 그린다. 이 검사는 같은 꼴을 합성해 HWPX 로 저장하고 다시 열어 안내문 run 의 글꼴·크기를 본다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType, TextRunNode};

const GUIDE: &str = "제목 영역";

fn guide_run(node: &RenderNode) -> Option<&TextRunNode> {
    if let RenderNodeType::TextRun(run) = &node.node_type {
        if node.editor_only && run.text == GUIDE {
            return Some(run);
        }
    }
    node.children.iter().find_map(guide_run)
}

#[test]
fn empty_click_here_guide_keeps_its_removed_run_shape() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_click_here_field_at(0, 0, 0, GUIDE, "", "제목", true)
        .unwrap();
    // 안내문과 같은 글을 누름틀 안에 넣고 큰 제목 모양을 준다(한컴이 저장한 미기입 누름틀 꼴).
    doc.insert_text_native(0, 0, 0, GUIDE).unwrap();
    doc.apply_char_format_native(
        0,
        0,
        0,
        GUIDE.chars().count(),
        r#"{"fontSize":3000,"fontName":"HY헤드라인M","bold":true}"#,
    )
    .unwrap();

    let reopened = DocumentCore::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
    assert!(
        reopened.document().sections[0].paragraphs[0]
            .text
            .is_empty(),
        "적재 정규화가 안내문 값을 지워야 한다"
    );
    let tree = reopened.build_page_render_tree(0).unwrap();
    let run = guide_run(&tree.root).expect("빈 누름틀 안내문 run");
    // 30pt = 40px(96dpi).
    assert!(
        (run.style.font_size - 40.0).abs() < 0.01,
        "안내문 크기 {}",
        run.style.font_size
    );
    assert!(
        run.style.font_family.contains("HY헤드라인M"),
        "안내문 글꼴 {}",
        run.style.font_family
    );
    assert!(run.style.bold);
    // 안내문 표시(빨간 기울임)는 그대로 얹는다.
    assert_eq!(run.style.color, 0x0000FF);
    assert!(run.style.italic);
}
