//! 관계형 검사. 표 셀·머리말 문단 안 개체의 z 순서를 경로로 바꾸고(`changeShapeZOrderByPath`),
//! 머리말 문단 경로로 그림을 넣는다(`insertPictureInCell`). 시각 측정은 없다.
//!
//! 한컴 12.30(맥미니, 2026-12-01): 표 칸의 겹친 두 그림에서 위 그림을 고르고 순서 > 맨 뒤로(⇧↓)를 누르면
//! 아래로 간다. 칸 그림 zOrder를 0·5로 적은 HWPX를 열면 zOrder가 작은 그림을 아래에 그린다.
//! 한컴이 저장한 머리말 그림(문서 `caption-header-hancom.hwp`)은 머리말 문단에 글자처럼 놓인다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;

/// 1×1 PNG (투명 픽셀 하나).
const PNG: [u8; 65] = [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60,
    0x82,
];

fn blank() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core
}

/// 문단 목록의 그림·도형 z 순서(문단·컨트롤 차례).
fn z_orders(paragraphs: &[Paragraph]) -> Vec<i32> {
    paragraphs
        .iter()
        .flat_map(|p| &p.controls)
        .filter_map(|c| match c {
            Control::Picture(p) => Some(p.common.z_order),
            Control::Shape(s) => Some(s.common().z_order),
            _ => None,
        })
        .collect()
}

fn table_cell_paragraphs(core: &DocumentCore, para: usize, ctrl: usize) -> Vec<Paragraph> {
    match &core.document().sections[0].paragraphs[para].controls[ctrl] {
        Control::Table(t) => t.cells[0].paragraphs.clone(),
        _ => panic!("표가 아니다"),
    }
}

#[test]
fn table_cell_objects_change_z_order_inside_the_cell() {
    let mut core = blank();
    core.create_table_native(0, 0, 0, 1, 1).unwrap();
    let para = core.document().sections[0]
        .paragraphs
        .iter()
        .position(|p| p.controls.iter().any(|c| matches!(c, Control::Table(_))))
        .unwrap();
    let ctrl = core.document().sections[0].paragraphs[para]
        .controls
        .iter()
        .position(|c| matches!(c, Control::Table(_)))
        .unwrap();
    for _ in 0..3 {
        core.insert_picture_in_cell_native(
            0,
            para,
            0,
            &[(ctrl, 0, 0)],
            &PNG,
            3000,
            3000,
            1,
            1,
            "png",
            "",
            Some(0),
            Some(0),
        )
        .unwrap();
    }
    let path = format!(r#"[{{"controlIndex":{ctrl},"cellIndex":0,"cellParaIndex":0}}]"#);
    // 셋 다 z 1이면 문서 차례가 그리는 차례다. 맨 앞 그림을 맨 뒤로 보내면 그 그림만 가장 작아진다.
    let cell = |core: &DocumentCore| z_orders(&table_cell_paragraphs(core, para, ctrl));
    assert_eq!(cell(&core), [1, 1, 1]);
    let result = core
        .change_shape_z_order_by_path_native(0, para, &path, 2, "back")
        .unwrap();
    assert!(result.contains(r#""zOrder":0"#), "{result}");
    assert_eq!(cell(&core), [1, 1, 0]);
    // 이미 맨 뒤면 그대로 두고 moves를 주지 않는다.
    let same = core
        .change_shape_z_order_by_path_native(0, para, &path, 2, "back")
        .unwrap();
    assert!(!same.contains("moves"), "{same}");
    // 앞으로: 다른 z인 이웃과 맞바꾼다(z 0 ↔ 1).
    let forward = core
        .change_shape_z_order_by_path_native(0, para, &path, 2, "forward")
        .unwrap();
    assert!(forward.contains(r#""moves":[{"ppi":0,"ci":2,"before":0,"after":1},{"ppi":0,"ci":0,"before":1,"after":0}]"#), "{forward}");
    assert_eq!(cell(&core), [0, 1, 1]);
    // 맨 앞으로는 셀 안의 가장 큰 값보다 하나 크게 둔다.
    core.change_shape_z_order_by_path_native(0, para, &path, 0, "front")
        .unwrap();
    assert_eq!(cell(&core), [2, 1, 1]);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        let reopened_para = reopened.document().sections[0]
            .paragraphs
            .iter()
            .position(|p| p.controls.iter().any(|c| matches!(c, Control::Table(_))))
            .unwrap();
        let reopened_ctrl = reopened.document().sections[0].paragraphs[reopened_para]
            .controls
            .iter()
            .position(|c| matches!(c, Control::Table(_)))
            .unwrap();
        assert_eq!(
            z_orders(&table_cell_paragraphs(
                &reopened,
                reopened_para,
                reopened_ctrl
            )),
            [2, 1, 1]
        );
    }
    // 경로가 가리키지 않는 개체와 모르는 연산은 거절한다.
    assert!(core
        .change_shape_z_order_by_path_native(0, para, &path, 9, "front")
        .is_err());
    assert!(core
        .change_shape_z_order_by_path_native(0, para, &path, 0, "sideways")
        .is_err());
}

#[test]
fn header_paragraph_takes_inline_pictures_and_orders_them() {
    let mut core = blank();
    let header: serde_json::Value =
        serde_json::from_str(&core.create_header_footer_native(0, true, 0).unwrap()).unwrap();
    let host = header["paraIndex"].as_u64().unwrap() as usize;
    let header_ctrl = header["controlIndex"].as_u64().unwrap() as usize;
    for _ in 0..2 {
        let inserted = core
            .insert_picture_in_cell_native(
                0,
                host,
                0,
                &[(header_ctrl, 0, 0)],
                &PNG,
                3000,
                3000,
                1,
                1,
                "png",
                "",
                None,
                None,
            )
            .unwrap();
        assert!(inserted.contains("\"ok\":true"), "{inserted}");
    }
    let header_paragraphs = |core: &DocumentCore| -> Vec<Paragraph> {
        core.document().sections[0]
            .paragraphs
            .iter()
            .flat_map(|p| &p.controls)
            .find_map(|c| match c {
                Control::Header(h) => Some(h.paragraphs.clone()),
                _ => None,
            })
            .expect("머리말")
    };
    // 한컴 머리말 그림처럼 머리말 문단에 글자처럼 놓인다.
    let pictures: Vec<bool> = header_paragraphs(&core)[0]
        .controls
        .iter()
        .filter_map(|c| match c {
            Control::Picture(p) => Some(p.common.treat_as_char),
            _ => None,
        })
        .collect();
    assert_eq!(pictures, [true, true]);
    let path = format!(r#"[{{"controlIndex":{header_ctrl},"cellIndex":0,"cellParaIndex":0}}]"#);
    let before = z_orders(&header_paragraphs(&core));
    core.change_shape_z_order_by_path_native(0, host, &path, 0, "front")
        .unwrap();
    let after = z_orders(&header_paragraphs(&core));
    assert!(after[0] > after[1], "{before:?} → {after:?}");
    let reopened = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    assert_eq!(z_orders(&header_paragraphs(&reopened)), after);
}

#[test]
fn header_objects_paint_in_z_order() {
    // 한컴은 머리말 개체도 저장한 zOrder로 겹쳐 그린다. 같은 z면 문서 차례다.
    let mut core = blank();
    let rect: serde_json::Value = serde_json::from_str(
        &core
            .create_shape_control_native(
                0,
                0,
                0,
                9000,
                3000,
                1000,
                1000,
                false,
                "InFrontOfText",
                "rectangle",
                false,
                false,
                &[],
            )
            .unwrap(),
    )
    .unwrap();
    let (para, ctrl) = (
        rect["paraIdx"].as_u64().unwrap() as usize,
        rect["controlIdx"].as_u64().unwrap() as usize,
    );
    core.copy_control_native(0, para, &[], ctrl).unwrap();
    let header: serde_json::Value =
        serde_json::from_str(&core.create_header_footer_native(0, true, 0).unwrap()).unwrap();
    let host = header["paraIndex"].as_u64().unwrap() as usize;
    let header_ctrl = header["controlIndex"].as_u64().unwrap() as usize;
    for _ in 0..2 {
        let pasted = core
            .paste_internal_in_cell_by_path_native(0, host, &[(header_ctrl, 0, 0)], 0)
            .unwrap();
        assert!(pasted.contains("\"ok\":true"), "{pasted}");
    }
    let path = format!(r#"[{{"controlIndex":{header_ctrl},"cellIndex":0,"cellParaIndex":0}}]"#);
    // 머리말 두 사각형의 너비를 본문 사각형(9000)과 다르게 바꿔 SVG에서 구별한다.
    for (control, width) in [(0, 8000), (1, 5000)] {
        core.set_cell_shape_properties_by_path_native(
            0,
            host,
            &path,
            control,
            &format!(r#"{{"width":{width}}}"#),
        )
        .unwrap();
    }
    let widths = |core: &DocumentCore| -> Vec<u32> {
        let svg = core.render_page_svg_native(0).unwrap();
        svg.match_indices("<rect")
            .filter_map(|(at, _)| {
                let tag = &svg[at..at + svg[at..].find('>')?];
                let w = tag.split(" width=\"").nth(1)?.split('"').next()?;
                let w = w.parse::<f64>().ok()?.round() as u32;
                // 8000·5000 HWPUNIT = 106.7·66.7px
                [107, 67].contains(&w).then_some(w)
            })
            .collect()
    };
    assert_eq!(widths(&core), [107, 67]);
    core.change_shape_z_order_by_path_native(0, host, &path, 1, "back")
        .unwrap();
    assert_eq!(widths(&core), [67, 107]);
}
