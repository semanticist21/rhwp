//! 본문 글 뒤 문단에 글자처럼 넣은 개체(자리 수식을 양식 개체로 바꾼 것)의 뒤처리는 그 줄 높이만큼
//! 뒤 문단의 저장 세로 위치를 잇는다. 잇지 않으면 저장본을 다시 열 때 뒤 문단이 옛 자리에 놓인다.
use rhwp::document_core::DocumentCore;
use rhwp::model::control::{Control, FormObject, FormType};
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

const HEIGHT: u32 = 1984;

/// "글" / 양식 개체 / "뒤 글" 문서.
fn document() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "글뒤 글").unwrap();
    core.split_paragraph_native(0, 0, 1, None).unwrap();
    core.split_paragraph_native(0, 1, 0, None).unwrap();
    core.insert_equation_native(0, 1, 0, "x", 1000, 0).unwrap();
    let mut form = FormObject {
        form_type: FormType::PushButton,
        width: 7087,
        height: HEIGHT,
        enabled: true,
        ..Default::default()
    };
    form.common.treat_as_char = true;
    form.common.width = 7087;
    form.common.height = HEIGHT;
    let slot = &mut core.document_mut().sections[0].paragraphs[1].controls[0];
    assert!(matches!(slot, Control::Equation(_)));
    *slot = Control::Form(Box::new(form));
    core.reflow_after_inline_insert_native(0, 1).unwrap();
    core
}

/// "뒤 글"의 위쪽 자리.
fn text_top(core: &DocumentCore) -> f64 {
    fn find(node: &RenderNode) -> Option<f64> {
        if let RenderNodeType::TextRun(run) = &node.node_type {
            if run.text.contains('뒤') {
                return Some(node.bbox.y);
            }
        }
        node.children.iter().find_map(find)
    }
    find(&core.build_page_render_tree(0).unwrap().root).expect("뒤 글")
}

#[test]
fn rows_after_an_inline_form_follow_its_height_and_stay_after_reopen() {
    let core = document();
    let rows: Vec<_> = core.document().sections[0]
        .paragraphs
        .iter()
        .map(|p| (p.line_segs[0].vertical_pos, p.line_segs[0].line_height))
        .collect();
    // 글 줄(1000+600) 뒤에 개체 줄(1984+600), 그 뒤에 뒤 글.
    assert_eq!(
        rows,
        [
            (0, 1000),
            (1600, HEIGHT as i32),
            (1600 + HEIGHT as i32 + 600, 1000)
        ]
    );
    let live = text_top(&core);
    for (format, bytes) in [
        ("hwp", core.export_hwp_native().unwrap()),
        ("hwpx", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert!(
            (text_top(&reopened) - live).abs() < 0.5,
            "{format}: 뒤 글 자리 {} != {live}",
            text_top(&reopened)
        );
    }
}

#[test]
fn a_missing_paragraph_is_refused() {
    let mut core = document();
    assert!(core.reflow_after_inline_insert_native(0, 9).is_err());
    assert!(core.reflow_after_inline_insert_native(3, 0).is_err());
}
