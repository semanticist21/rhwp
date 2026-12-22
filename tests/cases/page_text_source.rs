//! `get_page_text_layout_native`의 글 조각과 조판 부호 목록의 주소가 이어지는지 확인한다.
//!
//! 표본에는 본문(각주 번호 뒤)·표 칸·표 칸 각주·표 캡션·글상자·머리말·꼬리말·각주·미주·바탕쪽과 그 안의
//! 표 칸·글상자에 "…표시끝"을 넣고 "표시"에만 교정 부호를 걸었다. 한글 12.30은 이 부호를 모두 그린다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use serde_json::{json, Value};

/// 조각이 그린 글의 문서 주소 (구역, 바탕쪽, 문단, 경로)와 첫 글자 자리.
fn address(run: &Value) -> (Value, i64) {
    if let Some(source) = run.get("source") {
        let place = json!([
            source["section"],
            source.get("master"),
            source["para"],
            source["path"]
        ]);
        return (place, source["start"].as_i64().unwrap());
    }
    let path = run.get("cellPath").cloned().unwrap_or_else(|| json!([]));
    let para = run.get("parentParaIdx").unwrap_or(&run["paraIdx"]);
    let place = json!([run["secIdx"], null, para, path]);
    (place, run["charStart"].as_i64().unwrap_or(0))
}

#[test]
fn every_area_run_carries_the_address_of_its_proof_mark() {
    let bytes = include_bytes!("../fixtures/proof_marks_areas.hwpx");
    let core = DocumentCore::from_bytes(bytes).unwrap();
    let pages: Vec<Vec<Value>> = (0..core.page_count())
        .map(|page| {
            let layout = core.get_page_text_layout_native(page).unwrap();
            let layout: Value = serde_json::from_str(&layout).unwrap();
            layout["runs"].as_array().unwrap().clone()
        })
        .collect();
    let marks = core.control_codes_deep_native(&["교정 부호".to_string()]);
    assert_eq!(marks.len(), 15);
    for mark in marks {
        let path: Vec<Value> = mark
            .path
            .iter()
            .map(|step| {
                json!({
                    "controlIndex": step.control_index,
                    "cellIndex": step.cell_index,
                    "cellParaIndex": step.cell_para_index,
                })
            })
            .collect();
        let place = json!([mark.section, mark.master, mark.para, path]);
        let end = mark.proof.as_ref().unwrap().end as i64;
        let mut found = 0;
        for runs in &pages {
            let text: String = runs
                .iter()
                .filter(|run| address(run).0 == place)
                .flat_map(|run| {
                    let start = address(run).1;
                    let text = run["text"].as_str().unwrap();
                    (start..).zip(text.chars()).collect::<Vec<_>>()
                })
                .filter(|(at, _)| (mark.offset as i64..end).contains(at))
                .map(|(_, char)| char)
                .collect();
            if !text.is_empty() {
                assert_eq!(text, "표시", "{place}");
                found += 1;
            }
        }
        // 머리말·꼬리말·바탕쪽은 두 쪽 모두에 그린다.
        let repeated = mark.master.is_some()
            || matches!(mark.path.first(), Some(step) if ["header", "footer"].contains(&step.area));
        assert_eq!(found, if repeated { 2 } else { 1 }, "{place}");
    }
}

#[test]
fn plain_body_runs_carry_no_extra_address() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "본문 글").unwrap();
    let layout = core.get_page_text_layout_native(0).unwrap();
    assert!(layout.contains("본문 글") && !layout.contains("\"source\""));
}
