//! 칸을 한 번씩 고칠 때와 한 번에 묶어 고칠 때 표 높이가 같고, 고친 행이 글을 다 담는지 본다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::table::Table;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

type Path = [(usize, usize, usize)];

fn table_at<'a>(core: &'a DocumentCore, para: usize, path: &Path) -> &'a Table {
    let mut para = &core.document().sections[0].paragraphs[para];
    for (depth, &(control, cell, inner)) in path.iter().enumerate() {
        let Control::Table(table) = &para.controls[control] else {
            panic!("표가 아니다");
        };
        if depth + 1 == path.len() {
            return table;
        }
        para = &table.cells[cell].paragraphs[inner];
    }
    unreachable!()
}

/// 문서의 첫 표 자리.
fn first_table(core: &DocumentCore) -> (usize, usize) {
    let mut paras = core.document().sections[0].paragraphs.iter().enumerate();
    paras
        .find_map(|(para, host)| {
            let table = |c: &Control| matches!(c, Control::Table(_));
            Some((para, host.controls.iter().position(table)?))
        })
        .unwrap()
}

/// 그 표의 (행 높이의 합, 칸 아래로 넘친 글의 최대 높이). 둘 다 px이다.
fn drawn(core: &DocumentCore, para: usize, control: usize) -> (f64, f64) {
    fn walk(node: &RenderNode, inside: bool, at: (usize, usize), out: &mut (f64, f64)) {
        let mut inside = inside;
        match &node.node_type {
            RenderNodeType::Table(table) if table.cell_context.is_none() => {
                inside = (table.para_index, table.control_index) == (Some(at.0), Some(at.1));
                if inside {
                    out.0 += node.bbox.height;
                }
            }
            RenderNodeType::TableCell(_) if inside => {
                let end = node.bbox.y + node.bbox.height;
                for line in &node.children {
                    if matches!(line.node_type, RenderNodeType::TextLine(_)) {
                        out.1 = out.1.max(line.bbox.y + line.bbox.height - end);
                    }
                }
            }
            _ => {}
        }
        for child in &node.children {
            walk(child, inside, at, out);
        }
    }
    let mut out = (0.0, 0.0);
    for page in 0..core.page_count() {
        let tree = core.build_page_render_tree(page).unwrap();
        walk(&tree.root, false, (para, control), &mut out);
    }
    out
}

fn enter(core: &mut DocumentCore, para: usize, path: &Path) {
    core.split_paragraph_in_cell_by_path(0, para, path, 0, None)
        .unwrap();
}

fn reopened(core: &DocumentCore) -> [(&'static str, DocumentCore); 2] {
    [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ]
    .map(|(format, bytes)| (format, DocumentCore::from_bytes(&bytes).unwrap()))
}

/// 높이 2162인 행 5개의 표. 표 높이는 행과 간격의 합보다 `short`만큼 낮게 적는다.
fn five_rows(inline: bool, spacing: i16, short: u32) -> Vec<u8> {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "뒤 문단").unwrap();
    core.split_paragraph_native(0, 0, 0, None).unwrap();
    core.create_table_ex_native(0, 0, 0, 5, 2, inline, Some(&[9000, 9000]), None)
        .unwrap();
    let mut core = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    let (para, control) = first_table(&core);
    if spacing > 0 {
        let spacing = format!("{{\"cellSpacing\":{spacing}}}");
        core.set_table_properties_native(0, para, control, &spacing)
            .unwrap();
    }
    for cell in 0..10 {
        core.set_cell_properties_native(0, para, control, cell, "{\"height\":2162}")
            .unwrap();
    }
    let mut document = core.document().clone();
    let Control::Table(table) = &mut document.sections[0].paragraphs[para].controls[control] else {
        unreachable!()
    };
    table.common.height -= short;
    rhwp::serializer::hwpx::serialize_hwpx(&document).unwrap()
}

/// 첫 칸에 Enter를 `times`번 누른 표의 높이(HWPUNIT). 빈 줄 하나는 1600이고 칸 여백은 위아래 282다.
fn expected(times: u32, spacing: u32) -> u32 {
    (1000 + times * 1600 + 282).max(2162) + 4 * 2162 + 6 * spacing
}

#[test]
fn each_enter_grows_the_table_as_much_as_a_batch_does() {
    for (inline, spacing, short) in [
        (true, 0, 0),
        (true, 283, 0),
        (true, 0, 600),
        (false, 0, 0),
        (false, 283, 0),
    ] {
        let hwpx = five_rows(inline, spacing, short);
        let hwp = DocumentCore::from_bytes(&hwpx)
            .unwrap()
            .export_hwp_native()
            .unwrap();
        for (source, bytes) in [("HWPX", &hwpx), ("HWP", &hwp)] {
            let open = || DocumentCore::from_bytes(bytes).unwrap();
            let mut core = open();
            let (para, control) = first_table(&core);
            let path = [(control, 0, 0)];
            let start = drawn(&core, para, control).0;
            let height = |case: &str, core: &DocumentCore, times: u32| {
                let case = format!("{source} 글자처럼 {inline} 간격 {spacing} -{short} {case}");
                let outer = 2 * u32::from(spacing.unsigned_abs());
                let want = f64::from(expected(times, spacing as u32)) / 75.0;
                let (drawn, over) = drawn(core, para, control);
                assert!(
                    (drawn - want).abs() < 1.0 || (drawn - want).abs() < f64::from(outer) / 75.0 + 1.0 && outer > 0,
                    "{case}: 그린 높이 {drawn:.1}, 기대 {want:.1}"
                );
                assert!(over < 1.0, "{case}: 글이 {over:.1}px 넘친다");
            };
            for times in 1..=9 {
                enter(&mut core, para, &path);
                height(&format!("Enter {times}"), &core, times);
                for (format, saved) in reopened(&core) {
                    height(&format!("Enter {times} {format} 다시 열기"), &saved, times);
                }
                let mut batch = open();
                batch.begin_batch_native().unwrap();
                for _ in 0..times {
                    enter(&mut batch, para, &path);
                }
                batch.end_batch_native().unwrap();
                height(&format!("묶어서 Enter {times}"), &batch, times);
            }
            for times in (1..9).rev() {
                core.merge_paragraph_in_cell_by_path(0, para, &[(control, 0, 1)])
                    .unwrap();
                height(&format!("Backspace {times}"), &core, times);
            }
            core.merge_paragraph_in_cell_by_path(0, para, &[(control, 0, 1)])
                .unwrap();
            let end = drawn(&core, para, control).0;
            let grown = f64::from(short) / 75.0;
            assert!(end - start < grown + 1.0 && end > start - 1.0, "{source}: {start} → {end}");
        }
    }
}
