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
