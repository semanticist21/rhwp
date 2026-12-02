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
            chain(&section.paragraphs, (p, c, 0))
                .is_some_and(|ch| ch[0] == (p, c, 0) && ch.len() == 2)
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
    two_boxes_sized(14000, 14000)
}

/// 너비가 `width_a`·`width_b`(HWPUNIT)인 왼쪽·오른쪽 글상자. 왼쪽에 긴 글 한 문단이 있다.
fn two_boxes_sized(width_a: u32, width_b: u32) -> (DocumentCore, (usize, usize), (usize, usize)) {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    let mut make = |doc: &mut DocumentCore, x: u32, width: u32| {
        let r = doc
            .create_shape_control_native(
                0,
                0,
                0,
                width,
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
    let a = make(&mut doc, 0, width_a);
    let b = make(&mut doc, 24000, width_b);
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

/// 첫 글상자 문단의 줄 너비(HWPUNIT)를 글상자마다 모은다.
fn line_widths_per_box(core: &DocumentCore, head: (usize, usize)) -> Vec<Vec<i32>> {
    let tb = rhwp::model::textbox_link::body_text_box(
        &core.document().sections[0].paragraphs,
        head.0,
        head.1,
    )
    .unwrap();
    split_lines(&tb.paragraphs, 2)
        .iter()
        .map(|slice| {
            slice
                .iter()
                .flat_map(|&(p, start, end)| {
                    let lines = &tb.paragraphs[p].line_segs;
                    lines[start..end.min(lines.len())]
                        .iter()
                        .map(|l| l.segment_width)
                })
                .collect()
        })
        .collect()
}

/// 한컴처럼 문단 중간에 폭이 다른 글상자로 넘어가면 넘어간 줄은 그 글상자 폭으로 나눈다.
#[test]
fn linked_lines_break_at_each_box_width() {
    for (wa, wb) in [(14000, 7000), (7000, 14000)] {
        let (mut doc, a, b) = two_boxes_sized(wa, wb);
        doc.link_text_boxes_native(0, a, b, false).unwrap();
        let check = |core: &DocumentCore, label: &str| {
            let widths = line_widths_per_box(core, a);
            assert!(
                !widths[0].is_empty() && !widths[1].is_empty(),
                "{label}: 두 글상자에 줄이 있다 {widths:?}"
            );
            let (first, next) = (widths[0][0], widths[1][0]);
            assert!(
                widths[0].iter().all(|&w| w == first) && widths[1].iter().all(|&w| w == next),
                "{label}: 글상자 안 줄은 같은 폭 {widths:?}"
            );
            // 글상자 안쪽 폭 차이(7000HU)만큼 줄 폭이 다르다.
            assert!(
                (next - first - (wb as i32 - wa as i32)).abs() <= 2,
                "{label}: 넘어간 줄은 다음 글상자 폭 {widths:?}"
            );
        };
        check(&doc, "연결");
        let tb = rhwp::model::textbox_link::body_text_box(
            &doc.document().sections[0].paragraphs,
            a.0,
            a.1,
        )
        .unwrap();
        assert_eq!(tb.paragraphs.len(), 1, "글은 한 문단이다");
        let starts: Vec<u32> = tb.paragraphs[0]
            .line_segs
            .iter()
            .map(|l| l.text_start)
            .collect();
        assert!(
            starts.windows(2).all(|w| w[0] < w[1]),
            "줄 시작이 앞으로만 간다 {starts:?}"
        );
        for bytes in [
            doc.export_hwp_native().unwrap(),
            doc.export_hwpx_native().unwrap(),
        ] {
            check(&DocumentCore::from_bytes(&bytes).unwrap(), "다시 연 문서");
        }
    }
}

/// (글, x, 바깥 문단, 경로 (컨트롤, 셀, 문단))
type PathRun = (String, f64, usize, Vec<(usize, usize, usize)>);

fn path_runs(core: &DocumentCore) -> Vec<PathRun> {
    fn walk(node: &RenderNode, out: &mut Vec<PathRun>) {
        if let RenderNodeType::TextRun(run) = &node.node_type {
            if let Some(ctx) = &run.cell_context {
                out.push((
                    run.text.clone(),
                    node.bbox.x,
                    ctx.parent_para_index,
                    ctx.path
                        .iter()
                        .map(|e| (e.control_index, e.cell_index, e.cell_para_index))
                        .collect(),
                ));
            }
        }
        for child in &node.children {
            walk(child, out);
        }
    }
    let tree = core.build_page_render_tree(0).expect("쪽");
    let mut out = Vec::new();
    walk(&tree.root, &mut out);
    out
}

const LONG: &str = "연결된 글상자 안의 글이 넘치면 다음 글상자로 이어진다. ";

/// 경로 문단에 띄운 글상자를 (x, y)에 넣는다. 반환: 그 문단 안 컨트롤 번호.
fn path_box(
    doc: &mut DocumentCore,
    parent: usize,
    path: &[(usize, usize, usize)],
    (x, y): (u32, u32),
) -> usize {
    let r = doc
        .create_shape_control_by_path_native(
            0,
            parent,
            path,
            0,
            (12000, 4000),
            (x, y),
            false,
            "InFrontOfText",
            "textbox",
            (false, false),
            &[],
            None,
        )
        .unwrap();
    number(&r, "controlIdx")
}

/// 표 칸·머리말 안 글상자 둘을 잇고, 넘친 글이 오른쪽 글상자에 첫 글상자 경로로 그려지는지 본다.
/// 머리말 글은 머리말 문단 목록 기준 경로(`local`)로 그린다.
fn assert_path_link(mut doc: DocumentCore, parent: usize, container: (usize, usize), local: bool) {
    let outer = [(container.0, container.1, 0usize)];
    let b = path_box(&mut doc, parent, &outer, (24000, 0));
    let a = path_box(&mut doc, parent, &outer, (0, 0));
    let b = if b >= a { b + 1 } else { b };
    doc.insert_text_in_cell_by_path(0, parent, &[outer[0], (a, 0, 0)], 0, &LONG.repeat(6))
        .unwrap();
    let res = doc
        .link_text_boxes_at_native(0, parent, &outer, (0, a, 0), (0, b, 0), false)
        .unwrap();
    assert_eq!(res, r#"{"ok":true}"#);
    let link: serde_json::Value =
        serde_json::from_str(&doc.get_text_box_link_at_native(0, parent, &outer, (0, b, 0)))
            .unwrap();
    assert_eq!(link["previous"]["control"], a, "{link}");
    // 첫 글상자 경로로 그린 글인가.
    let is_head = move |r: &PathRun| {
        if local {
            r.3.len() == 1 && r.3[0].0 == a
        } else {
            r.2 == parent && r.3.len() == 2 && r.3[0].0 == container.0 && r.3[1].0 == a
        }
    };
    let check = |core: &DocumentCore, label: &str| {
        let runs = path_runs(core);
        let head_runs: Vec<_> = runs.iter().filter(|r| is_head(r)).collect();
        let left = head_runs.iter().map(|r| r.1).fold(f64::INFINITY, f64::min);
        assert!(
            head_runs.iter().any(|r| r.1 > left + 250.0),
            "{label}: 넘친 글이 오른쪽 글상자에 첫 글상자 경로로 그려진다 {head_runs:?}"
        );
    };
    check(&doc, "연결");
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        check(&DocumentCore::from_bytes(&bytes).unwrap(), "다시 연 문서");
    }
    doc.unlink_text_box_at_native(0, parent, &outer, (0, a, 0))
        .unwrap();
    let runs = path_runs(&doc);
    let left = runs
        .iter()
        .filter(|r| is_head(r))
        .map(|r| r.1)
        .fold(f64::INFINITY, f64::min);
    assert!(
        !runs.iter().any(|r| is_head(r) && r.1 > left + 250.0),
        "끊으면 오른쪽 글상자는 빈다"
    );
}

#[test]
fn text_boxes_link_inside_a_table_cell() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    let t = doc.create_table_native(0, 0, 0, 1, 1).unwrap();
    let (tp, tc) = (number(&t, "paraIdx"), number(&t, "controlIdx"));
    assert_path_link(doc, tp, (tc, 0), false);
}

#[test]
fn text_boxes_link_inside_a_header() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    let h = doc.create_header_footer_native(0, true, 0).unwrap();
    let (hp, hc) = (number(&h, "paraIndex"), number(&h, "controlIndex"));
    assert_path_link(doc, hp, (hc, 0), true);
}

#[test]
fn text_boxes_link_inside_a_group() {
    let (mut doc, a, b) = two_boxes();
    let g = doc.group_shapes_native(0, &[a, b]).unwrap();
    let (gp, gc) = (number(&g, "paraIdx"), number(&g, "controlIdx"));
    // 글이 든 글상자의 묶음 안 순번.
    let has_text = |doc: &DocumentCore, k: usize| {
        rhwp::model::textbox_link::text_box_at(&doc.document().sections[0].paragraphs, (gp, gc, k))
            .is_some_and(|tb| tb.paragraphs.iter().any(|p| !p.text.is_empty()))
    };
    let first = if has_text(&doc, 0) { 0 } else { 1 };
    let res = doc
        .link_text_boxes_at_native(0, gp, &[], (gp, gc, first), (gp, gc, 1 - first), false)
        .unwrap();
    assert_eq!(res, r#"{"ok":true}"#);
    let check = |core: &DocumentCore, label: &str| {
        let runs = path_runs(core);
        let head: Vec<_> = runs
            .iter()
            .filter(|r| r.2 == gp && r.3.len() == 1 && r.3[0].0 == gc && r.3[0].1 == first)
            .collect();
        let left = head.iter().map(|r| r.1).fold(f64::INFINITY, f64::min);
        assert!(
            head.iter().any(|r| r.1 > left + 250.0),
            "{label}: 넘친 글이 묶음 안 다음 글상자에 첫 글상자 경로로 그려진다 {runs:?}"
        );
    };
    check(&doc, "연결");
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        check(&DocumentCore::from_bytes(&bytes).unwrap(), "다시 연 문서");
    }
}

/// 세로쓰기 글상자도 이어진다: 넘친 열은 오른쪽(다음) 글상자에 세로로 그리고, 높이가 낮은
/// 다음 글상자로 넘어간 열은 그 글상자 높이로 다시 나눈다.
#[test]
fn vertical_linked_boxes_flow_columns_at_each_box_height() {
    use rhwp::model::control::Control;
    let (mut doc, a, b) = two_boxes_sized(14000, 14000);
    for (at, height) in [(a, 7000u32), (b, 3500)] {
        let Control::Shape(shape) =
            &mut doc.document_mut().sections[0].paragraphs[at.0].controls[at.1]
        else {
            panic!("도형 아님");
        };
        shape.common_mut().height = height;
        let tb = shape.drawing_mut().unwrap().text_box.as_mut().unwrap();
        tb.list_attr = (tb.list_attr & !0x07) | 1;
    }
    doc.link_text_boxes_native(0, a, b, false).unwrap();
    let check = |core: &DocumentCore, label: &str| {
        let tb = rhwp::model::textbox_link::body_text_box(
            &core.document().sections[0].paragraphs,
            a.0,
            a.1,
        )
        .unwrap();
        let pieces = split_lines(&tb.paragraphs, 2);
        assert!(
            !pieces[0].is_empty() && !pieces[1].is_empty(),
            "{label}: 두 글상자에 열이 있다 {pieces:?}"
        );
        // 열마다 글자 수: 다음 글상자(높이 절반) 열은 첫 글상자 열보다 짧다.
        let para = &tb.paragraphs[0];
        let starts: Vec<u32> = para.line_segs.iter().map(|l| l.text_start).collect();
        let count = |i: usize| starts[i + 1] - starts[i];
        let (_, s0, e0) = pieces[0][0];
        let (_, s1, e1) = pieces[1][0];
        let first = (s0..e0.min(starts.len() - 1)).map(count).min().unwrap();
        let next = (s1..e1.min(starts.len() - 1)).map(count).max().unwrap();
        assert!(
            next < first,
            "{label}: 열 글자 수 {first} vs {next} {starts:?}"
        );
        // 넘친 열은 오른쪽 글상자에 세로로, 첫 글상자 경로로 그린다.
        let tree = core.build_page_render_tree(0).expect("쪽");
        fn walk(node: &RenderNode, head: (usize, usize), out: &mut usize) {
            if let RenderNodeType::TextRun(run) = &node.node_type {
                let in_head = run.cell_context.as_ref().is_some_and(|c| {
                    c.parent_para_index == head.0
                        && c.path.first().is_some_and(|e| e.control_index == head.1)
                });
                if in_head && run.is_vertical && node.bbox.x >= 300.0 && !run.text.is_empty() {
                    *out += 1;
                }
            }
            for child in &node.children {
                walk(child, head, out);
            }
        }
        let mut right = 0;
        walk(&tree.root, a, &mut right);
        assert!(right > 0, "{label}: 오른쪽 글상자에 세로 글자가 있다");
    };
    check(&doc, "연결");
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        check(&DocumentCore::from_bytes(&bytes).unwrap(), "다시 연 문서");
    }
}
