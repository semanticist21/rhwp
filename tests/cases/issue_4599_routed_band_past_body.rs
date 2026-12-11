//! 관계형·고정형: 앞이 자라 블록 표 띠가 본문 바닥을 넘은 HWPX 재열기본의 쪽 수와 글줄의 쪽 소속을 견준다.
//! 주석 갱신: 2026-12-12 (Asia/Seoul). 새 파일이라 직전 파일 커밋이 없다.
//! 래스터 시각 일치율은 측정하지 않았다. 고정형은 한컴 쪽 수(2)뿐이고, 나머지는 글줄의 쪽 소속과
//! 본문 아래끝 안쪽 관계만 검사하며 절대 좌표를 고정하지 않는다.
//! 근거: `36374873_night_guard_log_edited.hwpx`는 원본에 앱 AI 편집(각주·행 넣기·표 넣기)을 한 뒤
//! rhwp가 저장한 HWPX다. macOS 한컴 HWP에서 열면 2쪽이고, 1쪽은 결재란·문서번호 줄·13x8 표로
//! 끝나며 문서번호 문단의 둘째 줄과 `붙임:` 이하는 2쪽에 있다(2026-12-12 화면·상태줄 확인).
//!
//! 13x8 표는 공백 host(pi=4)에 문단 기준 위아래 배치로 놓이고, 저장 사다리는 다음 문단의 첫 줄을
//! 표 위 틈에, 둘째 줄을 표 아래에 둔다. 조판은 사다리를 따라 흐름을 host 줄 끝으로 되돌리고 뒤
//! 문단의 저장 스냅에 띠를 맡긴다. 앞이 자라 띠가 본문 바닥을 넘으면 띠 아래 저장 자리도 본문 밖이라
//! 스냅이 거절되고, 띠를 잃은 흐름이 뒤 문단을 모두 1쪽에 담아 종이 아래로 그렸다(1쪽, y 1102–1145px, 종이 1122px).
//!
//! `36374873_night_guard_log_rows.hwpx`는 원본에 각주를 단 뒤 첫 표에 행 2개를 넣고 rhwp가 저장한
//! HWPX다(행 넣기가 표 아래 저장 줄을 함께 내린 뒤). macOS 한컴 HWP에서 열면 2쪽이고 1쪽은 13x8 표로
//! 끝나며 `붙임:`은 2쪽에 있다(2026-12-12 화면·상태줄 확인). 띠는 본문 안에서 끝나지만 띠 아래 저장
//! 줄이 본문 밖이라 스냅이 거절되고, 흐름이 띠 안 순차 자리에 뒤 문단을 담아 1쪽 종이 아래로 그렸다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::wasm_api::HwpDocument;

fn walk(node: &serde_json::Value, out: &mut Vec<(String, String, f64, f64)>) {
    let kind = node.get("type").and_then(|t| t.as_str()).unwrap_or("");
    if let Some(bbox) = node.get("bbox") {
        let y = bbox.get("y").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let h = bbox.get("h").and_then(|v| v.as_f64()).unwrap_or(0.0);
        let text = node.get("text").and_then(|t| t.as_str()).unwrap_or("");
        out.push((kind.to_string(), text.to_string(), y, y + h));
    }
    for child in node
        .get("children")
        .and_then(|c| c.as_array())
        .into_iter()
        .flatten()
    {
        walk(child, out);
    }
}

fn page_nodes(doc: &HwpDocument, page: u32) -> (Vec<(String, String, f64, f64)>, f64) {
    let tree: serde_json::Value =
        serde_json::from_str(&doc.get_page_render_tree(page).expect("render tree")).unwrap();
    let info: serde_json::Value =
        serde_json::from_str(&doc.get_page_info(page).expect("page info")).unwrap();
    let bottom = info["height"].as_f64().unwrap() - info["marginBottom"].as_f64().unwrap();
    let mut nodes = Vec::new();
    walk(&tree, &mut nodes);
    (nodes, bottom)
}

/// 한컴처럼 2쪽이고, 모든 글줄이 본문 안에 있으며, 표 아래로 도는 `붙임:`은 2쪽에 있는지 견주고
/// 글별 쪽 찾기를 돌려준다.
fn routed_pages(sample: &str) -> Vec<(String, u32)> {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(sample);
    let doc = HwpDocument::from_bytes(&std::fs::read(path).expect("sample")).expect("parse");
    assert_eq!(doc.page_count(), 2, "한컴은 2쪽");

    let mut text_pages = Vec::new();
    for page in 0..doc.page_count() {
        let (nodes, body_bottom) = page_nodes(&doc, page);
        for (kind, text, top, bottom) in &nodes {
            if kind == "TextLine" {
                // 본문 글줄은 본문 아래끝 안에 있어야 한다(각주 줄도 본문 아래끝 위에 놓인다).
                assert!(
                    *bottom <= body_bottom + 0.5,
                    "{page}쪽 글줄 y {top:.1}–{bottom:.1}이 본문 아래끝 {body_bottom:.1} 밖"
                );
            }
            if !text.is_empty() {
                text_pages.push((text.clone(), page));
            }
        }
    }
    assert_eq!(
        page_of(&text_pages, "붙"),
        1,
        "표 아래로 도는 `붙임:`은 2쪽"
    );
    text_pages
}

fn page_of(text_pages: &[(String, u32)], prefix: &str) -> u32 {
    text_pages
        .iter()
        .find(|(text, _)| text.starts_with(prefix))
        .map(|(_, page)| *page)
        .unwrap_or_else(|| panic!("'{prefix}' 글이 렌더 트리에 없다"))
}

#[test]
fn lines_routed_below_a_band_past_the_body_move_to_the_next_page() {
    let text_pages = routed_pages("samples/issue4599/36374873_night_guard_log_edited.hwpx");
    assert_eq!(
        page_of(&text_pages, "문서번호"),
        0,
        "문서번호 줄은 표 위 틈(1쪽)에 남는다"
    );
}

#[test]
fn paragraphs_stored_below_a_band_past_the_body_move_to_the_next_page() {
    let text_pages = routed_pages("samples/issue4599/36374873_night_guard_log_rows.hwpx");
    assert_eq!(page_of(&text_pages, "야간"), 0, "제목 표는 1쪽");
}
