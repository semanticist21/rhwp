//! 다층 카테고리(라벨 열 여럿) 차트 — 읽기·편집·HWP/HWPX 저장 왕복.
//!
//! 한컴 차트 데이터 표는 라벨 열을 여럿 둘 수 있고, OOXML 은 `c:multiLvlStrRef` 로 저장한다.
//! 표본이 없어 엔진의 차트 넣기로 만든 차트를 다층으로 바꿔 쓴다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use serde_json::{json, Value};

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("JSON {e}: {text}"))
}

fn data(core: &DocumentCore) -> Value {
    let value = parse(&core.get_chart_data_by_index_native(0).unwrap());
    assert_eq!(value["ok"], true, "{value}");
    value
}

fn series_of(value: &Value) -> Vec<Value> {
    value["series"]
        .as_array()
        .unwrap()
        .iter()
        .map(|s| json!({ "name": s["name"], "values": s["values"] }))
        .collect()
}

fn edit(core: &mut DocumentCore, edits: Value) -> Value {
    let result = parse(
        &core
            .set_chart_data_by_index_native(0, &edits.to_string())
            .unwrap(),
    );
    assert_eq!(result["ok"], true, "{result}");
    result
}

fn hwp_chart() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_chart_native(0, 0, 0, "column", "", "").unwrap();
    core
}

fn hwpx_chart() -> DocumentCore {
    let path = format!(
        "{}/tests/fixtures/hancom_chart_insert/rchart-col.hwpx",
        env!("CARGO_MANIFEST_DIR")
    );
    DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap()
}

fn page_svg(core: &DocumentCore) -> String {
    core.render_page_svg_native(0).unwrap()
}

#[test]
fn adding_a_label_column_writes_multi_level_labels_that_survive_both_saves() {
    for (name, mut core) in [("hwp", hwp_chart()), ("hwpx", hwpx_chart())] {
        let before = data(&core);
        assert_eq!(before["labelsMultiLevel"], false, "{name}");
        assert_eq!(before["labelLevels"], json!([]), "{name}");
        let labels = json!(["1월", "2월", "7월", "8월"]);
        let levels = json!([["상반기", "", "하반기", ""]]);
        let result = edit(
            &mut core,
            json!({
                "structure": true,
                "labels": labels,
                "labelLevels": levels,
                "series": series_of(&before),
            }),
        );
        if name == "hwpx" {
            assert_eq!(
                result["wrote"],
                json!(["zipPart", "nestedCopy"]),
                "{result}"
            );
        }
        let after = data(&core);
        assert_eq!(after["labelsMultiLevel"], true, "{name}: {after}");
        assert_eq!(after["labels"], labels, "{name}");
        assert_eq!(after["labelLevels"], levels, "{name}");
        assert_eq!(
            series_of(&after),
            series_of(&before),
            "{name}: 값은 그대로다"
        );
        // 화면: 안쪽 라벨과 바깥 층 묶음 라벨을 모두 그린다(바깥 층 글이 안쪽 라벨로 새지 않는다).
        let svg = page_svg(&core);
        for text in ["1월", "8월", "상반기", "하반기"] {
            assert!(svg.contains(text), "{name}: {text} 이 그려지지 않았다");
        }
        assert_eq!(svg.matches("hwp-chart-cat-level").count(), 2, "{name}");

        for bytes in [
            core.export_hwp_with_adapter_snapshot().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let reopened = DocumentCore::from_bytes(&bytes).unwrap();
            let value = data(&reopened);
            assert_eq!(value["labels"], labels, "{name}: {value}");
            assert_eq!(value["labelLevels"], levels, "{name}: {value}");
            assert_eq!(series_of(&value), series_of(&before), "{name}");
        }
    }
}

#[test]
fn multi_level_charts_take_row_edits_and_go_back_to_one_level() {
    let mut core = hwpx_chart();
    let before = data(&core);
    let series = series_of(&before);
    edit(
        &mut core,
        json!({
            "structure": true,
            "labels": ["1월", "2월", "7월", "8월"],
            "labelLevels": [["상반기", "", "하반기", ""]],
            "series": series,
        }),
    );

    // 행을 더할 때 바깥 층을 주지 않으면 새 행의 묶음을 알 수 없어 거부한다.
    let grown: Vec<Value> = series
        .iter()
        .map(|s| {
            let mut values = s["values"].as_array().unwrap().clone();
            values.push(json!("9"));
            json!({ "name": s["name"], "values": values })
        })
        .collect();
    let refused = parse(
        &core
            .set_chart_data_by_index_native(
                0,
                &json!({ "structure": true, "labels": ["1월", "2월", "7월", "8월", "9월"], "series": grown })
                    .to_string(),
            )
            .unwrap(),
    );
    assert_eq!(refused["ok"], false);
    assert_eq!(
        refused["invalid"][0]["reason"], "labelLevelsRequired",
        "{refused}"
    );

    edit(
        &mut core,
        json!({
            "structure": true,
            "labels": ["1월", "2월", "7월", "8월", "9월"],
            "labelLevels": [["상반기", "", "하반기", "", ""]],
            "series": grown,
        }),
    );
    let value = data(&core);
    assert_eq!(value["labels"], json!(["1월", "2월", "7월", "8월", "9월"]));
    assert_eq!(
        value["labelLevels"],
        json!([["상반기", "", "하반기", "", ""]])
    );
    assert_eq!(series_of(&value), grown);

    // 값만 고치는 편집은 층을 그대로 둔다.
    let mut tweaked = grown.clone();
    tweaked[0]["values"][0] = json!("1.5");
    edit(&mut core, json!({ "structure": true, "series": tweaked }));
    assert_eq!(
        data(&core)["labelLevels"],
        json!([["상반기", "", "하반기", "", ""]])
    );

    // 빈 바깥 층은 한 층 라벨로 되돌린다.
    edit(
        &mut core,
        json!({ "structure": true, "labelLevels": [], "series": tweaked }),
    );
    let value = data(&core);
    assert_eq!(value["labelsMultiLevel"], false, "{value}");
    assert_eq!(value["labelLevels"], json!([]));
    assert_eq!(value["labels"], json!(["1월", "2월", "7월", "8월", "9월"]));
    let reopened =
        DocumentCore::from_bytes(&core.export_hwp_with_adapter_snapshot().unwrap()).unwrap();
    assert_eq!(data(&reopened)["labelsMultiLevel"], false);
}
