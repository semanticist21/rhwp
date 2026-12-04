//! 관계형. 돌린 글상자를 글이 넘친 채 묶어도 두 글상자의 글이 모두 그려지고, 풀면 되돌아오는지 본다.
//!
//! 입력 `tests/fixtures/group_turned_textbox/`: 한컴 12.30 Mac(2026-12-04)이 저장한 글상자 두 개
//! (왼쪽 (12000, 14000), 오른쪽 (38000, 14000), 14000×7000, 바깥 여백 0). `tNN-un`은 왼쪽을 NN도 돌린 뒤
//! 글을 넘치게 쳐 저장한 것, `tNN-g`는 이어서 둘을 묶은 것, `tNN-ug`는 묶은 뒤 바로 푼 것이다.
//! `rNN`은 왼쪽 글상자가 넘친 글로 자란 뒤에 돌린 것이고, `lkr`은 두 글상자를 연결하고 오른쪽을 30도 돌린
//! 뒤 글을 넘치게 친 것이다. `e30-un`은 우리가 만든 넘치는 타원 셋(0·30·90도)과 다각형이고, `e30-g`는 한컴에서
//! 그 타원 셋을 묶은 것이다.
//!
//! 한컴은 돌린 글상자의 글을 돌리지 않고 돌린 외곽의 외접 상자에 똑바로 앉힌다. 글이 넘치면 위 변을 둔 채
//! 외곽을 쪽 세로로 늘이고, 묶을 때 그 늘임을 자식 크기 행렬에 새긴다. 전에는 글을 도형과 함께 돌려
//! 잘랐고, 묶음 안의 돌린 글상자에는 글을 그리지 않았으며, 늘임을 저장하지 않아 한컴이 넘친 글을 잘랐다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::shape::{ShapeComponentAttr, ShapeObject};
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

fn load(name: &str) -> DocumentCore {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/group_turned_textbox")
        .join(name);
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    DocumentCore::from_bytes(&bytes).unwrap_or_else(|e| panic!("parse: {e:?}"))
}

/// 구역 0의 도형과 (문단, 컨트롤) 자리.
fn shapes(core: &DocumentCore) -> Vec<((usize, usize), &ShapeObject)> {
    let paras = &core.document().sections[0].paragraphs;
    paras
        .iter()
        .enumerate()
        .flat_map(|(p, para)| {
            para.controls
                .iter()
                .enumerate()
                .filter_map(move |(c, control)| match control {
                    Control::Shape(shape) => Some(((p, c), shape.as_ref())),
                    _ => None,
                })
        })
        .collect()
}

fn at(core: &DocumentCore) -> Vec<(usize, usize)> {
    shapes(core).into_iter().map(|(at, _)| at).collect()
}

/// 원본 좌표의 네 모서리가 놓이는 자리(묶음 좌표계, HWPUNIT).
fn corners(sa: &ShapeComponentAttr) -> Vec<(i64, i64)> {
    let (w, h) = (f64::from(sa.original_width), f64::from(sa.original_height));
    [(0.0, 0.0), (w, 0.0), (w, h), (0.0, h)]
        .map(|(x, y)| {
            (
                (sa.render_sx * x + sa.render_b * y + sa.render_tx).round() as i64,
                (sa.render_c * x + sa.render_sy * y + sa.render_ty).round() as i64,
            )
        })
        .to_vec()
}

/// 묶음 하나의 (자리, 크기, 글상자마다 네 모서리).
fn group(core: &DocumentCore) -> (Vec<i64>, Vec<Vec<(i64, i64)>>) {
    let shapes = shapes(core);
    let Some(ShapeObject::Group(group)) = shapes
        .iter()
        .map(|(_, shape)| *shape)
        .find(|shape| matches!(shape, ShapeObject::Group(_)))
    else {
        panic!("묶음이 없다");
    };
    let c = &group.common;
    (
        [c.horizontal_offset, c.vertical_offset, c.width, c.height]
            .map(i64::from)
            .to_vec(),
        group
            .children
            .iter()
            .map(|child| corners(child.shape_attr()))
            .collect(),
    )
}

/// 최상위 글상자마다 (자리, 틀 크기, 현재 크기, 행렬이 옮긴 네 모서리). 왼쪽 글상자부터.
fn frames(core: &DocumentCore) -> Vec<i64> {
    let mut frames: Vec<Vec<i64>> = shapes(core)
        .into_iter()
        .map(|(_, shape)| {
            let (c, sa) = (shape.common(), shape.shape_attr());
            [
                c.horizontal_offset,
                c.vertical_offset,
                c.width,
                c.height,
                sa.current_width,
                sa.current_height,
            ]
            .map(i64::from)
            .into_iter()
            .chain(corners(sa).into_iter().flat_map(|(x, y)| [x, y]))
            .collect()
        })
        .collect();
    frames.sort();
    frames.concat()
}

fn assert_near(got: &[i64], want: &[i64], label: &str) {
    assert_eq!(got.len(), want.len(), "{label}: {got:?} / {want:?}");
    assert!(
        got.iter().zip(want).all(|(a, b)| (a - b).abs() <= 30),
        "{label}: {got:?} / {want:?}"
    );
}

fn assert_group_like(got: &DocumentCore, want: &DocumentCore, label: &str) {
    let (got, want) = (group(got), group(want));
    assert_near(&got.0, &want.0, &format!("{label} 묶음 틀"));
    let flat = |boxes: &[Vec<(i64, i64)>]| -> Vec<i64> {
        boxes.iter().flatten().flat_map(|&(x, y)| [x, y]).collect()
    };
    assert_near(
        &flat(&got.1),
        &flat(&want.1),
        &format!("{label} 글상자 모서리"),
    );
}

/// 쪽 1에 그려진 글: (글, 왼쪽, 위, 조상 중에 돌린 사각형이 있는가).
fn texts(core: &DocumentCore) -> Vec<(String, i64, i64, bool)> {
    fn walk(node: &RenderNode, turned: bool, out: &mut Vec<(String, i64, i64, bool)>) {
        let turned = turned
            || matches!(&node.node_type, RenderNodeType::Rectangle(r)
                if r.transform.has_transform() || r.transform.skew.is_some());
        if let RenderNodeType::TextRun(run) = &node.node_type {
            if !run.text.trim().is_empty() {
                let at = (node.bbox.x.round() as i64, node.bbox.y.round() as i64);
                out.push((run.text.clone(), at.0, at.1, turned));
            }
        }
        for child in &node.children {
            walk(child, turned, out);
        }
    }
    let tree = core.build_page_render_tree(0).expect("쪽");
    let mut out = Vec::new();
    walk(&tree.root, false, &mut out);
    out.sort();
    out
}

fn assert_texts_like(got: &DocumentCore, want: &DocumentCore, label: &str) {
    let (got, want) = (texts(got), texts(want));
    assert!(!want.is_empty(), "{label}: 글이 없다");
    assert_eq!(got.len(), want.len(), "{label}: {got:?} / {want:?}");
    for (g, w) in got.iter().zip(&want) {
        assert!(
            g.0 == w.0 && (g.1 - w.1).abs() <= 1 && (g.2 - w.2).abs() <= 1 && !g.3 && !w.3,
            "{label}: {g:?} / {w:?}"
        );
    }
}

/// 돌린 뒤 넘친 글(t30, t90), 넘친 뒤 돌린 글상자(r30, r90), 연결된 글상자(lkr).
const CASES: [&str; 5] = ["t30", "t90", "r30", "r90", "lkr"];

#[test]
fn turned_text_boxes_group_like_hancom_and_keep_all_text_upright() {
    for name in CASES {
        let before = load(&format!("{name}-un.hwp"));
        let hancom = load(&format!("{name}-g.hwp"));
        assert_texts_like(&hancom, &before, &format!("{name} 한컴 묶음"));

        if name == "t30" {
            let hwpx = load("t30-g.hwpx");
            assert_group_like(&hwpx, &hancom, "t30 한컴 hwpx");
            assert_texts_like(&hwpx, &before, "t30 한컴 hwpx");
        }

        let mut doc = load(&format!("{name}-un.hwp"));
        let boxes = at(&doc);
        assert_eq!(boxes.len(), 2, "{name}: 글상자 두 개");
        doc.group_shapes_native(0, &boxes).unwrap();
        assert_group_like(&doc, &hancom, name);
        assert_texts_like(&doc, &before, &format!("{name} 묶음"));
        for (format, bytes) in [
            ("hwp", doc.export_hwp_native().unwrap()),
            ("hwpx", doc.export_hwpx_native().unwrap()),
        ] {
            let again = DocumentCore::from_bytes(&bytes).unwrap();
            assert_group_like(&again, &hancom, &format!("{name} {format}"));
            assert_texts_like(&again, &before, &format!("{name} {format}"));
        }
    }
}

#[test]
fn ungrouping_and_undo_restore_turned_text_boxes() {
    for name in CASES {
        for file in ["un", "g"] {
            let before = load(&format!("{name}-un.hwp"));
            let mut doc = load(&format!("{name}-{file}.hwp"));
            if file == "un" {
                let boxes = at(&doc);
                let snapshot = doc.save_snapshot_native();
                doc.group_shapes_native(0, &boxes).unwrap();
                doc.restore_snapshot_native(snapshot).unwrap();
                assert_eq!(at(&doc), boxes, "{name} 되돌린 글상자");
                assert_texts_like(&doc, &before, &format!("{name} 되돌림"));
                doc.group_shapes_native(0, &boxes).unwrap();
            }
            let (p, c) = at(&doc)[0];
            doc.ungroup_shape_native(0, p, c).unwrap();
            assert_texts_like(&doc, &before, &format!("{name}-{file} 풀기"));
            if name == "t30" {
                assert_near(
                    &frames(&doc),
                    &frames(&load("t30-ug.hwp")),
                    &format!("{name}-{file} 풀린 글상자"),
                );
            }
            // 풀린 글상자를 다시 묶어도 같은 묶음이다.
            let boxes = at(&doc);
            doc.group_shapes_native(0, &boxes).unwrap();
            assert_group_like(
                &doc,
                &load(&format!("{name}-g.hwp")),
                &format!("{name}-{file} 다시 묶기"),
            );
        }
    }
}

fn number(json: &str, key: &str) -> usize {
    let v: serde_json::Value = serde_json::from_str(json).unwrap();
    v[key].as_u64().unwrap() as usize
}

/// 바깥 여백 0인 글상자 두 개. 왼쪽에 넘치는 글을 넣는다.
fn overflowing() -> (DocumentCore, Vec<(usize, usize)>) {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    let mut boxes: Vec<(usize, usize)> = Vec::new();
    for x in [12000, 38000] {
        let r = doc
            .create_shape_control_native(
                0,
                0,
                0,
                14000,
                7000,
                x,
                14000,
                false,
                "InFrontOfText",
                "textbox",
                false,
                false,
                &[],
            )
            .unwrap();
        let at = (number(&r, "paraIdx"), number(&r, "controlIdx"));
        // 뒤 글상자가 앞 글상자 컨트롤 앞에 들어가면 앞 번호가 밀린다.
        for b in boxes.iter_mut() {
            if b.0 == at.0 && at.1 <= b.1 {
                b.1 += 1;
            }
        }
        doc.set_shape_properties_native(
            0,
            at.0,
            at.1,
            r#"{"outerMarginLeft":0,"outerMarginRight":0,"outerMarginTop":0,"outerMarginBottom":0}"#,
        )
        .unwrap();
        boxes.push(at);
    }
    let left = boxes[0];
    doc.insert_text_in_cell_by_path(
        0,
        left.0,
        &[(left.1, 0, 0)],
        0,
        &format!("{}왼쪽 글상자", "가나다라마바사 ".repeat(20)),
    )
    .unwrap();
    (doc, boxes)
}

/// 그려진 글을 순서대로 이은 것(빈칸 제외).
fn all_text(core: &DocumentCore) -> String {
    let mut runs = texts(core);
    runs.sort_by_key(|(_, x, y, _)| (*x > 400, *y, *x));
    runs.iter()
        .flat_map(|(text, ..)| text.chars())
        .filter(|ch| !ch.is_whitespace())
        .collect()
}

#[test]
fn turning_a_grown_text_box_keeps_its_grown_height_like_hancom() {
    // 한컴: 14000×7000이 19166으로 자란 상자를 90도 돌리면 틀이 19166×14000, 30도면 21708×23598.
    for angle in [90, 30, 200] {
        let (mut doc, boxes) = overflowing();
        let (p, c) = boxes[0];
        let want = all_text(&doc);
        doc.set_shape_properties_native(0, p, c, &format!(r#"{{"rotationAngle":{angle}}}"#))
            .unwrap();
        let shapes = shapes(&doc);
        let shape = shapes.iter().find(|(at, _)| *at == boxes[0]).unwrap().1;
        let sa = shape.shape_attr();
        assert!(sa.current_height > 14000, "{angle}: 자란 높이를 굳힌다");
        let (sin, cos) = f64::from(angle).to_radians().sin_cos();
        let (w, h) = (f64::from(sa.current_width), f64::from(sa.current_height));
        assert_near(
            &[
                i64::from(shape.common().width),
                i64::from(shape.common().height),
            ],
            &[
                (w * cos.abs() + h * sin.abs()) as i64,
                (w * sin.abs() + h * cos.abs()) as i64,
            ],
            &format!("{angle} 틀"),
        );
        assert_eq!(all_text(&doc), want, "{angle}: 글");
        assert!(texts(&doc).iter().all(|t| !t.3), "{angle}: 똑바로 선 글");
        doc.group_shapes_native(0, &boxes).unwrap();
        assert_eq!(all_text(&doc), want, "{angle}: 묶은 글");
    }
}

#[test]
fn a_linked_chain_in_a_group_flows_through_turned_boxes() {
    for (first, last) in [(0, 30), (90, 0), (30, 30)] {
        let (mut doc, boxes) = overflowing();
        let want = all_text(&doc);
        doc.link_text_boxes_native(0, boxes[0], boxes[1], false)
            .unwrap();
        for (&(p, c), angle) in boxes.iter().zip([first, last]) {
            doc.set_shape_properties_native(0, p, c, &format!(r#"{{"rotationAngle":{angle}}}"#))
                .unwrap();
        }
        let label = format!("{first}/{last}");
        assert_eq!(all_text(&doc), want, "{label}: 연결된 글");
        doc.group_shapes_native(0, &boxes).unwrap();
        assert_eq!(all_text(&doc), want, "{label}: 묶은 글");
        let saved = DocumentCore::from_bytes(&doc.export_hwp_native().unwrap()).unwrap();
        assert_eq!(all_text(&saved), want, "{label}: 다시 연 글");
        let (p, c) = at(&doc)[0];
        doc.ungroup_shape_native(0, p, c).unwrap();
        assert_eq!(all_text(&doc), want, "{label}: 푼 글");
    }
}

#[test]
fn text_in_turned_ellipses_and_polygons_stays_upright_and_groups_like_hancom() {
    let hancom = load("e30-g.hwp");
    let mut doc = load("e30-un.hwp");
    assert_texts_like(&doc, &hancom, "타원·다각형");
    let ellipses: Vec<_> = shapes(&doc)
        .into_iter()
        .filter(|(_, shape)| matches!(shape, ShapeObject::Ellipse(_)))
        .map(|(at, _)| at)
        .collect();
    assert_eq!(ellipses.len(), 3);
    doc.group_shapes_native(0, &ellipses).unwrap();
    assert_group_like(&doc, &hancom, "타원");
    assert_texts_like(&doc, &hancom, "묶은 타원");
}

/// 그린 글줄 수.
fn rows(core: &DocumentCore) -> usize {
    let mut tops: Vec<i64> = texts(core).into_iter().map(|t| t.2).collect();
    tops.sort();
    tops.dedup();
    tops.len()
}

#[test]
fn resizing_a_text_box_rewraps_text_that_already_fits() {
    let (mut doc, boxes) = overflowing();
    let (p, c) = boxes[0];
    assert_eq!(rows(&doc), 12);
    // 한컴: 폭을 두 배로 늘리면 들어맞던 글도 새 폭으로 나눈다.
    doc.set_shape_properties_native(0, p, c, r#"{"width":28000,"height":30000}"#)
        .unwrap();
    let wide = rows(&doc);
    assert!(wide <= 6, "{wide}줄");
    doc.set_shape_properties_native(0, p, c, r#"{"width":14000}"#)
        .unwrap();
    assert_eq!(rows(&doc), 12);
    // 여백도 줄 길이를 바꾼다.
    doc.set_shape_properties_native(0, p, c, r#"{"tbMarginLeft":4000}"#)
        .unwrap();
    assert!(rows(&doc) > 12);
    // 묶음을 늘려도 안의 글상자마다 다시 나눈다.
    let (mut doc, boxes) = overflowing();
    doc.group_shapes_native(0, &boxes).unwrap();
    let (p, c) = at(&doc)[0];
    let width = shapes(&doc)[0].1.common().width * 2;
    doc.set_shape_properties_native(0, p, c, &format!(r#"{{"width":{width}}}"#))
        .unwrap();
    assert_eq!(rows(&doc), wide);
}

#[test]
fn turning_a_grown_text_box_in_a_cell_keeps_its_grown_height_like_hancom() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    let table = doc.create_table_native(0, 0, 0, 1, 1).unwrap();
    let (p, t) = (number(&table, "paraIdx"), number(&table, "controlIdx"));
    let made = doc
        .create_shape_control_by_path_native(
            0,
            p,
            &[(t, 0, 0)],
            0,
            (14000, 7000),
            (5000, 3000),
            false,
            "InFrontOfText",
            "textbox",
            (false, false),
            &[],
            None,
        )
        .unwrap();
    let c = number(&made, "controlIdx");
    doc.insert_text_in_cell_by_path(
        0,
        p,
        &[(t, 0, 0), (c, 0, 0)],
        0,
        &format!("{}끝", "가나다라마바사 ".repeat(20)),
    )
    .unwrap();
    let want = all_text(&doc);
    assert!(want.ends_with('끝'), "칸 안 글상자도 글만큼 자란다: {want}");
    let path = format!(r#"[{{"controlIndex":{t},"cellIndex":0,"cellParaIndex":0}}]"#);
    doc.set_cell_shape_properties_by_path_native(0, p, &path, c, r#"{"rotationAngle":90}"#)
        .unwrap();
    // 한컴: 19166으로 자란 상자를 돌리면 틀이 19166×14000이다.
    let paras = &doc.document().sections[0].paragraphs;
    let Control::Table(table) = &paras[p].controls[t] else {
        panic!("표가 아니다");
    };
    let Control::Shape(shape) = &table.cells[0].paragraphs[0].controls[c] else {
        panic!("도형이 아니다");
    };
    let common = shape.common();
    assert_near(
        &[i64::from(common.width), i64::from(common.height)],
        &[19166, 14000],
        "틀",
    );
    assert_eq!(all_text(&doc), want, "돌린 글");
}

#[test]
fn a_slanted_stretched_outline_keeps_an_even_border() {
    // 한컴은 점만 기울이고 선은 고른 굵기로 긋는다.
    let mut doc = load("t30-un.hwp");
    let (p, c) = shapes(&doc)
        .into_iter()
        .find(|(_, shape)| shape.shape_attr().rotation_angle == 30)
        .unwrap()
        .0;
    doc.set_shape_properties_native(0, p, c, r#"{"borderWidth":1400}"#)
        .unwrap();
    let svg = doc.render_page_svg_native(0).unwrap();
    let border = svg
        .lines()
        .find(|line| line.contains("stroke-width=\"18."))
        .expect("굵은 변");
    // 변환 묶음 안의 <rect>로 그으면 선 굵기도 기운다.
    assert!(border.trim_start().starts_with("<path"), "{border}");
}

/// 최상위 도형마다 (`placed`면 왼쪽과 위), 너비, 높이, 틀 안의 네 모서리.
fn outlines(core: &DocumentCore, placed: bool) -> Vec<i64> {
    let mut found: Vec<Vec<i64>> = shapes(core)
        .into_iter()
        // 앱은 돌린 직선의 크기 칸을 잠그므로 직선은 견주지 않는다.
        .filter(|(_, shape)| !matches!(shape, ShapeObject::Line(_)))
        .map(|(_, shape)| {
            let (c, sa) = (shape.common(), shape.shape_attr());
            [c.horizontal_offset, c.vertical_offset, c.width, c.height]
                [if placed { 0 } else { 2 }..]
                .iter()
                .map(|&v| i64::from(v as i32))
                .chain(corners(sa).into_iter().flat_map(|(x, y)| [x, y]))
                .collect()
        })
        .collect();
    found.sort();
    found.concat()
}

/// 쪽 1에 그린 도형 외곽마다의 외접 상자(px). 기울인 외곽은 쪽 행렬로 옮긴다.
fn drawn(core: &DocumentCore) -> Vec<Vec<i64>> {
    fn walk(node: &RenderNode, out: &mut Vec<Vec<i64>>) {
        let transform = match &node.node_type {
            RenderNodeType::Rectangle(r) if r.control_index.is_some() => Some(r.transform),
            RenderNodeType::Ellipse(e) => Some(e.transform),
            RenderNodeType::Path(p) => Some(p.transform),
            _ => None,
        };
        if let Some(transform) = transform {
            let b = node.bbox;
            let [a, c, b2, d, e, f] = transform
                .paint_skew(b)
                .unwrap_or_else(|| transform.matrix_about(b));
            let mut points = [(0.0, 0.0), (1.0, 0.0), (1.0, 1.0), (0.0, 1.0)].map(|(u, v)| {
                let (x, y) = (b.x + u * b.width, b.y + v * b.height);
                (
                    (a * x + b2 * y + e).round() as i64,
                    (c * x + d * y + f).round() as i64,
                )
            });
            points.sort();
            out.push(points.iter().flat_map(|&(x, y)| [x, y]).collect());
        }
        for child in &node.children {
            walk(child, out);
        }
    }
    let mut out = Vec::new();
    walk(&core.build_page_render_tree(0).expect("쪽").root, &mut out);
    out.sort();
    out
}

/// 입력 `size*-un`은 우리가 만든 돌린 도형이고, `size-w`는 한컴 배치 창에서 모두 너비를 40mm로, `size2-h`는 왼쪽
/// 위 글상자의 높이를 30mm로, `size2-90`은 90도 글상자의 너비를 50mm로 바꿔 저장한 것이다. `size-turned`는 이어서
/// `size-w`의 사각형을 60도, 글상자를 0도, 타원을 90도로 돌린 것이다.
#[test]
fn resizing_a_turned_shape_fits_its_outline_to_the_frame_like_hancom() {
    let number = |core: &DocumentCore, x: i32, y: i32| {
        *shapes(core)
            .iter()
            .find(|(_, s)| {
                let c = s.common();
                (c.horizontal_offset as i32, c.vertical_offset as i32) == (x, y)
            })
            .map(|(at, _)| at)
            .unwrap_or_else(|| panic!("({x}, {y})에 도형이 없다"))
    };
    let edit = |core: &mut DocumentCore, (p, c): (usize, usize), props: &str| {
        core.set_shape_properties_native(0, p, c, props).unwrap();
    };
    let mut core = load("size-un.hwp");
    for at in at(&core) {
        edit(&mut core, at, r#"{"width":11338}"#);
    }
    let want = load("size-w.hwp");
    assert_near(&outlines(&core, true), &outlines(&want, true), "너비");
    assert_texts_like(&core, &want, "너비");
    let same_drawing = |got: &DocumentCore, want: &DocumentCore, label: &str| {
        let (got, want) = (drawn(got), drawn(want));
        assert_eq!(got.len(), want.len(), "{label}");
        for (got, want) in got.iter().zip(&want) {
            assert!(
                got.iter().zip(want).all(|(a, b)| (a - b).abs() <= 1),
                "{label}: {got:?} / {want:?}"
            );
        }
    };
    same_drawing(&core, &want, "너비");
    // 저장하고 다시 열어도 같다.
    let saved = DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
    same_drawing(&saved, &want, "다시 연 너비");
    let saved = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    same_drawing(&saved, &want, "다시 연 HWPX 너비");

    // 기울인 도형은 그 모양째 돈다. 한컴 배치 창은 틀의 왼쪽 위를 두고 돌려 자리는 견주지 않는다.
    for (place, angle) in [
        ((8755, 6853), 60),
        ((29755, 42853), 0),
        ((29755, 6853), 90),
        ((8755, 42853), 0),
    ] {
        let at = number(&core, place.0, place.1);
        edit(&mut core, at, &format!(r#"{{"rotationAngle":{angle}}}"#));
    }
    let want = load("size-turned.hwp");
    assert_near(&outlines(&core, false), &outlines(&want, false), "회전");

    for (name, place, props) in [
        ("size2-h.hwp", (6755, 5853), r#"{"height":8503}"#),
        ("size2-90.hwp", (11000, 37000), r#"{"width":14173}"#),
    ] {
        let mut core = load("size2-un.hwp");
        let at = number(&core, place.0, place.1);
        edit(&mut core, at, props);
        let want = load(name);
        assert_near(&outlines(&core, true), &outlines(&want, true), name);
        same_drawing(&core, &want, name);
        assert_texts_like(&core, &want, name);
    }
}
