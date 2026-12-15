//! 관계형 — 글 없이 개체만 든 문단의 맞붙은 개체 사이 논리 캐럿에 친 글은 그 사이에 남는다.
//! 칸·중첩 칸(`replaceTextAtCellCaretByPath`)과 본문(`insertTextLogical`)에서 수식(E)·각주(F)를
//! EF·FE·FF·EEE 로 늘어놓고 모든 논리 자리에 넣으며, HWP·HWPX 저장 후 다시 열어도 같다.
//! 시각 측정: 해당 없음 — 문단 글과 컨트롤 순서대로 개체 종류·글자 자리만 견준다.
//!
//! 글이 없는 문단의 컨트롤 자리는 개체를 0, 1, … 로 늘어놓아, 캐럿을 글자 자리로 바꿀 때 둘째 개체부터
//! 다른 글자 자리로 읽혔다. 그래서 사이 자리 입력이 모든 개체 뒤로 갔다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::model::document::Document;
use rhwp::model::paragraph::Paragraph;
use rhwp::wasm_api::HwpDocument;
use serde_json::Value;

/// (글, 컨트롤 순서대로 개체 종류와 글자 자리)
type Summary = (String, Vec<(char, usize)>);

const BODY: usize = 1;

#[derive(Clone, Copy, Debug)]
enum Area {
    Body,
    Cell,
    NestedCell,
}

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

fn summary(paragraph: &Paragraph) -> Summary {
    let objects = paragraph
        .controls
        .iter()
        .zip(paragraph.control_text_positions())
        .filter_map(|(control, at)| match control {
            Control::Equation(_) => Some(('E', at)),
            Control::Footnote(_) => Some(('F', at)),
            _ => None,
        })
        .collect();
    (paragraph.text.clone(), objects)
}

/// 대상 문단. 칸은 표를 따라 내려가 깊이만큼의 첫 칸 문단을 찾는다(저장본 번호와 무관).
fn target(doc: &Document, area: Area) -> &Paragraph {
    let depth = match area {
        Area::Body => return &doc.sections[0].paragraphs[BODY],
        Area::Cell => 1,
        Area::NestedCell => 2,
    };
    let mut paragraph = doc.sections[0]
        .paragraphs
        .iter()
        .find(|p| p.controls.iter().any(|c| matches!(c, Control::Table(_))))
        .unwrap();
    for _ in 0..depth {
        let Some(Control::Table(table)) = paragraph
            .controls
            .iter()
            .find(|c| matches!(c, Control::Table(_)))
        else {
            panic!("표가 없습니다");
        };
        paragraph = &table.cells[0].paragraphs[0];
    }
    paragraph
}

/// 칸 주소: (표 문단, 경로, 경로 JSON).
type CellAddress = (usize, Vec<(usize, usize, usize)>, String);

fn cell_address(doc: &mut HwpDocument, nested: bool) -> CellAddress {
    let table = json(&doc.create_table_native(0, 0, 0, 1, 1).unwrap());
    let para = table["paraIdx"].as_u64().unwrap() as usize;
    let ctrl = table["controlIdx"].as_u64().unwrap() as usize;
    let mut path = vec![(ctrl, 0, 0)];
    if nested {
        let made = json(
            &doc.create_table_in_cell_by_path_native(0, para, &path, 0, 1, 1, None, None, true)
                .unwrap(),
        );
        path = made["cellPath"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                let n = |k: &str| e[k].as_u64().unwrap() as usize;
                (n("controlIndex"), n("cellIndex"), n("cellParaIndex"))
            })
            .collect();
    }
    let path_json = serde_json::to_string(
        &path
            .iter()
            .map(|&(c, cell, p)| {
                serde_json::json!({"controlIndex": c, "cellIndex": cell, "cellParaIndex": p})
            })
            .collect::<Vec<_>>(),
    )
    .unwrap();
    (para, path, path_json)
}

/// 빈 문단에 개체를 차례로 넣은 문서와 칸 주소(본문이면 없음).
fn fixture(area: Area, objects: &str) -> (HwpDocument, Option<CellAddress>) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let address = match area {
        Area::Body => {
            doc.insert_paragraph_native(0, BODY).unwrap();
            None
        }
        Area::Cell => Some(cell_address(&mut doc, false)),
        Area::NestedCell => Some(cell_address(&mut doc, true)),
    };
    for kind in objects.chars() {
        match (&address, kind) {
            (None, 'E') => {
                doc.insert_equation_native(0, BODY, 0, "x", 1000, 0)
                    .unwrap();
            }
            (None, _) => {
                doc.insert_footnote_native(0, BODY, 0).unwrap();
            }
            (Some((para, path, _)), 'E') => {
                doc.insert_equation_by_path_native(0, *para, path, 0, "x", 1000, 0)
                    .unwrap();
            }
            (Some((para, path, _)), _) => {
                doc.insert_footnote_by_path_native(0, *para, path, 0)
                    .unwrap();
            }
        }
    }
    let (text, placed) = summary(target(doc.document(), area));
    assert_eq!(text, "", "{area:?} {objects}");
    let kinds: String = placed.iter().map(|&(kind, _)| kind).collect();
    assert_eq!(kinds, objects, "{area:?}");
    (doc, address)
}

/// 논리 캐럿 `caret` 에 글을 치고 새 캐럿 자리를 돌려준다(앱의 개체 사이 입력과 같은 API).
fn type_at(doc: &mut HwpDocument, address: &Option<CellAddress>, caret: usize, text: &str) -> u64 {
    let result = match address {
        None => doc
            .insert_text_logical(0, BODY as u32, caret as u32, text)
            .unwrap(),
        Some((para, _, path_json)) => doc
            .replace_text_at_cell_caret_by_path(0, *para as u32, path_json, caret as u32, 0, text)
            .unwrap(),
    };
    let result = json(&result);
    assert_eq!(result["ok"], true, "{result}");
    result["logicalOffset"]
        .as_u64()
        .or_else(|| result["charOffset"].as_u64())
        .unwrap()
}

fn assert_saved(doc: &HwpDocument, area: Area, expected: &Summary, case: &str) {
    for (format, bytes) in [
        ("HWP", doc.export_hwp_native().unwrap()),
        ("HWPX", doc.export_hwpx_native().unwrap()),
    ] {
        let reopened = HwpDocument::from_bytes(&bytes).unwrap();
        assert_eq!(
            &summary(target(reopened.document(), area)),
            expected,
            "{case}: {format} 다시 열기"
        );
    }
}

#[test]
fn typing_at_every_slot_of_an_objects_only_paragraph_lands_at_the_caret() {
    for area in [Area::Body, Area::Cell, Area::NestedCell] {
        for objects in ["EF", "FE", "FF", "EEE"] {
            let count = objects.chars().count();
            for caret in 0..=count {
                let case = format!("{area:?} {objects} caret={caret}");
                let (mut doc, address) = fixture(area, objects);
                let next = type_at(&mut doc, &address, caret, "X");
                // 캐럿 앞 개체는 글 앞(0), 뒤 개체는 글 뒤(1)에 남는다.
                let expected: Summary = (
                    "X".into(),
                    objects
                        .chars()
                        .enumerate()
                        .map(|(i, kind)| (kind, usize::from(i >= caret)))
                        .collect(),
                );
                assert_eq!(summary(target(doc.document(), area)), expected, "{case}");
                assert_eq!(next, caret as u64 + 1, "{case}");
                assert_saved(&doc, area, &expected, &case);
            }
        }
    }
}

/// `[수식]가나[각주]` 의 가나를 지우고 그 자리에 치면 두 개체 사이에 든다(앱의 선택 덮어 치기).
#[test]
fn retyping_the_only_text_between_two_objects_keeps_it_between() {
    for area in [Area::Body, Area::Cell, Area::NestedCell] {
        let case = format!("{area:?}");
        let (mut doc, address) = fixture(area, "");
        type_at(&mut doc, &address, 0, "가나");
        match &address {
            None => {
                doc.insert_equation_native(0, BODY, 0, "x", 1000, 0)
                    .unwrap();
                doc.insert_footnote_native(0, BODY, 2).unwrap();
                doc.delete_text_native(0, BODY, 0, 2).unwrap();
            }
            Some((para, path, path_json)) => {
                doc.insert_equation_by_path_native(0, *para, path, 0, "x", 1000, 0)
                    .unwrap();
                doc.insert_footnote_by_path_native(0, *para, path, 2)
                    .unwrap();
                doc.replace_text_at_cell_caret_by_path(0, *para as u32, path_json, 1, 2, "")
                    .unwrap();
            }
        }
        let (text, placed) = summary(target(doc.document(), area));
        let kinds: String = placed.iter().map(|&(kind, _)| kind).collect();
        assert_eq!(
            (text.as_str(), kinds.as_str()),
            ("", "EF"),
            "{case}: 지운 뒤"
        );
        type_at(&mut doc, &address, 1, "완료");
        let expected: Summary = ("완료".into(), vec![('E', 0), ('F', 2)]);
        assert_eq!(summary(target(doc.document(), area)), expected, "{case}");
        assert_saved(&doc, area, &expected, &case);
    }
}
