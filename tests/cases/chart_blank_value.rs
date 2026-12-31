//! 비어 있거나 파일에 없던 차트 값 칸을 채우고, 있던 값을 지운 결과가 한컴 2024 저장본과 같다.
//! `blank`는 첫 칸이 `<c:v/>`이고, `missing`은 거기서 `Chart/chart1.xml`의 점 요소만 뺐다.
//! `filled`는 한컴에서 그 칸에 7을 쳐 저장한 것이다. `short`는 둘째 계열만 한 점 짧고(`ptCount` 2, 셀 범위
//! `$C$2:$C$3`), `short_filled`·`short_cleared`는 그 계열의 셋째 칸에 3을 치거나 둘째 칸을 지워 저장한 것이다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::queries::chart_extract::{
    collect_charts, nested_chart_xml, zip_chart_xml,
};
use rhwp::document_core::DocumentCore;
use serde_json::{json, Value};

const BLANK_HWPX: &[u8] = include_bytes!("../fixtures/chart_blank_value/blank.hwpx");
const BLANK_HWP: &[u8] = include_bytes!("../fixtures/chart_blank_value/blank.hwp");
const MISSING_HWPX: &[u8] = include_bytes!("../fixtures/chart_blank_value/missing.hwpx");
const SHORT_HWPX: &[u8] = include_bytes!("../fixtures/chart_blank_value/short.hwpx");
const SHORT_HWP: &[u8] = include_bytes!("../fixtures/chart_blank_value/short.hwp");
const SHORT_FILLED: &[u8] = include_bytes!("../fixtures/chart_blank_value/short_filled.hwpx");
const SHORT_CLEARED: &[u8] = include_bytes!("../fixtures/chart_blank_value/short_cleared.hwpx");
const FILLED_HWPX: &[u8] = include_bytes!("../fixtures/chart_blank_value/filled.hwpx");

/// 차트 파트와 그 파트를 못 읽는 프로그램이 쓰는 대체 OLE의 XML.
fn copies(core: &DocumentCore) -> (Option<String>, String) {
    let chart = collect_charts(core.document()).remove(0);
    let text = |bytes: Vec<u8>| String::from_utf8(bytes).unwrap();
    (
        zip_chart_xml(core.document(), &chart).map(text),
        text(nested_chart_xml(core.document(), &chart).unwrap()),
    )
}

fn data(core: &DocumentCore) -> Value {
    serde_json::from_str(&core.get_chart_data_by_index_native(0).unwrap()).unwrap()
}

fn set(core: &mut DocumentCore, edits: Value) {
    let out = core
        .set_chart_data_by_index_native(0, &edits.to_string())
        .unwrap();
    let out: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(out["ok"], true, "{out}");
}

#[test]
fn filling_an_empty_or_missing_value_writes_what_hancom_writes() {
    let (zip, nested) = copies(&DocumentCore::from_bytes(FILLED_HWPX).unwrap());
    assert_eq!(zip.as_ref(), Some(&nested));
    for (name, bytes) in [
        ("blank.hwpx", BLANK_HWPX),
        ("blank.hwp", BLANK_HWP),
        ("missing.hwpx", MISSING_HWPX),
    ] {
        let mut core = DocumentCore::from_bytes(bytes).unwrap();
        let mut series = data(&core)["series"].clone();
        assert_eq!(series[0]["values"], json!(["", "2.5", "3.5", "4.5"]));
        series[0]["values"][0] = json!("7");
        set(&mut core, json!({ "series": series }));
        let check = |core: &DocumentCore, step: &str| {
            let (zip, own) = copies(core);
            assert_eq!(own, nested, "{name} {step}");
            assert_eq!(zip.is_some(), name.ends_with("hwpx"), "{name} {step}");
            assert!(zip.is_none_or(|zip| zip == nested), "{name} {step}");
        };
        check(&core, "편집");
        let hwpx = core.export_hwpx_native().unwrap();
        let hwp = core.export_hwp_native().unwrap();
        for (step, saved) in [("HWPX", hwpx), ("HWP", hwp)] {
            let reopened = DocumentCore::from_bytes(&saved).unwrap();
            assert_eq!(data(&reopened)["series"], series, "{name} {step}");
            assert_eq!(copies(&reopened).1, nested, "{name} {step}");
        }
    }
}

/// 빈 칸이 남은 채로 다른 칸이나 행·계열만 바꿔도 그 칸은 비어 있다.
#[test]
fn rows_and_series_are_added_beside_a_blank_value() {
    for bytes in [BLANK_HWPX, BLANK_HWP, MISSING_HWPX] {
        let mut core = DocumentCore::from_bytes(bytes).unwrap();
        let before = data(&core);
        let mut series = before["series"].clone();
        for one in series.as_array_mut().unwrap() {
            one["values"].as_array_mut().unwrap().push(json!("9"));
        }
        let added = json!({ "name": "계열 4", "values": ["1", "2", "3", "4", "5"] });
        series.as_array_mut().unwrap().push(added);
        let mut labels = before["labels"].clone();
        labels.as_array_mut().unwrap().push(json!("항목 5"));
        set(
            &mut core,
            json!({ "structure": true, "labels": labels, "series": series }),
        );
        let after = data(&core);
        assert_eq!(after["series"], series);
        assert_eq!(after["labels"], labels);
        assert_eq!(after["series"][0]["values"][0], "");
        // 이어서 그 칸을 채운다.
        series[0]["values"][0] = json!("7");
        set(&mut core, json!({ "series": series }));
        assert_eq!(data(&core)["series"], series);
    }
}

/// 짧은 계열의 없던 칸을 채우면 점과 `ptCount`만 늘고 셀 범위는 그대로다. 지운 칸은 빈 점으로 남는다.
#[test]
fn a_short_series_and_a_cleared_value_are_written_as_hancom_writes_them() {
    for (name, bytes, values, hancom) in [
        ("채움 hwpx", SHORT_HWPX, ["2.4", "4.4", "3"], SHORT_FILLED),
        ("채움 hwp", SHORT_HWP, ["2.4", "4.4", "3"], SHORT_FILLED),
        ("비움 hwpx", SHORT_HWPX, ["2.4", "", ""], SHORT_CLEARED),
        ("비움 hwp", SHORT_HWP, ["2.4", "", ""], SHORT_CLEARED),
    ] {
        let want = copies(&DocumentCore::from_bytes(hancom).unwrap());
        let mut core = DocumentCore::from_bytes(bytes).unwrap();
        let mut series = data(&core)["series"].clone();
        series[1]["values"] = json!(values);
        set(&mut core, json!({ "series": series }));
        let check = |core: &DocumentCore, step: &str| {
            let (zip, own) = copies(core);
            assert_eq!(own, want.1, "{name} {step}");
            assert!(zip.is_none_or(|zip| zip == want.1), "{name} {step}");
        };
        check(&core, "편집");
        for saved in [core.export_hwpx_native(), core.export_hwp_native()] {
            check(&DocumentCore::from_bytes(&saved.unwrap()).unwrap(), "저장");
        }
    }
}

/// 짧은 계열이 있어도 행과 계열을 더하고 지우며, 그 계열의 없던 칸은 빈 채로 둔다.
#[test]
fn rows_and_series_change_beside_a_short_series() {
    let mut core = DocumentCore::from_bytes(SHORT_HWPX).unwrap();
    let before = data(&core);
    let grid = |rows: [[&str; 4]; 3]| {
        let names = ["계열 1", "계열 2", "계열 3"];
        let series = names.iter().zip(rows);
        series
            .map(|(name, values)| json!({ "name": name, "values": values }))
            .collect::<Vec<_>>()
    };
    let names: Vec<_> = (0..3)
        .map(|i| before["series"][i]["name"].clone())
        .collect();
    assert_eq!(names, ["계열 1", "계열 2", "계열 3"]);
    // 첫 행 앞에 행을 넣으면 둘째 계열의 없던 칸은 넷째 행이 된다.
    let mut series = grid([
        ["0", "4.3", "2.5", "3.5"],
        ["0", "2.4", "4.4", ""],
        ["0", "2", "2", "3"],
    ]);
    series.push(json!({ "name": "계열 4", "values": ["1", "2", "", "4"] }));
    let labels = json!(["", "항목 1", "항목 2", "항목 3"]);
    set(
        &mut core,
        json!({ "structure": true, "labels": labels, "series": series }),
    );
    let after = data(&core);
    assert_eq!(after["labels"], labels);
    assert_eq!(after["series"][0], series[0]);
    assert_eq!(after["series"][1]["values"], json!(["0", "2.4", "4.4"]));
    assert_eq!(after["series"][2], series[2]);
    assert_eq!(after["series"][3], series[3]);
    // 넷째 행에 값을 넣은 뒤 셋째 행을 지운다.
    let labels = json!(["", "항목 1", "항목 3"]);
    let values = [
        ["0", "4.3", "3.5"],
        ["0", "2.4", "7"],
        ["0", "2", "3"],
        ["1", "2", "4"],
    ];
    for (one, values) in series.iter_mut().zip(values) {
        one["values"] = json!(values);
    }
    set(
        &mut core,
        json!({ "structure": true, "labels": labels, "series": series }),
    );
    assert_eq!(data(&core)["series"], json!(series));
}

/// 값을 모두 지운 계열은 한컴에서 차트를 깨뜨려 쓰지 않는다.
#[test]
fn a_series_keeps_at_least_one_value() {
    let mut core = DocumentCore::from_bytes(SHORT_HWPX).unwrap();
    let kept = copies(&core);
    let mut series = data(&core)["series"].clone();
    series[1]["values"] = json!(["", "", ""]);
    let edits = json!({ "series": series }).to_string();
    let out = core.set_chart_data_by_index_native(0, &edits).unwrap();
    let out: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(out["invalid"][0]["reason"], "emptySeries", "{out}");
    assert_eq!(copies(&core), kept);
}

/// 분산형·거품형·주식형의 값도 한컴이 쓴 대로 비우고 채운다. `*_filled`는 둘째 칸에 7을 친 것, `*_cleared`는 그 칸을
/// 지운 것이다.
#[test]
fn scatter_bubble_and_stock_values_are_cleared_as_hancom_clears_them() {
    macro_rules! saved {
        ($kind:literal) => {
            (
                $kind,
                include_bytes!(concat!(
                    "../fixtures/chart_blank_value/",
                    $kind,
                    "_filled.hwpx"
                )) as &[u8],
                include_bytes!(concat!(
                    "../fixtures/chart_blank_value/",
                    $kind,
                    "_cleared.hwpx"
                )) as &[u8],
            )
        };
    }
    for (kind, filled, cleared) in [saved!("scatter"), saved!("bubble"), saved!("stock")] {
        for (from, to, value) in [(filled, cleared, ""), (cleared, filled, "7")] {
            let want = copies(&DocumentCore::from_bytes(to).unwrap());
            let mut core = DocumentCore::from_bytes(from).unwrap();
            let mut series = data(&core)["series"].clone();
            series[0]["values"][1] = json!(value);
            set(&mut core, json!({ "series": series }));
            assert_eq!(copies(&core), want, "{kind} {value:?}");
            for saved in [core.export_hwpx_native(), core.export_hwp_native()] {
                let reopened = DocumentCore::from_bytes(&saved.unwrap()).unwrap();
                assert_eq!(copies(&reopened).1, want.1, "{kind} {value:?}");
                assert_eq!(data(&reopened)["series"], series, "{kind} {value:?}");
            }
        }
    }
}

/// 분산형·거품형·주식형은 마지막 칸이 비어 있어도 그 위나 아래에 행을 더하고, 빈칸은 다시 채울 수 있는 점으로 남는다.
#[test]
fn rows_are_added_beside_a_blank_last_value_of_scatter_bubble_and_stock() {
    for (kind, bytes) in [
        (
            "scatter",
            include_bytes!("../fixtures/chart_blank_value/scatter_filled.hwpx") as &[u8],
        ),
        (
            "bubble",
            include_bytes!("../fixtures/chart_blank_value/bubble_filled.hwpx"),
        ),
        (
            "stock",
            include_bytes!("../fixtures/chart_blank_value/stock_filled.hwpx"),
        ),
    ] {
        let hwp = DocumentCore::from_bytes(bytes)
            .unwrap()
            .export_hwp_native()
            .unwrap();
        for bytes in [bytes, &hwp] {
            let mut core = DocumentCore::from_bytes(bytes).unwrap();
            let before = data(&core);
            let mut labels = before["labels"].clone();
            let mut series = before["series"].clone();
            let rows = labels.as_array().unwrap().len();
            // 마지막 값을 지운 뒤 첫 행 앞에 행을 넣고, 끝에도 첫 계열만 빈 행을 더한다.
            series[0]["values"][rows - 1] = json!("");
            set(&mut core, json!({ "series": series }));
            assert_eq!(data(&core)["series"], series, "{kind} 비움");
            for (row, blank) in [(0, false), (rows + 1, true)] {
                let insert = |list: &mut Value, text: &str| {
                    list.as_array_mut().unwrap().insert(row, json!(text));
                };
                insert(&mut labels, "9");
                for (i, one) in series.as_array_mut().unwrap().iter_mut().enumerate() {
                    insert(&mut one["values"], if blank && i == 0 { "" } else { "5" });
                    if one["sizes"].is_array() {
                        insert(&mut one["sizes"], "1");
                    }
                }
                let edits = json!({ "structure": true, "labels": labels, "series": series });
                set(&mut core, edits);
                let after = data(&core);
                assert_eq!(after["series"], series, "{kind} {row}행");
                assert_eq!(after["labels"], labels, "{kind} {row}행");
            }
            // 저장하고 다시 연 뒤에도 두 빈칸은 비어 있고, 값을 넣을 수 있다.
            for saved in [core.export_hwpx_native(), core.export_hwp_native()] {
                let mut reopened = DocumentCore::from_bytes(&saved.unwrap()).unwrap();
                assert_eq!(data(&reopened)["series"], series, "{kind} 저장");
                let mut filled = series.clone();
                for row in [rows, rows + 1] {
                    assert_eq!(filled[0]["values"][row], "", "{kind}");
                    filled[0]["values"][row] = json!("7");
                }
                set(&mut reopened, json!({ "series": filled }));
                assert_eq!(data(&reopened)["series"], filled, "{kind} 채움");
            }
        }
    }
}
