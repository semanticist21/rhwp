//! 관계형. 글 앞으로 띄운 선을 넣고 지워도 본문 줄 배치가 그대로다. 기준: 한/글 12.30은 글 앞으로·글 뒤로
//! 띄운 개체를 넣고 지울 때 본문을 다시 짜지 않고, 자리 차지 개체는 그 높이를 글줄 높이로 쓰지 않는다.
//! 같은 문단에 자리 차지 도형이 있어도, 빈 문단에 표가 있어도 넣기·지우기·HWP·HWPX 다시 열기 모두 같다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use serde_json::Value;

/// 본문 글줄의 (문단, 글, x, y, 높이).
fn layout(core: &DocumentCore) -> Vec<(u64, String, i64, i64, i64)> {
    (0..core.page_count())
        .flat_map(|page| {
            let json: Value =
                serde_json::from_str(&core.get_page_text_layout_native(page).unwrap()).unwrap();
            json["runs"]
                .as_array()
                .unwrap()
                .iter()
                .map(|run| {
                    let px = |key: &str| (run[key].as_f64().unwrap() * 10.0).round() as i64;
                    (
                        run["paraIdx"].as_u64().unwrap(),
                        run["text"].as_str().unwrap().to_owned(),
                        px("x"),
                        px("y"),
                        px("h"),
                    )
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

fn shape(
    core: &mut DocumentCore,
    offset: usize,
    kind: &str,
    wrap: &str,
    size: (u32, u32),
) -> usize {
    let json = core
        .create_shape_control_native(
            0,
            0,
            offset,
            size.0,
            size.1,
            15000,
            15000,
            false,
            wrap,
            kind,
            false,
            false,
            &[],
        )
        .unwrap();
    let v: Value = serde_json::from_str(&json).unwrap();
    v["controlIdx"].as_u64().unwrap() as usize
}

fn reopen(core: &DocumentCore, hwpx: bool) -> DocumentCore {
    let bytes = if hwpx {
        core.export_hwpx_native().unwrap()
    } else {
        core.export_hwp_native().unwrap()
    };
    DocumentCore::from_bytes(&bytes).unwrap()
}

/// 선을 넣고 지우는 동안 본문 줄이 움직이지 않고, 저장해 다시 열어도 같은 배치다.
fn assert_line_keeps_layout(source: DocumentCore, offset: usize) {
    for mut core in [reopen(&source, false), reopen(&source, true)] {
        let before = layout(&core);
        assert!(!before.is_empty());
        let line = shape(&mut core, offset, "line", "InFrontOfText", (6000, 3000));
        assert_eq!(
            layout(&core),
            before,
            "글 앞으로 선을 넣어도 본문은 그대로다"
        );
        for hwpx in [false, true] {
            assert_eq!(layout(&reopen(&core, hwpx)), before, "넣은 뒤 다시 열기");
        }
        core.delete_shape_control_native(0, 0, line).unwrap();
        assert_eq!(layout(&core), before, "선을 지워도 본문은 그대로다");
        for hwpx in [false, true] {
            assert_eq!(layout(&reopen(&core, hwpx)), before, "지운 뒤 다시 열기");
        }
    }
}

fn text_source() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, &"※◆★ 기호와 글자 ".repeat(8))
        .unwrap();
    core.insert_paragraph_native(0, 1).unwrap();
    core.insert_text_native(0, 1, 0, "둘째 문단").unwrap();
    core
}

#[test]
fn floating_line_beside_any_neighbor_keeps_body_layout() {
    for wrap in ["InFrontOfText", "BehindText", "Square", "TopAndBottom"] {
        let mut core = text_source();
        shape(&mut core, 3, "rectangle", wrap, (6000, 9000));
        assert_line_keeps_layout(core, 10);
    }
    let mut core = text_source();
    core.create_shape_control_native(
        0,
        0,
        3,
        6000,
        9000,
        0,
        0,
        true,
        "Square",
        "rectangle",
        false,
        false,
        &[],
    )
    .unwrap();
    assert_line_keeps_layout(core, 10);
}

/// 표만 든 빈 문단에 글 앞 선을 넣으면 그 문단이 표 아래에 자기 빈 줄을 갖는다(#8080, 한/글 인쇄).
/// 다음 문단은 정확히 한 줄 내려가고, 다시 열어도 같으며, 선을 지우면 원래 자리로 돌아온다.
#[test]
fn floating_line_in_empty_table_host_adds_host_line_and_delete_restores() {
    let mut source = DocumentCore::new_empty();
    source.create_blank_document_native().unwrap();
    source.create_table_native(0, 0, 0, 1, 1).unwrap();
    source.insert_text_native(0, 1, 0, "다음 문단").unwrap();
    for mut core in [reopen(&source, false), reopen(&source, true)] {
        let before = layout(&core);
        let line = shape(&mut core, 0, "line", "InFrontOfText", (6000, 3000));
        let inserted = layout(&core);
        let next = |rows: &[(u64, String, i64, i64, i64)]| {
            rows.iter().find(|row| row.0 == 1).unwrap().clone()
        };
        let (old, new) = (next(&before), next(&inserted));
        // 10pt 160% 한 줄 = 21.3px
        assert_eq!(new.3 - old.3, 213, "다음 문단은 한 줄 내려간다");
        assert_eq!((new.2, new.4), (old.2, old.4));
        assert_eq!(
            inserted.iter().filter(|row| row.0 == 0).collect::<Vec<_>>(),
            before.iter().filter(|row| row.0 == 0).collect::<Vec<_>>(),
            "표와 표 문단 줄은 그대로다"
        );
        for hwpx in [false, true] {
            assert_eq!(layout(&reopen(&core, hwpx)), inserted, "넣은 뒤 다시 열기");
        }
        core.delete_shape_control_native(0, 0, line).unwrap();
        assert_eq!(layout(&core), before, "선을 지우면 원래 배치다");
        for hwpx in [false, true] {
            assert_eq!(layout(&reopen(&core, hwpx)), before, "지운 뒤 다시 열기");
        }
    }
}

/// 자리 차지 도형을 지우면 본문이 다시 흐르고, 첫 줄 높이는 글 높이로 돌아간다.
#[test]
fn deleting_top_and_bottom_shape_reflows_to_text_height() {
    let source = text_source();
    let before = layout(&source);
    let mut core = text_source();
    let neighbor = shape(&mut core, 3, "rectangle", "TopAndBottom", (6000, 9000));
    let line = shape(&mut core, 10, "rectangle", "TopAndBottom", (6000, 3000));
    core.delete_shape_control_native(0, 0, line).unwrap();
    let heights =
        |rows: &[(u64, String, i64, i64, i64)]| rows.iter().map(|row| row.4).collect::<Vec<_>>();
    assert_eq!(
        heights(&layout(&core)),
        heights(&before),
        "남은 자리 차지 도형 높이를 글줄 높이로 쓰지 않는다"
    );
    core.delete_shape_control_native(0, 0, neighbor).unwrap();
    assert_eq!(layout(&core), before);
}
