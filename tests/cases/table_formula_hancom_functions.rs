//! 검사 유형: 관계형(오류 시 문서 불변)·고정형(독립 함수 의미와 계산 결과); 페이지 절대 px 좌표 핀 없음.
//! 주석 갱신: 2026-11-05T15:49:15+09:00; 직전 파일 변경: 709a7fbf5350ef63601dac255844f6b1dbcfb424 2026-11-05T14:38:03+09:00.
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
//! 계산식 함수의 뜻을 한/글에 맞춘다.
//!
//! 한컴 도움말(`table/calculation/calculation(function).htm`)은 LOG를 상용로그(밑 10),
//! LN을 자연로그로 적고 DEGTORAD·RADTODEG와 자릿수를 받는 ROUND를 둔다. 한/글 12.30(Mac)의
//! 표 > 계산식에서 같은 식을 넣어 읽은 값: LOG(100)=2, LN(100)=4.60517,
//! ROUND(123.456,1)=123.5, ROUND(123.456,2)=123.46, ROUND(123.456,-1)=120,
//! ROUND(-2.5,0)=-3, ROUND(0.5,0)=1, ROUND(2.675,2)=2.68, ROUND(123.456,1.7)=123.5,
//! ROUND(123.456,-1.7)=120, DEGTORAD(180)=3.141593, RADTODEG(3.14159265358979)=180.
//! 자릿수 없는 ROUND(2.5)는 한/글에서 "잘못된 계산식"이다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::table_calc::{evaluate_formula, TableContext};
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;

fn eval(formula: &str) -> f64 {
    let ctx = TableContext {
        row_count: 2,
        col_count: 2,
        current_row: 1,
        current_col: 1,
    };
    // A1=100, 나머지 칸은 비어 있다.
    let cell = |col: usize, row: usize| (col == 0 && row == 0).then_some(100.0);
    evaluate_formula(formula, &ctx, &cell).unwrap_or_else(|e| panic!("{formula}: {e}"))
}

fn assert_close(formula: &str, expected: f64) {
    let value = eval(formula);
    assert!(
        (value - expected).abs() < 1e-9,
        "{formula} = {value}, 기대 {expected}"
    );
}

#[test]
fn log_is_common_logarithm_and_ln_is_natural() {
    assert_close("=LOG(100)", 2.0);
    assert_close("=LOG(A1)", 2.0);
    assert_close("=LN(100)", 100f64.ln());
    assert_close("=LN(A1)", 100f64.ln());
}

#[test]
fn degree_and_radian_conversions() {
    assert_close("=DEGTORAD(180)", std::f64::consts::PI);
    assert_close("=RADIAN(180)", std::f64::consts::PI);
    assert_close("=RADTODEG(3.14159265358979)", 180.0);
}

#[test]
fn round_takes_decimal_digits_like_hancom() {
    assert_eq!(eval("=ROUND(123.456,1)"), 123.5);
    assert_eq!(eval("=ROUND(123.456,2)"), 123.46);
    assert_eq!(eval("=ROUND(123.456,-1)"), 120.0);
    assert_eq!(eval("=ROUND(123.456,0)"), 123.0);
    assert_eq!(eval("=ROUND(-2.5,0)"), -3.0);
    assert_eq!(eval("=ROUND(0.5,0)"), 1.0);
    assert_eq!(eval("=ROUND(2.675,2)"), 2.68);
    // 자릿수의 소수 부분은 버린다.
    assert_eq!(eval("=ROUND(123.456,1.7)"), 123.5);
    assert_eq!(eval("=ROUND(123.456,-1.7)"), 120.0);
    // 자릿수 없는 ROUND는 0자리로 계산하던 기존 형태를 지킨다.
    assert_eq!(eval("=ROUND(2.5)"), 3.0);
}

#[test]
fn wrong_argument_counts_are_rejected() {
    let ctx = TableContext {
        row_count: 1,
        col_count: 1,
        current_row: 0,
        current_col: 0,
    };
    for formula in ["=LN(1,2)", "=ROUND(1,2,3)", "=RADTODEG()"] {
        assert!(
            evaluate_formula(formula, &ctx, &|_, _| None).is_err(),
            "{formula}"
        );
    }
}

#[test]
fn non_finite_results_are_rejected_before_writing_a_cell() {
    let mut core =
        DocumentCore::from_bytes(include_bytes!("../fixtures/table_formula/easy.hwpx")).unwrap();
    let (para, control) = core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(pi, paragraph)| {
            paragraph
                .controls
                .iter()
                .position(|control| matches!(control, Control::Table(_)))
                .map(|ci| (pi, ci))
        })
        .unwrap();
    let before = format!("{:?}", core.document());
    for formula in ["=LN(-1)", "=LN(0)", "=LOG(0)", "=SQRT(-1)", "=EXP(1000)"] {
        for write_result in [false, true] {
            let error = core
                .evaluate_table_formula(0, para, control, 0, 0, formula, write_result)
                .expect_err("비유한 결과는 JSON 생성과 셀 변경 전에 거부한다");
            assert!(error.to_string().contains("유한한 숫자"), "{error}");
            assert_eq!(format!("{:?}", core.document()), before, "{formula}");
        }
    }
}

/// 첫 표의 계산식 결과를 셀과 문단 차례로 `|`로 잇는다.
fn results(core: &DocumentCore, (para, control): (usize, usize)) -> String {
    let Control::Table(table) = &core.document().sections[0].paragraphs[para].controls[control]
    else {
        unreachable!()
    };
    let paragraphs = table.cells.iter().flat_map(|cell| &cell.paragraphs);
    let texts = paragraphs.filter_map(|p| {
        let range = p
            .field_ranges
            .iter()
            .find(|range| matches!(p.controls.get(range.control_idx), Some(Control::Field(_))))?;
        let length = range.end_char_idx - range.start_char_idx;
        let text = p.text.chars().skip(range.start_char_idx).take(length);
        Some(text.collect::<String>())
    });
    texts.collect::<Vec<_>>().join("|")
}

fn first_table(core: &DocumentCore) -> (usize, usize) {
    let paragraphs = core.document().sections[0].paragraphs.iter().enumerate();
    paragraphs
        .filter_map(|(para, p)| {
            let table = |control: &Control| matches!(control, Control::Table(_));
            Some((para, p.controls.iter().position(table)?))
        })
        .next()
        .expect("표")
}

/// 한글 2024(13.0.0.4132)에서 소수로 채운 표의 D1에 식을 넣고 셀을 합치거나 행을 지운 값(`edits.tsv`). 행을 지우면 바로,
/// 합치면 다시 계산할 때 값이 바뀐다. 편집의 주소는 앞 합치기로 셀이 없어진 열을 지운 뒤의 것이다. 이름이 h인 줄은 서로 참조하는 식이라 한글이 편집하고 저장한 파일을 연다.
#[test]
fn formulas_whose_cells_are_gone_follow_hancom() {
    const PRIMES: [u8; 18] = [
        2, 3, 5, 7, 11, 13, 17, 19, 23, 29, 31, 37, 41, 43, 47, 53, 59, 61,
    ];
    let folder = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/table_formula_hancom2024"
    );
    let facts = std::fs::read_to_string(format!("{folder}/edits.tsv")).unwrap();
    let mut wrong = Vec::new();
    let mut cases = 0;
    for line in facts.lines().skip(1) {
        cases += 1;
        let columns: Vec<&str> = line.split('\t').collect();
        let [name, formula, rows, content, result, edits, live, recalculated] = columns[..] else {
            panic!("{line}");
        };
        let mut check = |step: &str, got: String, want: &str| {
            if got != want {
                wrong.push(format!("{name} {formula} {step}: {got}, 한글 {want}"));
            }
        };
        let mut documents = Vec::new();
        if name.starts_with('h') {
            for extension in ["hwp", "hwpx"] {
                let bytes = std::fs::read(format!("{folder}/{name}-live.{extension}")).unwrap();
                documents.push((extension, DocumentCore::from_bytes(&bytes).unwrap()));
            }
        } else {
            let rows: usize = rows.parse().unwrap();
            let mut core = DocumentCore::new_empty();
            core.create_blank_document_native().unwrap();
            core.create_table_native(0, 0, 0, rows as u16, 4).unwrap();
            let (para, control) = first_table(&core);
            for (index, value) in PRIMES[..rows * 3].iter().enumerate() {
                let text = match content.strip_prefix("A2=") {
                    Some(text) if index == 3 => text.to_string(),
                    _ => value.to_string(),
                };
                if !text.is_empty() {
                    let cell = index / 3 * 4 + index % 3;
                    core.insert_text_in_cell_native(0, para, control, cell, 0, 0, &text)
                        .unwrap();
                }
            }
            core.set_table_cell_formula(0, para, control, 3, formula, "%g,")
                .unwrap();
            // 한글 2024의 IF는 조건에 셀 주소만 쓰면 편집하기 전부터 오류다. 우리는 0이 아닌 값을 참으로 읽는다.
            let differs = formula.starts_with("=IF(");
            if !differs {
                check("넣은 값", results(&core, (para, control)), result);
            }
            for edit in edits.split("; ").filter(|edit| *edit != "-") {
                let (kind, numbers) = edit.split_once(' ').unwrap();
                let n: Vec<u16> = numbers.split(' ').map(|n| n.parse().unwrap()).collect();
                if kind == "delete" {
                    core.delete_table_row_native(0, para, control, n[0])
                } else {
                    core.merge_table_cells_native(0, para, control, n[0], n[1], n[2], n[3])
                }
                .unwrap();
            }
            if !differs || edits.starts_with("delete") {
                check("편집 직후", results(&core, (para, control)), live);
            }
            for (extension, bytes) in [
                ("hwp", core.export_hwp_native()),
                ("hwpx", core.export_hwpx_native()),
            ] {
                let reopened = DocumentCore::from_bytes(&bytes.unwrap()).unwrap();
                documents.push((extension, reopened));
            }
            documents.push(("편집한 문서", core));
        }
        for (step, mut core) in documents {
            let at = first_table(&core);
            if name.starts_with('h') {
                check(step, results(&core, at), live);
            }
            core.recalculate_table_formulas(0, at.0, at.1, true)
                .unwrap();
            check(
                &format!("{step} 다시 계산"),
                results(&core, at),
                recalculated,
            );
        }
    }
    assert_eq!(cases, 78);
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
