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
        "머리말" => {
            doc.create_header_footer_native(0, true, 0).unwrap();
            let (para, control) = control(&doc, |c| matches!(c, Control::Header(_)));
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
