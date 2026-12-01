//! 관계형. 표 칸·중첩 표 칸·글상자·머리말·꼬리말 문단에 `createShapeControl`(`cellPath`)로 띄운 도형·
//! 글맵시를 넣으면 그 문단의 개체로 남아 쪽의 요청한 자리(종이 기준)에 그려지고, 경로로 글맵시를
//! 읽고 바꾸며, HWP·HWPX 저장 뒤에도 같은 자리에 남는다. 한/글 12.30은 표 칸·글상자·머리말 안에서도
//! 도형을 그리고 글맵시를 넣는다.

use rhwp::model::control::Control;
use rhwp::model::shape::ShapeObject;
use rhwp::wasm_api::HwpDocument;
use serde_json::{json, Value};

type Path = Vec<(usize, usize, usize)>;

fn json_path(path: &[(usize, usize, usize)]) -> String {
    json!(path
        .iter()
        .map(|&(c, cell, p)| json!({"controlIndex": c, "cellIndex": cell, "cellParaIndex": p}))
        .collect::<Vec<_>>())
    .to_string()
}

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

#[track_caller]
fn n(v: &Value) -> usize {
    v.as_u64().unwrap_or_else(|| panic!("번호가 아니다: {v}")) as usize
}

/// 본문 "본문" 뒤에 1×1 표(칸 안에 1×1 표), 띄운 글상자, 머리말·꼬리말을 둔 문서와 그 다섯 문단의 경로
/// (바깥 본문 문단, 경로).
fn document() -> (HwpDocument, Vec<(&'static str, usize, Path)>) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "본문").unwrap();
    doc.create_header_footer(0, true, 0).unwrap();
    doc.create_header_footer(0, false, 0).unwrap();
    doc.create_shape_control(
        r#"{"sectionIdx":0,"paraIdx":0,"charOffset":0,"width":30000,"height":15000,"horzOffset":8000,"vertOffset":20000,"treatAsChar":false,"textWrap":"InFrontOfText","shapeType":"textbox"}"#,
    )
    .unwrap();
    let table = parse(&doc.create_table(0, 0, 2, 1, 1).unwrap());
    let (tp, tc) = (n(&table["paraIdx"]), n(&table["controlIdx"]));
    // 칸 안 표(중첩 표)의 첫 칸.
    doc.create_table_in_cell_by_path(
        0,
        tp as u32,
        &json_path(&[(tc, 0, 0)]),
        0,
        r#"{"rowCount":1,"colCount":1}"#,
    )
    .unwrap();
    let Control::Table(outer) = &doc.document().sections[0].paragraphs[tp].controls[tc] else {
        panic!("표가 아니다");
    };
    let (np, nc) = outer.cells[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(p, para)| {
            para.controls
                .iter()
                .position(|c| matches!(c, Control::Table(_)))
                .map(|c| (p, c))
        })
        .unwrap();
    // 글상자·머리말·꼬리말 컨트롤은 본문 0번 문단에 있다. 넣는 차례로 번호가 밀리므로 종류로 찾는다.
    let find = |kind: fn(&Control) -> bool| {
        doc.document().sections[0].paragraphs[0]
            .controls
            .iter()
            .position(kind)
            .unwrap()
    };
    let paths = vec![
        ("표 칸", tp, vec![(tc, 0, 0)]),
        ("중첩 표 칸", tp, vec![(tc, 0, np), (nc, 0, 0)]),
        (
            "글상자",
            0,
            vec![(find(|c| matches!(c, Control::Shape(_))), 0, 0)],
        ),
        (
            "머리말",
            0,
            vec![(find(|c| matches!(c, Control::Header(_))), 0, 0)],
        ),
        (
            "꼬리말",
            0,
            vec![(find(|c| matches!(c, Control::Footer(_))), 0, 0)],
        ),
    ];
    (doc, paths)
}

/// 쪽 개체 목록에서 그 경로 문단의 도형 상자(쪽 px).
fn drawn(doc: &HwpDocument, parent: usize, path: &Path, control: usize) -> Option<(f64, f64)> {
    let list = parse(&doc.get_page_control_layout(0).unwrap());
    let u = |v: &Value| v.as_u64().map(|x| x as usize);
    list["controls"].as_array().unwrap().iter().find_map(|c| {
        if !matches!(c["type"].as_str(), Some("shape" | "line")) {
            return None;
        }
        let steps = |v: &Value| -> Option<Path> {
            v.as_array()
                .map(|a| {
                    a.iter()
                        .map(|e| {
                            Some((
                                u(&e["controlIndex"])?,
                                u(&e["cellIndex"])?,
                                u(&e["cellParaIndex"])?,
                            ))
                        })
                        .collect::<Option<Path>>()
                })
                .unwrap_or(Some(Vec::new()))
        };
        let (root, full, ci) = if let Some(hf) = c.get("headerFooter") {
            let mut full = vec![(u(&hf["outerControlIdx"])?, 0, u(&c["paraIdx"])?)];
            full.extend(steps(&c["cellPath"])?);
            (u(&hf["outerParaIdx"])?, full, u(&c["controlIdx"])?)
        } else {
            (
                u(&c["parentParaIdx"]).or(u(&c["paraIdx"]))?,
                steps(&c["cellPath"])?,
                u(&c["innerControlIdx"]).or(u(&c["controlIdx"]))?,
            )
        };
        (root == parent && &full == path && ci == control)
            .then(|| (c["x"].as_f64().unwrap(), c["y"].as_f64().unwrap()))
    })
}

fn shape_at<'a>(
    doc: &'a HwpDocument,
    parent: usize,
    path: &Path,
    control: usize,
) -> &'a ShapeObject {
    let mut para = &doc.document().sections[0].paragraphs[parent];
    for &(ci, cell, p) in path {
        para = match &para.controls[ci] {
            Control::Table(t) => &t.cells[cell].paragraphs[p],
            Control::Header(h) => &h.paragraphs[p],
            Control::Footer(f) => &f.paragraphs[p],
            Control::Shape(s) => &s.drawing().unwrap().text_box.as_ref().unwrap().paragraphs[p],
            other => panic!("경로 마디가 아니다: {other:?}"),
        };
    }
    match &para.controls[control] {
        Control::Shape(s) => s,
        other => panic!("도형이 아니다: {other:?}"),
    }
}

#[test]
fn container_floating_shapes_and_text_art_draw_where_asked_and_survive_save() {
    let (mut doc, paths) = document();
    let mut placed = Vec::new();
    for (index, (name, parent, path)) in paths.iter().enumerate() {
        // 영역마다 다른 종이 자리(HWPUNIT, 75 = 1px)에 띄운다.
        let (x, y) = (7500 + 1500 * index as u32, 60000 + 3000 * index as u32);
        let made = parse(
            &doc.create_shape_control(
                &json!({
                    "sectionIdx": 0, "paraIdx": parent, "charOffset": 0,
                    "cellPath": parse(&json_path(path)),
                    "shapeType": "rectangle", "width": 9000, "height": 6000,
                    "horzOffset": x, "vertOffset": y,
                    "treatAsChar": false, "textWrap": "InFrontOfText",
                })
                .to_string(),
            )
            .unwrap(),
        );
        let ci = n(&made["controlIdx"]);
        assert_eq!(n(&made["cellParaIdx"]), path.last().unwrap().2, "{name}");
        assert!(
            !shape_at(&doc, *parent, path, ci).common().treat_as_char,
            "{name}"
        );
        // 글맵시로 만들고 경로로 읽고 바꾼다.
        let p = json_path(path);
        assert_eq!(
            doc.get_text_art_by_path(0, *parent as u32, &p, ci as u32)
                .unwrap(),
            "null",
            "{name}"
        );
        doc.set_text_art_by_path(0, *parent as u32, &p, ci as u32, r#"{"text":"글맵시"}"#)
            .unwrap();
        doc.set_text_art_by_path(0, *parent as u32, &p, ci as u32, r#"{"shape":39}"#)
            .unwrap();
        let art = parse(
            &doc.get_text_art_by_path(0, *parent as u32, &p, ci as u32)
                .unwrap(),
        );
        assert_eq!(
            (art["text"].as_str(), art["shape"].as_i64()),
            (Some("글맵시"), Some(39)),
            "{name}"
        );
        placed.push((
            *name,
            *parent,
            path.clone(),
            ci,
            (x as f64 / 75.0, y as f64 / 75.0),
        ));
    }
    let reopened: Vec<HwpDocument> = [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ]
    .iter()
    .map(|bytes| HwpDocument::from_bytes(bytes).unwrap())
    .collect();
    // 머리말·꼬리말 틀(영역)의 왼쪽 위(쪽 px).
    let page = parse(&doc.get_page_info(0).unwrap());
    let origin = |key: &str| {
        (
            page[key]["x"].as_f64().unwrap(),
            page[key]["y"].as_f64().unwrap(),
        )
    };
    let header_frame = origin("headerArea");
    let footer_frame = origin("footerArea");
    for doc in std::iter::once(&doc).chain(reopened.iter()) {
        for (name, parent, path, ci, (x, y)) in &placed {
            let at = drawn(doc, *parent, path, *ci).unwrap_or_else(|| {
                panic!(
                    "{name} 도형이 쪽에 그려지지 않았다: {}",
                    doc.get_page_control_layout(0).unwrap()
                )
            });
            // 한/글처럼 머리말·꼬리말 개체의 종이 기준은 머리말·꼬리말 틀 원점이다(틀 왼쪽 위만큼 밀린다).
            let (fx, fy) = match *name {
                "머리말" => header_frame,
                "꼬리말" => footer_frame,
                _ => (0.0, 0.0),
            };
            assert!(
                (at.0 - x - fx).abs() < 1.0 && (at.1 - y - fy).abs() < 1.0,
                "{name}: {at:?} != {:?}",
                (x + fx, y + fy)
            );
            let art = parse(
                &doc.get_text_art_by_path(0, *parent as u32, &json_path(path), *ci as u32)
                    .unwrap(),
            );
            assert_eq!(art["text"], "글맵시", "{name}");
        }
    }
}

/// 경로 곡선도 Ctrl로 그은 직선 구간(0)을 지키고, 구간 수가 맞지 않으면 문서를 바꾸지 않는다.
#[test]
fn container_curve_keeps_segment_types() {
    let (mut doc, paths) = document();
    let (_, parent, path) = &paths[0];
    let request = |types: &[u8]| {
        json!({
            "sectionIdx": 0, "paraIdx": parent, "charOffset": 0,
            "cellPath": parse(&json_path(path)),
            "shapeType": "curve", "width": 6000, "height": 3000,
            "horzOffset": 9000, "vertOffset": 60000,
            "treatAsChar": false, "textWrap": "InFrontOfText",
            "polygonPoints": [{"x":0,"y":0},{"x":3000,"y":3000},{"x":6000,"y":0}],
            "curveSegmentTypes": types,
        })
        .to_string()
    };
    let points = [
        rhwp::model::Point { x: 0, y: 0 },
        rhwp::model::Point { x: 3000, y: 3000 },
        rhwp::model::Point { x: 6000, y: 0 },
    ];
    let before = doc.export_hwp_native().unwrap();
    assert!(doc
        .create_shape_control_by_path_native(
            0,
            *parent,
            path,
            0,
            (6000, 3000),
            (9000, 60000),
            false,
            "InFrontOfText",
            "curve",
            (false, false),
            &points,
            Some(&[0]),
        )
        .is_err());
    assert_eq!(
        doc.export_hwp_native().unwrap(),
        before,
        "거절하면 문서를 바꾸지 않는다"
    );
    let made = parse(&doc.create_shape_control(&request(&[0, 1])).unwrap());
    let ShapeObject::Curve(curve) = shape_at(&doc, *parent, path, n(&made["controlIdx"])) else {
        panic!("곡선이 아니다");
    };
    assert_eq!(curve.segment_types, [0, 1]);
}
