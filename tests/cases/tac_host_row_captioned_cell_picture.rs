//! 관계형 회귀: 아래 캡션이 달린 글자처럼 취급 표의 칸에 그림을 넣어 표가 자라면, 그 표는 제자리에서
//! 아래로 자라고 같은 문단의 뒤 표는 자란 만큼 내려가며, HWP·HWPX 저장 뒤 다시 열어도 같다.
//! 주석 갱신: 2026-12-02 KST(+09:00).
//! 수정 전에는 캡션 달린 표의 저장 줄을 맞추지 않아 편집 직후 표가 3.7px 올라가고, 저장본을 다시 열면
//! 뒤 표가 옛 줄 자리로 돌아가 자란 표와 겹쳤다(`issue1470_authored_caption_numbering/tables-all.hwp`).
//! 한/글 12.30은 본문 표 칸에 그림을 넣어도 표 윗변과 뒤 본문 사이 간격을 그대로 둔다(칸 그림 한컴
//! 대조: pr8144 `title-body-edited.hwpx`, issue_6874 `seizure-list-hancom-2020.hwpx`). 쪽·픽셀 좌표는
//! 고정하지 않는다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

const SAMPLE: &str = "tests/fixtures/issue1470_authored_caption_numbering/tables-all.hwp";
const TOLERANCE: f64 = 0.5;

const PNG: [u8; 65] = [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60,
    0x82,
];

/// 쪽 1 본문 표의 (컨트롤, 윗변, 아랫변).
fn tables(doc: &DocumentCore) -> Vec<(usize, f64, f64)> {
    fn collect(node: &RenderNode, out: &mut Vec<(usize, f64, f64)>) {
        if let RenderNodeType::Table(table) = &node.node_type {
            if table.cell_context.is_none() && table.para_index == Some(0) {
                if let Some(control) = table.control_index {
                    out.push((control, node.bbox.y, node.bbox.y + node.bbox.height));
                }
            }
        }
        for child in &node.children {
            collect(child, out);
        }
    }
    let tree = doc.build_page_render_tree(0).expect("쪽 1 렌더 트리");
    let mut found = Vec::new();
    collect(&tree.root, &mut found);
    found.sort_by_key(|(control, _, _)| *control);
    found
}

fn find(found: &[(usize, f64, f64)], control: usize) -> (f64, f64) {
    found
        .iter()
        .find(|(owner, _, _)| *owner == control)
        .map(|(_, top, bottom)| (*top, *bottom))
        .unwrap_or_else(|| panic!("쪽 1에 컨트롤 {control}의 표가 없다: {found:?}"))
}

fn close(actual: f64, expected: f64, what: &str) {
    assert!(
        (actual - expected).abs() <= TOLERANCE,
        "{what}: {actual:.2} != {expected:.2}"
    );
}

#[test]
fn captioned_inline_table_grows_down_and_keeps_the_next_table_across_save() {
    let mut doc = DocumentCore::from_bytes(&std::fs::read(SAMPLE).expect("견본")).expect("열기");
    let before = tables(&doc);
    let (grown, next) = (3, 4);
    let gap = find(&before, next).0 - find(&before, grown).1;

    doc.insert_picture_in_cell_native(
        0,
        0,
        0,
        &[(grown, 0, 0)],
        &PNG,
        7200,
        7200,
        1,
        1,
        "png",
        "그림",
        None,
        None,
    )
    .expect("칸 안 그림 넣기");
    // 앱은 넣은 그림을 캐럿 자리로 옮긴다. 옮겨 표가 더 자라도 저장 줄을 다시 맞춘다.
    let path = format!("[{{\"controlIndex\":{grown},\"cellIndex\":0,\"cellParaIndex\":0}}]");
    let Control::Table(table) = &doc.document().sections[0].paragraphs[0].controls[grown] else {
        panic!("둘째 표");
    };
    let picture = table.cells[0].paragraphs[0]
        .controls
        .iter()
        .position(|control| matches!(control, Control::Picture(_)))
        .expect("칸 그림");
    doc.set_cell_picture_properties_by_path_native(0, 0, &path, picture, "{\"vertOffset\":1500}")
        .expect("칸 그림 옮기기");
    let edited = tables(&doc);
    close(
        find(&edited, grown).0,
        find(&before, grown).0,
        "넣은 뒤 표 윗변",
    );
    assert!(
        find(&edited, grown).1 > find(&before, grown).1 + 50.0,
        "칸 그림만큼 표가 자란다: {before:?} -> {edited:?}"
    );
    close(
        find(&edited, next).0 - find(&edited, grown).1,
        gap,
        "넣은 뒤 두 표 사이",
    );

    for (what, bytes) in [
        ("HWP", doc.export_hwp_native().expect("HWP 저장")),
        ("HWPX", doc.export_hwpx_native().expect("HWPX 저장")),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).expect("다시 열기");
        let saved = tables(&reopened);
        for control in [grown, next] {
            close(
                find(&saved, control).0,
                find(&edited, control).0,
                &format!("{what} 다시 열기 컨트롤 {control} 윗변"),
            );
        }
    }
}
