//! 고정형: 다른 앱에서 본문에 붙인 표의 자리와 쪽 나눔을 한컴 2024(13.0.0.4132, Windows)가 저장한
//! `tests/fixtures/pasted_table_lines/`와 견준다: 문단에 띄운 자리 차지, 쪽 경계에서 나눔, 제목 줄 반복, 바깥 여백
//! 0.5mm. 표 칸·머리말·꼬리말·캡션·글상자에 붙인 표는 글자처럼 둔다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::shape::{HorzAlign, HorzRelTo, TextWrap, VertAlign, VertRelTo};
use rhwp::model::table::{Table, TablePageBreak};
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

const TWO: &str =
    r#"<table border="1"><tr><td>r0.</td><td>b</td></tr><tr><td>r1.</td><td>b</td></tr></table>"#;
/// 새 문서의 본문 위끝과 아래끝(px)
const BODY: (f64, f64) = (132.0, 1009.5);
/// 되돌린 화면이 처음과 같다고 보는 계산 오차(px)
const SAME: f64 = 1e-6;

fn long(rows: usize) -> String {
    let rows: String = (0..rows)
        .map(|row| format!("<tr><td>r{row}.</td><td>b</td></tr>"))
        .collect();
    format!(r#"<table border="1">{rows}</table>"#)
}

fn blank() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().expect("blank document");
    core
}

fn with_text(text: &str) -> DocumentCore {
    let mut core = blank();
    core.insert_text_native(0, 0, 0, text).expect("text");
    core
}

fn field(json: &str, key: &str) -> usize {
    let value: serde_json::Value = serde_json::from_str(json).expect("result");
    value[key]
        .as_u64()
        .unwrap_or_else(|| panic!("{key}: {json}")) as usize
}

fn tables(paragraphs: &[Paragraph]) -> Vec<&Table> {
    paragraphs
        .iter()
        .flat_map(|para| &para.controls)
        .flat_map(|control| match control {
            Control::Table(table) => {
                let inner = table.cells.iter().flat_map(|cell| tables(&cell.paragraphs));
                let caption = table.caption.iter().flat_map(|c| tables(&c.paragraphs));
                std::iter::once(table.as_ref())
                    .chain(inner)
                    .chain(caption)
                    .collect()
            }
            Control::Header(header) => tables(&header.paragraphs),
            Control::Footer(footer) => tables(&footer.paragraphs),
            Control::Shape(shape) => shape
                .drawing()
                .and_then(|drawing| drawing.text_box.as_ref())
                .map_or(Vec::new(), |text_box| tables(&text_box.paragraphs)),
            _ => Vec::new(),
        })
        .collect()
}

fn body_tables(core: &DocumentCore) -> Vec<&Table> {
    tables(&core.document().sections[0].paragraphs)
}

fn table_control(core: &DocumentCore) -> (usize, usize) {
    core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(para, paragraph)| {
            let mut controls = paragraph.controls.iter();
            controls
                .position(|control| matches!(control, Control::Table(_)))
                .map(|control| (para, control))
        })
        .expect("table")
}

type Placement = (
    (
        bool,
        bool,
        TextWrap,
        VertRelTo,
        HorzRelTo,
        VertAlign,
        HorzAlign,
    ),
    (u32, u32),
    TablePageBreak,
    bool,
    [i16; 4],
);

fn placement(table: &Table) -> Placement {
    let common = &table.common;
    (
        (
            common.treat_as_char,
            common.flow_with_text,
            common.text_wrap,
            common.vert_rel_to,
            common.horz_rel_to,
            common.vert_align,
            common.horz_align,
        ),
        (common.vertical_offset, common.horizontal_offset),
        table.page_break,
        table.repeat_header,
        [
            table.outer_margin_left,
            table.outer_margin_right,
            table.outer_margin_top,
            table.outer_margin_bottom,
        ],
    )
}

fn hancom(name: &str) -> DocumentCore {
    let bytes = std::fs::read(format!("tests/fixtures/pasted_table_lines/{name}")).expect("표본");
    DocumentCore::from_bytes(&bytes).expect("한컴 문서")
}

fn reopened(core: &DocumentCore) -> [(&'static str, DocumentCore); 2] {
    [
        ("HWPX", core.export_hwpx_native().expect("HWPX")),
        ("HWP", core.export_hwp_with_adapter().expect("HWP")),
    ]
    .map(|(name, bytes)| (name, DocumentCore::from_bytes(&bytes).expect("reopen")))
}

/// 쪽마다 그린 글 (글, x, 위, 아래)
type Page = Vec<(String, f64, f64, f64)>;

fn pages(core: &DocumentCore) -> Vec<Page> {
    fn walk(node: &RenderNode, out: &mut Page) {
        if let RenderNodeType::TextRun(run) = &node.node_type {
            if !run.text.trim().is_empty() {
                let bbox = &node.bbox;
                out.push((run.text.clone(), bbox.x, bbox.y, bbox.y + bbox.height));
            }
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

fn find(pages: &[Page], text: &str) -> (usize, f64) {
    let found = pages.iter().enumerate().find_map(|(page, runs)| {
        let mut runs = runs.iter();
        runs.find(|run| run.0.contains(text))
            .map(|run| (page, run.2))
    });
    found.unwrap_or_else(|| panic!("{text}: {pages:?}"))
}

/// `copies`번 붙인 행이 모두, 차례대로, 본문 안에 그려졌는지 보고 다시 연 문서와 견준다
fn assert_rows(core: &DocumentCore, rows: usize, copies: usize, case: &str) {
    let live = pages(core);
    let mut drawn = Vec::new();
    for (page, runs) in live.iter().enumerate() {
        for (text, _, top, bottom) in runs.iter().filter(|run| run.0.starts_with('r')) {
            assert!(
                *top > BODY.0 && *bottom < BODY.1,
                "{case} / {page}쪽 {text}: {top}..{bottom}"
            );
            drawn.push(text.clone());
        }
    }
    let expected: Vec<String> = (0..copies)
        .flat_map(|_| (0..rows).map(|row| format!("r{row}.")))
        .collect();
    assert_eq!(drawn, expected, "{case}");
    assert_reopens_the_same(core, case);
}

fn assert_reopens_the_same(core: &DocumentCore, case: &str) {
    let live = pages(core);
    for (format, saved) in reopened(core) {
        assert_same_pages(&live, &pages(&saved), 0.5, &format!("{case} / {format}"));
    }
}

/// 쪽마다 같은 글이 `tolerance`(px) 안의 같은 자리에 있다.
fn assert_same_pages(ours: &[Page], theirs: &[Page], tolerance: f64, case: &str) {
    assert_eq!(theirs.len(), ours.len(), "{case}: 쪽 수");
    for (page, (ours, theirs)) in ours.iter().zip(theirs).enumerate() {
        assert_eq!(ours.len(), theirs.len(), "{case} / {page}쪽");
        for (a, b) in ours.iter().zip(theirs) {
            assert!(
                a.0 == b.0 && (a.1 - b.1).abs() < tolerance && (a.2 - b.2).abs() < tolerance,
                "{case} / {page}쪽: {a:?} {b:?}"
            );
        }
    }
}

#[test]
fn pasted_table_is_placed_where_hancom_places_it() {
    let one = hancom("p1.hwpx");
    let expected = placement(body_tables(&one)[0]);
    assert_eq!(
        expected,
        (
            (
                false,
                true,
                TextWrap::TopAndBottom,
                VertRelTo::Para,
                HorzRelTo::Para,
                VertAlign::Top,
                HorzAlign::Left
            ),
            (0, 0),
            TablePageBreak::RowBreak,
            true,
            [141; 4]
        )
    );
    let nested = hancom("p5.hwpx");
    assert_eq!(body_tables(&nested).len(), 2);
    let html = format!("<table><tr><td>{TWO}</td></tr></table>");
    let mut wrapped = blank();
    wrapped.paste_html_native(0, 0, 0, &html).expect("paste");
    for table in body_tables(&nested) {
        assert_eq!(placement(table), expected);
    }
    // 안쪽 표는 줄 수의 제곱만큼 걸리지 않게 셀 단위로 나눈다.
    let mut inner = expected;
    inner.2 = TablePageBreak::CellBreak;
    let [live_hwpx, live_hwp] = reopened(&wrapped);
    for (when, core) in [("붙인 뒤", wrapped), live_hwpx, live_hwp] {
        let found: Vec<_> = body_tables(&core).into_iter().map(placement).collect();
        assert_eq!(found, [expected, inner], "{when}");
    }
}

#[test]
fn table_pasted_outside_the_body_stays_inline() {
    let inline = |table: &Table| {
        assert!(table.common.treat_as_char);
        assert!(!table.common.flow_with_text);
        assert_eq!(table.common.vert_rel_to, VertRelTo::Page);
        assert_eq!(table.page_break, TablePageBreak::None);
        assert!(!table.repeat_header);
        assert_eq!(table.outer_margin_top, 283);
    };
    let mut cell = blank();
    let made = cell.create_table_native(0, 0, 0, 2, 2).expect("table");
    let (para, control) = (field(&made, "paraIdx"), field(&made, "controlIdx"));
    cell.set_table_properties_native(0, para, control, r#"{"hasCaption":true}"#)
        .expect("caption");
    for index in [0, 65534] {
        cell.paste_html_in_cell_by_path_native(0, para, &[(control, index, 0)], 0, TWO)
            .expect("paste");
    }
    let mut frame = with_text("본문");
    for header in [true, false] {
        let made = frame
            .create_header_footer_native(0, header, 0)
            .expect("header");
        let control = field(&made, "controlIndex");
        frame
            .paste_html_in_cell_by_path_native(0, 0, &[(control, 0, 0)], 0, TWO)
            .expect("paste");
    }
    for (core, skip) in [(&cell, 1), (&frame, 0)] {
        let pasted = &body_tables(core)[skip..];
        assert_eq!(pasted.len(), 2);
        pasted.iter().for_each(|table| inline(table));
    }

    // 본문이 아닌 자리로 옮길 내용은 임시 문서의 본문에 붙인다.
    let mut scratch = blank();
    let html = TWO.replacen(
        "<table",
        r#"<table width="400" cellspacing="10" style="border-collapse:collapse""#,
        1,
    );
    scratch
        .paste_html_with_inline_tables_native(0, 0, 0, &html)
        .expect("paste");
    inline(body_tables(&scratch)[0]);
    assert_eq!(body_tables(&scratch)[0].cell_spacing, 0);
    scratch.paste_html_native(0, 0, 0, &html).expect("paste");
    let floating = body_tables(&scratch)
        .into_iter()
        .find(|table| !table.common.treat_as_char)
        .expect("본문에 붙인 표");
    assert_eq!((floating.common.width, floating.cell_spacing), (32250, 750));
}

/// 글상자에 붙인 표는 한컴에서 재지 않아 글자처럼 둔다.
#[test]
fn table_pasted_into_a_text_box_stays_inline() {
    let mut core = with_text("본문");
    let made = core
        .create_shape_control_native(
            0,
            0,
            0,
            20000,
            30000,
            0,
            5000,
            false,
            "InFrontOfText",
            "textbox",
            false,
            false,
            &[],
        )
        .expect("text box");
    let path = [(field(&made, "controlIdx"), 0, 0)];
    core.paste_html_in_cell_by_path_native(0, field(&made, "paraIdx"), &path, 0, TWO)
        .expect("paste");
    let found = body_tables(&core);
    assert_eq!(found.len(), 1);
    assert!(found[0].common.treat_as_char);
    assert_eq!(found[0].page_break, TablePageBreak::None);
    assert_eq!(found[0].outer_margin_top, 283);
    core.paste_html_native(0, 0, 0, TWO).expect("paste");
    assert_eq!(
        body_tables(&core)
            .iter()
            .filter(|table| table.common.treat_as_char)
            .count(),
        1,
        "본문 붙이기까지 글자처럼 두지 않는다"
    );
}

#[test]
fn long_pasted_table_continues_on_the_next_page() {
    for rows in [2, 90, 120, 300] {
        let html = long(rows);
        let paste = |text: &str, at: usize, html: &str| {
            let mut core = with_text(text);
            core.paste_html_native(0, 0, at, html).expect("paste");
            core
        };
        let empty = {
            let mut core = blank();
            core.paste_html_native(0, 0, 0, &html).expect("paste");
            core
        };
        assert_rows(&empty, rows, 1, &format!("빈 문서 {rows}행"));
        assert_eq!(empty.page_count() > 1, rows > 2, "{rows}행");

        // 종이 위끝이 아니라 앞 글 아래에 놓이고, 뒤 글은 표 뒤에 온다.
        for at in [0, 2, 4] {
            let case = format!("글 {at}번째 자리 {rows}행");
            let core = paste("가나다라", at, &html);
            assert_rows(&core, rows, 1, &case);
            let live = pages(&core);
            let (first, last) = (find(&live, "r0."), find(&live, &format!("r{}.", rows - 1)));
            if at > 0 {
                assert!(find(&live, &"가나다라"[..at * 3]) < first, "{case}");
            }
            if at < 4 {
                assert!(find(&live, &"가나다라"[at * 3..]) > last, "{case}");
            }
        }

        let two = paste("위", 1, &format!("{html}{html}"));
        assert_rows(&two, rows, 2, &format!("표 둘 {rows}행"));
        assert_eq!(body_tables(&two).len(), 2);

        let nested = paste("위", 1, &format!("<table><tr><td>{html}</td></tr></table>"));
        assert_rows(&nested, rows, 1, &format!("감싼 표 {rows}행"));
    }
}

/// 메일·소식지처럼 배치용 표를 여러 겹 감싼 긴 표도 한 쪽에서 잘리지 않는다.
#[test]
fn long_table_inside_several_wrappers_continues_on_the_next_page() {
    assert_wrapped("행", long);
}

#[test]
fn long_text_inside_several_wrappers_continues_on_the_next_page() {
    assert_wrapped("문단", |rows| numbered_paragraphs(0..rows));
}

#[test]
fn tables_inside_several_wrappers_continue_on_the_next_page() {
    assert_wrapped("문단 열 개씩 든 표", |rows| {
        (0..rows / 10)
            .map(|block| {
                let text = numbered_paragraphs(block * 10..block * 10 + 10);
                format!("<table><tr><td>{text}</td></tr></table>")
            })
            .collect()
    });
}

/// 단이 아주 좁은 문서에서도 감싼 표의 행 높이는 그냥 붙인 표와 같다. 칸 줄이 저장되지 않으면 단 너비로 접힌다.
#[test]
fn wrapped_rows_keep_their_height_in_a_narrow_column() {
    let bytes =
        std::fs::read("tests/fixtures/semanticist21_20261015/pr7671-body-page-field-size20.hwpx")
            .expect("표본");
    let html = long(10).replace(".</td>", ".12345678</td>");
    let wrapped = format!("<table><tr><td>{html}</td></tr></table>");
    let [plain, wrapped] = [html, wrapped].map(|html| {
        let mut core = DocumentCore::from_bytes(&bytes).expect("문서");
        core.paste_html_native(0, 0, 1, &html).expect("paste");
        // 이 문서는 글자마다 따로 그린다.
        let tops: Vec<f64> = (pages(&core)[0].iter())
            .filter(|run| run.0.starts_with('r'))
            .map(|run| run.2)
            .collect();
        assert_eq!(tops.len(), 10, "{tops:?}");
        tops[9] - tops[0]
    });
    assert!((plain - wrapped).abs() < 0.5, "{plain} {wrapped}");
}

fn numbered_paragraphs(rows: std::ops::Range<usize>) -> String {
    rows.map(|row| format!("<p>r{row}.</p>")).collect()
}

/// 표를 두 겹, 세 겹 감싸 붙이고 화면과 다시 연 HWPX·HWP에 모든 줄이 한 번씩 있는지 본다.
fn assert_wrapped(kind: &str, inner: impl Fn(usize) -> String) {
    for wrappers in [2, 3] {
        for rows in [60, 100, 200] {
            let html = (0..wrappers).fold(inner(rows), |html, _| {
                format!("<table><tr><td>{html}</td></tr></table>")
            });
            let mut core = with_text("위");
            core.paste_html_native(0, 0, 1, &html).expect("paste");
            assert_rows(&core, rows, 1, &format!("{wrappers}겹 {kind} {rows}"));
            assert!(core.page_count() > 1, "{wrappers}겹 {kind} {rows}");
        }
    }
}

/// 한컴 2020은 쪽 끝에 93이 남는 행을 넘기고 103이 남는 행을 받는다(`firstfrag_reserve_boundary.hwpx`).
/// 17pt 33행은 76이 남으므로 붙인 표는 한 쪽에 32행을 둔다.
#[test]
fn pasted_table_keeps_the_reserve_at_the_page_bottom() {
    let mut core = blank();
    let html = (long(80).replace("<td>", r#"<td><span style="font-size:17pt">"#))
        .replace("</td>", "</span></td>");
    core.paste_html_native(0, 0, 0, &html).expect("paste");
    let live = pages(&core);
    for (row, page) in [(31, 0), (32, 1), (63, 1), (64, 2)] {
        assert_eq!(find(&live, &format!("r{row}.")).0, page, "{row}행");
    }
    assert_rows(&core, 80, 1, "17pt 표");
}

/// 한컴: 띄운 표만 든 문단 아래의 저장 줄은 표 높이와 위아래 바깥 여백만큼 내려간다. 표가 문서 맨 앞이어도
/// (`n-after-paste`) 줄 높이를 더하지 않고, 표가 줄보다 낮으면(`s6-sp0-tac0-before`) 줄만큼 내려간다.
#[test]
fn text_after_a_pasted_table_is_stored_below_the_table() {
    for (name, expected) in [
        (
            "p6-all.hwpx",
            &[(2582, 2582), (2582, 2582), (2846, 2846)][..],
        ),
        ("n-after-paste.hwpx", &[(2582, 2582), (2846, 2846)]),
        ("s6-sp0-tac0-before.hwpx", &[(1600, 1564)]),
    ] {
        let saved = hancom(name);
        let floats: Vec<_> = saved.document().sections[0]
            .paragraphs
            .windows(2)
            .filter_map(|pair| match pair[0].controls.last() {
                Some(Control::Table(table)) if !table.common.treat_as_char => {
                    let top = |para: &Paragraph| para.line_segs[0].vertical_pos;
                    Some((top(&pair[1]) - top(&pair[0]), table_box(table)))
                }
                _ => None,
            })
            .collect();
        assert_eq!(floats, expected, "한컴 {name}");
    }
    // 표를 붙인 자리 (문단, 글자), 표 뒤에 놓이는 문단 수
    for (para, at, below) in [(0, 0, 3), (0, 1, 3), (0, 2, 2), (1, 0, 2)] {
        for copies in [1, 2] {
            let case = format!("{para}문단 {at}번째 자리 표 {copies}개");
            let mut core = with_text("갑을");
            for (index, text) in ["뒷", "끝"].into_iter().enumerate() {
                let end = core.document().sections[0].paragraphs[index]
                    .text
                    .chars()
                    .count();
                core.split_paragraph_native(0, index, end, None)
                    .expect("split");
                core.insert_text_native(0, index + 1, 0, text)
                    .expect("text");
            }
            core.paste_html_native(0, para, at, &TWO.repeat(copies))
                .expect("paste");
            let check = |core: &DocumentCore, case: &str| {
                let paragraphs = &core.document().sections[0].paragraphs;
                let boxes: i32 = body_tables(core).into_iter().map(table_box).sum();
                let after = &paragraphs[paragraphs.len() - below..];
                let before: i32 = paragraphs[..paragraphs.len() - below]
                    .iter()
                    .filter(|para| !para.text.is_empty())
                    .flat_map(|para| &para.line_segs)
                    .map(|line| line.line_height + line.line_spacing)
                    .sum();
                let stored: Vec<i32> = after.iter().map(|p| p.line_segs[0].vertical_pos).collect();
                let expected: Vec<i32> = (0..below as i32)
                    .map(|line| before + boxes + line * 1600)
                    .collect();
                assert_eq!(stored, expected, "{case}");
            };
            let texts = [if at == 1 { "을" } else { "갑을" }, "뒷", "끝"];
            assert_saved_where_drawn(&core, &texts[3 - below..], &case);
            for (format, saved) in reopened(&core) {
                check(&saved, &format!("{case} / {format}"));
            }
        }
    }
}

/// 표가 바깥 여백까지 차지하는 높이
fn table_box(table: &Table) -> i32 {
    table.common.height as i32
        + i32::from(table.outer_margin_top)
        + i32::from(table.outer_margin_bottom)
}

/// 다시 열어도 화면이 같고, 그 글들의 저장 줄이 쪽에 그려진 자리와 같다(한컴 `a-body-long`: 표가 다음 쪽에서 끝나면
/// 뒤 글의 줄은 그 쪽 맨 위에서 잰다).
fn assert_saved_where_drawn(core: &DocumentCore, texts: &[&str], case: &str) {
    assert_reopens_the_same(core, case);
    let first = find(&pages(&with_text("가")), "가").1;
    let live = pages(core);
    for (format, saved) in reopened(core) {
        for text in texts {
            let para = (saved.document().sections[0].paragraphs.iter())
                .find(|para| para.text == *text)
                .unwrap_or_else(|| panic!("{case} / {format}: {text}"));
            let stored = f64::from(para.line_segs[0].vertical_pos) / 75.0;
            let drawn = find(&live, text).1 - first;
            assert!(
                (stored - drawn).abs() < 0.5,
                "{case} / {format} / {text}: 저장 {stored} 화면 {drawn}"
            );
        }
    }
}

/// 문단마다 글을 하나씩 둔 문서
fn with_lines(lines: &[&str]) -> DocumentCore {
    let mut core = with_text(lines[0]);
    for (index, text) in lines.iter().enumerate().skip(1) {
        let end = lines[index - 1].chars().count();
        core.split_paragraph_native(0, index - 1, end, None)
            .expect("split");
        core.insert_text_native(0, index, 0, text).expect("text");
    }
    core
}

#[test]
fn text_after_a_split_table_is_stored_from_the_top_of_its_page() {
    for rows in [60, 97, 120, 200] {
        for at in [0, 1] {
            let mut core = with_lines(&["가나", "다"]);
            core.paste_html_native(0, 0, at, &long(rows))
                .expect("paste");
            let texts = if at == 0 {
                ["가나", "다"]
            } else {
                ["나", "다"]
            };
            assert_saved_where_drawn(&core, &texts, &format!("{rows}행 {at}번째 자리"));
        }
    }
}

/// 남은 자리에 들어가지 않아 다음 쪽으로 통째로 넘어간 표도 뒤 글을 그 쪽의 표 아래에 저장한다.
#[test]
fn text_after_a_table_moved_to_the_next_page_is_stored_below_it() {
    let lines: Vec<String> = (0..130).map(|line| format!("k{line}.")).collect();
    let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
    for rows in [3, 30, 46, 48, 50, 60] {
        for at in [39, 40, 41] {
            let mut core = with_lines(&lines);
            core.paste_html_native(0, at, 0, &long(rows))
                .expect("paste");
            let case = format!("{rows}행 {at}번째 줄");
            assert_saved_where_drawn(&core, &lines[at..], &case);
        }
    }
}

/// 표 만들기로 넣거나 붙인 표의 옆과 아래에서 글을 쓰고 문단을 나눠도 뒤 글이 표 아래에 남는다. 표를 아래로 옮겨도 같다.
#[test]
fn text_around_an_edited_table_reopens_where_it_was() {
    for made in [true, false] {
        for rows in [3, 30] {
            for offset in [0, 1000, 3000] {
                for step in [
                    "그대로",
                    "표 옆 글자",
                    "표 옆 엔터",
                    "아래 글자",
                    "아래 엔터",
                    "위 엔터",
                ] {
                    let case = format!("만든 표 {made} {rows}행 오프셋 {offset} {step}");
                    let mut core = with_lines(&["제", "가", "나", "다"]);
                    if made {
                        core.create_table_native(0, 1, 0, rows, 2).expect("table");
                    } else {
                        core.paste_html_native(0, 1, 0, &long(usize::from(rows)))
                            .expect("paste");
                    }
                    let (host, control) = table_control(&core);
                    if offset > 0 {
                        let json = format!(r#"{{"vertOffset":{offset}}}"#);
                        core.set_table_properties_native(0, host, control, &json)
                            .expect("offset");
                    }
                    let edited = match step {
                        "표 옆 글자" => core.insert_text_native(0, host, 0, "ㅋ"),
                        "표 옆 엔터" => core.split_paragraph_native(0, host, 0, None),
                        "아래 글자" => core.insert_text_native(0, host + 1, 0, "ㅌ"),
                        "아래 엔터" => core.split_paragraph_native(0, host + 1, 0, None),
                        "위 엔터" => core.split_paragraph_native(0, 0, 0, None),
                        _ => Ok(String::new()),
                    };
                    edited.expect("edit");
                    // 표 만들기는 뒤 줄에 표 높이를 적지 않고, 다시 열 때 조판이 더한다.
                    let texts: &[&str] = if made { &[] } else { &["나", "다"] };
                    assert_saved_where_drawn(&core, texts, &case);
                }
            }
        }
    }
}

/// 이어 놓인 두 표 옆에서 글을 쓰거나 문단을 나눠도 뒤 글은 그려진 자리에 저장되고, 되돌리면 화면이 처음과 같다.
#[test]
fn editing_beside_two_tables_in_a_row_saves_the_text_where_it_is_drawn() {
    for (first, second) in [(2, 2), (5, 2), (2, 5), (60, 2)] {
        for at in [0, 1, 2] {
            let pasted = || {
                let mut core = with_lines(&["앞뒤", "중간", "끝"]);
                let html = long(first) + &long(second);
                core.paste_html_native(0, 0, at, &html).expect("paste");
                core
            };
            let core = pasted();
            let before = pages(&core);
            let hosts: Vec<usize> = (core.document().sections[0].paragraphs.iter().enumerate())
                .filter(|(_, para)| {
                    (para.controls.iter()).any(|control| matches!(control, Control::Table(_)))
                })
                .map(|(index, _)| index)
                .collect();
            assert_eq!(hosts.len(), 2);
            for &host in &hosts {
                let case = format!("{first}행·{second}행 {at}번째 자리 {host}문단");
                let mut core = pasted();
                let end = core.document().sections[0].paragraphs[host]
                    .text
                    .chars()
                    .count();
                core.insert_text_native(0, host, end, "ㅋ").expect("type");
                assert_saved_where_drawn(&core, &["중간", "끝"], &format!("{case} 글자"));
                core.delete_text_native(0, host, end, 1).expect("delete");
                assert_same_pages(&before, &pages(&core), SAME, &format!("{case} 글자 되돌림"));

                for para in [host, host + 1] {
                    let mut core = pasted();
                    let end = core.document().sections[0].paragraphs[para]
                        .text
                        .chars()
                        .count();
                    core.split_paragraph_native(0, para, end, None)
                        .expect("split");
                    let case = format!("{case} {para}문단 엔터");
                    assert_saved_where_drawn(&core, &["끝"], &case);
                    core.merge_paragraph_native(0, para + 1).expect("merge");
                    assert_same_pages(&before, &pages(&core), SAME, &format!("{case} 되돌림"));
                }
            }
        }
    }
}

/// 표의 끝 조각이 쪽을 거의 채워도 뒤 글이 그 쪽에 들어가면 표 바로 아래에 남는다.
#[test]
fn text_stays_below_a_table_that_almost_fills_its_last_page() {
    for rows in 94..=99 {
        let mut core = with_text("갑을");
        core.paste_html_native(0, 0, 0, &long(rows)).expect("paste");
        let case = format!("{rows}행");
        assert_rows(&core, rows, 1, &case);
        let live = pages(&core);
        let (last, text) = (find(&live, &format!("r{}.", rows - 1)), find(&live, "갑을"));
        assert_eq!(text.0, last.0, "{case}: 표가 끝난 쪽");
        assert!(text.1 > last.1, "{case}: 표 아래");
    }
}

/// 문서 맨 앞에 붙인 표가 첫 쪽을 거의 채워도 표와 뒤 글을 다시 열 때와 같은 쪽에 둔다.
#[test]
fn table_that_almost_fills_the_first_page_reopens_with_the_text_below_it() {
    for rows in 46..=54 {
        for lines in [&["갑", "을"][..], &["갑", "을", "병", "정", "무", "기"]] {
            let mut core = with_lines(lines);
            core.paste_html_native(0, 0, 0, &long(rows)).expect("paste");
            assert_rows(&core, rows, 1, &format!("{rows}행 뒤 {}줄", lines.len()));
        }
    }
}

/// 여러 쪽에 걸친 표의 칸을 고치고 다시 열어도, 한 번 더 고치고 다시 열어도 쪽마다 놓이는 행이 같다.
#[test]
fn editing_a_cell_of_a_long_table_keeps_its_rows_on_their_pages() {
    for rows in [60, 97, 110, 160] {
        for at in [0, 1] {
            for words in [1, 20, 60, 120] {
                let mut core = with_lines(&["앞뒤", "중간", "끝"]);
                core.paste_html_native(0, 0, at, &long(rows))
                    .expect("paste");
                let (host, control) = table_control(&core);
                core.insert_text_in_cell_native(
                    0,
                    host,
                    control,
                    1,
                    0,
                    0,
                    &"가나다라 ".repeat(words),
                )
                .expect("type");
                let case = format!("{rows}행 {at}번째 자리 {words}낱말");
                assert_rows(&core, rows, 1, &case);
                for (format, mut saved) in reopened(&core) {
                    let (host, control) = table_control(&saved);
                    saved
                        .insert_text_in_cell_native(0, host, control, 1, 0, 0, "가")
                        .expect("type again");
                    assert_rows(&saved, rows, 1, &format!("{case} {format} 다시 고침"));
                }
            }
        }
    }
}

/// 한컴이 저장한 문서에 표를 붙여 뒤 내용이 밀리면 쪽을 넘긴 줄과 표를 다음 쪽에 둔다. 밀린 줄의 자리에 표 높이가 빠지면
/// 옛 쪽에 들어가는 줄로 읽혀 본문 아래 여백에 그려진다.
#[test]
fn table_pasted_into_a_saved_document_pushes_what_no_longer_fits_to_the_next_page() {
    for (name, para) in [
        ("hwpx/issue_1133.hwpx", 3),
        ("hwpx/issue_1133.hwpx", 10),
        ("task2243/156631374_taxi_press.hwpx", 9),
    ] {
        let path = format!("samples/{name}");
        let bytes = std::fs::read(&path).unwrap_or_else(|error| panic!("{path}: {error}"));
        for rows in [1, 2, 9, 30] {
            let mut core = DocumentCore::from_bytes(&bytes).expect("표본");
            core.paste_html_native(0, para, 1, &long(rows))
                .expect("paste");
            assert_reopens_the_same(&core, &format!("{name} {para}문단 {rows}행"));
        }
    }
}

/// 붙인 표를 지우면 아래 글의 줄이 붙이기 전 자리로 돌아간다.
#[test]
fn deleting_a_pasted_table_puts_the_text_below_back() {
    let places = |core: &DocumentCore| -> Vec<(String, i32)> {
        let paragraphs = core.document().sections[0].paragraphs.iter();
        let texts = paragraphs.filter(|para| !para.text.is_empty());
        texts
            .map(|para| (para.text.clone(), para.line_segs[0].vertical_pos))
            .collect()
    };
    for rows in [3, 60] {
        for at in [0, 2] {
            let mut core = with_lines(&["가나", "다라", "마바", "사아"]);
            let before = (places(&core), pages(&core));
            core.paste_html_native(0, 1, at, &long(rows))
                .expect("paste");
            let (host, control) = table_control(&core);
            core.delete_table_control_native(0, host, control)
                .expect("delete");
            let host_empty = core.document().sections[0].paragraphs[host].text.is_empty();
            if host_empty {
                core.merge_paragraph_native(0, host + 1).expect("merge");
            }
            let case = format!("{rows}행 {at}번째 자리");
            assert_eq!(places(&core), before.0, "{case}");
            assert_same_pages(&before.1, &pages(&core), SAME, &case);
        }
    }
}

/// 표 바로 뒤 글을 고쳐도 그 글의 저장 자리와 쪽이 표 아래에 남는다.
#[test]
fn typing_right_after_a_pasted_table_keeps_the_text_below_it() {
    for rows in [3, 60, 97] {
        for at in [0, 1] {
            let mut core = with_text("갑을");
            core.paste_html_native(0, 0, at, &long(rows))
                .expect("paste");
            let text = &"갑을"[at * 3..];
            let paragraphs = &core.document().sections[0].paragraphs;
            let para = (paragraphs.iter())
                .position(|para| para.text.contains('을'))
                .expect("para");
            let drawn = find(&pages(&core), text);
            for typed in ["ㅋ", "ㅋㅋ"] {
                let case = format!("{rows}행 {at}번째 자리 {typed}");
                core.insert_text_native(0, para, 0, "ㅋ").expect("type");
                assert_eq!(find(&pages(&core), text), drawn, "{case}");
                assert_rows(&core, rows, 1, &case);
                assert_saved_where_drawn(&core, &[&format!("{typed}{text}")], &case);
            }
        }
    }
}

/// 문단 끝에 붙이면 캐럿이 표가 든 문단에 남는다. 거기서 글을 쓰고 지우고 문단을 나눠도 아래 문단은 표 아래에 저장된다.
#[test]
fn editing_the_pasted_tables_paragraph_keeps_the_next_text_below_it() {
    let next = |core: &DocumentCore| {
        let paragraphs = &core.document().sections[0].paragraphs;
        let next = paragraphs.iter().find(|para| para.text.contains('뒷'));
        next.expect("para").line_segs[0].vertical_pos
    };
    let saved = |core: &DocumentCore| reopened(core).map(|(_, core)| next(&core));
    for (rows, copies) in [(3, 1), (60, 1), (90, 1), (3, 2)] {
        let pasted = || {
            let mut core = with_text("갑을뒷");
            core.split_paragraph_native(0, 0, 2, None).expect("split");
            core.paste_html_native(0, 0, 2, &long(rows).repeat(copies))
                .expect("paste");
            core
        };
        let mut core = pasted();
        let stored = saved(&core);
        let check = |core: &DocumentCore, lines: i32, step: &str| {
            let case = format!("{rows}행 표 {copies}개 {step}");
            assert_eq!(saved(core), stored.map(|top| top + 1600 * lines), "{case}");
            assert_rows(core, rows, copies, &case);
            assert_saved_where_drawn(core, &["뒷"], &case);
        };
        core.insert_text_native(0, 1, 0, "ㅋ").expect("type");
        check(&core, 1, "한 글자");
        core.insert_text_native(0, 1, 1, "ㅋ").expect("type");
        check(&core, 1, "두 글자");
        core.split_paragraph_native(0, 1, 2, None).expect("split");
        check(&core, 2, "글자와 엔터");

        let mut core = pasted();
        core.insert_text_native(0, 1, 0, "ㅋ").expect("type");
        core.delete_text_native(0, 1, 0, 1).expect("delete");
        check(&core, 0, "쓰고 지움");

        let mut core = pasted();
        core.split_paragraph_native(0, 1, 0, None).expect("split");
        check(&core, 1, "엔터");
    }
}

/// 표를 붙인 자리에 이어서 붙여도 서로 겹치지 않고, 뒤 글은 그려진 자리에 저장된다.
#[test]
fn pasting_again_right_after_a_pasted_table_does_not_overlap() {
    let table = long(2);
    let pastes = [
        table.clone(),
        format!("{table}<p>밑</p>"),
        format!("<p>위</p>{table}"),
        "<p>가</p><p>나</p>".to_string(),
        "<p>가</p>".to_string(),
    ];
    for in_blank in [false, true] {
        for html in &pastes {
            let case = format!("빈 문서 {in_blank}: {html}");
            let (mut core, host) = if in_blank {
                (blank(), 0)
            } else {
                let mut core = with_text("갑을뒷");
                core.split_paragraph_native(0, 0, 2, None).expect("split");
                (core, 1)
            };
            let mut caret = (0, 2 * host);
            for html in [&table, html, &table] {
                let pasted = core.paste_html_native(0, caret.0, caret.1, html);
                let pasted = pasted.expect("paste");
                caret = (field(&pasted, "paraIdx"), field(&pasted, "charOffset"));
            }
            let live = pages(&core);
            assert_eq!(live.len(), 1, "{case}");
            let mut tops: Vec<f64> = live[0].iter().map(|run| run.2).collect();
            tops.sort_by(f64::total_cmp);
            tops.dedup_by(|a, b| (*a - *b).abs() < 0.5);
            assert!(
                tops.windows(2).all(|pair| pair[1] - pair[0] > 13.0),
                "{case}: {tops:?}"
            );
            let texts: &[&str] = if in_blank { &[] } else { &["뒷"] };
            assert_saved_where_drawn(&core, texts, &case);
        }
    }
}

/// 첫 쪽 조각의 높이가 표 전체 높이와 5% 안에서 비슷한 표도 다시 열 때 한 쪽에 눌러 담지 않는다.
#[test]
fn table_just_longer_than_the_page_reopens_split() {
    for rows in 47..=54 {
        for (text, at) in [("", 0), ("가나다라", 4)] {
            let mut core = if text.is_empty() {
                blank()
            } else {
                with_text(text)
            };
            core.paste_html_native(0, 0, at, &long(rows))
                .expect("paste");
            assert_rows(&core, rows, 1, &format!("'{text}' 뒤 {rows}행"));
        }
    }
}

/// 한컴 2024 `i6-w900cs10`: 본문(42520)보다 넓은 폭을 준 표도 줄이지 않는다.
#[test]
fn wide_pasted_table_keeps_its_width() {
    let mut core = with_text("가나");
    let html = TWO.replacen("<table", r#"<table width="900""#, 1);
    core.paste_html_native(0, 0, 1, &html).expect("paste");
    assert_eq!(body_tables(&core)[0].common.width, 67500);
    assert_rows(&core, 2, 1, "넓은 표");
}

#[test]
fn typing_undo_delete_and_copy_after_a_long_paste() {
    let rows = 90;
    let mut core = with_text("앞");
    let before = pages(&core);
    let undo = core.save_snapshot_native();
    let pasted = core.paste_html_native(0, 0, 1, &long(rows)).expect("paste");
    let after = pages(&core);
    let redo = core.save_snapshot_native();
    core.restore_snapshot_native(undo).expect("undo");
    assert_eq!(pages(&core), before);
    core.restore_snapshot_native(redo).expect("redo");
    assert_eq!(pages(&core), after);

    let (para, control) = table_control(&core);
    let html = core
        .export_control_html_native(0, para, &[], control)
        .expect("copy");
    let mut copy = blank();
    copy.paste_html_native(0, 0, 0, &html).expect("paste again");
    assert_rows(&copy, rows, 1, "다시 붙인 표");
    assert_eq!(
        placement(body_tables(&copy)[0]),
        placement(body_tables(&core)[0])
    );

    let (host, at) = (field(&pasted, "paraIdx"), field(&pasted, "charOffset"));
    core.insert_text_native(0, host, at, "뒤에 친 글")
        .expect("type");
    assert_rows(&core, rows, 1, "이어 친 글");
    let live = pages(&core);
    assert!(
        find(&live, "뒤에 친 글") > find(&live, "r89."),
        "이어 친 글"
    );

    let (para, control) = table_control(&core);
    core.delete_table_control_native(0, para, control)
        .expect("delete");
    assert!(body_tables(&core).is_empty());
    assert_eq!(core.page_count(), 1);
    assert_reopens_the_same(&core, "지운 표");
}

/// 앱에서 복사한 표는 원래 배치를 지킨다.
#[test]
fn copied_table_keeps_its_own_placement() {
    for (props, page_break) in [
        (
            r#"{"treatAsChar":true,"pageBreak":0}"#,
            TablePageBreak::None,
        ),
        (
            r#"{"treatAsChar":false,"pageBreak":1}"#,
            TablePageBreak::CellBreak,
        ),
        (
            r#"{"treatAsChar":false,"pageBreak":2,"repeatHeader":false}"#,
            TablePageBreak::RowBreak,
        ),
        (
            r#"{"treatAsChar":true,"pageBreak":2,"repeatHeader":true}"#,
            TablePageBreak::RowBreak,
        ),
    ] {
        let mut core = blank();
        core.create_table_native(0, 0, 0, 2, 2).expect("table");
        let (para, control) = table_control(&core);
        core.set_table_properties_native(0, para, control, props)
            .expect("properties");
        let html = core
            .export_control_html_native(0, para, &[], control)
            .expect("copy");
        let mut copy = blank();
        copy.paste_html_native(0, 0, 0, &html).expect("paste");
        assert_eq!(
            placement(body_tables(&copy)[0]),
            placement(body_tables(&core)[0])
        );
        assert_eq!(body_tables(&copy)[0].page_break, page_break);
    }
}

/// 한컴은 cellspacing 속성만 읽는다. 앱 전용 속성이 지워져도 칸 간격이 남아야 한다.
#[test]
fn copied_table_carries_its_spacing_in_the_attribute() {
    let mut core = blank();
    core.paste_html_native(0, 0, 0, TWO).expect("paste");
    let (para, control) = table_control(&core);
    for spacing in [0, 450, 600] {
        core.set_table_properties_native(
            0,
            para,
            control,
            &format!(r#"{{"cellSpacing":{spacing}}}"#),
        )
        .expect("spacing");
        let html = core
            .export_control_html_native(0, para, &[], control)
            .expect("copy");
        assert!(html.contains(&format!(r#"cellspacing="{}""#, spacing / 75)));
        // 다른 앱이 data 속성을 지운 HTML
        let stripped: String = html
            .split(" data-rhwp-")
            .enumerate()
            .map(|(index, part)| match (index, part.split_once("\" ")) {
                (0, _) => part.to_string(),
                (_, Some((_, rest))) => format!(" {rest}"),
                (_, None) => part
                    .split_once("\">")
                    .map_or(String::new(), |(_, rest)| format!(">{rest}")),
            })
            .collect();
        assert!(!stripped.contains("data-rhwp-"));
        let mut copy = blank();
        copy.paste_html_native(0, 0, 0, &stripped).expect("paste");
        assert_eq!(body_tables(&copy)[0].cell_spacing, spacing);
    }
}

/// 한컴 2024(Windows)가 `h-w400*`·`h-coll10`·`h-w50p`·`h-w900cs10`을 붙여 저장한 폭과 칸 간격. 간격은 준 폭의
/// 바깥에 칸 수 + 1번 더하고, border-collapse가 있어도 cellspacing을 따른다.
#[test]
fn declared_width_and_spacing_give_the_width_hancom_saves() {
    for (attributes, width, spacing) in [
        (r#"width="400""#, 30000, 0),
        (r#"width="400" cellspacing="0""#, 30000, 0),
        (r#"width="400" cellspacing="2""#, 30450, 150),
        (r#"width="400" cellspacing="10""#, 32250, 750),
        (
            r#"width="400" cellspacing="10" style="border-collapse:collapse""#,
            32250,
            750,
        ),
        (r#"width="50%" cellspacing="10""#, 23510, 750),
        (r#"width="900" cellspacing="10""#, 69750, 750),
    ] {
        let mut core = blank();
        let html = TWO.replace(r#"border="1""#, &format!(r#"border="1" {attributes}"#));
        core.paste_html_native(0, 0, 0, &html).expect("paste");
        let check = |core: &DocumentCore, when: &str| {
            let table = body_tables(core)[0];
            assert_eq!(
                (table.common.width, table.cell_spacing),
                (width, spacing),
                "{attributes} {when}"
            );
            let rows: u32 = table.get_row_heights().iter().sum();
            assert_eq!(
                table.common.height,
                rows + u32::try_from(spacing).unwrap() * 3,
                "{attributes} {when}"
            );
        };
        check(&core, "붙인 뒤");
        for (format, core) in reopened(&core) {
            check(&core, format);
        }
    }
}

/// 칸에 글을 써서 붙인 표가 자라면 아래 글이 그만큼 내려가고, 글을 지우면 처음 자리로 돌아간다.
#[test]
fn text_below_a_pasted_table_follows_its_height() {
    let wrapped = format!("<table><tr><td>{}</td></tr></table>", long(30));
    for (name, html) in [
        ("감싼 30행", &wrapped),
        ("5행", &long(5)),
        ("60행", &long(60)),
    ] {
        for at in [0, 1] {
            let case = format!("{name} {at}번째 자리");
            let mut core = with_lines(&["앞뒤", "중간", "끝"]);
            core.paste_html_native(0, 0, at, html).expect("paste");
            let before = pages(&core);
            let (host, control) = table_control(&core);
            let words = "말 ".repeat(200);
            core.insert_text_in_cell_native(0, host, control, 0, 0, 0, &words)
                .expect("type");
            assert_saved_where_drawn(&core, &["중간", "끝"], &case);
            core.delete_text_in_cell_native(0, host, control, 0, 0, 0, words.chars().count())
                .expect("delete");
            assert_same_pages(&before, &pages(&core), SAME, &format!("{case} 되돌림"));
        }
    }
}

/// 앞 간격이 있는 글도 표 바로 아래에서 이어진다. 한컴은 앞 간격을 표가 든 문단의 줄 아래에서 재고 표 높이에 더하지 않는다
/// (`pr-1674` 223째 문단, `labor-townhall-table-opened-page`).
#[test]
fn spacing_before_the_text_below_a_pasted_table_is_not_added_to_the_table() {
    for rows in [1, 2, 5, 60] {
        for at in [0, 1] {
            let case = format!("{rows}행 {at}번째 자리");
            let mut core = with_lines(&["앞뒤", "중간", "끝"]);
            for para in 0..3 {
                core.apply_para_format_native(0, para, r#"{"spacingBefore":1000}"#)
                    .expect("spacing");
            }
            core.paste_html_native(0, 0, at, &long(rows))
                .expect("paste");
            let text = if at == 0 { "앞뒤" } else { "뒤" };
            assert_saved_where_drawn(&core, &[text, "중간", "끝"], &case);
        }
    }
}

/// 붙인 표가 아래로 민, 쪽을 넘는 표는 처음 그린 쪽의 자리로 저장한다. 이어진 쪽의 자리를 적으면 다시 열 때 앞 쪽의 표가
/// 움직인다.
#[test]
fn a_split_table_pushed_by_a_pasted_table_reopens_where_it_was() {
    for rows in [1, 4, 10, 30] {
        for at in [0, 1] {
            let mut core = hancom("../hancom_spaced_table/6-long-tac0-s0.hwpx");
            core.paste_html_native(0, 0, at, &long(rows))
                .expect("paste");
            let case = format!("{rows}행 {at}번째 자리");
            assert_reopens_the_same(&core, &case);
            // 표가 든 문단의 줄은 윗글 바로 아래다. 한컴 파일의 줄 전진은 1600이다.
            for (format, saved) in reopened(&core) {
                let paragraphs = &saved.document().sections[0].paragraphs;
                let above = (paragraphs.iter())
                    .position(|para| "TOP".ends_with(&para.text) && para.text.len() > 1)
                    .expect("윗글");
                let top = |index: usize| paragraphs[index].line_segs[0].vertical_pos;
                assert_eq!(top(above + 1), top(above) + 1600, "{case} / {format}");
            }
        }
    }
}

/// 글과 여러 쪽짜리 표가 한 문단에 든 문서에 표를 붙이면, 표는 붙인 표 아래 남은 높이에서 나뉜다.
#[test]
fn a_split_table_in_a_text_paragraph_is_cut_below_the_pasted_table() {
    for rows in [1, 2, 4, 10, 20, 30] {
        for at in [0, 1] {
            let mut core = hancom("text-host-long.hwpx");
            core.paste_html_native(0, 0, at, &long(rows))
                .expect("paste");
            let case = format!("{rows}행 {at}번째 자리");
            for (page, runs) in pages(&core).iter().enumerate() {
                for (text, _, top, bottom) in runs {
                    assert!(
                        *top > BODY.0 && *bottom < BODY.1,
                        "{case} / {page}쪽 {text}: {top}..{bottom}"
                    );
                }
            }
            assert_reopens_the_same(&core, &case);
        }
    }
}

/// 저장하고 다시 연 문서의 표 앞에 표를 또 붙여도 두 표가 겹치지 않고, 다시 저장해도 그 자리에 남는다.
#[test]
fn pasting_before_a_reopened_pasted_table_keeps_both_in_place() {
    for rows in [2, 40] {
        let mut core = with_lines(&["가나", "다"]);
        core.paste_html_native(0, 0, 0, &long(rows)).expect("first");
        for (format, saved) in reopened(&core) {
            for more in [1, 4, 30] {
                let bytes = saved.export_hwpx_native().expect("copy");
                let mut core = DocumentCore::from_bytes(&bytes).expect("copy");
                core.paste_html_native(0, 0, 0, &long(more))
                    .expect("second");
                let case = format!("{format} {rows}행 앞 {more}행");
                let drawn: Vec<(usize, f64)> = (pages(&core).iter().enumerate())
                    .flat_map(|(page, runs)| {
                        let rows = runs.iter().filter(|run| run.0.starts_with('r'));
                        rows.map(|run| (page, run.2)).collect::<Vec<_>>()
                    })
                    .collect();
                assert_eq!(drawn.len(), rows + more, "{case}");
                assert!(drawn.is_sorted_by(|a, b| a < b), "{case}: {drawn:?}");
                assert_reopens_the_same(&core, &case);
            }
        }
    }
}
