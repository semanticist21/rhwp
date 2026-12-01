//! 관계형. 중첩 표 칸·글상자 안 표 칸의 차트(OLE)를 쪽 개체 목록이 바깥 칸부터 가장 안쪽 칸까지의
//! 경로로 한 번만 알린다(가장 안쪽 칸 단계를 거듭 싣지 않는다). 한 겹 표 칸 차트는 한 단계 경로다.
//! 앱은 이 경로로 차트를 골라 데이터를 고친다. HWP·HWPX 저장 뒤에도 같다.

use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use rhwp::wasm_api::HwpDocument;
use serde_json::{json, Value};

type Path = Vec<(usize, usize, usize)>;

fn json_path(path: &[(usize, usize, usize)]) -> String {
    json!(path
        .iter()
        .map(|&(c, cell, p)| json!({"controlIndex": c, "cellIndex": cell, "cellParaIndex": p}))
        .collect::<Vec<_>>())
    .to_string()
}

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

/// 문단들 가운데 표가 든 첫 (문단, 컨트롤).
fn table_in(paragraphs: &[Paragraph]) -> (usize, usize) {
    paragraphs
        .iter()
        .enumerate()
        .find_map(|(p, para)| {
            para.controls
                .iter()
                .position(|c| matches!(c, Control::Table(_)))
                .map(|c| (p, c))
        })
        .unwrap()
}

/// 1×2 표(A1 안에 1×1 표)를 둔 문서와 차트를 넣을 두 칸 경로.
fn document() -> (HwpDocument, usize, Vec<(&'static str, Path)>) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "본문").unwrap();
    let table = parse(&doc.create_table(0, 0, 2, 1, 2).unwrap());
    let (tp, tc) = (
        table["paraIdx"].as_u64().unwrap() as usize,
        table["controlIdx"].as_u64().unwrap() as usize,
    );
    doc.create_table_in_cell_by_path_native(0, tp, &[(tc, 0, 0)], 0, 1, 1, None, None, true)
        .unwrap();
    let body = &doc.document().sections[0].paragraphs;
    let Control::Table(outer) = &body[tp].controls[tc] else {
        panic!("표가 아니다");
    };
    let (np, nc) = table_in(&outer.cells[0].paragraphs);
    let paths = vec![
        ("한 겹 칸", vec![(tc, 1, 0)]),
        ("중첩 칸", vec![(tc, 0, np), (nc, 0, 0)]),
    ];
    (doc, tp, paths)
}

/// 쪽 개체 목록의 차트 (바깥 문단, 경로).
fn chart_paths(doc: &HwpDocument) -> Vec<(usize, Path)> {
    let list = parse(&doc.get_page_control_layout(0).unwrap());
    list["controls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|c| c["type"] == "ole")
        .map(|c| {
            let n = |v: &Value| v.as_u64().unwrap() as usize;
            let path = c["cellPath"]
                .as_array()
                .unwrap_or_else(|| panic!("차트에 cellPath가 없다: {c}"))
                .iter()
                .map(|e| {
                    (
                        n(&e["controlIndex"]),
                        n(&e["cellIndex"]),
                        n(&e["cellParaIndex"]),
                    )
                })
                .collect();
            (n(&c["parentParaIdx"]), path)
        })
        .collect()
}

#[test]
fn nested_cell_charts_report_each_cell_step_once() {
    let (mut doc, tp, paths) = document();
    let mut expected = Vec::new();
    for (name, path) in &paths {
        let parent = tp;
        let result = parse(
            &doc.insert_chart_by_path_native(0, parent, path, 0, "column", "", "")
                .unwrap_or_else(|e| panic!("{name}: {e}")),
        );
        assert_eq!(result["ok"], true, "{name}: {result}");
        expected.push((parent, path.clone()));
    }
    let reopened: Vec<HwpDocument> = [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ]
    .iter()
    .map(|bytes| HwpDocument::from_bytes(bytes).unwrap())
    .collect();
    for doc in std::iter::once(&doc).chain(reopened.iter()) {
        let mut got = chart_paths(doc);
        got.sort();
        let mut want = expected.clone();
        want.sort();
        assert_eq!(got, want);
    }
}

/// 한컴 저장본: 본문 2번 문단 글상자의 다섯째 문단에 든 표. 그 B2(칸 3) 차트도 글상자부터 한 번만 알린다.
#[test]
fn textbox_table_chart_reports_each_step_once() {
    let bytes = std::fs::read(format!(
        "{}/tests/fixtures/nested_cell_chart_path/textbox-tables.hwp",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    let mut doc = HwpDocument::from_bytes(&bytes).unwrap();
    let path = vec![(0, 0, 4), (0, 3, 0)];
    let result = parse(
        &doc.insert_chart_by_path_native(0, 2, &path, 0, "column", "", "")
            .unwrap(),
    );
    assert_eq!(result["ok"], true, "{result}");
    let reopened: Vec<HwpDocument> = [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ]
    .iter()
    .map(|bytes| HwpDocument::from_bytes(bytes).unwrap())
    .collect();
    for doc in std::iter::once(&doc).chain(reopened.iter()) {
        assert_eq!(chart_paths(doc), vec![(2, path.clone())]);
    }
}
