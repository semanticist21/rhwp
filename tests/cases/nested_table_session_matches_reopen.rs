//! 관계형 회귀: 칸 안에 만든 자리 차지 표는 저장해 다시 열어도 세션과 같이 쪽에 나뉜다.
//! 한컴 12.30은 이 문서의 칸 안 표(20줄)를 첫 쪽에 12줄, 다음 쪽에 8줄 둔다. 새 표 문단 줄을 사다리보다
//! 먼저 저장 줄로 바꾸면 세로 자리 0이 저장 쪽 되감김으로 읽혀 그 자리에 남고, 다시 연 문서는 그 문단에서
//! 칸을 다음 쪽으로 넘겨 표를 통째로 옮겼다.
//! 표 속성 높이도 세션과 다시 연 문서가 같다. 세션은 표 높이(sz)를 만든 값으로 두고, 저장할 때만
//! 행 높이 합으로 키운다.
//! 주석 갱신: 2026-12-07 KST(+09:00).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use serde_json::Value;

/// 쪽마다 표 조각 (쪽, 위끝, 높이, 칸 안 표인가). 소수점 아래는 버린다.
fn tables(doc: &DocumentCore) -> Vec<(u32, i64, i64, bool)> {
    let mut out = Vec::new();
    for page in 0..doc.page_count() {
        let layout: Value =
            serde_json::from_str(&doc.get_page_control_layout_native(page).expect("배치"))
                .expect("JSON");
        for control in layout["controls"].as_array().expect("개체") {
            if control["type"] == "table" {
                let px = |key: &str| control[key].as_f64().expect("자리").round() as i64;
                out.push((page, px("y"), px("h"), control.get("cellPath").is_some()));
            }
        }
    }
    out
}

#[test]
fn a_table_made_in_a_long_cell_splits_across_pages_after_reopening() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().expect("새 문서");
    let made: Value =
        serde_json::from_str(&doc.create_table_native(0, 0, 0, 1, 1).expect("표")).expect("JSON");
    let para = made["paraIdx"].as_u64().expect("문단") as usize;
    let control = made["controlIdx"].as_u64().expect("컨트롤") as usize;
    for line in 0..40 {
        if line > 0 {
            doc.split_paragraph_in_cell_native(
                0,
                para,
                control,
                0,
                line - 1,
                format!("바깥 칸 줄 {line}").chars().count(),
                None,
            )
            .expect("Enter");
        }
        doc.insert_text_in_cell_native(
            0,
            para,
            control,
            0,
            line,
            0,
            &format!("바깥 칸 줄 {}", line + 1),
        )
        .expect("글");
    }
    doc.create_table_in_cell_by_path_native(
        0,
        para,
        &[(control, 0, 30)],
        0,
        20,
        1,
        None,
        None,
        false,
    )
    .expect("칸 안 표");

    let reopened =
        DocumentCore::from_bytes(&doc.export_hwp_native().expect("저장")).expect("다시 열기");
    let session = tables(&doc);
    // 한컴처럼 칸 안 표가 두 쪽에 걸친다.
    assert_eq!(
        session
            .iter()
            .filter(|(_, _, _, nested)| *nested)
            .map(|(page, ..)| *page)
            .collect::<Vec<_>>(),
        vec![0, 1],
        "{session:?}"
    );
    // 바깥 표와 칸 안 표의 속성 높이.
    let heights = |doc: &DocumentCore| {
        let Control::Table(outer) = &doc.document().sections[0].paragraphs[para].controls[control]
        else {
            panic!("바깥 표");
        };
        let at = outer.cells[0]
            .paragraphs
            .iter()
            .position(|p| matches!(p.controls.first(), Some(Control::Table(_))))
            .expect("칸 안 표 문단");
        let height = |path: &[(usize, usize, usize)]| {
            let props: Value = serde_json::from_str(
                &doc.get_table_properties_by_path_native(0, para, path)
                    .expect("속성"),
            )
            .expect("JSON");
            props["tableHeight"].as_u64().expect("높이")
        };
        (
            outer.common.height,
            height(&[(control, 0, 0)]),
            height(&[(control, 0, at), (0, 0, 0)]),
        )
    };
    let (stored, outer, nested) = heights(&doc);
    let (_, outer_reopened, nested_reopened) = heights(&reopened);
    // 한컴 미측정: 세션이 모든 행의 높이를 드는 것은 우리 설계이고, 속성에 보이는 첫 쪽 조각이 한컴의 값이다.
    assert!(
        u64::from(stored) >= outer,
        "세션 sz {stored}는 모든 행의 높이고 속성 {outer}는 첫 쪽 조각의 높이다"
    );
    assert_eq!((outer, nested), (outer_reopened, nested_reopened));

    // 반올림한 px라 1px 차이는 같은 자리다.
    let reopened = tables(&reopened);
    assert!(
        session.len() == reopened.len()
            && session.iter().zip(&reopened).all(|(a, b)| a.0 == b.0
                && a.3 == b.3
                && (a.1 - b.1).abs() <= 1
                && (a.2 - b.2).abs() <= 1),
        "{session:?} != {reopened:?}"
    );
}

/// 안쪽 표의 문단·글자 스타일을 키우면 실제로 저장할 표 높이도 같이 커진다.
#[test]
fn applying_a_style_in_a_nested_table_updates_its_declared_height() {
    for kind in [0, 1] {
        let mut doc = rhwp::wasm_api::HwpDocument::create_empty();
        doc.create_blank_document_native().unwrap();
        let made: Value =
            serde_json::from_str(&doc.create_table_native(0, 0, 0, 1, 1).unwrap()).unwrap();
        let para = made["paraIdx"].as_u64().unwrap() as usize;
        let control = made["controlIdx"].as_u64().unwrap() as usize;
        doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, "바깥")
            .unwrap();
        doc.create_table_in_cell_by_path_native(
            0,
            para,
            &[(control, 0, 0)],
            2,
            2,
            1,
            None,
            None,
            false,
        )
        .unwrap();
        let path = [(control, 0, 1), (0, 0, 0)];
        doc.insert_text_in_cell_by_path(
            0,
            para,
            &path,
            0,
            &"가나다라마바사아자차카타파하 ".repeat(4),
        )
        .unwrap();
        let height = |doc: &DocumentCore| {
            let Control::Table(outer) =
                &doc.document().sections[0].paragraphs[para].controls[control]
            else {
                panic!("바깥 표")
            };
            let Control::Table(inner) = &outer.cells[0].paragraphs[1].controls[0] else {
                panic!("안쪽 표")
            };
            inner.common.height
        };
        let style = doc.create_style(&serde_json::json!({"name":"큰 글", "type":kind}).to_string());
        assert!(style > 0 && doc.update_style_shapes(style as u32, r#"{"fontSize":3200}"#, "{}"));
        let before = height(&doc);
        doc.apply_cell_style_by_path_native(0, para, &path, style as usize)
            .unwrap();
        assert!(height(&doc) > before, "스타일 종류 {kind}");
        let reopened = DocumentCore::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
        assert_eq!(tables(&doc), tables(&reopened));
    }
}

/// 칸 안 자리 차지 표에 글을 넣어 칸이 자라면 바깥 표도 세션에서 그만큼 자란다. 바깥 칸 사다리가 칸 안
/// 표의 옛 높이로 남으면 바깥 칸이 그대로라 칸 안 표가 그 안에 눌리고 글이 테두리 밖으로 나갔다.
#[test]
fn typing_in_a_nested_table_grows_the_outer_table_before_reopening() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().expect("새 문서");
    let made: Value =
        serde_json::from_str(&doc.create_table_native(0, 0, 0, 1, 1).expect("표")).expect("JSON");
    let para = made["paraIdx"].as_u64().expect("문단") as usize;
    let control = made["controlIdx"].as_u64().expect("컨트롤") as usize;
    doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, "바깥")
        .expect("글");
    doc.create_table_in_cell_by_path_native(
        0,
        para,
        &[(control, 0, 0)],
        2,
        2,
        1,
        None,
        None,
        false,
    )
    .expect("칸 안 표");
    let empty = tables(&doc);
    doc.insert_text_in_cell_by_path(
        0,
        para,
        &[(control, 0, 1), (0, 0, 0)],
        0,
        &"가나다라마바사아자차카타파하 ".repeat(6),
    )
    .expect("칸 안 표에 글");

    let session = tables(&doc);
    // 바깥 표와 칸 안 표가 모두 자랐다.
    assert!(
        session
            .iter()
            .zip(&empty)
            .all(|(now, before)| now.2 > before.2),
        "{empty:?} -> {session:?}"
    );
    let reopened = tables(
        &DocumentCore::from_bytes(&doc.export_hwp_native().expect("저장")).expect("다시 열기"),
    );
    // 반올림한 px라 1px 차이는 같은 자리다.
    assert!(
        session.len() == reopened.len()
            && session.iter().zip(&reopened).all(|(a, b)| a.0 == b.0
                && a.3 == b.3
                && (a.1 - b.1).abs() <= 1
                && (a.2 - b.2).abs() <= 1),
        "{session:?} != {reopened:?}"
    );
}
