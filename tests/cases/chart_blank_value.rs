//! 비어 있거나 파일에 없던 차트 값 칸을 채운 결과가 한컴 2024 저장본과 같다.
//! `blank`는 첫 칸이 `<c:v/>`이고, `missing`은 거기서 `Chart/chart1.xml`의 점 요소만 뺐다.
//! `filled`는 한컴에서 그 칸에 7을 쳐 저장한 것이다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::queries::chart_extract::{
    collect_charts, nested_chart_xml, zip_chart_xml,
};
use rhwp::document_core::DocumentCore;
use serde_json::{json, Value};

const BLANK_HWPX: &[u8] = include_bytes!("../fixtures/chart_blank_value/blank.hwpx");
const BLANK_HWP: &[u8] = include_bytes!("../fixtures/chart_blank_value/blank.hwp");
const MISSING_HWPX: &[u8] = include_bytes!("../fixtures/chart_blank_value/missing.hwpx");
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
