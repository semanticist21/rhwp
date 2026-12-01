//! 본문 세로쓰기(쪽 > 글자 방향 설정): 한컴 12.30 Mac 저장본을 읽고 같은 값으로 다시 쓰며,
//! 본문을 눕힌 쪽에 짜 오른쪽 열부터 세로로 세운다(tests/fixtures/vertical_section/README.md).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

fn open(name: &str) -> DocumentCore {
    DocumentCore::from_bytes(
        &std::fs::read(format!("tests/fixtures/vertical_section/{name}")).unwrap(),
    )
    .unwrap()
}

fn direction(core: &DocumentCore) -> (u8, bool) {
    let sd = &core.document().sections[0].section_def;
    (sd.text_direction, sd.vertical_header)
}

fn body_runs(core: &DocumentCore) -> Vec<(String, f64, f64, f64)> {
    fn walk(node: &RenderNode, in_body: bool, out: &mut Vec<(String, f64, f64, f64)>) {
        let in_body = in_body || matches!(node.node_type, RenderNodeType::Body { .. });
        if let (true, RenderNodeType::TextRun(run)) = (in_body, &node.node_type) {
            if !run.text.trim().is_empty() {
                assert!(run.is_vertical, "세로 본문 글자: {}", run.text);
                out.push((run.text.clone(), node.bbox.x, node.bbox.y, run.rotation));
            }
        }
        for child in &node.children {
            walk(child, in_body, out);
        }
    }
    let tree = core.build_page_render_tree(0).unwrap();
    let mut out = Vec::new();
    walk(&tree.root, false, &mut out);
    out
}

#[test]
fn hancom_vertical_section_reads_and_survives_both_formats() {
    for (name, expected) in [
        ("lie.hwpx", (1, false)),
        ("lie.hwp", (1, false)),
        ("upright.hwpx", (2, false)),
        ("upright_header.hwpx", (2, true)),
        ("upright_header.hwp", (2, true)),
    ] {
        let core = open(name);
        assert_eq!(direction(&core), expected, "{name}");
        let json = core.get_section_def_native(0).unwrap();
        assert!(
            json.contains(&format!("\"textDirection\":{}", expected.0)),
            "{json}"
        );
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let again = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(direction(&again), expected, "{name} 다시 열기");
        }
    }
}

#[test]
fn vertical_body_columns_run_right_to_left_top_down() {
    let core = open("lie.hwpx");
    let runs = body_runs(&core);
    let first = runs.iter().find(|r| r.0 == "세").expect("첫 글자");
    let second = runs.iter().find(|r| r.0 == "로").expect("둘째 글자");
    // 한 열 안에서는 아래로 내려간다.
    assert!(
        (first.1 - second.1).abs() < 0.5 && second.2 > first.2,
        "{first:?} {second:?}"
    );
    // 첫 열은 오른쪽 여백(눕힌 쪽의 위 여백 20mm ≈ 75.6px) 안에 있다. A4 폭 793.7px.
    assert!(
        first.1 > 793.7 - 75.6 - 20.0 && first.1 < 793.7 - 75.6,
        "{first:?}"
    );
    // 첫 글자는 위 여백 30mm와 머리말 15mm 아래(≈170px)에서 시작한다.
    assert!((first.2 - 170.1).abs() < 2.0, "{first:?}");
    // 둘째 문단은 왼쪽 열이다.
    let next = runs.iter().find(|r| r.0 == "둘").expect("둘째 문단");
    assert!(next.1 < first.1 - 10.0, "{next:?}");
    // 영문 눕힘: 영문은 돌리고 한글은 세운다.
    assert_eq!(runs.iter().find(|r| r.0 == "H").unwrap().3, 90.0);
    assert_eq!(first.3, 0.0);
}

#[test]
fn upright_latin_stands_and_takes_a_full_cell() {
    let core = open("upright.hwpx");
    let runs = body_runs(&core);
    let h = runs.iter().position(|r| r.0 == "H").unwrap();
    assert_eq!(runs[h].3, 0.0, "영문 세움");
    let step = runs[h + 1].2 - runs[h].2;
    assert!(
        (step - 13.3).abs() < 0.5,
        "영숫자도 한 칸(10pt) 내려간다: {step}"
    );
}

#[test]
fn setting_text_direction_reflows_columns_to_column_length() {
    let mut core = DocumentCore::from_bytes(
        &std::fs::read("tests/fixtures/vertical_section/lie.hwpx").unwrap(),
    )
    .unwrap();
    let width =
        |core: &DocumentCore| core.document().sections[0].paragraphs[1].line_segs[0].segment_width;
    core.set_section_def_native(0, r#"{"textDirection":0}"#)
        .unwrap();
    // 가로쓰기 본문 폭: 용지 폭 - 왼쪽·오른쪽 여백.
    assert!((width(&core) - 42520).abs() < 10, "{}", width(&core));
    core.set_section_def_native(0, r#"{"textDirection":2,"verticalHeader":true}"#)
        .unwrap();
    assert_eq!(direction(&core), (2, true));
    // 한컴 저장본처럼 열 길이 = 용지 높이 - 왼쪽·오른쪽 여백(머리말도 세로면 빼지 않는다).
    assert!((width(&core) - 67176).abs() < 10, "{}", width(&core));
    let json = core.get_section_def_native(0).unwrap();
    assert!(json.contains("\"verticalHeader\":true"), "{json}");
    let again = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    assert_eq!(direction(&again), (2, true));
    assert!(core
        .set_section_def_native(0, r#"{"textDirection":3}"#)
        .is_err());
}
