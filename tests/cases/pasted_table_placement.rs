//! 고정형: 다른 앱에서 붙인 표의 자리와 쪽 나눔을 한컴과 견준다. 한컴 2024(13.0.0.4132, Windows)가 저장한
//! `tests/fixtures/pasted_table_lines/`와 한컴 12.30(Mac)에서 칸·머리말·꼬리말·각주·캡션에 붙여 잰 값이 같다:
//! 문단에 띄운 자리 차지, 쪽 경계에서 나눔, 제목 줄 반복, 바깥 여백 0.5mm.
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
        let saved = pages(&saved);
        assert_eq!(saved.len(), live.len(), "{case} / {format}: 쪽 수");
        for (page, (ours, theirs)) in live.iter().zip(&saved).enumerate() {
            assert_eq!(ours.len(), theirs.len(), "{case} / {format} / {page}쪽");
            for (a, b) in ours.iter().zip(theirs) {
                assert!(
                    a.0 == b.0 && (a.1 - b.1).abs() < 0.5 && (a.2 - b.2).abs() < 0.5,
                    "{case} / {format} / {page}쪽: {a:?} {b:?}"
                );
            }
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
    for table in body_tables(&nested)
        .into_iter()
        .chain(body_tables(&wrapped))
    {
        assert_eq!(placement(table), expected);
    }
    for (format, saved) in reopened(&wrapped) {
        assert_eq!(body_tables(&saved).len(), 2, "{format}");
        for table in body_tables(&saved) {
            assert_eq!(placement(table), expected, "{format}");
        }
    }

    // 칸·캡션·머리말·꼬리말: 한컴 12.30 실측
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
        for table in pasted {
            assert_eq!(placement(table), expected);
        }
    }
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

/// 한컴 12.30(`b5-in`, `b5-mid`, `b5-default2`)은 칸 문단을 나누지 않고 커서 자리에 앵커를 두며 표를
/// 그 글줄 위에 그린다. 긴 표는 행 사이에서 나뉘고 글은 표가 끝난 쪽에 이어진다(`a4b`).
#[test]
fn long_table_pasted_into_a_cell_continues_on_the_next_page() {
    for rows in [1, 2, 90, 120] {
        for at in [0, 2, 4] {
            let case = format!("칸 {at}번째 자리 {rows}행");
            let mut core = blank();
            let made = core.create_table_native(0, 0, 0, 2, 2).expect("table");
            let (para, control) = (field(&made, "paraIdx"), field(&made, "controlIdx"));
            let path = [(control, 0, 0)];
            core.insert_text_in_cell_by_path(0, para, &path, 0, "가나다라")
                .expect("text");
            // 바깥 표의 다음 행은 붙인 표가 차지한 높이만큼 내려간다
            core.insert_text_in_cell_by_path(0, para, &[(control, 2, 0)], 0, "아래칸")
                .expect("text");
            core.paste_html_in_cell_by_path_native(0, para, &path, at, &long(rows))
                .expect("paste");
            assert_rows(&core, rows, 1, &case);
            let live = pages(&core);
            let last = find(&live, &format!("r{}.", rows - 1));
            let text = find(&live, if at == 2 { "가나" } else { "가나다라" });
            let below = find(&live, "아래칸");
            assert!(
                last < text && text < below,
                "{case}: {last:?} {text:?} {below:?}"
            );
        }
    }
}

/// 바깥 2×2 표의 첫 칸에 `text`를 넣고 `at` 자리에 붙인다
fn pasted_in_cell(text: &str, at: usize, html: &str) -> (DocumentCore, usize, usize) {
    let mut core = blank();
    let made = core.create_table_native(0, 0, 0, 2, 2).expect("table");
    let (para, control) = (field(&made, "paraIdx"), field(&made, "controlIdx"));
    let path = [(control, 0, 0)];
    if !text.is_empty() {
        core.insert_text_in_cell_by_path(0, para, &path, 0, text)
            .expect("text");
    }
    core.insert_text_in_cell_by_path(0, para, &[(control, 2, 0)], 0, "아래칸")
        .expect("text");
    core.paste_html_in_cell_by_path_native(0, para, &path, at, html)
        .expect("paste");
    (core, para, control)
}

/// 한컴 12.30(`c9q-h-fn`): 여러 줄 문단의 셋째 줄에 붙인 표는 그 줄 위에 놓이고 앞 두 줄은 표 위에 남는다.
#[test]
fn table_pasted_into_a_wrapped_cell_line_sits_above_that_line() {
    let words = |count: usize| "가나다라 ".repeat(count);
    let text = format!("첫{}닻{}끝", words(10), words(10));
    let at = text.chars().position(|c| c == '닻').expect("anchor");
    let one_row = |rows: usize| {
        let lines: String = (0..rows).map(|row| format!("<p>r{row}.</p>")).collect();
        format!(r#"<table border="1"><tr><td>{lines}</td></tr></table>"#)
    };
    let spans = |rows: usize| {
        let rows: String = (0..rows)
            .map(|row| {
                let span = if row % 3 == 0 {
                    r#"<td rowspan="3">b</td>"#
                } else {
                    ""
                };
                format!("<tr><td>r{row}.</td>{span}</tr>")
            })
            .collect();
        format!(r#"<table border="1">{rows}</table>"#)
    };
    for rows in [3, 12, 90, 120] {
        for (shape, html) in [
            ("행마다", long(rows)),
            ("한 행", one_row(rows)),
            ("걸친 칸", spans(rows)),
        ] {
            let case = format!("{shape} {rows}줄");
            let (core, ..) = pasted_in_cell(&text, at, &html);
            assert_rows(&core, rows, 1, &case);
            let live = pages(&core);
            let (first, last) = (find(&live, "r0."), find(&live, &format!("r{}.", rows - 1)));
            let [head, anchor, tail, below] =
                ["첫", "닻", "끝", "아래칸"].map(|text| find(&live, text));
            assert!(
                head < first && last < anchor && anchor < tail && tail < below,
                "{case}: {head:?} {first:?} {last:?} {anchor:?} {tail:?} {below:?}"
            );
        }
    }
    for (shape, html) in [("한 행", one_row(90)), ("걸친 칸", spans(90))] {
        for (text, at) in [("", 0), ("가나다라", 4)] {
            let (core, ..) = pasted_in_cell(text, at, &html);
            assert_rows(&core, 90, 1, &format!("'{text}' {shape}"));
        }
    }
}

/// 칸의 뒤 문단에 붙인 표는 앞 문단·앞 표와 겹치지 않고 제 글줄 바로 위에 놓인다.
#[test]
fn table_pasted_into_a_later_cell_paragraph_stays_below_the_earlier_ones() {
    for rows in [2, 90] {
        for spacing in [0, 1000] {
            let case = format!("{rows}행 간격 {spacing}");
            let mut core = blank();
            let made = core.create_table_native(0, 0, 0, 2, 2).expect("table");
            let (para, control) = (field(&made, "paraIdx"), field(&made, "controlIdx"));
            core.paste_html_in_cell_by_path_native(
                0,
                para,
                &[(control, 0, 0)],
                0,
                "<p>앞문단</p><p>뒤문단</p>",
            )
            .expect("paragraphs");
            core.apply_para_format_in_cell_native(
                0,
                para,
                control,
                0,
                1,
                &format!(r#"{{"spacingBefore":{spacing}}}"#),
            )
            .expect("spacing");
            core.paste_html_in_cell_by_path_native(0, para, &[(control, 0, 1)], 0, &long(rows))
                .expect("paste");
            assert_rows(&core, rows, 1, &case);
            let live = pages(&core);
            let order = [
                "앞문단".to_string(),
                "r0.".to_string(),
                format!("r{}.", rows - 1),
                "뒤문단".to_string(),
            ]
            .map(|text| find(&live, &text));
            assert!(
                order.is_sorted() && order[2] < order[3],
                "{case}: {order:?}"
            );
        }
        // 표 둘: 둘째 표는 첫 표 아래, 글은 제 표 아래
        for text in ["", "가나다라"] {
            let case = format!("표 둘 {rows}행 '{text}'");
            let (core, ..) = pasted_in_cell(text, 0, &long(rows).repeat(2));
            assert_rows(&core, rows, 2, &case);
            if !text.is_empty() {
                let live = pages(&core);
                let last = live.iter().enumerate().flat_map(|(page, runs)| {
                    let last = format!("r{}.", rows - 1);
                    runs.iter()
                        .filter(move |run| run.0 == last)
                        .map(move |run| (page, run.2))
                });
                assert!(
                    last.max_by(|a, b| a.partial_cmp(b).unwrap()).unwrap() < find(&live, text),
                    "{case}"
                );
            }
        }
    }
}

/// 한컴 12.30 `b5-in`: 표 6900 + 바깥 여백 282 아래의 줄은 7182. 한컴 2024 `n-after-paste`: 글 없는 문단의
/// 줄은 그대로이고 다음 문단이 표 2300 + 282 = 2582에서 시작한다.
#[test]
fn lines_below_a_pasted_table_are_saved_where_hancom_saves_them() {
    let positions = |core: &DocumentCore, para: usize, control: usize| -> (Vec<Vec<i32>>, i32) {
        let Control::Table(table) = &core.document().sections[0].paragraphs[para].controls[control]
        else {
            panic!("table")
        };
        let cell = &table.cells[0].paragraphs;
        let lines = |para: &Paragraph| para.line_segs.iter().map(|l| l.vertical_pos).collect();
        (
            cell.iter().map(lines).collect(),
            tables(cell)[0].common.height as i32 + 282,
        )
    };
    let words = "가나다라 ".repeat(20);
    for (text, at, html, case) in [
        ("가나다라", 0, TWO.to_string(), "한 줄 앞"),
        ("가나다라", 4, TWO.to_string(), "한 줄 끝"),
        (words.as_str(), 50, TWO.to_string(), "여러 줄"),
        ("", 0, format!("{TWO}{TWO}"), "표 둘"),
    ] {
        let (core, para, control) = pasted_in_cell(text, at, &html);
        assert_reopens_the_same(&core, case);
        for (format, saved) in reopened(&core) {
            let (lines, block) = positions(&saved, para, control);
            match case {
                "표 둘" => {
                    assert_eq!((lines[0][0], lines[1][0]), (0, block), "{case} / {format}")
                }
                "여러 줄" => {
                    let step = lines[0][1] - lines[0][0];
                    let jumps: Vec<i32> = lines[0].windows(2).map(|w| w[1] - w[0]).collect();
                    assert_eq!(lines[0][0], 0, "{case} / {format}");
                    assert_eq!(
                        jumps.iter().filter(|&&jump| jump == step + block).count(),
                        1,
                        "{case} / {format}: {jumps:?}"
                    );
                }
                _ => assert_eq!(lines, [[block]], "{case} / {format}"),
            }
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

/// 선이나 채움을 그리는 한 칸 표도 한 쪽을 넘는 글자 취급 표의 뒷줄을 잃지 않는다.
#[test]
fn drawn_wrapper_splits_an_inline_table_taller_than_a_page() {
    for (style, props) in [
        (
            "",
            r#"{"treatAsChar":false,"pageBreak":2,"cellSpacing":600}"#,
        ),
        (
            "border:1px solid #000000",
            r#"{"treatAsChar":false,"pageBreak":2}"#,
        ),
        (
            "background-color:#ffff00",
            r#"{"treatAsChar":false,"pageBreak":2}"#,
        ),
    ] {
        let mut core = blank();
        let html = format!(
            r#"<table><tr><td style="{style}">{}</td></tr></table>"#,
            long(120)
        );
        core.paste_html_native(0, 0, 0, &html).expect("paste");
        let (para, control) = table_control(&core);
        core.set_table_properties_by_path_native(
            0,
            para,
            &[(control, 0, 0), (0, 0, 0)],
            r#"{"treatAsChar":true}"#,
        )
        .expect("inline");
        core.set_table_properties_native(0, para, control, props)
            .expect("wrapper");
        assert!(body_tables(&core)[1].common.treat_as_char);
        assert_eq!(core.page_count(), 3, "{style} {props}");
        assert_rows(&core, 120, 1, &format!("{style} {props}"));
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

/// 한컴 2024 `i6-long`·`i6-longcs10`: 여러 쪽에 걸친 표의 높이는 첫 쪽에 놓인 행까지다
/// (55 × 1150 = 63250, 33 × (1150 + 750) + 750 = 63450).
#[test]
fn long_pasted_table_saves_the_height_of_its_first_page() {
    for spacing in [0u32, 10] {
        let mut core = blank();
        let html = long(90).replace(
            r#"border="1""#,
            &format!(r#"border="1" width="400" cellspacing="{spacing}""#),
        );
        core.paste_html_native(0, 0, 0, &html).expect("paste");
        let live = pages(&core);
        assert!(live.len() > 1);
        let first = live[0].iter().filter(|run| run.0.starts_with('r')).count() as u32;
        let row = body_tables(&core)[0].cells[0].height;
        let expected = first * (row + spacing * 75) + spacing * 75;
        for (format, reopened) in reopened(&core) {
            let saved = body_tables(&reopened)[0].common.height;
            assert_eq!(saved, expected, "{format} 간격 {spacing}");
            assert_eq!(pages(&reopened), live, "{format} 간격 {spacing}");
        }
    }
}

/// 한컴 2024 `7-split-square/i7-tb-*`: 첫 쪽에 43행이 놓인 70행 표에 행을 넣거나 지워도 높이는 43행(63726)
/// 그대로이고, 30행을 지워 한 쪽에 들어가면 남은 40행 전체(59280)다.
#[test]
fn row_edits_keep_the_first_page_height_of_a_split_table() {
    let mut core = blank();
    core.paste_html_native(0, 0, 0, &long(70)).expect("paste");
    let [_, (_, source)] = reopened(&core);
    let row = body_tables(&source)[0].cells[0].height;
    let piece = body_tables(&source)[0].common.height;
    assert!(piece < row * 69, "첫 쪽 조각의 높이");
    let first = piece / row;
    let bytes = source.export_hwpx_native().expect("HWPX");
    type Edit = fn(&mut DocumentCore, usize, usize);
    let edits: [(&str, Edit, u32); 6] = [
        (
            "2행 아래 삽입",
            |core, para, control| {
                core.insert_table_row_native(0, para, control, 1, true)
                    .expect("insert");
            },
            piece,
        ),
        (
            "60행 아래 삽입",
            |core, para, control| {
                core.insert_table_row_native(0, para, control, 59, true)
                    .expect("insert");
            },
            piece,
        ),
        (
            "2행 삭제",
            |core, para, control| {
                core.delete_table_row_native(0, para, control, 1)
                    .expect("delete");
            },
            piece,
        ),
        (
            "60행 삭제",
            |core, para, control| {
                core.delete_table_row_native(0, para, control, 59)
                    .expect("delete");
            },
            piece,
        ),
        // 남은 표가 첫 쪽 조각보다 조금만 길어도 눌러 담지 않는다
        (
            "17행 삭제",
            |core, para, control| {
                for _ in 0..17 {
                    core.delete_table_row_native(0, para, control, 1)
                        .expect("delete");
                }
            },
            piece,
        ),
        (
            "30행 삭제",
            |core, para, control| {
                for _ in 0..30 {
                    core.delete_table_row_native(0, para, control, 1)
                        .expect("delete");
                }
            },
            row * 40,
        ),
    ];
    assert!(first > 40 && first < 69);
    for (name, edit, height) in edits {
        let mut core = DocumentCore::from_bytes(&bytes).expect("open");
        let (para, control) = table_control(&core);
        edit(&mut core, para, control);
        let live = pages(&core);
        assert_eq!(body_tables(&core)[0].common.height, height, "{name}");
        for (format, reopened) in reopened(&core) {
            assert_eq!(
                body_tables(&reopened)[0].common.height,
                height,
                "{name} {format}"
            );
            assert_eq!(pages(&reopened), live, "{name} {format}");
        }
    }
}
