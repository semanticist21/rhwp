//! 묶음 그림자. 한컴 12.30의 개체 모양 붙이기는 묶음 속 도형 모두(안쪽 묶음·직선·글상자까지)의 그림자를 바꾸고
//! 선·채우기와 묶음 속 그림은 그대로 둔다. 묶음에서 복사할 때는 구성원의 그림자가 모두 같아야 그림자를 준다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::model::shape::{DrawingObjAttr, ShapeObject};
use rhwp::wasm_api::HwpDocument;
use serde_json::{json, Value};

type Shadow = (u32, u32, i32, i32, u8);

/// 한컴 12.30이 저장한 문서. 앞의 사각형 모양(그림자 1·파랑·500·500)을 사각형·글상자·그림 묶음에 붙인 뒤다.
const HANCOM: [&[u8]; 2] = [
    include_bytes!("../fixtures/group_shadow/pasted.hwpx"),
    include_bytes!("../fixtures/group_shadow/pasted.hwp"),
];
const BLUE: Shadow = (1, 0xff0000, 500, 500, 0);
const RED: Shadow = (4, 0x0000ff, 700, 300, 64);

fn props(doc: &HwpDocument, control: usize) -> Value {
    serde_json::from_str(&doc.get_shape_properties_native(0, 0, control).unwrap()).unwrap()
}

fn shape(doc: &HwpDocument, control: usize) -> &ShapeObject {
    match &doc.document().sections[0].paragraphs[0].controls[control] {
        Control::Shape(shape) => shape,
        other => panic!("{other:?}"),
    }
}

fn members<'a>(shape: &'a ShapeObject, out: &mut Vec<&'a DrawingObjAttr>) {
    match shape {
        ShapeObject::Group(g) => g.children.iter().for_each(|c| members(c, out)),
        s => out.extend(s.drawing()),
    }
}

fn shadows(doc: &HwpDocument, control: usize) -> Vec<Shadow> {
    let mut out = Vec::new();
    members(shape(doc, control), &mut out);
    out.iter()
        .map(|d| {
            (
                d.shadow_type,
                d.shadow_color,
                d.shadow_offset_x,
                d.shadow_offset_y,
                d.shadow_alpha,
            )
        })
        .collect()
}

fn bag((kind, color, x, y, alpha): Shadow) -> String {
    json!({"shadowType":kind,"shadowColor":color,"shadowOffsetX":x,"shadowOffsetY":y,"shadowAlpha":alpha})
        .to_string()
}

/// (문서, 묶음 컨트롤 번호들)
fn open(bytes: &[u8]) -> (HwpDocument, Vec<usize>) {
    let doc = HwpDocument::from_bytes(bytes).unwrap();
    let groups = doc.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .enumerate()
        .filter(
            |(_, c)| matches!(c, Control::Shape(s) if matches!(s.as_ref(), ShapeObject::Group(_))),
        )
        .map(|(i, _)| i)
        .collect();
    (doc, groups)
}

#[test]
fn a_group_reports_the_shadow_its_members_share() {
    for bytes in HANCOM {
        let (doc, groups) = open(bytes);
        // 차례로: 붙인 묶음, 서로 다른 그림자, 없음과 파랑, 빨강 둘, 안쪽 묶음의 빨강 둘
        let shared: Vec<_> = groups
            .iter()
            .map(|&g| {
                let p = props(&doc, g);
                (
                    p["shadowMembers"].as_u64().unwrap(),
                    p["shadowType"].as_u64(),
                )
            })
            .collect();
        assert_eq!(
            shared,
            [
                (2, Some(1)),
                (2, None),
                (2, None),
                (2, Some(4)),
                (2, Some(4))
            ]
        );
        assert_eq!(shadows(&doc, groups[0]), [BLUE, BLUE]);
    }
}

#[test]
fn a_group_shadow_reaches_nested_members_and_survives_both_formats() {
    for bytes in HANCOM {
        let (mut doc, groups) = open(bytes);
        for &group in &groups {
            let kept = |doc: &HwpDocument| {
                let mut all = Vec::new();
                members(shape(doc, group), &mut all);
                all.iter()
                    .map(|d| format!("{:?} {:?}", d.border_line, d.fill))
                    .collect::<Vec<_>>()
            };
            let (style, frame) = (kept(&doc), props(&doc, group)["width"].clone());
            let before = shadows(&doc, group);
            let undo = doc.save_snapshot();
            let done = doc
                .set_shape_properties_native(0, 0, group, &bag((4, 0x112233, -300, 250, 128)))
                .unwrap();
            assert_eq!(serde_json::from_str::<Value>(&done).unwrap()["ok"], true);
            let expected = vec![(4, 0x112233, -300, 250, 128); before.len()];
            assert_eq!(shadows(&doc, group), expected);
            assert_eq!(kept(&doc), style, "선과 채우기는 그대로다");
            assert_eq!(props(&doc, group)["width"], frame);
            assert_eq!(props(&doc, group)["shadowColor"], 0x112233);
            for saved in [
                doc.export_hwp_native().unwrap(),
                doc.export_hwpx_native().unwrap(),
            ] {
                assert_eq!(
                    shadows(&HwpDocument::from_bytes(&saved).unwrap(), group),
                    expected
                );
            }
            doc.restore_snapshot_native(undo).unwrap();
            assert_eq!(shadows(&doc, group), before);
        }
        // 그림자 종류 없음을 주면 지운다.
        doc.set_shape_properties_native(0, 0, groups[4], &bag((0, 0xb2b2b2, 0, 0, 0)))
            .unwrap();
        assert_eq!(shadows(&doc, groups[4]), [(0, 0xb2b2b2, 0, 0, 0); 2]);
    }
}

/// 도형 모양을 묶음에 붙인 결과가 한컴 저장본과 같다.
#[test]
fn pasting_a_shape_format_onto_a_group_matches_hancom() {
    for bytes in HANCOM {
        let (mut doc, groups) = open(bytes);
        doc.set_shape_properties_native(0, 0, groups[0], &bag(RED))
            .unwrap();
        assert_eq!(shadows(&doc, groups[0]), [RED, RED]);
        let source = props(&doc, groups[0] - 1);
        let format: serde_json::Map<_, _> = ["width", "height"]
            .into_iter()
            .chain([
                "shadowType",
                "shadowColor",
                "shadowOffsetX",
                "shadowOffsetY",
                "shadowAlpha",
            ])
            .map(|key| (key.to_string(), source[key].clone()))
            .collect();
        doc.set_shape_properties_native(0, 0, groups[0], &Value::Object(format).to_string())
            .unwrap();
        assert_eq!(shadows(&doc, groups[0]), [BLUE, BLUE]);
        let p = props(&doc, groups[0]);
        assert_eq!(
            (p["width"].as_u64(), p["height"].as_u64()),
            (Some(8000), Some(6000))
        );
    }
}

/// 그림뿐인 묶음은 그림자를 받을 도형이 없다. 성공이라 답하지 않고 문서도 바꾸지 않는다.
#[test]
fn a_group_without_shapes_refuses_a_shadow() {
    let mut png = Vec::new();
    png.extend_from_slice(&[0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]);
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    for x in [3000, 15000] {
        let made: Value = serde_json::from_str(
            &doc.insert_picture(0, 0, 0, "", &png, 7500, 7500, 1, 1, "png", "", None, None)
                .unwrap(),
        )
        .unwrap();
        let control = made["controlIdx"].as_u64().unwrap() as u32;
        let place = json!({"treatAsChar":false,"horzOffset":x,"vertOffset":5000,"textWrap":"InFrontOfText"});
        doc.set_picture_properties(0, 0, control, &place.to_string())
            .unwrap();
    }
    let pictures: Vec<_> = doc.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(c, Control::Picture(_)))
        .map(|(i, _)| (0, i))
        .collect();
    let made: Value =
        serde_json::from_str(&doc.group_shapes_native(0, &pictures).unwrap()).unwrap();
    let group = made["controlIdx"].as_u64().unwrap() as usize;
    let before = props(&doc, group);
    assert_eq!(before["shadowMembers"], 0);
    let mut format: Value = serde_json::from_str(&bag(BLUE)).unwrap();
    format["width"] = json!(9000);
    assert!(doc
        .set_shape_properties_native(0, 0, group, &format.to_string())
        .is_err());
    assert_eq!(props(&doc, group), before);
    // 조회한 값을 그대로 되먹이는 일은 막지 않는다.
    doc.set_shape_properties_native(0, 0, group, &before.to_string())
        .unwrap();
}
