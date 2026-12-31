//! HTML 붙이기가 태그 이름을 끝까지 맞춰 읽고, 칸이 모자란 표를 온전한 격자로 만드는지 검사한다.
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::table::Table;

fn table_in(paragraphs: &[Paragraph]) -> Option<&Table> {
    paragraphs
        .iter()
        .flat_map(|p| &p.controls)
        .find_map(|control| match control {
            Control::Table(table) => Some(table.as_ref()),
            _ => None,
        })
}

fn texts(paragraphs: &[Paragraph]) -> Vec<&str> {
    paragraphs.iter().map(|p| p.text.as_str()).collect()
}

/// 모든 자리를 칸 하나씩만 덮는지. 빈 자리가 있는 HWPX 는 한컴 2024 가 열다가 꺼진다.
fn assert_whole(table: &Table, html: &str) {
    let mut covered = vec![0; usize::from(table.row_count) * usize::from(table.col_count)];
    for cell in &table.cells {
        for row in cell.row..cell.row + cell.row_span {
            for col in cell.col..cell.col + cell.col_span {
                covered[usize::from(row) * usize::from(table.col_count) + usize::from(col)] += 1;
            }
        }
        if let Some(nested) = table_in(&cell.paragraphs) {
            assert_whole(nested, html);
        }
    }
    assert!(
        covered.iter().all(|&count| count == 1),
        "{html}: {covered:?}"
    );
}

fn pasted(html: &str) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.paste_html_native(0, 0, 0, html).unwrap();
    core
}

/// 붙인 표를 두 형식으로 저장하고 다시 열어도 격자가 온전한지 보고, 칸마다 자리·병합·글을 준다.
fn cells(html: &str) -> Vec<(u16, u16, u16, u16, Vec<String>)> {
    let core = pasted(html);
    let read = |core: &DocumentCore| {
        let table = table_in(&core.document().sections[0].paragraphs).expect(html);
        assert_whole(table, html);
        table
            .cells
            .iter()
            .map(|cell| {
                let text = texts(&cell.paragraphs)
                    .into_iter()
                    .map(String::from)
                    .collect();
                (cell.row, cell.col, cell.row_span, cell.col_span, text)
            })
            .collect::<Vec<_>>()
    };
    let cells = read(&core);
    for bytes in [
        core.export_hwp_with_adapter().expect(html),
        core.export_hwpx_native().expect(html),
    ] {
        assert_eq!(
            read(&DocumentCore::from_bytes(&bytes).unwrap()),
            cells,
            "{html}"
        );
    }
    cells
}

fn cell(
    row: u16,
    col: u16,
    down: u16,
    across: u16,
    lines: &[&str],
) -> (u16, u16, u16, u16, Vec<String>) {
    let lines = lines.iter().map(|line| line.to_string()).collect();
    (row, col, down, across, lines)
}

#[test]
fn tags_that_only_share_a_prefix_are_not_paragraphs_rows_or_cells() {
    for (html, expected) in [
        // <path>·<param>·<picture> 는 <p> 가 아니다.
        (
            "<svg><path d=\"M0 0\"/></svg>글<br>둘째",
            vec!["글", "둘째"],
        ),
        (
            "<object><param name=\"a\"></object>글<br>둘째",
            vec!["글", "둘째"],
        ),
        (
            "<p>가<svg><path></path></svg></p><p>나</p>",
            vec!["가", "나"],
        ),
        ("<PRE>코드</PRE>설명<br>둘째", vec!["코드", "설명", "둘째"]),
        ("<p\nclass=\"a\">가</p><p>나</p>", vec!["가", "나"]),
        // <link> 는 <li> 가, <ulx> 는 <ul> 이 아니다.
        ("<link rel=\"a\">글<br>둘째", vec!["글", "둘째"]),
    ] {
        let core = pasted(html);
        assert_eq!(
            texts(&core.document().sections[0].paragraphs),
            expected,
            "{html}"
        );
    }
    assert_eq!(
        cells(
            "<table><tr><td style=\"color:#111111\"><svg><path/></svg>글<br>둘째</td></tr></table>"
        ),
        [cell(0, 0, 1, 1, &["글", "둘째"])]
    );
    // <track> 은 <tr> 이 아니다.
    assert_eq!(
        cells("<table><tr><td rowspan=2><video><track></video>a</td></tr><tr></tr></table>").len(),
        1
    );
    assert_eq!(
        cells("<table><tr><td rowspan=2><video><track></video>a</td></tr></table>"),
        [cell(0, 0, 1, 1, &["a"])]
    );
}

#[test]
fn nested_table_header_groups_do_not_close_the_outer_header_cell() {
    let html = "<table><tr><th>A<table><thead><tr><th>x</th><th>y</th></tr></thead></table></th><td>B</td><td>C</td></tr></table>";
    let cells = cells(html);
    assert_eq!(
        cells
            .iter()
            .map(|cell| (cell.0, cell.1, cell.3))
            .collect::<Vec<_>>(),
        [(0, 0, 1), (0, 1, 1), (0, 2, 1)]
    );
    assert_eq!(
        (cells[1].4.as_slice(), cells[2].4.as_slice()),
        (&["B".to_string()][..], &["C".to_string()][..])
    );
    assert_eq!(cells[0].4[0], "A");
}

#[test]
fn preformatted_text_keeps_its_line_breaks_and_spaces() {
    let core = pasted("<pre>\n가\r\n  나\n</pre><p>다</p>");
    assert_eq!(
        texts(&core.document().sections[0].paragraphs),
        ["가\n  나", "다"]
    );
}

#[test]
fn unquoted_spans_and_missing_cells_become_a_whole_grid() {
    assert_eq!(
        cells("<table border=1><tr><td colspan=3>제목</td></tr><tr><td>가</td><td>나</td><td>다</td></tr></table>"),
        [
            cell(0, 0, 1, 3, &["제목"]),
            cell(1, 0, 1, 1, &["가"]),
            cell(1, 1, 1, 1, &["나"]),
            cell(1, 2, 1, 1, &["다"]),
        ]
    );
    // 모자란 칸은 빈 칸이 되고 마지막 행을 넘는 rowspan 은 잘린다.
    assert_eq!(
        cells("<table><tr><td>a</td><td rowspan=\"9\">b</td><td>c</td></tr><tr><td>d</td></tr></table>"),
        [
            cell(0, 0, 1, 1, &["a"]),
            cell(0, 1, 2, 1, &["b"]),
            cell(0, 2, 1, 1, &["c"]),
            cell(1, 0, 1, 1, &["d"]),
            cell(1, 2, 1, 1, &[""]),
        ]
    );
    assert_eq!(
        cells("<table><tr></tr><tr><td>a</td><td>b</td></tr></table>").len(),
        4
    );
    assert_eq!(
        cells("<table><tr><td rowspan=65535>a</td></tr><tr><td rowspan=65535>b</td></tr></table>"),
        [
            cell(0, 0, 2, 1, &["a"]),
            cell(0, 1, 1, 1, &[""]),
            cell(1, 1, 1, 1, &["b"]),
        ]
    );
    // 빈 자리가 아주 많으면 이어진 자리를 한 칸으로 채운다.
    let wide = format!(
        "<table><tr><td colspan=900>a</td></tr>{}</table>",
        "<tr><td>b</td></tr>".repeat(9)
    );
    assert_eq!(cells(&wide).len(), 19);
}

#[test]
fn pasted_table_drops_a_last_row_that_only_merged_cells_cover() {
    let core = pasted("<table><tr><td rowspan=2>a</td><td rowspan=2>b</td></tr><tr></tr></table>");
    let (at, control) = core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(at, p)| {
            let control = p
                .controls
                .iter()
                .position(|control| matches!(control, Control::Table(_)))?;
            Some((at, control))
        })
        .unwrap();
    let html = core
        .export_control_html_native(0, at, &[], control)
        .unwrap();
    // 저장하면 지울, 셀이 없는 마지막 행은 붙일 때부터 없다.
    assert_eq!(html.matches("<tr>").count(), 1, "{html}");
    assert_eq!(
        cells(&html),
        [cell(0, 0, 1, 1, &["a"]), cell(0, 1, 1, 1, &["b"])]
    );
}

#[test]
fn a_blank_filled_into_a_short_row_keeps_the_copied_widths() {
    let core = pasted("<table data-rhwp-geometry=\"exact\" style=\"width:200pt\"><tr><td style=\"width:60pt\">a</td><td style=\"width:140pt\">b</td></tr><tr><td style=\"width:200pt\">c</td></tr></table>");
    let table = table_in(&core.document().sections[0].paragraphs).unwrap();
    let widths: Vec<_> = table.cells.iter().map(|cell| cell.width).collect();
    assert_eq!(widths[..3], [6000, 14000, 20000]);
}

/// 큰 rowspan 사이의 빈 자리가 행마다 칸이 되면 몇십 KB 로 칸 수십만 개가 생겨 멈춘다.
#[test]
fn blanks_between_tall_cells_do_not_multiply_a_small_table() {
    let html = format!(
        "<table><tr>{}</tr>{}</table>",
        "<td rowspan=65535>a</td><td>b</td>".repeat(250),
        "<tr></tr>".repeat(500)
    );
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    assert!(core.paste_html_native(0, 0, 0, &html).is_err());
    // 표마다 칸이 천 개씩 불어나면 같은 표를 거듭 적은 HTML 이 멈춘다.
    let wide = "<table><tr><td colspan=999>a</td></tr><tr></tr></table>";
    assert_eq!(cells(wide).len(), 2);
    // 행마다 칸이 모자란 큰 표는 그대로 붙는다.
    let ragged = format!(
        "<table><tr><td>a</td><td>b</td><td>c</td></tr>{}</table>",
        "<tr><td>d</td></tr>".repeat(1000)
    );
    let core = pasted(&ragged);
    assert_whole(
        table_in(&core.document().sections[0].paragraphs).unwrap(),
        "ragged",
    );
}

#[test]
fn cut_off_cells_keep_their_text() {
    for (html, text) in [
        ("<table><tr><td>가", "가"),
        ("<table><tr><td>가나다라", "가나다라"),
        ("<table><tr><td>가나다라</tr></table>", "가나다라"),
        ("<table><tr><TD>가나다라</TD></TR></table>", "가나다라"),
    ] {
        assert_eq!(cells(html), [cell(0, 0, 1, 1, &[text])], "{html}");
    }
}

#[test]
fn letters_that_change_length_in_lower_case_do_not_move_the_style() {
    let html = format!(
        "<p title=\"{}\" style=\"font-family:'함초롬바탕'\">글</p>",
        "İ".repeat(20)
    );
    assert_eq!(
        texts(&pasted(&html).document().sections[0].paragraphs),
        ["글"]
    );
}

#[test]
fn an_upper_case_pre_drops_its_last_line_break() {
    let core = pasted("<PRE>가\n나\n</PRE>");
    assert_eq!(texts(&core.document().sections[0].paragraphs), ["가\n나"]);
}
