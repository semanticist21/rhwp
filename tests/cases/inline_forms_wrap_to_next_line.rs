//! 글자처럼 넣은 양식 개체가 줄 끝을 넘으면 한컴 12.30처럼 다음 줄로 보낸다.
//!
//! 본문 폭 42520HU에 폭 7087HU 개체 여덟 개: 다섯 개(35435)가 첫 줄에 들고 여섯째(42522)부터
//! 다음 줄이다(한컴 12.30 Mac 인쇄 PDF에서 첫 줄 다섯, 둘째 줄 셋).
use rhwp::document_core::DocumentCore;
use rhwp::model::control::{Control, FormObject, FormType};
use rhwp::model::paragraph::LineSeg;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use rhwp::renderer::{hwpunit_to_px, DEFAULT_DPI};

const WIDTH: u32 = 7087;
const HEIGHT: u32 = 1984;
const COUNT: usize = 8;

fn boxes(node: &RenderNode, out: &mut Vec<(f64, f64)>) {
    if let RenderNodeType::FormObject(_) = &node.node_type {
        out.push((node.bbox.x, node.bbox.y));
    }
    for child in &node.children {
        boxes(child, out);
    }
}

/// 양식 문단 뒤 글 문단의 위쪽 자리.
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

/// 개체 자리를 (줄 번호, 줄 안 차례)로 읽는다. 줄은 y로 가르고 x는 개체 폭만큼씩 나아가야 한다.
fn rows(core: &DocumentCore) -> Vec<(usize, usize)> {
    let mut drawn = Vec::new();
    boxes(&core.build_page_render_tree(0).unwrap().root, &mut drawn);
    assert_eq!(drawn.len(), COUNT, "양식 개체를 모두 그린다");
    let (left, top) = drawn[0];
    let width = hwpunit_to_px(WIDTH as i32, DEFAULT_DPI);
    let mut tops: Vec<f64> = Vec::new();
    drawn
        .iter()
        .map(|&(x, y)| {
            let row = tops
                .iter()
                .position(|t| (t - y).abs() < 0.5)
                .unwrap_or_else(|| {
                    tops.push(y);
                    tops.len() - 1
                });
            assert!(y >= top - 0.5, "뒤 줄은 첫 줄 아래다");
            let column = ((x - left) / width).round();
            assert!(
                (x - left - column * width).abs() < 0.5,
                "개체는 줄 처음부터 폭만큼씩 놓인다: x={x}"
            );
            (row, column as usize)
        })
        .collect()
}

/// 한 문단에 글자처럼 취급하는 양식 개체 여덟 개. 수식으로 넣은 자리를 양식 개체로 바꾼다.
fn document() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    // 첫 문단은 구역·단 정의를 지녀 개체 번호가 밀린다. 둘째 문단에 넣는다.
    core.split_paragraph_native(0, 0, 0, None).unwrap();
    for i in 0..COUNT {
        core.insert_equation_native(0, 1, i, "x", 1000, 0).unwrap();
        let mut form = FormObject {
            form_type: if i % 2 == 0 {
                FormType::PushButton
            } else {
                FormType::Edit
            },
            width: WIDTH,
            height: HEIGHT,
            enabled: true,
            ..Default::default()
        };
        form.common.treat_as_char = true;
        form.common.width = WIDTH;
        form.common.height = HEIGHT;
        let slot = &mut core.document_mut().sections[0].paragraphs[1].controls[i];
        assert!(matches!(slot, Control::Equation(_)));
        *slot = Control::Form(Box::new(form));
    }
    core.reflow_body_paragraph_range_native(0, 1..2).unwrap();
    // 뒤 문단이 줄 수만큼 밀리는지 보게 글 문단을 둔다.
    core.split_paragraph_native(0, 1, COUNT, None).unwrap();
    core.insert_text_native(0, 2, 0, "뒤 글").unwrap();
    core
}

const EXPECTED: [(usize, usize); COUNT] = [
    (0, 0),
    (0, 1),
    (0, 2),
    (0, 3),
    (0, 4),
    (1, 0),
    (1, 1),
    (1, 2),
];

#[test]
fn inline_forms_past_the_line_end_go_to_the_next_line() {
    let core = document();
    assert_eq!(rows(&core), EXPECTED, "넣은 직후");
    for (format, bytes) in [
        ("hwp", core.export_hwp_native().unwrap()),
        ("hwpx", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(rows(&reopened), EXPECTED, "{format}로 다시 연 뒤");
    }
}

/// 예전 저장본처럼 여덟 개를 한 줄로 적은 저장 줄은 개체 폭과 어긋나므로 열 때 다시 짠다.
#[test]
fn a_stored_single_row_narrower_than_its_forms_is_laid_out_again_on_open() {
    let mut core = document();
    let para = &mut core.document_mut().sections[0].paragraphs[1];
    let mut row = para.line_segs[0].clone();
    assert_eq!(row.segment_width, 42520, "본문 폭");
    row.tag &= !LineSeg::TAG_IMPLEMENTATION_PROPERTY;
    para.line_segs = vec![row];
    let after = text_top(&document());
    for (format, bytes) in [
        ("hwp", core.export_hwp_native().unwrap()),
        ("hwpx", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(rows(&reopened), EXPECTED, "{format}");
        // 뒤 문단은 늘어난 줄만큼 내려가 처음부터 두 줄로 짠 문서와 같은 자리다.
        assert!(
            (text_top(&reopened) - after).abs() < 0.5,
            "{format}: 뒤 문단 자리 {} != {after}",
            text_top(&reopened)
        );
    }
}
