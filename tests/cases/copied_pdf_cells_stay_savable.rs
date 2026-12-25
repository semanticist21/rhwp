//! PDF에서 가져온 표의 셀 테두리는 셀에 든 그림이다. 그 셀을 셀로 붙여도 문서를 저장할 수 있고, 다시 열어도 같은
//! 그림이 보여야 한다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::shape::CommonObjAttr;
use rhwp::model::table::Table;

type CellPath = Vec<(usize, usize, usize)>;

const FIXTURES: [&str; 2] = ["pdf-nested-dash", "pdf-retained-pen"];
const MODES: [&str; 6] = ["overwrite", "content", "left", "right", "up", "down"];

fn open(name: &str) -> DocumentCore {
    let path = format!(
        "{}/tests/fixtures/pdf_cell_borders/{name}.hwp",
        env!("CARGO_MANIFEST_DIR")
    );
    let mut core = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    core.convert_to_editable_native().unwrap();
    core
}

fn common(control: &Control) -> Option<&CommonObjAttr> {
    match control {
        Control::Shape(shape) => Some(shape.common()),
        Control::Picture(picture) => Some(&picture.common),
        _ => None,
    }
}

/// 문서의 모든 표를 본문 문단과 셀 경로로 센다.
fn tables(core: &DocumentCore) -> Vec<(usize, CellPath, &Table)> {
    fn visit<'a>(
        paragraphs: &'a [Paragraph],
        root: Option<usize>,
        path: &CellPath,
        out: &mut Vec<(usize, CellPath, &'a Table)>,
    ) {
        for (pi, para) in paragraphs.iter().enumerate() {
            for (ci, control) in para.controls.iter().enumerate() {
                let Control::Table(table) = control else {
                    continue;
                };
                let mut path = path.clone();
                if let Some(last) = path.last_mut() {
                    last.2 = pi;
                }
                path.push((ci, 0, 0));
                out.push((root.unwrap_or(pi), path.clone(), table));
                for (cell, value) in table.cells.iter().enumerate() {
                    path.last_mut().unwrap().1 = cell;
                    visit(&value.paragraphs, root.or(Some(pi)), &path, out);
                }
            }
        }
    }
    let mut out = Vec::new();
    visit(
        &core.document().sections[0].paragraphs,
        None,
        &Vec::new(),
        &mut out,
    );
    out
}

/// 셀마다 테두리 노릇을 하는 그림의 수.
fn owned(table: &Table) -> Vec<usize> {
    (table.cells.iter())
        .map(|cell| {
            (cell.paragraphs.iter().flat_map(|p| &p.controls))
                .filter_map(common)
                .filter(|common| common.cell_border_paint.is_some() || common.cell_frame_paint)
                .count()
        })
        .collect()
}

/// 쪽마다 그린 그림·선·글자. 자리는 소수 둘째 자리까지 본다.
fn pages(core: &DocumentCore) -> Vec<String> {
    let round = |part: &str| match part.parse::<f64>() {
        Ok(value) => format!("{value:.2}"),
        Err(_) => part.to_string(),
    };
    let mut out = Vec::new();
    for page in 0..core.page_count() {
        let svg = core.render_page_svg_native(page).unwrap();
        for element in svg.split('<') {
            if ["image", "path", "text"]
                .iter()
                .any(|tag| element.starts_with(tag))
            {
                let number = |c: char| c.is_ascii_digit() || c == '.' || c == '-';
                let mut line = format!("{page} ");
                let mut rest = element;
                while !rest.is_empty() {
                    let same = number(rest.chars().next().unwrap());
                    let end = rest.find(|c| number(c) != same).unwrap_or(rest.len());
                    line += &if same {
                        round(&rest[..end])
                    } else {
                        rest[..end].to_string()
                    };
                    rest = &rest[end..];
                }
                out.push(line);
            }
        }
    }
    out
}

/// HWP와 HWPX로 저장해 다시 연다.
fn save(core: &DocumentCore, label: &str) -> [(&'static str, DocumentCore); 2] {
    [
        ("HWP", core.export_hwp_with_adapter_snapshot()),
        ("HWPX", core.export_hwpx_native()),
    ]
    .map(|(format, bytes)| {
        let bytes = bytes.unwrap_or_else(|error| panic!("{label}, {format}: {error}"));
        (format, DocumentCore::from_bytes(&bytes).unwrap())
    })
}

/// 다시 연 문서가 지금과 같게 그려지는지 본다.
fn check(core: &DocumentCore, label: &str) {
    let shown = pages(core);
    for (format, reopened) in save(core, label) {
        let again = pages(&reopened);
        let differs = shown.iter().zip(&again).find(|(a, b)| a != b);
        assert!(
            shown.len() == again.len() && differs.is_none(),
            "{label}, {format}: {} → {}, {differs:.300?}",
            shown.len(),
            again.len()
        );
    }
}

/// 테두리 그림이 든 표의 번호.
fn bordered(core: &DocumentCore) -> Vec<u32> {
    (tables(core).iter())
        .filter(|(_, _, table)| owned(table).iter().any(|&count| count > 0))
        .map(|(_, _, table)| table.common.instance_id)
        .collect()
}

fn find(core: &DocumentCore, id: u32) -> (usize, CellPath, Table) {
    let (para, path, table) = (tables(core).into_iter())
        .find(|(_, _, table)| table.common.instance_id == id)
        .unwrap();
    (para, path, table.clone())
}

fn add_table(core: &mut DocumentCore) -> u32 {
    let before: Vec<u32> = (tables(core).iter())
        .map(|(_, _, table)| table.common.instance_id)
        .collect();
    core.create_table_native(0, 0, 0, 2, 2).unwrap();
    (tables(core).iter())
        .map(|(_, _, table)| table.common.instance_id)
        .find(|id| !before.contains(id))
        .unwrap()
}

fn sources() -> Vec<(&'static str, u32)> {
    let sources: Vec<_> = (FIXTURES.into_iter())
        .flat_map(|name| bordered(&open(name)).into_iter().map(move |id| (name, id)))
        .collect();
    assert!(sources.len() >= 2);
    sources
}

/// 가져온 그대로의 표가 줄 넣기를 받는가.
fn accepts_a_line(name: &str, source: u32) -> bool {
    let mut core = open(name);
    let (para, path, _) = find(&core, source);
    core.edit_table_lines_by_path(0, para, &path, true, false, 0, true)
        .is_ok()
}

#[test]
fn pasted_cells_can_be_saved_in_every_mode() {
    for (name, source) in sources() {
        for mode in MODES {
            for target in ["같은 표", "다른 표", "다른 문서"] {
                let label = format!("{name}의 {source}, {target}, {mode}");
                let mut core = open(name);
                let (para, path, table) = find(&core, source);
                let last = (table.row_count - 1, table.col_count - 1);
                core.copy_table_cells_by_path(0, para, &path, (0, 0, last.0, last.1))
                    .unwrap();
                let id = match target {
                    "같은 표" => source,
                    "다른 표" => add_table(&mut core),
                    _ => {
                        let bytes = core.export_clipboard_native().unwrap();
                        let fragment = DocumentCore::from_bytes(&bytes).unwrap();
                        core = DocumentCore::new_empty();
                        core.create_blank_document_native().unwrap();
                        core.import_clipboard_native(fragment.document()).unwrap();
                        add_table(&mut core)
                    }
                };
                check(&core, &format!("{label}, 붙이기 전"));
                let (para, path, _) = find(&core, id);
                core.paste_table_cells_by_path(0, para, &path, 0, 0, mode)
                    .unwrap();
                check(&core, &label);
                if target == "다른 표" {
                    assert_eq!(owned(&find(&core, source).2), owned(&table), "{label}");
                }
                let (para, path, _) = find(&core, id);
                let inserted = core.edit_table_lines_by_path(0, para, &path, true, false, 0, true);
                // 붙이기 전에도 줄을 넣지 못하던 표만 붙인 뒤에 거절할 수 있다.
                if target != "같은 표" || accepts_a_line(name, source) {
                    inserted.unwrap_or_else(|error| panic!("{label}, 줄 넣기: {error}"));
                }
                save(&core, &format!("{label}, 줄 넣기"));
            }
        }
    }
}

#[test]
fn cells_pasted_with_rows_and_columns_swapped_can_be_saved() {
    for (name, source) in sources() {
        let mut core = open(name);
        let (para, path, table) = find(&core, source);
        let last = (table.row_count - 1, table.col_count - 1);
        core.copy_table_cells_transposed_by_path(0, para, &path, (0, 0, last.0, last.1))
            .unwrap();
        core.paste_table_cells_transposed_as_new_table_native(0, 0, 0)
            .unwrap();
        check(&core, name);
        assert_eq!(owned(&find(&core, source).2), owned(&table), "{name}");
    }
}

/// 칸 안의 표에 붙여도(행·열을 바꾸든 그대로든) 원래 셀의 테두리를 잃지 않고 저장하고, 자란 표를 같은 자리에 그린다.
#[test]
fn cells_swapped_into_a_nested_table_can_be_saved() {
    for (name, source) in sources() {
        for swapped in [true, false] {
            let label = format!("{name}의 {source}, 행·열 바꿈 {swapped}");
            let mut core = open(name);
            let (para, path, table) = find(&core, source);
            let range = (0, 0, table.row_count - 1, table.col_count - 1);
            if swapped {
                core.copy_table_cells_transposed_by_path(0, para, &path, range)
            } else {
                core.copy_table_cells_by_path(0, para, &path, range)
            }
            .unwrap();
            let id = add_table(&mut core);
            let (host, outer, _) = find(&core, id);
            let (rows, cols) = (table.col_count, table.row_count);
            core.create_table_in_cell_by_path_native(
                0, host, &outer, 0, rows, cols, None, None, true,
            )
            .unwrap();
            let (para, path) = (tables(&core).into_iter())
                .find(|(para, path, _)| *para == host && path.len() == 2 && path[0].0 == outer[0].0)
                .map(|(para, path, _)| (para, path))
                .unwrap();
            if swapped {
                core.paste_table_cells_transposed_by_path(0, para, &path, 0, 0)
            } else {
                core.paste_table_cells_by_path(0, para, &path, 0, 0, "overwrite")
            }
            .unwrap();
            check(&core, &label);
            assert_eq!(owned(&find(&core, source).2), owned(&table), "{label}");
        }
    }
}

/// 셀 하나나 보통 표의 셀을 테두리 그림이 든 표에 끼워 넣어도 그 표에 줄과 칸을 더 넣을 수 있다.
#[test]
fn a_table_with_drawn_borders_takes_lines_after_cells_are_inserted() {
    for (name, source) in sources() {
        for mode in &MODES[2..] {
            for from_plain in [false, true] {
                let label = format!("{name}의 {source}, {mode}, 보통 표에서 {from_plain}");
                let mut core = open(name);
                let from = if from_plain {
                    add_table(&mut core)
                } else {
                    source
                };
                let (para, path, _) = find(&core, from);
                core.copy_table_cells_by_path(0, para, &path, (0, 0, 0, 0))
                    .unwrap();
                let (para, path, table) = find(&core, source);
                let last = (table.row_count - 1, table.col_count - 1);
                core.paste_table_cells_by_path(0, para, &path, last.0, last.1, mode)
                    .unwrap_or_else(|error| panic!("{label}: {error}"));
                check(&core, &label);
                for row in [true, false] {
                    core.edit_table_lines_by_path(0, para, &path, row, false, 0, true)
                        .unwrap_or_else(|error| panic!("{label}, 줄 {row}: {error}"));
                }
                save(&core, &format!("{label}, 줄·칸 넣기"));
            }
        }
    }
}

/// 테두리 노릇을 하는 그림의 수. 셀 앞에 그리는 자리만 지닌 보통 그림은 세지 않는다.
fn borders(table: &Table) -> usize {
    (table.cells.iter())
        .flat_map(|cell| &cell.paragraphs)
        .flat_map(|para| &para.controls)
        .filter_map(common)
        .filter(|common| common.cell_border_paint.is_some())
        .count()
}

/// 표 첫 셀의 글을 모두 골라 복사하고 그 끝(문단, 논리 자리)을 돌려준다.
fn copy_cell_text(core: &mut DocumentCore, source: u32) -> (usize, usize) {
    let (para, path, table) = find(core, source);
    let last = table.cells[0].paragraphs.len() - 1;
    let end = (0..200)
        .rev()
        .find(|&end| {
            core.copy_selection_in_cell_by_path_logical_native(0, para, &path, 0, 0, last, end)
                .is_ok()
        })
        .unwrap();
    (last, end)
}

/// 셀의 글을 골라 다른 표에 글로 붙이면 따라온 테두리 그림은 그 표의 테두리가 아니다.
#[test]
fn cell_text_pasted_into_another_table_brings_no_borders() {
    for (name, source) in sources() {
        for by_path in [true, false] {
            let label = format!("{name}의 {source}, 경로 {by_path}");
            let mut core = open(name);
            copy_cell_text(&mut core, source);
            let id = add_table(&mut core);
            let (para, path, _) = find(&core, id);
            if by_path {
                core.paste_internal_in_cell_by_path_native(0, para, &path, 0)
            } else {
                core.paste_internal_in_cell_native(0, para, path[0].0, 0, 0, 0)
            }
            .unwrap();
            assert_eq!(borders(&find(&core, id).2), 0, "{label}");
            check(&core, &label);
            for row in [true, false] {
                core.edit_table_lines_by_path(0, para, &path, row, false, 0, true)
                    .unwrap_or_else(|error| panic!("{label}, 줄 {row}: {error}"));
            }
            save(&core, &format!("{label}, 줄·칸 넣기"));
        }
    }
}

/// 테두리 그림이 든 표의 다른 셀에 글로 붙이면 그 셀의 제 테두리만 남는다.
#[test]
fn cell_text_pasted_into_another_cell_adds_no_borders() {
    for (name, source) in sources() {
        let label = format!("{name}의 {source}");
        let mut core = open(name);
        copy_cell_text(&mut core, source);
        let (para, path, table) = find(&core, source);
        let mut target = path.clone();
        target.last_mut().unwrap().1 = table.cells.len() - 1;
        core.paste_internal_in_cell_by_path_native(0, para, &target, 0)
            .unwrap();
        assert_eq!(borders(&find(&core, source).2), borders(&table), "{label}");
        save(&core, &label);
    }
}

/// 셀의 글을 모두 오려 그 셀에 되붙이면 함께 지워진 테두리도 그 셀의 테두리로 돌아온다.
#[test]
fn cell_text_cut_and_pasted_back_keeps_its_borders() {
    let mut cut = 0;
    for (name, source) in sources() {
        let label = format!("{name}의 {source}");
        let mut core = open(name);
        let (para, path, table) = find(&core, source);
        let (last, end) = copy_cell_text(&mut core, source);
        core.delete_range_in_cell_logical_by_path(0, para, &path, 0, 0, last, end)
            .unwrap();
        cut += borders(&table) - borders(&find(&core, source).2);
        core.paste_internal_in_cell_by_path_native(0, para, &path, 0)
            .unwrap();
        assert_eq!(borders(&find(&core, source).2), borders(&table), "{label}");
        core.edit_table_lines_by_path(0, para, &path, true, false, 0, true)
            .unwrap_or_else(|error| panic!("{label}, 줄 넣기: {error}"));
        save(&core, &label);
    }
    assert!(cut > 0, "오린 글에 테두리가 딸려 나가야 한다");
}

/// 전에 붙여 이미 번호가 겹친 문서(복구한 사본)도 저장한다.
#[test]
fn a_document_with_ambiguous_border_owners_can_be_saved() {
    for (name, source) in sources() {
        let mut core = open(name);
        let (_, _, source) = find(&core, source);
        let id = add_table(&mut core);
        let (para, path, _) = find(&core, id);
        assert_eq!(path.len(), 1);
        let section = &mut core.document_mut().sections[0];
        section.raw_stream = None;
        let Control::Table(table) = &mut section.paragraphs[para].controls[path[0].0] else {
            panic!("표가 아니다");
        };
        table.cells[0].paragraphs = source.cells[0].paragraphs.clone();
        let document = core.document().clone();
        core.set_document(document);
        let drawn = |core: &DocumentCore| {
            (pages(core).iter())
                .filter(|line| !line.contains(" text"))
                .count()
        };
        for (format, reopened) in save(&core, name) {
            assert_eq!(drawn(&reopened), drawn(&core), "{name}, {format}");
        }
    }
}
