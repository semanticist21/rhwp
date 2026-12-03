//! 관계형 검사. 캡션이 있는 개체를 묶으면 캡션이 묶음 안의 글상자 자식이 되고, 캡션 글·글자 모양·문단 모양과
//! 개체에 대한 캡션 글자의 자리가 묶기 전과 같으며 HWP·HWPX 저장 뒤에도 남는지 본다.
//! 주석 갱신: 2026-12-02T21:00:00+09:00 (Asia/Seoul). 쪽 좌표 고정 검사는 없다(묶기 전후 상대 비교).
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::shape::ShapeObject;

const PNG: &[u8] = include_bytes!("../../assets/logo/logo-32.png");

/// 쪽 SVG 에서 글자 `ch` 의 (x, y) 자리들.
fn glyphs(core: &DocumentCore, ch: char) -> Vec<(f64, f64)> {
    let svg = core.render_page_svg_native(0).unwrap();
    let mut out = Vec::new();
    for part in svg.split("<text ").skip(1) {
        let Some(end) = part.find("</text>") else {
            continue;
        };
        let element = &part[..end];
        if !element.ends_with(&format!(">{ch}")) {
            continue;
        }
        // 이 text 요소의 여는 태그 안 속성만 읽는다.
        let tag = format!(
            " {}",
            &element[..element.find('>').unwrap_or(element.len())]
        );
        let attr = |name: &str| -> Option<f64> {
            let at = tag.find(&format!(" {name}=\""))? + name.len() + 3;
            tag[at..].split('"').next()?.parse().ok()
        };
        if let (Some(x), Some(y)) = (attr("x"), attr("y")) {
            out.push((x, y));
        }
    }
    out.sort_by(|a, b| a.partial_cmp(b).unwrap());
    out
}

fn picture_controls(core: &DocumentCore) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (pi, para) in core.document().sections[0].paragraphs.iter().enumerate() {
        for (ci, control) in para.controls.iter().enumerate() {
            if matches!(control, Control::Picture(_)) {
                out.push((pi, ci));
            }
        }
    }
    out
}

fn group(core: &DocumentCore) -> Option<&rhwp::model::shape::GroupShape> {
    core.document().sections[0]
        .paragraphs
        .iter()
        .flat_map(|p| p.controls.iter())
        .find_map(|c| match c {
            Control::Shape(shape) => match shape.as_ref() {
                ShapeObject::Group(g) => Some(g),
                _ => None,
            },
            _ => None,
        })
}

/// 묶음 자식 글상자의 (글, 글자 모양 번호들, 문단 모양 번호).
fn caption_boxes(core: &DocumentCore) -> Vec<(String, Vec<u32>, u16)> {
    let mut out: Vec<_> = group(core)
        .expect("묶음")
        .children
        .iter()
        .filter_map(|child| child.drawing()?.text_box.as_ref())
        .flat_map(|tb| tb.paragraphs.iter())
        .map(|p| {
            (
                p.text.clone(),
                p.char_shapes.iter().map(|s| s.char_shape_id).collect(),
                p.para_shape_id,
            )
        })
        .collect();
    out.sort();
    out
}

#[test]
fn grouping_captioned_pictures_turns_captions_into_text_boxes_in_place() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "본문").unwrap();
    for (x, y) in [(8000, 9000), (30000, 12000)] {
        core.insert_picture_native(
            0,
            0,
            0,
            &[],
            PNG,
            6000,
            6000,
            32,
            32,
            "png",
            "",
            Some(x),
            Some(y),
        )
        .unwrap();
    }
    let pictures = picture_controls(&core);
    assert_eq!(pictures.len(), 2);
    for (&(pi, ci), direction) in pictures.iter().zip(["Bottom", "Left"]) {
        core.set_picture_properties_native(
            0,
            pi,
            ci,
            &format!(
                r#"{{"hasCaption":true,"captionDirection":"{direction}","captionWidth":5000,"captionSpacing":300}}"#
            ),
        )
        .unwrap();
    }
    let originals: Vec<_> = core.document().sections[0]
        .paragraphs
        .iter()
        .flat_map(|p| p.controls.iter())
        .filter_map(|c| match c {
            Control::Picture(p) => p.caption.as_ref(),
            _ => None,
        })
        .flat_map(|c| c.paragraphs.iter())
        .map(|p| {
            (
                p.text.clone(),
                p.char_shapes
                    .iter()
                    .map(|s| s.char_shape_id)
                    .collect::<Vec<_>>(),
                p.para_shape_id,
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(originals.len(), 2);
    let before = glyphs(&core, '림');
    assert_eq!(before.len(), 2, "캡션 글자 둘");

    core.group_shapes_native(0, &pictures)
        .expect("캡션이 있는 개체도 묶는다");
    let g = group(&core).expect("묶음");
    assert_eq!(g.children.len(), 4, "그림 둘과 캡션 글상자 둘");
    assert!(g.children.iter().all(|child| match child {
        ShapeObject::Picture(p) => p.caption.is_none(),
        _ => true,
    }));
    let mut expected = originals.clone();
    expected.sort();
    assert_eq!(
        caption_boxes(&core),
        expected,
        "캡션 글·글자 모양·문단 모양"
    );
    let after = glyphs(&core, '림');
    assert_eq!(after.len(), 2);
    for (b, a) in before.iter().zip(&after) {
        assert!(
            (b.0 - a.0).abs() < 1.5 && (b.1 - a.1).abs() < 1.5,
            "캡션 글자 자리 {b:?} → {a:?}"
        );
    }
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(group(&reopened).unwrap().children.len(), 4);
        assert_eq!(
            caption_boxes(&reopened)
                .into_iter()
                .map(|(text, _, _)| text)
                .collect::<Vec<_>>(),
            expected
                .iter()
                .map(|(text, _, _)| text.clone())
                .collect::<Vec<_>>()
        );
        let saved = glyphs(&reopened, '림');
        for (b, a) in before.iter().zip(&saved) {
            assert!(
                (b.0 - a.0).abs() < 1.5 && (b.1 - a.1).abs() < 1.5,
                "저장 뒤 캡션 글자 자리 {b:?} → {a:?}"
            );
        }
    }
}
