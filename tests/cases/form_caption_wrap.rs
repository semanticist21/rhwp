//! 자동 줄 바꿈(WordWrap) 양식 캡션. 줄 나눔과 자리는 한글 12.30 Mac이 인쇄한 PDF의 글 자리에서 쟀다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::renderer::form_appearance::{form_drawing, FormDrawing};
use rhwp::renderer::render_tree::{BoundingBox, RenderNode, RenderNodeType};

fn document() -> DocumentCore {
    DocumentCore::from_bytes(include_bytes!("../fixtures/form_caption_wrap.hwpx")).unwrap()
}

/// 표본의 n번째 양식을 그린 결과와 그 상자.
fn drawing(core: &DocumentCore, name: &str) -> (FormDrawing, BoundingBox) {
    fn find<'a>(node: &'a RenderNode, name: &str) -> Option<&'a RenderNode> {
        let hit = matches!(&node.node_type, RenderNodeType::FormObject(form) if form.name == name);
        hit.then_some(node)
            .or_else(|| node.children.iter().find_map(|child| find(child, name)))
    }
    let tree = core.build_page_render_tree(0).unwrap();
    let node = find(&tree.root, name).unwrap_or_else(|| panic!("{name}"));
    let RenderNodeType::FormObject(form) = &node.node_type else {
        unreachable!()
    };
    (form_drawing(form, node.bbox), node.bbox)
}

#[test]
fn word_wrapped_captions_break_and_sit_like_hancom() {
    let core = document();
    // (양식, 자를 자리의 왼쪽·위 여백, 상자 위에서 첫 기준선까지, 줄 간격, 줄)
    let cases: [(&str, [f64; 2], f64, f64, &[&str]); 14] = [
        (
            "F1",
            [5.0, 5.0],
            19.4,
            21.3,
            &["가나다라마", "바사아자차", "카타"],
        ),
        (
            "F2",
            [5.0, 5.0],
            23.0,
            21.3,
            &["가나다라마바", "사아자차카타"],
        ),
        // 낱말 가운데서도 나누고, 줄 끝의 빈칸은 그 줄에 남는다.
        ("F3", [5.0, 5.0], 19.4, 21.3, &["확인 버", "튼 여러 ", "줄"]),
        (
            "F4",
            [5.0, 5.0],
            19.4,
            21.3,
            &["Hello wide w", "orld caption", " text"],
        ),
        ("F5", [5.0, 5.0], 33.6, 21.3, &["한 줄"]),
        (
            "F6",
            [5.0, 5.0],
            23.0,
            21.3,
            &["가나 R&D 다라", "마바 사아자"],
        ),
        // 테두리가 안쪽 여백보다 넓은 단추에는 글이 없다.
        ("F7", [5.0, 5.0], 0.0, 0.0, &[]),
        // 테두리가 없으면 3px, 평면이면 4px 안쪽이다.
        ("F8", [3.0, 3.0], 17.3, 21.3, &["가나다라마", "바사아자차"]),
        ("F9", [4.0, 4.0], 18.2, 21.3, &["가나다라마", "바사아자차"]),
        // 한 글자보다 좁아도 한 줄에 한 글자씩 놓고, 보이지 않는 아래 줄은 그리지 않는다.
        ("F10", [5.0, 5.0], 19.4, 21.3, &["가", "나"]),
        // 굴림, 맑은 고딕, 20pt 함초롬바탕.
        ("F11", [5.0, 5.0], 43.0, 13.3, &["가나다라마", "바사아자차"]),
        ("F12", [5.0, 5.0], 37.4, 22.1, &["가나다라마", "바사아자차"]),
        (
            "F13",
            [5.0, 5.0],
            33.7,
            42.7,
            &["가나다라", "마바사아", "자차"],
        ),
        // 선택 상자는 아이콘 뒤에서 왼쪽을 맞춘다.
        ("F14", [17.3, 3.0], 17.3, 21.3, &["가나다라", "마바사아"]),
    ];
    for (name, inset, first, pitch, expected) in cases {
        let (drawing, bbox) = drawing(&core, name);
        assert!(drawing.label.is_none(), "{name}");
        let caption = drawing.wrapped.expect(name);
        let lines: Vec<&str> = caption
            .lines
            .iter()
            .map(|line| line.text.as_str())
            .collect();
        assert_eq!(lines, expected, "{name}");
        let near = |a: f64, b: f64, what: &str| {
            assert!((a - b).abs() < 0.6, "{name} {what}: {a} != {b}");
        };
        near(caption.clip.x - bbox.x, inset[0], "왼쪽");
        near(caption.clip.y - bbox.y, inset[1], "위");
        for (i, line) in caption.lines.iter().enumerate() {
            near(line.baseline - bbox.y, first + pitch * i as f64, "기준선");
            if name == "F14" {
                near(line.x, caption.clip.x, "왼쪽 맞춤");
            }
        }
    }
    // 줄마다 가운데에 놓는다: F1의 다섯 글자 줄은 안쪽 왼쪽에서 2.7px, 두 글자 줄은 22.1px이다.
    let (drawing, bbox) = drawing(&core, "F1");
    let xs: Vec<f64> = drawing.labels().map(|line| line.x - bbox.x - 5.0).collect();
    for (x, wanted) in xs.iter().zip([2.7, 2.7, 22.1]) {
        assert!((x - wanted).abs() < 1.0, "{xs:?}");
    }
}

#[test]
fn wrapped_captions_are_clipped_inside_the_form_in_svg() {
    let core = document();
    let (_, bbox) = drawing(&core, "F1");
    let svg = core.render_page_svg_native(0).unwrap();
    let xml = roxmltree::Document::parse(&svg).unwrap();
    let line = xml
        .descendants()
        .find(|n| n.has_tag_name("text") && n.text() == Some("카타"))
        .expect("셋째 줄");
    let clip = line
        .ancestors()
        .find_map(|n| n.attribute("clip-path"))
        .and_then(|url| url.strip_prefix("url(#")?.strip_suffix(')'))
        .unwrap();
    let rect = xml
        .descendants()
        .find(|n| n.attribute("id") == Some(clip))
        .and_then(|n| n.descendants().find(|n| n.has_tag_name("rect")))
        .unwrap();
    let height: f64 = rect.attribute("height").unwrap().parse().unwrap();
    assert!((height - (bbox.height - 10.0)).abs() < 0.1, "{height}");
    // 줄을 바꾸지 않는 단추는 한 줄 그대로다.
    let (plain, _) = drawing(&core, "F16");
    assert_eq!(plain.label.unwrap().text, "가나다라마바사아자차");
    assert!(plain.wrapped.is_none());
}

#[test]
fn single_line_caption_sits_by_its_font_like_hancom() {
    // 한글 12.30은 60px 단추의 10pt 함초롬바탕 캡션 기준선을 위에서 33.6px에 둔다.
    let (drawing, bbox) = drawing(&document(), "F16");
    let baseline = drawing.label.unwrap().baseline - bbox.y;
    assert!((baseline - 33.6).abs() < 0.3, "{baseline}");
}
