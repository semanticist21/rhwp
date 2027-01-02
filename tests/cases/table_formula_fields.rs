//! 검사 유형: 관계형·고정형(한컴 계산 결과·필드 보존); 페이지 절대 px 좌표 핀 없음.
//! 주석 갱신: 2026-11-05T13:37:58+09:00; 직전 파일 변경: 76ac4bedc7bfbd590f5b39bb6e99026239999433 2026-11-05T12:25:04+09:00.
//! 측정일 2026-11-05, 제품 source 6337fe4d10; 96 DPI·Print·Native Skia/fresh WASM Canvas·2px raw 실루엣.
//! table-formula-easy: 전1쪽 Native 최저 100.00% / fresh WASM 최저 100.00%; 누락 없음.
//! table-formula-hancom-result: 전1쪽 Native 최저 100.00% / fresh WASM 최저 100.00%; 누락 없음.
//! table-formula-stale: 전1쪽 Native 최저 100.00% / fresh WASM 최저 100.00%; 누락 없음.
//! table-formula-cycles: 전1쪽 Native 최저 100.00% / fresh WASM 최저 100.00%; 누락 없음.
//! table-formula-easy-edited-hwpx: 전1쪽 Native 최저 100.00% / fresh WASM 최저 100.00%; 누락 없음.
//! table-formula-recalculated-hwp: 전1쪽 Native 최저 100.00% / fresh WASM 최저 100.00%; 누락 없음.
//! table-formula-recalculated-hwpx: 전1쪽 Native 최저 100.00% / fresh WASM 최저 100.00%; 누락 없음.
//! 증거: mydocs/pr/assets/semanticist21-20261105-next10/validation/pre8622/candidate/{native,wasm}/<위 key>.tsv, validation.md 및 같은 영역의 독립 Print 확대 판독.
//! 순수 API/합성 계약 검사와 실물 문서의 시각 측정은 구분한다. 계산한 원본 크기·관계는 유지한다.
//!
//! 표 계산식은 결과 글이 아니라 한/글 12.30처럼 셀의 FORMULA 필드로 남고, 셀을 고치면 다시 계산한다.
//!
//! 기대값은 한/글 12.30 Mac에서 직접 계산해 저장한 값이다. `table_formula/stale.hwpx`는 한/글
//! 저장본 틀에 계산식 필드를 넣고 결과를 모두 999로 둔 문서이고, 한/글은 이 표의 셀 하나를 고치자
//! 아래 `HANCOM_RESULTS`처럼 다시 계산해 저장했다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::table_calc::{evaluate_formula, format_formula_result, TableContext};
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use serde_json::Value;

const FIXTURES: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures/table_formula");

fn open(name: &str) -> DocumentCore {
    let bytes = std::fs::read(format!("{FIXTURES}/{name}")).unwrap();
    DocumentCore::from_bytes(&bytes).unwrap()
}

/// 문서의 첫 표 (문단, 컨트롤).
fn first_table(doc: &DocumentCore) -> (usize, usize) {
    for (pi, para) in doc.document().sections[0].paragraphs.iter().enumerate() {
        for (ci, control) in para.controls.iter().enumerate() {
            if matches!(control, Control::Table(_)) {
                return (pi, ci);
            }
        }
    }
    panic!("표가 없다");
}

/// "B10" 같은 셀 이름의 (셀 번호, 첫 문단 글).
fn cell(doc: &DocumentCore, name: &str) -> (usize, String) {
    let (pi, ci) = first_table(doc);
    let Control::Table(table) = &doc.document().sections[0].paragraphs[pi].controls[ci] else {
        unreachable!()
    };
    let col = (name.as_bytes()[0] - b'A') as u16;
    let row = name[1..].parse::<u16>().unwrap() - 1;
    let idx = table
        .cells
        .iter()
        .position(|c| c.row == row && c.col == col)
        .unwrap();
    (idx, table.cells[idx].paragraphs[0].text.clone())
}

fn formula_commands(doc: &DocumentCore) -> Vec<String> {
    let fields: Vec<Value> = serde_json::from_str(&doc.get_field_list_json()).unwrap();
    fields
        .iter()
        .filter(|f| f["fieldType"] == "formula")
        .map(|f| f["command"].as_str().unwrap().to_string())
        .collect()
}

/// 셀 글을 바꾼다(앱의 셀 타자와 같은 엔진 경로).
fn retype(doc: &mut DocumentCore, name: &str, text: &str) {
    let (pi, ci) = first_table(doc);
    let (idx, old) = cell(doc, name);
    let len = old.chars().count();
    if len > 0 {
        doc.delete_text_in_cell_native(0, pi, ci, idx, 0, 0, len)
            .unwrap();
    }
    doc.insert_text_in_cell_native(0, pi, ci, idx, 0, 0, text)
        .unwrap();
}

fn recalculate(doc: &mut DocumentCore) -> Value {
    let (pi, ci) = first_table(doc);
    serde_json::from_str(&doc.recalculate_table_formulas(0, pi, ci, true).unwrap()).unwrap()
}

/// 한/글 12.30이 `stale.hwpx`의 F1에 7을 치자 다시 계산해 저장한 결과(`cprobe1-hc.hwpx`).
/// #8484를 함께 통합해 LN과 자릿수 ROUND도 같은 실제 필드 경로로 대조한다.
const HANCOM_RESULTS: [(&str, &str); 37] = [
    ("D1", "20.00"),         // AVG(LEFT): 빈 셀은 세지 않는다
    ("D2", "6"),             // PRODUCT(LEFT): 빈 셀은 곱하지 않는다
    ("C3", "3"),             // SUM(LEFT)
    ("D3", "6"),             // SUM(LEFT): 같은 방향 합계 칸도 더한다
    ("C4", "3"),             // SUM(LEFT)
    ("D4", "6"),             // PRODUCT(LEFT): 같은 방향 합계 칸도 곱한다
    ("C5", "3"),             // =A5+B5
    ("D5", "2.00"),          // AVG(LEFT): 방향 없는 식 칸은 넣는다
    ("C6", "3"),             // SUM(LEFT)
    ("D6", "2.00"),          // =AVG(A6:C6): 범위 평균은 계산식 칸을 넣는다
    ("A7", "잘못된 계산식"), // =1/0
    ("B7", "잘못된 계산식"), // =SQRT(-1)
    ("C7", "잘못된 계산식"), // =LN(0)
    ("D7", "잘못된 계산식"), // =MOD(5,0)
    ("E7", "잘못된 계산식"), // =ASIN(2)
    ("F7", "1"),             // =A7+1: 글 셀은 0
    ("A8", "1,414,214,000"), // =SQRT(2)*1000000000: 함수 결과를 소수 여섯째 자리로 맞춘다
    ("B8", "1.23457"),       // =SUM(0.1234567,0)*10
    ("C8", "1,000,000"),     // =1/3*3000000: 사칙연산은 맞추지 않는다
    ("D8", "333,333"),       // =ROUND(1/3,7)*1000000: 필드 함수 결과는 여섯째 자리
    ("E8", "2,333,333"),     // =AVG(1,2,4)*1000000
    ("F8", "3"),             // =ABS(-0.0000025)*1000000
    ("A9", "10"),            // =B10+0: 뒤 셀 계산식의 새 값을 쓴다
    ("B10", "10"),           // =A10*2
    ("C11", "1.50"),         // AVG(LEFT)
    ("D11", "4.5"),          // SUM(LEFT): 같은 방향 평균 칸도 더한다
    ("C12", "2"),            // PRODUCT(LEFT)
    ("D12", "1.50"),         // AVG(LEFT): 같은 방향 곱 칸은 뺀다
    ("C13", "3"),            // =SUM(A13:B13)
    ("D13", "2.00"),         // AVG(LEFT): 범위 식 칸은 넣는다
    ("C14", "1,000,051.5"),  // SUM(ABOVE)
    ("D14", "333,352.50"),   // AVG(LEFT): 다른 방향 식 칸은 넣는다
    ("C15", "1,002"),        // SUM(LEFT): 쉼표 숫자를 읽는다
    ("A1", "10"),
    ("B1", ""),
    ("A15", "1,000"),
    ("F1", "7"),
];

#[test]
fn recalculates_a_table_the_way_hancom_did() {
    let mut doc = open("stale.hwpx");
    assert_eq!(cell(&doc, "D1").1, "999");
    retype(&mut doc, "F1", "7");
    let result = recalculate(&mut doc);
    assert!(!result["changed"].as_array().unwrap().is_empty());
    for (name, expected) in HANCOM_RESULTS {
        assert_eq!(cell(&doc, name).1, expected, "{name}");
    }
    // 마지막 결과도 명령에 남는다.
    let commands = formula_commands(&doc);
    assert!(commands.contains(&"=SQRT(2)*1000000000??%g,;;1,414,214,000".to_string()));
    assert!(commands.contains(&"=1/0??%g,;;잘못된 계산식".to_string()));
    assert!(commands.contains(&"=LN(0)??%g,;;잘못된 계산식".to_string()));
    assert!(commands.contains(&"=ROUND(1/3,7)*1000000??%g,;;333,333".to_string()));
    // 이미 맞는 표는 다시 계산해도 바뀌지 않는다.
    assert_eq!(recalculate(&mut doc)["changed"], serde_json::json!([]));
}

#[test]
fn hancom_hwp_formula_fields_read_and_stay_stable() {
    let mut doc = open("hancom.hwp");
    let commands = formula_commands(&doc);
    assert_eq!(commands.len(), 33);
    assert!(commands.contains(&"=AVG(LEFT)??%.2f,;;20.00".to_string()));
    // 한/글이 계산한 HWP 저장본은 우리 계산과 같아 바뀌지 않는다.
    assert_eq!(recalculate(&mut doc)["changed"], serde_json::json!([]));
    retype(&mut doc, "A1", "40");
    recalculate(&mut doc);
    assert_eq!(cell(&doc, "D1").1, "35.00");
    assert_eq!(cell(&doc, "C14").1, "1,000,051.5");
}

#[test]
fn editing_a_source_cell_matches_hancom_easy_formula_results() {
    // 한/글 12.30: tblcalc-easy(A1=10)의 A1을 100으로 고치자 60→150, 20.00→50.00, 14→104, 24.67→54.67.
    let mut doc = open("easy.hwpx");
    assert_eq!(cell(&doc, "D1").1, "60");
    retype(&mut doc, "A1", "100");
    recalculate(&mut doc);
    for (name, expected) in [
        ("D1", "150"),
        ("E1", "50.00"),
        ("D2", "6"),
        ("A4", "104"),
        ("B4", "9.00"),
        ("C4", "90"),
        ("D4", "54.67"),
    ] {
        assert_eq!(cell(&doc, name).1, expected, "{name}");
    }
}

#[test]
fn function_results_round_to_six_decimals_before_the_next_step() {
    // 한/글 12.30 계산식에 직접 넣어 저장한 결과(`tblcalc-probe`·`cprobe1-hc`).
    let (mut doc, pi, ci) = new_table(&[&["", ""]]);
    for (formula, expected) in [
        ("=SQRT(2)*1000000000", "1,414,214,000"),
        ("=SQRT(2000000)*1000", "1,414,213.562"),
        ("=ABS(-1/3)*3", "0.999999"),
        ("=ABS(100/7)*1000000", "14,285,714"),
        ("=SUM(0.1234567,0)*10", "1.23457"),
        ("=ROUND(1/3,7)*1000000", "333,333"),
        ("=AVG(1,2,4)*1000000", "2,333,333"),
        // 사칙연산은 맞추지 않는다.
        ("=1/3*3000000", "1,000,000"),
    ] {
        let set: Value = serde_json::from_str(
            &doc.set_table_cell_formula(0, pi, ci, 0, formula, "%g,")
                .unwrap(),
        )
        .unwrap();
        assert_eq!(set["text"], expected, "{formula}");
    }
    // 결과만 돌려주는 evaluate_formula는 전 정밀도를 지킨다.
    let ctx = TableContext {
        row_count: 1,
        col_count: 1,
        current_row: 0,
        current_col: 0,
    };
    let value = evaluate_formula("=SQRT(2)*1000000000", &ctx, &|_, _| None).unwrap();
    assert!((value - 1_414_213_562.373095).abs() < 1e-3);
}

#[test]
fn result_text_follows_hancom_formats() {
    // 앞 줄들은 한/글 12.30 계산식에 직접 넣어 저장한 값이다.
    for (value, format, expected) in [
        (1.0 / 3.0, "%g,", "0.333333"),
        (1.0 / 128.0, "%g,", "0.007812"),
        (-1.0 / 128.0, "%g,", "-0.007812"),
        (3.0 / 128.0, "%g,", "0.023438"),
        (0.1 + 0.2, "%g,", "0.3"),
        (0.0000004, "%g,", "0"),
        (-0.0000004, "%g,", "-0"),
        (-1234.5, "%g,", "-1,234.5"),
        (123_456_789_000.0, "%g,", "123,456,789,000"),
        (1e15 / 3.0, "%g,", "333,333,333,333,333.3125"),
        (1e24, "%.2f,", "999,999,999,999,999,983,222,784.00"),
        (2.5, "%.0f,", "3"),
        (-2.5, "%.0f,", "-3"),
        (0.125, "%.2f,", "0.13"),
        (20.0, "%.0f", "20"),
        (-0.0, "%g,", "0"),
        (99.5, "%.0f,", "100"),
        (1500.0, "%g", "1500"),
    ] {
        assert_eq!(
            format_formula_result(value, format),
            expected,
            "{value} {format}"
        );
    }
}

fn new_table(rows: &[&[&str]]) -> (DocumentCore, usize, usize) {
    let mut doc = rhwp::wasm_api::HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let created: Value = serde_json::from_str(
        &doc.create_table_native(0, 0, 0, rows.len() as u16, rows[0].len() as u16)
            .unwrap(),
    )
    .unwrap();
    let pi = created["paraIdx"].as_u64().unwrap() as usize;
    let ci = created["controlIdx"].as_u64().unwrap() as usize;
    for (r, row) in rows.iter().enumerate() {
        for (c, text) in row.iter().enumerate() {
            if !text.is_empty() {
                doc.insert_text_in_cell_native(0, pi, ci, r * row.len() + c, 0, 0, text)
                    .unwrap();
            }
        }
    }
    let mut core = DocumentCore::new_empty();
    core.set_document(doc.document().clone());
    (core, pi, ci)
}

#[test]
fn set_formula_writes_a_hancom_formula_field_that_survives_hwp_and_hwpx() {
    let (mut doc, pi, ci) = new_table(&[&["10", "20", "30", "", ""], &["1", "2", "3", "", ""]]);
    let set = |doc: &mut DocumentCore, cell: usize, formula: &str, format: &str| -> Value {
        serde_json::from_str(
            &doc.set_table_cell_formula(0, pi, ci, cell, formula, format)
                .unwrap(),
        )
        .unwrap()
    };
    // 쉬운 계산식 가로 합계·가로 평균: 평균은 합계 칸을 뺀다(한/글 20.00).
    assert_eq!(set(&mut doc, 3, "=SUM(LEFT)", "%g,")["text"], "60");
    assert_eq!(set(&mut doc, 4, "=AVG(LEFT)", "%.2f,")["text"], "20.00");
    // 한/글은 0으로 나누면 셀에 "잘못된 계산식"을 쓴다.
    let invalid = set(&mut doc, 8, "=1/0", "%g,");
    assert_eq!(invalid["text"], "잘못된 계산식");
    assert!(invalid["result"].is_null());
    // 식을 바꾸면 같은 필드를 고친다.
    assert_eq!(set(&mut doc, 9, "=A2*2", "%g")["text"], "2");
    assert_eq!(set(&mut doc, 9, "=A2*3", "%.1f")["text"], "3.0");
    assert!(doc
        .set_table_cell_formula(0, pi, ci, 9, "=J2+1", "%g")
        .is_err());
    assert!(doc
        .set_table_cell_formula(0, pi, ci, 9, "=SUM(", "%g")
        .is_err());

    let expected = [
        "=SUM(LEFT)??%g,;;60",
        "=AVG(LEFT)??%.2f,;;20.00",
        "=1/0??%g,;;잘못된 계산식",
        "=A2*3??%.1f;;3.0",
    ];
    assert_eq!(formula_commands(&doc), expected);

    // 원본 셀을 고치면 결과가 따라온다.
    doc.insert_text_in_cell_native(0, pi, ci, 0, 0, 2, "0")
        .unwrap();
    doc.recalculate_table_formulas(0, pi, ci, true).unwrap();
    assert_eq!(cell(&doc, "D1").1, "150");
    assert_eq!(cell(&doc, "E1").1, "50.00");

    let hwpx = doc.export_hwpx_native().unwrap();
    let section = {
        let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&hwpx)).unwrap();
        let mut xml = String::new();
        std::io::Read::read_to_string(&mut zip.by_name("Contents/section0.xml").unwrap(), &mut xml)
            .unwrap();
        xml
    };
    assert!(section.contains(
        r#"<hp:integerParam name="Prop">8</hp:integerParam><hp:stringParam name="Command">=SUM(LEFT)??%g,;;150</hp:stringParam><hp:stringParam name="Formula">=SUM(LEFT)</hp:stringParam><hp:stringParam name="ResultFormat">%g,</hp:stringParam><hp:stringParam name="LastResult">150</hp:stringParam>"#
    ));
    assert!(section.contains(r#"type="FORMULA""#) && section.contains(r#"fieldid="627469685""#));

    let after = [
        "=SUM(LEFT)??%g,;;150",
        "=AVG(LEFT)??%.2f,;;50.00",
        "=1/0??%g,;;잘못된 계산식",
        "=A2*3??%.1f;;3.0",
    ];
    for bytes in [doc.export_hwp_native().unwrap(), hwpx] {
        let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(formula_commands(&reopened), after);
        assert_eq!(cell(&reopened, "D1").1, "150");
        retype(&mut reopened, "B1", "2");
        recalculate(&mut reopened);
        assert_eq!(cell(&reopened, "D1").1, "132");
        assert_eq!(cell(&reopened, "E1").1, "44.00");
    }
}

#[test]
fn typing_after_a_result_stays_outside_and_removal_keeps_the_text() {
    // 한/글 12.30: 결과 3 뒤에 9를 치면 9는 필드 밖에 남고(A2를 고치자 129), 계산식 지우기는 결과를
    // 일반 글로 남겼다.
    let (mut doc, pi, ci) = new_table(&[&["1", "2", "", ""]]);
    doc.set_table_cell_formula(0, pi, ci, 2, "=SUM(LEFT)", "%g,")
        .unwrap();
    doc.set_table_cell_formula(0, pi, ci, 3, "=SUM(LEFT)", "%g,")
        .unwrap();
    doc.insert_text_in_cell_native(0, pi, ci, 2, 0, 1, "9")
        .unwrap();
    assert_eq!(cell(&doc, "C1").1, "39");
    doc.recalculate_table_formulas(0, pi, ci, true).unwrap();
    // D1은 C1의 계산식 결과 3을 읽는다.
    assert_eq!(cell(&doc, "D1").1, "6");
    doc.insert_text_in_cell_native(0, pi, ci, 0, 0, 1, "0")
        .unwrap();
    doc.recalculate_table_formulas(0, pi, ci, true).unwrap();
    assert_eq!(cell(&doc, "C1").1, "129");
    assert_eq!(cell(&doc, "D1").1, "24");

    let removed: Value =
        serde_json::from_str(&doc.remove_table_cell_formulas(0, pi, ci, 3).unwrap()).unwrap();
    assert_eq!(removed["removed"], 1);
    assert_eq!(cell(&doc, "D1").1, "24");
    assert_eq!(formula_commands(&doc), ["=SUM(LEFT)??%g,;;12"]);
    doc.insert_text_in_cell_native(0, pi, ci, 1, 0, 1, "0")
        .unwrap();
    doc.recalculate_table_formulas(0, pi, ci, true).unwrap();
    assert_eq!(cell(&doc, "C1").1, "309");
    assert_eq!(cell(&doc, "D1").1, "24");
}

#[test]
fn wildcard_formulas_ending_in_a_question_mark_keep_their_formula() {
    let (mut doc, pi, ci) = new_table(&[&["1", "2", ""]]);
    doc.set_table_cell_formula(0, pi, ci, 2, "=A?+B?", "%g,")
        .unwrap();
    assert_eq!(formula_commands(&doc), ["=A?+B???%g,;;3"]);
    doc.insert_text_in_cell_native(0, pi, ci, 0, 0, 1, "0")
        .unwrap();
    doc.recalculate_table_formulas(0, pi, ci, true).unwrap();
    assert_eq!(cell(&doc, "C1").1, "12");
    let hwpx = doc.export_hwpx_native().unwrap();
    let reopened = DocumentCore::from_bytes(&hwpx).unwrap();
    assert_eq!(formula_commands(&reopened), ["=A?+B???%g,;;12"]);
}

/// 한/글 12.30은 `=A1×B1`·`＝A1+B1`처럼 쓴 식에 "잘못된 계산식"을 적으므로 한/글이 읽는 식으로 바꿔 남긴다.
#[test]
fn typed_signs_are_stored_in_the_form_hancom_reads() {
    let (mut doc, pi, ci) = new_table(&[&["10", "4", ""]]);
    for (typed, stored, text) in [
        ("=A1×B1", "=A1*B1", "40"),
        ("=A1÷B1", "=A1/B1", "2.5"),
        ("＝A1－B1", "=A1-B1", "6"),
        ("=A1−B1", "=A1-B1", "6"),
        ("＝ＳＵＭ（A1：B1，１）", "=SUM(A1:B1,1)", "15"),
        ("=+A1", "=+A1", "10"),
    ] {
        doc.set_table_cell_formula(0, pi, ci, 2, typed, "%g,")
            .unwrap_or_else(|e| panic!("{typed}: {e}"));
        assert_eq!(cell(&doc, "C1").1, text, "{typed}");
        assert_eq!(formula_commands(&doc), [format!("{stored}??%g,;;{text}")]);
        // 셀에 쓰지 않는 계산도 같은 식을 돌려준다.
        let answer: Value = serde_json::from_str(
            &doc.evaluate_table_formula(0, pi, ci, 0, 2, typed, false)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(answer["formula"], stored);
    }
}

#[test]
fn a_new_formula_that_reads_its_own_cell_is_invalid() {
    let (mut doc, pi, ci) = new_table(&[&["", "", ""]]);
    // 한글 2024(pc-0102a): 표에 든 `=SUM(A1:A3)`@A3처럼 자기 셀을 읽는 식은 "잘못된 계산식"이다. 넣을 때도 같은 결과를 쓴다.
    for formula in ["=C1+1/B1", "=SUM(A1:C1)", "=COUNT(C1)"] {
        let set: Value = serde_json::from_str(
            &doc.set_table_cell_formula(0, pi, ci, 2, formula, "%g,")
                .unwrap(),
        )
        .unwrap();
        assert!(set["result"].is_null(), "{formula}");
        assert_eq!(cell(&doc, "C1").1, "잘못된 계산식", "{formula}");
        recalculate(&mut doc);
        assert_eq!(
            formula_commands(&doc),
            [format!("{formula}??%g,;;잘못된 계산식")]
        );
    }
}

#[test]
fn circular_references_are_refused() {
    let (mut doc, pi, ci) = new_table(&[&["", "", ""]]);
    doc.set_table_cell_formula(0, pi, ci, 0, "=B1+1", "%g,")
        .unwrap();
    assert!(doc
        .set_table_cell_formula(0, pi, ci, 1, "=A1+1", "%g,")
        .is_err());
    assert!(doc
        .set_table_cell_formula(0, pi, ci, 1, "=SUM(RIGHT)", "%g,")
        .is_ok());
    assert!(doc
        .set_table_cell_formula(0, pi, ci, 2, "=SUM(LEFT)", "%g,")
        .is_err());
    assert_eq!(formula_commands(&doc).len(), 2);
}

/// 한글 2024(pc-1231f `x-fk`): A1=2인 표에 든 C1 `=A0+1`(5)을 다시 계산하면 "잘못된 계산식"이 된다.
#[test]
fn a_stored_row_zero_reference_becomes_invalid() {
    let (mut doc, pi, ci) = new_table(&[&["2", "3", ""]]);
    doc.set_table_cell_formula(0, pi, ci, 2, "=A1+1", "%g,")
        .unwrap();
    let Control::Table(table) = &mut doc.document_mut().sections[0].paragraphs[pi].controls[ci]
    else {
        unreachable!()
    };
    for control in &mut table.cells[2].paragraphs[0].controls {
        if let Control::Field(field) = control {
            field.command = field.command.replace("A1", "A0");
        }
    }
    recalculate(&mut doc);
    assert_eq!(cell(&doc, "C1").1, "잘못된 계산식");
    assert_eq!(formula_commands(&doc), ["=A0+1??%g,;;잘못된 계산식"]);
}

#[test]
fn split_formula_result_roundtrips_and_rejoins_when_a_source_changes() {
    // 한컴 12.30: 100 + 23 = 123의 1 뒤에서 Enter를 누르면 1/23 두 문단이 되고
    // 원본 100 뒤에 9를 치자 1032 한 문단으로 돌아왔다.
    let (mut doc, pi, ci) = new_table(&[&["100", "23", "", "X"]]);
    doc.set_table_cell_formula(0, pi, ci, 2, "=A1+B1", "%g")
        .unwrap();
    doc.split_paragraph_in_cell_native(0, pi, ci, 2, 0, 1, None)
        .unwrap();
    doc.recalculate_table_formulas(0, pi, ci, true).unwrap();
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
        let (pi, ci) = first_table(&reopened);
        let fields = reopened.field_targets_native();
        let target = fields
            .iter()
            .find(|target| target.field_type == "formula")
            .unwrap();
        assert_eq!(target.value, "1\n23");
        assert_eq!(target.end_cell_para, Some(1));
        assert_eq!((target.start, target.end), (0, 2));
        reopened
            .insert_text_in_cell_native(0, pi, ci, 3, 0, 1, "Y")
            .unwrap();
        reopened
            .recalculate_table_formulas(0, pi, ci, true)
            .unwrap();
        assert_eq!(cell(&reopened, "C1").1, "1");
        reopened
            .insert_text_in_cell_native(0, pi, ci, 0, 0, 3, "9")
            .unwrap();
        reopened
            .recalculate_table_formulas(0, pi, ci, true)
            .unwrap();
        assert_eq!(cell(&reopened, "C1").1, "1032");
        assert_eq!(formula_commands(&reopened), ["=A1+B1??%g;;1032"]);
        let Control::Table(table) = &reopened.document().sections[0].paragraphs[pi].controls[ci]
        else {
            unreachable!()
        };
        assert_eq!(table.cells[2].paragraphs.len(), 1);
    }
}

#[test]
fn split_formula_edit_and_unwrap_preserve_surrounding_text() {
    for remove in [false, true] {
        let (mut doc, pi, ci) = new_table(&[&["100", "23", "앞뒤"]]);
        let path = [(ci, 2, 0)];
        doc.set_table_cell_formula_by_path(0, pi, &path, Some((0, 1, false)), "=A1+B1", "%g")
            .unwrap();
        doc.split_paragraph_in_cell_by_path(0, pi, &path, 2, None)
            .unwrap();
        doc.split_paragraph_in_cell_by_path(0, pi, &[(ci, 2, 1)], 1, None)
            .unwrap();
        if remove {
            doc.remove_table_cell_formulas(0, pi, ci, 2).unwrap();
            assert!(formula_commands(&doc).is_empty());
            let Control::Table(table) = &doc.document().sections[0].paragraphs[pi].controls[ci]
            else {
                unreachable!()
            };
            let paras = &table.cells[2].paragraphs;
            assert_eq!(
                paras.iter().map(|p| p.text.as_str()).collect::<Vec<_>>(),
                ["앞1", "2", "3뒤"]
            );
            assert!(paras.iter().all(|p| p.orphan_field_ends.is_empty()));
        } else {
            assert!(doc
                .set_table_cell_formula(0, pi, ci, 2, "=A1+", "%g")
                .is_err());
            assert_eq!(cell(&doc, "C1").1, "앞1");
            doc.set_table_cell_formula(0, pi, ci, 2, "=A1-B1", "%g")
                .unwrap();
            assert_eq!(cell(&doc, "C1").1, "앞77뒤");
            assert_eq!(formula_commands(&doc), ["=A1-B1??%g;;77"]);
        }
    }
}

/// 한글 2024(pc-1231g): 새 값이 저장된 마지막 결과와 다를 때만 셀 글을 바꾼다. 손으로 고친 결과를 읽는 식은 보이는 글을 쓴다.
#[test]
fn a_hand_edited_result_stays_until_the_formula_gives_another_value() {
    let (mut doc, pi, ci) = new_table(&[&["1"], &["20"], &["300"], &[""], &[""], &[""]]);
    for (index, formula) in [(3, "=SUM(A1:A3)"), (4, "=A4*2")] {
        doc.set_table_cell_formula(0, pi, ci, index, formula, "%g")
            .unwrap();
    }
    let edit = |doc: &mut DocumentCore, index: usize, old: usize, text: &str| {
        // 첫 글자 뒤에 넣고 옛 글을 지워 계산식 필드 안에 남긴다.
        let at = old.min(1);
        doc.insert_text_in_cell_native(0, pi, ci, index, 0, at, text)
            .unwrap();
        for (from, count) in [(at + text.chars().count(), old - at), (0, at)] {
            if count > 0 {
                doc.delete_text_in_cell_native(0, pi, ci, index, 0, from, count)
                    .unwrap();
            }
        }
        doc.recalculate_table_formulas(0, pi, ci, true).unwrap();
        (cell(doc, "A4").1, cell(doc, "A5").1)
    };
    let pair = |a: &str, b: &str| (a.to_string(), b.to_string());
    // A5를 손으로 고친 뒤 식이 안 쓰는 칸, 값이 그대로인 A1, 값이 바뀐 A1.
    assert_eq!(edit(&mut doc, 4, 3, "777"), pair("321", "777"));
    assert_eq!(edit(&mut doc, 5, 0, "글"), pair("321", "777"));
    assert_eq!(edit(&mut doc, 0, 1, "01"), pair("321", "777"));
    assert_eq!(edit(&mut doc, 0, 2, "12"), pair("332", "664"));
    // A4를 손으로 고치면 A5는 보이는 글을 쓰고, 저장하고 다시 열어도 A4가 남는다.
    assert_eq!(edit(&mut doc, 3, 3, "777"), pair("777", "1554"));
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let mut doc = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(first_table(&doc), (pi, ci));
        assert_eq!(edit(&mut doc, 5, 1, "다른 글"), pair("777", "1554"));
        assert_eq!(edit(&mut doc, 0, 2, "1"), pair("321", "642"));
    }
}

/// 한글 2024(pc-1231g): 빈 칸이나 글 칸 하나는 0인 칸 하나로 세고, 범위 안에서는 건너뛴다. 범위에 숫자가 없으면
/// AVERAGE만 오류다. C2만 5고 A2가 비었든 글이든 값이 같았다.
#[test]
fn list_functions_count_a_single_empty_cell_and_skip_it_in_a_range() {
    let wrong = "잘못된 계산식";
    for (formula, want) in [
        ("=PRODUCT(A2)*5", "0"),
        ("=COUNT(A2)*2", "2"),
        ("=MIN(A2)+1", "1"),
        ("=MAX(A2)+1", "1"),
        ("=SUM(A2)+1", "1"),
        ("=AVERAGE(A2)+1", "1"),
        ("=AVG(A2)+1", "1"),
        ("=C2/PRODUCT(A2)", wrong),
        ("=C2/A2", wrong),
        ("=SUM(A2,C2)*2", "10"),
        ("=COUNT(A2,C2)", "2"),
        ("=PRODUCT(A2,C2)", "0"),
        ("=AVG(A2,C2)", "2.5"),
        ("=MIN(A2,C2)", "0"),
        ("=A2+1", "1"),
        ("=SUM(A2:B2)", "0"),
        ("=PRODUCT(A2:B2)", "0"),
        ("=COUNT(A2:B2)", "0"),
        ("=AVG(A2:B2)", "0"),
        ("=MIN(A2:B2)", "0"),
        ("=MAX(A2:B2)", "0"),
        ("=PRODUCT(A2:B2)+1", "1"),
        ("=MAX(A2:B2)+1", "1"),
        ("=AVERAGE(A2:B2)", wrong),
        ("=AVERAGE(A2:B2)+1", wrong),
        ("=C2/SUM(A2:B2)", wrong),
        ("=COUNT(A2:C2)", "1"),
        ("=AVG(A2:C2)", "5"),
        ("=PRODUCT(A2:C2)", "5"),
    ] {
        for text in ["", "가"] {
            let (mut doc, pi, ci) = new_table(&[&["", "", ""], &[text, text, "5"]]);
            doc.set_table_cell_formula(0, pi, ci, 0, formula, "%g")
                .unwrap();
            assert_eq!(cell(&doc, "A1").1, want, "{formula} {text}");
        }
    }
}

#[test]
fn circular_formulas_keep_their_results_and_self_references_are_invalid() {
    // 한/글 12.30: A1 =B1+1(5)·B1 =A1+1(6)·A2 =A2+1(7)인 표의 D1에 글자를 치자 A1·B1은 그대로,
    // A2는 "잘못된 계산식"이 되었다(`cycles.hwpx`).
    let mut doc = open("cycles.hwpx");
    retype(&mut doc, "D1", "1");
    recalculate(&mut doc);
    assert_eq!(cell(&doc, "A1").1, "5");
    assert_eq!(cell(&doc, "B1").1, "6");
    assert_eq!(cell(&doc, "A2").1, "잘못된 계산식");
}

#[test]
fn a_middle_equation_leaves_both_text_edges_of_a_cell_bookmark_available() {
    for offset in 0..=2 {
        let mut doc = open("easy-objects.hwp");
        let (pi, ci) = first_table(&doc);
        let path = [(ci, 13, 0)];
        let place: rhwp::document_core::queries::BookmarkPlace =
            serde_json::from_value(serde_json::json!({"section":0,"para":pi,"cellPath":path}))
                .unwrap();
        doc.insert_text_in_cell_native(0, pi, ci, 13, 0, 1, "끝")
            .unwrap();
        doc.insert_equation_by_path_native(0, pi, &path, offset, "x", 1000, 0)
            .unwrap();
        doc.add_block_bookmark_logical_native(&place, 0, 0, 3, "블록")
            .unwrap();
        let check = |doc: &DocumentCore| {
            for (at, edge) in [(0, "bookmarkStart"), (2, "bookmarkEnd")] {
                let info: Value =
                    serde_json::from_str(&doc.get_field_info_at_by_path(0, pi, &path, at)).unwrap();
                assert_eq!(
                    info[edge].is_number(),
                    offset != at,
                    "{offset} {edge} {info}"
                );
            }
        };
        check(&doc);
        for bytes in [
            doc.export_hwp_native().unwrap(),
            doc.export_hwpx_native().unwrap(),
        ] {
            check(&DocumentCore::from_bytes(&bytes).unwrap());
        }
    }
}

#[test]
fn cell_bookmark_boundary_keeps_the_chosen_side_for_text_and_formula() {
    for at in [0, 1] {
        for formula in [false, true] {
            let mut doc = open("easy-objects.hwp");
            let (pi, ci) = first_table(&doc);
            let path = [(ci, 13, 0)];
            let place: rhwp::document_core::queries::BookmarkPlace = serde_json::from_value(
                serde_json::json!({"section": 0, "para": pi, "cellPath": path}),
            )
            .unwrap();
            doc.add_block_bookmark_native(&place, 0, 0, 1, "블록")
                .unwrap();
            let info: Value =
                serde_json::from_str(&doc.get_field_info_at_by_path(0, pi, &path, at)).unwrap();
            let edge = if at == 0 {
                "bookmarkStart"
            } else {
                "bookmarkEnd"
            };
            let control = info[edge].as_u64().unwrap() as usize;
            assert!(doc.set_active_field_at(&place, control).unwrap());
            if formula {
                doc.set_table_cell_formula_by_path(
                    0,
                    pi,
                    &path,
                    Some((0, at, false)),
                    "=PRODUCT(ABOVE)",
                    "%g,",
                )
                .unwrap();
            } else {
                doc.insert_text_in_cell_native(0, pi, ci, 13, 0, at, "문")
                    .unwrap();
            }
            let want = match (at, formula) {
                (0, true) => runs(&[
                    "begin:BOOKMARK",
                    "begin:FORMULA",
                    "text:6",
                    "end",
                    "text:4",
                    "end",
                ]),
                (_, true) => runs(&[
                    "begin:BOOKMARK",
                    "text:4",
                    "begin:FORMULA",
                    "text:6",
                    "end",
                    "end",
                ]),
                (0, false) => runs(&["begin:BOOKMARK", "text:문4", "end"]),
                (_, false) => runs(&["begin:BOOKMARK", "text:4문", "end"]),
            };
            assert_eq!(cell_runs(&doc, 13), want);
            for bytes in [
                doc.export_hwp_native().unwrap(),
                doc.export_hwpx_native().unwrap(),
            ] {
                let reopened = DocumentCore::from_bytes(&bytes).unwrap();
                assert_eq!(cell_runs(&reopened, 13), want);
            }
        }
    }
}

#[test]
fn easy_formula_at_a_bookmark_end_beside_a_click_here_closes_inside_the_bookmark() {
    // 한컴 12.30에서 같은 숫자 뒤의 필드 안쪽과 오른쪽으로 한 번 더 간 바깥쪽.
    for after in [false, true] {
        let mut doc = open("easy-objects.hwp");
        let (pi, ci) = first_table(&doc);
        doc.insert_text_in_cell_native(0, pi, ci, 13, 0, 1, " ")
            .unwrap();
        let place: rhwp::document_core::queries::BookmarkPlace = serde_json::from_value(
            serde_json::json!({"section": 0, "para": pi, "cellPath": [[ci, 13, 0]]}),
        )
        .unwrap();
        doc.add_block_bookmark_native(&place, 0, 0, 1, "블록")
            .unwrap();
        doc.insert_click_here_field_at_by_path(0, pi, &[(ci, 13, 0)], 2, "여기", "", "칸", true)
            .unwrap();
        doc.set_table_cell_formula_by_path(
            0,
            pi,
            &[(ci, 13, 0)],
            Some((0, 1, after)),
            "=PRODUCT(ABOVE)",
            "%g,",
        )
        .unwrap();
        let want = if after {
            runs(&[
                "begin:BOOKMARK",
                "text:4",
                "end",
                "begin:FORMULA",
                "text:6",
                "end",
                "text: ",
                "begin:CLICK_HERE",
                "end",
            ])
        } else {
            runs(&[
                "begin:BOOKMARK",
                "text:4",
                "begin:FORMULA",
                "text:6",
                "end",
                "end",
                "text: ",
                "begin:CLICK_HERE",
                "end",
            ])
        };
        assert_eq!(cell_runs(&doc, 13), want);
        let hwpx = doc.export_hwpx_native().unwrap();
        for bytes in [doc.export_hwp_native().unwrap(), hwpx] {
            let reopened = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(cell_runs(&reopened, 13), want);
        }
    }
}

/// HWPX 저장본에서 표의 `cell`번째 셀이 내는 필드 시작(종류)·글·필드 끝·그림 차례.
fn cell_runs(doc: &DocumentCore, cell: usize) -> Vec<String> {
    let hwpx = doc.export_hwpx_native().unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(&hwpx)).unwrap();
    let mut xml = String::new();
    std::io::Read::read_to_string(&mut zip.by_name("Contents/section0.xml").unwrap(), &mut xml)
        .unwrap();
    let chunk = xml.split("<hp:tc").nth(cell + 1).unwrap();
    let chunk = chunk.split("</hp:tc>").next().unwrap();
    let mut runs = Vec::new();
    let mut rest = chunk;
    while let Some(at) = rest.find('<') {
        rest = &rest[at + 1..];
        let tag_end = rest.find('>').unwrap();
        let tag = &rest[..tag_end];
        if let Some(attrs) = tag.strip_prefix("hp:fieldBegin ") {
            let kind = attrs
                .split("type=\"")
                .nth(1)
                .unwrap()
                .split('"')
                .next()
                .unwrap();
            runs.push(format!("begin:{kind}"));
        } else if tag.starts_with("hp:fieldEnd") {
            runs.push("end".into());
        } else if tag.starts_with("hp:pic ") || tag == "hp:pic" {
            runs.push("pic".into());
        } else if tag.starts_with("hp:autoNum ") {
            runs.push("autonum".into());
        } else if tag == "hp:t" || tag.starts_with("hp:t ") {
            let text = &rest[tag_end + 1..rest.find("</hp:t>").unwrap()];
            if !text.is_empty() {
                runs.push(format!("text:{text}"));
            }
        }
    }
    runs
}

fn runs(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| s.to_string()).collect()
}

#[test]
fn easy_formula_at_the_caret_keeps_cell_objects_and_fields_like_hancom() {
    // `easy-objects.hwp` 마지막 줄(2·3·4 아래): A4 글자처럼 취급한 그림, B4 하이퍼링크 "링크",
    // C4 빈 누름틀, D4 그림+"뒤 글", E4 떠 있는 그림. 한/글 12.30 Mac은 그 칸에 캐럿을 두고 세로 곱을
    // 실행하자 아무것도 지우지 않고 캐럿 자리에 24를 넣었다(그림 앞 캐럿은 24+그림, 링크 끝은 링크
    // 밖 링크24, 그림+글은 24+그림+뒤 글, 떠 있는 그림 칸은 그림을 둔 채 24).
    let mut doc = open("easy-objects.hwp");
    let (pi, ci) = first_table(&doc);
    let set = |doc: &mut DocumentCore, cell: usize, offset: usize| -> Value {
        serde_json::from_str(
            &doc.set_table_cell_formula_by_path(
                0,
                pi,
                &[(ci, cell, 0)],
                Some((0, offset, false)),
                "=PRODUCT(ABOVE)",
                "%g,",
            )
            .unwrap(),
        )
        .unwrap()
    };
    assert_eq!(cell_runs(&doc, 15), runs(&["pic"]));
    assert_eq!(cell_runs(&doc, 18), runs(&["pic", "text:뒤 글"]));
    assert_eq!(set(&mut doc, 15, 0)["text"], "24");
    assert_eq!(set(&mut doc, 16, 2)["text"], "24");
    // 누름틀 안 캐럿은 앱이 그 누름틀을 입력 중인 필드로 둔다.
    assert!(doc.set_active_field_in_cell(0, pi, ci, 17, 0, 0, false));
    assert_eq!(set(&mut doc, 17, 0)["text"], "24");
    doc.clear_active_field();
    assert_eq!(set(&mut doc, 18, 0)["text"], "24");
    assert_eq!(set(&mut doc, 19, 0)["text"], "24");

    let formula = ["begin:FORMULA", "text:24", "end"];
    let expected = [
        runs(&[&formula[..], &["pic"]].concat()),
        runs(&[&["begin:HYPERLINK", "text:링크", "end"], &formula[..]].concat()),
        runs(&[&["begin:CLICK_HERE"], &formula[..], &["end"]].concat()),
        runs(&[&formula[..], &["pic", "text:뒤 글"]].concat()),
        runs(&[&["pic"], &formula[..]].concat()),
    ];
    for (i, want) in expected.iter().enumerate() {
        assert_eq!(
            &cell_runs(&doc, 15 + i),
            want,
            "{}4",
            (b'A' + i as u8) as char
        );
    }
    assert_eq!(formula_commands(&doc).len(), 5);

    // 두 저장 형식으로 다시 열어도 식·개체·필드가 그대로이고, 원본을 고치면 결과만 다시 계산한다.
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
        for (i, want) in expected.iter().enumerate() {
            assert_eq!(&cell_runs(&reopened, 15 + i), want);
        }
        retype(&mut reopened, "A1", "5");
        recalculate(&mut reopened);
        let mut want = expected[0].clone();
        want[1] = "text:60".into();
        assert_eq!(cell_runs(&reopened, 15), want);
    }
}

#[test]
fn block_formula_at_the_cell_start_keeps_cell_objects_like_hancom() {
    // 블록 계산식은 셀 처음 캐럿으로 넣는다. 한/글 12.30 블록 합계 저장본과 같다:
    // 9+그림, 9+링크, 9+빈 누름틀, 9+그림+뒤 글, 떠 있는 그림 뒤 9.
    let mut doc = open("easy-objects.hwp");
    let (pi, ci) = first_table(&doc);
    for cell in 15..20 {
        doc.set_table_cell_formula_by_path(
            0,
            pi,
            &[(ci, cell, 0)],
            Some((0, 0, false)),
            "=PRODUCT(ABOVE)",
            "%g,",
        )
        .unwrap();
    }
    let f = ["begin:FORMULA", "text:24", "end"];
    let expected = [
        [&f[..], &["pic"]].concat(),
        [&f[..], &["begin:HYPERLINK", "text:링크", "end"]].concat(),
        [&f[..], &["begin:CLICK_HERE", "end"]].concat(),
        [&f[..], &["pic", "text:뒤 글"]].concat(),
        [&["pic"], &f[..]].concat(),
    ];
    for (cell, want) in (15..).zip(expected) {
        assert_eq!(cell_runs(&doc, cell), runs(&want), "셀 {cell}");
    }
    // 입력 중이 아닌 빈 누름틀 앞 캐럿도 한/글처럼 누름틀 앞에 넣는다.
    let mut doc = open("easy-objects.hwp");
    doc.set_table_cell_formula_by_path(
        0,
        pi,
        &[(ci, 17, 0)],
        Some((0, 0, false)),
        "=PRODUCT(ABOVE)",
        "%g,",
    )
    .unwrap();
    assert_eq!(
        cell_runs(&doc, 17),
        runs(&["begin:FORMULA", "text:24", "end", "begin:CLICK_HERE", "end"])
    );
    // 그림 뒤 캐럿은 친 글처럼 그림 뒤에 넣는다.
    let mut doc = open("easy-objects.hwp");
    doc.set_table_cell_formula_by_path(
        0,
        pi,
        &[(ci, 15, 0)],
        Some((0, 0, true)),
        "=PRODUCT(ABOVE)",
        "%g,",
    )
    .unwrap();
    assert_eq!(
        cell_runs(&doc, 15),
        runs(&["pic", "begin:FORMULA", "text:24", "end"])
    );
}

#[test]
fn a_formula_without_a_caret_replaces_the_paragraph_text_and_keeps_objects() {
    // 캐럿이 없는 넣기(계산식 창·AI 도구)는 예전처럼 하이퍼링크·누름틀을 풀어 글째 결과로 바꾸고
    // 개체는 둔다.
    let mut doc = open("easy-objects.hwp");
    let (pi, ci) = first_table(&doc);
    for cell in 16..19 {
        doc.set_table_cell_formula(0, pi, ci, cell, "=PRODUCT(ABOVE)", "%g,")
            .unwrap();
    }
    let formula = runs(&["begin:FORMULA", "text:24", "end"]);
    assert_eq!(cell_runs(&doc, 16), formula);
    assert_eq!(cell_runs(&doc, 17), formula);
    let got = cell_runs(&doc, 18);
    assert!(!got.contains(&"text:뒤 글".to_string()), "{got:?}");
    assert_eq!(got.iter().filter(|r| *r == "pic").count(), 1, "{got:?}");
    assert!(got.windows(3).any(|w| w == formula), "{got:?}");
}

#[test]
fn a_formula_without_a_caret_updates_the_formula_in_a_later_paragraph() {
    // 식이 둘째 문단에 있으면 캐럿 없는 고치기(계산식 창·AI 도구)도 그 식을 바꾸고 첫 문단은 둔다.
    let mut doc = open("easy-objects.hwp");
    let (pi, ci) = first_table(&doc);
    doc.split_paragraph_in_cell_native(0, pi, ci, 16, 0, 2, None)
        .unwrap();
    doc.set_table_cell_formula_by_path(
        0,
        pi,
        &[(ci, 16, 0)],
        Some((1, 0, false)),
        "=PRODUCT(ABOVE)",
        "%g,",
    )
    .unwrap();
    doc.set_table_cell_formula(0, pi, ci, 16, "=SUM(ABOVE)", "%g,")
        .unwrap();
    assert_eq!(
        cell_runs(&doc, 16),
        runs(&[
            "begin:HYPERLINK",
            "text:링크",
            "end",
            "begin:FORMULA",
            "text:9",
            "end"
        ])
    );
}

#[test]
fn a_formula_without_a_caret_keeps_page_numbers_in_the_cell() {
    // 쪽 번호·전체 쪽수의 자리표시자는 글처럼 지우지 않는다. 지우면 번호 컨트롤의 원시 슬롯이
    // 어긋나 "누름틀의 원시 슬롯 위치를 확인할 수 없습니다"로 멈췄다.
    use rhwp::model::control::AutoNumberType;
    let mut doc = open("easy-objects.hwp");
    let (pi, ci) = first_table(&doc);
    doc.insert_auto_number_by_path(0, pi, &[(ci, 14, 0)], 1, AutoNumberType::Page)
        .unwrap();
    doc.insert_auto_number_by_path(0, pi, &[(ci, 13, 0)], 0, AutoNumberType::TotalPage)
        .unwrap();
    for cell in [14, 13] {
        doc.set_table_cell_formula(0, pi, ci, cell, "=A1+A2", "%g")
            .unwrap();
    }
    let hwpx = doc.export_hwpx_native().unwrap();
    for bytes in [doc.export_hwp_native().unwrap(), hwpx] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(
            cell_runs(&reopened, 14),
            runs(&["begin:FORMULA", "text:5", "end", "autonum"])
        );
        assert_eq!(
            cell_runs(&reopened, 13),
            runs(&["begin:FORMULA", "text:5", "end", "autonum"])
        );
    }
}

#[test]
fn easy_formula_at_the_end_of_a_block_bookmark_stays_outside_it_like_typing() {
    // 블록 책갈피 "4" 끝 캐럿의 결과는 친 글처럼 책갈피 밖에 둔다. 안에 넣으면 HWPX 필드 끝이
    // 엇갈렸다.
    let mut doc = open("easy-objects.hwp");
    let (pi, ci) = first_table(&doc);
    let place: rhwp::document_core::queries::BookmarkPlace = serde_json::from_value(
        serde_json::json!({"section": 0, "para": pi, "cellPath": [[ci, 13, 0]]}),
    )
    .unwrap();
    doc.add_block_bookmark_native(&place, 0, 0, 1, "블록")
        .unwrap();
    let before = cell_runs(&doc, 13);
    doc.set_table_cell_formula_by_path(
        0,
        pi,
        &[(ci, 13, 0)],
        Some((0, 1, false)),
        "=PRODUCT(ABOVE)",
        "%g,",
    )
    .unwrap();
    assert_eq!(before, runs(&["begin:BOOKMARK", "text:4", "end"]));
    let want = runs(&[
        "begin:BOOKMARK",
        "text:4",
        "end",
        "begin:FORMULA",
        "text:6",
        "end",
    ]);
    assert_eq!(cell_runs(&doc, 13), want);
    let hwpx = doc.export_hwpx_native().unwrap();
    for bytes in [doc.export_hwp_native().unwrap(), hwpx] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(cell_runs(&reopened, 13), want);
    }
}

#[test]
fn a_second_easy_formula_edits_only_the_result_under_the_caret() {
    let (mut doc, pi, ci) = new_table(&[&["246"], &["가나"]]);
    let put = |doc: &mut DocumentCore, offset, formula, format| {
        let reply = doc
            .set_table_cell_formula_by_path(
                0,
                pi,
                &[(ci, 1, 0)],
                Some((0, offset, false)),
                formula,
                format,
            )
            .unwrap();
        serde_json::from_str::<Value>(&reply).unwrap()["start"]
            .as_u64()
            .unwrap()
    };
    assert_eq!(put(&mut doc, 1, "=SUM(ABOVE)", "%g,"), 1);
    assert_eq!(put(&mut doc, 5, "=AVG(ABOVE)", "%.2f,"), 5);
    assert_eq!(put(&mut doc, 11, "=PRODUCT(ABOVE)", "%g,"), 5);
    assert_eq!(put(&mut doc, 0, "=AVG(ABOVE)", "%.2f,"), 0);
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let saved = DocumentCore::from_bytes(&bytes).unwrap();
        let (pi, ci) = first_table(&saved);
        let Control::Table(table) = &saved.document().sections[0].paragraphs[pi].controls[ci]
        else {
            panic!("표")
        };
        assert_eq!(table.cells[1].paragraphs[0].text, "246.00가246나246");
        assert_eq!(formula_commands(&saved).len(), 3);
    }
}

#[test]
fn formulas_in_a_batch_lay_the_pages_out_once() {
    use rhwp::diagnostics::perf_counters::WorkCounters;
    let edit = |batch: bool| {
        let mut doc = open("easy.hwpx");
        let (pi, ci) = first_table(&doc);
        if batch {
            doc.begin_batch_native().unwrap();
        }
        let before = WorkCounters::current();
        for (cell, formula) in [(3, "=SUM(LEFT)"), (4, "=AVG(LEFT)"), (3, "=A1+B1")] {
            doc.set_table_cell_formula(0, pi, ci, cell, formula, "%g,")
                .unwrap();
        }
        doc.remove_table_cell_formulas(0, pi, ci, 4).unwrap();
        let laid = WorkCounters::current().since(before).typeset_paragraphs;
        if batch {
            doc.end_batch_native().unwrap();
        }
        let texts = ["D1", "E1"].map(|name| cell(&doc, name).1);
        (
            laid,
            texts,
            doc.page_count(),
            doc.get_table_cell_bboxes_at_page_native(0, pi, ci, 0)
                .unwrap(),
        )
    };
    let (stepwise, batched) = (edit(false), edit(true));
    assert!(stepwise.0 > 0);
    assert_eq!(batched.0, 0, "묶음 안에서는 쪽을 나누지 않는다");
    assert_eq!(
        (batched.1, batched.2, batched.3),
        (stepwise.1, stepwise.2, stepwise.3)
    );
}
