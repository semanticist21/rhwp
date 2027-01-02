//! 검사 유형: 한컴 2024 실측(2026-12-31)과 견준다. 한컴은 바깥 칸보다 넓은 안쪽 표를 줄이지 않고 제 폭으로
//! 그려 바깥 칸의 테두리에서 자른다. 떠 있는 표가 쪽 영역 제한(`flowWithText`)을 끄면 칸을 벗어나 온전히 그린다.
//! 입력은 1x2 표의 칸에 1x2 표를 넣어 한컴에서 저장한 문서다. 이름은 `배치-칸에 대한 폭(%)-바깥 간격-안쪽 간격`이고
//! `wb`는 오른쪽 칸에 넣은 것이다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

/// 안쪽 표의 세로줄 자리, 가로줄이 보이는 오른쪽 끝, 바깥 표와 안쪽 표의 윗줄 자리(HWPUNIT).
fn inner_table(core: &DocumentCore, page: u32) -> (Vec<f64>, f64, [f64; 2]) {
    fn walk(node: &RenderNode, tables: usize, clip: f64, out: &mut (Vec<f64>, f64, [f64; 2])) {
        let (mut tables, mut clip) = (tables, clip);
        match &node.node_type {
            RenderNodeType::Table(_) => {
                out.2[tables] = node.bbox.y * 75.0;
                tables += 1;
            }
            RenderNodeType::TableCell(cell) if cell.clip => {
                clip = clip.min((node.bbox.x + node.bbox.width) * 75.0)
            }
            RenderNodeType::Line(line) if tables == 2 => {
                if (line.x1 - line.x2).abs() < 0.01 {
                    out.0.push(line.x1 * 75.0);
                } else {
                    out.1 = out.1.max(clip.min(line.x1.max(line.x2) * 75.0));
                }
            }
            _ => {}
        }
        for child in &node.children {
            walk(child, tables, clip, out);
        }
    }
    let mut out = (Vec::new(), 0.0, [0.0; 2]);
    walk(
        &core.build_page_render_tree(page).unwrap().root,
        0,
        f64::MAX,
        &mut out,
    );
    out.0.sort_by(f64::total_cmp);
    out.0.dedup_by(|a, b| (*a - *b).abs() < 40.0);
    out
}

#[test]
fn a_nested_table_wider_than_its_cell_keeps_its_width_and_is_cut_at_the_cell() {
    // (문서, 안쪽 표의 세로줄, 가로줄이 보이는 끝, 바깥 표와 안쪽 표의 윗줄)
    let cases: [(&str, &[f64], f64, [f64; 2]); 6] = [
        (
            "flt-105-0-0",
            &[9295.0, 19250.0, 29216.0],
            28650.0,
            [11651.0, 11939.0],
        ),
        (
            "inl-105-600-600",
            &[9895.0, 10494.0, 20449.0, 21049.0, 31015.0, 31615.0],
            29250.0,
            [11651.0, 12538.0],
        ),
        (
            "sq-150-0-600",
            &[9295.0, 9895.0, 24119.0, 24719.0, 38955.0, 39555.0],
            28650.0,
            [11651.0, 11939.0],
        ),
        (
            "flt-300-600-0",
            &[9895.0, 38355.0, 66815.0],
            29250.0,
            [11651.0, 12538.0],
        ),
        (
            "wb-flt-150",
            &[29288.0, 43513.0, 57737.0],
            48640.0,
            [11651.0, 11939.0],
        ),
        (
            "free-150-0-0",
            &[8647.0, 22872.0, 37096.0],
            37120.0,
            [14816.0, 11651.0],
        ),
    ];
    let mut wrong = Vec::new();
    for (name, lines, end, tops) in cases {
        let path = format!(
            "{}/tests/fixtures/wide_nested_table/{name}.hwpx",
            env!("CARGO_MANIFEST_DIR")
        );
        let mut core = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
        let mut check = |when: &str, core: &DocumentCore| {
            let (found, visible, top) = inner_table(core, 0);
            if found.len() != lines.len()
                || found.iter().zip(lines).any(|(a, b)| (a - b).abs() > 40.0)
                || (visible - end).abs() > 40.0
                || top.iter().zip(&tops).any(|(a, b)| (a - b).abs() > 40.0)
            {
                wrong.push(format!(
                    "{name} {when}: {found:.0?} 끝 {visible:.0} 위 {top:.0?}, 한컴 {lines:?} 끝 {end} 위 {tops:?}"
                ));
            }
        };
        check("연 뒤", &core);
        let para = (core.document().sections[0].paragraphs.iter())
            .position(|para| !para.controls.is_empty() && para.text != "TOP")
            .unwrap();
        let outer = usize::from(name.starts_with("wb"));
        let path = [(0, outer, 0), (0, 1, 0)];
        core.insert_text_in_cell_by_path(0, para, &path, 0, "가")
            .unwrap();
        core.delete_text_in_cell_by_path(0, para, &path, 0, 1)
            .unwrap();
        check("쳤다 지운 뒤", &core);
        for (format, bytes) in [
            ("HWP", core.export_hwp_native().unwrap()),
            ("HWPX", core.export_hwpx_native().unwrap()),
        ] {
            check(format, &DocumentCore::from_bytes(&bytes).unwrap());
        }
    }
    assert!(wrong.is_empty(), "{}건\n{}", wrong.len(), wrong.join("\n"));
}

/// 줄이지 않은 자리에서 글자를 누르고 캐럿을 놓고 고른다.
#[test]
fn caret_click_and_selection_follow_the_full_width() {
    let doc = rhwp::wasm_api::HwpDocument::from_bytes(
        &std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/tests/fixtures/wide_nested_table/flt-105-0-0.hwpx"
        ))
        .unwrap(),
    )
    .unwrap();
    let para = (doc.document().sections[0].paragraphs.iter())
        .position(|para| !para.controls.is_empty() && para.text != "TOP")
        .unwrap();
    let path = r#"[{"controlIndex":0,"cellIndex":0,"cellParaIndex":0},{"controlIndex":0,"cellIndex":1,"cellParaIndex":0}]"#;
    let json = |text: String| serde_json::from_str::<serde_json::Value>(&text).unwrap();
    // 둘째 안쪽 칸의 왼쪽 테두리 19250에 안 여백 510을 더한 자리에서 글이 시작한다.
    let left = (19250.0 + 510.0) / 75.0;
    let caret = json(
        doc.get_cursor_rect_by_path(0, para as u32, path, 0)
            .unwrap(),
    );
    assert!(
        (caret["x"].as_f64().unwrap() - left).abs() < 0.6,
        "{caret} {left}"
    );
    let middle = caret["y"].as_f64().unwrap() + caret["height"].as_f64().unwrap() / 2.0;
    // 10pt 한글 넷째 글자의 가운데다.
    let hit = json(
        doc.hit_test_native(0, left + 3.3 * 1000.0 / 75.0, middle)
            .unwrap(),
    );
    assert_eq!(
        hit["cellPath"],
        serde_json::from_str::<serde_json::Value>(path).unwrap(),
        "{hit}"
    );
    assert_eq!(hit["charOffset"], 3, "{hit}");
    let rects = json(
        doc.get_selection_rects_in_cell_by_path(0, para as u32, path, 0, 1, 0, 4)
            .unwrap(),
    );
    let rect = &rects[0];
    assert!(
        (rect["x"].as_f64().unwrap() - left - 1000.0 / 75.0).abs() < 1.0
            && (rect["width"].as_f64().unwrap() - 3000.0 / 75.0).abs() < 1.5,
        "{rects}"
    );
}

/// 앞에 줄이 늘어도 칸을 떠난 표는 바깥 문단 위끝에, 바깥 표는 그 아래에 놓인다.
#[test]
fn a_free_nested_table_keeps_pushing_the_outer_table_after_an_edit() {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/wide_nested_table/free-150-0-0.hwpx"
    ))
    .unwrap();
    let mut core = DocumentCore::from_bytes(&bytes).unwrap();
    core.split_paragraph_native(0, 0, 0, None).unwrap();
    for (when, core) in [
        ("나눈 뒤", &core),
        (
            "HWPX",
            &DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap(),
        ),
    ] {
        let (.., tops) = inner_table(core, 0);
        assert!(
            (tops[0] - 16416.0).abs() < 40.0 && (tops[1] - 13251.0).abs() < 40.0,
            "{when}: {tops:?}"
        );
    }
}

/// 그린 차례대로 표의 (왼쪽, 위, 아래), 글의 (내용, 위, 아래)(HWPUNIT). `only_header`는 머리말만 본다.
type Drawn = (Vec<[f64; 3]>, Vec<(String, f64, f64)>);
fn drawn(core: &DocumentCore, page: u32, only_header: bool) -> Drawn {
    fn walk(node: &RenderNode, inside: bool, out: &mut Drawn) {
        let inside = inside || matches!(node.node_type, RenderNodeType::Header);
        let (top, bottom) = (node.bbox.y * 75.0, (node.bbox.y + node.bbox.height) * 75.0);
        match &node.node_type {
            RenderNodeType::Table(_) if inside => out.0.push([node.bbox.x * 75.0, top, bottom]),
            RenderNodeType::TextRun(run) if inside => out.1.push((run.text.clone(), top, bottom)),
            _ => {}
        }
        for child in &node.children {
            walk(child, inside, out);
        }
    }
    let mut out = (Vec::new(), Vec::new());
    let tree = core.build_page_render_tree(page).unwrap();
    walk(&tree.root, !only_header, &mut out);
    out
}

fn free_table_document() -> (DocumentCore, usize) {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/wide_nested_table/free-150-0-0.hwpx"
    ))
    .unwrap();
    let core = DocumentCore::from_bytes(&bytes).unwrap();
    let para = (core.document().sections[0].paragraphs.iter())
        .position(|para| !para.controls.is_empty() && para.text != "TOP")
        .unwrap();
    (core, para)
}

fn with_reopened(core: &DocumentCore, mut check: impl FnMut(&str, &DocumentCore)) {
    check("고친 뒤", core);
    for (format, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        check(format, &DocumentCore::from_bytes(&bytes).unwrap());
    }
}

/// 바깥 표 앞에 글이 있어도 칸을 떠난 표는 문단 위끝에 남고, 글과 바깥 표가 함께 그 아래로 내려간다.
#[test]
fn a_free_nested_table_does_not_cover_text_typed_before_the_outer_table() {
    for text in ["가", "바깥 표 앞에 친 글"] {
        let (mut core, para) = free_table_document();
        core.insert_text_native(0, para, 0, text).unwrap();
        with_reopened(&core, |when, core| {
            let (tables, texts) = drawn(core, 0, false);
            let (outer, inner) = (tables[0], tables[1]);
            let typed = texts.iter().find(|run| run.0.contains(text)).unwrap();
            assert!(
                (inner[1] - 11651.0).abs() < 40.0
                    && typed.1 > inner[2] - 40.0
                    && outer[1] > inner[2] - 40.0,
                "{text} {when}: 안쪽 {inner:?}, 바깥 {outer:?}, 글 {typed:?}"
            );
        });
    }
}

/// 바깥 표가 다음 쪽으로 넘어가면 떠난 표도 그 쪽 위끝으로 가고 바깥 표를 다시 민다.
#[test]
fn a_free_nested_table_pushes_the_outer_table_on_the_next_page() {
    let (mut core, para) = free_table_document();
    let next_page = (0..60).find(|_| {
        core.split_paragraph_native(0, 0, 0, None).unwrap();
        drawn(&core, 0, false).0.is_empty()
    });
    assert!(next_page.is_some() && para > 0);
    with_reopened(&core, |when, core| {
        let (.., tops) = inner_table(core, 1);
        assert!(
            (tops[0] - 13216.0).abs() < 40.0 && (tops[1] - 10051.0).abs() < 40.0,
            "{when}: {tops:?}"
        );
    });
}

/// 머리말은 떠난 표로 줄을 밀지 않는다. 떠난 표를 위로 올려 앞의 글을 덮지 않는다.
#[test]
fn a_free_nested_table_in_a_header_does_not_cover_the_header_text() {
    let (mut core, para) = free_table_document();
    core.create_header_footer_native(0, true, 0).unwrap();
    core.insert_text_in_header_footer_native(0, true, 0, 0, 0, "머리말 글")
        .unwrap();
    let host = core.document().sections[0].paragraphs[para].clone();
    (core.document_mut().sections[0].paragraphs.iter_mut())
        .flat_map(|para| &mut para.controls)
        .find_map(|control| match control {
            Control::Header(header) => Some(header),
            _ => None,
        })
        .unwrap()
        .paragraphs
        .push(host);
    let core = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    let (tables, texts) = drawn(&core, 0, true);
    let text = texts.iter().find(|run| run.0.contains("머리말")).unwrap();
    assert_eq!(tables.len(), 2);
    assert!(
        tables.iter().all(|table| table[1] > text.2 - 40.0),
        "{tables:?} {text:?}"
    );
}

/// 한컴이 바꿔 저장한 HWP3 표와 붙인 표는 모두 `flowWithText=1`이다. 떠 있게 바꿔도 칸 안에 남는다.
#[test]
fn hwp3_and_pasted_tables_stay_in_their_cell_when_they_start_floating() {
    let first_table = |core: &DocumentCore, para: usize, path: &[(usize, usize, usize)]| {
        let mut cell = &core.document().sections[0].paragraphs[para];
        for &(control, index, inner) in path {
            let Control::Table(table) = &cell.controls[control] else {
                panic!("{path:?}에 표가 없다");
            };
            cell = &table.cells[index].paragraphs[inner];
        }
        (cell.controls.iter().enumerate()).find_map(|(index, control)| match control {
            Control::Table(table) => Some((index, table.common.flow_with_text)),
            _ => None,
        })
    };

    let bytes = std::fs::read("samples/issue1892_hwp3_drawing_group_roundtrip.hwp").unwrap();
    let mut core = DocumentCore::from_bytes(&bytes).unwrap();
    let (index, flow) = first_table(&core, 2, &[(3, 55, 3)]).unwrap();
    assert!(flow);
    assert_eq!(core.page_count(), 2);
    let path = [(3, 55, 3), (index, 0, 0)];
    core.set_table_properties_by_path_native(0, 2, &path, r#"{"treatAsChar":false}"#)
        .unwrap();
    assert_eq!(core.page_count(), 2);

    let (mut core, para) = free_table_document();
    let html = "<table><tr><td>붙인 표</td></tr></table>";
    core.paste_html_in_cell_by_path_native(0, para, &[(0, 1, 0)], 0, html)
        .unwrap();
    let (at, index, flow) = (0..)
        .find_map(|at| first_table(&core, para, &[(0, 1, at)]).map(|(i, flow)| (at, i, flow)))
        .unwrap();
    assert!(flow);
    let path = [(0, 1, at), (index, 0, 0)];
    let floating = r#"{"treatAsChar":false,"vertRelTo":"Para"}"#;
    core.set_table_properties_by_path_native(0, para, &path, floating)
        .unwrap();
    let (tables, texts) = drawn(&core, 0, false);
    let pasted = texts.iter().find(|run| run.0.contains("붙인")).unwrap();
    assert!(
        pasted.1 > tables[0][1] && pasted.2 < tables[0][2],
        "{tables:?} {pasted:?}"
    );
}

/// 견본 3·4쪽의 너비 48308인 안쪽 표를 너비 47487인 칸에서 줄이지 않고 칸의 테두리에서 자른다.
#[test]
fn a_divided_wide_nested_table_keeps_its_width_and_is_cut_at_the_cell() {
    fn walk(node: &RenderNode, tables: usize, clip: f64, out: &mut Vec<(f64, f64, f64)>) {
        let (mut tables, mut clip) = (tables, clip);
        match &node.node_type {
            RenderNodeType::Table(_) => {
                if tables == 1 && node.bbox.width * 75.0 > 40000.0 {
                    out.push((node.bbox.x, node.bbox.width, clip));
                }
                tables += 1;
            }
            RenderNodeType::TableCell(cell) if cell.clip => {
                clip = clip.min(node.bbox.x + node.bbox.width)
            }
            _ => {}
        }
        for child in &node.children {
            walk(child, tables, clip, out);
        }
    }
    fn outer_right(node: &RenderNode) -> Option<f64> {
        if matches!(node.node_type, RenderNodeType::Table(_)) {
            return Some(node.bbox.x + node.bbox.width);
        }
        node.children.iter().find_map(outer_right)
    }
    let bytes = std::fs::read("samples/nested-rowspan-edit/cell-spacing-600.hwp").unwrap();
    let core = DocumentCore::from_bytes(&bytes).unwrap();
    for page in [2, 3] {
        let tree = core.build_page_render_tree(page).unwrap();
        let mut found = Vec::new();
        walk(&tree.root, 0, f64::MAX, &mut found);
        let right = outer_right(&tree.root).unwrap();
        assert!(!found.is_empty(), "{page}쪽에 안쪽 표가 없다");
        for (x, width, clip) in found {
            assert!(
                (width * 75.0 - 48308.0).abs() < 40.0,
                "{page}: 너비 {width}"
            );
            assert!(
                x + width > right + 2.0,
                "{page}: 표 {x}+{width}, 바깥 {right}"
            );
            assert!(
                (clip - right).abs() < 1.0,
                "{page}: 자른 자리 {clip}, 바깥 {right}"
            );
        }
    }
}
