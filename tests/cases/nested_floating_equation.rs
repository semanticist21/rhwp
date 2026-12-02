//! 표 칸·글상자·머리말·캡션·각주 안 떠 있는 수식. 한컴 12.30은 이런 수식도 글자처럼 취급을 끄고 개체 위치에 띄운다.
//! 칸·글상자 배치는 수식을 늘 글줄에 그렸고 머리말·캡션·각주는 떠 있는 수식을 그리지 않아, 글자처럼 취급을 끈 수식이
//! 사라지거나 글줄에 남았다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use rhwp::wasm_api::HwpDocument;

fn json_path(path: &[(usize, usize, usize)]) -> String {
    serde_json::json!(path
        .iter()
        .map(|&(c, cell, p)| serde_json::json!({
            "controlIndex": c, "cellIndex": cell, "cellParaIndex": p
        }))
        .collect::<Vec<_>>())
    .to_string()
}

fn png() -> Vec<u8> {
    vec![
        0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44,
        0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F,
        0x15, 0xC4, 0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00,
        0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0D, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E,
        0x44, 0xAE, 0x42, 0x60, 0x82,
    ]
}

fn parse(json: &str) -> serde_json::Value {
    serde_json::from_str(json).unwrap()
}

/// 스크립트가 같은 수식 노드의 (x, y).
fn equation_nodes(doc: &HwpDocument, script: &str) -> Vec<(f64, f64)> {
    page_equation_nodes(doc, 0, script)
}

/// 쪽 `page`에서 스크립트가 같은 수식 노드의 (x, y).
fn page_equation_nodes(doc: &HwpDocument, page: u32, script: &str) -> Vec<(f64, f64)> {
    fn walk(node: &RenderNode, script: &str, out: &mut Vec<(f64, f64)>) {
        if let RenderNodeType::Equation(eq) = &node.node_type {
            if eq.script == script {
                out.push((node.bbox.x, node.bbox.y));
            }
        }
        for child in &node.children {
            walk(child, script, out);
        }
    }
    let mut out = Vec::new();
    walk(
        &doc.build_page_render_tree(page).unwrap().root,
        script,
        &mut out,
    );
    out
}

#[test]
fn floating_equations_in_containers_are_drawn_at_their_offsets() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let table = parse(&doc.create_table(0, 0, 0, 1, 2).unwrap());
    let (tp, tc) = (
        table["paraIdx"].as_u64().unwrap() as usize,
        table["controlIdx"].as_u64().unwrap() as usize,
    );
    // 수식만 든 칸(A1)과 글 뒤 수식이 든 칸(B1).
    doc.insert_equation_by_path(0, tp as u32, &json_path(&[(tc, 0, 0)]), 0, "a", 1000, 0)
        .unwrap();
    doc.insert_text_in_cell_by_path_api(0, tp as u32, &json_path(&[(tc, 1, 0)]), 0, "칸")
        .unwrap();
    doc.insert_equation_by_path(0, tp as u32, &json_path(&[(tc, 1, 0)]), 1, "b", 1000, 0)
        .unwrap();
    let shape = parse(
        &doc.create_shape_control(
            r#"{"sectionIdx":0,"paraIdx":0,"charOffset":0,"width":20000,"height":15000,"horzOffset":3000,"vertOffset":30000,"treatAsChar":false,"textWrap":"InFrontOfText","shapeType":"textbox"}"#,
        )
        .unwrap(),
    );
    let box_ctrl = shape["controlIdx"].as_u64().unwrap() as usize;
    doc.insert_text_in_cell_by_path_api(0, 0, &json_path(&[(box_ctrl, 0, 0)]), 0, "상자")
        .unwrap();
    doc.insert_equation_by_path(0, 0, &json_path(&[(box_ctrl, 0, 0)]), 2, "t", 1000, 0)
        .unwrap();
    let hf = parse(&doc.create_header_footer(0, true, 0).unwrap());
    let hf_ctrl = hf["controlIndex"].as_u64().unwrap() as usize;
    doc.insert_equation_by_path_native(0, 0, &[(hf_ctrl, 0, 0)], 0, "h", 1000, 0)
        .unwrap();
    let pic = parse(
        &doc.insert_picture(0, 0, 0, "", &png(), 9600, 9600, 1, 1, "png", "", None, None)
            .unwrap(),
    );
    let pic_ctrl = pic["controlIdx"].as_u64().unwrap() as u32;
    doc.set_picture_properties(
        0,
        0,
        pic_ctrl,
        r#"{"treatAsChar":false,"horzOffset":30000,"vertOffset":50000,"textWrap":"InFrontOfText","hasCaption":true,"captionDirection":"Bottom"}"#,
    )
    .unwrap();
    doc.insert_equation_by_path_native(0, 0, &[(pic_ctrl as usize, 0, 0)], 0, "c", 1000, 0)
        .unwrap();
    doc.insert_text_native(0, 0, 0, "본문").unwrap();
    doc.insert_footnote_native(0, 0, 1).unwrap();
    let note_ctrl = doc.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .position(|c| matches!(c, Control::Footnote(_)))
        .unwrap();
    doc.insert_equation_by_path_native(0, 0, &[(note_ctrl, 0, 0)], 0, "n", 1000, 0)
        .unwrap();
    // 넣은 차례로 컨트롤 번호가 밀렸으니 문서에서 다시 찾는다.
    let find = |doc: &HwpDocument, pick: fn(&Control) -> bool| {
        doc.document().sections[0]
            .paragraphs
            .iter()
            .enumerate()
            .find_map(|(p, para)| para.controls.iter().position(pick).map(|c| (p, c)))
            .unwrap()
    };
    let (tp, tc) = find(&doc, |c| matches!(c, Control::Table(_)));
    let (bp, box_ctrl) = find(&doc, |c| matches!(c, Control::Shape(_)));
    let (pp, pic_ctrl) = find(&doc, |c| matches!(c, Control::Picture(_)));
    let (hp, hf_ctrl) = find(&doc, |c| matches!(c, Control::Header(_)));
    let (np, note_ctrl) = find(&doc, |c| matches!(c, Control::Footnote(_)));
    // 각주 문단은 각주 번호 컨트롤 뒤에 수식이 든다.
    let note_eq = match &doc.document().sections[0].paragraphs[np].controls[note_ctrl] {
        Control::Footnote(note) => note.paragraphs[0]
            .controls
            .iter()
            .position(|c| matches!(c, Control::Equation(_)))
            .unwrap(),
        _ => unreachable!(),
    };

    let targets = [
        (tp, vec![(tc, 0, 0)], 0, "a"),
        (tp, vec![(tc, 1, 0)], 0, "b"),
        (bp, vec![(box_ctrl, 0, 0)], 0, "t"),
        (hp, vec![(hf_ctrl, 0, 0)], 0, "h"),
        (pp, vec![(pic_ctrl, 0, 0)], 0, "c"),
        (np, vec![(note_ctrl, 0, 0)], note_eq, "n"),
    ];
    let before: Vec<_> = targets
        .iter()
        .map(|t| {
            let nodes = equation_nodes(&doc, t.3);
            assert_eq!(nodes.len(), 1, "글자처럼 수식 {}", t.3);
            nodes[0]
        })
        .collect();
    for (para, path, ci, script) in &targets {
        doc.set_equation_properties_by_path_native(
            0,
            *para,
            path,
            *ci,
            r#"{"treatAsChar":false,"vertRelTo":"Para","horzRelTo":"Para","horzOffset":2000,"vertOffset":3000,"textWrap":"InFrontOfText"}"#,
        )
        .unwrap();
        let props = parse(
            &doc.get_equation_properties_by_path_native(0, *para, path, *ci)
                .unwrap(),
        );
        assert_eq!(props["treatAsChar"], false, "{script}: {props}");
    }
    let check = |doc: &HwpDocument, label: &str| {
        for (t, old) in targets.iter().zip(&before) {
            let nodes = equation_nodes(doc, t.3);
            assert_eq!(
                nodes.len(),
                1,
                "{label}: 떠 있는 수식 {} 하나: {nodes:?}",
                t.3
            );
            // 각주는 쪽 아래 끝에 붙어 세로로 밀 자리가 없어 가로 오프셋만 본다.
            let moved = if t.3 == "n" {
                (nodes[0].0 - old.0).abs() > 5.0
            } else {
                nodes[0].1 > old.1 + 10.0
            };
            assert!(
                moved,
                "{label}: {} 은 개체 오프셋 자리에: {old:?} → {:?}",
                t.3, nodes[0]
            );
        }
    };
    check(&doc, "편집");
    for (label, bytes) in [
        ("hwp", doc.export_hwp_native().unwrap()),
        ("hwpx", doc.export_hwpx_native().unwrap()),
    ] {
        check(&HwpDocument::from_bytes(&bytes).unwrap(), label);
    }
}

/// 쪽을 넘어 나뉜 표의 뒤 조각(부분 표 배치)도 칸 안 떠 있는 수식을 개체 자리에 그린다.
#[test]
fn floating_equation_in_the_continued_part_of_a_split_table_is_drawn_at_its_offset() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let rows = 60;
    let table = parse(&doc.create_table(0, 0, 0, rows, 1).unwrap());
    let (tp, tc) = (
        table["paraIdx"].as_u64().unwrap() as usize,
        table["controlIdx"].as_u64().unwrap() as usize,
    );
    let last = rows as usize - 1;
    doc.insert_text_in_cell_by_path_api(0, tp as u32, &json_path(&[(tc, last, 0)]), 0, "칸")
        .unwrap();
    doc.insert_equation_by_path_native(0, tp, &[(tc, last, 0)], 1, "z", 1000, 0)
        .unwrap();
    let page = doc.page_count() - 1;
    assert!(page >= 1, "표가 두 쪽에 걸친다");
    let before = page_equation_nodes(&doc, page, "z");
    assert_eq!(before.len(), 1, "뒤 쪽 칸의 글자처럼 수식: {before:?}");
    doc.set_equation_properties_by_path_native(
        0,
        tp,
        &[(tc, last, 0)],
        0,
        r#"{"treatAsChar":false,"vertRelTo":"Para","horzRelTo":"Para","horzOffset":2000,"vertOffset":1500,"textWrap":"InFrontOfText"}"#,
    )
    .unwrap();
    let after = page_equation_nodes(&doc, doc.page_count() - 1, "z");
    assert_eq!(after.len(), 1, "떠 있는 수식 하나: {after:?}");
    // 글 '칸' 뒤 글줄 자리가 아니라 칸 문단에서 세로 오프셋만큼 아래에 띄운다.
    assert!(
        after[0].1 > before[0].1 + 10.0,
        "세로 오프셋만큼 아래: {before:?} → {after:?}"
    );
}

/// 쪽의 그림 노드 x 목록.
fn image_xs(doc: &HwpDocument) -> Vec<f64> {
    fn walk(node: &RenderNode, out: &mut Vec<f64>) {
        if matches!(node.node_type, RenderNodeType::Image(_)) {
            out.push(node.bbox.x);
        }
        for child in &node.children {
            walk(child, out);
        }
    }
    let mut out = Vec::new();
    walk(&doc.build_page_render_tree(0).unwrap().root, &mut out);
    out
}

/// 가운데 정렬한 칸·글상자 문단의 글자처럼 그림은 같은 문단의 떠 있는 수식 폭을 정렬 폭에 넣지 않는다.
#[test]
fn floating_equation_does_not_shift_a_centred_inline_picture() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.create_table(0, 0, 0, 1, 1).unwrap();
    doc.create_shape_control(
        r#"{"sectionIdx":0,"paraIdx":0,"charOffset":0,"width":20000,"height":15000,"horzOffset":3000,"vertOffset":30000,"treatAsChar":false,"textWrap":"InFrontOfText","shapeType":"textbox"}"#,
    )
    .unwrap();
    let find = |doc: &HwpDocument, pick: fn(&Control) -> bool| {
        doc.document().sections[0]
            .paragraphs
            .iter()
            .enumerate()
            .find_map(|(p, para)| para.controls.iter().position(pick).map(|c| (p, c)))
            .unwrap()
    };
    let (tp, tc) = find(&doc, |c| matches!(c, Control::Table(_)));
    let (bp, box_ctrl) = find(&doc, |c| matches!(c, Control::Shape(_)));
    let hosts = [(tp, (tc, 0, 0)), (bp, (box_ctrl, 0, 0))];
    for (para, step) in hosts {
        doc.apply_para_format_in_cell_by_path(0, para, &[step], r#"{"alignment":"center"}"#)
            .unwrap();
        doc.insert_picture_in_cell_native(
            0,
            para,
            0,
            &[step],
            &png(),
            3000,
            3000,
            1,
            1,
            "png",
            "",
            None,
            None,
        )
        .unwrap();
        doc.set_cell_picture_properties_by_path_native(
            0,
            para,
            &json_path(&[step]),
            0,
            r#"{"treatAsChar":true}"#,
        )
        .unwrap();
    }
    let before = image_xs(&doc);
    assert_eq!(before.len(), 2, "{before:?}");
    for (para, step) in hosts {
        doc.insert_equation_by_path_native(0, para, &[step], 1, "w+w+w+w", 3000, 0)
            .unwrap();
        doc.set_equation_properties_by_path_native(
            0,
            para,
            &[step],
            1,
            r#"{"treatAsChar":false,"vertRelTo":"Para","horzRelTo":"Para","horzOffset":0,"vertOffset":4000,"textWrap":"InFrontOfText"}"#,
        )
        .unwrap();
    }
    let after = image_xs(&doc);
    assert_eq!(after.len(), 2, "{after:?}");
    for (b, a) in before.iter().zip(&after) {
        assert!(
            (a - b).abs() < 0.5,
            "가운데 그림이 밀리지 않는다: {before:?} → {after:?}"
        );
    }
}
