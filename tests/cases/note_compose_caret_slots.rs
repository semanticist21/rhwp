//! 관계형. 각주·미주 글의 덧말·글자 겹침은 본문처럼 캐럿 한 칸이고, 그 칸의 폭은 그린 폭이다.
//! 종전에는 본말 글자 수만큼 칸을 세어, 덧말 뒤 캐럿이 본말 가운데에 서고 뒤 글자의 캐럿이 밀렸다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::wasm_api::HwpDocument;
use serde_json::Value;

const RUBY: &str =
    r#"{"kind":"ruby","mainText":"漢字","rubyText":"한자","below":false,"styleId":null}"#;
const OVERLAP: &str = r#"{"kind":"overlap","text":"12","shape":5,"innerSize":-3,"overlap":false}"#;

fn json(text: String) -> Value {
    serde_json::from_str(&text).unwrap()
}

/// `번호 자리(0·1) 가(2) [덧말·겹침](3) 나(4) 다(5) 끝(6)`인 주석과 그 컨트롤 번호.
fn note(endnote: bool, value: &str) -> (HwpDocument, usize) {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "본문 내용").unwrap();
    let inserted = json(
        if endnote {
            doc.insert_endnote_native(0, 0, 2)
        } else {
            doc.insert_footnote_native(0, 0, 2)
        }
        .unwrap(),
    );
    let control = inserted["controlIdx"].as_u64().unwrap() as usize;
    doc.insert_text_in_footnote_native(0, 0, control, 0, 2, "가나다")
        .unwrap();
    if value == RUBY {
        doc.insert_ruby_in_footnote(0, 0, control as u32, 0, 3, value)
            .unwrap();
    } else {
        doc.insert_char_overlap_in_footnote(0, 0, control as u32, 0, 3, value)
            .unwrap();
    }
    (doc, control)
}

#[test]
fn compose_in_notes_takes_one_drawn_caret_slot() {
    for endnote in [false, true] {
        for value in [RUBY, OVERLAP] {
            let (doc, control) = note(endnote, value);
            let xs: Vec<f64> = (2..=6)
                .map(|offset| {
                    json(
                        doc.get_cursor_rect_in_note_native(0, 0, control, 0, offset)
                            .unwrap(),
                    )["x"]
                        .as_f64()
                        .unwrap()
                })
                .collect();
            let widths: Vec<f64> = xs.windows(2).map(|pair| pair[1] - pair[0]).collect();
            let letter = widths[0];
            // 뒤 글자는 앞 글자와 폭이 같아 제자리에서 잰다.
            assert!(
                (widths[2] - letter).abs() < 0.5 && (widths[3] - letter).abs() < 0.5,
                "endnote={endnote} {value}: {xs:?}"
            );
            let expected = if value == RUBY { letter * 2.0 } else { letter };
            assert!(
                (widths[1] - expected).abs() < letter * 0.35,
                "endnote={endnote} {value}: 칸 폭 {} 기대 {expected} {xs:?}",
                widths[1]
            );
        }
    }
}

#[test]
fn footnote_hit_and_selection_use_the_same_slots() {
    let (doc, control) = note(false, RUBY);
    let rect = |offset: usize| {
        json(
            doc.get_cursor_rect_in_note_native(0, 0, control, 0, offset)
                .unwrap(),
        )
    };
    let x = |offset: usize| rect(offset)["x"].as_f64().unwrap();
    let y = rect(2)["y"].as_f64().unwrap() + rect(2)["height"].as_f64().unwrap() / 2.0;
    for offset in 2..6 {
        for (at, expected) in [(0.25, offset), (0.75, offset + 1)] {
            let hit = json(
                doc.hit_test_in_footnote_native(0, x(offset) + (x(offset + 1) - x(offset)) * at, y)
                    .unwrap(),
            );
            assert_eq!(hit["charOffset"], expected, "{offset} {at}: {hit}");
        }
    }
    let rects = json(
        doc.get_selection_rects_in_footnote_native(0, 0, 0, 3, 0, 4)
            .unwrap(),
    );
    assert_eq!(rects.as_array().unwrap().len(), 1, "{rects}");
    let width = rects[0]["width"].as_f64().unwrap();
    assert!((width - (x(4) - x(3))).abs() < 0.2, "{rects}");
}
