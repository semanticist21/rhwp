//! 관계형: 표 붙이기 앞뒤의 문서를 비교한다. 앞 표와 같은 문단에서 표 뒤에 글이나
//! 컨트롤이 있으면 붙이기를 거부하고 문서를 그대로 둔다.
//! 주석 갱신: 2026-12-06 (KST). 렌더러·조판 코드는 바꾸지 않아 시각 측정은 없다.
//!
//! #9933: 앞 표와 같은 문단에서 표 뒤에 글이나 컨트롤이 있으면 표 붙이기를 거부한다.
//!
//! `merge_table_with_next_native`는 두 표 사이에 빈 문단만 허용하고, 뒤 표 문단에 표 밖
//! 내용이 있으면 거부한다. 그런데 사이 내용은 앞 표 다음 문단부터만 봤다. 앞 표가 글자처럼
//! 놓인 문단에서 표 뒤의 글과 컨트롤을 지나쳐 두 표를 붙였다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use serde_json::Value;

/// 0번 문단에 `text`를 쓰고 글자 `at` 자리에 글자처럼 취급하는 2×2 표를, 다음 문단에
/// 2×2 표를 둔다. 앞 표의 (문단, 컨트롤) 좌표를 돌려준다.
fn two_tables(text: &str, at: usize) -> (DocumentCore, usize, usize) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, text).unwrap();
    core.split_paragraph_native(0, 0, text.chars().count(), None)
        .unwrap();
    core.create_table_native(0, 1, 0, 2, 2).unwrap();
    let created = core
        .create_table_ex_native(0, 0, at, 2, 2, true, None, None)
        .unwrap();
    let created: Value = serde_json::from_str(&created).unwrap();
    let index = |key: &str| created[key].as_u64().unwrap() as usize;
    (core, index("paraIdx"), index("controlIdx"))
}

/// 문단마다 (글, 그 문단 표들의 행 수)
fn snapshot(core: &DocumentCore) -> Vec<(String, Vec<u16>)> {
    core.document().sections[0]
        .paragraphs
        .iter()
        .map(|p| {
            let rows = p
                .controls
                .iter()
                .filter_map(|c| match c {
                    Control::Table(t) => Some(t.row_count),
                    _ => None,
                })
                .collect();
            (p.text.clone(), rows)
        })
        .collect()
}

#[test]
fn text_after_the_front_table_rejects_the_merge() {
    let (mut core, para, ctrl) = two_tables("가나다라", 2);
    let before = snapshot(&core);
    let result = core.merge_table_with_next_native(0, para, ctrl);
    assert!(result.is_err(), "앞 표 뒤에 \"다라\"가 있다: {result:?}");
    assert_eq!(snapshot(&core), before, "거부하면 문서는 그대로다");
}

#[test]
fn text_only_before_the_front_table_still_merges() {
    let (mut core, para, ctrl) = two_tables("가나", 2);
    core.merge_table_with_next_native(0, para, ctrl).unwrap();
    let tables: Vec<_> = snapshot(&core)
        .into_iter()
        .filter(|(_, rows)| !rows.is_empty())
        .collect();
    assert_eq!(tables, [("가나".to_string(), vec![4])]);
}

#[test]
fn a_control_after_the_front_table_rejects_the_merge() {
    let (mut core, para, _) = two_tables("가나", 2);
    core.create_table_ex_native(0, para, 2, 2, 2, true, None, None)
        .unwrap();
    let host = &core.document().sections[0].paragraphs[para];
    let ctrl = host
        .controls
        .iter()
        .position(|c| matches!(c, Control::Table(_)))
        .expect("앞 표");
    let at = host.control_text_positions()[ctrl];
    assert!(
        host.text.chars().skip(at).all(char::is_whitespace),
        "앞 표 뒤에 글은 없다"
    );
    assert!(
        host.controls.len() > ctrl + 1,
        "앞 표 뒤에 표가 하나 더 있다"
    );
    let before = snapshot(&core);
    let result = core.merge_table_with_next_native(0, para, ctrl);
    assert!(result.is_err(), "앞 표 뒤에 표가 있다: {result:?}");
    assert_eq!(snapshot(&core), before, "거부하면 문서는 그대로다");
}

/// HWP3 문서의 글자처럼 취급한 표는 제 개체 표식(U+FFFC)을 글에 남긴다. 그 표식은 표 뒤 내용이
/// 아니므로, 표 뒤에 다른 글이 없으면 다음 표에 붙일 수 있어야 한다(종전에는 늘 거절했다).
#[test]
fn hwp3_front_table_marker_is_not_content_after_the_table() {
    let mut checked = 0;
    for sample in [
        "samples/hwp3-sample.hwp",
        "samples/hwp3-sample10.hwp",
        "samples/hwp3-sample11.hwp",
        "samples/hwp3-sample13.hwp",
        "samples/hwp3-sample14.hwp",
        "samples/hwp3-sample16.hwp",
        "samples/hwp3-sample19.hwp",
        "samples/hwp3-empty-cell.hwp",
    ] {
        let bytes = std::fs::read(sample).expect("HWP3 샘플");
        let core = DocumentCore::from_bytes(&bytes).expect("열기");
        let paragraphs = &core.document().sections[0].paragraphs;
        for (pi, host) in paragraphs.iter().enumerate() {
            let positions = host.control_text_positions();
            let chars: Vec<char> = host.text.chars().collect();
            let Some(ci) = host
                .controls
                .iter()
                .position(|c| matches!(c, Control::Table(_)) && c.is_treat_as_char_object())
            else {
                continue;
            };
            let at = positions[ci];
            let only_marker_after = chars.get(at) == Some(&'\u{FFFC}')
                && chars[at + 1..].iter().all(|c| c.is_whitespace())
                && ci + 1 == host.controls.len();
            let next_is_table = paragraphs.get(pi + 1).is_some_and(|next| {
                next.text
                    .chars()
                    .all(|c| c.is_whitespace() || c == '\u{FFFC}')
                    && next.controls.iter().any(|c| matches!(c, Control::Table(_)))
            });
            if !only_marker_after || !next_is_table {
                continue;
            }
            checked += 1;
            let mut edited = DocumentCore::from_bytes(&bytes).expect("열기");
            if let Err(error) = edited.merge_table_with_next_native(0, pi, ci) {
                assert!(
                    !error.to_string().contains("표 사이의 글자나 개체"),
                    "{sample} 문단 {pi}: 표식만 남은 앞 표를 사이 내용으로 거절했다: {error}"
                );
            }
        }
    }
    assert!(
        checked > 0,
        "HWP3 샘플에 표식만 남은 글자처럼 취급한 앞 표가 있어야 한다"
    );
}
