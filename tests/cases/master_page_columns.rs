//! 관계형 회귀 — 한컴처럼 바탕쪽에도 단을 나누면 바탕쪽 글이 단마다 위에서 아래로 흐른다.
//! `set_master_page_column_def_native`로 바탕쪽 첫 문단에 단 정의를 넣고, 바탕쪽 글을 단 너비로 다시 접으며,
//! 첫 단을 넘친 문단은 둘째 단 위에서 이어 그린다(캐럿 자리로 확인). HWP·HWPX로 저장해 다시 열어도 남고,
//! 한 단으로 되돌리면 다시 한 줄기로 흐른다. 입력은 빈 문서에 만든 합성 바탕쪽이다. API 계약 검사다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::{DocumentCore, MASTER_PAGE_APPLY_BASE};
use rhwp::model::control::Control;
use rhwp::model::page::ColumnDef;
use rhwp::wasm_api::HwpDocument;

const MASTER: u8 = MASTER_PAGE_APPLY_BASE;

fn caret(core: &DocumentCore, para: usize) -> (f64, f64) {
    let rect: serde_json::Value = serde_json::from_str(
        &core
            .get_cursor_rect_in_header_footer_native(0, false, MASTER, para, 0, 0)
            .unwrap(),
    )
    .unwrap();
    (rect["x"].as_f64().unwrap(), rect["y"].as_f64().unwrap())
}

fn master_def(core: &DocumentCore) -> Option<ColumnDef> {
    core.document().sections[0].section_def.master_pages[0]
        .column_def_at(0)
        .cloned()
}

#[test]
fn master_page_text_flows_into_columns() {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "본문").unwrap();
    doc.create_master_page_native(0, "{\"applyTo\":0}").unwrap();
    // 한 쪽을 넘길 만큼 문단을 둔다(한 줄 문단 80개).
    for n in (0..80).rev() {
        doc.insert_text_in_header_footer_native(0, false, MASTER, 0, 0, &format!("바탕 {n}"))
            .unwrap();
        if n > 0 {
            doc.split_paragraph_in_header_footer_native(0, false, MASTER, 0, 0, None)
                .unwrap();
        }
    }
    let core: &mut DocumentCore = &mut doc;
    let count = core.document().sections[0].section_def.master_pages[0]
        .paragraphs
        .len();
    assert_eq!(count, 80);
    let (x0, y0) = caret(core, 0);
    let def = ColumnDef {
        column_count: 2,
        same_width: true,
        spacing: 2268,
        ..Default::default()
    };
    core.set_master_page_column_def_native(0, MASTER, 0, def)
        .unwrap();
    assert!(matches!(
        core.document().sections[0].section_def.master_pages[0].paragraphs[0].controls[0],
        Control::ColumnDef(_)
    ));
    let check = |core: &DocumentCore| {
        assert_eq!(master_def(core).map(|d| d.column_count), Some(2));
        // 첫 문단은 첫 단 맨 위, 넘친 문단은 둘째 단(오른쪽 절반)의 위쪽에서 잇는다.
        let (first_x, first_y) = caret(core, 0);
        assert!((first_x - x0).abs() < 1.0 && (first_y - y0).abs() < 1.0);
        let flowed = (1..count)
            .find(|&p| caret(core, p).0 > x0 + 200.0)
            .expect("둘째 단으로 넘어간 문단");
        let (_, y) = caret(core, flowed);
        assert!((y - y0).abs() < 1.0, "둘째 단 맨 위에서 잇는다: {y} / {y0}");
        assert!(
            caret(core, flowed - 1).1 > y0 + 300.0,
            "첫 단을 채운 뒤 넘어간다"
        );
    };
    check(core);
    // 단 너비로 다시 접는다(본문 폭의 절반보다 좁다).
    let line = &core.document().sections[0].section_def.master_pages[0].paragraphs[1].line_segs[0];
    let body = {
        let page = &core.document().sections[0].section_def.page_def;
        (page.width - page.margin_left - page.margin_right) as i32
    };
    assert!(
        line.segment_width < body / 2,
        "{} / {body}",
        line.segment_width
    );
    for bytes in [
        core.export_hwp_with_adapter_snapshot().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        check(&DocumentCore::from_bytes(&bytes).unwrap());
    }
    // 한 단으로 되돌리면 다시 한 줄기로 흐른다.
    core.set_master_page_column_def_native(
        0,
        MASTER,
        0,
        ColumnDef {
            column_count: 1,
            ..Default::default()
        },
    )
    .unwrap();
    assert!((1..count).all(|p| (caret(core, p).0 - x0).abs() < 1.0));
}
