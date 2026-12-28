//! 고정형: 붙인 표와 새 표가 문서의 다른 테두리 정의를 빌려 없던 선을 긋거나 쪽 나눔을 바꾸지 않는다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::style::{BorderFill, BorderLine, BorderLineType, DiagonalLine};
use rhwp::model::table::Table;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

const RED: u32 = 0x0000FF;
const SPACED: &str = "border-collapse:separate;border-spacing:6px";
const CELL: &str = "border:1px solid #000000";

fn blank() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().expect("blank document");
    core
}

fn blank_with(attr: u16) -> DocumentCore {
    let mut core = blank();
    let fills = &mut core.document_mut().doc_info.border_fills;
    assert_eq!(fills.len(), 2, "새 문서의 정의 수");
    fills.push(BorderFill {
        raw_data: None,
        attr,
        borders: [BorderLine {
            line_type: BorderLineType::Solid,
            width: 9,
            color: RED,
        }; 4],
        diagonal: DiagonalLine {
            diagonal_type: 1,
            width: 1,
            color: 0x00FF00,
        },
        center_line: Default::default(),
        fill: Default::default(),
        three_d: false,
        break_cell_separate_line: false,
    });
    core
}

/// 3번 정의가 굵은 빨간 실선인 문서
fn with_red_lines() -> DocumentCore {
    blank_with(0)
}

/// 3번 정의가 대각선까지 있는 굵은 빨간 실선인 문서
fn with_red_diagonal() -> DocumentCore {
    blank_with(0b010 << 2)
}

const STARTS: [(&str, fn() -> DocumentCore); 2] =
    [("새 문서", blank), ("3번이 빨간 실선", with_red_lines)];

fn paste(mut core: DocumentCore, html: &str) -> DocumentCore {
    core.paste_html_native(0, 0, 0, html).expect("HTML paste");
    core
}

fn table_at(core: &DocumentCore) -> (usize, usize, &Table) {
    core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(para, paragraph)| {
            let mut controls = paragraph.controls.iter().enumerate();
            controls.find_map(|(index, control)| match control {
                Control::Table(table) => Some((para, index, table.as_ref())),
                _ => None,
            })
        })
        .expect("table")
}

/// 쪽마다 그은 선 (색, x1, y1, x2, y2)
fn lines(core: &DocumentCore) -> Vec<Vec<(u32, [f64; 4])>> {
    fn walk(node: &RenderNode, out: &mut Vec<(u32, [f64; 4])>) {
        if let RenderNodeType::Line(line) = &node.node_type {
            out.push((line.style.color, [line.x1, line.y1, line.x2, line.y2]));
        }
        node.children.iter().for_each(|child| walk(child, out));
    }
    (0..core.page_count())
        .map(|page| {
            let mut out = Vec::new();
            walk(
                &core.build_page_render_tree(page).expect("page").root,
                &mut out,
            );
            out
        })
        .collect()
}

fn reopened(core: &DocumentCore) -> [(&'static str, DocumentCore); 2] {
    [
        ("HWPX", core.export_hwpx_native().expect("HWPX")),
        ("HWP", core.export_hwp_with_adapter().expect("HWP")),
    ]
    .map(|(name, bytes)| (name, DocumentCore::from_bytes(&bytes).expect("reopen")))
}

fn assert_no_lines(core: &DocumentCore, case: &str) {
    for (page, drawn) in lines(core).iter().enumerate() {
        assert!(drawn.is_empty(), "{case}, {page}쪽: {drawn:?}");
    }
}

#[test]
fn borderless_table_with_cell_spacing_draws_no_frame() {
    let plain = "<tr><td>a</td><td>b</td></tr><tr><td>c</td><td>d</td></tr>";
    let long: String = (0..90)
        .map(|row| format!("<tr><td>{row}</td><td>b</td></tr>"))
        .collect();
    let cases = [
        ("빈 표", plain.to_string()),
        (
            "색 칸 하나",
            plain.replacen("<td>", r#"<td style="background-color:#ff0000">"#, 1),
        ),
        (
            "중첩",
            format!(r#"<tr><td>a</td><td><table style="{SPACED}">{plain}</table></td></tr>"#),
        ),
        ("90행", long),
    ];
    for (start, make) in STARTS {
        for (name, rows) in &cases {
            let case = format!("{start} / {name}");
            let mut core = paste(
                make(),
                &format!(r#"<table style="{SPACED}">{rows}</table>"#),
            );
            let (para, control, table) = table_at(&core);
            assert!(table.cell_spacing > 0, "{case}");
            assert_no_lines(&core, &case);
            for (format, saved) in reopened(&core) {
                assert_no_lines(&saved, &format!("{case} / {format}"));
            }
            let html = core
                .export_control_html_native(0, para, &[], control)
                .expect("copy as HTML");
            assert_no_lines(&paste(make(), &html), &format!("{case} / 다시 붙임"));
            if *name == "90행" {
                core.set_table_properties_native(
                    0,
                    para,
                    control,
                    r#"{"treatAsChar":false,"pageBreak":2}"#,
                )
                .expect("split");
                assert!(core.page_count() > 1, "{case}: 여러 쪽");
                assert_no_lines(&core, &format!("{case} / 나눈 표"));
            }
        }
        // 간격 없이 붙인 뒤 표 속성에서 간격을 준다.
        let mut core = paste(make(), &format!("<table>{plain}</table>"));
        let (para, control, _) = table_at(&core);
        core.set_table_properties_native(0, para, control, r#"{"cellSpacing":600}"#)
            .expect("cell spacing");
        assert_no_lines(&core, &format!("{start} / 나중에 준 간격"));
    }
}

#[test]
fn spaced_table_keeps_a_plain_frame_only_when_every_cell_is_boxed() {
    for (start, make) in STARTS {
        let boxed = format!(
            r#"<table style="{SPACED}"><tr><td style="{CELL}">a</td><td style="{CELL}">b</td></tr></table>"#
        );
        // 칸 둘과 표 틀이 네 변씩이다.
        let drawn = lines(&paste(make(), &boxed)).concat();
        assert_eq!(drawn.len(), 12, "{start}: {drawn:?}");
        assert!(drawn.iter().all(|line| line.0 == 0), "{start}: {drawn:?}");

        let one = format!(
            r#"<table style="{SPACED}"><tr><td style="{CELL}">a</td><td>b</td></tr></table>"#
        );
        let drawn = lines(&paste(make(), &one)).concat();
        assert_eq!(drawn.len(), 4, "{start}: {drawn:?}");
    }
}

/// 쪽을 넘는 병합 칸의 잘린 변은 표 정의로 긋는다. 선 있는 칸이 하나라도 있으면 그 변이 있어야 한다.
#[test]
fn partly_lined_table_keeps_a_plain_line_for_cut_edges() {
    let html = format!(
        r#"<table><tr><td></td><td style="{CELL}">b</td></tr><tr><td>c</td><td>d</td></tr></table>"#
    );
    for (start, make) in STARTS {
        let core = paste(make(), &html);
        let id = usize::from(table_at(&core).2.border_fill_id);
        for line in core.document().doc_info.border_fills[id - 1].borders {
            assert_eq!(
                (line.line_type, line.width, line.color),
                (BorderLineType::Solid, 1, 0),
                "{start}"
            );
        }
    }
}

fn wrapped(rows: &str, border: &str) -> String {
    format!("<table><tr><td><table{border}>{rows}</table></td></tr></table>")
}

fn split_outer(core: &mut DocumentCore) {
    let (para, control, _) = table_at(core);
    core.set_table_properties_native(0, para, control, r#"{"treatAsChar":false,"pageBreak":2}"#)
        .expect("split outer table");
}

#[test]
fn borderless_wrapper_still_splits_its_long_table() {
    for (start, make) in STARTS {
        for span in [1usize, 7, 40, 120] {
            let rows: String = (0..120)
                .map(|row| {
                    let head = if row % span == 0 {
                        format!(r#"<td rowspan="{}">{row}</td>"#, span.min(120 - row))
                    } else {
                        String::new()
                    };
                    format!("<tr>{head}<td>b{row}</td></tr>")
                })
                .collect();
            let mut core = paste(make(), &wrapped(&rows, r#" border="1""#));
            split_outer(&mut core);
            assert_eq!(core.page_count(), 3, "{start} / rowspan {span}");
            for (page, drawn) in lines(&core).iter().enumerate() {
                let bottom = drawn.iter().map(|line| line.1[3]).fold(0.0, f64::max);
                eprintln!("{start} span {span} page {page} bottom {bottom:.2}");
                assert!(
                    bottom < 1123.0,
                    "{start} / rowspan {span} / {page}쪽: {bottom}"
                );
            }
        }
    }
}

/// 안쪽 표도 떠 있으면 앞 두 쪽의 자른 선이 본문 끝에 붙는다.
#[test]
fn borderless_wrapper_does_not_move_the_cut_line() {
    let rows: String = (0..120)
        .map(|row| format!("<tr><td>{row}</td><td>b</td></tr>"))
        .collect();
    for (start, make) in STARTS {
        let mut core = paste(make(), &wrapped(&rows, r#" border="1""#));
        split_outer(&mut core);
        let (para, control, outer) = table_at(&core);
        let (inner_para, inner_control) = outer.cells[0]
            .paragraphs
            .iter()
            .enumerate()
            .find_map(|(para, paragraph)| {
                let mut controls = paragraph.controls.iter();
                controls
                    .position(|control| matches!(control, Control::Table(_)))
                    .map(|control| (para, control))
            })
            .expect("inner table");
        core.set_table_properties_by_path_native(
            0,
            para,
            &[(control, 0, inner_para), (inner_control, 0, 0)],
            r#"{"treatAsChar":false,"pageBreak":2}"#,
        )
        .expect("split inner table");
        let bottoms: Vec<f64> = lines(&core)
            .iter()
            .map(|drawn| drawn.iter().map(|line| line.1[3]).fold(0.0, f64::max))
            .collect();
        eprintln!("{start} bottoms {bottoms:?}");
        assert_eq!(bottoms.len(), 3, "{start}: {bottoms:?}");
        for bottom in &bottoms[..2] {
            assert!((bottom - 1003.99).abs() < 0.1, "{start}: {bottoms:?}");
        }
    }
}

#[test]
fn created_table_is_plain_whatever_the_document_defines() {
    for make in [with_red_lines, with_red_diagonal] {
        let mut block = make();
        block.create_table_native(0, 0, 0, 2, 2).expect("표 만들기");
        let mut inline = make();
        inline
            .create_table_ex_native(0, 0, 0, 2, 2, true, None, None)
            .expect("글자처럼 취급하는 표 만들기");
        for core in [block, inline] {
            let (_, _, table) = table_at(&core);
            for id in std::iter::once(table.border_fill_id)
                .chain(table.cells.iter().map(|cell| cell.border_fill_id))
            {
                let fill = &core.document().doc_info.border_fills[usize::from(id) - 1];
                assert_eq!(fill.attr, 0);
                for line in fill.borders {
                    assert_eq!(
                        (line.line_type, line.width, line.color),
                        (BorderLineType::Solid, 1, 0)
                    );
                }
            }
            let drawn = lines(&core).concat();
            assert!(!drawn.is_empty());
            assert!(drawn.iter().all(|line| line.0 == 0), "{drawn:?}");
        }
    }
}

/// 표만 쓰는 정의도 꼬리 자르기에서 살아남는다.
#[test]
fn discarding_tails_keeps_a_definition_used_by_a_table() {
    let mut core = paste(
        blank(),
        r#"<table><tr><td style="border:3px solid #ff0000">a</td></tr></table>"#,
    );
    let count = core.document().doc_info.border_fills.len();
    let (_, _, table) = table_at(&core);
    assert_eq!(usize::from(table.border_fill_id), count);
    assert_ne!(table.cells[0].border_fill_id, table.border_fill_id);
    core.remove_border_fill_tails_native(&format!(
        r#"{{"fromLen":{},"dirtyWas":true}}"#,
        count - 1
    ))
    .expect("discard tails");
    assert_eq!(core.document().doc_info.border_fills.len(), count);
}
