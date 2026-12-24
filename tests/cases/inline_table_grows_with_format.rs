//! 글자처럼 취급한 표의 칸 글이 서식 하나로 여러 줄 늘어나도 표가 그만큼 커진다.
use rhwp::model::control::Control;
use rhwp::wasm_api::HwpDocument;
use serde_json::Value;

fn json(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

/// 표가 차지한 높이(px).
fn drawn(doc: &HwpDocument, para: usize, table: usize) -> f64 {
    let boxes = json(
        &doc.get_table_cell_bboxes_at_page_native(0, para, table, 0)
            .unwrap(),
    );
    let edge = |cell: &Value, key: &str| cell[key].as_f64().unwrap();
    let boxes = boxes.as_array().unwrap();
    let top = boxes.iter().map(|b| edge(b, "y")).fold(f64::MAX, f64::min);
    boxes
        .iter()
        .map(|b| edge(b, "y") + edge(b, "h"))
        .fold(0.0, f64::max)
        - top
}

/// 글자처럼 취급한 1×3 표의 첫 칸에 글을 채운 문서와 표의 (문단, 컨트롤) 자리.
fn filled() -> (HwpDocument, usize, usize) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let made = json(
        &doc.create_table_ex_native(0, 0, 0, 1, 3, true, None, None)
            .unwrap(),
    );
    let para = made["paraIdx"].as_u64().unwrap() as usize;
    let table = doc.document().sections[0].paragraphs[para]
        .controls
        .iter()
        .position(|control| matches!(control, Control::Table(_)))
        .unwrap();
    doc.insert_text_in_cell_native(0, para, table, 0, 0, 0, &"가".repeat(300))
        .unwrap();
    (doc, para, table)
}

/// 첫 칸 첫 문단의 문단 모양.
fn shape(doc: &HwpDocument, para: usize, table: usize) -> u16 {
    let Control::Table(table) = &doc.document().sections[0].paragraphs[para].controls[table] else {
        panic!("표가 사라졌습니다")
    };
    table.cells[0].paragraphs[0].para_shape_id
}

/// `track`이면 바꾼 서식을 검토 기록으로도 남긴다. 기록은 문서를 사본으로 바꾼다.
///
/// 서식을 바꾼 화면이 내용만큼 자라고, 저장해 다시 연 표와 높이가 같다.
fn assert_grows(
    doc: &mut HwpDocument,
    para: usize,
    table: usize,
    format: &str,
    batch: bool,
    track: bool,
) {
    let before = drawn(doc, para, table);
    if batch {
        doc.begin_batch_native().unwrap();
    }
    let previous = shape(doc, para, table);
    doc.apply_para_format_in_cell_native(0, para, table, 0, 0, format)
        .unwrap();
    if track {
        let change = serde_json::json!([{
            "kind": "ParaShape", "sectionIndex": 0, "paragraphIndex": para,
            "cellPath": [{"controlIndex": table, "cellIndex": 0, "cellParaIndex": 0}],
            "charOffset": 0, "endCharOffset": 0,
            "previousShapeId": previous, "currentShapeId": shape(doc, para, table),
        }]);
        doc.record_format_changes_json(&change.to_string(), "검토자", "2026-12-24T00:00:00Z")
            .unwrap();
    }
    if batch {
        doc.end_batch_native().unwrap();
    }
    let after = drawn(doc, para, table);
    assert!(
        after > before + 48.0 && after < before * 1.5,
        "{format} batch={batch} track={track}: {before} → {after}"
    );
    let Control::Table(model) = &doc.document().sections[0].paragraphs[para].controls[table] else {
        panic!("표가 사라졌습니다")
    };
    let declared = f64::from(model.common.height) * 96.0 / 7200.0;
    assert!(
        (declared - after).abs() < 1.0,
        "{format} batch={batch} track={track}: 표 높이 {declared} ≠ {after}"
    );
    for saved in [doc.export_hwp_native(), doc.export_hwpx_native()] {
        let saved = HwpDocument::from_bytes(&saved.unwrap()).unwrap();
        let reopened = drawn(&saved, para, table);
        assert!(
            (reopened - after).abs() < 1.0,
            "{format} batch={batch} track={track}: {after} → {reopened}"
        );
    }
}

#[test]
fn an_inline_table_grows_when_one_format_adds_many_lines() {
    for (batch, track) in [(false, false), (true, false), (false, true), (true, true)] {
        let (mut doc, para, table) = filled();
        let bullet = doc.ensure_default_bullet("●");
        let bullet = format!(r#"{{"headType":"Bullet","numberingId":{bullet}}}"#);
        assert_grows(&mut doc, para, table, &bullet, batch, track);
        for format in [
            bullet.as_str(),
            r#"{"lineSpacing":190}"#,
            r#"{"marginLeft":3000}"#,
        ] {
            // 다시 연 HWPX 표는 이번 세션에 글을 고친 적이 없다.
            let bytes = filled().0.export_hwpx_native().unwrap();
            let mut doc = HwpDocument::from_bytes(&bytes).unwrap();
            doc.ensure_default_bullet("●");
            assert_grows(&mut doc, para, table, format, batch, track);
        }
    }
}
