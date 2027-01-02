//! 관계형 회귀 — 한컴 도움말처럼 바탕쪽 안 표 칸도 본문 표 칸처럼 고친다.
//! 셀 경로 API의 부모 문단을 `MASTER_PAGE_ROOT_PARA`로 두면 경로 첫 마디 `(바탕쪽 번호, 0, 바탕쪽 문단)`이
//! 바탕쪽 문단을 뿌리로 고른다. 바탕쪽 편집 화면에서 칸을 누르면 그 경로가 나오고, 그 경로로 글 입력·지우기·
//! 문단 나누기·캐럿·서식·스타일·덧말·쪽 번호·그림·정렬이 되며 HWP·HWPX로 저장해 다시 열어도 남는다.
//! 입력은 빈 문서에 만든 합성 바탕쪽이다. API 계약 검사라 시각 일치율은 해당하지 않는다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::{
    ComposeHost, DocumentCore, MASTER_PAGE_APPLY_BASE, MASTER_PAGE_ROOT_PARA,
};
use rhwp::model::control::{Control, Field, FieldType};
use rhwp::model::paragraph::Paragraph;
use rhwp::parser::tags;
use rhwp::wasm_api::HwpDocument;

const MASTER: u8 = MASTER_PAGE_APPLY_BASE;
const ROOT: usize = MASTER_PAGE_ROOT_PARA;
const PNG_1X1: &[u8] = &[
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0xF8, 0xCF, 0xC0, 0xF0,
    0x1F, 0x00, 0x05, 0x00, 0x01, 0xFF, 0x89, 0x99, 0x3D, 0x1D, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4E, 0x44, 0xAE, 0x42, 0x60, 0x82,
];

/// 본문 "본문"과, 첫 문단에 2×2 표를 둔 바탕쪽 하나. 표 첫 칸의 셀 경로를 함께 준다.
fn master_with_table() -> (HwpDocument, Vec<(usize, usize, usize)>) {
    master_with_table_at(false)
}

fn master_with_table_at(front: bool) -> (HwpDocument, Vec<(usize, usize, usize)>) {
    let mut core = HwpDocument::create_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "본문").unwrap();
    core.create_master_page_native(0, &format!(r#"{{"applyTo":0,"front":{front}}}"#))
        .unwrap();
    let created = core
        .create_table_in_cell_by_path_native(0, ROOT, &[(0, 0, 0)], 0, 2, 2, None, None, true)
        .unwrap();
    assert!(created.contains("\"ok\":true"), "{created}");
    let table = master(&core).paragraphs[0]
        .controls
        .iter()
        .position(|control| matches!(control, Control::Table(_)))
        .expect("바탕쪽 문단에 표가 생긴다");
    (core, vec![(0, 0, 0), (table, 0, 0)])
}

fn master(core: &DocumentCore) -> &rhwp::model::header_footer::MasterPage {
    &core.document().sections[0].section_def.master_pages[0]
}

fn cell_paragraphs(core: &DocumentCore, path: &[(usize, usize, usize)]) -> Vec<Paragraph> {
    let Some(Control::Table(table)) = master(core).paragraphs[path[0].2].controls.get(path[1].0)
    else {
        panic!("바탕쪽 표가 없다");
    };
    table.cells[path[1].1].paragraphs.clone()
}

fn cell_texts(core: &DocumentCore, path: &[(usize, usize, usize)]) -> Vec<String> {
    cell_paragraphs(core, path)
        .into_iter()
        .map(|paragraph| paragraph.text)
        .collect()
}

fn path_json(path: &[(usize, usize, usize)]) -> String {
    let steps: Vec<String> = path
        .iter()
        .map(|(control, cell, para)| {
            format!("{{\"controlIndex\":{control},\"cellIndex\":{cell},\"cellParaIndex\":{para}}}")
        })
        .collect();
    format!("[{}]", steps.join(","))
}

fn c(doc: &mut HwpDocument) -> &mut DocumentCore {
    doc
}

fn number(json: &str, key: &str) -> f64 {
    let value: serde_json::Value = serde_json::from_str(json).unwrap();
    value[key]
        .as_f64()
        .unwrap_or_else(|| panic!("{key} 없음: {json}"))
}

#[test]
fn master_page_table_cell_takes_caret_typing_and_paragraph_edits() {
    let (mut doc, path) = master_with_table();
    c(&mut doc)
        .insert_text_in_cell_by_path(0, ROOT, &path, 0, "바탕칸")
        .unwrap();
    assert_eq!(cell_texts(&doc, &path), ["바탕칸"]);

    // 캐럿: 바탕쪽 편집 화면에서 그 칸 글자 자리를 찾고, 그 자리를 누르면 같은 칸 경로가 돌아온다.
    let rect = doc
        .get_cursor_rect_by_path_near(0, ROOT as u32, &path_json(&path), 2, 0)
        .unwrap();
    let (x, y, height) = (
        number(&rect, "x"),
        number(&rect, "y"),
        number(&rect, "height"),
    );
    // 바탕쪽 문단에 만든 표는 쪽(본문 영역) 기준이라 용지 원점이 아니라 본문 왼쪽 위에 놓인다.
    let page_def = &doc.document().sections[0].section_def.page_def;
    let px = |hu| f64::from(hu) * 96.0 / 7200.0;
    assert!(
        x >= px(page_def.margin_left) && y >= px(page_def.margin_top),
        "{rect}"
    );
    let hit = doc
        .hit_test_in_header_footer_target_native(0, 0, false, MASTER, x + 1.0, y + height / 2.0)
        .unwrap();
    let hit: serde_json::Value = serde_json::from_str(&hit).unwrap();
    assert_eq!(hit["parentParaIndex"], ROOT, "{hit}");
    assert_eq!(hit["cellPath"][0]["controlIndex"], 0, "{hit}");
    assert_eq!(hit["cellPath"][1]["controlIndex"], path[1].0, "{hit}");
    assert_eq!(hit["charOffset"], 2, "{hit}");

    // 문단 나누기·합치기·지우기
    c(&mut doc)
        .split_paragraph_in_cell_by_path(0, ROOT, &path, 2, None)
        .unwrap();
    assert_eq!(cell_texts(&doc, &path), ["바탕", "칸"]);
    let second = [path[0], (path[1].0, 0, 1)];
    assert!(doc
        .get_cursor_rect_by_path_near(0, ROOT as u32, &path_json(&second), 0, 0)
        .is_ok());
    c(&mut doc)
        .merge_paragraph_in_cell_by_path(0, ROOT, &second)
        .unwrap();
    assert_eq!(cell_texts(&doc, &path), ["바탕칸"]);
    c(&mut doc)
        .delete_text_in_cell_by_path(0, ROOT, &path, 0, 1)
        .unwrap();
    assert_eq!(cell_texts(&doc, &path), ["탕칸"]);

    // 본문은 그대로다.
    assert_eq!(doc.document().sections[0].paragraphs[0].text, "본문");

    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(cell_texts(&reopened, &path), ["탕칸"]);
    }
}

#[test]
fn page_number_in_the_same_slot_as_a_floating_shape_keeps_its_format() {
    let (mut doc, path) = master_with_table();
    let core: &mut DocumentCore = &mut doc;
    core.insert_text_in_cell_by_path(0, ROOT, &path, 0, "앞뒤")
        .unwrap();
    core.create_shape_control_by_path_native(
        0,
        ROOT,
        &path,
        0,
        (1350, 1350),
        (2500, 550),
        false,
        "InFrontOfText",
        "textbox",
        (false, false),
        &[],
        None,
    )
    .unwrap();
    core.insert_page_number_by_path_native(0, ROOT, &path, 0, 1)
        .unwrap();
    let paras = cell_paragraphs(core, &path);
    assert!(
        matches!(paras[0].controls.as_slice(), [Control::Shape(_), Control::AutoNumber(n)] if n.format == 1)
    );
}

#[test]
fn master_page_table_cell_takes_styles_compose_codes_pictures_and_sorting() {
    let (mut doc, path) = master_with_table();
    let core: &mut DocumentCore = &mut doc;
    core.insert_text_in_cell_by_path(0, ROOT, &path, 0, "다다가가")
        .unwrap();
    core.split_paragraph_in_cell_by_path(0, ROOT, &path, 2, None)
        .unwrap();

    // 문단 스타일과 글자 모양
    let outline = core
        .document()
        .doc_info
        .styles
        .iter()
        .position(|style| style.local_name == "개요 1")
        .unwrap();
    core.apply_cell_style_by_path(0, ROOT, &path, outline)
        .unwrap();
    assert_eq!(
        core.get_cell_style_at_by_path(0, ROOT, &path).unwrap(),
        outline
    );
    core.apply_char_format_in_cell_by_path(0, ROOT, &path, 0, 1, r#"{"bold":true}"#)
        .unwrap();
    assert!(core
        .get_cell_char_properties_at_by_path(0, ROOT, &path, 0)
        .unwrap()
        .contains("\"bold\":true"));

    // 덧말
    let host = ComposeHost::Cell {
        sec: 0,
        parent_para: ROOT,
        path: &path,
    };
    core.insert_ruby_at(host, 1, r#"{"mainText":"漢字","rubyText":"한자"}"#)
        .unwrap();
    assert!(core
        .get_compose_control_at(host, 0)
        .unwrap()
        .contains("한자"));

    // 고른 모양(원 숫자)의 쪽 번호도 바탕쪽 칸에 넣는다.
    core.insert_page_number_by_path_native(0, ROOT, &path, 0, 1)
        .unwrap();
    assert!(cell_paragraphs(&core, &path)[0]
        .controls
        .iter()
        .any(|control| matches!(control, Control::AutoNumber(n) if n.format == 1)));
    // 쪽 번호
    core.insert_auto_number_by_path(
        0,
        ROOT,
        &path,
        2,
        rhwp::model::control::AutoNumberType::Page,
    )
    .unwrap();
    assert!(cell_paragraphs(&core, &path)[0]
        .controls
        .iter()
        .any(|control| matches!(control, Control::AutoNumber(_))));

    // 코드 필드(문서 요약). 필드 목록은 바탕쪽 번호·바탕쪽 문단과 그 안 칸 경로로 짚는다.
    let code = Field {
        field_type: FieldType::Summary,
        command: "$author".into(),
        properties: 1,
        extra_properties: 8,
        field_id: 700,
        ctrl_id: tags::FIELD_SUMMARY,
        ..Default::default()
    };
    core.insert_field_by_path(0, ROOT, &path, 0, code, "지은이")
        .unwrap();
    let target = core
        .field_targets_native()
        .into_iter()
        .find(|target| target.field_id == 700)
        .expect("바탕쪽 칸 코드가 필드 목록에 나온다");
    assert_eq!(
        (target.master, target.para, target.cell_path.clone()),
        (Some(0), 0, vec![path[1]])
    );

    // 칸 문단 안 그림
    core.insert_picture_in_cell_native(
        0,
        ROOT,
        0,
        &path,
        PNG_1X1,
        1000,
        1000,
        1,
        1,
        "png",
        "",
        Some(0),
        Some(0),
    )
    .unwrap();
    let picture = cell_paragraphs(&core, &path)[0]
        .controls
        .iter()
        .position(|control| matches!(control, Control::Picture(_)))
        .expect("칸 문단에 그림이 들어간다");
    // 그림 속성도 같은 경로로 고친다.
    core.set_cell_picture_properties_by_path_native(
        0,
        ROOT,
        &path_json(&path),
        picture,
        r#"{"description":"바탕 그림"}"#,
    )
    .unwrap();

    // 문단 정렬: 가가, 다다 차례
    core.reorder_paragraphs_by_path_native(0, ROOT, &path, 0, &[1, 0])
        .unwrap();
    assert_eq!(cell_texts(&core, &path)[0], "가가");

    let check = |core: &DocumentCore| {
        let paragraphs = cell_paragraphs(core, &path);
        assert_eq!(paragraphs[0].text, "가가");
        // 쪽 번호는 글에 자리표 빈칸으로 남는다.
        assert_eq!(paragraphs[1].text.replace(' ', ""), "지은이다다");
        assert_eq!(paragraphs[1].style_id as usize, outline);
        let controls = &paragraphs[1].controls;
        assert!(controls.iter().any(|c| matches!(c, Control::Ruby(_))));
        assert!(controls.iter().any(|c| matches!(c, Control::AutoNumber(_))));
        assert!(controls
            .iter()
            .any(|c| matches!(c, Control::Picture(p) if p.common.description == "바탕 그림")));
        assert!(controls.iter().any(|c| matches!(c, Control::Field(_))));
    };
    check(core);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        check(&DocumentCore::from_bytes(&bytes).unwrap());
    }
}

/// HWP에서 읽은 바탕쪽(원본 레코드를 지닌 바탕쪽)의 표 칸을 고쳐도 HWP 저장에 남는다.
#[test]
fn master_page_table_cell_read_from_hwp_keeps_edits() {
    let (core, path) = master_with_table();
    let mut reopened = HwpDocument::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
    c(&mut reopened)
        .insert_text_in_cell_by_path(0, ROOT, &path, 0, "다시")
        .unwrap();
    let saved =
        DocumentCore::from_bytes(&reopened.export_hwp_with_adapter_snapshot().unwrap()).unwrap();
    assert_eq!(cell_texts(&saved, &path), ["다시"]);
}

/// HWP에서 읽은 바탕쪽 표 칸에 캐럿을 두기만 하면(누르기·캐럿·글자 모양·스타일 읽기) 원본 바탕쪽 레코드를
/// 그대로 두고, 고치지 않고 저장한 바이트도 같다. 고치면 그때 모델이 저장을 맡는다.
#[test]
fn master_page_table_caret_reads_keep_raw_hwp_master_records() {
    let (core, path) = master_with_table();
    let mut reopened = HwpDocument::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
    let raw_lists = |doc: &DocumentCore| {
        doc.document().sections[0]
            .section_def
            .extra_child_records
            .iter()
            .filter(|raw| raw.tag_id == tags::HWPTAG_LIST_HEADER)
            .count()
    };
    assert!(
        raw_lists(&reopened) > 0,
        "HWP 바탕쪽은 원본 레코드를 지닌다"
    );
    let before = reopened.export_hwp_with_adapter_snapshot().unwrap();

    let rect = reopened
        .get_cursor_rect_by_path_near(0, ROOT as u32, &path_json(&path), 0, 0)
        .unwrap();
    let (x, y) = (number(&rect, "x"), number(&rect, "y"));
    reopened
        .hit_test_in_header_footer_target_native(0, 0, false, MASTER, x + 1.0, y + 2.0)
        .unwrap();
    let doc = c(&mut reopened);
    doc.get_cell_char_properties_at_by_path(0, ROOT, &path, 0)
        .unwrap();
    doc.get_char_shape_runs_in_cell_by_path_native(0, ROOT, &path, 0, 0)
        .unwrap();
    doc.get_cell_para_properties_at_by_path(0, ROOT, &path)
        .unwrap();
    doc.get_cell_style_at_by_path(0, ROOT, &path).unwrap();
    doc.get_field_info_at_by_path(0, ROOT, &path, 0);
    doc.get_text_in_cell_by_path(0, ROOT, &path, 0, 0).unwrap();

    assert!(
        raw_lists(&reopened) > 0,
        "읽기만 하면 원본 레코드를 그대로 둔다"
    );
    assert_eq!(reopened.export_hwp_with_adapter_snapshot().unwrap(), before);

    c(&mut reopened)
        .insert_text_in_cell_by_path(0, ROOT, &path, 0, "고침")
        .unwrap();
    assert_eq!(raw_lists(&reopened), 0, "고치면 모델이 바탕쪽을 저장한다");
}

fn master_table(core: &DocumentCore, path: &[(usize, usize, usize)]) -> rhwp::model::table::Table {
    let Some(Control::Table(table)) = master(core).paragraphs[path[0].2].controls.get(path[1].0)
    else {
        panic!("바탕쪽 표가 없다");
    };
    (**table).clone()
}

/// 표 정렬처럼 묶음 안에서 줄을 붙이고 지워도 바탕쪽 표는 하나씩 한 편집과 같다.
#[test]
fn master_page_table_rows_move_in_a_batch_like_single_edits() {
    let moved = |batch: bool| {
        let (mut doc, path) = master_with_table();
        let core = c(&mut doc);
        for cell in 0..4 {
            let at = [path[0], (path[1].0, cell, 0)];
            core.insert_text_in_cell_by_path(0, ROOT, &at, 0, &format!("칸{cell}"))
                .unwrap();
        }
        if batch {
            core.begin_batch_native().unwrap();
        }
        core.copy_table_cells_by_path(0, ROOT, &path, (0, 0, 0, 1))
            .unwrap();
        core.paste_table_cells_by_path(0, ROOT, &path, 1, 0, "down")
            .unwrap();
        assert_eq!(master_table(core, &path).row_count, 3);
        core.delete_table_row_by_path_native(0, ROOT, &path, 0)
            .unwrap();
        if batch {
            core.end_batch_native().unwrap();
        }
        let mut table = master_table(core, &path);
        assert_eq!(table.row_count, 2);
        table.cells.sort_by_key(|cell| (cell.row, cell.col));
        let texts: Vec<String> = table
            .cells
            .iter()
            .map(|cell| cell.paragraphs[0].text.clone())
            .collect();
        assert_eq!(texts, ["칸2", "칸3", "칸0", "칸1"], "batch={batch}");
        (
            core.render_page_svg_native(0).unwrap(),
            core.export_hwp_native().unwrap(),
        )
    };
    assert!(moved(true) == moved(false));
}

/// 바탕쪽 표도 줄·칸 넣기·지우기, 셀 합치기·나누기, 셀 속성을 셀 경로로 고치고 두 형식에 남는다.
#[test]
fn master_page_table_structure_edits_through_cell_paths() {
    let (mut doc, path) = master_with_table();
    let core = c(&mut doc);
    core.edit_table_lines_by_path(0, ROOT, &path, true, false, 0, true)
        .unwrap();
    core.edit_table_lines_by_path(0, ROOT, &path, false, false, 0, true)
        .unwrap();
    let table = master_table(core, &path);
    assert_eq!((table.row_count, table.col_count), (3, 3));
    core.edit_table_lines_by_path(0, ROOT, &path, true, true, 2, false)
        .unwrap();
    core.edit_table_lines_by_path(0, ROOT, &path, false, true, 2, false)
        .unwrap();
    assert_eq!(
        {
            let t = master_table(core, &path);
            (t.row_count, t.col_count)
        },
        (2, 2)
    );
    core.merge_table_cells_by_path(0, ROOT, &path, 0, 0, 0, 1)
        .unwrap();
    assert_eq!(master_table(core, &path).cells.len(), 3);
    core.split_table_cells_by_path(0, ROOT, &path, (0, 0, 0, 0), 1, 2, false, false)
        .unwrap();
    assert_eq!(master_table(core, &path).cells.len(), 4);
    // 셀 블록이 쓰는 칸 상자도 바탕쪽 편집 화면에서 잰다.
    let table_path = format!(
        "[{{\"controlIndex\":0,\"cellIndex\":0,\"cellParaIndex\":0}},{{\"controlIndex\":{}}}]",
        path[1].0
    );
    let boxes: serde_json::Value = serde_json::from_str(
        &core
            .get_table_cell_bboxes_by_path_native(0, ROOT, &table_path)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(boxes.as_array().unwrap().len(), 4, "{boxes}");
    let fill = r##"{"fillType":"solid","fillColor":"#ff0000"}"##;
    core.set_cell_properties_by_cell_path_native(0, ROOT, &path, 0, fill)
        .unwrap();
    let filled = master_table(core, &path).cells[0].border_fill_id;
    assert_ne!(filled, master_table(core, &path).cells[1].border_fill_id);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        let table = master_table(&reopened, &path);
        assert_eq!(
            (table.row_count, table.col_count, table.cells.len()),
            (2, 2, 4)
        );
        assert_ne!(table.cells[0].border_fill_id, table.cells[1].border_fill_id);
    }
}

/// 바탕쪽 문단에도 도형·글상자·수식·그림을 그 문단의 개체로 넣고, 바탕쪽 표 칸에는 글맵시를 넣는다.
/// 바탕쪽 화면에 그려지고 두 형식에 남는다.
#[test]
fn master_page_paragraph_and_cell_take_objects() {
    let (mut doc, path) = master_with_table();
    let core = c(&mut doc);
    // 표 아래 빈 바탕쪽 문단(1)
    let para = [(0, 0, 1)];
    let shape = |core: &mut DocumentCore, kind: &str, at: (u32, u32)| {
        let made = core
            .create_shape_control_by_path_native(
                0,
                ROOT,
                &para,
                0,
                (7200, 3600),
                at,
                false,
                "InFrontOfText",
                kind,
                (false, false),
                &[],
                None,
            )
            .unwrap();
        number(&made, "controlIdx") as usize
    };
    shape(core, "rectangle", (9000, 30000));
    shape(core, "textbox", (20000, 30000));
    core.insert_equation_by_path_native(0, ROOT, &para, 0, "a over b", 1000, 0)
        .unwrap();
    let inserted = core
        .insert_picture_in_cell_native(
            0,
            ROOT,
            0,
            &para,
            PNG_1X1,
            3000,
            3000,
            1,
            1,
            "png",
            "",
            Some(9000),
            Some(40000),
        )
        .unwrap();
    // 바탕쪽 문단 그림의 속성도 경로로 고친다(본문 표 칸 맞춤은 하지 않는다).
    core.set_cell_picture_properties_by_path_native(
        0,
        ROOT,
        &path_json(&para),
        number(&inserted, "controlIdx") as usize,
        r#"{"description":"바탕 그림"}"#,
    )
    .unwrap();
    // 표 칸 글맵시: 사각형을 넣고 글맵시로 바꾼다.
    let cell_shape = number(
        &core
            .create_shape_control_by_path_native(
                0,
                ROOT,
                &path,
                0,
                (7200, 1800),
                (0, 0),
                false,
                "InFrontOfText",
                "rectangle",
                (false, false),
                &[],
                None,
            )
            .unwrap(),
        "controlIdx",
    ) as usize;
    core.set_text_art_by_path_native(0, ROOT, &path, cell_shape, r#"{"text":"바탕글맵시"}"#)
        .unwrap();

    let kinds = |core: &DocumentCore| {
        let paragraph = &master(core).paragraphs[1];
        let mut kinds: Vec<&'static str> = paragraph
            .controls
            .iter()
            .map(|c| match c {
                Control::Shape(_) => "shape",
                Control::Equation(_) => "equation",
                Control::Picture(p) if !p.common.treat_as_char => "floating picture",
                _ => "other",
            })
            .collect();
        kinds.sort();
        let art = cell_paragraphs(core, &path)[0].controls.iter().any(|c| {
            matches!(c, Control::Shape(s) if matches!(
                s.as_ref(),
                rhwp::model::shape::ShapeObject::Rectangle(r) if r.text_art.is_some()
            ))
        });
        (kinds, art)
    };
    let expected = (vec!["equation", "floating picture", "shape", "shape"], true);
    assert_eq!(kinds(core), expected);
    // 개체만 든 바탕쪽 문단에도 캐럿은 본문 영역(바탕쪽 글 영역)의 그 줄에 선다.
    let caret = core
        .get_cursor_rect_in_header_footer_native(0, false, MASTER, 1, 0, 0)
        .unwrap();
    let page_def = &core.document().sections[0].section_def.page_def;
    assert!(
        number(&caret, "x") >= f64::from(page_def.margin_left) * 96.0 / 7200.0,
        "{caret}"
    );
    assert!(
        number(&caret, "y") >= f64::from(page_def.margin_top) * 96.0 / 7200.0,
        "{caret}"
    );
    // 바탕쪽 편집 화면에 그려진다.
    let svg = core.render_page_svg_native(0).unwrap();
    assert!(svg.contains("<image") || svg.contains("data:image"), "그림");
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        assert_eq!(kinds(&DocumentCore::from_bytes(&bytes).unwrap()), expected);
    }
}

/// 바탕쪽 개체는 본문 화면의 개체 배치에 들지 않고(본문 주소와 겹치지 않는다), 바탕쪽 편집 화면 배치에
/// 바탕쪽 뿌리 주소로 나온다.
#[test]
fn master_page_objects_are_laid_out_only_in_the_master_view() {
    let (mut doc, _) = master_with_table();
    let core = c(&mut doc);
    core.create_shape_control_by_path_native(
        0,
        ROOT,
        &[(0, 0, 1)],
        0,
        (7200, 3600),
        (9000, 30000),
        false,
        "InFrontOfText",
        "rectangle",
        (false, false),
        &[],
        None,
    )
    .unwrap();
    let body: serde_json::Value =
        serde_json::from_str(&core.get_page_control_layout_native(0).unwrap()).unwrap();
    assert_eq!(body["controls"].as_array().unwrap().len(), 0, "{body}");
    let master: serde_json::Value = serde_json::from_str(
        &core
            .get_master_page_control_layout_native(0, 0, MASTER)
            .unwrap(),
    )
    .unwrap();
    let shape = master["controls"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["type"] == "shape")
        .expect("바탕쪽 도형");
    assert_eq!(shape["paraIdx"], 1, "{shape}");
    assert_eq!(shape["headerFooter"]["kind"], "master");
    assert_eq!(shape["headerFooter"]["outerParaIdx"], ROOT);
    assert_eq!(shape["headerFooter"]["outerControlIdx"], 0);
}

/// 종이 기준으로 띄운 바탕쪽 표 도형은 칸 밖으로 나와도 본문 개체가 되지 않는다.
#[test]
fn paper_anchored_master_cell_shape_stays_in_the_master_view() {
    use rhwp::paint::{render_layer_replay_plane, PaintReplayPlane};
    use rhwp::renderer::render_tree::RenderNodeType;

    for (front, expected) in [
        (false, PaintReplayPlane::BehindText),
        (true, PaintReplayPlane::InFrontOfText),
    ] {
        let (mut doc, path) = master_with_table_at(front);
        let core = c(&mut doc);
        core.insert_text_in_header_footer_native(0, false, MASTER, 1, 0, "바탕글")
            .unwrap();
        core.create_shape_control_by_path_native(
            0,
            ROOT,
            &path,
            0,
            (7200, 1800),
            (9000, 30000),
            false,
            "BehindText",
            "rectangle",
            (false, false),
            &[],
            None,
        )
        .unwrap();
        for (wrap, plane) in [("BehindText", 1), ("InFrontOfText", 3)] {
            core.set_cell_shape_properties_by_path_native(
                0,
                ROOT,
                &path_json(&path),
                0,
                &format!(r#"{{"vertRelTo":"Paper","textWrap":"{wrap}"}}"#),
            )
            .unwrap();
            let body: serde_json::Value =
                serde_json::from_str(&core.get_page_control_layout_native(0).unwrap()).unwrap();
            assert_eq!(body["controls"], serde_json::json!([]), "{body}");
            let master: serde_json::Value = serde_json::from_str(
                &core
                    .get_master_page_control_layout_native(0, 0, MASTER)
                    .unwrap(),
            )
            .unwrap();
            let shapes: Vec<_> = master["controls"]
                .as_array()
                .unwrap()
                .iter()
                .filter(|item| item["type"] == "shape")
                .collect();
            assert_eq!(shapes.len(), 1, "{master}");
            let shape = shapes[0];
            assert_eq!(shape["plane"], plane, "{shape}");
            assert_eq!(shape["headerFooter"]["kind"], "master");
            assert_eq!(shape["headerFooter"]["outerParaIdx"], ROOT);
            assert_eq!(shape["cellPath"][0]["controlIndex"], path[1].0);

            let tree = core.build_page_render_tree(0).unwrap();
            let children = &tree
                .root
                .children
                .iter()
                .find(|child| matches!(child.node_type, RenderNodeType::MasterPage))
                .unwrap()
                .children;
            let rect = children
                .iter()
                .position(|child| matches!(child.node_type, RenderNodeType::Rectangle(_)))
                .expect("바탕쪽의 종이 기준 사각형");
            let line = children
                .iter()
                .position(|child| matches!(child.node_type, RenderNodeType::TextLine(_)))
                .expect("표 아래 바탕쪽 글줄");
            assert_eq!(rect < line, plane == 1, "{wrap}");
            assert_eq!(
                render_layer_replay_plane(children[rect].layer),
                expected,
                "{wrap}"
            );
        }
    }
}

/// 바탕쪽 문단과 바탕쪽 표 칸에도 차트를 넣는다. 차트 목록은 바탕쪽 차트를 본문 차트 뒤에
/// (바탕쪽 뿌리, 바탕쪽 컨테이너)로 두고, 두 형식으로 저장해도 남는다.
#[test]
fn master_page_paragraph_and_cell_take_charts() {
    let (mut doc, path) = master_with_table();
    let core = c(&mut doc);
    core.insert_chart_by_path_native(0, ROOT, &[(0, 0, 1)], 0, "pie", "", "")
        .unwrap();
    core.insert_chart_by_path_native(0, ROOT, &path, 0, "column", "", "")
        .unwrap();
    let charts = |core: &DocumentCore| -> Vec<serde_json::Value> {
        serde_json::from_str::<Vec<serde_json::Value>>(&core.list_charts_native().unwrap())
            .unwrap()
            .into_iter()
            .filter(|chart| chart["paragraph"] == ROOT)
            .collect()
    };
    let listed = charts(core);
    assert_eq!(listed.len(), 2, "{listed:?}");
    // 바탕쪽 문단 차례: 표 문단(0)의 칸 차트, 다음 문단(1)의 차트.
    assert_eq!(listed[0]["container"].as_array().unwrap().len(), 2);
    assert_eq!(listed[1]["container"][0]["kind"], "master");
    assert_eq!(listed[1]["container"][0]["paragraph"], 1);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(charts(&reopened).len(), 2);
    }
}

/// 한컴 바탕쪽 가져오기: 다른 문서의 바탕쪽(굵은 글, 그림, 표)을 이 구역 바탕쪽으로 들인다. 글자 모양·그림은
/// 이 문서 번호로 옮겨지고 두 형식으로 저장해도 남는다.
#[test]
fn master_pages_are_imported_from_another_document() {
    let (mut source, _) = master_with_table();
    let src = c(&mut source);
    src.insert_text_in_header_footer_native(0, false, MASTER, 1, 0, "가져올 바탕")
        .unwrap();
    src.apply_char_format_in_header_footer_native(0, false, MASTER, 1, 0, 1, 2, r#"{"bold":true}"#)
        .unwrap();
    src.insert_picture_in_cell_native(
        0,
        ROOT,
        0,
        &[(0, 0, 1)],
        PNG_1X1,
        3000,
        3000,
        1,
        1,
        "png",
        "",
        Some(9000),
        Some(40000),
    )
    .unwrap();
    // 바탕쪽에 흔한 쪽 번호(자동 번호)도 함께 온다.
    src.insert_auto_number_by_path(
        0,
        ROOT,
        &[(0, 0, 1)],
        0,
        rhwp::model::control::AutoNumberType::Page,
    )
    .unwrap();
    let mut target = HwpDocument::create_empty();
    target.create_blank_document_native().unwrap();
    target.insert_text_native(0, 0, 0, "대상").unwrap();
    let result = c(&mut target)
        .import_master_pages_native(0, src.document())
        .unwrap();
    assert!(result.contains("\"count\":1"), "{result}");
    let check = |core: &DocumentCore| {
        let page = master(core);
        assert_eq!(page.paragraphs[1].text.trim_start(), "가져올 바탕");
        assert!(page.paragraphs[0]
            .controls
            .iter()
            .any(|c| matches!(c, Control::Table(_))));
        assert!(page.paragraphs[1]
            .controls
            .iter()
            .any(|c| matches!(c, Control::Picture(_))));
        assert!(page.paragraphs[1]
            .controls
            .iter()
            .any(|c| matches!(c, Control::AutoNumber(_))));
        let shape = page.paragraphs[1].char_shape_id_at(1).unwrap() as usize;
        assert!(core.document().doc_info.char_shapes[shape].bold);
        assert_eq!(core.document().sections[0].paragraphs[0].text, "대상");
    };
    check(&target);
    for bytes in [
        target.export_hwp_native().unwrap(),
        target.export_hwpx_native().unwrap(),
    ] {
        check(&DocumentCore::from_bytes(&bytes).unwrap());
    }
}

/// 한컴 바탕쪽 가져오기: 차트(OLE 저장소·HWPX 차트 파트), 덧말, 글자 겹치기가 든 바탕쪽도 들인다. 차트 저장소는 이
/// 문서에 새 번호로 실리고, 겹침 글자 모양은 이 문서 글자 모양으로 옮겨진다. HWP·HWPX 원본 모두 그리고 두 형식에 남는다.
#[test]
fn master_pages_with_charts_ruby_and_overlap_are_imported() {
    let host = |para| ComposeHost::HeaderFooter {
        sec: 0,
        is_header: false,
        apply_to: MASTER,
        para,
    };
    let mut blank = HwpDocument::create_empty();
    blank.create_blank_document_native().unwrap();
    blank
        .create_master_page_native(0, "{\"applyTo\":0}")
        .unwrap();
    // HWPX 문서에 넣은 차트는 `Chart/chartN.xml` 파트를 함께 지닌다.
    let hwpx_blank = DocumentCore::from_bytes(&blank.export_hwpx_native().unwrap()).unwrap();
    let mut sources = Vec::new();
    for mut src in [
        DocumentCore::from_bytes(&blank.export_hwp_native().unwrap()).unwrap(),
        hwpx_blank,
    ] {
        src.insert_text_in_header_footer_native(0, false, MASTER, 0, 0, "겹침 앞")
            .unwrap();
        src.apply_char_format_in_header_footer_native(
            0,
            false,
            MASTER,
            0,
            0,
            0,
            3,
            r#"{"italic":true}"#,
        )
        .unwrap();
        src.insert_ruby_at(host(0), 1, r#"{"mainText":"漢字","rubyText":"한자"}"#)
            .unwrap();
        src.insert_char_overlap_at(host(0), 0, r#"{"text":"12","shape":1}"#)
            .unwrap();
        src.insert_chart_by_path_native(0, ROOT, &[(0, 0, 0)], 0, "pie", "", "")
            .unwrap();
        sources.push(src);
    }

    for (source_hwpx, target_hwpx) in [(false, false), (true, false), (false, true), (true, true)] {
        let source = sources[usize::from(source_hwpx)].document();
        let mut target = HwpDocument::create_empty();
        target.create_blank_document_native().unwrap();
        target.insert_text_native(0, 0, 0, "대상").unwrap();
        if target_hwpx {
            *c(&mut target) =
                DocumentCore::from_bytes(&target.export_hwpx_native().unwrap()).unwrap();
        }
        let before = target.render_page_svg_native(0).unwrap();
        c(&mut target)
            .import_master_pages_native(0, source)
            .unwrap();
        let check = |core: &DocumentCore| {
            let paragraph = &master(core).paragraphs[0];
            let doc = core.document();
            let ole = paragraph
                .controls
                .iter()
                .find_map(|c| match c {
                    Control::Shape(s) => match s.as_ref() {
                        rhwp::model::shape::ShapeObject::Ole(ole) => Some(ole),
                        _ => None,
                    },
                    _ => None,
                })
                .expect("차트 OLE");
            assert!(
                doc.bin_data_content
                    .iter()
                    .any(|b| u32::from(b.id) == ole.bin_data_id)
                    || (ole.bin_data_id as usize) <= doc.bin_data_content.len(),
                "차트 저장소가 이 문서에 있다"
            );
            assert!(paragraph
                .controls
                .iter()
                .any(|c| matches!(c, Control::Ruby(r) if r.ruby_text == "한자")));
            let overlap = paragraph
                .controls
                .iter()
                .find_map(|c| match c {
                    Control::CharOverlap(o) => Some(o),
                    _ => None,
                })
                .expect("글자 겹치기");
            let shape = overlap.char_shape_ids[0] as usize;
            assert!(
                doc.doc_info.char_shapes[shape].italic,
                "겹침 글자 모양이 옮겨진다"
            );
            let charts: Vec<serde_json::Value> =
                serde_json::from_str(&core.list_charts_native().unwrap()).unwrap();
            assert_eq!(charts.len(), 1, "{charts:?}");
        };
        check(&target);
        // HWPX 원본 차트는 HWPX 문서에 `Chart/chartN.xml` 파트째 오고, HWP 문서에는 대체 OLE 로 접혀 온다.
        let hwpx_chart = master(&target).paragraphs[0].controls.iter().any(|c| {
            matches!(c, Control::Shape(s) if matches!(s.as_ref(),
                rhwp::model::shape::ShapeObject::Ole(ole) if ole.chart_id_ref.is_some()))
        });
        assert_eq!(hwpx_chart, source_hwpx && target_hwpx);
        let svg = target.render_page_svg_native(0).unwrap();
        assert!(!svg.contains("BinData #"), "차트를 그린다");
        assert!(
            svg.len() > before.len() + 2000,
            "바탕쪽 차트·덧말이 그려진다"
        );
        for bytes in [
            target.export_hwp_with_adapter_snapshot().unwrap(),
            target.export_hwpx_native().unwrap(),
        ] {
            let reopened = DocumentCore::from_bytes(&bytes).unwrap();
            check(&reopened);
            assert!(!reopened
                .render_page_svg_native(0)
                .unwrap()
                .contains("BinData #"));
        }
    }
}

/// 바탕쪽 문단에 띄운 양식 개체(종이 기준)는 바탕쪽 조판이 그 자리에 그리고, 문단 글도 그대로 그린다.
#[test]
fn floating_form_on_a_master_paragraph_is_drawn_with_the_text() {
    use rhwp::model::shape::{HorzRelTo, TextWrap, VertRelTo};
    use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.create_master_page_native(0, "{\"applyTo\":0}").unwrap();
    doc.insert_text_in_header_footer_native(0, false, MASTER, 0, 0, "바탕글")
        .unwrap();
    let core = c(&mut doc);
    let result = core
        .insert_equation_by_path_native(0, ROOT, &[(0, 0, 0)], 3, "x", 1000, 0)
        .unwrap();
    let control = number(&result, "controlIdx") as usize;
    let mut form = rhwp::model::control::FormObject {
        name: "바탕확인".into(),
        caption: "확인".into(),
        width: 9921,
        height: 1984,
        ..Default::default()
    };
    form.common.width = 9921;
    form.common.height = 1984;
    form.common.horz_rel_to = HorzRelTo::Paper;
    form.common.vert_rel_to = VertRelTo::Paper;
    form.common.horizontal_offset = 20000;
    form.common.vertical_offset = 30000;
    form.common.text_wrap = TextWrap::InFrontOfText;
    let section = &mut core.document_mut().sections[0];
    section.section_def.master_pages[0].paragraphs[0].controls[control] =
        Control::Form(Box::new(form.clone()));
    // 저장기는 첫 문단의 구역 정의 컨트롤에 실린 바탕쪽을 쓴다.
    for control_slot in &mut section.paragraphs[0].controls {
        if let Control::SectionDef(def) = control_slot {
            def.master_pages[0].paragraphs[0].controls[control] =
                Control::Form(Box::new(form.clone()));
        }
    }
    core.document_mut().sections[0].raw_stream = None;
    fn find(node: &RenderNode, found: &mut (bool, String)) {
        match &node.node_type {
            RenderNodeType::FormObject(_) => found.0 = true,
            RenderNodeType::TextRun(run) => found.1.push_str(&run.text),
            _ => {}
        }
        node.children.iter().for_each(|child| find(child, found));
    }
    let check = |doc: &HwpDocument| {
        let tree = doc.build_page_render_tree(0).unwrap();
        let mut found = (false, String::new());
        find(&tree.root, &mut found);
        assert!(found.0, "바탕쪽 양식 개체를 그린다");
        assert!(found.1.contains("바탕글"), "문단 글도 그린다: {}", found.1);
    };
    check(&doc);
    // HWP에 공통 속성 비트로, HWPX에 hp:pos로 떠 있는 배치를 쓴다(HWPX에서 읽은 것을 HWP로 써도 같다).
    let hwpx = HwpDocument::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
    for bytes in [
        doc.export_hwp_native().unwrap(),
        hwpx.export_hwp_with_adapter_snapshot().unwrap(),
    ] {
        check(&HwpDocument::from_bytes(&bytes).unwrap());
    }
}

/// 개체 번호가 겹쳐도 앞 배치는 개체를 따라가며, 스냅샷은 복원하지만 파일에는 남지 않는다.
#[test]
fn master_cell_inline_wrap_follows_each_shape_and_snapshot() {
    let (mut doc, path) = master_with_table();
    let core = c(&mut doc);
    let first = path_json(&path);
    let mut next = path.clone();
    next.last_mut().unwrap().1 = 1;
    let second = path_json(&next);
    let read = |core: &DocumentCore, target: &str| -> serde_json::Value {
        serde_json::from_str(
            &core
                .get_cell_shape_properties_by_path_native(0, ROOT, target, 0)
                .unwrap(),
        )
        .unwrap()
    };
    for (cell, wrap) in [(&path, "BehindText"), (&next, "InFrontOfText")] {
        core.create_shape_control_by_path_native(
            0,
            ROOT,
            cell,
            0,
            (3600, 1800),
            (0, 0),
            false,
            wrap,
            "rectangle",
            (false, false),
            &[],
            None,
        )
        .unwrap();
        core.set_cell_shape_properties_by_path_native(
            0,
            ROOT,
            &path_json(cell),
            0,
            r#"{"treatAsChar":true,"textWrap":"TopAndBottom"}"#,
        )
        .unwrap();
    }
    assert_eq!(read(core, &first)["wrapBeforeInline"], "BehindText");
    assert_eq!(read(core, &second)["wrapBeforeInline"], "InFrontOfText");
    let snapshot = core.save_snapshot_native();
    core.set_cell_shape_properties_by_path_native(
        0,
        ROOT,
        &first,
        0,
        r#"{"treatAsChar":false,"textWrap":"BehindText"}"#,
    )
    .unwrap();
    assert!(read(core, &first).get("wrapBeforeInline").is_none());
    core.restore_snapshot_native(snapshot).unwrap();
    assert_eq!(read(core, &first)["wrapBeforeInline"], "BehindText");
    assert_eq!(read(core, &second)["wrapBeforeInline"], "InFrontOfText");
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        for cell in [&first, &second] {
            let value = read(&reopened, cell);
            assert!(value.get("wrapBeforeInline").is_none(), "{value}");
            assert_eq!(value["treatAsChar"], true);
        }
    }
}

#[test]
fn picture_reflow_keeps_wrap_before_inline() {
    let (mut doc, path) = master_with_table();
    let core = c(&mut doc);
    core.insert_picture_in_cell_native(
        0,
        ROOT,
        0,
        &path,
        PNG_1X1,
        1000,
        1000,
        1,
        1,
        "png",
        "",
        Some(0),
        Some(0),
    )
    .unwrap();
    let cell = path_json(&path);
    for patch in [
        r#"{"treatAsChar":false,"textWrap":"Square"}"#,
        r#"{"treatAsChar":true,"textWrap":"TopAndBottom"}"#,
        r#"{"treatAsChar":false,"width":2000}"#,
        r#"{"treatAsChar":true}"#,
    ] {
        core.set_cell_picture_properties_by_path_native(0, ROOT, &cell, 0, patch)
            .unwrap();
    }
    let props: serde_json::Value = serde_json::from_str(
        &core
            .get_cell_picture_properties_by_path_native(0, ROOT, &cell, 0)
            .unwrap(),
    )
    .unwrap();
    assert_eq!(props["textWrap"], "TopAndBottom");
    assert_eq!(props["wrapBeforeInline"], "Square");
}

/// 바탕쪽 노드 아래에서 처음 만나는 표 노드의 아래끝과, 글 줄들의 위끝.
fn master_table_bottom_and_lines(core: &DocumentCore) -> (f64, Vec<f64>) {
    use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
    fn walk(node: &RenderNode, table: &mut Option<f64>, lines: &mut Vec<f64>, in_table: bool) {
        let inside = in_table || matches!(node.node_type, RenderNodeType::Table(_));
        match node.node_type {
            RenderNodeType::Table(_) if table.is_none() => {
                *table = Some(node.bbox.y + node.bbox.height)
            }
            RenderNodeType::TextLine(_) if !in_table => lines.push(node.bbox.y),
            _ => {}
        }
        for child in &node.children {
            walk(child, table, lines, inside);
        }
    }
    let tree = core.build_page_render_tree(0).unwrap();
    let master = tree
        .root
        .children
        .iter()
        .find(|node| matches!(node.node_type, RenderNodeType::MasterPage))
        .expect("바탕쪽 노드");
    let (mut table, mut lines) = (None, Vec::new());
    walk(master, &mut table, &mut lines, false);
    (table.expect("바탕쪽 표"), lines)
}

#[test]
fn master_page_text_after_a_page_anchored_topbottom_table_starts_below_it_like_hancom() {
    // 한컴 12.30은 바탕쪽의 자리 차지 표 아래로 뒤 바탕쪽 글을 밀어 내린다(한 단·두 단 모두).
    for columns in [1, 2] {
        let (mut doc, _) = master_with_table();
        if columns == 2 {
            let def = rhwp::model::page::ColumnDef {
                column_count: 2,
                same_width: true,
                spacing: 2268,
                ..Default::default()
            };
            c(&mut doc)
                .set_master_page_column_def_native(0, MASTER, 0, def)
                .unwrap();
        }
        let last = master(&doc).paragraphs.len() - 1;
        doc.insert_text_in_header_footer_native(0, false, MASTER, last, 0, "아래글")
            .unwrap();
        let check = |core: &DocumentCore| {
            let (bottom, lines) = master_table_bottom_and_lines(core);
            let line = lines.iter().copied().fold(f64::MIN, f64::max);
            assert!(
                line >= bottom,
                "{columns}단: 표 아래끝 {bottom} 아래에서 시작해야 한다: {lines:?}"
            );
        };
        check(&doc);
        for bytes in [
            doc.export_hwp_native().unwrap(),
            doc.export_hwpx_native().unwrap(),
        ] {
            check(&DocumentCore::from_bytes(&bytes).unwrap());
        }
    }
}

/// 글자처럼 놓인 표는 한컴 12.30처럼 바탕쪽 글 영역의 제 줄에 그린다. 표만 있으면 글 영역 맨 위이고, 글이 앞에 있으면
/// 그 글 다음 줄이다. 웹에서 복사한 표를 바탕쪽 문단에 붙이면 이런 표가 된다.
#[test]
fn an_inline_table_in_a_master_page_sits_on_its_text_line() {
    use rhwp::renderer::render_tree::{BoundingBox, RenderNode, RenderNodeType};
    fn tables(node: &RenderNode, out: &mut Vec<BoundingBox>) {
        if matches!(node.node_type, RenderNodeType::Table(_)) {
            out.push(node.bbox);
        }
        for child in &node.children {
            tables(child, out);
        }
    }
    let drawn = |core: &DocumentCore| {
        let mut out = Vec::new();
        tables(&core.build_page_render_tree(0).unwrap().root, &mut out);
        assert_eq!(out.len(), 1, "표는 한 번만 그린다");
        out[0]
    };
    let mut core = HwpDocument::create_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "본문").unwrap();
    core.create_master_page_native(0, r#"{"applyTo":0}"#)
        .unwrap();
    let pasted = core
        .paste_html_in_cell_by_path_native(
            0,
            ROOT,
            &[(0, 0, 0)],
            0,
            "<table><tr><td>갑</td><td>을</td></tr></table>",
        )
        .unwrap();
    assert!(pasted.contains("\"ok\":true"), "{pasted}");
    let host = (master(&core).paragraphs.iter())
        .position(|p| p.controls.iter().any(|c| matches!(c, Control::Table(_))))
        .unwrap();
    let page = &core.document().sections[0].section_def.page_def;
    let (left, top) = (
        f64::from(page.margin_left) / 75.0,
        f64::from(page.margin_top + page.margin_header) / 75.0,
    );
    let alone = drawn(&core);
    assert!((alone.x - left).abs() < 8.0, "{alone:?} {left}");
    assert!((alone.y - top).abs() < 8.0, "{alone:?} {top}");

    core.insert_text_in_header_footer_native(0, false, MASTER, host, 0, "가나")
        .unwrap();
    let after = drawn(&core);
    assert!((after.x - alone.x).abs() < 1.0);
    assert!(after.y > alone.y + 10.0, "{alone:?} {after:?}");
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let saved = drawn(&DocumentCore::from_bytes(&bytes).unwrap());
        assert!((saved.y - after.y).abs() < 1.0, "{saved:?} {after:?}");
    }
}
