//! 돌리거나 뒤집거나 크기를 바꾼 그림·호를 묶어도 묶기 전 모습 그대로 그려져야 한다(한컴 12.30은
//! 이런 개체도 묶는다). 묶음 자식은 저장 행렬로 놓이므로 축 정렬 상자로만 그리면 회전·대칭을 잃고
//! 외접 상자에 눌려 그려진다. 그림은 쪽 SVG의 꼭짓점, 호는 렌더 트리의 시작·끝·중심 점이 놓인 자리를
//! 묶기 전·후와 HWP/HWPX 저장 후 다시 연 문서에서 비교한다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use rhwp::renderer::PathCommand;
use serde_json::{json, Value};

type Matrix = [f64; 6];

/// SVG 행렬 곱 A × B ([a, b, c, d, e, f]: x' = a·x + c·y + e, y' = b·x + d·y + f).
fn mul(m: Matrix, n: Matrix) -> Matrix {
    [
        m[0] * n[0] + m[2] * n[1],
        m[1] * n[0] + m[3] * n[1],
        m[0] * n[2] + m[2] * n[3],
        m[1] * n[2] + m[3] * n[3],
        m[0] * n[4] + m[2] * n[5] + m[4],
        m[1] * n[4] + m[3] * n[5] + m[5],
    ]
}

/// `transform` 속성 값(translate·scale·rotate·matrix 나열)을 행렬 하나로 합친다.
fn parse_transform(text: &str) -> Matrix {
    let mut m = [1.0, 0.0, 0.0, 1.0, 0.0, 0.0];
    for part in text.split(')').filter(|p| p.contains('(')) {
        let (name, args) = part.split_once('(').unwrap();
        let v: Vec<f64> = args
            .split([',', ' '])
            .filter(|s| !s.is_empty())
            .map(|s| s.parse().unwrap())
            .collect();
        let step = match (name.trim(), v.as_slice()) {
            ("translate", [x, y]) => [1.0, 0.0, 0.0, 1.0, *x, *y],
            ("translate", [x]) => [1.0, 0.0, 0.0, 1.0, *x, 0.0],
            ("scale", [x, y]) => [*x, 0.0, 0.0, *y, 0.0, 0.0],
            ("scale", [s]) => [*s, 0.0, 0.0, *s, 0.0, 0.0],
            ("matrix", [a, b, c, d, e, f]) => [*a, *b, *c, *d, *e, *f],
            ("rotate", [deg, rest @ ..]) => {
                let (sin, cos) = deg.to_radians().sin_cos();
                let (cx, cy) = match rest {
                    [cx, cy] => (*cx, *cy),
                    _ => (0.0, 0.0),
                };
                let r = [cos, sin, -sin, cos, 0.0, 0.0];
                mul(
                    mul([1.0, 0.0, 0.0, 1.0, cx, cy], r),
                    [1.0, 0.0, 0.0, 1.0, -cx, -cy],
                )
            }
            other => panic!("모르는 변환 {other:?}"),
        };
        m = mul(m, step);
    }
    m
}

fn attr(tag: &str, name: &str) -> Option<f64> {
    let key = format!(" {name}=\"");
    let start = tag.find(&key)? + key.len();
    tag[start..].split('"').next()?.parse().ok()
}

/// 쪽 SVG에 그린 유일한 그림의 왼쪽 위·오른쪽 위·왼쪽 아래 꼭짓점(쪽 px). 감싸는 `<g transform>`을 모두 합친다.
fn picture_corners(doc: &DocumentCore) -> [(f64, f64); 3] {
    let svg = doc.render_page_svg_native(0).unwrap();
    let at = svg.find("<image").expect("그림");
    let mut stack: Vec<Matrix> = Vec::new();
    let mut rest = &svg[..at];
    while let Some(i) = rest.find('<') {
        rest = &rest[i..];
        let end = rest.find('>').unwrap();
        let tag = &rest[..=end];
        if tag.starts_with("<g") && !tag.ends_with("/>") {
            stack.push(
                tag.split_once(" transform=\"")
                    .map(|(_, t)| parse_transform(t.split('"').next().unwrap()))
                    .unwrap_or([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]),
            );
        } else if tag.starts_with("</g") {
            stack.pop();
        }
        rest = &rest[end + 1..];
    }
    let m = stack.into_iter().fold([1.0, 0.0, 0.0, 1.0, 0.0, 0.0], mul);
    let tag = &svg[at..at + svg[at..].find('>').unwrap()];
    let (x, y) = (attr(tag, "x").unwrap(), attr(tag, "y").unwrap());
    let (w, h) = (attr(tag, "width").unwrap(), attr(tag, "height").unwrap());
    let apply = |px: f64, py: f64| (m[0] * px + m[2] * py + m[4], m[1] * px + m[3] * py + m[5]);
    [apply(x, y), apply(x + w, y), apply(x, y + h)]
}

fn parse(text: &str) -> Value {
    serde_json::from_str(text).unwrap()
}

/// 떠 있는 그림 하나와 사각형 하나를 두고 그림에 `props`를 준 문서.
fn scene(props: Value) -> DocumentCore {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "앞쪽 가나다 뒤쪽").unwrap();
    let picture = parse(
        &doc.insert_picture_native(
            0,
            0,
            2,
            &[],
            include_bytes!("../../assets/logo/logo-32.png"),
            7500,
            6000,
            32,
            32,
            "png",
            "묶을 그림",
            Some(15000),
            Some(15000),
        )
        .unwrap(),
    )["controlIdx"]
        .as_u64()
        .unwrap() as usize;
    let mut picture_props = json!({"treatAsChar": false, "textWrap": "InFrontOfText"});
    picture_props
        .as_object_mut()
        .unwrap()
        .extend(props.as_object().unwrap().clone());
    doc.set_picture_properties_native(0, 0, picture, &picture_props.to_string())
        .unwrap();
    doc.create_shape_control_native(
        0,
        0,
        2,
        4500,
        3000,
        30000,
        15000,
        false,
        "InFrontOfText",
        "rectangle",
        false,
        false,
        &[],
    )
    .unwrap();
    doc
}

fn assert_close(label: &str, a: [(f64, f64); 3], b: [(f64, f64); 3]) {
    for (p, q) in a.iter().zip(&b) {
        assert!(
            (p.0 - q.0).abs() < 1.0 && (p.1 - q.1).abs() < 1.0,
            "{label}: 점 {a:?} → {b:?}"
        );
    }
}

#[test]
fn grouping_keeps_rotated_flipped_and_resized_pictures_drawn_in_place() {
    for props in [
        json!({"rotationAngle": 30}),
        json!({"horzFlip": true}),
        json!({"vertFlip": true}),
        json!({"horzFlip": true, "rotationAngle": 40}),
        json!({"width": 9000, "height": 5000}),
        json!({"width": 9000, "rotationAngle": 20, "vertFlip": true}),
    ] {
        let mut doc = scene(props.clone());
        let before = picture_corners(&doc);
        let targets: Vec<_> = doc.document().sections[0].paragraphs[0]
            .controls
            .iter()
            .enumerate()
            .filter(|(_, c)| matches!(c, Control::Picture(_) | Control::Shape(_)))
            .map(|(ci, _)| (0, ci))
            .collect();
        assert_eq!(targets.len(), 2);
        doc.group_shapes_native(0, &targets).unwrap();
        assert_close(&format!("{props} 묶은 직후"), before, picture_corners(&doc));
        let hwp = DocumentCore::from_bytes(&doc.export_hwp_native().unwrap()).unwrap();
        assert_close(&format!("{props} HWP"), before, picture_corners(&hwp));
        let hwpx = DocumentCore::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
        assert_close(&format!("{props} HWPX"), before, picture_corners(&hwpx));
    }
}

/// 렌더 트리의 첫 경로(호)의 시작·끝·중심 점(쪽 px). 경로가 변환을 가지면 그 변환으로 옮긴다.
fn arc_points(doc: &DocumentCore) -> [(f64, f64); 3] {
    fn find(node: &RenderNode) -> Option<&RenderNode> {
        if matches!(node.node_type, RenderNodeType::Path(_)) {
            return Some(node);
        }
        node.children.iter().find_map(find)
    }
    let tree = doc.build_page_render_tree(0).unwrap();
    let node = find(&tree.root).expect("호 경로");
    let RenderNodeType::Path(path) = &node.node_type else {
        unreachable!()
    };
    let m = if path.transform.has_transform() {
        path.transform.matrix_about(node.bbox)
    } else {
        [1.0, 0.0, 0.0, 1.0, 0.0, 0.0]
    };
    let apply = |(x, y): (f64, f64)| (m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]);
    let point = |command: &PathCommand| match *command {
        PathCommand::MoveTo(x, y)
        | PathCommand::LineTo(x, y)
        | PathCommand::CurveTo(_, _, _, _, x, y)
        | PathCommand::ArcTo(_, _, _, _, _, x, y) => apply((x, y)),
        PathCommand::ClosePath => panic!("점이 없는 명령"),
    };
    let commands = &path.commands;
    // 부채꼴: 시작 이동, 호(하나 또는 베지어 여럿), 중심으로 선, 닫기.
    let n = commands.len();
    [
        point(&commands[0]),
        point(&commands[n - 3]),
        point(&commands[n - 2]),
    ]
}

#[test]
fn grouping_keeps_rotated_and_flipped_arcs_drawn_in_place() {
    for props in [
        json!({"rotationAngle": 30}),
        json!({"horzFlip": true}),
        json!({"vertFlip": true, "rotationAngle": 40}),
        json!({"width": 12000, "rotationAngle": 20}),
    ] {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().unwrap();
        doc.insert_text_native(0, 0, 0, "앞쪽 가나다 뒤쪽").unwrap();
        for (kind, x) in [("arc", 15000), ("rectangle", 40000)] {
            doc.create_shape_control_native(
                0,
                0,
                2,
                9000,
                4500,
                x,
                20000,
                false,
                "InFrontOfText",
                kind,
                false,
                false,
                &[],
            )
            .unwrap();
        }
        let controls = &doc.document().sections[0].paragraphs[0].controls;
        let arc = controls
            .iter()
            .position(|c| matches!(c, Control::Shape(s) if s.common().horizontal_offset == 15000))
            .unwrap();
        let mut patch = props.clone();
        patch["arcType"] = json!(1);
        doc.set_shape_properties_native(0, 0, arc, &patch.to_string())
            .unwrap();
        let before = arc_points(&doc);
        let targets: Vec<_> = doc.document().sections[0].paragraphs[0]
            .controls
            .iter()
            .enumerate()
            .filter(|(_, c)| matches!(c, Control::Shape(_)))
            .map(|(ci, _)| (0, ci))
            .collect();
        doc.group_shapes_native(0, &targets).unwrap();
        assert_close(&format!("{props} 호 묶은 직후"), before, arc_points(&doc));
        let hwp = DocumentCore::from_bytes(&doc.export_hwp_native().unwrap()).unwrap();
        assert_close(&format!("{props} 호 HWP"), before, arc_points(&hwp));
        let hwpx = DocumentCore::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
        assert_close(&format!("{props} 호 HWPX"), before, arc_points(&hwpx));
    }
}
