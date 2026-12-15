//! 계약 — 차트 넣기·데이터 편집은 산출을 다시 읽어 견주되 거절하지 않고, 어긋나면 진단만 남긴다.
//! 시각 측정: 해당 없음 — 편집 결과와 엔진 진단만 견준다.
//!
//! 예전에는 패처 산출을 스캐너가 다르게 읽으면 "편집 산출(②)이 목표 행렬과 다릅니다 — 쓰지
//! 않습니다"로 사용자 편집을 버렸다. 이제 편집은 들어가고, 정상 편집은 진단을 남기지 않는다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;

fn json(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("JSON {e}: {text}"))
}

fn data(core: &DocumentCore) -> serde_json::Value {
    json(&core.get_chart_data_by_index_native(0).unwrap())
}

#[test]
fn chart_insert_and_data_edit_write_without_diagnostics() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().expect("빈 문서");
    core.take_diagnostics();
    let inserted = serde_json::json!({
        "structure": true,
        "labels": ["1분기", "2분기"],
        "series": [
            {"name": "매출", "values": ["10", "20.5"]},
            {"name": "비용", "values": ["7", "8"]}
        ],
        "title": "실적"
    })
    .to_string();
    let result = json(
        &core
            .insert_chart_native(0, 0, 0, "column", &inserted, "")
            .unwrap(),
    );
    assert_eq!(result["ok"], true, "{result}");
    assert_eq!(data(&core)["title"], "실적");

    let edits = |dry_run: bool| {
        serde_json::json!({
            "structure": true,
            "labels": ["1분기", "2분기", "3분기"],
            "series": [
                {"name": "매출", "values": ["11", "21", "31"]},
                {"name": "비용", "values": ["6", "7", "8"]}
            ],
            "title": "분기 실적",
            "dryRun": dry_run
        })
        .to_string()
    };
    let dry = json(
        &core
            .set_chart_data_by_index_native(0, &edits(true))
            .unwrap(),
    );
    assert_eq!(dry["ok"], true, "{dry}");
    let wrote = json(
        &core
            .set_chart_data_by_index_native(0, &edits(false))
            .unwrap(),
    );
    assert_eq!(wrote["ok"], true, "{wrote}");
    let value = data(&core);
    assert_eq!(value["title"], "분기 실적");
    assert_eq!(
        value["series"][0]["values"],
        serde_json::json!(["11", "21", "31"])
    );
    assert_eq!(core.take_diagnostics(), Vec::<String>::new());
}
