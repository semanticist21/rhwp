//! 고정형 — 칸 안 자리 차지 개체 다음 문단은 앞 문단 줄 끝 + 문단 간격과 개체 아래 끝 가운데 아래쪽에서 시작한다.
//! 갱신 2026-12-31 KST.
//! 측정 해당 없음 — 한컴이 저장한 줄 자리(HWPX `vertpos`)를 고쳤다 되돌린 문서의 줄 자리와 견준다.

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::shape::{TextWrap, VertRelTo};

type CellPath = Vec<(usize, usize, usize)>;

fn hosts_block_table(para: &Paragraph) -> bool {
    para.controls.iter().any(|control| {
        matches!(control, Control::Table(table)
            if !table.common.treat_as_char
                && table.common.text_wrap == TextWrap::TopAndBottom
                && table.common.vert_rel_to == VertRelTo::Para)
    })
}

fn tops(paragraphs: &[Paragraph]) -> Vec<i32> {
    (paragraphs.iter())
        .filter_map(|para| para.line_segs.first())
        .map(|line| line.vertical_pos)
        .collect()
}

/// 표 문단 다음 문단까지 줄이 위에서 아래로 이어지는 칸과 그 문단 수.
fn cells(
    paragraphs: &[Paragraph],
    at: Option<(usize, CellPath)>,
    out: &mut Vec<(usize, CellPath, usize)>,
) {
    if let Some((body, path)) = &at {
        let host = paragraphs.iter().rposition(hosts_block_table);
        let checked = host.map_or(0, |host| host + 2);
        if host.is_some_and(|host| host > 0) && checked <= paragraphs.len() {
            let tops = tops(&paragraphs[..checked]);
            if tops.len() == checked && tops.windows(2).all(|pair| pair[0] < pair[1]) {
                out.push((*body, path.clone(), checked));
            }
        }
    }
    for (index, para) in paragraphs.iter().enumerate() {
        for (control, table) in para.controls.iter().enumerate() {
            let Control::Table(table) = table else {
                continue;
            };
            for (cell, inner) in table.cells.iter().enumerate() {
                let (body, mut path) = at.clone().unwrap_or((index, Vec::new()));
                if let Some(last) = path.last_mut() {
                    last.2 = index;
                }
                path.push((control, cell, 0));
                cells(&inner.paragraphs, Some((body, path)), out);
            }
        }
    }
}

fn cell_paragraphs<'a>(
    core: &'a DocumentCore,
    body: usize,
    path: &[(usize, usize, usize)],
) -> &'a [Paragraph] {
    let mut paragraphs: &[Paragraph] = &core.document().sections[0].paragraphs;
    let mut index = body;
    for &(control, cell, para) in path {
        let Control::Table(table) = &paragraphs[index].controls[control] else {
            panic!("표가 아니다");
        };
        paragraphs = &table.cells[cell].paragraphs;
        index = para;
    }
    paragraphs
}

#[test]
fn the_paragraph_below_a_block_table_returns_to_hancoms_line() {
    let mut checked = 0;
    for path in [
        "samples/hwpx/pr-1674.hwpx",
        "samples/issue1770_rowsplit_tolerance.hwpx",
        "samples/issue1891/86712_regulatory_analysis.hwpx",
        "samples/issue7196/156760012_page_top_spacing_trim.hwpx",
        "samples/task2097/75544_pii_bunseok.hwpx",
    ] {
        let mut core = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
        let mut hosts = Vec::new();
        cells(&core.document().sections[0].paragraphs, None, &mut hosts);
        for (body, cell, count) in hosts {
            let stored = tops(&cell_paragraphs(&core, body, &cell)[..count]);
            core.insert_text_in_cell_by_path(0, body, &cell, 0, "가")
                .unwrap();
            core.delete_text_in_cell_by_path(0, body, &cell, 0, 1)
                .unwrap();
            let returned = tops(&cell_paragraphs(&core, body, &cell)[..count]);
            assert_eq!(returned, stored, "{path} 문단 {body} 칸 {cell:?}");
            checked += 1;
        }
    }
    assert!(checked >= 5, "{checked}");
}
