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
fn assert_survives(doc: &HwpDocument, image: &BoundingBox, label: &str) {
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let (_, images) = drawn(&DocumentCore::from_bytes(&bytes).unwrap());
        assert_eq!(images.len(), 1, "{label}");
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
        assert_survives(&doc, &image, &label);
    }
}

#[test]
fn a_picture_that_does_not_fit_opens_the_next_column() {
    for cell in [false, true] {
        let (mut doc, para, control) = container(cell, 1);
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
            assert_survives(&doc, &images[0], &label);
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

/// 한컴 12.30이 저장한 세로 칸·글상자(두 방향, 글자처럼·어울림·자리차지). 그림은 한컴처럼 안쪽 오른쪽 끝에 붙고
/// 저장된 열은 그림을 피한다.
#[test]
fn stored_columns_stay_clear_of_the_pictures() {
    let bytes = include_bytes!("../fixtures/vertical_container_pictures_hancom.hwpx");
    let doc = HwpDocument::from_bytes(bytes).unwrap();
    let mut count = 0;
    for page in 0..doc.page_count() {
        let (texts, images) = drawn_on(&doc, page);
        count += images.len();
        for image in &images {
            let right = image.x + image.width;
            assert!((384.0..391.0).contains(&right), "{page}쪽 {image:?}");
            for (text, b) in &texts {
                let overlap = |a: f64, aw: f64, b: f64, bw: f64| (a + aw).min(b + bw) - a.max(b);
                assert!(
                    overlap(b.x, b.width, image.x, image.width) < 1.0
                        || overlap(b.y, b.height, image.y, image.height) < 1.0,
                    "{page}쪽 {text} {b:?} {image:?}"
                );
            }
        }
    }
    assert_eq!(count, 12);
}
