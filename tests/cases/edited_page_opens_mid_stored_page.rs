//! 고정형·관계형: 편집으로 쪽이 원본 저장 쪽 중간에서 열린 HWPX 재열기본의 쪽 수와 표·글의 쪽 소속을 견준다.
//! 주석 갱신: 2026-12-12 (Asia/Seoul). 새 파일이라 직전 파일 커밋이 없다.
//! 래스터 시각 일치율은 측정하지 않았다. 고정형은 한컴 쪽 수뿐이고, 나머지는 글의 쪽 소속과 본문
//! 아래끝 안쪽 관계만 검사하며 절대 좌표를 고정하지 않는다.
//! 근거: 두 파일은 원본에 Hannote 앱 AI 편집(글 모양·문단 모양·각주·표 행/칸 넣기·지우기·셀 글·첫
//! 문단 2x2 표 넣기)을 한 뒤 rhwp가 저장한 HWPX다. macOS 한컴 HWP에서 열면
//! `fdi_2024_annual_edited.hwpx`는 9쪽이고 1쪽은 `< 지역별 동향(억 달러, %) >` 캡션으로 끝나며 그 표는
//! 2쪽 맨 위에서 통째로 시작한다. `kaf_appendix_2020_edited.hwpx`는 55쪽이다(2026-12-12 화면·상태줄 확인).
//!
//! 앞이 자라 rhwp가 쪽을 원본 저장 쪽 중간에서 열면, 원본 쪽 기준의 저장 좌표는 이 쪽의 자리가 아니다.
//! 해외직접투자: 앞 표와 겹쳐 새 쪽으로 넘긴 표가 지난 쪽의 문단 시작 높이와 원본 쪽 좌표로 새 쪽
//! 바닥에 놓여 두 쪽으로 쪼개졌다(10쪽). kaf: 저장 자리가 원본 쪽 맨 위에서 재면 본문을 근소하게
//! 넘는 표 문단을, 새 쪽 원점에서 재면 들어가는데도 다음 쪽으로 넘겼다(56쪽).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::wasm_api::HwpDocument;

fn open(sample: &str) -> HwpDocument {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(sample);
    HwpDocument::from_bytes(&std::fs::read(path).expect("sample")).expect("parse")
}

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

/// 쪽의 (글줄·글 노드, 본문 아래끝).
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

/// 글줄이 본문 아래끝 안에 있다. 공차는 `body_overflow_baseline`과 같은 2px다.
fn assert_lines_inside_body(doc: &HwpDocument, pages: std::ops::Range<u32>) {
    for page in pages {
        let (nodes, body_bottom) = page_nodes(doc, page);
        for (kind, _, top, bottom) in &nodes {
            if kind == "TextLine" {
                assert!(
                    *bottom <= body_bottom + 2.0,
                    "{page}쪽 글줄 y {top:.1}–{bottom:.1}이 본문 아래끝 {body_bottom:.1} 밖"
                );
            }
        }
    }
}

fn page_of(doc: &HwpDocument, needle: &str) -> u32 {
    (0..doc.page_count())
        .find(|&page| {
            page_nodes(doc, page)
                .0
                .iter()
                .any(|(_, text, _, _)| text.contains(needle))
        })
        .unwrap_or_else(|| panic!("'{needle}' 글이 렌더 트리에 없다"))
}

#[test]
fn table_moved_to_a_new_page_opens_it_whole() {
    let doc = open("samples/integrity/fdi_2024_annual_edited.hwpx");
    assert_eq!(doc.page_count(), 9, "한컴은 9쪽");
    assert_eq!(page_of(&doc, "지역별 동향"), 0, "캡션은 1쪽 끝");
    assert_eq!(
        page_of(&doc, "국가별"),
        1,
        "표가 2쪽 위에서 통째로 놓이면 뒤 `국가별` 캡션도 2쪽"
    );
    assert_lines_inside_body(&doc, 0..2);
}

#[test]
fn stored_overflow_is_measured_from_the_page_origin() {
    let doc = open("samples/issue9419/kaf_appendix_2020_edited.hwpx");
    assert_eq!(doc.page_count(), 55, "한컴은 55쪽");
    assert_lines_inside_body(&doc, 0..3);
}
