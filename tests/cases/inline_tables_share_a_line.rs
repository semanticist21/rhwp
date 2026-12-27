//! 한 줄에 나란히 놓인 글자처럼 취급 표가 입력으로 자라거나 옆에 그림이 있어도 다음 줄의 표와 겹치지 않고,
//! 화면과 저장본의 쪽과 자리가 같은지 본다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use serde_json::Value;

const PNG: &[u8] = include_bytes!("../../assets/logo/logo-16.png");

/// 1행과 2행 표가 첫 줄에, 4행 표가 둘째 줄에 놓인 문단. 그 위에 빈 문단이 `above`개 있고, `picture`면
/// 바로 위 문단에 붙인 어울림 그림이 표 오른쪽에 놓인다.
fn tables(above: usize, picture: bool) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "뒤 문단").unwrap();
    core.split_paragraph_native(0, 0, 0, None).unwrap();
    for rows in [1, 2, 4] {
        core.create_table_ex_native(0, 0, 0, rows, 2, true, Some(&[9000, 9000]), None)
            .unwrap();
    }
    for _ in 0..above {
        core.split_paragraph_native(0, 0, 0, None).unwrap();
    }
    if picture {
        let made = core
            .insert_picture_native(
                0,
                above - 1,
                0,
                &[],
                PNG,
                5000,
                20000,
                16,
                16,
                "png",
                "",
                None,
                None,
            )
            .unwrap();
        let made: Value = serde_json::from_str(&made).unwrap();
        core.set_picture_properties_native(
            0,
            above - 1,
            made["controlIdx"].as_u64().unwrap() as usize,
            r#"{"treatAsChar":false,"textWrap":"Square","vertRelTo":"Para","horzRelTo":"Column","horzAlign":"Right","horzOffset":0,"vertOffset":0}"#,
        )
        .unwrap();
    }
    DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap()
}

/// 표 문단에서 `nth`번째 표의 자리.
fn table_at(core: &DocumentCore, nth: usize) -> (usize, usize) {
    let paragraphs = core.document().sections[0].paragraphs.iter().enumerate();
    paragraphs
        .flat_map(|(para, host)| {
            (host.controls.iter().enumerate())
                .filter(|(_, control)| matches!(control, Control::Table(_)))
                .map(move |(control, _)| (para, control))
        })
        .nth(nth)
        .unwrap()
}

/// 쪽마다 그린 표의 상자(왼쪽, 위, 오른쪽, 아래).
fn boxes(core: &DocumentCore) -> Vec<Vec<[f64; 4]>> {
    (0..core.page_count())
        .map(|page| {
            let layout = core.get_page_control_layout_native(page).unwrap();
            let layout: Value = serde_json::from_str(&layout).unwrap();
            (layout["controls"].as_array().unwrap().iter())
                .filter(|control| control["type"] == "table")
                .map(|control| {
                    let [x, y, w, h] =
                        ["x", "y", "w", "h"].map(|key| control[key].as_f64().unwrap());
                    [x, y, x + w, y + h]
                })
                .collect()
        })
        .collect()
}

/// 표가 겹치지 않고 화면과 저장본에서 같은 자리에 놓인다. 쪽 수를 돌려준다.
fn check(core: &DocumentCore, case: &str) -> usize {
    let live = boxes(core);
    for (format, bytes) in [
        ("화면", None),
        ("HWP", Some(core.export_hwp_native().unwrap())),
        ("HWPX", Some(core.export_hwpx_native().unwrap())),
    ] {
        let drawn = bytes.map_or_else(
            || live.clone(),
            |bytes| boxes(&DocumentCore::from_bytes(&bytes).unwrap()),
        );
        for page in &drawn {
            for (index, a) in page.iter().enumerate() {
                for b in &page[index + 1..] {
                    assert!(
                        a[2].min(b[2]) - a[0].max(b[0]) < 1.0
                            || a[3].min(b[3]) - a[1].max(b[1]) < 1.0,
                        "{case} {format}: 표가 겹친다 {page:?}"
                    );
                }
            }
        }
        let rounded = |pages: &[Vec<[f64; 4]>]| -> Vec<Vec<[i64; 4]>> {
            (pages.iter())
                .map(|page| {
                    page.iter()
                        .map(|table| table.map(|v| v.round() as i64))
                        .collect()
                })
                .collect()
        };
        assert_eq!(
            rounded(&drawn),
            rounded(&live),
            "{case} {format}: 화면과 다르다"
        );
    }
    live.len()
}

fn enter(core: &mut DocumentCore, nth: usize, times: usize) {
    let (para, control) = table_at(core, nth);
    for _ in 0..times {
        core.split_paragraph_in_cell_native(0, para, control, 0, 0, 0, None)
            .unwrap();
    }
}

#[test]
fn a_table_grown_past_its_line_does_not_cover_the_next_line() {
    // 표가 입력으로 자라도 줄 높이와 표 높이는 저장 때의 값으로 남는다.
    for times in [1, 5, 8] {
        let mut core = tables(0, false);
        enter(&mut core, 0, times);
        check(&core, &format!("Enter ×{times}"));
    }
    let mut core = tables(0, false);
    let (para, control) = table_at(&core, 0);
    core.insert_text_in_cell_native(0, para, control, 0, 0, 0, "큰 글자")
        .unwrap();
    core.apply_char_format_in_cell_native(0, para, control, 0, 0, 0, 4, r#"{"fontSize":6000}"#)
        .unwrap();
    check(&core, "큰 글자");
}

#[test]
fn a_picture_beside_the_tables_adds_no_page() {
    // 그림을 비켜 놓는 표와 줄을 함께 쓰는 표의 계산이 섞이면 쪽이 늘었다.
    let mut core = tables(21, true);
    let (para, control) = table_at(&core, 1);
    for _ in 0..8 {
        core.insert_table_row_native(0, para, control, 0, true)
            .unwrap();
    }
    assert_eq!(check(&core, "그림 옆 8행"), 1);
}
