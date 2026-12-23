//! 칸 안의 개체를 지우면 바깥 표가 바로 낮아진다. 자란 높이가 남으면 그 칸을 다시 고칠 때까지 보이고 그대로 저장된다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;

const LONG: &str = "칸 너비를 넘어 여러 줄이 되는 글입니다. 표가 이 글만큼 자랍니다. ";
type Path = Vec<(usize, usize, usize)>;

fn paragraphs(list: &[Paragraph], out: &mut Vec<String>) {
    for (index, para) in list.iter().enumerate() {
        let lines: Vec<_> = (para.line_segs.iter())
            .map(|line| (line.text_start, line.vertical_pos, line.line_height))
            .collect();
        out.push(format!("{index} {:?} {lines:?}", para.text));
        for control in &para.controls {
            if let Control::Table(table) = control {
                out.push(format!("표 {}", table.common.height));
                for cell in &table.cells {
                    paragraphs(&cell.paragraphs, out);
                }
            }
        }
    }
}

/// 표 높이, 모든 줄의 자리, 쪽 수.
fn state(doc: &DocumentCore) -> Vec<String> {
    let mut out = vec![format!("쪽 {}", doc.page_count())];
    for section in &doc.document().sections {
        paragraphs(&section.paragraphs, &mut out);
    }
    out
}

/// 쪽에 그린 바깥 표의 높이 합(px).
fn drawn(doc: &DocumentCore) -> f64 {
    let layouts = (0..doc.page_count()).map(|page| {
        let layout = doc.get_page_control_layout_native(page).unwrap();
        serde_json::from_str::<serde_json::Value>(&layout).unwrap()
    });
    layouts
        .flat_map(|layout| layout["controls"].as_array().unwrap().clone())
        .filter(|control| control["type"] == "table" && control.get("cellPath").is_none())
        .map(|control| control["h"].as_f64().unwrap())
        .sum()
}

/// 경로의 칸에 든 문단들.
fn cell<'a>(doc: &'a DocumentCore, host: usize, path: &Path) -> &'a [Paragraph] {
    let mut list = doc.document().sections[0].paragraphs.as_slice();
    let mut at = host;
    for &(control, index, para) in path {
        let Control::Table(table) = &list[at].controls[control] else {
            unreachable!()
        };
        list = &table.cells[index].paragraphs;
        at = para;
    }
    list
}

fn tables(paras: &[Paragraph]) -> Vec<(usize, usize)> {
    (paras.iter().enumerate())
        .flat_map(|(para, p)| {
            (p.controls.iter().enumerate())
                .filter(|(_, c)| matches!(c, Control::Table(_)))
                .map(move |(control, _)| (para, control))
        })
        .collect()
}

/// 바깥 표가 놓인 본문 문단과, 겹친 표의 경로(가장 안쪽 칸까지).
fn subject(outer_inline: bool, inner_inline: bool, depth: usize) -> (DocumentCore, usize, Path) {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.split_paragraph_native(0, 0, 0, None).unwrap();
    doc.insert_text_native(0, 1, 0, "표 아래 글").unwrap();
    doc.create_table_ex_native(0, 0, 0, 2, 2, outer_inline, Some(&[20000, 20000]), None)
        .unwrap();
    let (host, control) = tables(&doc.document().sections[0].paragraphs)[0];
    let mut path = vec![(control, 1, 0)];
    for _ in 1..depth {
        doc.create_table_in_cell_by_path_native(0, host, &path, 0, 1, 2, None, None, inner_inline)
            .unwrap();
        let (para, control) = tables(cell(&doc, host, &path))[0];
        path.last_mut().unwrap().2 = para;
        path.push((control, 0, 0));
    }
    doc.insert_text_in_cell_by_path(0, host, &path, 0, &LONG.repeat(6))
        .unwrap();
    (doc, host, path)
}

#[test]
fn removing_a_table_from_a_cell_sizes_the_outer_table_at_once() {
    let mut wrong = Vec::new();
    let mut unsaved = 0.0;
    for depth in [2, 3] {
        for outer_inline in [true, false] {
            for inner_inline in [true, false] {
                for (way, source) in [
                    ("조판 부호 지우기", 0),
                    ("조판 부호 지우기", 1),
                    ("조판 부호 지우기", 2),
                    ("표 지우기", 0),
                    ("표 지우기", 1),
                    ("표 지우기", 2),
                ] {
                    let name = format!(
                        "{depth}겹 바깥 글자처럼 {outer_inline} 안 글자처럼 {inner_inline} {way} {source}"
                    );
                    let (mut doc, host, path) = subject(outer_inline, inner_inline, depth);
                    // 저장하지 않은 문서와 HWP·HWPX를 다시 연 문서.
                    let bytes = match source {
                        0 => None,
                        1 => Some(doc.export_hwp_native().unwrap()),
                        _ => Some(doc.export_hwpx_native().unwrap()),
                    };
                    if let Some(bytes) = bytes {
                        doc = DocumentCore::from_bytes(&bytes).unwrap();
                    }
                    let grown = state(&doc);
                    let mut owner = path[..depth - 1].to_vec();
                    match way {
                        "조판 부호 지우기" => {
                            doc.erase_control_codes_native(&["표".into()], Some(&[depth - 1]))
                                .unwrap();
                        }
                        _ => {
                            let steps: Vec<_> = (owner.iter())
                                .map(|(control, cell, para)| {
                                    serde_json::json!({"controlIndex": control, "cellIndex": cell, "cellParaIndex": para})
                                })
                                .collect();
                            doc.delete_cell_table_control_by_path_native(
                                0,
                                host,
                                &serde_json::to_string(&steps).unwrap(),
                                path[depth - 1].0,
                            )
                            .unwrap();
                        }
                    }
                    let shown = state(&doc);
                    // 저장하지 않은 문서와 같은 높이로 그린다. 불러온 줄과 새로 짠 줄은 조금 다르다.
                    let height = drawn(&doc);
                    if source == 0 {
                        unsaved = height;
                    } else if (height - unsaved).abs() > 2.0 {
                        wrong.push(format!("{name}: 그린 높이 {height} != {unsaved}"));
                    }
                    // 그 칸을 한 번 더 고친 문서가 바른 높이를 준다.
                    owner.last_mut().unwrap().2 = 0;
                    doc.insert_text_in_cell_by_path(0, host, &owner, 0, "가")
                        .unwrap();
                    doc.delete_text_in_cell_by_path(0, host, &owner, 0, 1)
                        .unwrap();
                    let settled = state(&doc);
                    if shown != settled || shown[..] == grown[..] {
                        let first = shown.iter().zip(&settled).find(|(a, b)| a != b);
                        wrong.push(format!("{name}: {first:?}"));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
