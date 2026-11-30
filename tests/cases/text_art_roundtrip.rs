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
