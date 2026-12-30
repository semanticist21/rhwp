//! 칸을 한 번씩 고칠 때와 한 번에 묶어 고칠 때 표 높이가 같고, 고친 행이 글을 다 담고, 저장본에서도 같은지 본다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

type Path = [(usize, usize, usize)];

/// 문서의 첫 표 자리.
fn first_table(core: &DocumentCore) -> (usize, usize) {
    let mut paras = core.document().sections[0].paragraphs.iter().enumerate();
    paras
        .find_map(|(para, host)| {
            let table = |c: &Control| matches!(c, Control::Table(_));
            Some((para, host.controls.iter().position(table)?))
        })
        .unwrap()
}

/// 본문 표 하나의 (그린 높이, 칸 아래로 넘친 글의 최대 높이). 둘 다 px이고 여러 쪽이면 더한다.
fn drawn(core: &DocumentCore, at: (usize, usize)) -> (f64, f64) {
    fn walk(node: &RenderNode, inside: bool, at: (usize, usize), out: &mut (f64, f64)) {
        let mut inside = inside;
        match &node.node_type {
            RenderNodeType::Table(table) if table.cell_context.is_none() => {
                inside = (table.para_index, table.control_index) == (Some(at.0), Some(at.1));
                if inside {
                    out.0 += node.bbox.height;
                }
            }
            RenderNodeType::TableCell(_) if inside => {
                let end = node.bbox.y + node.bbox.height;
                for line in &node.children {
                    if matches!(line.node_type, RenderNodeType::TextLine(_)) {
                        out.1 = out.1.max(line.bbox.y + line.bbox.height - end);
                    }
                }
            }
            _ => {}
        }
        for child in &node.children {
            walk(child, inside, at, out);
        }
    }
    let mut out = (0.0, 0.0);
    for page in 0..core.page_count() {
        let tree = core.build_page_render_tree(page).unwrap();
        walk(&tree.root, false, at, &mut out);
    }
    out
}

fn enter(core: &mut DocumentCore, para: usize, path: &Path) {
    core.split_paragraph_in_cell_by_path(0, para, path, 0, None)
        .unwrap();
}

fn reopened(core: &DocumentCore) -> [(&'static str, DocumentCore); 2] {
    [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ]
    .map(|(format, bytes)| (format, DocumentCore::from_bytes(&bytes).unwrap()))
}

fn blank() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "뒤 문단").unwrap();
    core.split_paragraph_native(0, 0, 0, None).unwrap();
    core
}

/// 높이 2162인 행 5개의 표. 표 높이는 행과 간격의 합보다 `short`만큼 낮게 적는다.
fn five_rows(inline: bool, spacing: i16, short: u32) -> Vec<u8> {
    let mut core = blank();
    core.create_table_ex_native(0, 0, 0, 5, 2, inline, Some(&[9000, 9000]), None)
        .unwrap();
    let mut core = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    let (para, control) = first_table(&core);
    if spacing > 0 {
        let spacing = format!("{{\"cellSpacing\":{spacing}}}");
        core.set_table_properties_native(0, para, control, &spacing)
            .unwrap();
    }
    for cell in 0..10 {
        core.set_cell_properties_native(0, para, control, cell, "{\"height\":2162}")
            .unwrap();
    }
    let mut document = core.document().clone();
    let Control::Table(table) = &mut document.sections[0].paragraphs[para].controls[control] else {
        unreachable!()
    };
    table.common.height -= short;
    rhwp::serializer::hwpx::serialize_hwpx(&document).unwrap()
}

/// 칸 안에 같은 5행 표가 든 표.
fn nested_five_rows(outer_inline: bool, inner_inline: bool) -> Vec<u8> {
    let mut core = blank();
    core.create_table_ex_native(0, 0, 0, 2, 1, outer_inline, Some(&[30000]), None)
        .unwrap();
    let (para, control) = first_table(&core);
    core.create_table_in_cell_by_path_native(
        0,
        para,
        &[(control, 0, 0)],
        0,
        5,
        2,
        Some(&[9000, 9000]),
        Some(&[2162; 5]),
        inner_inline,
    )
    .unwrap();
    core.export_hwpx_native().unwrap()
}

/// 첫 칸에 Enter를 `times`번 누른 만큼 자란 높이(HWPUNIT). 빈 줄 하나는 1600이고 칸 여백은 위아래 282다.
fn growth(times: u32) -> u32 {
    (1000 + times * 1600 + 282).saturating_sub(2162)
}

/// 그 칸에서 Enter와 Backspace를 하나씩 눌러 매번 `start`에서 자란 높이와 넘친 글, 묶은 편집과 저장본을 본다.
fn check_enters(name: &str, hwpx: &[u8], path_in: &[(usize, usize, usize)], start: Option<u32>) {
    let hwp = DocumentCore::from_bytes(hwpx)
        .unwrap()
        .export_hwp_native()
        .unwrap();
    for (source, bytes) in [("HWPX", hwpx), ("HWP", &hwp)] {
        let open = || DocumentCore::from_bytes(bytes).unwrap();
        let mut core = open();
        let at = first_table(&core);
        let path = [&[(at.1, 0, 0)], path_in].concat();
        let opened = drawn(&core, at).0;
        let start = start.map_or(opened, |start| f64::from(start) / 75.0);
        let height = |case: String, core: &DocumentCore, times: u32| {
            let want = start + f64::from(growth(times)) / 75.0;
            let (drawn, over) = drawn(core, at);
            assert!(
                (drawn - want).abs() < 1.0,
                "{name} {source} {case}: 그린 높이 {drawn:.1}, 기대 {want:.1}"
            );
            assert!(
                over < 1.0,
                "{name} {source} {case}: 글이 {over:.1}px 넘친다"
            );
        };
        let undo = core.save_snapshot_native();
        for times in 1..=9 {
            enter(&mut core, at.0, &path);
            height(format!("Enter {times}"), &core, times);
            for (format, saved) in reopened(&core) {
                height(format!("Enter {times} {format} 다시 열기"), &saved, times);
            }
            let mut batch = open();
            batch.begin_batch_native().unwrap();
            for _ in 0..times {
                enter(&mut batch, at.0, &path);
            }
            batch.end_batch_native().unwrap();
            height(format!("묶어서 Enter {times}"), &batch, times);
        }
        let mut second = path.clone();
        second.last_mut().unwrap().2 = 1;
        for times in (1..9).rev() {
            core.merge_paragraph_in_cell_by_path(0, at.0, &second)
                .unwrap();
            height(format!("Backspace {times}"), &core, times);
        }
        core.restore_snapshot_native(undo).unwrap();
        let undone = drawn(&core, at).0;
        assert!(
            (undone - opened).abs() < 1.0,
            "{name} {source} 실행 취소: {opened:.1} → {undone:.1}"
        );
    }
}

#[test]
fn each_enter_grows_the_table_as_much_as_a_batch_does() {
    for (inline, spacing, short) in [
        (true, 0, 0),
        (true, 283, 0),
        (true, 0, 600),
        (false, 0, 0),
        (false, 283, 0),
    ] {
        let name = format!("글자처럼 {inline} 간격 {spacing} -{short}");
        let start = 5 * 2162 + 6 * spacing as u32;
        check_enters(&name, &five_rows(inline, spacing, short), &[], Some(start));
    }
}

#[test]
fn each_enter_in_a_nested_table_grows_the_outer_table() {
    for (outer, inner) in [(true, true), (true, false), (false, false)] {
        let name = format!("바깥 {outer} 안쪽 {inner}");
        check_enters(&name, &nested_five_rows(outer, inner), &[(0, 0, 0)], None);
    }
}

#[test]
fn typing_until_a_line_wraps_grows_the_table_as_much_as_one_insert_does() {
    let text: Vec<char> = "가나 다라 마바 사아 ".chars().cycle().take(60).collect();
    for inline in [true, false] {
        let bytes = five_rows(inline, 0, 0);
        let mut core = DocumentCore::from_bytes(&bytes).unwrap();
        let at = first_table(&core);
        let mut grown = 0.0f64;
        for (index, ch) in text.iter().enumerate() {
            core.insert_text_in_cell_native(0, at.0, at.1, 0, 0, index, &ch.to_string())
                .unwrap();
            let (typed, over) = drawn(&core, at);
            assert!(
                over < 1.0,
                "글자처럼 {inline} {index}: 글이 {over:.1}px 넘친다"
            );
            let mut once = DocumentCore::from_bytes(&bytes).unwrap();
            let all: String = text[..=index].iter().collect();
            once.insert_text_in_cell_native(0, at.0, at.1, 0, 0, 0, &all)
                .unwrap();
            let want = drawn(&once, at).0;
            assert!(
                (typed - want).abs() < 1.0,
                "글자처럼 {inline} {index}: 하나씩 {typed:.1}, 한 번에 {want:.1}"
            );
            grown = grown.max(typed);
        }
        assert!(
            grown > f64::from(5 * 2162 + 1600) / 75.0,
            "줄이 늘지 않았다"
        );
        for (format, saved) in reopened(&core) {
            let saved = drawn(&saved, at).0;
            assert!(
                (saved - grown).abs() < 1.0,
                "{format}: {grown:.1} → {saved:.1}"
            );
        }
    }
}

/// 쪽마다 본문 표의 (문단, 컨트롤, 위, 아래).
fn table_boxes(core: &DocumentCore) -> Vec<Vec<(usize, usize, f64, f64)>> {
    fn walk(node: &RenderNode, out: &mut Vec<(usize, usize, f64, f64)>) {
        if let RenderNodeType::Table(table) = &node.node_type {
            if let (Some(para), Some(control)) = (table.para_index, table.control_index) {
                let end = node.bbox.y + node.bbox.height;
                out.push((para, control, node.bbox.y, end));
            }
            return;
        }
        for child in &node.children {
            walk(child, out);
        }
    }
    (0..core.page_count())
        .map(|page| {
            let mut out = Vec::new();
            walk(&core.build_page_render_tree(page).unwrap().root, &mut out);
            out
        })
        .collect()
}

/// 저장 줄 없는 표 줄이 다음 쪽으로 넘어간 문서를 HWP로 저장해도 그 표가 앞 쪽 본문 아래로 넘치지 않는다.
#[test]
fn an_unlined_table_pushed_to_the_next_page_stays_there_in_the_hwp_copy() {
    let bytes = std::fs::read(format!(
        "{}/samples/issue8985/36385713-plain-command-guide.hwpx",
        env!("CARGO_MANIFEST_DIR")
    ))
    .unwrap();
    for rows in [false, true] {
        let mut core = DocumentCore::from_bytes(&bytes).unwrap();
        if rows {
            core.insert_table_row_native(0, 2, 0, 0, true).unwrap();
        } else {
            for _ in 0..5 {
                enter(&mut core, 2, &[(0, 0, 0)]);
            }
        }
        let live = table_boxes(&core);
        assert!(live[1].iter().any(|table| table.0 == 3), "{live:?}");
        for (format, saved) in reopened(&core) {
            let saved = table_boxes(&saved);
            let same = |a: &(usize, usize, f64, f64), b: &(usize, usize, f64, f64)| {
                (a.0, a.1) == (b.0, b.1) && (a.2 - b.2).abs() < 1.0 && (a.3 - b.3).abs() < 1.0
            };
            assert!(
                live.len() == saved.len()
                    && live.iter().zip(&saved).all(|(live, saved)| {
                        live.len() == saved.len() && live.iter().zip(saved).all(|(a, b)| same(a, b))
                    }),
                "줄 추가 {rows} {format}: {live:?} → {saved:?}"
            );
        }
    }
}

/// 한컴이 저장한 표에는 행 높이의 합이 표 높이보다 큰 것이 있다. 줄을 넣었다 지우면 불러온 높이로 돌아온다.
#[test]
fn enter_then_backspace_gives_back_the_loaded_table_height() {
    let sample = "samples/hwpx/ta-pic-001-r.hwpx";
    let (at, cell) = ((0, 2), 2);
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(sample);
    let mut core = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    let height = |core: &DocumentCore| {
        let Control::Table(table) = &core.document().sections[0].paragraphs[at.0].controls[at.1]
        else {
            panic!("표가 아니다")
        };
        (table.common.height, drawn(core, at).0)
    };
    let start = height(&core);
    for merge_by_path in [false, true] {
        enter(&mut core, at.0, &[(at.1, cell, 0)]);
        if merge_by_path {
            core.merge_paragraph_in_cell_by_path(0, at.0, &[(at.1, cell, 1)])
                .unwrap();
        } else {
            core.merge_paragraph_in_cell_native(0, at.0, at.1, cell, 1)
                .unwrap();
        }
        let back = height(&core);
        assert_eq!(back.0, start.0, "{sample}: 저장할 표 높이");
        assert!(
            (back.1 - start.1).abs() < 0.1,
            "{sample}: 그린 높이 {start:?} -> {back:?}"
        );
    }
}

/// 글 방향을 바꿔 달라진 표 높이는 다른 칸에 글자를 넣었다 지워도 불러온 높이로 돌아가지 않는다.
#[test]
fn undone_typing_keeps_the_height_a_text_direction_change_gave() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("samples/issue8950/36421178-variants.hwpx");
    let mut core = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    let table = |core: &DocumentCore| {
        let Control::Table(table) = &core.document().sections[0].paragraphs[16].controls[0] else {
            panic!("표가 아니다")
        };
        (table.common.height, table.cells.len() - 1)
    };
    let (loaded, last) = table(&core);
    core.set_cell_properties_native(0, 16, 0, 0, "{\"textDirection\":1}")
        .unwrap();
    let turned = table(&core).0;
    assert_ne!(turned, loaded, "글 방향이 표 높이를 바꾸는 견본이어야 한다");
    core.insert_text_in_cell_native(0, 16, 0, last, 0, 0, "X")
        .unwrap();
    core.delete_text_in_cell_native(0, 16, 0, last, 0, 0, 1)
        .unwrap();
    assert_eq!(table(&core).0, turned);
}

/// Enter로 자란 표는 저장했다 다시 열어도 화면과 같은 높이로 그린다. 앞의 둘은 행 높이의 합이 표 높이보다 큰
/// 저장본이고, 셋째는 병합 칸의 그림 문단에 저장 줄이 없는 HWPX, 넷째는 자란 표가 뒤 문단을 새 쪽 맨 위로
/// 미는 문서다.
#[test]
fn a_table_grown_by_enter_reopens_at_the_same_height() {
    for (sample, at, cell, times) in [
        ("hwpx/20260909-para-table.hwpx", (1, 0), 3, 1),
        ("issue2813/dangjik_dutylog.hwpx", (0, 3), 49, 1),
        ("issue6575/tac_picture_line_top.hwpx", (0, 4), 0, 3),
        ("issue8329/meal-table-anonymous.hwpx", (2, 0), 0, 1),
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("samples")
            .join(sample);
        let mut core = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
        for time in 1..=times {
            enter(&mut core, at.0, &[(at.1, cell, 0)]);
            let screen = drawn(&core, at).0;
            for (format, saved) in reopened(&core) {
                let (height, over) = drawn(&saved, at);
                assert!(
                    (height - screen).abs() < 0.5 && over < 0.5,
                    "{sample} Enter {time}번 {format}: 화면 {screen}, 다시 연 문서 {height}, 넘침 {over}"
                );
                assert_eq!(saved.page_count(), core.page_count(), "{sample} {format}");
            }
        }
    }
}

/// 한 글자씩 친 글과 한 번에 붙인 글은 같은 자리에서 줄이 나뉜다. 줄 폭과 나눔 자리는 한컴 2024 실측
/// (2026-12-30)이다. 칸 간격이 있으면 그 줄의 마지막 칸이 남는 간격까지 차지해 줄이 넓어진다.
#[test]
fn typed_and_pasted_cell_text_wrap_at_the_same_place() {
    let text: Vec<char> = "가나 다라 마바 사아 자차 "
        .chars()
        .cycle()
        .take(120)
        .collect();
    type Case = (usize, &'static [u32]);
    let plain: [Case; 6] = [
        (28, &[0, 36]),
        (29, &[0, 27]),
        (30, &[0, 30]),
        (31, &[0, 30]),
        (60, &[0, 36, 68]),
        (120, &[0, 36, 72, 108]),
    ];
    let spaced: [Case; 6] = [
        (28, &[0, 36]),
        (29, &[0, 37]),
        (30, &[0, 38]),
        (31, &[0, 30]),
        (60, &[0, 39, 73]),
        (120, &[0, 39, 78, 117]),
    ];
    for (sample, width, cases) in [
        ("cell-spacing-0.hwp", 44016, plain),
        ("cell-spacing-600.hwp", 45816, spaced),
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("samples/nested-rowspan-edit")
            .join(sample);
        let bytes = std::fs::read(path).unwrap();
        for (count, starts) in cases {
            for at_once in [false, true] {
                let mut core = DocumentCore::from_bytes(&bytes).unwrap();
                let (para, control) = first_table(&core);
                let cell = [(control, 2, 0), (1, 0, 0)];
                let pieces: Vec<String> = if at_once {
                    vec![text[..count].iter().collect()]
                } else {
                    text[..count].iter().map(char::to_string).collect()
                };
                for (offset, piece) in pieces.iter().enumerate() {
                    core.insert_text_in_cell_by_path(0, para, &cell, offset, piece)
                        .unwrap();
                }
                let outer = match &core.document().sections[0].paragraphs[para].controls[control] {
                    Control::Table(table) => table,
                    _ => panic!("표가 아니다"),
                };
                let Control::Table(inner) = &outer.cells[2].paragraphs[0].controls[1] else {
                    panic!("안쪽 표가 아니다")
                };
                let lines = &inner.cells[0].paragraphs[0].line_segs;
                let found: Vec<u32> = lines.iter().map(|line| line.text_start).collect();
                assert_eq!(found, starts, "{sample} {count}자, 한 번에 {at_once}");
                assert!(
                    lines.iter().all(|line| line.segment_width == width),
                    "{sample}"
                );
            }
        }
    }
}

/// 칸에서 Enter를 누른 뒤 Backspace로 지운 표의 높이가 불러온 높이와 같은가.
fn enter_then_backspace_restores_the_height(sample: &str, at: (usize, usize)) {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("samples")
        .join(sample);
    let mut core = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    let start = drawn(&core, at).0;
    enter(&mut core, at.0, &[(at.1, 0, 0)]);
    core.merge_paragraph_in_cell_by_path(0, at.0, &[(at.1, 0, 1)])
        .unwrap();
    let back = drawn(&core, at).0;
    assert!((back - start).abs() < 1.0, "{sample}: {start} -> {back}");
}

/// 안쪽 폭이 1440보다 좁은 칸이다. 한컴은 그런 칸의 줄을 폭 1440으로 나눈다.
#[test]
fn enter_then_backspace_restores_a_table_with_narrow_cells() {
    enter_then_backspace_restores_the_height("issue10403/A_e_min_after.hwpx", (1, 0));
}

/// 저장한 줄의 폭이 0인 문서다. 한컴에서 재지 않았다.
#[test]
#[ignore = "표 높이를 한컴 규칙으로 정하는 재설계(wip/layout-readonly)에서 통과해야 한다. 지금은 표가 높아진 채 남는다"]
fn enter_then_backspace_restores_a_table_with_unmeasured_lines() {
    enter_then_backspace_restores_the_height("issue7626/sample-document.hwpx", (0, 2));
}

/// 한컴은 칸 안에서 문단 여백을 뺀 폭이 1440보다 좁으면 여백을 버리고 폭 1440으로 줄을 나눈다. 글자를
/// 쳤다 지우면 한컴이 저장한 줄로 돌아온다.
#[test]
fn an_edited_line_in_a_narrow_cell_is_1440_wide() {
    for (sample, para, cell, cell_para) in [
        // 여백까지 빼야 1440보다 좁아지는 칸
        ("task1753/deferred_takeplace_fill_ahead.hwpx", 37, 5, 0),
        ("issue6310/press_release_cell_logo.hwpx", 95, 17, 2),
        // 안쪽 폭부터 좁은 칸
        ("issue10403/A_e_min_after.hwpx", 1, 0, 0),
    ] {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("samples")
            .join(sample);
        let mut core = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
        let control = core.document().sections[0].paragraphs[para]
            .controls
            .iter()
            .position(|control| matches!(control, Control::Table(_)))
            .unwrap();
        let lines = |core: &DocumentCore| {
            let Control::Table(table) =
                &core.document().sections[0].paragraphs[para].controls[control]
            else {
                unreachable!()
            };
            table.cells[cell].paragraphs[cell_para]
                .line_segs
                .iter()
                .map(|line| (line.text_start, line.column_start, line.segment_width))
                .collect::<Vec<_>>()
        };
        let saved = lines(&core);
        assert!(
            saved.iter().all(|line| (line.1, line.2) == (0, 1440)),
            "{sample}: {saved:?}"
        );
        core.insert_text_in_cell_native(0, para, control, cell, cell_para, 0, "가")
            .unwrap();
        core.delete_text_in_cell_native(0, para, control, cell, cell_para, 0, 1)
            .unwrap();
        assert_eq!(lines(&core), saved, "{sample}");
    }
}

/// 쪽 맨 아래에 뜬 표가 있고 그 문단의 글이 본문을 넘는 문서도 다시 열면 글이 화면과 같은 자리에 있다.
/// 견본은 저장한 줄이 없는 문단 40개와 3x2 표로 만든 문서다.
#[test]
#[ignore = "쪽 나눔이 문서만 읽는 재설계(wip/layout-readonly)에서 통과해야 한다. 지금은 다시 열면 글이 표 위에 겹친다"]
fn text_below_a_floating_table_reopens_below_it() {
    fn lines(node: &RenderNode, para: usize, out: &mut Vec<f64>) {
        match &node.node_type {
            RenderNodeType::Table(_) => return,
            RenderNodeType::TextLine(line) if line.para_index == Some(para) => {
                out.push(node.bbox.y)
            }
            _ => {}
        }
        for child in &node.children {
            lines(child, para, out);
        }
    }
    let own_text = |core: &DocumentCore| {
        let mut out = Vec::new();
        lines(&core.build_page_render_tree(0).unwrap().root, 22, &mut out);
        out
    };
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/table_height_per_edit/unlined_floating_tables.hwpx");
    let mut core = DocumentCore::from_bytes(&std::fs::read(path).unwrap()).unwrap();
    core.set_page_def_native(0, "{\"marginLeft\":16000}")
        .unwrap();
    core.apply_para_format_native(0, 6, "{\"lineSpacing\":300,\"spacingBefore\":2000}")
        .unwrap();
    for para in [9, 22, 9] {
        core.split_paragraph_in_cell_native(0, para, 0, 0, 0, 0, None)
            .unwrap();
    }
    let screen = own_text(&core);
    assert_eq!(
        screen.len(),
        3,
        "문단 22의 글 세 줄이 첫 쪽에 있어야 하는 견본이다"
    );
    for (format, saved) in reopened(&core) {
        let found = own_text(&saved);
        assert_eq!(found.len(), screen.len(), "{format}");
        for (found, screen) in found.iter().zip(&screen) {
            assert!(
                (found - screen).abs() < 0.5,
                "{format}: 화면 {screen}, 다시 연 문서 {found}"
            );
        }
    }
}
