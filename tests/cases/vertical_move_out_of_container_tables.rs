//! 글상자·캡션·머리말·각주·바탕쪽에 든 표의 칸에서도 위아래로 줄을 옮기고, 표 끝에서는 그 목록의 앞뒤 문단으로 나간다.
//! 더 갈 문단이 없으면 제자리에 있다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::MASTER_PAGE_ROOT_PARA;
use rhwp::model::control::Control;
use rhwp::wasm_api::HwpDocument;
use serde_json::{json, Value};

const CAPTION: usize = 65534;
type Path = Vec<(usize, usize, usize)>;

fn parse(result: &str) -> Value {
    serde_json::from_str(result).unwrap()
}

fn number(value: &Value, key: &str) -> usize {
    value[key].as_u64().unwrap() as usize
}

/// 빈 글 목록 하나를 가진 문서와 그 첫 문단의 자리.
fn container(name: &str) -> (HwpDocument, usize, Path) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let control = |doc: &HwpDocument, wanted: fn(&Control) -> bool| {
        (doc.document().sections[0].paragraphs.iter().enumerate())
            .find_map(|(para, p)| Some((para, p.controls.iter().position(wanted)?)))
            .unwrap()
    };
    match name {
        "글상자" | "캡션" => {
            let made = doc
                .create_shape_control_native(
                    0,
                    0,
                    0,
                    30000,
                    20000,
                    0,
                    0,
                    false,
                    "InFrontOfText",
                    "textbox",
                    false,
                    false,
                    &[],
                )
                .unwrap();
            let made = parse(&made);
            let (para, control) = (number(&made, "paraIdx"), number(&made, "controlIdx"));
            if name == "글상자" {
                return (doc, para, vec![(control, 0, 0)]);
            }
            doc.set_shape_properties_native(0, para, control, r#"{"hasCaption":true}"#)
                .unwrap();
            (doc, para, vec![(control, CAPTION, 0)])
        }
        "각주" => {
            doc.insert_text_native(0, 0, 0, "본문").unwrap();
            doc.insert_footnote_native(0, 0, 1).unwrap();
            let (para, control) = control(&doc, |c| matches!(c, Control::Footnote(_)));
            (doc, para, vec![(control, 0, 0)])
        }
        "미주" => {
            doc.insert_text_native(0, 0, 0, "본문").unwrap();
            doc.insert_endnote_native(0, 0, 1).unwrap();
            let (para, control) = control(&doc, |c| matches!(c, Control::Endnote(_)));
            (doc, para, vec![(control, 0, 0)])
        }
        "머리말" | "꼬리말" => {
            doc.create_header_footer_native(0, name == "머리말", 0)
                .unwrap();
            let (para, control) = control(&doc, |c| {
                matches!(c, Control::Header(_) | Control::Footer(_))
            });
            (doc, para, vec![(control, 0, 0)])
        }
        _ => {
            doc.create_master_page_native(0, r#"{"applyTo":0}"#)
                .unwrap();
            (doc, MASTER_PAGE_ROOT_PARA, vec![(0, 0, 0)])
        }
    }
}

fn steps(path: &Path) -> Value {
    (path.iter())
        .map(|&(control, cell, para)| {
            json!({"controlIndex": control, "cellIndex": cell, "cellParaIndex": para})
        })
        .collect()
}

/// 표를 넣고 그 첫 칸의 자리를 돌려준다. `host`가 비면 본문에 넣는다.
fn add_table(doc: &mut HwpDocument, para: usize, host: &Path, rows: u16) -> (usize, Path) {
    if host.is_empty() {
        let made = parse(&doc.create_table_native(0, para, 0, rows, 1).unwrap());
        let control = number(&made, "controlIdx");
        return (number(&made, "paraIdx"), vec![(control, 0, 0)]);
    }
    let made = doc
        .create_table_in_cell_by_path_native(0, para, host, 0, rows, 1, None, None, true)
        .unwrap();
    let path = (parse(&made)["cellPath"].as_array().unwrap().iter())
        .map(|step| {
            (
                number(step, "controlIndex"),
                number(step, "cellIndex"),
                number(step, "cellParaIndex"),
            )
        })
        .collect();
    (para, path)
}

/// 위아래 두 칸에 여러 줄 문단과 한 글자 문단을 넣은 표. `directions`는 두 칸의 글자 방향이다.
fn two_cells(name: &str, directions: [u8; 2]) -> (HwpDocument, usize, Path) {
    let (host, nested) = match name.split_once(' ') {
        Some((host, _)) => (host, true),
        None => (name, false),
    };
    let (mut doc, mut para, mut path) = if host == "본문" {
        let mut doc = HwpDocument::create_empty();
        doc.create_blank_document_native().unwrap();
        (doc, 0, Vec::new())
    } else {
        container(host)
    };
    if nested {
        (para, path) = add_table(&mut doc, para, &path, 1);
    }
    let (para, first) = add_table(&mut doc, para, &path, 2);
    for (cell, direction) in directions.into_iter().enumerate() {
        let look = json!({"textDirection": direction, "height": 6000}).to_string();
        doc.set_cell_properties_by_cell_path_native(0, para, &first, cell, &look)
            .unwrap();
        let mut at = first.clone();
        at.last_mut().unwrap().1 = cell;
        doc.insert_text_in_cell_by_path(0, para, &at, 0, "가나다라마바사아자차카타둘")
            .unwrap();
        doc.split_paragraph_in_cell_by_path(0, para, &at, 12, None)
            .unwrap();
    }
    (doc, para, first)
}

const PLACES: [&str; 12] = [
    "본문",
    "본문 중첩",
    "글상자",
    "글상자 중첩",
    "캡션",
    "바탕쪽",
    "머리말",
    "꼬리말",
    "머리말 중첩",
    "각주",
    "각주 중첩",
    "미주",
];

/// 표의 칸·문단·글자 자리의 경로.
fn cell_at(first: &Path, cell: usize, index: usize) -> String {
    let mut path = first.clone();
    let last = path.last_mut().unwrap();
    (last.1, last.2) = (cell, index);
    steps(&path).to_string()
}

#[test]
fn line_moves_in_vertical_cells_visit_every_column_in_both_directions() {
    for name in PLACES {
        for directions in [[1, 1], [0, 1], [1, 0]] {
            let (doc, para, first) = two_cells(name, directions);
            let line = |(cell, index, offset): (usize, usize, usize)| {
                let info = doc
                    .get_line_info_in_cell_by_path_native(
                        0,
                        para,
                        &cell_at(&first, cell, index),
                        offset,
                    )
                    .unwrap();
                let info = parse(&info);
                (number(&info, "lineIndex"), number(&info, "lineCount"))
            };
            let mut lines = Vec::new();
            for (cell, direction) in directions.into_iter().enumerate() {
                let count = line((cell, 0, 0)).1;
                assert!(direction == 0 || count > 1, "{name}, {directions:?}");
                lines.extend((0..count).map(|line| (cell, 0, line)));
                lines.push((cell, 1, 0));
            }
            // 목표 자리를 늘 새로 재도, 앞 이동이 준 값을 이어도 줄을 빠뜨리거나 되풀이하지 않는다.
            for keep in [false, true] {
                for delta in [1, -1] {
                    let mut at = if delta > 0 { (0, 0, 0) } else { (1, 1, 0) };
                    let mut preferred = -1.0;
                    let mut seen = vec![(at.0, at.1, line(at).0)];
                    while seen.len() < lines.len() {
                        let moved = if first.len() == 1 && name == "본문" {
                            let (control, _, _) = first[0];
                            doc.move_vertical(
                                0,
                                at.1 as u32,
                                at.2 as u32,
                                delta,
                                preferred,
                                para as u32,
                                control as u32,
                                at.0 as u32,
                                at.1 as u32,
                            )
                        } else {
                            let path = cell_at(&first, at.0, at.1);
                            doc.move_vertical_by_path(
                                0,
                                para as u32,
                                &path,
                                at.2 as u32,
                                delta,
                                preferred,
                            )
                        }
                        .unwrap_or_else(|error| panic!("{name}, {at:?}, {delta}: {error:?}"));
                        let moved = parse(&moved);
                        let step = moved["cellPath"]
                            .as_array()
                            .and_then(|path| path.last())
                            .unwrap_or(&moved);
                        at = (
                            number(step, "cellIndex"),
                            number(step, "cellParaIndex"),
                            number(&moved, "charOffset"),
                        );
                        if keep {
                            preferred = moved["preferredX"].as_f64().unwrap();
                        }
                        seen.push((at.0, at.1, line(at).0));
                    }
                    let mut want = lines.clone();
                    if delta < 0 {
                        want.reverse();
                    }
                    assert_eq!(
                        seen, want,
                        "{name}, {directions:?}, {delta}, 이어 옮김 {keep}"
                    );
                }
            }
        }
    }
}

#[test]
fn a_line_move_in_a_vertical_cell_keeps_the_height_in_the_column() {
    for name in PLACES {
        let (doc, para, first) = two_cells(name, [1, 1]);
        let path = cell_at(&first, 0, 0);
        let info = doc
            .get_line_info_in_cell_by_path_native(0, para, &path, 0)
            .unwrap();
        let second = number(&parse(&info), "charEnd");
        let moved = doc
            .move_vertical_by_path(0, para as u32, &path, 1, 1, -1.0)
            .unwrap();
        assert_eq!(number(&parse(&moved), "charOffset"), second + 1, "{name}");
        let back = doc
            .move_vertical_by_path(0, para as u32, &path, second as u32 + 1, -1, -1.0)
            .unwrap();
        assert_eq!(number(&parse(&back), "charOffset"), 1, "{name}");
    }
}

#[test]
fn home_and_end_stand_at_the_top_and_bottom_of_a_vertical_column() {
    for name in PLACES {
        let (doc, para, first) = two_cells(name, [1, 1]);
        let path = cell_at(&first, 0, 0);
        let rect = |line: usize, at_end: bool| {
            let rect = doc
                .get_cursor_rect_on_line_by_path_native(0, para, &path, line, at_end)
                .unwrap();
            let rect = parse(&rect);
            assert_eq!(rect["vertical"], json!(true), "{name}: {rect}");
            let field = |key: &str| rect[key].as_f64().unwrap();
            (field("x"), field("y"), field("height"))
        };
        let (home, end, next) = (rect(0, false), rect(0, true), rect(1, false));
        // 나뉜 열의 끝은 다음 열 처음이 아니라 그 열 끝 글자의 아래다.
        assert!((home.0 - end.0).abs() < 0.2, "{name}: {home:?} {end:?}");
        assert!(end.1 > home.1 + home.2 * 1.5, "{name}: {home:?} {end:?}");
        assert!(next.0 < home.0 - 5.0, "{name}: {home:?} {next:?}");
        assert!((next.1 - home.1).abs() < 0.2, "{name}: {home:?} {next:?}");
    }
}

#[test]
fn the_caret_leaves_a_table_to_the_paragraphs_of_its_container() {
    for name in ["글상자", "캡션", "각주", "머리말", "바탕쪽"] {
        let (mut doc, para, host) = container(name);
        let made = doc
            .create_table_in_cell_by_path_native(0, para, &host, 0, 1, 1, None, None, true)
            .unwrap();
        let cell: Path = (parse(&made)["cellPath"].as_array().unwrap().iter())
            .map(|step| {
                (
                    number(step, "controlIndex"),
                    number(step, "cellIndex"),
                    number(step, "cellParaIndex"),
                )
            })
            .collect();
        doc.insert_text_in_cell_by_path(0, para, &cell, 0, "첫줄")
            .unwrap();
        doc.split_paragraph_in_cell_by_path(0, para, &cell, 2, None)
            .unwrap();
        let mut second = cell.clone();
        second.last_mut().unwrap().2 = 1;
        doc.insert_text_in_cell_by_path(0, para, &second, 0, "둘째\n셋째")
            .unwrap();
        let step = |path: &Path, offset: usize, delta: i32| {
            let path = steps(path).to_string();
            let moved = doc
                .move_vertical_by_path(0, para as u32, &path, offset as u32, delta, -1.0)
                .unwrap_or_else(|error| panic!("{name}, {delta}: {error:?}"));
            let moved = parse(&moved);
            (moved["cellPath"].clone(), number(&moved, "charOffset"))
        };
        assert_eq!(step(&cell, 0, 1), (steps(&second), 0), "{name}");
        assert_eq!(step(&second, 0, -1), (steps(&cell), 0), "{name}");
        assert_eq!(step(&second, 0, 1), (steps(&second), 3), "{name}");
        // 각주 문단은 내어쓰기라 둘째 줄이 첫 줄의 둘째 글자 앞쯤에서 시작한다.
        let above = usize::from(name == "각주");
        assert_eq!(step(&second, 3, -1), (steps(&second), above), "{name}");
        assert_eq!(step(&cell, 1, -1), (steps(&cell), 1), "{name}");
        let host = cell[..cell.len() - 1].to_vec();
        let (last, outer) = host.split_last().unwrap();
        let mut next = outer.to_vec();
        next.push((last.0, last.1, last.2 + 1));
        let count = doc
            .get_cell_paragraph_count_by_path(0, para as u32, &steps(&host).to_string())
            .unwrap();
        let has_next = last.2 + 1 < count as usize;
        let want = if has_next {
            (steps(&next), 0)
        } else {
            (steps(&second), 4)
        };
        assert_eq!(step(&second, 4, 1).0, want.0, "{name}");
    }
}
