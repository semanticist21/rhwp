//! 고정형: 다른 앱에서 붙인 표의 치수와 붙는 문단을 한컴 2024(13.0.0.4132, Windows)에 210번 붙여 잰 값과 견준다.
//! 한컴이 줄을 잃거나 종이 밖으로 넘기는 곳은 일부러 따르지 않는다: 워드의 제목 줄, 엑셀 숫자의 오른쪽 맞춤,
//! 너비를 적지 않은 긴 글, 놓이는 자리의 너비인 100%.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::style::Alignment;
use rhwp::model::table::Table;

const WORD: &str = r#"<html xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:w="urn:schemas-microsoft-com:office:word">"#;
const EXCEL: &str = r#"<html xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:x="urn:schemas-microsoft-com:office:excel">"#;
const SMALL: &str = r#"<table border="1"><tr><td>r0</td><td>b</td></tr></table>"#;

fn with_text(text: &str) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().expect("blank document");
    if !text.is_empty() {
        core.insert_text_native(0, 0, 0, text).expect("text");
    }
    core
}

fn field(json: &str, key: &str) -> usize {
    let value: serde_json::Value = serde_json::from_str(json).expect("result");
    value[key].as_u64().expect(key) as usize
}

fn paragraphs(core: &DocumentCore) -> &[Paragraph] {
    &core.document().sections[0].paragraphs
}

fn table_in(paragraphs: &[Paragraph]) -> &Table {
    let mut controls = paragraphs.iter().flat_map(|para| &para.controls);
    controls
        .find_map(|control| match control {
            Control::Table(table) => Some(table.as_ref()),
            _ => None,
        })
        .expect("table")
}

fn pasted(html: &str) -> DocumentCore {
    let mut core = with_text("HOSTTEXT");
    core.paste_html_native(0, 0, 4, html).expect("paste");
    core
}

/// 줄마다의 높이. 표 전체 높이는 그 합이다.
fn rows(core: &DocumentCore) -> Vec<u32> {
    let table = table_in(paragraphs(core));
    let heights = table.get_row_heights();
    assert_eq!(table.common.height, heights.iter().sum::<u32>());
    heights
}

/// 앵커 자리를 넣은 문단 글
fn lines(core: &DocumentCore) -> Vec<String> {
    let mut out = Vec::new();
    for para in paragraphs(core) {
        let mut text: Vec<char> = para.text.chars().collect();
        let positions = para.control_text_positions();
        let tables = para.controls.iter().zip(positions).rev();
        for (_, at) in tables.filter(|(control, _)| matches!(control, Control::Table(_))) {
            text.splice(at..at, "[T]".chars());
        }
        out.push(text.into_iter().collect());
    }
    out
}

fn reopened(core: &DocumentCore) -> [DocumentCore; 2] {
    [
        core.export_hwpx_native().expect("HWPX"),
        core.export_hwp_with_adapter().expect("HWP"),
    ]
    .map(|bytes| DocumentCore::from_bytes(&bytes).expect("reopen"))
}

/// `b-p-*`, `g-web-*`, `d-tr*`, `d-td*`, `d-tableh`, `d-fs20`
#[test]
fn web_table_rows_are_as_high_as_in_hancom() {
    let table = |attributes: &str, cell: &str| {
        format!("<table {attributes}><tr><td {cell}>a</td><td {cell}>b</td></tr><tr><td>c</td><td>d</td></tr></table>")
    };
    for (html, expected, margin) in [
        (table("", ""), [1150, 1150], [75; 4]),
        (table(r#"cellpadding="10""#, ""), [1150, 1150], [75; 4]),
        (table(r#"style="padding:12px""#, ""), [1150, 1150], [75; 4]),
        (table("", r#"style="padding:12px""#), [2800, 1150], [900; 4]),
        (table("", r#"style="padding:0""#), [1000, 1150], [0; 4]),
        (
            table("", r#"style="padding:4px 8px 12px 16px""#),
            [2200, 1150],
            [1200, 600, 300, 900],
        ),
        (
            table("", "").replacen(">b<", r#"><span style="font-size:11pt">b</span><"#, 1),
            [1250, 1150],
            [75; 4],
        ),
        (table("", r#"height="60""#), [4500, 1150], [75; 4]),
        (table("", r#"style="height:60px""#), [4500, 1150], [75; 4]),
        (table(r#"height="200""#, ""), [7500, 7500], [75; 4]),
        (table(r#"style="height:200px""#, ""), [7500, 7500], [75; 4]),
        (
            table("", "").replacen("<tr>", r#"<tr height="60">"#, 1),
            [4500, 1150],
            [75; 4],
        ),
        (
            table("", "").replacen("<tr>", r#"<tr style="height:60px">"#, 1),
            [4500, 1150],
            [75; 4],
        ),
        (
            table("", "").replacen(">b<", r#"><span style="font-size:20pt">b</span><"#, 1),
            [2150, 1150],
            [75; 4],
        ),
    ] {
        let core = pasted(&html);
        assert_eq!(rows(&core), expected, "{html}");
        for saved in reopened(&core) {
            assert_eq!(rows(&saved), expected, "{html}");
            let table = table_in(paragraphs(&saved));
            let own = table.cells[0].effective_padding(&table.padding);
            assert_eq!([own.left, own.right, own.top, own.bottom], margin, "{html}");
        }
    }
}

/// `g-wd-*`, `g-xl-*`, `y-wd-nons`, `z-ns-*`
#[test]
fn word_and_excel_rows_keep_their_height() {
    let cell = |height: &str| {
        format!(
            r#"<td style="padding:0cm 5.4pt 0cm 5.4pt{height}"><p><span style="font-size:11.0pt">가</span></p></td>"#
        )
    };
    let table = format!(
        "<table><thead><tr>{0}</tr></thead><tr>{1}</tr><tr>{0}</tr></table>",
        cell(""),
        cell(";height:45pt")
    );
    for (head, expected) in [
        (WORD, [1382, 4500, 1382]),
        ("<html>", [1100, 4500, 1100]),
        (
            r#"<html xmlns:o="urn:schemas-microsoft-com:office:office">"#,
            [1100, 4500, 1100],
        ),
        (
            r#"<html xmlns:w="urn:schemas-microsoft-com:office:word">"#,
            [1100, 4500, 1100],
        ),
    ] {
        let core = pasted(&format!("{head}<body>{table}</body></html>"));
        assert_eq!(rows(&core), expected, "{head}");
        for saved in reopened(&core) {
            assert_eq!(rows(&saved), expected, "{head}");
        }
    }
    let core = pasted(&format!(
        r#"{EXCEL}<body><table><tr height=23 style='height:17.0pt'><td height=23 style='height:17.0pt'><p style="font-size:11pt">가</p></td><td><p style="font-size:11pt;text-align:right">10</p></td></tr></table></body></html>"#
    ));
    assert_eq!(rows(&core), [1700]);
    let number = &table_in(paragraphs(&core)).cells[1].paragraphs[0];
    let shape = &core.document().doc_info.para_shapes[usize::from(number.para_shape_id)];
    assert_eq!(shape.alignment, Alignment::Right);
}

/// 너비를 적지 않은 열은 내용에 맞추고, 긴 글은 글이 놓일 폭에서 줄을 바꾼다.
#[test]
fn columns_without_a_width_fit_their_content() {
    let widths = |core: &DocumentCore| {
        let table = table_in(paragraphs(core));
        assert_eq!(
            table.common.width,
            table.get_column_widths().iter().sum::<u32>()
        );
        table.get_column_widths()
    };
    let core = pasted(SMALL);
    assert_eq!(rows(&core), [1150], "짧은 글은 줄을 바꾸지 않는다");
    let short = widths(&core);
    assert!(
        short.iter().all(|width| (500..2500).contains(width)),
        "{short:?}"
    );

    let long = "긴 글이 한 칸에 들어 있어서 한 줄에 다 들어가지 않는 문장입니다. ".repeat(6);
    let core = pasted(&format!(
        "<table><tr><td>짧은 글</td><td>{long}</td></tr></table>"
    ));
    let found = widths(&core);
    let total: u32 = found.iter().sum();
    assert!((42000..=42520 - 282).contains(&total), "{found:?}");
    assert!(found[0] < found[1] / 4, "{found:?}");
    assert!(rows(&core)[0] > 1150 * 3);

    // 준 너비와 열 너비는 그대로다. 너비가 없는 열만 내용에 맞춘다.
    let core = pasted(r#"<table width="400"><tr><td>a</td><td>긴 글</td></tr></table>"#);
    assert_eq!(widths(&core), [15000, 15000]);
    // `b-w-tdpct`, `d-tdpct*`: 칸의 비율은 표 너비가 있을 때만 쓴다.
    let cells = r#"<tr><td width="30%">a</td><td style="width:70%">b</td></tr>"#;
    let core = pasted(&format!(r#"<table width="100%">{cells}</table>"#));
    assert_eq!(widths(&core), [12756, 29764]);
    let core = pasted(&format!("<table>{cells}</table>"));
    assert!(widths(&core).iter().sum::<u32>() < 3000);
    let core = pasted(r#"<table><tr><td style="width:100pt">a</td><td>b</td></tr></table>"#);
    let found = widths(&core);
    assert!(found[0] == 10000 && found[1] < 1500, "{found:?}");
}

/// 표 너비 100%는 그 표가 놓이는 칸이나 글상자의 글 폭이고, 표는 어디서나 문단에 띄운다.
#[test]
fn full_width_is_the_width_of_the_place() {
    let html = r#"<table width="100%"><tr><td>a</td><td>b</td></tr></table>"#;
    let mut core = with_text("");
    let made = core.create_table_native(0, 0, 0, 2, 2).expect("table");
    let (para, control) = (field(&made, "paraIdx"), field(&made, "controlIdx"));
    core.paste_html_in_cell_by_path_native(0, para, &[(control, 0, 0)], 0, html)
        .expect("paste");
    let outer = table_in(paragraphs(&core));
    let padding = outer.cells[0].effective_padding(&outer.padding);
    let place = outer.cells[0].width - padding.left as u32 - padding.right as u32;
    assert_eq!(
        table_in(&outer.cells[0].paragraphs).common.width,
        place,
        "칸"
    );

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
    let (para, control) = (field(&made, "paraIdx"), field(&made, "controlIdx"));
    core.paste_html_in_cell_by_path_native(0, para, &[(control, 0, 0)], 0, html)
        .expect("paste");
    let Control::Shape(shape) = &paragraphs(&core)[para].controls[control] else {
        panic!("text box")
    };
    let text_box = shape
        .drawing()
        .and_then(|drawing| drawing.text_box.as_ref())
        .expect("text box");
    let table = table_in(&text_box.paragraphs);
    assert_eq!(
        table.common.width,
        20000 - text_box.margin_left as u32 - text_box.margin_right as u32,
        "글상자"
    );
}

/// 한컴은 HTML의 제목 줄을 표시하지 않지만, 되풀이할 줄을 알면 쪽마다 제목이 보인다.
#[test]
fn header_rows_are_the_thead_or_all_th_rows() {
    let headers = |html: &str| table_in(paragraphs(&pasted(html))).leading_header_rows();
    let body = "<tr><td>c</td><td>d</td></tr>";
    for (head, expected) in [
        (
            "<thead><tr><td>a</td><td>b</td></tr></thead>".to_string(),
            vec![0],
        ),
        ("<tr><th>a</th><th>b</th></tr>".to_string(), vec![0]),
        (
            "<thead><tr><th>a</th></tr><tr><td>b</td></tr></thead>".to_string(),
            vec![0, 1],
        ),
        ("<tr><th>a</th><td>b</td></tr>".to_string(), vec![]),
        (body.to_string(), vec![]),
    ] {
        assert_eq!(
            headers(&format!("<table>{head}{body}</table>")),
            expected,
            "{head}"
        );
    }
    assert_eq!(
        headers("<table><tr><th>a</th></tr><tr><th>b</th></tr></table>"),
        Vec::<usize>::new(),
        "본문 줄이 없는 표"
    );
}

/// `e-*`, `b-f-*`: 표는 캐럿 문단을 나누지 않고 그 자리에 앵커만 두며, 표 바로 뒤의 글은 표의 문단에 잇는다.
#[test]
fn a_table_does_not_split_the_paragraph_it_is_pasted_into() {
    let second = SMALL.replace("r0", "s0");
    for (at, html, expected) in [
        (4, SMALL.to_string(), vec!["HOST[T]TEXT"]),
        (0, SMALL.to_string(), vec!["[T]HOSTTEXT"]),
        (8, SMALL.to_string(), vec!["HOSTTEXT[T]"]),
        (
            4,
            format!("BEFORE {SMALL} BEHIND"),
            vec!["HOSTBEFORE", "[T]BEHINDTEXT"],
        ),
        (
            4,
            format!("<p>BEFORE</p>{SMALL}<p>BEHIND</p>"),
            vec!["HOSTBEFORE", "[T]", "BEHINDTEXT"],
        ),
        (4, format!("{SMALL}{second}"), vec!["HOST[T]", "[T]TEXT"]),
        (
            4,
            format!("{SMALL}<br>{second}"),
            vec!["HOST[T]", "[T]TEXT"],
        ),
        (
            4,
            format!("{SMALL}<br>BEHIND"),
            vec!["HOST[T]", "BEHINDTEXT"],
        ),
    ] {
        let mut core = with_text("HOSTTEXT");
        core.paste_html_native(0, 0, at, &html).expect("paste");
        assert_eq!(lines(&core), expected, "{at}: {html}");
        for saved in reopened(&core) {
            assert_eq!(lines(&saved), expected, "{at}: {html}");
        }
    }
}

/// 빈 문단에 붙이면 표와 함께 온 첫 문단의 모양도 받는다.
#[test]
fn an_empty_paragraph_takes_the_shape_of_the_first_pasted_one() {
    for html in [
        format!(r#"<p style="text-align:center">제목</p>{SMALL}<p>끝</p>"#),
        format!(r#"<p style="text-align:center">제목</p>{SMALL}"#),
    ] {
        let mut core = with_text("");
        core.paste_html_native(0, 0, 0, &html).expect("paste");
        let shape = usize::from(paragraphs(&core)[0].para_shape_id);
        assert_eq!(paragraphs(&core)[0].text, "제목");
        assert_eq!(
            core.document().doc_info.para_shapes[shape].alignment,
            Alignment::Center
        );
    }
}
