//! 고정형: 붙인 HTML 표의 표 단위 배경은 비어 있고, 색 있는 칸만 칠한다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::style::FillType;
use rhwp::model::table::Table;

const RED: u32 = 0x0000FF;
const GREEN: u32 = 0x00FF00;
const BLUE: u32 = 0xFF0000;

fn blank() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().expect("blank document");
    core
}

/// 바탕색이 있는 정의가 이미 앞자리를 차지한 문서. 첫 표를 붙인 뒤 지워 정의만 남긴다.
fn with_coloured_fills() -> DocumentCore {
    let mut core = blank();
    core.paste_html_native(
        0,
        0,
        0,
        r#"<table border="1"><tr><td style="background-color:#0000ff">가</td><td style="background-color:#00ff00">나</td></tr></table>"#,
    )
    .expect("coloured table");
    let (para, control) = core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(para, paragraph)| {
            let mut controls = paragraph.controls.iter();
            controls
                .position(|control| matches!(control, Control::Table(_)))
                .map(|control| (para, control))
        })
        .expect("coloured table position");
    core.delete_table_control_native(0, para, control)
        .expect("delete coloured table");
    core
}

fn tables(paragraphs: &[Paragraph]) -> Vec<&Table> {
    paragraphs
        .iter()
        .flat_map(|para| &para.controls)
        .filter_map(|control| match control {
            Control::Table(table) => Some(table.as_ref()),
            _ => None,
        })
        .flat_map(|table| {
            let inner = table.cells.iter().flat_map(|cell| tables(&cell.paragraphs));
            std::iter::once(table).chain(inner).collect::<Vec<_>>()
        })
        .collect()
}

/// 정의가 칠하는 바탕색. 면 색 없음(상위 바이트가 0이 아님)은 칠하지 않는 것이다.
fn painted(core: &DocumentCore, id: u16) -> Option<u32> {
    let fill = &core.document().doc_info.border_fills[usize::from(id) - 1].fill;
    assert!(matches!(fill.fill_type, FillType::None | FillType::Solid));
    fill.solid
        .map(|solid| solid.background_color)
        .filter(|color| color >> 24 == 0)
}

/// 표마다 (표 바탕색, 칸마다 바탕색)
fn paint(core: &DocumentCore) -> Vec<(Option<u32>, Vec<Option<u32>>)> {
    tables(&core.document().sections[0].paragraphs)
        .into_iter()
        .map(|table| {
            let cells = table.cells.iter();
            (
                painted(core, table.border_fill_id),
                cells
                    .map(|cell| painted(core, cell.border_fill_id))
                    .collect(),
            )
        })
        .collect()
}

#[test]
fn pasted_table_paints_only_its_coloured_cells() {
    let first_cell = r#"<tr><td style="background-color:#ff0000">가</td><td>나</td></tr><tr><td>다</td><td>라</td></tr>"#;
    let header_row = r#"<tr><th style="background-color:#00ff00">가</th><th style="background-color:#00ff00">나</th></tr><tr><td>다</td><td>라</td></tr>"#;
    let plain = "<tr><td>가</td><td>나</td></tr>";
    let nested = format!(
        r#"<tr><td style="background-color:#0000ff">가</td><td><table border="1">{first_cell}</table></td></tr>"#
    );
    let first = vec![Some(RED), None, None, None];
    let cases = [
        (first_cell.to_string(), vec![first.clone()]),
        (
            header_row.to_string(),
            vec![vec![Some(GREEN), Some(GREEN), None, None]],
        ),
        (plain.to_string(), vec![vec![None, None]]),
        (nested, vec![vec![Some(BLUE), None], first]),
    ];
    for (start, make) in [
        ("새 문서", blank as fn() -> DocumentCore),
        ("색 정의가 있는 문서", with_coloured_fills),
    ] {
        for border in [r#" border="1""#, ""] {
            for (rows, cells) in &cases {
                let case = format!("{start} / <table{border}>{rows}");
                let expected: Vec<_> = cells.iter().map(|cells| (None, cells.clone())).collect();
                let mut core = make();
                core.paste_html_native(0, 0, 0, &format!("<table{border}>{rows}</table>"))
                    .expect("HTML paste");
                assert_eq!(paint(&core), expected, "붙인 직후: {case}");
                for (format, bytes) in [
                    ("HWPX", core.export_hwpx_native().expect("HWPX")),
                    ("HWP", core.export_hwp_with_adapter().expect("HWP")),
                ] {
                    let reopened = DocumentCore::from_bytes(&bytes).expect("reopen");
                    assert_eq!(paint(&reopened), expected, "{format} 다시 열기: {case}");
                }
            }
        }
    }
}

/// 표 만들기도 같은 정의를 고른다. 색 있는 실선 칸이 먼저 있어도 새 표는 비어 있다.
#[test]
fn created_table_does_not_take_a_coloured_cell_definition() {
    let empty = vec![(None, vec![None; 4])];
    let mut block = with_coloured_fills();
    block.create_table_native(0, 0, 0, 2, 2).expect("표 만들기");
    assert_eq!(paint(&block), empty);

    let mut inline = with_coloured_fills();
    inline
        .create_table_ex_native(0, 0, 0, 2, 2, true, None, None)
        .expect("글자처럼 취급하는 표 만들기");
    assert_eq!(paint(&inline), empty);
}
