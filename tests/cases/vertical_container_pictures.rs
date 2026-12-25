//! 관계형 회귀: 세로쓰기 표 칸과 세로 글상자도 그림을 그리고, 그린 그림은 눌러 고를 수 있게 칸 경로를 갖는다.
//!
//! 종전 rhwp는 세로쓰기 칸·글상자에 글자만 그려 파일에 남은 그림이 보이지 않았다.
//! 글자처럼 둔 그림은 세로쓰기 본문(한컴 12.30 확인)처럼 열 가운데에 서서 제 높이만큼 열을 나아가고, 떠 있는
//! 그림은 한컴 12.30처럼 눕힌 칸에서 잰 저장 위치에 선다: 위치 0은 오른쪽 위 모서리다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::renderer::render_tree::{BoundingBox, RenderNode, RenderNodeType};
use rhwp::wasm_api::HwpDocument;
use serde_json::{json, Value};

const PNG: &[u8] = include_bytes!("../fixtures/issue665/img/second.png");
const WIDTH: f64 = 3000.0 / 75.0;
const HEIGHT: f64 = 5000.0 / 75.0;

fn parse(text: String) -> Value {
    serde_json::from_str(&text).unwrap()
}

/// (문서, 문단, 컨트롤): 안쪽이 넉넉한 세로 글상자나 1×1 표.
fn container(cell: bool, direction: u8) -> (HwpDocument, usize, usize) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let made = parse(if cell {
        doc.create_table_native(0, 0, 0, 1, 1).unwrap()
    } else {
        doc.create_shape_control_native(
            0,
            0,
            0,
            20000,
            20000,
            1000,
            1000,
            false,
            "InFrontOfText",
            "textbox",
            false,
            false,
            &[],
        )
        .unwrap()
    });
    let at = |key: &str| made[key].as_u64().unwrap() as usize;
    let (para, control) = (at("paraIdx"), at("controlIdx"));
    if cell {
        let props = json!({ "textDirection": direction, "height": 20000 }).to_string();
        doc.set_cell_properties_native(0, para, control, 0, &props)
            .unwrap();
    } else {
        let name = ["Horizontal", "Vertical", "VerticalAll"][usize::from(direction)];
        let props = json!({ "tbTextDirection": name }).to_string();
        doc.set_shape_properties_native(0, para, control, &props)
            .unwrap();
    }
    (doc, para, control)
}

/// `가나다라`의 `나` 뒤에 3000×5000 HU 그림을 넣는다. `float`는 떠 있는 그림의 가로·세로 위치다.
fn with_picture(
    cell: bool,
    direction: u8,
    float: Option<(i32, i32)>,
) -> (HwpDocument, usize, usize) {
    let (mut doc, para, control) = container(cell, direction);
    doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, "가나다라")
        .unwrap();
    let path = [(control, 0, 0)];
    let made = parse(
        doc.insert_picture_in_cell_native(
            0,
            para,
            2,
            &path,
            PNG,
            3000,
            5000,
            40,
            67,
            "png",
            "",
            Some(0),
            Some(0),
        )
        .unwrap(),
    );
    let props = match float {
        None => json!({ "treatAsChar": true }),
        Some((x, y)) => json!({
            "treatAsChar": false, "textWrap": "InFrontOfText",
            "horzRelTo": "Para", "horzAlign": "Left", "horzOffset": x,
            "vertRelTo": "Para", "vertAlign": "Top", "vertOffset": y,
        }),
    };
    let path = json!([{ "controlIndex": control, "cellIndex": 0, "cellParaIndex": 0 }]);
    doc.set_cell_picture_properties_by_path_native(
        0,
        para,
        &path.to_string(),
        made["controlIdx"].as_u64().unwrap() as usize,
        &props.to_string(),
    )
    .unwrap();
    (doc, para, control)
}

fn drawn(doc: &DocumentCore) -> (Vec<(String, BoundingBox)>, Vec<BoundingBox>) {
    drawn_on(doc, 0)
}

/// 쪽의 (글자, 상자) 목록과 칸 경로를 가진 그림 상자 목록.
fn drawn_on(doc: &DocumentCore, page: u32) -> (Vec<(String, BoundingBox)>, Vec<BoundingBox>) {
    fn walk(
        node: &RenderNode,
        texts: &mut Vec<(String, BoundingBox)>,
        images: &mut Vec<BoundingBox>,
    ) {
        match &node.node_type {
            RenderNodeType::TextRun(run) if run.is_vertical && !run.text.is_empty() => {
                texts.push((run.text.clone(), node.bbox))
            }
            RenderNodeType::Image(image) => {
                let path = &image.cell_context.as_ref().expect("누를 칸 경로").path;
                assert_eq!((path[0].cell_index, path[0].cell_para_index), (0, 0));
                assert!(image.control_index.is_some());
                images.push(node.bbox);
            }
            _ => {}
        }
        for child in &node.children {
            walk(child, texts, images);
        }
    }
    let (mut texts, mut images) = (Vec::new(), Vec::new());
    let tree = doc.build_page_render_tree(page).unwrap();
    walk(&tree.root, &mut texts, &mut images);
    (texts, images)
}

fn near(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.6
}

/// 칸 문단 첫 문단의 캐럿 막대 세로 자리. 캐럿 자리는 글자처럼 둔 그림도 한 자리로 센다.
fn caret_y(doc: &HwpDocument, para: usize, control: usize, offset: usize) -> f64 {
    let rect = parse(
        doc.get_cursor_rect_in_cell_native(0, para, control, 0, 0, offset)
            .unwrap(),
    );
    assert_eq!(rect["vertical"], true, "{rect}");
    rect["y"].as_f64().unwrap()
}

/// 저장했다 다시 연 문서도 그림을 같은 자리에 그린다.
fn assert_survives(doc: &HwpDocument, image: &BoundingBox, label: &str, inline: bool) {
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let (texts, images) = drawn(&DocumentCore::from_bytes(&bytes).unwrap());
        assert_eq!(images.len(), 1, "{label}");
        if inline {
            let after = texts.iter().find(|t| t.0 == "다").unwrap().1;
            assert!(
                near(
                    images[0].x + images[0].width / 2.0,
                    after.x + after.width / 2.0
                ),
                "{label}: 저장 뒤 열 가운데 {images:?} {after:?}"
            );
        }
        assert!(
            near(images[0].x, image.x) && near(images[0].y, image.y),
            "{label}: {image:?} → {images:?}"
        );
    }
}

#[test]
fn an_inline_picture_stands_in_its_column() {
    for (cell, direction) in [(false, 1), (false, 2), (true, 1), (true, 2)] {
        let label = format!("칸 {cell}, 방향 {direction}");
        let (doc, para, control) = with_picture(cell, direction, None);
        let (texts, images) = drawn(&doc);
        assert_eq!(images.len(), 1, "{label}");
        let image = images[0];
        assert!(
            near(image.width, WIDTH) && near(image.height, HEIGHT),
            "{label}: {image:?}"
        );
        let of = |ch: &str| texts.iter().find(|t| t.0 == ch).expect(ch).1;
        let (before, after) = (of("나"), of("다"));
        assert!(
            near(before.y + before.height, image.y),
            "{label}: {before:?} {image:?}"
        );
        assert!(
            near(image.y + image.height, after.y),
            "{label}: {image:?} {after:?}"
        );
        assert!(
            near(image.x + image.width / 2.0, after.x + after.width / 2.0),
            "{label}: 열 가운데 {image:?} {after:?}"
        );
        // 캐럿은 그림 앞(2)과 뒤(3)에 선다.
        let caret = |offset| caret_y(&doc, para, control, offset);
        assert!(
            near(caret(2), image.y) && near(caret(3), after.y),
            "{label}"
        );
        assert_survives(&doc, &image, &label, true);
    }
}

#[test]
fn a_picture_that_does_not_fit_opens_the_next_column() {
    for cell in [false, true] {
        let (mut doc, para, control) = container(cell, 1);
        if cell {
            // 세로쓰기 칸 행은 칸 너비만큼 자라므로 너비를 안쪽 높이보다 좁힌다.
            doc.set_cell_properties_native(0, para, control, 0, r#"{"width":9000}"#)
                .unwrap();
        }
        for _ in 0..4 {
            let path = [(control, 0, 0)];
            let made = parse(
                doc.insert_picture_in_cell_native(
                    0,
                    para,
                    0,
                    &path,
                    PNG,
                    3000,
                    5000,
                    40,
                    67,
                    "png",
                    "",
                    Some(0),
                    Some(0),
                )
                .unwrap(),
            );
            let path = json!([{ "controlIndex": control, "cellIndex": 0, "cellParaIndex": 0 }]);
            doc.set_cell_picture_properties_by_path_native(
                0,
                para,
                &path.to_string(),
                made["controlIdx"].as_u64().unwrap() as usize,
                r#"{"treatAsChar":true}"#,
            )
            .unwrap();
        }
        let (_, images) = drawn(&doc);
        assert_eq!(images.len(), 4);
        let (first, last) = (images[0], images[3]);
        assert!(near(caret_y(&doc, para, control, 0), first.y));
        let end = caret_y(&doc, para, control, 4);
        assert!(near(end, last.y + last.height), "{end} {last:?}");
        // 안쪽 높이에 세 개가 들고 넷째는 왼쪽 열 첫머리에 선다.
        assert!(
            near(images[1].x, images[0].x) && near(images[2].x, images[0].x),
            "{images:?}"
        );
        assert!(
            images[3].x + images[3].width <= images[0].x + 0.6 && near(images[3].y, images[0].y),
            "{images:?}"
        );
    }
}

#[test]
fn a_floating_picture_stands_at_its_stored_offset() {
    for (cell, direction) in [(false, 1), (false, 2), (true, 1), (true, 2)] {
        let label = format!("칸 {cell}, 방향 {direction}");
        let image = |x, y| {
            let (doc, ..) = with_picture(cell, direction, Some((x, y)));
            let (texts, images) = drawn(&doc);
            assert_eq!((texts.len(), images.len()), (4, 1), "{label}");
            assert_survives(&doc, &images[0], &label, false);
            images[0]
        };
        let (origin, moved) = (image(0, 0), image(1500, 3000));
        assert!(
            near(origin.width, WIDTH) && near(origin.height, HEIGHT),
            "{label}: {origin:?}"
        );
        // 가로 위치는 아래로, 세로 위치는 왼쪽으로 간다.
        assert!(
            near(origin.x - moved.x, 40.0) && near(moved.y - origin.y, 20.0),
            "{label}: {origin:?} {moved:?}"
        );
    }
}

/// 저장된 열이 그림과 겹치지 않는지 보고 그림 상자를 돌려준다.
fn clear_pictures(bytes: &[u8]) -> Vec<BoundingBox> {
    let doc = HwpDocument::from_bytes(bytes).unwrap();
    let mut all = Vec::new();
    for page in 0..doc.page_count() {
        let (texts, images) = drawn_on(&doc, page);
        for image in &images {
            for (text, b) in &texts {
                let overlap = |a: f64, aw: f64, b: f64, bw: f64| (a + aw).min(b + bw) - a.max(b);
                assert!(
                    overlap(b.x, b.width, image.x, image.width) < 1.0
                        || overlap(b.y, b.height, image.y, image.height) < 1.0,
                    "{page}쪽 {text} {b:?} {image:?}"
                );
            }
        }
        all.extend(images);
    }
    all
}

/// 한컴 12.30이 저장한 세로 칸·글상자(두 방향, 글자처럼·어울림·자리차지). 그림은 한컴처럼 안쪽 오른쪽 끝에 붙고
/// 저장된 열은 그림을 피한다.
#[test]
fn stored_columns_stay_clear_of_the_pictures() {
    let images = clear_pictures(include_bytes!(
        "../fixtures/vertical_container_pictures_hancom.hwpx"
    ));
    assert_eq!(images.len(), 12);
    for image in images {
        let right = image.x + image.width;
        assert!((384.0..391.0).contains(&right), "{image:?}");
    }
}

/// 위치를 옮긴 그림(아래·왼쪽)과 가운데·아래 정렬, 닻이 셋째 열에 든 그림도 한컴이 비워 둔 자리에 선다.
#[test]
fn moved_and_aligned_pictures_stand_in_their_stored_gaps() {
    let moved = clear_pictures(include_bytes!(
        "../fixtures/vertical_container_picture_offsets_hancom.hwpx"
    ));
    let aligned = clear_pictures(include_bytes!(
        "../fixtures/vertical_container_picture_alignment_hancom.hwpx"
    ));
    assert_eq!((moved.len(), aligned.len()), (24, 22));
}

/// 쪽 트리에서 칸 상자와, 그려지는 차례대로 놓인 (그림인가, 상자) 목록.
fn cell_and_order(doc: &DocumentCore) -> (BoundingBox, Vec<(bool, BoundingBox)>) {
    fn walk(
        node: &RenderNode,
        cell: &mut Option<BoundingBox>,
        order: &mut Vec<(bool, BoundingBox)>,
    ) {
        match &node.node_type {
            RenderNodeType::TableCell(_) => *cell = Some(node.bbox),
            RenderNodeType::TextRun(run) if run.is_vertical && !run.text.is_empty() => {
                order.push((false, node.bbox))
            }
            RenderNodeType::Image(_) => order.push((true, node.bbox)),
            _ => {}
        }
        for child in &node.children {
            walk(child, cell, order);
        }
    }
    let (mut cell, mut order) = (None, Vec::new());
    let tree = doc.build_page_render_tree(0).unwrap();
    walk(&tree.root, &mut cell, &mut order);
    (cell.unwrap_or_default(), order)
}

/// 글자처럼 둔 그림이 든 낮은 칸에 글을 더 쳐도 칸은 그대로 두고 열만 는다. 한컴 12.30은 높이 2700 칸에
/// 열마다 두 자씩 놓고 넘친 열은 칸 왼쪽 밖으로 낸다.
#[test]
fn typing_beside_an_inline_picture_keeps_the_low_cell() {
    let (mut doc, para, control) = with_picture(true, 1, None);
    doc.set_cell_properties_native(0, para, control, 0, r#"{"height":2700}"#)
        .unwrap();
    doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, &"가나다라마바".repeat(12))
        .unwrap();
    let (cell, order) = cell_and_order(&doc);
    assert_eq!(order.len(), 77);
    assert!((cell.height - 36.0).abs() < 0.6, "{cell:?}");
    let glyphs: Vec<_> = order.iter().filter(|(image, _)| !image).collect();
    for (_, b) in &glyphs {
        assert!(
            b.y > cell.y - 0.6 && b.y + b.height < cell.y + cell.height + 0.6,
            "{b:?} {cell:?}"
        );
    }
    for pair in glyphs[..72].chunks(2) {
        assert!((pair[0].1.x - pair[1].1.x).abs() < 0.6, "{pair:?}");
    }
}

/// 글이 든 세로쓰기 칸을 낮춰도 옛 열 길이로 행이 버티지 않는다. 높이를 칸 속성으로 정하든 끌어서 정하든,
/// 한컴이 저장한 열이든 같다. 같은 줄의 가로쓰기 칸 글은 그대로 행 높이의 하한이다.
#[test]
fn lowering_a_vertical_cell_with_text_follows_the_given_height() {
    type Lower = fn(&mut HwpDocument, usize, usize);
    let by_property: Lower = |doc, para, control| {
        doc.set_cell_properties_native(0, para, control, 0, r#"{"height":2700}"#)
            .unwrap();
    };
    let by_resize: Lower = |doc, para, control| {
        let updates = json!([{ "cellIdx": 0, "height": 2700 }]).to_string();
        doc.resize_table_cells(0, para as u32, control as u32, &updates)
            .unwrap();
    };
    let turned: Lower = |doc, para, control| {
        let props = json!({ "textDirection": 2, "height": 2700 }).to_string();
        doc.set_cell_properties_native(0, para, control, 0, &props)
            .unwrap();
    };
    for (name, lower) in [
        ("칸 속성", by_property),
        ("크기 조절", by_resize),
        ("글자 방향과 함께", turned),
    ] {
        for (saved, neighbor) in [(false, false), (true, false), (false, true)] {
            let label = format!("{name} 저장본={saved} 옆 칸={neighbor}");
            let (mut doc, para, control) = container(true, 1);
            doc.insert_text_in_cell_native(0, para, control, 0, 0, 0, &"가나다라마바".repeat(12))
                .unwrap();
            if saved {
                doc = HwpDocument::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
            }
            if neighbor {
                doc.insert_table_column_native(0, para, control, 0, true)
                    .unwrap();
                // 새 열의 칸은 옆 칸에 적은 높이를 물려받는다. 글만 행을 받치도록 낮춘다.
                let props = r#"{"textDirection":0,"height":1000}"#;
                doc.set_cell_properties_native(0, para, control, 1, props)
                    .unwrap();
                doc.insert_text_in_cell_native(0, para, control, 1, 0, 0, "글")
                    .unwrap();
                doc.apply_char_format_in_cell_native(
                    0,
                    para,
                    control,
                    1,
                    0,
                    0,
                    1,
                    r#"{"fontSize":6000}"#,
                )
                .unwrap();
            }
            lower(&mut doc, para, control);
            let height = first_cell_height(&doc);
            if neighbor {
                assert!((70.0..120.0).contains(&height), "{label}: {height}");
            } else {
                assert!((height - 36.0).abs() < 0.6, "{label}: {height}");
            }
        }
    }
}

/// 첫 쪽 첫 표의 첫 칸을 그린 높이.
fn first_cell_height(doc: &DocumentCore) -> f64 {
    fn find(node: &RenderNode) -> Option<f64> {
        if matches!(node.node_type, RenderNodeType::TableCell(_)) {
            return Some(node.bbox.height);
        }
        node.children.iter().find_map(find)
    }
    find(&doc.build_page_render_tree(0).unwrap().root).unwrap()
}

/// 글이 그림을 피하지 못해도 그림에 가려 안 보이지 않는다. 글 앞으로 둔 그림만 글 위에 그린다.
#[test]
fn only_a_picture_in_front_of_text_covers_the_text() {
    for cell in [false, true] {
        for (wrap, last) in [("Square", false), ("InFrontOfText", true)] {
            let (mut doc, para, control) = with_picture(cell, 1, Some((0, 0)));
            wrap_picture(&mut doc, para, control, &json!({ "textWrap": wrap }));
            let (_, order) = cell_and_order(&doc);
            let image = order.iter().position(|(image, _)| *image).unwrap();
            assert_eq!(image, if last { 4 } else { 0 }, "칸 {cell} {wrap}");
        }
    }
}

fn wrap_picture(doc: &mut HwpDocument, para: usize, control: usize, props: &Value) {
    let path = json!([{ "controlIndex": control, "cellIndex": 0, "cellParaIndex": 0 }]);
    doc.set_cell_picture_properties_by_path_native(
        0,
        para,
        &path.to_string(),
        0,
        &props.to_string(),
    )
    .unwrap();
}

/// 한컴이 저장한 세로쓰기 칸의 자리차지 그림을 왼쪽으로 옮겨도 표가 커져 다음 쪽으로 밀리지 않는다.
#[test]
fn moving_a_stored_picture_left_keeps_the_table_on_its_page() {
    let bytes = include_bytes!("../fixtures/vertical_container_pictures_hancom.hwpx");
    for para in [6, 12] {
        let mut doc = HwpDocument::from_bytes(bytes).unwrap();
        let pages = doc.page_count();
        wrap_picture(&mut doc, para, 0, &json!({ "vertOffset": 3750 }));
        assert_eq!(doc.page_count(), pages, "{para}");
    }
}

/// 한컴이 저장한 세로쓰기 칸 자리차지 그림의 쪽 영역 제한을 끄면 한컴 12.30처럼 표가 놓인 줄이 그림
/// 높이(4800 HU = 64px)만큼 내려간다. 세로 위치는 왼쪽으로 가므로 더하지 않는다.
#[test]
fn turning_off_the_page_restriction_moves_a_vertical_cell_table_by_its_picture() {
    fn table_top(doc: &DocumentCore, para: usize) -> f64 {
        fn walk(node: &RenderNode, para: usize) -> Option<f64> {
            if let RenderNodeType::Table(table) = &node.node_type {
                if table.para_index == Some(para) {
                    return Some(node.bbox.y);
                }
            }
            node.children.iter().find_map(|child| walk(child, para))
        }
        let pages = doc.page_count();
        (0..pages)
            .find_map(|page| walk(&doc.build_page_render_tree(page).unwrap().root, para))
            .unwrap()
    }
    let bytes = include_bytes!("../fixtures/vertical_container_pictures_hancom.hwpx");
    for para in [6, 12] {
        let mut doc = HwpDocument::from_bytes(bytes).unwrap();
        let before = table_top(&doc, para);
        wrap_picture(&mut doc, para, 0, &json!({ "restrictInPage": false }));
        let after = table_top(&doc, para);
        assert!(
            (after - before - 4800.0 / 75.0).abs() <= 1.0,
            "{para}: {before} → {after}"
        );
    }
}

/// 그림을 왼쪽으로 옮기면(세로 위치가 커지면) 행은 그대로다.
#[test]
fn moving_a_floating_picture_left_keeps_the_row_height() {
    for wrap in ["Square", "TopAndBottom"] {
        let height = |offset| {
            let (mut doc, para, control) = with_picture(true, 1, Some((0, 0)));
            let props = json!({ "textWrap": wrap, "vertOffset": offset });
            wrap_picture(&mut doc, para, control, &props);
            cell_and_order(&doc).0.height
        };
        let (before, after) = (height(0), height(30000));
        assert!(near(before, after), "{wrap}: {before} → {after}");
    }
}

/// 좁고 높은 칸에서도 그림을 아래로(가로 위치) 칸 너비보다 멀리 옮길 수 있고, 왼쪽으로는 칸 너비까지 옮긴다.
/// 위 정렬 칸이라 위치 0이 안쪽 오른쪽 끝이다. 가운데·아래 정렬이면 원점이 글 덩이와 함께 왼쪽으로 간다.
#[test]
fn a_narrow_tall_cell_does_not_limit_the_way_down() {
    let (mut doc, para, control) = with_picture(true, 1, Some((0, 0)));
    let props = r#"{"width":6000,"verticalAlign":0}"#;
    doc.set_cell_properties_native(0, para, control, 0, props)
        .unwrap();
    let top = drawn(&doc).1[0].y;
    wrap_picture(&mut doc, para, control, &json!({ "horzOffset": 12000 }));
    let image = drawn(&doc).1[0];
    assert!(near(image.y - top, 160.0), "{top} → {image:?}");
    // 왼쪽(세로 위치)으로는 칸 너비가 한계라 그림이 칸 안에 남는다.
    wrap_picture(&mut doc, para, control, &json!({ "vertOffset": 100000 }));
    let (cell, order) = cell_and_order(&doc);
    let image = order.iter().find(|(image, _)| *image).unwrap().1;
    assert!(image.x > cell.x - 0.6, "{image:?} {cell:?}");
}
