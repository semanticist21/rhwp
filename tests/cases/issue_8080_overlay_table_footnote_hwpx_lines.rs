//! 관계형·고정형: 편집 화면·HWP·HWPX 다시 열기의 (쪽 수, host 줄 수)가 같다(관계형), host 는 한 줄이다(고정형).
//! 주석 갱신: 2026-12-11 KST.
//! 시각 측정: 미측정. 독립 기준은 원본(각주 없음)의 한컴 인쇄본
//! `pdf/issue8080/cell_nested_table_rows-webhwp-print.pdf`(1쪽)에서 이 문단이 한 줄이라는 것이다.
//! 각주를 넣은 저장본의 한컴 출력은 아직 받지 못했다.
//!
//! 저장 줄 없는 문단에 글앞 표와 각주가 함께 있을 때 HWPX 다시 열기의 줄 나눔 회귀 가드.
//!
//! `cell_nested_table_rows.hwp` 의 1번 문단은 공백 40자 남짓과 제목 글자, 글앞(비-TAC) 표 하나를
//! 가진 저장 줄 없는 문단이다. 글자 폭은 단 폭(약 718px)의 2/3 정도라 한 줄이다.
//! 이 문단에 각주를 넣으면 편집 화면과 HWP 다시 열기는 한 줄인데, HWPX 저장은 rhwp 가 만든
//! 합성 줄을 쓰지 않으므로(#5847) 다시 열 때 줄을 새로 짓는다. 이때 각주 때문에 실제 폭
//! 프레임이 문단을 받지 않아 45자 합성 줄바꿈이 남고 두 줄이 되어, 아래 글앞 표가 한 줄만큼
//! 밀려 종이 밖으로 넘치고 빈 2쪽이 생겼다.
//!
//! 각주 본문은 단 아래 각주 영역에 놓이고 참조 번호만 줄 폭을 쓰므로, 각주가 있어도 글앞 표
//! host 의 줄은 실제 폭 프레임이 짓는다.

#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

const SAMPLE: &str = "samples/issue8080/cell_nested_table_rows.hwp";
/// 글앞 표와 제목 글자를 가진 저장 줄 없는 문단.
const HOST_PARA: usize = 1;

fn host_lines(node: &RenderNode, out: &mut usize) {
    if matches!(node.node_type, RenderNodeType::Column(_)) {
        *out += node
            .children
            .iter()
            .filter(|child| {
                matches!(&child.node_type, RenderNodeType::TextLine(line)
                    if line.para_index == Some(HOST_PARA))
            })
            .count();
        return;
    }
    for child in &node.children {
        host_lines(child, out);
    }
}

/// (쪽 수, 1쪽의 host 문단 줄 수)
fn summary(doc: &DocumentCore) -> (u32, usize) {
    let tree = doc.build_page_render_tree(0).expect("1쪽 렌더 트리");
    let mut lines = 0;
    host_lines(&tree.root, &mut lines);
    (doc.page_count(), lines)
}

#[test]
fn footnote_in_overlay_table_host_keeps_one_line_after_hwpx_reopen() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(SAMPLE);
    let bytes = std::fs::read(path).expect("재현물 읽기");
    let len = DocumentCore::from_bytes(&bytes)
        .unwrap()
        .document()
        .sections[0]
        .paragraphs[HOST_PARA]
        .text
        .chars()
        .count();
    // 각주를 문단 앞·가운데·끝에 넣어도 같아야 한다.
    for offset in [1, 5, len] {
        let mut doc = DocumentCore::from_bytes(&bytes).expect("문서 로드");
        doc.insert_footnote_native(0, HOST_PARA, offset).unwrap();
        check(&doc, &format!("각주 위치 {offset}"));
    }
}

fn check(screen: &DocumentCore, label: &str) {
    let expected = summary(screen);
    assert_eq!(expected.1, 1, "{label}: 편집 화면의 host 문단은 한 줄");
    let hwp = DocumentCore::from_bytes(&screen.export_hwp_native().unwrap()).unwrap();
    assert_eq!(summary(&hwp), expected, "{label}: HWP 다시 열기");
    let hwpx = DocumentCore::from_bytes(&screen.export_hwpx_native().unwrap()).unwrap();
    assert_eq!(summary(&hwpx), expected, "{label}: HWPX 다시 열기");
}
