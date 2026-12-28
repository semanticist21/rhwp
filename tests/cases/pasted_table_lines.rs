//! 고정형: 붙인 표와 새 표의 표 단위 테두리 정의, 그린 선, 쪽 나눔을 한컴 2024(13.0.0.4132, Windows)와 견준다.
//! `tests/fixtures/pasted_table_lines/`는 아래 HTML을 한컴에 붙이거나 새 표를 만들어 저장한 문서다.
//! 한컴은 HTML과 앞 표에 상관없이 표에 늘 검정 0.12mm 실선 정의를 적고, 칸 간격이 있을 때만 그 선을 그린다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::style::{BorderFill, BorderLine, BorderLineType, DiagonalLine, FillType};
use rhwp::model::table::Table;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

const RED: u32 = 0x0000FF;
const CELL: &str = "border:1px solid #000000";
const ROWS: &str = "<tr><td>a</td><td>b</td></tr><tr><td>c</td><td>d</td></tr>";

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

fn fixture(name: &str) -> DocumentCore {
    let bytes = std::fs::read(format!("tests/fixtures/pasted_table_lines/{name}")).expect("표본");
    DocumentCore::from_bytes(&bytes).expect("한컴 문서")
}

/// 표 자신의 정의를 뜻으로 견준다: 네 변, 속성, 바탕 유무, 칸 간격
fn definition(
    core: &DocumentCore,
    table: &Table,
) -> (Vec<(BorderLineType, u8, u32)>, u16, bool, i16) {
    let fill = &core.document().doc_info.border_fills[usize::from(table.border_fill_id) - 1];
    let lines = fill.borders.iter();
    (
        lines
            .map(|line| (line.line_type, line.width, line.color))
            .collect(),
        fill.attr,
        fill.fill.fill_type == FillType::None,
        table.cell_spacing,
    )
}

#[test]
fn pasted_table_definition_matches_hancom() {
    let cases = [
        ("p1.hwpx", format!("<table>{ROWS}</table>")),
        (
            "p2.hwpx",
            format!(r#"<table style="border-collapse:separate;border-spacing:6px">{ROWS}</table>"#),
        ),
        (
            "p2b.hwpx",
            format!(r#"<table cellspacing="6">{ROWS}</table>"#),
        ),
        (
            "p4b.hwpx",
            format!(
                "<table>{}</table>",
                ROWS.replace("<td>b", r#"<td style="background-color:#ffff00">b"#)
            ),
        ),
    ];
    for (name, html) in cases {
        let hancom = fixture(name);
        let expected = definition(&hancom, table_at(&hancom).2);
        for (start, make) in STARTS {
            let core = paste(make(), &html);
            assert_eq!(
                definition(&core, table_at(&core).2),
                expected,
                "{name} / {start}"
            );
            assert_eq!(
                lines(&core).concat().len(),
                lines(&hancom).concat().len(),
                "{name} / {start}: 그은 선 수"
            );
        }
    }
}

/// 브라우저는 복사한 표마다 border-spacing을 싣는다. 테두리 없는 표에는 어느 쪽에도 선이 없어야 한다.
#[test]
fn borderless_table_draws_no_line() {
    let chrome = r#"-webkit-text-stroke-width:0px;border-collapse:separate;border-spacing:6px;color:rgb(0, 0, 0);display:table;text-indent:initial"#;
    let long: String = (0..90)
        .map(|row| format!("<tr><td>{row}</td><td>b</td></tr>"))
        .collect();
    let spans: String = (0..90)
        .map(|row| {
            let head = if row % 30 == 0 {
                r#"<td rowspan="30">s</td>"#
            } else {
                ""
            };
            format!("<tr>{head}<td>{row}</td></tr>")
        })
        .collect();
    let cases = [
        ("빈 표", ROWS.to_string()),
        (
            "색 칸 하나",
            ROWS.replacen("<td>", r#"<td style="background-color:#ff0000">"#, 1),
        ),
        (
            "중첩 병합",
            format!("<tr><td><table>{spans}</table></td></tr>"),
        ),
        (
            "중첩",
            format!(r#"<tr><td>a</td><td><table style="{chrome}">{ROWS}</table></td></tr>"#),
        ),
        ("90행", long),
        ("병합 90행", spans),
    ];
    for (start, make) in STARTS {
        for (name, rows) in &cases {
            let case = format!("{start} / {name}");
            let mut core = paste(
                make(),
                &format!(r#"<table style="{chrome}">{rows}</table>"#),
            );
            let (para, control, table) = table_at(&core);
            assert_eq!(table.cell_spacing, 0, "{case}");
            assert_no_lines(&core, &case);
            for (format, saved) in reopened(&core) {
                assert_no_lines(&saved, &format!("{case} / {format}"));
            }
            let html = core
                .export_control_html_native(0, para, &[], control)
                .expect("copy as HTML");
            assert_no_lines(&paste(make(), &html), &format!("{case} / 다시 붙임"));
            if name.contains("90행") || *name == "중첩 병합" {
                split_table(&mut core);
                assert!(core.page_count() > 1, "{case}: 여러 쪽");
                assert_no_lines(&core, &format!("{case} / 나눈 표"));
            }
        }
    }
}

/// cellspacing이나 나중에 준 칸 간격은 한컴처럼 표 틀을 드러낸다. 문서의 빨간 실선은 빌리지 않는다.
#[test]
fn cell_spacing_shows_only_the_plain_frame() {
    for (start, make) in STARTS {
        let attribute = paste(make(), &format!(r#"<table cellspacing="6">{ROWS}</table>"#));
        let mut later = paste(make(), &format!("<table>{ROWS}</table>"));
        let (para, control, _) = table_at(&later);
        later
            .set_table_properties_native(0, para, control, r#"{"cellSpacing":600}"#)
            .expect("cell spacing");
        for core in [attribute, later] {
            let drawn = lines(&core).concat();
            assert_eq!(drawn.len(), 4, "{start}: {drawn:?}");
            assert!(drawn.iter().all(|line| line.0 == 0), "{start}: {drawn:?}");
        }
    }
}

/// 한컴은 칸의 `border` 축약형을 버리지만 우리는 그린다.
#[test]
fn css_border_shorthand_on_cells_still_shows() {
    let html = format!(r#"<table><tr><td style="{CELL}">a</td><td>b</td></tr></table>"#);
    for (start, make) in STARTS {
        assert_eq!(lines(&paste(make(), &html)).concat().len(), 4, "{start}");
    }
}

fn wrapped(rows: &str, border: &str) -> String {
    format!("<table><tr><td><table{border}>{rows}</table></td></tr></table>")
}

fn split_table(core: &mut DocumentCore) {
    let (para, control, _) = table_at(core);
    core.set_table_properties_native(0, para, control, r#"{"treatAsChar":false,"pageBreak":2}"#)
        .expect("split table");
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
            split_table(&mut core);
            assert_eq!(core.page_count(), 3, "{start} / rowspan {span}");
            for (page, drawn) in lines(&core).iter().enumerate() {
                let bottom = drawn.iter().map(|line| line.1[3]).fold(0.0, f64::max);
                eprintln!("DIAG {start} span {span} page {page} bottom {bottom:.2}");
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
        split_table(&mut core);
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
        eprintln!("DIAG {start} bottoms {bottoms:?}");
        assert_eq!(bottoms.len(), 3, "{start}: {bottoms:?}");
        for bottom in &bottoms[..2] {
            assert!((bottom - 1003.99).abs() < 0.1, "{start}: {bottoms:?}");
        }
    }
}

/// 쪽마다 그린 행 번호의 처음과 끝. 칸 글은 `n행x`·`n행y`다.
fn row_cuts(core: &DocumentCore) -> Vec<(usize, usize)> {
    fn text(node: &RenderNode, out: &mut String) {
        if let RenderNodeType::TextRun(run) = &node.node_type {
            out.push_str(&run.text);
        }
        node.children.iter().for_each(|child| text(child, out));
    }
    (0..core.page_count())
        .map(|page| {
            let mut all = String::new();
            text(
                &core.build_page_render_tree(page).expect("page").root,
                &mut all,
            );
            let rows: Vec<usize> = all
                .split('n')
                .filter_map(|part| {
                    let digits: String = part.chars().take_while(char::is_ascii_digit).collect();
                    digits.parse().ok()
                })
                .collect();
            (
                rows.iter().copied().min().expect("행"),
                rows.iter().copied().max().expect("행"),
            )
        })
        .collect()
}

/// 선 없는 한 칸 표로 감싼 120행 표. 한컴은 0-55, 56-104, 105-119행으로 나눈다.
#[test]
fn hancom_borderless_wrapper_splits_where_hancom_splits() {
    for name in ["p5.hwp", "p5.hwpx", "p5b.hwp", "p5b.hwpx"] {
        let core = fixture(name);
        eprintln!(
            "DIAG {name} {:?}",
            lines(&core)
                .iter()
                .map(|d| d.iter().map(|l| l.1[3]).fold(0.0, f64::max))
                .collect::<Vec<_>>()
        );
        assert_eq!(row_cuts(&core), [(0, 55), (56, 104), (105, 119)], "{name}");
        assert_eq!(
            lines(&core).concat().is_empty(),
            name.starts_with("p5b"),
            "{name}"
        );
    }
}

/// 한컴이 저장한 새 표와 같은 정의를 쓴다. `p6-all`은 빨간 굵은 선·대각선·노란 바탕 표 뒤에 만든 새 표다.
#[test]
fn created_table_definition_matches_hancom() {
    let native = fixture("native.hwpx");
    let expected = definition(&native, table_at(&native).2);
    for make in [blank, with_red_lines, with_red_diagonal, || {
        fixture("p6-all.hwpx")
    }] {
        let mut core = make();
        let made = core
            .create_table_ex_native(0, 0, 0, 2, 2, true, None, None)
            .expect("표 만들기");
        let made: serde_json::Value = serde_json::from_str(&made).expect("결과");
        let para = made["paraIdx"].as_u64().expect("문단") as usize;
        let control = made["controlIdx"].as_u64().expect("컨트롤") as usize;
        let Control::Table(table) = &core.document().sections[0].paragraphs[para].controls[control]
        else {
            panic!("새 표");
        };
        assert_eq!(definition(&core, table), expected);
        assert!(table
            .cells
            .iter()
            .all(|cell| cell.border_fill_id == table.border_fill_id));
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

/// 진단: 붙인 긴 표가 속성을 바꾸지 않은 채 몇 쪽인지 본다.
#[test]
fn zz_long_paste_default_pages() {
    for rows in [30, 50, 90, 120] {
        let body: String = (0..rows)
            .map(|row| format!("<tr><td>n{row}x</td><td>b</td></tr>"))
            .collect();
        for wrap in [false, true] {
            let html = if wrap {
                wrapped(&body, r#" border="1""#)
            } else {
                format!(r#"<table border="1">{body}</table>"#)
            };
            let core = paste(blank(), &html);
            let bottoms: Vec<f64> = lines(&core)
                .iter()
                .map(|drawn| drawn.iter().map(|line| line.1[3]).fold(0.0, f64::max))
                .collect();
            eprintln!(
                "DIAG rows {rows} wrap {wrap} pages {} bottoms {bottoms:?} cuts {:?}",
                core.page_count(),
                row_cuts(&core)
            );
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
