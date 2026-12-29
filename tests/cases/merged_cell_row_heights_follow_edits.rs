//! 세로로 합친 칸의 높이가 편집을 따라가고, 저장했다 다시 연 문서와 같은지 본다.

use rhwp::document_core::DocumentCore;
use rhwp::wasm_api::HwpDocument;

type At = (usize, usize);

fn table(rows: u16, cols: u16, inline: bool) -> (HwpDocument, At) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let made = doc
        .create_table_ex_native(0, 0, 0, rows, cols, inline, None, None)
        .unwrap();
    let made: serde_json::Value = serde_json::from_str(&made).unwrap();
    let index = |key: &str| made[key].as_u64().unwrap() as usize;
    (doc, (index("paraIdx"), index("controlIdx")))
}

/// 칸 번호 순서로 그린 칸 높이(px).
fn heights(core: &DocumentCore, at: At) -> Vec<f64> {
    let boxes = core
        .get_table_cell_bboxes_at_page_native(0, at.0, at.1, 0)
        .unwrap();
    let boxes: Vec<serde_json::Value> = serde_json::from_str(&boxes).unwrap();
    boxes.iter().map(|b| b["h"].as_f64().unwrap()).collect()
}

fn assert_same_when_reopened(doc: &HwpDocument, at: At, what: &str) {
    let live = heights(doc, at);
    for (name, bytes) in [
        ("HWP", doc.export_hwp_native().unwrap()),
        ("HWPX", doc.export_hwpx_native().unwrap()),
    ] {
        let reopened = heights(&DocumentCore::from_bytes(&bytes).unwrap(), at);
        assert!(
            live.iter().zip(&reopened).all(|(a, b)| (a - b).abs() < 0.5),
            "{what} {name}: 화면 {live:?}, 다시 연 문서 {reopened:?}"
        );
    }
}

#[test]
fn a_merged_cell_grows_with_every_line_typed_into_it() {
    for inline in [true, false] {
        let (mut doc, at) = table(3, 3, inline);
        doc.merge_table_cells_native(0, at.0, at.1, 0, 1, 1, 1)
            .unwrap();
        let empty = heights(&doc, at)[1];
        doc.insert_text_in_cell_native(0, at.0, at.1, 1, 0, 0, "가")
            .unwrap();
        let mut before = heights(&doc, at)[1];
        assert!((before - empty).abs() < 0.5, "한 줄은 합친 칸에 든다");
        for line in 1..6 {
            doc.split_paragraph_in_cell_native(0, at.0, at.1, 1, line - 1, 1, None)
                .unwrap();
            doc.insert_text_in_cell_native(0, at.0, at.1, 1, line, 0, "나")
                .unwrap();
            let after = heights(&doc, at)[1];
            // 10pt 160% 줄은 21.3px이다. 첫 Enter는 합친 두 줄의 빈자리를 먼저 쓴다.
            let grown = after - before;
            assert!(
                if line == 1 {
                    grown > 3.0
                } else {
                    (grown - 21.3).abs() < 0.5
                },
                "글자처럼 {inline}, {line}번째 Enter: {before} -> {after}"
            );
            before = after;
            assert_same_when_reopened(&doc, at, &format!("글자처럼 {inline}, {line}번째 Enter"));
        }
    }
}

#[test]
fn shrinking_a_row_of_only_merged_cells_leaves_the_other_rows_alone() {
    for inline in [false, true] {
        let (mut doc, at) = table(3, 2, inline);
        doc.merge_table_cells_native(0, at.0, at.1, 0, 1, 1, 1)
            .unwrap();
        doc.merge_table_cells_native(0, at.0, at.1, 1, 0, 2, 0)
            .unwrap();
        for (line, text) in ["1", "2", "3"].iter().enumerate() {
            if line > 0 {
                doc.split_paragraph_in_cell_native(0, at.0, at.1, 0, line - 1, 1, None)
                    .unwrap();
            }
            doc.insert_text_in_cell_native(0, at.0, at.1, 0, line, 0, text)
                .unwrap();
        }
        let start = heights(&doc, at);
        // 앱은 칸을 최소 높이로 줄였다가 끈 높이로 맞춘다.
        for (first, second) in [
            (6082, 2880),
            (200, 200),
            (5782, 2580),
            (200, 200),
            (5482, 2280),
        ] {
            doc.resize_table_cells(
                0,
                at.0 as u32,
                at.1 as u32,
                &format!(r#"[{{"cellIdx":1,"height":{first}}},{{"cellIdx":2,"height":{second}}}]"#),
            )
            .unwrap();
            let now = heights(&doc, at);
            let what = format!("글자처럼 {inline}, {first}/{second}");
            for cell in [0, 3] {
                assert!(
                    (now[cell] - start[cell]).abs() < 0.5,
                    "{what}: {start:?} -> {now:?}"
                );
            }
            if first > 200 {
                for (cell, height) in [(1, first), (2, second)] {
                    assert!(
                        (now[cell] - f64::from(height) / 75.0).abs() < 0.5,
                        "{what}: {now:?}"
                    );
                }
                // 최소 높이로 줄인 중간 단계는 보지 않는다. 편집한 화면만 병합 셀만 있는 행을 100HU(1.3px)로 연다(#10425).
                assert_same_when_reopened(&doc, at, &what);
            }
        }
    }
}
