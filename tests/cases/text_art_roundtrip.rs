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

fn edit_art_shape(core: &mut DocumentCore, props: &str) -> (usize, usize) {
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
    (para, ctrl)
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
        let letter = svg.lines().rfind(|s| s.contains(">내</text>")).unwrap();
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

fn color_columns(format: image::ImageFormat) -> Vec<u8> {
    let colors = [[255_u8, 0, 0], [255, 255, 0], [0, 0, 255], [0, 255, 0]];
    let picture = image::RgbImage::from_fn(128, 40, |x, _| image::Rgb(colors[(x / 32) as usize]));
    let mut bytes = std::io::Cursor::new(Vec::new());
    picture.write_to(&mut bytes, format).unwrap();
    bytes.into_inner()
}

#[test]
fn text_art_picture_spans_all_letters_before_and_after_reopen() {
    let png = color_columns(image::ImageFormat::Png);
    for (mode, aspect) in [("fitToSize", "none"), ("zoom", "xMidYMid meet")] {
        let mut core = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
        let id = core.register_image_data_native(&png, "png");
        let (p, c) = edit_art_shape(
            &mut core,
            &format!(r#"{{"fillType":"image","imageBinDataId":{id},"imageFillMode":"{mode}"}}"#),
        );
        core.set_text_art_native(0, p, c, r#"{"text":"HHHHHHHH","shape":42}"#)
            .unwrap();
        let check = |doc: &DocumentCore| {
            let fill = text_art(doc).drawing.fill.image.unwrap();
            assert_eq!(
                doc.get_bin_data_image_data_native(fill.bin_data_id)
                    .unwrap(),
                png
            );
            let svg = doc.render_page_svg_native(0).unwrap();
            let xml = roxmltree::Document::parse(&svg).unwrap();
            let mut pictures = xml.descendants().filter(|n| n.has_tag_name("image"));
            let picture = pictures.next().unwrap();
            assert!(pictures.next().is_none(), "글자마다 그림을 복제하지 않는다");
            assert_eq!(picture.attribute("preserveAspectRatio"), Some(aspect));
            let base = picture
                .ancestors()
                .find(|n| n.has_tag_name("pattern"))
                .unwrap();
            assert!(base.ancestors().any(|n| n.has_tag_name("defs")));
            let target = format!("#{}", base.attribute("id").unwrap());
            let width: f64 = picture.attribute("width").unwrap().parse().unwrap();
            let mut columns = Vec::new();
            for glyph in xml
                .descendants()
                .filter(|n| n.has_tag_name("text") && n.text() == Some("H"))
            {
                let key = glyph
                    .attribute("fill")
                    .unwrap()
                    .strip_prefix("url(#")
                    .unwrap()
                    .strip_suffix(')')
                    .unwrap();
                let pat = xml
                    .descendants()
                    .find(|n| n.attribute("id") == Some(key))
                    .unwrap();
                assert_eq!(pat.attribute("href"), Some(target.as_str()));
                let t = pat
                    .attribute("patternTransform")
                    .unwrap()
                    .parse::<svgtypes::Transform>()
                    .unwrap();
                // 한컴 12.30에서 네 칸 그림 한 장의 각 칸이 H 두 글자씩 채운다.
                let x = glyph.attribute("x").unwrap().parse::<f64>().unwrap() - t.e;
                let y = glyph.attribute("y").unwrap().parse::<f64>().unwrap() - t.f;
                let image_x = (t.d * x - t.c * y) / (t.a * t.d - t.b * t.c);
                columns.push((4. * image_x / width).floor() as i32);
            }
            assert_eq!(columns, [0, 0, 1, 1, 2, 2, 3, 3]);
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
fn text_art_picture_keeps_shadow_and_stroke_separate_and_clears_on_edit() {
    let mut core = DocumentCore::from_bytes(&fixture("inflate_shadow.hwpx")).unwrap();
    for (format, ext) in [
        (image::ImageFormat::Jpeg, "jpg"),
        (image::ImageFormat::Bmp, "bmp"),
    ] {
        let id = core.register_image_data_native(&color_columns(format), ext);
        edit_art_shape(
            &mut core,
            &format!(
                r#"{{"fillType":"image","imageBinDataId":{id},"imageFillMode":"fitToSize","imageBrightness":23,"imageEffect":1,"fillAlpha":102,"lineType":1,"borderWidth":120,"borderColor":255}}"#,
            ),
        );
        let svg = core.render_page_svg_native(0).unwrap();
        // 그림 효과가 도형과 같은 경로를 거쳐 색이 보정된 PNG로 나온다.
        assert!(svg.contains("data:image/png;base64,"));
        let glyphs: Vec<_> = svg.lines().filter(|s| s.contains(">내</text>")).collect();
        assert_eq!(glyphs.len(), 2);
        assert!(glyphs[0].contains(r##"fill="#000000""##));
        assert!(
            glyphs[1].contains(r#"fill="url(#art"#) && glyphs[1].contains(r#"fill-opacity="0.6""#)
        );
        assert!(glyphs[1].contains(r##"stroke="#ff0000""##));
        edit_art_shape(&mut core, r#"{"fillType":"solid","fillBgColor":65280}"#);
        let svg = core.render_page_svg_native(0).unwrap();
        assert!(!svg.contains("<image"));
        assert!(svg
            .lines()
            .rfind(|s| s.contains(">내</text>"))
            .unwrap()
            .contains(r##"fill="#00ff00""##));
    }
}

#[test]
fn text_art_unavailable_picture_keeps_foreground_visible() {
    let png = color_columns(image::ImageFormat::Png);
    for data in [b"invalid".as_slice(), &png[..33]] {
        let mut core = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
        let id = core.register_image_data_native(data, "png");
        edit_art_shape(
            &mut core,
            &format!(r#"{{"fillType":"image","imageBinDataId":{id},"imageFillMode":"fitToSize"}}"#),
        );
        let svg = core.render_page_svg_native(0).unwrap();
        assert!(!svg.contains("<image"));
        let glyph = svg.lines().find(|s| s.contains(">내</text>")).unwrap();
        assert!(glyph.contains(r##"fill="#"##), "{glyph}");
    }
}

#[test]
fn text_art_black_white_threshold_matches_shape_images() {
    use base64::Engine;
    let mut core = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
    let mut png = std::io::Cursor::new(Vec::new());
    image::RgbImage::from_fn(2, 1, |x, _| image::Rgb([128 + x as u8; 3]))
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let id = core.register_image_data_native(png.get_ref(), "png");
    edit_art_shape(
        &mut core,
        &format!(
            r#"{{"fillType":"image","imageBinDataId":{id},"imageFillMode":"fitToSize","imageEffect":2}}"#
        ),
    );
    let svg = core.render_page_svg_native(0).unwrap();
    let data = svg
        .split_once("data:image/png;base64,")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .unwrap();
    let pixels = image::load_from_memory(&bytes).unwrap().to_rgb8();
    assert_eq!(pixels.as_raw(), &[0, 0, 0, 255, 255, 255]);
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

#[cfg(feature = "wasm-api")]
#[test]
fn text_art_respects_user_colors_without_losing_the_saved_brush() {
    let mut doc = rhwp::wasm_api::HwpDocument::from_bytes(&fixture("wave2.hwp")).unwrap();
    for props in [
        r#"{"fillType":"gradient","gradientType":1,"gradientColors":[255,65280]}"#,
        r#"{"fillType":"solid","fillPatType":4,"fillBgColor":255,"fillPatColor":65280}"#,
    ] {
        edit_art_shape(&mut doc, props);
        doc.set_user_colors(r##"{"text":"#123456","background":"#ffffff","highlight":"#ffff00"}"##)
            .unwrap();
        let svg = doc.render_page_svg_native(0).unwrap();
        let glyph = svg.lines().find(|s| s.contains(">내</text>")).unwrap();
        assert!(glyph.contains(r##"fill="#123456""##), "{glyph}");
        doc.set_user_colors("").unwrap();
        assert!(doc
            .render_page_svg_native(0)
            .unwrap()
            .contains(r#"fill="url(#art"#));
    }
}

#[test]
fn text_art_strokes_keep_font_weight_and_shape_dash_intervals() {
    let mut core = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
    for (face, weight, line, dash) in [
        ("HY헤드라인M", "bold", 2, 12.16),
        ("중고딕", "500", 3, 2.56),
    ] {
        let (p, c) = edit_art_shape(
            &mut core,
            &format!(r#"{{"lineType":{line},"borderWidth":120,"borderColor":255}}"#),
        );
        core.set_text_art_native(0, p, c, &format!(r#"{{"fontName":"{face}"}}"#))
            .unwrap();
        let svg = core.render_page_svg_native(0).unwrap();
        let glyph = svg.lines().find(|s| s.contains(">내</text>")).unwrap();
        assert!(
            glyph.contains(&format!("font-weight=\"{weight}\"")),
            "{glyph}"
        );
        let first = glyph
            .split_once("stroke-dasharray=\"")
            .unwrap()
            .1
            .split_whitespace()
            .next()
            .unwrap()
            .parse::<f64>()
            .unwrap();
        assert!((first - dash).abs() < 1e-5, "{glyph}");
    }
}

#[test]
fn text_art_keeps_hatches_in_page_coordinates_after_rotation_or_skew() {
    for transform in [r#""rotationAngle":90"#, r#""skewX":30"#] {
        let mut core = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
        edit_art_shape(
            &mut core,
            &format!(
                r#"{{{transform},"fillType":"solid","fillPatType":1,"fillBgColor":255,"fillPatColor":65280}}"#
            ),
        );
        let svg = core.render_page_svg_native(0).unwrap();
        let matrix: Vec<f64> = svg
            .split_once("patternTransform=\"matrix(")
            .unwrap()
            .1
            .split_once(')')
            .unwrap()
            .0
            .split_whitespace()
            .map(|n| n.parse().unwrap())
            .collect();
        if transform.contains("skew") {
            assert!(
                (matrix[2] / matrix[0] - 30_f64.to_radians().tan()).abs() < 1e-4,
                "{matrix:?}"
            );
        } else {
            assert!(
                matrix[0].abs() < 1e-5 && (matrix[1] + 1.).abs() < 1e-5,
                "{matrix:?}"
            );
        }
    }
}

#[test]
fn text_art_shadow_does_not_shrink_the_gradient_axis() {
    let mut core = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
    let (p, c) = edit_art_shape(
        &mut core,
        r#"{"fillType":"gradient","gradientType":1,"gradientAngle":90,"gradientColors":[255,65280]}"#,
    );
    let axis = |doc: &DocumentCore| {
        let svg = doc.render_page_svg_native(0).unwrap();
        svg.split_once("<linearGradient id=")
            .unwrap()
            .1
            .split_once('>')
            .unwrap()
            .0
            .to_owned()
    };
    let before = axis(&core);
    core.set_text_art_native(
        0,
        p,
        c,
        r#"{"shadowType":1,"shadowOffsetX":-40,"shadowOffsetY":20}"#,
    )
    .unwrap();
    assert_eq!(before, axis(&core));
}

#[test]
fn text_art_gradient_tile_covers_ink_past_the_object_edges() {
    let mut core = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
    let (p, c) = edit_art_shape(
        &mut core,
        r#"{"fillType":"gradient","gradientType":4,"gradientColors":[255,65280],"gradientCenterX":50,"gradientCenterY":50}"#,
    );
    core.set_text_art_native(0, p, c, r#"{"text":"가","shape":42,"charSpacing":50}"#)
        .unwrap();
    let svg = core.render_page_svg_native(0).unwrap();
    let bounds: Vec<f64> = svg
        .split_once("<pattern id=\"grad")
        .unwrap()
        .1
        .split_once("viewBox=\"")
        .unwrap()
        .1
        .split('"')
        .next()
        .unwrap()
        .split_whitespace()
        .map(|n| n.parse().unwrap())
        .collect();
    let width = f64::from(text_art(&core).common.width) * 96. / 7200.;
    // 50%에서는 글자 중심이 칸 오른쪽 끝에 온다. 왼쪽 여유와 두 배 폭의 오른쪽 끝을 다 덮는다.
    assert!(
        bounds[0] <= -width / 2. + 1e-6 && bounds[0] + bounds[2] >= 2. * width - 1e-6,
        "{bounds:?}"
    );
}

fn grouped_art() -> DocumentCore {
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
    core
}

#[test]
fn grouped_text_art_keeps_its_glyph_stroke_and_hatch() {
    let core = grouped_art();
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
fn text_art_spacing_keeps_each_letters_leading_edge_after_reopen() {
    let mut core = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
    let (p, c) = edit_art_shape(&mut core, r#"{"fillType":"solid","fillBgColor":255}"#);
    let columns = |doc: &DocumentCore| {
        let svg = doc.render_page_svg_native(0).unwrap();
        svg.lines()
            .filter(|line| line.contains(">가</text>"))
            .map(|line| {
                let coord = |key: &str| {
                    line.split_once(key)
                        .unwrap()
                        .1
                        .split('"')
                        .next()
                        .unwrap()
                        .parse::<f64>()
                        .unwrap()
                };
                (coord(" x=\""), coord(" y=\""))
            })
            .collect::<Vec<_>>()
    };
    for shape in [42, 17] {
        let mut reference = Vec::new();
        for spacing in [100, 50, 75, 150, 300] {
            let props = serde_json::json!({"text":"가가가가가가가가", "shape":shape, "charSpacing":spacing,"shadowType":0});
            core.set_text_art_native(0, p, c, &props.to_string())
                .unwrap();
            if spacing == 100 {
                reference = columns(&core);
                assert_eq!(reference.len(), 8);
            }
            let advance = reference[1].0 - reference[0].0;
            assert!(advance > 0.);
            for bytes in [
                core.export_hwp_native().unwrap(),
                core.export_hwpx_native().unwrap(),
            ] {
                let opened = DocumentCore::from_bytes(&bytes).unwrap();
                let after = columns(&opened);
                assert_eq!(after.len(), 8);
                for (i, ((x, y), (before, level))) in after.iter().zip(&reference).enumerate() {
                    // 50%에서 칸 끝, 100%에서 가운데, 300%에서 칸의 1/6에 선다.
                    let shift = 50. / f64::from(spacing) - 0.5;
                    assert!(
                        (x - before - advance * shift).abs() < 0.01,
                        "{shape} {spacing} {i} {x} {before}"
                    );
                    if shape == 42 {
                        assert!((y - level).abs() < 0.01);
                    } else if i == 0 && spacing != 100 {
                        assert!((y - level) * shift < 0.);
                    }
                }
            }
        }
    }
}

#[test]
fn text_art_spacing_moves_the_first_stem_along_the_arc() {
    let mut core = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
    let (p, c) = edit_art_shape(&mut core, r#"{"fillType":"solid","fillBgColor":255}"#);
    for shape in [48, 49, 50, 51] {
        let angle = |spacing| {
            let props = serde_json::json!({"text":"가나다라마바사아", "shape":shape, "charSpacing":spacing,"shadowType":0});
            core.set_text_art_native(0, p, c, &props.to_string())
                .unwrap();
            let svg = core.render_page_svg_native(0).unwrap();
            let first = svg
                .lines()
                .find(|line| line.contains(">가</text>"))
                .unwrap();
            first
                .split_once("rotate(")
                .unwrap()
                .1
                .split(',')
                .next()
                .unwrap()
                .parse::<f64>()
                .unwrap()
                .abs()
        };
        let [wide, normal, narrow] = [50, 100, 300].map(angle);
        assert!(
            wide < normal && normal < narrow,
            "모양 {shape} {wide} {normal} {narrow}"
        );
    }
}

#[test]
fn narrow_text_art_keeps_positive_advances_when_joining_lines() {
    let mut core = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
    let (p, c) = edit_art_shape(&mut core, r#"{"width":1000}"#);
    let row = "가".repeat(70);
    for text in [format!("{row}{row}"), format!("{row}\n{row}")] {
        let props = serde_json::json!({"text":text, "shape":42});
        core.set_text_art_native(0, p, c, &props.to_string())
            .unwrap();
        assert_eq!(text_art(&core).common.width, 1000);
        assert_eq!(text_art(&core).text_art.unwrap().text, text);
        let svg = core.render_page_svg_native(0).unwrap();
        assert_eq!(svg.matches(">가</text>").count(), 140);
    }
}

#[test]
fn cylinder_shear_keeps_the_brush_and_shadow_aligned_after_reopen() {
    let mut core = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
    let (p, c) = edit_art_shape(
        &mut core,
        r#"{"fillType":"solid","fillPatType":3,"fillBgColor":16777215,"fillPatColor":65280}"#,
    );
    for shape in [43, 44, 45, 46] {
        let props = serde_json::json!({"text":"가\n나", "shape":shape, "lineSpacing":100, "shadowType":1, "shadowOffsetY":10});
        core.set_text_art_native(0, p, c, &props.to_string())
            .unwrap();
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let again = DocumentCore::from_bytes(&bytes).unwrap();
            assert_eq!(text_art(&again).text_art.unwrap().text, "가\n나");
            let svg = again.render_page_svg_native(0).unwrap();
            for ch in ['가', '나'] {
                let tag = format!(">{ch}</text>");
                let glyphs: Vec<_> = svg.lines().filter(|line| line.contains(&tag)).collect();
                assert_eq!(glyphs.len(), 2, "모양 {shape}, {ch}");
                assert!(glyphs[1].contains(r#"fill="url(#art"#));
                let shear = |line: &str| {
                    line.split_once("matrix(")
                        .unwrap()
                        .1
                        .split_whitespace()
                        .nth(2)
                        .unwrap()
                        .parse::<f64>()
                        .unwrap()
                };
                assert_eq!(shear(glyphs[0]), shear(glyphs[1]));
                let right = shape == 45 || (shape != 43 && ch == '나');
                assert!(if right {
                    shear(glyphs[1]) > 0.
                } else {
                    shear(glyphs[1]) < 0.
                });
            }
        }
    }
}

#[test]
fn rotated_group_preserves_centered_letters_and_both_scale_axes() {
    let mut core = grouped_art();
    let k = std::f64::consts::FRAC_1_SQRT_2;
    // 역평행사변형은 너비의 30%만큼 기둥이 기운다. 높이도 4800이면 묶음의 45도 회전과 상쇄된다.
    for (shape, original_height, [a, b, c, d], height) in [
        (1, 4000, [k, -k, k, k], 4000_f64.hypot(4800.)),
        (1, 4800, [k, -k, k, k], 4800. * 2_f64.sqrt()),
        (42, 4000, [0., -1., 2., 0.], 4000.),
    ] {
        let mut doc = core.document().clone();
        let rect = doc.sections[0].paragraphs[0]
            .controls
            .iter_mut()
            .find_map(|control| {
                let Control::Shape(s) = control else {
                    return None;
                };
                let ShapeObject::Group(g) = s.as_mut() else {
                    return None;
                };
                g.children.iter_mut().find_map(|child| match child {
                    ShapeObject::Rectangle(r) if r.text_art.is_some() => Some(r),
                    _ => None,
                })
            })
            .unwrap();
        let art = rect.text_art.as_deref_mut().unwrap();
        art.shape = shape;
        art.text = "가".into();
        let sa = &mut rect.drawing.shape_attr;
        sa.original_width = 16000;
        sa.original_height = original_height;
        sa.render_sx = a;
        sa.render_b = b;
        sa.render_c = c;
        sa.render_sy = d;
        sa.render_tx = 5000.;
        sa.render_ty = 1000.;
        core.set_document(doc);
        let svg = core.render_page_svg_native(0).unwrap();
        let glyph = svg.lines().find(|s| s.contains(">가</text>")).unwrap();
        assert!(
            glyph.contains("text-anchor=\"middle\"") && glyph.contains(r#"fill="url(#art"#),
            "{glyph}"
        );
        let size = glyph
            .split_once("font-size=\"")
            .unwrap()
            .1
            .split('"')
            .next()
            .unwrap()
            .parse::<f64>()
            .unwrap();
        assert!((size - height * 96. / 7200.).abs() < 1e-6, "{glyph}");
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
        assert_eq!(rect.drawing.border_line.outline_style, 2);
        assert_eq!(rect.drawing.border_line.attr, 0);
    }
}

#[test]
fn text_art_style_uses_hancom_inner_line_and_preserves_the_chosen_cap() {
    let mut core = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
    let (p, c) = edit_art_shape(
        &mut core,
        r#"{"lineType":1,"lineEndShape":1,"borderWidth":85,"lineAlpha":204,"arrowStartSize":4}"#,
    );
    core.set_text_art_native(0, p, c, r#"{"text":"ABC"}"#)
        .unwrap();
    assert_eq!((text_art(&core).drawing.border_line.attr >> 22) & 15, 4);
    core.set_text_art_native(0, p, c, r#"{"shape":15,"stylePreset":true}"#)
        .unwrap();
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let again = text_art(&DocumentCore::from_bytes(&bytes).unwrap());
        let line = again.drawing.border_line;
        assert_eq!(line.outline_style, 2);
        assert_eq!(line.attr, 0xc000_0041);
        assert_eq!((line.width, line.alpha), (85, 204));
        assert_eq!(again.text_art.unwrap().text, "ABC");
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

#[test]
fn text_art_image_positions_survive_save_and_share_one_pattern() {
    use rhwp::model::style::ImageFillMode as M;
    let png = color_columns(image::ImageFormat::Png);
    for (mode, expected, x, y) in [
        ("leftTop", M::LeftTop, 0., 0.),
        ("leftCenter", M::LeftCenter, 0., 0.5),
        ("leftBottom", M::LeftBottom, 0., 1.),
        ("center", M::Center, 0.5, 0.5),
        ("centerTop", M::CenterTop, 0.5, 0.),
        ("centerBottom", M::CenterBottom, 0.5, 1.),
        ("rightTop", M::RightTop, 1., 0.),
        ("rightCenter", M::RightCenter, 1., 0.5),
        ("rightBottom", M::RightBottom, 1., 1.),
        ("tileAll", M::TileAll, 0., 0.),
        ("tileVertLeft", M::TileVertLeft, 0., 0.),
        ("tileVertRight", M::TileVertRight, 1., 0.),
        ("tileHorzTop", M::TileHorzTop, 0., 0.),
        ("tileHorzBottom", M::TileHorzBottom, 0., 1.),
    ] {
        let mut core = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
        let id = core.register_image_data_native(&png, "png");
        edit_art_shape(
            &mut core,
            &format!(r#"{{"fillType":"image","imageBinDataId":{id},"imageFillMode":"{mode}"}}"#),
        );
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let doc = DocumentCore::from_bytes(&bytes).unwrap();
            let art = text_art(&doc);
            assert_eq!(
                art.drawing.fill.image.unwrap().fill_mode,
                expected,
                "{mode}"
            );
            let w = f64::from(art.common.width) / 75.;
            let h = f64::from(art.common.height) / 75.;
            let svg = doc.render_page_svg_native(0).unwrap();
            let xml = roxmltree::Document::parse(&svg).unwrap();
            let mut pictures = xml.descendants().filter(|n| n.has_tag_name("image"));
            let picture = pictures
                .next()
                .unwrap_or_else(|| panic!("그림 없음: {mode}"));
            assert!(pictures.next().is_none());
            let check = |n: roxmltree::Node, key: &str, value: f64| {
                let actual: f64 = n.attribute(key).unwrap_or("0").parse().unwrap();
                assert!(
                    (actual - value).abs() < 0.01,
                    "{mode} {key}: {actual} != {value}"
                );
            };
            check(picture, "width", 128.);
            check(picture, "height", 40.);
            check(picture, "x", x * (w - 128.));
            check(picture, "y", y * (h - 40.));
            if mode.starts_with("tile") {
                let pat = picture.parent_element().unwrap();
                assert!(pat.has_tag_name("pattern"));
                check(
                    pat,
                    "width",
                    if mode.starts_with("tileVert") {
                        w
                    } else {
                        128.
                    },
                );
                check(
                    pat,
                    "height",
                    if mode.starts_with("tileHorz") { h } else { 40. },
                );
            }
        }
    }
}

#[test]
fn text_art_partial_picture_edit_preserves_the_other_fields() {
    use rhwp::model::style::ImageFillMode;
    let mut core = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
    let id = core.register_image_data_native(&color_columns(image::ImageFormat::Png), "png");
    edit_art_shape(
        &mut core,
        &format!(
            r#"{{"fillType":"image","imageBinDataId":{id},"imageFillMode":"fitToSize","imageEffect":1,"imageBrightness":24,"imageContrast":-9}}"#
        ),
    );
    edit_art_shape(&mut core, r#"{"imageFillMode":"rightBottom"}"#);
    let mut expected = text_art(&core).drawing.fill.image.unwrap();
    assert_eq!(expected.fill_mode, ImageFillMode::RightBottom);
    assert_eq!(expected.display_brightness_contrast(), (24, -9));
    assert_eq!(expected.effect, 1);
    edit_art_shape(&mut core, r#"{"imageEffect":0}"#);
    expected.effect = 0;
    assert_eq!(text_art(&core).drawing.fill.image.unwrap(), expected);
}

#[cfg(feature = "wasm-api")]
#[test]
fn text_art_frames_follow_hancom_printed_stems() {
    for (shape, top, bottom) in [
        (0, [0.3, 1.0], [0.0, 0.7]),
        (1, [0.0, 0.7], [0.3, 1.0]),
        (8, [0.3, 0.7], [0.0, 1.0]),
        (9, [0.0, 1.0], [0.3, 0.7]),
    ] {
        let outline: Vec<[f64; 2]> =
            serde_json::from_str(&rhwp::wasm_api::text_art_shape_outline(shape)).unwrap();
        let half = outline.len() / 2;
        assert_eq!([outline[0][0], outline[half - 1][0]], top);
        assert_eq!([outline[half * 2 - 1][0], outline[half][0]], bottom);
    }

    // 한컴 12.30 인쇄 PDF의 글맵시 왼쪽·1/4·가운데·3/4·오른쪽에서 위아래 여백을 잰다.
    for (shape, top, bottom) in [
        (2, [0, 18, 36, 53, 71], [0; 5]),
        (7, [34, 26, 17, 9, 0], [34, 26, 17, 9, 0]),
        (10, [0, 19, 38, 19, 0], [0; 5]),
        (14, [0, 19, 38, 19, 0], [0, 19, 38, 19, 0]),
        (16, [25, 44, 25, 6, 25], [25, 6, 25, 44, 25]),
        (17, [25, 6, 25, 44, 25], [25, 44, 25, 6, 25]),
        (18, [0, 13, 25, 13, 0], [25, 13, 0, 13, 25]),
        (19, [25, 13, 0, 13, 25], [0, 13, 25, 13, 0]),
        (32, [35, 30, 25, 13, 0], [35, 30, 25, 13, 0]),
        (36, [0, 41, 58, 41, 0], [0; 5]),
        (38, [0, 21, 30, 21, 0], [0, 21, 30, 21, 0]),
        (39, [20, 10, 0, 10, 20], [20, 10, 0, 10, 20]),
        (41, [0; 5], [27, 14, 0, 14, 27]),
    ] {
        let outline: Vec<[f64; 2]> =
            serde_json::from_str(&rhwp::wasm_api::text_art_shape_outline(shape)).unwrap();
        let last = outline.len() - 1;
        for i in 0..5 {
            let j = i * (outline.len() / 2 - 1) / 4;
            assert!(
                (outline[j][1] * 100. - f64::from(top[i])).abs() < 1.1,
                "모양 {shape}, 윗선 {i}"
            );
            assert!(
                ((1. - outline[last - j][1]) * 100. - f64::from(bottom[i])).abs() < 1.1,
                "모양 {shape}, 아랫선 {i}"
            );
        }
    }
}

#[cfg(feature = "wasm-api")]
#[test]
fn text_art_double_waves_vary_the_width_of_each_stem() {
    // 한컴 12.30 인쇄본의 물결 3·4에서 같은 간격의 기둥이 놓인 가로 위치.
    for shape in [18, 19] {
        let points: Vec<[f64; 2]> =
            serde_json::from_str(&rhwp::wasm_api::text_art_shape_outline(shape)).unwrap();
        let last = points.len() / 2 - 1;
        for (i, expected) in [0., 0.172, 0.25, 0.328, 0.5, 0.672, 0.75, 0.828, 1.]
            .into_iter()
            .enumerate()
        {
            let index = i * last / 8;
            let [x, top] = points[index];
            let [bottom_x, bottom] = points[points.len() - 1 - index];
            assert!(
                (x - expected).abs() < 0.002,
                "모양 {shape}, {i}번째 기둥: {x}"
            );
            assert_eq!(x, bottom_x);
            assert!((bottom - top - 0.75).abs() < 0.002);
        }
        let y = if shape == 18 { 0.039 } else { 0.211 };
        assert!((points[last / 8][1] - y).abs() < 0.002);
    }
}

#[cfg(feature = "wasm-api")]
#[test]
fn text_art_curved_frames_tilt_stems_and_reflect_both_axes() {
    let points = |shape| -> Vec<[f64; 2]> {
        serde_json::from_str(&rhwp::wasm_api::text_art_shape_outline(shape)).unwrap()
    };
    // 한컴 12.30 인쇄본에서 위아래 기둥 끝을 잰 값. 폭이 바뀌는 곳은 1/8 단위로 확인한다.
    for (shape, eighth, expected) in [
        (20, 4, [39, 3, 62, 61]),
        (22, 2, [34, 13, 27, 93]),
        (24, 6, [76, 31, 84, 44]),
        (28, 2, [24, 27, 27, 86]),
        (30, 4, [40, 3, 72, 71]),
        (34, 4, [54, 2, 50, 83]),
        (47, 4, [46, 45, 56, 81]),
        (22, 1, [28, 7, 15, 89]),
        (28, 1, [12, 15, 19, 77]),
        (30, 5, [53, 6, 79, 68]),
        (34, 1, [40, 7, 17, 92]),
    ] {
        let tolerance = if eighth % 2 == 0 { 2.1 } else { 1.1 };
        let outline = points(shape);
        let i = eighth * (outline.len() / 2 - 1) / 8;
        let [tx, ty] = outline[i];
        let [bx, by] = outline[outline.len() - 1 - i];
        for (actual, target) in [tx, ty, bx, by].into_iter().zip(expected) {
            assert!(
                (actual * 100. - f64::from(target)).abs() < tolerance,
                "모양 {shape}, {eighth}/8"
            );
        }
    }

    // 원통의 1/2과 3/4 사이에서 아랫선은 두 표본을 곧게 이은 선보다 위로 휜다.
    let cylinder = points(20);
    let i = (cylinder.len() / 2 - 1) * 5 / 8;
    assert!((cylinder[cylinder.len() - 1 - i][1] - 0.625).abs() < 0.015);

    for (shape, reflected, horizontal) in [
        (20, 21, true),
        (22, 23, false),
        (24, 25, false),
        (25, 26, true),
        (24, 27, true),
        (28, 29, false),
        (30, 31, true),
        (34, 35, false),
    ] {
        let a = points(shape);
        let b = points(reflected);
        let n = a.len() / 2;
        for (i, [x, y]) in a.iter().copied().enumerate() {
            let (j, expected) = if horizontal {
                (i / n * n + (n - 1 - i % n), [1.0 - x, y])
            } else {
                (a.len() - 1 - i, [x, 1.0 - y])
            };
            for (actual, target) in b[j].into_iter().zip(expected) {
                assert!((actual - target).abs() < 0.0011, "모양 {shape}, 점 {i}");
            }
        }
    }
}

#[test]
fn text_art_keeps_single_glyphs_and_groups_lines_in_the_printed_bands() {
    let mut core = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
    let (p, c) = edit_art_shape(&mut core, r#"{"fillType":"solid","fillBgColor":255}"#);
    let mut render = |shape: i32, text: &str| {
        let props =
            serde_json::json!({"text":text, "shape":shape, "shadowType":0, "lineSpacing":120});
        core.set_text_art_native(0, p, c, &props.to_string())
            .unwrap();
        let svg = core.render_page_svg_native(0).unwrap();
        assert_eq!(text_art(&core).text_art.unwrap().text, text);
        text.chars()
            .filter(|ch| !matches!(ch, '\n' | '\u{200b}'))
            .map(|ch| {
                let tag = format!(">{ch}</text>");
                let glyph = svg
                    .lines()
                    .find(|line| line.contains(&tag))
                    .unwrap_or_else(|| panic!("모양 {shape}, 사라진 글자 {ch}"));
                let attr = |key: &str| {
                    glyph
                        .split_once(key)
                        .unwrap()
                        .1
                        .split('"')
                        .next()
                        .unwrap()
                        .parse::<f64>()
                        .unwrap()
                };
                assert!(attr("font-size=\"") > 0.0);
                let rotation = glyph
                    .split_once("rotate(")
                    .unwrap()
                    .1
                    .split(',')
                    .next()
                    .unwrap()
                    .parse::<f64>()
                    .unwrap();
                (attr(" x=\""), attr(" y=\""), rotation, attr("font-size=\""))
            })
            .collect::<Vec<_>>()
    };
    // 한컴 HWP와 HWPX에서 50pt 직사각형에 120% 간격으로 두 줄을 넣으면
    // 모든 글자가 위에서부터 50/2.2pt인 띠 하나에 나란히 놓인다.
    let full = render(42, "가나다라");
    for (text, scale, breaks) in [("가나\n다라", 2.2, 1.), ("가\n나다\n라", 3.4, 2.)] {
        let band = render(42, text);
        // 네 글자의 간격은 모두 같고 개행 하나마다 전체 폭에 0.1em을 더한다.
        let ratio = 4. / (4. + 0.1 * breaks);
        let stride = full[1].0 - full[0].0;
        let left = full[0].0 - stride / 2.;
        for (plain, band) in full.iter().zip(band) {
            let x = (band.0 - left) / (plain.0 - left);
            assert!((x - ratio).abs() < 0.003, "{text} 가로 위치 {x}");
            assert!((plain.3 - scale * band.3).abs() < 0.001);
            assert!((plain.1 - plain.3 / 2. - band.1 + band.3 / 2.).abs() < 0.001);
        }
    }
    for shape in [0, 17, 39, 42, 43, 44, 45, 46] {
        let glyphs = render(shape, "첫\n둘\n셋");
        assert!(glyphs.windows(2).all(|w| w[0].0 < w[1].0), "모양 {shape}");
    }
    for shape in [46, 48, 49, 50, 51, 52, 53, 54] {
        render(shape, "한");
        render(shape, "첫\n둘\n셋");
    }
    assert!((render(53, "가\n나")[1].2.abs() - 180.0).abs() < 0.001);
    assert!(render(52, "가\n나")[1].2.abs() < 0.001);
    let disk = render(46, "한글문서");
    assert!(disk
        .windows(2)
        .all(|w| w[0].0 < w[1].0 && (w[0].1 - w[1].1).abs() < 0.001));
    // 한 줄 원 1은 왼쪽 위부터, 2는 왼쪽 아래부터 읽는다.
    for shape in [50, 51] {
        let single = render(shape, "한");
        assert_eq!(render(shape, "한\u{200b}"), single);
        assert_eq!(render(shape, "\u{200b}한"), single);
        let q = render(shape, "가나\n다라");
        assert!(q[0].0 < q[1].0 && q[2].0 > q[3].0);
        assert_eq!(q[0].1 < q[2].1, shape == 50);
    }
    // 4~8줄도 한컴 인쇄본의 세 띠와 두 띠에 원래 글 순서대로 놓인다.
    for (n, first, middle) in [(4, 2, 1), (5, 2, 1), (6, 2, 2), (7, 3, 2), (8, 3, 2)] {
        let text = ["가", "나", "다", "라", "마", "바", "사", "아"][..n].join("\n");
        for shape in [52, 53, 54] {
            let q = render(shape, &text);
            let (top, bottom) = if shape == 54 {
                (n.div_ceil(2), n.div_ceil(2))
            } else {
                (first, first + middle)
            };
            let upper = q[..top]
                .iter()
                .map(|p| p.1)
                .fold(f64::NEG_INFINITY, f64::max);
            let lower = q[bottom..]
                .iter()
                .map(|p| p.1)
                .fold(f64::INFINITY, f64::min);
            assert!(upper < lower);
            assert!(q[top..bottom].iter().all(|p| p.1 > upper && p.1 < lower));
            if bottom + 1 < n {
                assert_eq!(q[bottom].0 > q[n - 1].0, shape == 53);
            }
        }
    }
}

#[test]
fn supplied_text_art_font_bends_a_single_letter_without_mutating_the_document() {
    let font = std::fs::read("tests/fixtures/fonts/RHWPEquationLatinOnly.ttf").unwrap();
    let mut doc = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
    let (p, c) = edit_art_shape(&mut doc, r#"{"width":15000,"height":6000}"#);
    doc.set_text_art_native(0, p, c, r#"{"fontName":"Latin","text":"H","shape":17}"#)
        .unwrap();
    let model = text_art(&doc);
    let original = doc.render_page_svg_native(0).unwrap();
    assert!(original.contains(">H</text>"));
    assert!(!doc.register_text_art_font_native("Latin", b"bad"));
    assert!(doc.register_text_art_font_native("Latin", &font));
    assert!(!doc.register_text_art_font_native("Latin", &font));
    let svg = doc.render_page_svg_native(0).unwrap();
    let outline = svg
        .lines()
        .find(|line| line.contains(r#"aria-label="H""#))
        .unwrap();
    // H의 곧은 가로획이 양쪽으로 굽고 원래 글자와 겹쳐 나오지 않는다.
    let path = outline.split_once(" d=\"").unwrap().1;
    assert!(path.contains('C') && path.contains('Z'), "{outline}");
    assert!(!svg.contains(">H</text>"));
    assert_eq!(text_art(&doc).text_art, model.text_art);
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert!(reopened.register_text_art_font_native("Latin", &font));
        let rendered = reopened.render_page_svg_native(0).unwrap();
        assert!(rendered.contains(r#"aria-label="H""#));
        let art = text_art(&reopened).text_art.unwrap();
        assert_eq!(
            (art.text.as_str(), art.font_name.as_str(), art.shape),
            ("H", "Latin", 17)
        );
    }
    assert!(doc.register_text_art_font_native("Latin", &[]));
    assert_eq!(original, doc.render_page_svg_native(0).unwrap());
}

#[test]
fn supplied_text_art_font_keeps_brush_shadow_and_fallback_glyphs() {
    let font = std::fs::read("tests/fixtures/fonts/RHWPEquationLatinOnly.ttf").unwrap();
    let mut doc = DocumentCore::from_bytes(&fixture("inflate_shadow.hwpx")).unwrap();
    let (p, c) = edit_art_shape(
        &mut doc,
        r#"{"fillType":"gradient","gradientType":1,"gradientAngle":45,"gradientColors":[255,65280],"gradientPositions":[0,100],"gradientStepCenter":50}"#,
    );
    doc.set_text_art_native(0, p, c, r#"{"fontName":"Latin","text":"H한"}"#)
        .unwrap();
    assert!(doc.register_text_art_font_native("Latin", &font));
    for shape in 0..=54 {
        doc.set_text_art_native(0, p, c, &format!(r#"{{"shape":{shape}}}"#))
            .unwrap();
        let svg = doc.render_page_svg_native(0).unwrap();
        let glyphs: Vec<_> = svg
            .lines()
            .filter(|s| s.contains(r#"aria-label="H""#))
            .collect();
        assert_eq!(glyphs.len(), 2, "{shape}");
        assert!(glyphs[0].contains(r##"fill="#000000""##));
        assert!(glyphs[1].contains(r#"fill="url(#"#));
        assert_eq!(svg.matches(">한</text>").count(), 2);
        if shape >= 48 {
            for glyph in glyphs {
                assert!(
                    !glyph.split_once(" d=\"").unwrap().1.contains('C'),
                    "{shape}"
                );
            }
        }
        assert!(!svg.contains("NaN") && !svg.contains("inf,"));
    }
}

#[test]
fn supplied_text_art_font_keeps_both_stems_past_the_right_edge() {
    let font = std::fs::read("tests/fixtures/fonts/RHWPEquationLatinOnly.ttf").unwrap();
    let mut doc = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
    let (p, c) = edit_art_shape(&mut doc, r#"{"width":15000,"height":6000}"#);
    assert!(doc.register_text_art_font_native("Latin", &font));
    let mut width = |spacing| {
        doc.set_text_art_native(
            0,
            p,
            c,
            &format!(r#"{{"fontName":"Latin","text":"H","shape":42,"charSpacing":{spacing}}}"#),
        )
        .unwrap();
        let svg = doc.render_page_svg_native(0).unwrap();
        let glyph = svg
            .lines()
            .find(|line| line.contains(r#"aria-label="H""#))
            .unwrap();
        let xs = glyph
            .split_once(" d=\"")
            .unwrap()
            .1
            .split(|c: char| c.is_ascii_alphabetic() || c.is_ascii_whitespace())
            .filter_map(|s| s.parse::<f64>().ok())
            .step_by(2);
        let (lo, hi) = xs.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), x| {
            (lo.min(x), hi.max(x))
        });
        let scale = glyph
            .split_once("scale(")
            .map(|(_, s)| s.split(',').next().unwrap().parse::<f64>().unwrap())
            .unwrap_or(1.);
        (hi - lo) * scale
    };
    // 글자 간격을 절반으로 줄이면 한 글자의 실제 폭은 두 배다. 오른쪽 세로획도 틀 밖에 그린다.
    let original = width(100);
    assert!(original > 0.);
    let wide = width(50);
    assert!((wide - 2. * original).abs() < 0.01, "{original} {wide}");
}

#[test]
fn supplied_text_art_font_turns_straight_stems_as_a_unit_on_an_arc() {
    let font = std::fs::read("tests/fixtures/fonts/RHWPEquationLatinOnly.ttf").unwrap();
    let mut doc = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
    let (p, c) = edit_art_shape(&mut doc, r#"{"width":15000,"height":6000}"#);
    assert!(doc.register_text_art_font_native("Latin", &font));
    for shape in 48..=51 {
        doc.set_text_art_native(
            0,
            p,
            c,
            &format!(r#"{{"fontName":"Latin","text":"HHHH","shape":{shape}}}"#),
        )
        .unwrap();
        let svg = doc.render_page_svg_native(0).unwrap();
        let paths: Vec<_> = svg
            .lines()
            .filter(|line| line.contains(r#"aria-label="H""#))
            .map(|line| line.split_once(" d=\"").unwrap().1)
            .collect();
        assert_eq!(paths.len(), 4);
        // 물결과 달리 아치·원은 직선으로만 된 H를 회전한다. 안쪽 획을 부채꼴로 줄이지 않는다.
        assert!(
            paths
                .iter()
                .all(|p| !p.contains('C') && p.matches('L').count() >= 11),
            "{shape}"
        );
    }
}

#[test]
fn supplied_text_art_font_fits_all_arc_strips_to_the_same_box() {
    let font = std::fs::read("tests/fixtures/fonts/RHWPEquationLatinOnly.ttf").unwrap();
    let mut doc = DocumentCore::from_bytes(&fixture("wave2.hwp")).unwrap();
    let (p, c) = edit_art_shape(&mut doc, r#"{"width":15000,"height":6000}"#);
    assert!(doc.register_text_art_font_native("Latin", &font));
    // 시험 글꼴의 I는 직사각형이다. 회전은 넓이를 바꾸지 않으므로 장평만 곱해
    // 두 줄을 이은 띠와 위아래로 나눈 띠의 인쇄 면적을 비교할 수 있다.
    let mut ink = |shape: i32, text: &str, spacing: i32| {
        let props = serde_json::json!({"fontName":"Latin","text":text,"shape":shape,"charSpacing":spacing,"lineSpacing":120});
        doc.set_text_art_native(0, p, c, &props.to_string())
            .unwrap();
        let svg = doc.render_page_svg_native(0).unwrap();
        let mut count = 0;
        let mut total = 0.;
        for glyph in svg
            .lines()
            .filter(|line| line.contains(r#"aria-label="I""#))
        {
            count += 1;
            let scale = glyph
                .split_once("scale(")
                .map(|(_, s)| s.split(',').next().unwrap().parse::<f64>().unwrap())
                .unwrap_or(1.);
            let path = glyph
                .split_once(" d=\"")
                .unwrap()
                .1
                .split('"')
                .next()
                .unwrap();
            let points = path
                .split(['M', 'L', 'Z', ' '])
                .filter(|s| !s.is_empty())
                .map(|s| s.parse::<f64>().unwrap())
                .collect::<Vec<_>>();
            let (dx, dy) = (points[2] - points[0], points[3] - points[1]);
            total += scale * (dx * (points[5] - points[1]) - dy * (points[4] - points[0])).abs();
        }
        assert_eq!(count, 16);
        total
    };
    for (shape, two, wide) in [
        (48, 0.453, 0.220),
        (49, 0.453, 0.220),
        (50, 0.441, 0.257),
        (51, 0.441, 0.257),
        (52, 0.942, 0.550),
        (53, 0.940, 0.544),
        (54, 0.469, 0.231),
    ] {
        let full = ink(shape, "IIIIIIIIIIIIIIII", 100);
        for (scale, fraction) in [(100, two), (170, wide)] {
            let ratio = ink(shape, "IIIIIIII\nIIIIIIII", scale) / full;
            assert!(
                (ratio - fraction).abs() < 0.012,
                "모양 {shape} 간격 {scale}: {ratio}"
            );
        }
    }
}
