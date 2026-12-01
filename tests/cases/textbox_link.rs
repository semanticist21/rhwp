//! 글상자 연결(한컴 [글상자 연결]) — 넘친 글이 다음 글상자로 이어지고 HWP/HWPX에 연결 번호가 남는다.
//!
//! 입력 `tests/fixtures/textbox_link_hancom.hwp(x)`: 한컴 12.30 Mac이 저장한 연결 글상자 문서
//! (BookReview 표본 2쪽, 첫 글상자 둘째 문단 셋째 줄에서 다음 글상자로 넘어간다). 한컴은 글을 모두
//! 첫 글상자 문단에 두고, 줄 세로 위치가 0으로 되돌아가는 곳에서 다음 글상자로 넘긴다.
//! HWP는 LIST_HEADER 추가 바이트 0~7(자기 번호·다음 번호), HWPX는 `linkListIDRef`·`linkListNextIDRef`.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::paragraph::{LineSeg, Paragraph};
use rhwp::model::textbox_link::{chain, split_lines};
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

fn load(name: &str) -> DocumentCore {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    DocumentCore::from_bytes(&bytes).unwrap_or_else(|e| panic!("parse: {e:?}"))
}

/// (글, x, 글상자 경로의 (부모 문단, 컨트롤, 글상자 문단))
fn runs(node: &RenderNode, out: &mut Vec<(String, f64, Option<(usize, usize, usize)>)>) {
    if let RenderNodeType::TextRun(run) = &node.node_type {
        let ctx = run.cell_context.as_ref().and_then(|c| {
            c.path
                .first()
                .map(|e| (c.parent_para_index, e.control_index, e.cell_para_index))
        });
        out.push((run.text.clone(), node.bbox.x, ctx));
    }
    for child in &node.children {
        runs(child, out);
    }
}

fn page_runs(core: &DocumentCore, page: u32) -> Vec<(String, f64, Option<(usize, usize, usize)>)> {
    let tree = core.build_page_render_tree(page).expect("쪽");
    let mut out = Vec::new();
    runs(&tree.root, &mut out);
    out
}

fn para(vpos: &[i32]) -> Paragraph {
    Paragraph {
        line_segs: vpos
            .iter()
            .map(|&v| LineSeg {
                vertical_pos: v,
                ..Default::default()
            })
            .collect(),
        ..Default::default()
    }
}

#[test]
fn split_lines_breaks_at_vpos_reset_inside_paragraph() {
    let paras = [para(&[400]), para(&[3760, 4912, 0, 1152]), para(&[2304])];
    let got = split_lines(&paras, 2);
    assert_eq!(got[0], vec![(0, 0, 1), (1, 0, 2)]);
    assert_eq!(got[1], vec![(1, 2, 4), (2, 0, 1)]);
    assert_eq!(
        split_lines(&paras, 1)[0].len(),
        3,
        "글상자 하나면 나누지 않는다"
    );
}

/// 한컴 파일: 넘친 둘째 문단 뒤 줄이 오른쪽 다음 글상자에 한 번만 그려지고, 경로는 첫 글상자다.
fn assert_hancom_flow(core: &DocumentCore) {
    let section = &core.document().sections[1];
    let head = (0..section.paragraphs.len())
        .flat_map(|p| (0..section.paragraphs[p].controls.len()).map(move |c| (p, c)))
        .find(|&(p, c)| {
            chain(&section.paragraphs, p, c).is_some_and(|ch| ch[0] == (p, c) && ch.len() == 2)
                && rhwp::model::textbox_link::body_text_box(&section.paragraphs, p, c)
                    .is_some_and(|tb| tb.paragraphs.iter().any(|q| q.text.contains("함수관계")))
        })
        .expect("연결 묶음 첫 글상자");
    let runs = page_runs(core, core.page_count() - 1);
    let in_head = |r: &&(String, f64, Option<(usize, usize, usize)>)| {
        r.2.is_some_and(|(p, c, _)| (p, c) == head)
    };
    let first = runs
        .iter()
        .filter(in_head)
        .find(|r| r.0.contains("연결"))
        .expect("첫 글상자 글");
    let moved: Vec<_> = runs
        .iter()
        .filter(in_head)
        .filter(|r| r.0.contains("함수관계"))
        .collect();
    assert_eq!(moved.len(), 1, "넘친 줄은 한 번만 그린다: {moved:?}");
    assert!(
        moved[0].1 > first.1 + 200.0,
        "넘친 줄은 오른쪽 다음 글상자에 있다: {} vs {}",
        moved[0].1,
        first.1
    );
}

#[test]
fn hancom_linked_text_boxes_render_overflow_in_next_box() {
    assert_hancom_flow(&load("textbox_link_hancom.hwp"));
    assert_hancom_flow(&load("textbox_link_hancom.hwpx"));
}

#[test]
fn hancom_link_ids_round_trip_through_hwp_and_hwpx() {
    let core = load("textbox_link_hancom.hwp");
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let again = DocumentCore::from_bytes(&bytes).unwrap();
        assert_hancom_flow(&again);
    }
}

fn number(json: &str, key: &str) -> usize {
    let v: serde_json::Value = serde_json::from_str(json).unwrap();
    v[key].as_u64().unwrap() as usize
}

/// 빈 문서에 왼쪽·오른쪽 글상자를 두고 왼쪽에 긴 글을 넣는다.
fn two_boxes() -> (DocumentCore, (usize, usize), (usize, usize)) {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    let mut make = |doc: &mut DocumentCore, x: u32| {
        let r = doc
            .create_shape_control_native(
                0,
                0,
                0,
                14000,
                7000,
                x,
                0,
                false,
                "InFrontOfText",
                "textbox",
                false,
                false,
                &[],
            )
            .unwrap();
        (number(&r, "paraIdx"), number(&r, "controlIdx"))
    };
    let a = make(&mut doc, 0);
    let b = make(&mut doc, 24000);
    // 뒤 도형이 앞 문단 컨트롤 앞에 들어가면 앞 번호가 밀린다.
    let a = if a.0 == b.0 && b.1 <= a.1 {
        (a.0, a.1 + 1)
    } else {
        a
    };
    doc.insert_text_in_cell_by_path(
        0,
        a.0,
        &[(a.1, 0, 0)],
        0,
        &"가나다라마바사아자차카타파하 ".repeat(30),
    )
    .unwrap();
    (doc, a, b)
}

/// 쪽의 글상자 글 영역 높이(px), 왼쪽부터.
fn textbox_heights(core: &DocumentCore) -> Vec<f64> {
    fn walk(node: &RenderNode, out: &mut Vec<(f64, f64)>) {
        if matches!(node.node_type, RenderNodeType::TextBox) {
            out.push((node.bbox.x, node.bbox.height));
        }
        for child in &node.children {
            walk(child, out);
        }
    }
    let tree = core.build_page_render_tree(0).expect("쪽");
    let mut out = Vec::new();
    walk(&tree.root, &mut out);
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out.into_iter().map(|(_, h)| h).collect()
}

fn runs_right_of(core: &DocumentCore, head: (usize, usize), x: f64) -> usize {
    page_runs(core, 0)
        .iter()
        .filter(|r| r.2.is_some_and(|(p, c, _)| (p, c) == head) && r.1 >= x)
        .count()
}

#[test]
fn linking_flows_overflow_and_round_trips() {
    let (mut doc, a, b) = two_boxes();
    // 24000HU ≈ 320px. 연결 전에는 오른쪽 글상자에 글이 없다.
    assert_eq!(runs_right_of(&doc, a, 300.0), 0);
    let res = doc.link_text_boxes_native(0, a, b, false).unwrap();
    assert_eq!(res, r#"{"ok":true}"#);
    assert!(
        runs_right_of(&doc, a, 300.0) > 0,
        "넘친 글이 오른쪽 글상자로 간다"
    );
    let link: serde_json::Value =
        serde_json::from_str(&doc.get_text_box_link_native(0, b.0, b.1)).unwrap();
    assert_eq!(link["previous"]["para"], a.0);
    assert_eq!(link["previous"]["control"], a.1);
    assert!(link["next"].is_null());

    // 오른쪽 글상자 줄의 캐럿도 오른쪽에 선다(첫 글상자 마지막 문단의 끝).
    let tb =
        rhwp::model::textbox_link::body_text_box(&doc.document().sections[0].paragraphs, a.0, a.1)
            .unwrap();
    let last = tb.paragraphs.len() - 1;
    let end = tb.paragraphs[last].text.chars().count();
    let rect: serde_json::Value = serde_json::from_str(
        &doc.get_cursor_rect_in_cell_native(0, a.0, a.1, 0, last, end)
            .unwrap(),
    )
    .unwrap();
    assert!(rect["x"].as_f64().unwrap() > 300.0, "캐럿: {rect}");

    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let again = DocumentCore::from_bytes(&bytes).unwrap();
        assert!(
            runs_right_of(&again, a, 300.0) > 0,
            "다시 연 문서도 이어진다"
        );
    }

    doc.unlink_text_box_native(0, a.0, a.1).unwrap();
    assert_eq!(
        runs_right_of(&doc, a, 300.0),
        0,
        "끊으면 오른쪽 글상자는 빈다"
    );
}

#[test]
fn linking_into_box_with_text_needs_overwrite() {
    let (mut doc, a, b) = two_boxes();
    doc.insert_text_in_cell_by_path(0, b.0, &[(b.1, 0, 0)], 0, "있던 글")
        .unwrap();
    assert_eq!(
        doc.link_text_boxes_native(0, a, b, false).unwrap(),
        r#"{"ok":false,"reason":"hasText"}"#
    );
    assert_eq!(
        doc.link_text_boxes_native(0, a, b, true).unwrap(),
        r#"{"ok":true}"#
    );
    assert!(
        !page_runs(&doc, 0).iter().any(|r| r.0.contains("있던")),
        "덮어쓰면 있던 글은 지운다"
    );
    assert_eq!(
        doc.link_text_boxes_native(0, b, a, false).unwrap(),
        r#"{"ok":false,"reason":"linked"}"#,
        "연결된 글상자는 다시 연결하지 않는다"
    );
}
