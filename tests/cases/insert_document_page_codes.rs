//! 표 칸·글상자에 끼워 넣은 문서의 머리말·꼬리말·쪽 번호 위치를 한컴 12.30처럼 쪽에 그린다.
//!
//! 한컴 12.30 Mac(2026-12-23): 머리말 "SRCHEAD", 꼬리말 "SRCFOOT", 쪽 번호 위치(가운데 아래, 줄표)를 둔
//! 문서를 입력 > 문서 끼워 넣기로 글상자와 표 칸에 넣어 저장했다(`hancom-text-box.hwp`, `hancom-cell.hwp`).
//! 한컴은 그 부호를 글상자·칸 문단에 두고, 화면과 PDF에는 본문에 둔 것처럼 머리말·꼬리말·"- 1 -"을 그린다.
//! 고치기 전에는 칸의 것만 그리고 글상자의 것은 그리지 않았으며, 끼워 넣을 때 머리말·꼬리말을 버렸다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::wasm_api::HwpDocument;

fn open(name: &str) -> HwpDocument {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures/insert_document_page_codes")
        .join(name);
    HwpDocument::from_bytes(&std::fs::read(path).unwrap()).unwrap()
}

/// 첫 쪽에 그린 글을 줄(위에서 아래)마다 모은다. 빈칸은 뺀다.
fn lines(doc: &HwpDocument) -> Vec<(f64, String)> {
    let svg = doc.render_page_svg_native(0).unwrap();
    let attr = |tag: &str, name: &str| -> f64 {
        let at = tag.find(&format!(" {name}=\"")).unwrap() + name.len() + 3;
        tag[at..].split('"').next().unwrap().parse().unwrap()
    };
    let mut glyphs: Vec<(f64, f64, String)> = svg
        .split("<text")
        .skip(1)
        .map(|piece| {
            let (tag, rest) = piece.split_once('>').unwrap();
            let text = rest.split("</text>").next().unwrap().trim().to_string();
            (attr(tag, "y"), attr(tag, "x"), text)
        })
        .collect();
    glyphs.sort_by(|a, b| a.partial_cmp(b).unwrap());
    let mut lines: Vec<(f64, String)> = Vec::new();
    for (y, _, text) in glyphs {
        match lines.last_mut() {
            Some((last, line)) if (*last - y).abs() < 0.5 => line.push_str(&text),
            _ => lines.push((y, text)),
        }
    }
    lines
}

fn texts(doc: &HwpDocument) -> Vec<String> {
    lines(doc).into_iter().map(|(_, text)| text).collect()
}

const PAGE: [&str; 5] = ["SRCHEAD", "HOSTBODY", "SRCBODY", "SRCFOOT", "-1-"];

#[test]
fn page_codes_inside_a_text_box_or_cell_are_drawn_on_the_page() {
    let cell = lines(&open("hancom-cell.hwp"));
    let text_box = lines(&open("hancom-text-box.hwp"));
    for found in [&cell, &text_box] {
        let found: Vec<&str> = found.iter().map(|(_, text)| text.as_str()).collect();
        assert_eq!(found, PAGE);
    }
    // 머리말·꼬리말·쪽 번호는 칸에 들었든 글상자에 들었든 같은 자리다.
    for index in [0, 3, 4] {
        assert!((cell[index].0 - text_box[index].0).abs() < 0.1);
    }
}

#[test]
fn inserting_a_document_into_a_text_box_keeps_its_header_and_footer() {
    let paste = |keep: bool| {
        let mut source = open("source.hwp");
        source.copy_selection_native(0, 0, 0, 0, 7).unwrap();
        let fragment = HwpDocument::from_bytes(&source.export_clipboard_native().unwrap()).unwrap();
        let mut host = open("host-text-box.hwp");
        host.import_clipboard_with_styles_native(fragment.document(), None)
            .unwrap();
        host.set_paste_keeps_header_footer(keep);
        host.paste_internal_in_cell_by_path_native(0, 0, &[(2, 0, 0)], 0)
            .unwrap();
        host.set_paste_keeps_header_footer(false);
        host
    };
    // 보통 붙이기는 본문의 머리말·꼬리말을 글상자에 들이지 않는다.
    assert_eq!(texts(&paste(false)), ["HOSTBODY", "SRCBODY", "-1-"]);
    let host = paste(true);
    assert_eq!(texts(&host), PAGE);
    let hwp = HwpDocument::from_bytes(&host.export_hwp_native().unwrap()).unwrap();
    assert_eq!(texts(&hwp), PAGE);
    let hwpx = HwpDocument::from_bytes(&host.export_hwpx_native().unwrap()).unwrap();
    assert_eq!(texts(&hwpx), PAGE);
}

/// 표 칸·글상자 문단에 든 머리말·꼬리말도 그 쪽의 편집 대상이고 그 자리에서 고친다. 고친 글은 HWP·HWPX로
/// 저장해도 같은 부호에 남고, 지우면 쪽에서 사라진다.
#[test]
fn a_header_or_footer_hosted_in_a_cell_or_text_box_is_edited_in_place() {
    for name in ["hancom-cell.hwp", "hancom-text-box.hwp"] {
        let mut doc = open(name);
        for (is_header, before) in [(true, "SRCHEAD"), (false, "SRCFOOT")] {
            let target = doc
                .get_header_footer_edit_target_native(0, is_header)
                .unwrap();
            assert!(
                target.contains("\"sectionIndex\":0,\"applyTo\":0,\"active\":true"),
                "{name}: {target}"
            );
            let info = doc.get_header_footer_native(0, is_header, 0).unwrap();
            assert!(
                info.contains("\"exists\":true") && info.contains(before),
                "{name}: {info}"
            );
            // 부호가 든 칸·글상자까지의 경로를 알린다. 본문 직속 부호는 빈 경로다.
            assert!(!info.contains("\"hostPath\":[]"), "{name}: {info}");
            doc.insert_text_in_header_footer_native(0, is_header, 0, 0, 0, "새글")
                .unwrap();
            doc.delete_text_in_header_footer_native(0, is_header, 0, 0, 1, 1)
                .unwrap();
        }
        // 머리말·꼬리말 목록에도 실리고, 그린 쪽과 칸·글상자까지의 경로를 알린다.
        let list = doc.get_header_footer_list_native(0, false, 0).unwrap();
        assert_eq!(list.matches("\"pageIndex\":0").count(), 2, "{name}: {list}");
        assert!(
            !list.contains("\"hostPath\":[]") && list.contains("\"currentIndex\":1"),
            "{name}: {list}"
        );
        let edited = ["새SRCHEAD", "HOSTBODY", "SRCBODY", "새SRCFOOT", "-1-"];
        assert_eq!(texts(&doc), edited, "{name}");
        // 캐럿은 그린 머리말 글 위에 서고, 그 자리를 누르면 같은 문단을 가리킨다.
        let rect = doc
            .get_cursor_rect_in_header_footer_native(0, true, 0, 0, 1, 0)
            .unwrap();
        let number = |json: &str, key: &str| -> f64 {
            let at = json.find(&format!("\"{key}\":")).unwrap() + key.len() + 3;
            json[at..]
                .split([',', '}'])
                .next()
                .unwrap()
                .parse()
                .unwrap()
        };
        let (x, y) = (number(&rect, "x"), number(&rect, "y"));
        let head = lines(&doc)[0].0;
        assert!(
            y < head && head < y + number(&rect, "height"),
            "{name}: {rect}"
        );
        let hit = doc
            .hit_test_in_header_footer_native(0, true, x + 1.0, y + 2.0)
            .unwrap();
        assert!(
            hit.contains("\"hit\":true") && hit.contains("\"paraIndex\":0"),
            "{name}: {hit}"
        );
        for bytes in [
            doc.export_hwp_native().unwrap(),
            doc.export_hwpx_native().unwrap(),
        ] {
            let saved = HwpDocument::from_bytes(&bytes).unwrap();
            assert_eq!(texts(&saved), edited, "{name}");
            // 부호는 새로 생기지 않고 칸·글상자 문단에 그대로 있다.
            let body = &saved.document().sections[0].paragraphs;
            assert!(
                !body.iter().flat_map(|para| &para.controls).any(|control| {
                    matches!(
                        control,
                        rhwp::model::control::Control::Header(_)
                            | rhwp::model::control::Control::Footer(_)
                    )
                }),
                "{name}"
            );
        }
        // 그 쪽에 그리지 않을 때의 편집 화면도 칸·글상자 안 부호를 찾는다.
        doc.build_header_footer_edit_preview_tree(0, 0, false, 0)
            .unwrap_or_else(|error| panic!("{name}: {error}"));
        doc.delete_header_footer_native(0, true, 0).unwrap();
        assert_eq!(
            texts(&doc),
            ["HOSTBODY", "SRCBODY", "새SRCFOOT", "-1-"],
            "{name}"
        );
    }
}

/// 머리말 마당도 표 칸·글상자 문단에 든 부호의 글을 바꾼다. 띠가 든 마당은 그 머리말 안에 띠를 넣는다.
#[test]
fn a_header_template_fills_the_header_hosted_in_a_cell_or_text_box() {
    let hosted_in_body = |doc: &HwpDocument| {
        doc.document().sections[0]
            .paragraphs
            .iter()
            .flat_map(|para| &para.controls)
            .any(|control| matches!(control, rhwp::model::control::Control::Header(_)))
    };
    for name in ["hancom-cell.hwp", "hancom-text-box.hwp"] {
        for template in [2, 7, 12, 17] {
            let mut doc = open(name);
            doc.apply_hf_template_native(0, true, 0, template)
                .unwrap_or_else(|error| panic!("{name} 마당 {template}: {error}"));
            assert!(!hosted_in_body(&doc), "{name} 마당 {template}");
            // 머리말 글 자리에 쪽 번호가 든다.
            assert_eq!(
                texts(&doc),
                ["1", "HOSTBODY", "SRCBODY", "SRCFOOT", "-1-"],
                "{name} 마당 {template}"
            );
            let shapes = doc
                .get_header_footer_native(0, true, 0)
                .unwrap()
                .contains("\"paraCount\":2");
            assert_eq!(shapes, template == 12, "{name} 마당 {template}");
        }
    }
}
