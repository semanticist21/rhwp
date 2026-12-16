//! 중첩 셀에서 수식도 한 칸으로 세어 Home·End에 쓰는 논리 줄 경계를 확인한다.
use rhwp::wasm_api::HwpDocument;
use serde_json::Value;

#[test]
fn nested_cell_line_boundaries_count_inline_equations() {
    for (text, positions, first_end, next_start) in [
        ("가나\n다라", &[1][..], 3, 4),
        ("가나\n다라", &[1, 2][..], 4, 5),
        ("가나\n다라", &[3][..], 2, 3),
        ("가\n나", &[0][..], 2, 3),
        ("😀가\n나", &[1][..], 3, 4),
    ] {
        let mut doc = HwpDocument::create_empty();
        doc.create_blank_document().unwrap();
        let outer: Value =
            serde_json::from_str(&doc.create_table_native(0, 0, 0, 1, 1).unwrap()).unwrap();
        let host = outer["paraIdx"].as_u64().unwrap() as usize;
        let table = outer["controlIdx"].as_u64().unwrap() as usize;
        let inner: Value = serde_json::from_str(
            &doc.create_table_in_cell_by_path_native(
                0,
                host,
                &[(table, 0, 0)],
                0,
                1,
                1,
                None,
                None,
                true,
            )
            .unwrap(),
        )
        .unwrap();
        let path = &inner["cellPath"];
        let cell: Vec<_> = path
            .as_array()
            .unwrap()
            .iter()
            .map(|entry| {
                let at = |key: &str| entry[key].as_u64().unwrap() as usize;
                (at("controlIndex"), at("cellIndex"), at("cellParaIndex"))
            })
            .collect();
        doc.insert_text_in_cell_by_path(0, host, &cell, 0, text)
            .unwrap();
        for &at in positions {
            doc.insert_equation_by_path_native(0, host, &cell, at, "x", 1000, 0)
                .unwrap();
        }
        let line = |offset| -> Value {
            serde_json::from_str(
                &doc.get_line_info_in_cell_by_path_native(0, host, &path.to_string(), offset)
                    .unwrap(),
            )
            .unwrap()
        };
        let first = line(0);
        assert_eq!(first["charEnd"], first_end, "{text:?} {positions:?}");
        assert_eq!(line(first_end), first);
        let second = line(next_start);
        assert_eq!(second["lineIndex"], 1);
        assert_eq!(second["charStart"], next_start);
        assert_eq!(second["charEnd"], text.chars().count() + positions.len());
    }
}

#[test]
fn hwpx_without_saved_lines_keeps_hard_breaks_next_to_inline_equations() {
    for (text, offset, starts) in [
        ("가나\n다라", 1, &[0, 4][..]),
        ("가나\n다라", 3, &[0, 3][..]),
        ("가😀\n\n나\n", 1, &[0, 4, 5, 7][..]),
    ] {
        let mut raw = HwpDocument::create_empty();
        raw.create_blank_document().unwrap();
        raw.insert_text(0, 0, 0, text).unwrap();
        raw.insert_equation(0, 0, offset, "x", 1000, 0).unwrap();
        let doc = HwpDocument::new(&raw.export_hwpx().unwrap()).unwrap();
        for (i, &at) in starts.iter().enumerate() {
            let line: Value = serde_json::from_str(&doc.get_line_info(0, 0, at).unwrap()).unwrap();
            assert_eq!(line["lineCount"], starts.len(), "{text:?} {offset}");
            assert_eq!(line["charStart"], at);
            if let Some(next) = starts.get(i + 1) {
                assert_eq!(line["charEnd"], next - 1);
            }
        }
    }
}

#[test]
fn nested_cell_table_wrap_matches_selection_and_line_caret() {
    use serde_json::json;
    // 양쪽 여백 510씩과 글자 최소 폭 283을 합친 1303보다 표 폭이 작으면
    // 저장한 한 줄을 실제 폭에 맞춰 조판할 때 ‘라’가 다음 줄로 넘어간다.
    for (text, first_at, width, second_width, starts) in [
        ("가🦦나다라", 1, 1302, 1600, &[0u32, 6][..]),
        ("가🦦나다라", 0, 1302, 1600, &[0, 6][..]),
        ("가🦦나다라마바사아", 1, 1302, 1600, &[0, 6][..]),
        ("가🦦나다라", 1, 1303, 1600, &[0][..]),
        ("가🦦나다라", 1, 1302, 8600, &[0, 4, 5][..]),
    ] {
        let count = starts.len();
        let len = text.chars().count() as u32;
        let mut doc = HwpDocument::create_empty();
        doc.create_blank_document().unwrap();
        doc.insert_text(0, 0, 0, text).unwrap();
        doc.apply_char_format(0, 0, 0, 2, r#"{"bold":true,"textColor":255}"#)
            .unwrap();
        let table = |para, at, width| {
            json!({
                "sectionIdx":0, "paraIdx":para, "charOffset":at, "rowCount":1,
                "colCount":1, "treatAsChar":true, "colWidths":[width]
            })
            .to_string()
        };
        for (at, w) in [(first_at, width), (3, second_width)] {
            let inserted: Value =
                serde_json::from_str(&doc.create_table_ex(&table(0, at, w)).unwrap()).unwrap();
            doc.insert_text_in_cell(
                0,
                0,
                inserted["controlIdx"].as_u64().unwrap() as u32,
                0,
                0,
                0,
                "표",
            )
            .unwrap();
        }
        doc.insert_paragraph(0, 1).unwrap();
        doc.create_table_ex(&table(1, 0, 9696)).unwrap();
        doc.copy_selection(0, 0, 0, 0, len).unwrap();
        doc.paste_internal_in_cell(0, 1, 0, 0, 0, 0).unwrap();
        doc.insert_paragraph(0, 2).unwrap();
        doc.create_table(0, 2, 0, 1, 1).unwrap();
        doc.copy_control(0, 1, "", 0).unwrap();
        doc.paste_internal_in_cell(0, 2, 0, 0, 0, 0).unwrap();
        let step = json!({"controlIndex":0,"cellIndex":0,"cellParaIndex":0});
        let path = json!([step, step]).to_string();
        let line = |at| -> Value {
            serde_json::from_str(&doc.get_line_info_in_cell_by_path(0, 2, &path, at).unwrap())
                .unwrap()
        };
        let first = line(0);
        assert_eq!(first["lineCount"], count, "{text} {first_at} {width}");
        for (row, &at) in starts.iter().enumerate() {
            let info = line(at);
            assert_eq!(
                info["lineIndex"], row,
                "{text} {first_at} {width} {second_width} {info}"
            );
            assert_eq!(info["charStart"], at);
            assert_eq!(
                info["charEnd"],
                starts.get(row + 1).copied().unwrap_or(len + 2)
            );
        }
        let flat: Value =
            serde_json::from_str(&doc.get_line_info_in_cell(0, 1, 0, 0, 0, 0).unwrap()).unwrap();
        assert_eq!(flat, first);
        for (row, &offset) in starts.iter().enumerate() {
            let caret: Value =
                serde_json::from_str(&doc.get_cursor_rect_in_cell(0, 1, 0, 0, 0, offset).unwrap())
                    .unwrap();
            let row_start: Value = serde_json::from_str(
                &doc.get_cursor_rect_on_line(0, 0, row as u32, false, 1, 0, 0, 0)
                    .unwrap(),
            )
            .unwrap();
            if count > 1 {
                assert_eq!(
                    caret["y"], row_start["y"],
                    "{text} {first_at} {row} {caret} {row_start}"
                );
            }
        }
        let home = |line| -> Value {
            serde_json::from_str(
                &doc.get_cursor_rect_on_line_by_path(0, 2, &path, line, false)
                    .unwrap(),
            )
            .unwrap()
        };
        let rects: Vec<Value> = serde_json::from_str(
            &doc.get_selection_rects_in_cell_by_path(0, 2, &path, 0, 0, 0, len + 2)
                .unwrap(),
        )
        .unwrap();
        assert_eq!(rects.len(), count, "{text} {first_at} {width}: {rects:?}");
        if count == 2 {
            assert!(rects[0]["width"].as_f64().unwrap() > 100.0);
            let next = home(1);
            let caret: Value =
                serde_json::from_str(&doc.get_cursor_rect_by_path(0, 2, &path, 6).unwrap())
                    .unwrap();
            assert_eq!(caret["y"], next["y"]);
            let vertical = |at, delta, x| -> Value {
                serde_json::from_str(
                    &doc.move_vertical_by_path(0, 2, &path, at, delta, x)
                        .unwrap(),
                )
                .unwrap()
            };
            let left = vertical(0, 1, home(0)["x"].as_f64().unwrap());
            assert_eq!(left["charOffset"], 6, "{text} {first_at} {left}");
            assert_eq!(left["y"], next["y"]);
            assert_eq!(
                vertical(6, -1, left["x"].as_f64().unwrap())["charOffset"],
                0
            );
            let right = vertical(5, 1, 1.0e6);
            assert_eq!(right["charOffset"], len + 2);
            assert_eq!(right["y"], next["y"]);
        }
        for (row, rect) in rects.iter().enumerate() {
            let y = home(row as u32)["y"].as_f64().unwrap();
            assert!(
                (rect["y"].as_f64().unwrap() - y).abs() < 5.0,
                "{text} {first_at} {width} {row} {y} {rect}"
            );
        }
    }
}
