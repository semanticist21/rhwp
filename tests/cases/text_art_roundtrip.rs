//! 글맵시(HWP `$tat`·HWPTAG_SHAPE_COMPONENT_TEXTART, HWPX `hp:textart`)를 읽고 같은 값으로 다시 쓴다.
//! 원본은 한컴 12.30 Mac 저장본이다(tests/fixtures/text_art/README.md).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::shape::{RectangleShape, ShapeObject, TextArt};

fn fixture(name: &str) -> Vec<u8> {
    std::fs::read(format!("tests/fixtures/text_art/{name}")).unwrap()
}

fn text_art(core: &DocumentCore) -> RectangleShape {
    core.document()
        .sections
        .iter()
        .flat_map(|s| &s.paragraphs)
        .flat_map(|p| &p.controls)
        .find_map(|c| match c {
            Control::Shape(shape) => match shape.as_ref() {
                ShapeObject::Rectangle(r) if r.text_art.is_some() => Some(r.clone()),
                _ => None,
            },
            _ => None,
        })
        .expect("글맵시 개체")
}

fn expected(shape: i32, shadow: (i32, i32, i32)) -> TextArt {
    TextArt {
        text: "내용을 입력하세요.".into(),
        font_name: "함초롬바탕".into(),
        font_style: "보통".into(),
        font_type: 1,
        shape,
        line_spacing: 120,
        char_spacing: 100,
        align: 0,
        shadow_type: shadow.0,
        shadow_offset_x: shadow.1,
        shadow_offset_y: shadow.2,
        shadow_color: 0,
        outline: Vec::new(),
        raw_trailing: Vec::new(),
    }
}

#[test]
fn hancom_text_art_reads_and_survives_both_formats() {
    for (base, shape, shadow) in [
        ("wave2", 17, (0, 0, 0)),
        ("inflate_shadow", 39, (1, 10, 10)),
    ] {
        for ext in ["hwp", "hwpx"] {
            let core = DocumentCore::from_bytes(&fixture(&format!("{base}.{ext}"))).unwrap();
            let rect = text_art(&core);
            assert_eq!(
                *rect.text_art.clone().unwrap(),
                expected(shape, shadow),
                "{base}.{ext}"
            );
            assert_eq!(rect.x_coords, [0, 14173, 14173, 0]);
            assert_eq!(rect.y_coords, [0, 0, 14173, 14173]);
            assert_eq!(
                rect.drawing.fill.solid.as_ref().map(|s| s.background_color),
                Some(0xFF0000)
            );
            for bytes in [
                core.export_hwp_native().unwrap(),
                core.export_hwpx_native().unwrap(),
            ] {
                let again = text_art(&DocumentCore::from_bytes(&bytes).unwrap());
                assert_eq!(again.text_art, rect.text_art, "{base}.{ext} 다시 열기");
                assert_eq!(again.common.width, rect.common.width);
                assert_eq!(again.common.height, rect.common.height);
            }
        }
    }
}

#[test]
fn text_art_renders_each_glyph_not_a_filled_box() {
    let core = DocumentCore::from_bytes(&fixture("inflate_shadow.hwp")).unwrap();
    let svg = core.render_page_svg_native(0).unwrap();
    for c in ["내", "용", "요"] {
        assert!(svg.contains(&format!(">{c}</text>")), "{c} 글자를 그린다");
    }
    // 그림자 글자(검정)가 본 글자(파랑)와 함께 나온다.
    assert!(svg.contains("fill=\"#000000\""));
    assert!(svg.contains("fill=\"#0000ff\"") || svg.contains("fill=\"#0000FF\""));
}

fn edit_art_shape(core: &mut DocumentCore, props: &str) {
    let (para, ctrl) = core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(para, p)| {
            let ctrl = p.controls.iter().position(|c| {
                let Control::Shape(shape) = c else {
                    return false;
                };
                matches!(shape.as_ref(), ShapeObject::Rectangle(r) if r.text_art.is_some())
            })?;
            Some((para, ctrl))
        })
        .unwrap();
    core.set_shape_properties_native(0, para, ctrl, props)
        .unwrap();
}

#[test]
fn text_art_strokes_only_foreground_glyphs_and_keeps_hollow_letters() {
    let mut core = DocumentCore::from_bytes(&fixture("inflate_shadow.hwp")).unwrap();
    edit_art_shape(
        &mut core,
        r#"{"lineType":1,"borderWidth":120,"borderColor":255,"lineAlpha":51,"fillAlpha":102}"#,
    );
    let svg = core.render_page_svg_native(0).unwrap();
    let glyphs: Vec<_> = svg.lines().filter(|s| s.contains(">내</text>")).collect();
    assert_eq!(glyphs.len(), 2);
    assert!(glyphs[0].contains(r##"fill="#000000""##) && !glyphs[0].contains("stroke="));
    assert!(glyphs[1].contains(r##"fill="#0000ff""##));
    assert!(glyphs[1].contains(r#"fill-opacity="0.6""#));
    assert!(glyphs[1].contains(r#"stroke-opacity="0.8""#));
    edit_art_shape(&mut core, r#"{"fillType":"none"}"#);
    let check = |doc: &DocumentCore| {
        let svg = doc.render_page_svg_native(0).unwrap();
        let letter = svg
            .lines()
            .filter(|s| s.contains(">내</text>"))
            .next_back()
            .unwrap();
        assert!(letter.contains(r#"fill="none""#), "{letter}");
        assert!(
            letter.contains(r##"stroke="#ff0000" stroke-width="1.6""##),
            "{letter}"
        );
    };
    check(&core);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        check(&DocumentCore::from_bytes(&bytes).unwrap());
    }
}

#[test]
fn text_art_shares_the_shape_brush_across_glyphs_after_reopen() {
    for (props, source, transform) in [
        (
            r#"{"fillType":"gradient","gradientType":1,"gradientAngle":45,"gradientColors":[255,65280],"gradientPositions":[0,100],"gradientStepCenter":50}"#,
            "<linearGradient id=",
            "gradientTransform",
        ),
        (
            r#"{"fillType":"solid","fillPatType":4,"fillBgColor":255,"fillPatColor":65280}"#,
            "<pattern id=",
            "patternTransform",
        ),
    ] {
        let mut core = DocumentCore::from_bytes(&fixture("inflate_shadow.hwpx")).unwrap();
        edit_art_shape(&mut core, props);
        let check = |doc: &DocumentCore| {
            let svg = doc.render_page_svg_native(0).unwrap();
            let id = svg
                .split_once(source)
                .expect("개체 채우기 정의")
                .1
                .split('"')
                .nth(1)
                .unwrap();
            assert!(svg.contains("#ff0000") && svg.contains("#00ff00"));
            let reference = format!("href=\"#{id}\" {transform}=\"matrix(");
            let maps = svg.matches(&reference).count();
            assert_eq!(maps, "내용을입력하세요.".chars().count());
            assert_eq!(svg.matches(r#"fill="url(#art"#).count(), maps);
            let mut offsets = svg
                .split(&reference)
                .skip(1)
                .map(|part| part.split_once(')').unwrap().0);
            assert_ne!(
                offsets.next(),
                offsets.next(),
                "두 글자의 장평과 위치를 따로 상쇄한다"
            );
        };
        check(&core);
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            check(&DocumentCore::from_bytes(&bytes).unwrap());
        }
    }
}

#[test]
fn text_art_gradient_follows_post_layout_translation() {
    use rhwp::renderer::render_tree::{PageRenderTree, RenderNode};
    use rhwp::renderer::svg::SvgRenderer;

    fn shift(node: &mut RenderNode) {
        node.bbox.y += 40.;
        for child in &mut node.children {
            shift(child);
        }
    }
    let offsets = |tree: &PageRenderTree| {
        let mut renderer = SvgRenderer::new();
        renderer.render_tree(tree);
        renderer
            .output()
            .split(r#"gradientTransform="matrix("#)
            .skip(1)
            .map(|s| {
                s.split_once(')')
                    .unwrap()
                    .0
                    .split_whitespace()
                    .nth(5)
                    .unwrap()
                    .parse::<f64>()
                    .unwrap()
            })
            .collect::<Vec<_>>()
    };
    let mut core = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
    edit_art_shape(
        &mut core,
        r#"{"fillType":"gradient","gradientType":2,"gradientColors":[255,65280]}"#,
    );
    let mut tree = core.build_page_render_tree(0).unwrap();
    let before = offsets(&tree);
    shift(&mut tree.root);
    let after = offsets(&tree);
    assert!(!before.is_empty());
    assert_eq!(before.len(), after.len());
    for (y0, y1) in before.into_iter().zip(after) {
        assert!((y1 - y0 - 40.).abs() < 1e-6);
    }
}

#[test]
fn grouped_text_art_keeps_its_glyph_stroke_and_hatch() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "앞쪽 뒤쪽").unwrap();
    for x in [1000, 10000] {
        core.create_shape_control_native(
            0,
            0,
            2,
            7000,
            4000,
            x,
            1000,
            false,
            "InFrontOfText",
            "rectangle",
            false,
            false,
            &[],
        )
        .unwrap();
    }
    let shapes: Vec<_> = core.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(c, Control::Shape(_)))
        .map(|(ci, _)| (0, ci))
        .collect();
    let (para, ctrl) = shapes[0];
    core.set_text_art_native(0, para, ctrl, r#"{"text":"가나","shape":46}"#)
        .unwrap();
    edit_art_shape(
        &mut core,
        r#"{"lineType":1,"borderWidth":120,"borderColor":255,"fillType":"solid","fillPatType":3,"fillBgColor":16777215,"fillPatColor":65280}"#,
    );
    core.group_shapes_native(0, &shapes).unwrap();
    let svg = core.render_page_svg_native(0).unwrap();
    for c in ["가", "나"] {
        let glyph = svg
            .lines()
            .find(|s| s.contains(&format!(">{c}</text>")))
            .unwrap();
        assert!(
            glyph.contains(r##"stroke="#ff0000""##) && glyph.contains(r#"fill="url(#art"#),
            "{glyph}"
        );
    }
}

#[test]
fn created_text_art_saves_like_hancom_and_edits_survive() {
    let mut core = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
    let result = core
        .create_shape_control_native(
            0,
            0,
            0,
            20500,
            5000,
            0,
            0,
            false,
            "Square",
            "rectangle",
            false,
            false,
            &[],
        )
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&result).unwrap();
    let (para, ctrl) = (
        v["paraIdx"].as_u64().unwrap() as usize,
        v["controlIdx"].as_u64().unwrap() as usize,
    );
    core.set_text_art_native(0, para, ctrl, r#"{"text":"한컴\n글맵시","shape":46,"align":2,"shadowType":1,"shadowOffsetX":-5,"shadowOffsetY":7}"#)
        .unwrap();
    let got: serde_json::Value =
        serde_json::from_str(&core.get_text_art_native(0, para, ctrl).unwrap()).unwrap();
    assert_eq!(got["text"], "한컴\n글맵시");
    assert_eq!(got["shape"], 46);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let again = DocumentCore::from_bytes(&bytes).unwrap();
        let Control::Shape(shape) = &again.document().sections[0].paragraphs[para].controls[ctrl]
        else {
            panic!("도형");
        };
        let ShapeObject::Rectangle(rect) = shape.as_ref() else {
            panic!("글맵시")
        };
        let art = rect.text_art.as_deref().expect("글맵시로 다시 연다");
        assert_eq!(
            (art.text.as_str(), art.shape, art.align),
            ("한컴\n글맵시", 46, 2)
        );
        assert_eq!(
            (art.shadow_type, art.shadow_offset_x, art.shadow_offset_y),
            (1, -5, 7)
        );
        assert_eq!(art.font_name, "함초롬바탕");
        assert_eq!(
            rect.drawing.fill.solid.map(|s| s.background_color),
            Some(0xFF0000)
        );
        assert!(rect.drawing.text_box.is_none());
    }
}

#[test]
fn hancom_line_breaks_read_and_write_in_hancom_form() {
    for ext in ["hwp", "hwpx"] {
        let core = DocumentCore::from_bytes(&fixture(&format!("three_kinds.{ext}"))).unwrap();
        let arts: Vec<TextArt> = core.document().sections[0]
            .paragraphs
            .iter()
            .flat_map(|p| &p.controls)
            .filter_map(|c| match c {
                Control::Shape(shape) => match shape.as_ref() {
                    ShapeObject::Rectangle(r) => r.text_art.as_deref().cloned(),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        let texts: Vec<&str> = arts.iter().map(|a| a.text.as_str()).collect();
        assert_eq!(
            texts,
            ["팽창 그림자", "첫 줄\n둘째 줄\n셋째 줄", "한컴 글맵시"],
            "{ext}"
        );
        assert_eq!((arts[1].shape, arts[1].align), (46, 2));
        let hwpx = core.export_hwpx_native().unwrap();
        let section = rhwp_test_unzip(&hwpx, "Contents/section0.xml");
        assert!(
            section.contains("text=\"첫 줄\u{240A}둘째 줄\u{240A}셋째 줄\""),
            "{ext} HWPX"
        );
    }
}

fn rhwp_test_unzip(bytes: &[u8], name: &str) -> String {
    let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes)).unwrap();
    let mut out = String::new();
    std::io::Read::read_to_string(&mut archive.by_name(name).unwrap(), &mut out).unwrap();
    out
}
