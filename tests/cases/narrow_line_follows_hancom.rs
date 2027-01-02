//! 검사 유형: 한컴 2024 실측(2026-12-31)과 견준다. 한컴은 표 칸·글상자·단에서 줄에 폭 1440 이상을 준다.
//! 문단 좌우 여백을 뺀 폭이 1440보다 좁으면 두 여백을 모두 버리고 폭 1440으로 나눈다. 들여쓰기와 내어쓰기는
//! 그 줄에서 빼고 1440이 남지 않을 때 따로 버린다.
//! 입력은 "가나다 abc" 한 문단을 한컴에서 저장한 문서다. 파일 이름은 `자리-안쪽 폭-여백`이고 `m`은 좌우 1000에
//! 들여쓰기 500, `i`는 들여쓰기 500, `h`는 내어쓰기 500이다. `size5`는 5pt 글자다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::{control::Control, paragraph::LineSeg, paragraph::Paragraph};
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

const TEXT: &str = "가나다 abc";

/// 시험 문단의 자리: 본문 문단과, 칸·글상자 안이면 (컨트롤, 칸).
fn find(core: &DocumentCore) -> (usize, Option<(usize, usize)>, &Paragraph) {
    for (at, para) in core.document().sections[0].paragraphs.iter().enumerate() {
        if para.text == TEXT {
            return (at, None, para);
        }
        for (control, object) in para.controls.iter().enumerate() {
            let areas: Vec<&[Paragraph]> = match object {
                Control::Table(table) => table.cells.iter().map(|c| &c.paragraphs[..]).collect(),
                Control::Shape(shape) => (shape.drawing())
                    .and_then(|drawing| drawing.text_box.as_ref())
                    .map(|text| &text.paragraphs[..])
                    .into_iter()
                    .collect(),
                _ => Vec::new(),
            };
            for (cell, paragraphs) in areas.into_iter().enumerate() {
                if paragraphs[0].text == TEXT {
                    return (at, Some((control, cell)), &paragraphs[0]);
                }
            }
        }
    }
    panic!("시험 문단이 없다")
}

/// 줄마다 (첫 글자, 원점, 폭, 들여쓰기 적용).
fn lines(core: &DocumentCore) -> Vec<(u32, i32, i32, bool)> {
    (find(core).2.line_segs.iter())
        .map(|line| {
            (
                line.text_start,
                line.column_start,
                line.segment_width,
                line.tag & LineSeg::TAG_INDENTATION != 0,
            )
        })
        .collect()
}

/// 1쪽에 그린 시험 문단의 줄마다 첫 글자의 가로 자리(HWPUNIT).
fn drawn(core: &DocumentCore) -> Vec<f64> {
    fn walk(node: &RenderNode, out: &mut Vec<(f64, f64, String)>) {
        if let RenderNodeType::TextRun(run) = &node.node_type {
            if !run.text.trim().is_empty() {
                out.push((node.bbox.y, node.bbox.x * 75.0, run.text.clone()));
            }
        }
        for child in &node.children {
            walk(child, out);
        }
    }
    let mut runs = Vec::new();
    walk(&core.build_page_render_tree(0).unwrap().root, &mut runs);
    let mut rows: Vec<(f64, f64)> = Vec::new();
    for (y, x, text) in runs {
        // 첫 문단 "TOP"과 오른쪽 칸의 글을 뺀다.
        if !text.chars().all(|c| TEXT.contains(c)) {
            continue;
        }
        match rows.iter_mut().find(|row| (row.0 - y).abs() < 1.0) {
            Some(row) => row.1 = row.1.min(x),
            None => rows.push((y, x)),
        }
    }
    rows.sort_by(|a, b| a.0.total_cmp(&b.0));
    rows.into_iter().map(|row| row.1).collect()
}

#[test]
fn lines_narrower_than_1440_drop_margins_and_indents() {
    // (문서, 한컴 PDF에서 줄마다 첫 글자의 가로 자리)
    let cases: [(&str, &[f64]); 14] = [
        ("cell-1400-m", &[9151.0; 5]),
        ("cell-1500-h", &[9151.0; 5]),
        ("cell-1939-i", &[9151.0; 4]),
        ("cell-1940-i", &[9655.0, 9151.0, 9151.0, 9151.0]),
        ("cell-2000-h", &[9151.0, 9655.0, 9655.0, 9655.0]),
        ("cell-3439-m", &[9151.0; 5]),
        ("cell-3440-m", &[10158.0; 5]),
        ("cell-4000-m", &[10650.0, 10158.0, 10158.0]),
        ("box-800-m", &[8796.0; 5]),
        ("box-2000-m", &[8796.0; 5]),
        ("col-800-m", &[8503.0; 5]),
        ("col-2000-m", &[8503.0; 5]),
        ("size5-1400", &[9151.0; 3]),
        ("size5-3000-m", &[9151.0; 3]),
    ];
    let mut wrong = Vec::new();
    for (name, x) in cases {
        let path = format!(
            "{}/tests/fixtures/narrow_line/{name}.hwpx",
            env!("CARGO_MANIFEST_DIR")
        );
        let mut core = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
        let saved = lines(&core);
        let mut check = |when: &str, core: &DocumentCore| {
            let found = lines(core);
            if found != saved {
                wrong.push(format!("{name} {when}: 줄 {found:?}, 한컴 {saved:?}"));
            }
            let found = drawn(core);
            if found.len() != x.len() || found.iter().zip(x).any(|(a, b)| (a - b).abs() > 40.0) {
                wrong.push(format!("{name} {when}: 자리 {found:.0?}, 한컴 {x:?}"));
            }
        };
        check("연 뒤", &core);
        let (para, cell, _) = find(&core);
        match cell {
            None => {
                core.insert_text_native(0, para, 0, "가").unwrap();
                core.delete_text_native(0, para, 0, 1).unwrap();
            }
            Some((control, cell)) => {
                core.insert_text_in_cell_native(0, para, control, cell, 0, 0, "가")
                    .unwrap();
                core.delete_text_in_cell_native(0, para, control, cell, 0, 0, 1)
                    .unwrap();
            }
        }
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

/// 쪽에서 `text`에 든 글 조각들의 (글, 가로 px)를 위에서 아래로 모은다. `x`는 볼 가로 범위(px)다.
fn stacked(
    core: &DocumentCore,
    page: u32,
    x: std::ops::Range<f64>,
    text: &str,
) -> Vec<(String, f64)> {
    fn walk(node: &RenderNode, out: &mut Vec<(f64, f64, String)>) {
        if let RenderNodeType::TextRun(run) = &node.node_type {
            out.push((node.bbox.y, node.bbox.x, run.text.trim().to_string()));
        }
        for child in &node.children {
            walk(child, out);
        }
    }
    let mut runs = Vec::new();
    walk(&core.build_page_render_tree(page).unwrap().root, &mut runs);
    runs.retain(|(_, at, run)| !run.is_empty() && x.contains(at) && text.contains(run.as_str()));
    runs.sort_by(|a, b| a.0.total_cmp(&b.0));
    runs.into_iter().map(|(_, at, run)| (run, at)).collect()
}

/// 저장한 줄은 한컴 PDF의 자리에 그대로 그린다. 편람 바탕쪽의 세로 제목은 높이만 줄인 글상자에서 폭 1440인 줄에
/// 한 글자씩 저장했고, 사이냅 변환 문서는 1440보다 좁은 줄을 문단 여백 자리에 저장했다. 저장한 자리가 여백과 다른
/// 좁은 줄(74312 7쪽)은 여백을 버리고 그린다.
#[test]
fn stored_narrow_lines_stay_where_hancom_draws_them() {
    // (문서, 쪽, 볼 가로 범위, 글, 한컴 PDF에서 글자의 가로 px)
    let cases = [
        (
            "samples/2025 행정업무운영 편람(최종).hwpx",
            252,
            670.0..705.0,
            "행정업무의관리",
            680.6,
        ),
        (
            "tests/fixtures/issue8406/synam-001.hwpx",
            9,
            35.0..70.0,
            "해당자",
            51.8,
        ),
        (
            "samples/hwpx/issue2019_floating_form_74312.hwpx",
            6,
            630.0..645.0,
            "일",
            636.2,
        ),
    ];
    for (path, page, range, text, x) in cases {
        let bytes = std::fs::read(format!("{}/{path}", env!("CARGO_MANIFEST_DIR"))).unwrap();
        let core = DocumentCore::from_bytes(&bytes).unwrap();
        let found = stacked(&core, page, range, text);
        let glyphs: Vec<String> = text.chars().map(String::from).collect();
        let drawn: Vec<String> = found.iter().map(|run| run.0.clone()).collect();
        assert!(
            drawn.windows(glyphs.len()).any(|run| run == glyphs),
            "{path}: {found:?}"
        );
        assert!(
            found
                .iter()
                .filter(|run| glyphs.contains(&run.0))
                .all(|run| (run.1 - x).abs() < 1.0),
            "{path}: {found:?}, 한컴 {x}"
        );
    }
}
