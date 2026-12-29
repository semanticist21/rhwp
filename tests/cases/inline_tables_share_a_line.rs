//! 한 줄에 나란히 놓인 글자처럼 취급 표가 입력으로 자라거나 옆에 그림이 있어도 다음 줄의 표와 겹치지 않고,
//! 화면과 저장본의 쪽과 자리가 같은지 본다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use serde_json::Value;

const PNG: &[u8] = include_bytes!("../../assets/logo/logo-16.png");

/// `para` 문단에 붙어 단의 `side`쪽에 놓이는 어울림 그림을 넣는다.
fn add_picture(core: &mut DocumentCore, para: usize, side: &str, height: u32) {
    let made = core
        .insert_picture_native(
            0,
            para,
            0,
            &[],
            PNG,
            5000,
            height,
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
        para,
        made["controlIdx"].as_u64().unwrap() as usize,
        &format!(
            r#"{{"treatAsChar":false,"textWrap":"Square","vertRelTo":"Para","horzRelTo":"Column","horzAlign":"{side}","horzOffset":0,"vertOffset":0}}"#
        ),
    )
    .unwrap();
}

/// 1행과 2행 표가 첫 줄에, 4행 표가 둘째 줄에 놓인 문단. 그 위에 빈 문단이 `above`개 있고, `picture`면
/// 첫 문단에 붙인 어울림 그림이 그 문단들 오른쪽에 놓인다.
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
        add_picture(&mut core, 0, "Right", 20000);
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
fn a_picture_above_the_tables_adds_no_page() {
    // 그림을 비켜 놓는 표와 줄을 함께 쓰는 표의 계산이 섞이면 쪽이 늘었다.
    let mut core = tables(21, true);
    let (para, control) = table_at(&core, 1);
    for _ in 0..8 {
        core.insert_table_row_native(0, para, control, 0, true)
            .unwrap();
    }
    assert_eq!(check(&core, "그림 아래 8행"), 1);
}

/// 표를 `rows`대로 나란히 넣은 문단이 `count`개 이어지고, `shape`면 그 위에 어울림 사각형을 붙인 빈
/// 문단이 있는 문서.
fn stacked(rows: &[u16], count: usize, shape: bool) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "뒤 문단").unwrap();
    for _ in 0..count {
        core.split_paragraph_native(0, 0, 0, None).unwrap();
        for &rows in rows {
            core.create_table_ex_native(0, 0, 0, rows, 2, true, Some(&[8000, 8000]), None)
                .unwrap();
        }
    }
    core.split_paragraph_native(0, 0, 0, None).unwrap();
    if shape {
        core.create_shape_control_native(
            0,
            0,
            0,
            9000,
            6000,
            0,
            0,
            false,
            "Square",
            "rectangle",
            false,
            false,
            &[],
        )
        .unwrap();
    }
    DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap()
}

#[test]
fn a_grown_table_pushes_the_tables_of_the_next_paragraph() {
    let text = "긴 글을 칸에 넣는다. ".repeat(12);
    for rows in [&[4, 2, 1][..], &[1, 2, 4], &[2, 4]] {
        for nth in 0..rows.len() * 2 {
            let mut core = stacked(rows, 2, false);
            let (para, control) = table_at(&core, nth);
            core.insert_text_in_cell_native(0, para, control, 0, 0, 0, &text)
                .unwrap();
            let case = format!("{rows:?} {nth}번째 표");
            check(&core, &case);
            // 뒤 문단의 표는 모두 앞 문단의 표 아래에서 시작한다.
            let page = &boxes(&core)[0];
            let (first, second) = page.split_at(rows.len());
            let bottom = first.iter().map(|table| table[3]).fold(0.0, f64::max);
            assert!(
                second.iter().all(|table| table[1] > bottom),
                "{case}: {page:?}"
            );
        }
    }
}

#[test]
fn a_shape_paragraph_after_split_tables_does_not_open_an_empty_page() {
    let mut core = stacked(&[20, 5, 20, 5], 2, false);
    core.split_paragraph_native(0, 2, 0, None).unwrap();
    core.create_shape_control_native(
        0,
        2,
        0,
        9000,
        6000,
        0,
        0,
        false,
        "Square",
        "rectangle",
        false,
        false,
        &[],
    )
    .unwrap();
    let mut core = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    let text = "긴 글을 칸에 넣는다. ".repeat(12);
    let (para, control) = table_at(&core, 0);
    core.insert_text_in_cell_native(0, para, control, 0, 0, 0, &text)
        .unwrap();
    check(&core, "사각형 앞의 표");
    let pages = boxes(&core);
    assert_eq!(
        pages.iter().map(Vec::len).collect::<Vec<_>>(),
        [2, 2, 4],
        "{pages:?}"
    );
}

#[test]
fn tables_below_an_empty_paragraph_with_a_shape_keep_their_place() {
    // 어울림 개체만 든 빈 문단의 줄도 자리를 차지한다. 개체가 없는 빈 문단 아래와 같은 자리다.
    let with_shape = stacked(&[4, 2, 1], 2, true);
    check(&with_shape, "사각형 아래");
    assert_eq!(
        boxes(&with_shape),
        boxes(&stacked(&[4, 2, 1], 2, false)),
        "사각형을 붙이면 표가 옮겨 간다"
    );
}

#[test]
fn tables_beside_a_picture_follow_their_lines() {
    // 그림 옆 줄에서 시작한 표가 자라 쪽을 넘어도 뒤 문단의 표를 덮지 않고, 저장본과 같은 자리에 놓인다.
    // 다음 쪽으로 간 표는 그림이 비운 자리까지 쓴다.
    let text = "긴 글을 칸에 넣는다. ".repeat(15);
    for side in ["Right", "Left"] {
        for rows in [&[4, 2, 1][..], &[1, 2, 4]] {
            for nth in 0..rows.len() {
                let mut core = stacked(rows, 2, false);
                for _ in 0..14 {
                    core.split_paragraph_native(0, 0, 0, None).unwrap();
                }
                add_picture(&mut core, 14, side, 9000);
                let mut core =
                    DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
                let (para, control) = table_at(&core, nth);
                core.insert_text_in_cell_native(0, para, control, 0, 0, 0, &text)
                    .unwrap();
                check(&core, &format!("그림 {side} {rows:?} {nth}번째 표"));
            }
        }
    }
}

#[test]
fn a_line_pushed_past_the_page_end_moves_to_the_next_page() {
    // 표가 자라 쪽 아래로 밀린 글 줄은 다음 쪽 맨 앞 표가 저장된 쪽 경계를 갖고 있어도 이 쪽에 남지 않는다.
    let mut core = stacked(&[20, 5, 20, 5], 2, false);
    core.split_paragraph_native(0, 2, 0, None).unwrap();
    core.insert_text_native(0, 2, 0, "본문 글").unwrap();
    let mut core = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    let (para, control) = table_at(&core, 0);
    for _ in 0..8 {
        core.insert_table_row_native(0, para, control, 0, true)
            .unwrap();
    }
    check(&core, "글 줄 앞의 표");
    let layout: Value =
        serde_json::from_str(&core.get_page_text_layout_native(0).unwrap()).unwrap();
    assert!(
        !layout["runs"]
            .as_array()
            .unwrap()
            .iter()
            .any(|run| run["text"].as_str().unwrap().contains("본문 글")),
        "{layout}"
    );
}

#[test]
fn tables_moved_to_the_next_page_are_followed_by_the_text_after_them() {
    // 표가 자라 뒤 문단의 표가 다음 쪽으로 가면, 그 쪽 맨 앞에 저장됐던 글도 표 뒤에 이어 놓인다.
    for (rows, above) in [(&[1, 2, 4][..], 27), (&[4], 32)] {
        let mut core = stacked(rows, 2, false);
        for _ in 0..above {
            core.split_paragraph_native(0, 0, 0, None).unwrap();
        }
        let mut core = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
        assert!(boxes(&core)[1].is_empty(), "{rows:?}: 글만 다음 쪽에 있다");
        enter(&mut core, 0, 8);
        assert_eq!(check(&core, &format!("쪽 아래의 표 {rows:?}")), 2);
    }
}

/// 한컴 2024(13.0.0.4132)가 저장한 문서. 아래 기대값은 그 한컴에서 같은 편집을 하고 저장한 줄에서 왔다.
fn hancom(name: &str) -> DocumentCore {
    let path = format!(
        "{}/samples/inline-tables-hancom/{name}.hwpx",
        env!("CARGO_MANIFEST_DIR")
    );
    DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap()
}

/// `text`를 그린 쪽(0부터).
fn page_of(core: &DocumentCore, text: &str) -> usize {
    (0..core.page_count())
        .position(|page| {
            let layout = core.get_page_text_layout_native(page).unwrap();
            let layout: Value = serde_json::from_str(&layout).unwrap();
            (layout["runs"].as_array().unwrap().iter()).any(|run| run["text"] == text)
        })
        .unwrap()
}

#[test]
fn a_line_taller_than_the_page_takes_its_own_page() {
    // 줄은 나뉘지 않는다. 옆의 작은 표는 줄 높이의 85% 기준선에 맞춰 용지 아래로 내려간다.
    for (name, nth) in [("two", 0), ("two", 1), ("three", 1), ("three", 2)] {
        let mut core = hancom(name);
        enter(&mut core, nth, 60);
        let case = format!("{name} {nth}번째 표");
        assert_eq!(check(&core, &case), 3, "{case}");
        assert_eq!((page_of(&core, "TOP"), page_of(&core, "AFTER")), (0, 2));
        let (body, margin) = (9921.0, 141.0);
        for (index, table) in boxes(&core)[1].iter().enumerate() {
            let outer = if index == nth { 98846.0 } else { 2846.0 };
            let top = (body + (98846.0 - outer) * 0.85 + margin) / 75.0;
            assert!((table[1] - top).abs() < 1.5, "{case}: {table:?} {top}");
        }
    }
}

#[test]
fn a_control_in_the_text_does_not_keep_it_on_its_saved_page() {
    // 앞의 표가 자라 밀린 글은 각주나 책갈피가 들어 있어도 자리가 남은 쪽에 놓인다.
    for name in ["footnote", "bookmark"] {
        for (times, page) in [(3, 0), (7, 0), (8, 0), (9, 1)] {
            let mut core = hancom(name);
            enter(&mut core, 0, times);
            let case = format!("{name} Enter ×{times}");
            let pages = check(&core, &case);
            assert_eq!(page_of(&core, "NOTE"), page, "{case}");
            assert!(pages <= 2, "{case}: {pages}쪽");
        }
    }
}

#[test]
fn a_long_run_of_table_paragraphs_keeps_its_pages() {
    // 저장된 쪽 시작이 이어 붙어도 표가 정한 줄 높이를 글 한 줄로 재지 않는다.
    let counts = |core: &DocumentCore| -> Vec<usize> {
        boxes(core).iter().map(|page| page.len() / 3).collect()
    };
    let mut core = hancom("fifty");
    let (para, control) = table_at(&core, 1);
    core.insert_text_in_cell_native(0, para, control, 0, 0, 2, "abc")
        .unwrap();
    check(&core, "abc");
    assert_eq!(counts(&core), [30, 20]);
    let mut core = hancom("fifty");
    enter(&mut core, 1, 8);
    check(&core, "Enter ×8");
    assert_eq!(counts(&core), [24, 26]);
}

#[test]
fn a_line_that_no_longer_fits_moves_as_a_whole() {
    let mut core = hancom("page-end");
    assert_eq!(check(&core, "그대로"), 1);
    enter(&mut core, 0, 8);
    assert_eq!(check(&core, "Enter ×8"), 2);
    let pages = boxes(&core);
    assert_eq!((pages[0].len(), pages[1].len()), (0, 3), "{pages:?}");
}

#[test]
fn a_paragraph_without_saved_lines_does_not_hold_the_tables_below_it() {
    // 저장 줄이 없는 문단이 자라거나 옛 쪽 시작 바로 앞에 있어도 뒤 표는 밀린 만큼 다음 쪽으로 간다.
    for unlined in [0, 29] {
        let mut document = hancom("fifty").document().clone();
        let host = document.sections[0]
            .paragraphs
            .iter()
            .position(|para| para.controls.iter().any(|c| matches!(c, Control::Table(_))))
            .unwrap();
        document.sections[0].paragraphs[host + unlined]
            .line_segs
            .clear();
        let bytes = rhwp::serializer::hwpx::serialize_hwpx(&document).unwrap();
        let mut core = DocumentCore::from_bytes(&bytes).unwrap();
        enter(&mut core, 1, 8);
        let case = format!("{unlined}번째 문단 Enter ×8");
        assert_eq!(check(&core, &case), 2, "{case}");
        let first = boxes(&core)[0].len();
        assert_eq!(first, 24 * 3, "{case}");
    }
}

#[test]
fn text_after_moved_tables_keeps_its_place_with_space_above_paragraphs() {
    // 문단 위 간격이 있으면 다음 쪽으로 간 표 뒤의 둘째 문단이 화면에서만 한 줄간격(8px) 아래에 놓였다.
    let mut core = stacked(&[4, 9], 2, false);
    let last = core.document().sections[0].paragraphs.len() - 1;
    core.split_paragraph_native(0, last, 2, None).unwrap();
    for para in 0..=last + 1 {
        core.apply_para_format_native(0, para, r#"{"spacingBefore":300}"#)
            .unwrap();
    }
    let mut core = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    enter(&mut core, 0, 29);
    assert_eq!(check(&core, "위 간격"), 2);
    let texts = |core: &DocumentCore| -> Vec<f64> {
        let layout = core.get_page_text_layout_native(1).unwrap();
        let layout: Value = serde_json::from_str(&layout).unwrap();
        (layout["runs"].as_array().unwrap().iter())
            .filter(|run| ["뒤 ", "문단"].contains(&run["text"].as_str().unwrap()))
            .map(|run| run["y"].as_f64().unwrap())
            .collect()
    };
    let saved = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    let (live, saved) = (texts(&core), texts(&saved));
    assert_eq!((live.len(), saved.len()), (2, 2), "{live:?} {saved:?}");
    assert!(
        live.iter().zip(&saved).all(|(a, b)| (a - b).abs() < 1.0),
        "{live:?} {saved:?}"
    );
}

#[test]
fn a_table_paragraph_pushed_just_past_the_page_joins_the_tables_above_it() {
    // 행을 넣어 앞 문단의 끝 표가 둘째 쪽으로 가면, 옮긴 자리가 쪽 끝을 조금 넘은 다음 문단도 그 쪽에 이어진다.
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "뒤 문단").unwrap();
    for _ in 0..2 {
        core.split_paragraph_native(0, 0, 0, None).unwrap();
        for rows in [4, 2, 1] {
            core.create_table_ex_native(0, 0, 0, rows, 2, true, Some(&[8000, 8000]), None)
                .unwrap();
        }
    }
    for _ in 0..4 {
        core.split_paragraph_native(0, 0, 0, None).unwrap();
    }
    add_picture(&mut core, 0, "Right", 9000);
    for _ in 0..26 {
        core.split_paragraph_native(0, 0, 0, None).unwrap();
    }
    let mut core = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    let (para, control) = table_at(&core, 0);
    for _ in 0..8 {
        core.insert_table_row_native(0, para, control, 0, true)
            .unwrap();
    }
    check(&core, "행 ×8");
    let pages: Vec<usize> = boxes(&core).iter().map(Vec::len).collect();
    assert_eq!(pages, [2, 4, 0]);
}
