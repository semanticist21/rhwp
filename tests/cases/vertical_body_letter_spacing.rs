//! 세로쓰기 본문의 자간. `printed.tsv`는 한/글 12.30 Mac이 `lie`(영문 눕힘)·`upright`(영문 세움)·`long`(긴 문단)을
//! 열어 인쇄한 PDF의 열마다 (문서, 열 가운데 x, 한글, 글자마다 위끝 y)이고(2026-12-24, HWPUNIT),
//! `*-hancom.hwpx`는 그때 저장한 문서다. 이름만 있는 문서에는 줄 정보가 없어서 열을 우리가 나눈다.
//!
//! 글은 10pt, 자간은 5·20·50·-10·-30·-50%, 문단 정렬은 왼쪽·양쪽·오른쪽·배분·나눔이다. 자간은 글자·빈칸·영문이
//! 나아가는 길이에 비율로 들고, 열을 나누거나 끝에 맞출 때 열의 끝 글자 뒤에 드는 몫은 세지 않는다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

/// (열 가운데 x, 한글, 글자마다 위끝 y)
type Column = (i32, String, Vec<i32>);

fn printed(name: &str) -> Vec<Column> {
    let table = include_str!("../fixtures/vertical_body_spacing/printed.tsv");
    let rows = table
        .lines()
        .map(|line| line.split('\t').collect::<Vec<_>>());
    rows.filter(|row| row[0] == name)
        .map(|row| {
            let tops = row[3].split(',').map(|y| y.parse().unwrap()).collect();
            (row[1].parse().unwrap(), row[2].to_string(), tops)
        })
        .collect()
}

fn drawn(doc: &DocumentCore) -> Vec<Column> {
    fn walk(node: &RenderNode, out: &mut Vec<Column>) {
        let hu = |px: f64| (px * 75.0).round() as i32;
        if matches!(node.node_type, RenderNodeType::TextLine(_)) {
            let mut column = Column::default();
            for child in &node.children {
                if let RenderNodeType::TextRun(run) = &child.node_type {
                    if run.text.chars().any(|ch| ('가'..='힣').contains(&ch)) {
                        column.0 = hu(child.bbox.x + child.bbox.width / 2.0);
                        column.1.push_str(&run.text);
                        column.2.push(hu(child.bbox.y));
                    }
                }
            }
            if !column.1.is_empty() {
                out.push(column);
            }
        }
        node.children.iter().for_each(|child| walk(child, out));
    }
    let mut out = Vec::new();
    walk(&doc.build_page_render_tree(0).unwrap().root, &mut out);
    out
}

#[test]
fn body_letters_stand_where_hancom_prints_them() {
    for name in ["lie", "upright", "long"] {
        let expected = printed(name);
        for saved in ["", "-hancom"] {
            let path = format!("tests/fixtures/vertical_body_spacing/{name}{saved}.hwpx");
            let hwpx = DocumentCore::from_bytes(&std::fs::read(&path).unwrap()).unwrap();
            let hwp = DocumentCore::from_bytes(&hwpx.export_hwp_native().unwrap()).unwrap();
            for (format, doc) in [("HWPX", hwpx), ("HWP", hwp)] {
                let columns = drawn(&doc);
                let texts = |columns: &[Column]| -> Vec<String> {
                    columns.iter().map(|column| column.1.clone()).collect()
                };
                assert_eq!(texts(&columns), texts(&expected), "{path} {format}");
                for (got, want) in columns.iter().zip(&expected) {
                    assert!(
                        (got.0 - want.0).abs() <= 40
                            && got.2.iter().zip(&want.2).all(|(a, b)| (a - b).abs() <= 40),
                        "{path} {format}\n그린 열 {got:?}\n한컴 열 {want:?}"
                    );
                }
            }
        }
    }
}

/// 본문의 위·아래 첨자는 줄인 크기(10pt에서 약 640HU), “ ” … · 는 한 글자 폭만큼 나아간다(한/글 12.30 Mac 인쇄).
#[test]
fn scripts_and_full_width_marks_advance_as_hancom_prints_them() {
    let bytes = std::fs::read("tests/fixtures/vertical_section/lie.hwpx").unwrap();
    for direction in [1, 2] {
        let mut doc = DocumentCore::from_bytes(&bytes).unwrap();
        let setup = format!(r#"{{"textDirection":{direction}}}"#);
        doc.set_section_def_native(0, &setup).unwrap();
        let text = "가나다“라”마…바·사";
        doc.insert_text_native(0, 1, 0, text).unwrap();
        for (at, script) in [(1, "superscript"), (2, "subscript")] {
            doc.apply_char_format_native(0, 1, at, at + 1, &format!(r#"{{"{script}":true}}"#))
                .unwrap();
        }
        let top = |at: usize| {
            let caret = doc.get_cursor_rect_native(0, 1, at).unwrap();
            let caret: serde_json::Value = serde_json::from_str(&caret).unwrap();
            caret["y"].as_f64().unwrap() * 75.0
        };
        for (at, ch) in text.chars().enumerate() {
            let expected = if matches!(at, 1 | 2) { 640.0 } else { 1000.0 };
            let advance = top(at + 1) - top(at);
            assert!(
                (advance - expected).abs() <= 40.0,
                "방향 {direction} {ch}: {advance}"
            );
        }
    }
}

/// 문단 1의 열마다 첫 글자 자리.
fn column_starts(doc: &DocumentCore) -> Vec<u32> {
    let lines = &doc.document().sections[0].paragraphs[1].line_segs;
    lines.iter().map(|line| line.text_start).collect()
}

/// 문단 1은 열 길이 58672에서 한/글이 65번째 글자 앞에서 나눈 글이다. 글자는 1000, 빈칸은 500씩 나아간다.
/// 글자 모양·문단 모양·스타일을 바꿔도 글을 넣을 때처럼 세로 전진으로 나누고, 저장해도 그대로다.
#[test]
fn shape_changes_break_body_columns_like_typing() {
    let bytes = std::fs::read("tests/fixtures/vertical_section/upright.hwpx").unwrap();
    type Edit = fn(&mut DocumentCore) -> String;
    let edits: [(&str, Option<u32>, Edit); 5] = [
        // 빈칸만 장평을 따라 750씩 나아간다.
        ("장평 150%", Some(62), |doc| {
            let ratios = r#"{"ratios":[150,150,150,150,150,150,150]}"#;
            doc.apply_char_format_native(0, 1, 0, 85, ratios).unwrap()
        }),
        ("앞 여덟 자 14pt", Some(62), |doc| {
            doc.apply_char_format_native(0, 1, 0, 8, r#"{"fontSize":1400}"#)
                .unwrap()
        }),
        ("첫 줄 들여쓰기", None, |doc| {
            doc.apply_para_format_native(0, 1, r#"{"indent":6000}"#)
                .unwrap()
        }),
        ("문단 여백", None, |doc| {
            doc.apply_para_format_native(0, 1, r#"{"marginLeft":6000,"marginRight":6000}"#)
                .unwrap()
        }),
        // '본문' 스타일은 왼쪽 여백이 1500이다.
        ("본문 스타일", Some(64), |doc| {
            doc.apply_style_native(0, 1, 1).unwrap()
        }),
    ];
    for (name, first, edit) in edits {
        let mut doc = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(column_starts(&doc), [0, 65]);
        edit(&mut doc);
        let starts = column_starts(&doc);
        assert_ne!(starts, [0, 65], "{name}");
        if let Some(first) = first {
            assert_eq!(starts[1], first, "{name}: {starts:?}");
        }
        for (format, saved) in [
            ("HWPX", doc.export_hwpx_native().unwrap()),
            ("HWP", doc.export_hwp_native().unwrap()),
        ] {
            let again = DocumentCore::from_bytes(&saved).unwrap();
            assert_eq!(column_starts(&again), starts, "{name} {format}");
        }
        doc.insert_text_native(0, 1, 85, "가").unwrap();
        doc.delete_text_native(0, 1, 85, 1).unwrap();
        assert_eq!(column_starts(&doc), starts, "{name}: 글을 넣었다 지움");
    }
}

/// 되돌리기와 개체 지우기도 한/글이 저장한 열로 돌아온다.
#[test]
fn undone_shapes_and_deleted_objects_return_to_the_stored_columns() {
    let bytes = std::fs::read("tests/fixtures/vertical_section/upright.hwpx").unwrap();
    let mut doc = DocumentCore::from_bytes(&bytes).unwrap();
    let para = &doc.document().sections[0].paragraphs[1];
    let (para_shape, char_shape) = (para.para_shape_id, para.char_shapes[0].char_shape_id);
    let runs = doc.get_char_shape_runs_native(0, 1, 0, 85).unwrap();
    let ratios = r#"{"ratios":[150,150,150,150,150,150,150]}"#;

    doc.apply_char_format_native(0, 1, 0, 85, ratios).unwrap();
    doc.set_char_shape_runs_native(0, 1, 0, 85, &runs).unwrap();
    assert_eq!(column_starts(&doc), [0, 65], "글자 모양 구간");

    doc.apply_char_format_native(0, 1, 0, 85, ratios).unwrap();
    doc.set_char_shape_id_native(0, 1, 0, 85, char_shape)
        .unwrap();
    assert_eq!(column_starts(&doc), [0, 65], "글자 모양 번호");

    doc.apply_para_format_native(0, 1, r#"{"marginLeft":6000}"#)
        .unwrap();
    doc.set_para_shape_id_native(0, 1, para_shape).unwrap();
    assert_eq!(column_starts(&doc), [0, 65], "문단 모양 번호");

    doc.reflow_body_paragraph_range_native(0, 1..2).unwrap();
    assert_eq!(column_starts(&doc), [0, 65], "본문 다시 나누기");

    let made = doc
        .insert_equation_native(0, 1, 10, "x+y", 1000, 0)
        .unwrap();
    let made: serde_json::Value = serde_json::from_str(&made).unwrap();
    let control = made["controlIdx"].as_u64().unwrap() as usize;
    doc.delete_equation_control_native(0, 1, control).unwrap();
    assert_eq!(column_starts(&doc), [0, 65], "수식 지우기");
}

#[test]
fn deleting_an_inline_object_keeps_vertical_cell_columns() {
    use rhwp::model::control::Control;
    let mut doc = rhwp::wasm_api::HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let made = doc.create_table_native(0, 0, 0, 1, 2).unwrap();
    let made: serde_json::Value = serde_json::from_str(&made).unwrap();
    let para = made["paraIdx"].as_u64().unwrap() as usize;
    let control = made["controlIdx"].as_u64().unwrap() as usize;
    let cell = r#"{"textDirection":2,"height":8220,"width":9000}"#;
    doc.set_cell_properties_native(0, para, control, 0, cell)
        .unwrap();
    let text = "가나 ABCDEFGHIJKLMNOPQRSTUVWXYZ 다라마바사";
    doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, text)
        .unwrap();
    let starts = |doc: &rhwp::wasm_api::HwpDocument| -> Vec<u32> {
        let host = &doc.document().sections[0].paragraphs[para];
        let Control::Table(table) = &host.controls[control] else {
            panic!("표가 아니다");
        };
        let lines = &table.cells[0].paragraphs[0].line_segs;
        lines.iter().map(|line| line.text_start).collect()
    };
    let typed = starts(&doc);
    assert!(typed.len() > 3, "{typed:?}");
    let png = include_bytes!("../../assets/logo/logo-16.png");
    doc.insert_picture_in_cell_native(
        0,
        para,
        1,
        &[(control, 0, 0)],
        png,
        1000,
        1000,
        1,
        1,
        "png",
        "그림",
        None,
        None,
    )
    .unwrap();
    let steps = format!(r#"[{{"controlIndex":{control},"cellIndex":0,"cellParaIndex":0}}]"#);
    let inline = r#"{"treatAsChar":true}"#;
    doc.set_cell_picture_properties_by_path_native(0, para, &steps, 0, inline)
        .unwrap();
    doc.delete_cell_picture_control_by_path_native(0, para, &steps, 0)
        .unwrap();
    assert_eq!(starts(&doc), typed);
}

/// 세로쓰기 칸에서 글을 밀던 개체를 지우거나 다른 문단으로 옮기면 남은 글을 타자처럼 세로 전진으로 나눈다.
#[test]
fn moving_a_wrapped_picture_out_of_a_vertical_cell_keeps_its_columns() {
    use rhwp::model::control::Control;
    for (vertical, delete) in [("Para", false), ("Paper", false), ("Paper", true)] {
        let mut doc = rhwp::wasm_api::HwpDocument::create_empty();
        doc.create_blank_document_native().unwrap();
        let made = doc.create_table_native(0, 0, 0, 1, 2).unwrap();
        let made: serde_json::Value = serde_json::from_str(&made).unwrap();
        let para = made["paraIdx"].as_u64().unwrap() as usize;
        let control = made["controlIdx"].as_u64().unwrap() as usize;
        let cell = r#"{"textDirection":2,"height":8220,"width":9000}"#;
        doc.set_cell_properties_native(0, para, control, 0, cell)
            .unwrap();
        let text = "가나 ABCDEFGHIJKLMNOPQRSTUVWXYZ 다라마바사";
        doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, text)
            .unwrap();
        let starts = |doc: &rhwp::wasm_api::HwpDocument| -> Vec<u32> {
            let host = &doc.document().sections[0].paragraphs[para];
            let Control::Table(table) = &host.controls[control] else {
                panic!("표가 아니다");
            };
            let lines = &table.cells[0].paragraphs[0].line_segs;
            lines.iter().map(|line| line.text_start).collect()
        };
        let typed = starts(&doc);
        let png = include_bytes!("../../assets/logo/logo-16.png");
        let path = [(control, 0, 0)];
        doc.insert_picture_in_cell_native(
            0, para, 1, &path, png, 1000, 1000, 1, 1, "png", "그림", None, None,
        )
        .unwrap();
        let steps = format!(r#"[{{"controlIndex":{control},"cellIndex":0,"cellParaIndex":0}}]"#);
        let square =
            format!(r#"{{"treatAsChar":false,"textWrap":"Square","vertRelTo":"{vertical}"}}"#);
        doc.set_cell_picture_properties_by_path_native(0, para, &steps, 0, &square)
            .unwrap();
        if delete {
            doc.delete_cell_picture_control_by_path_native(0, para, &steps, 0)
                .unwrap();
        } else {
            let last = doc.document().sections[0].paragraphs.len() - 1;
            doc.relocate_floating_picture_native(0, para, &path, 0, 0, last, 0, &[], 0, 0)
                .unwrap();
        }
        assert_eq!(starts(&doc), typed, "{vertical} {delete}");
    }
}

/// 위첨자·아래첨자는 글자 폭을 바꾸므로 주거나 풀 때 바로 줄을 다시 나눈다. 다음 글자를 칠 때 바뀌면 안 된다.
#[test]
fn superscript_and_subscript_rebreak_lines_at_once() {
    let text = "가나다라마바사아자차".repeat(20);
    let length = text.chars().count();
    for direction in [0, 2] {
        for key in ["superscript", "subscript"] {
            let mut doc = rhwp::wasm_api::HwpDocument::create_empty();
            doc.create_blank_document_native().unwrap();
            doc.set_section_def_native(0, &format!(r#"{{"textDirection":{direction}}}"#))
                .unwrap();
            doc.insert_text_native(0, 0, 0, &text).unwrap();
            let starts = |doc: &rhwp::wasm_api::HwpDocument| -> Vec<u32> {
                let lines = &doc.document().sections[0].paragraphs[0].line_segs;
                lines.iter().map(|line| line.text_start).collect()
            };
            let plain = starts(&doc);
            doc.apply_char_format_native(0, 0, 0, length, &format!(r#"{{"{key}":true}}"#))
                .unwrap();
            let small = starts(&doc);
            assert!(small.len() < plain.len(), "{direction} {key}: {small:?}");
            doc.insert_text_native(0, 0, length, "가").unwrap();
            doc.delete_text_native(0, 0, length, 1).unwrap();
            assert_eq!(starts(&doc), small, "{direction} {key}");
            doc.apply_char_format_native(0, 0, 0, length, &format!(r#"{{"{key}":false}}"#))
                .unwrap();
            assert_eq!(starts(&doc), plain, "{direction} {key}");
        }
    }
}
