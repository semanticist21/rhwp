//! 관계형 검사. 제목 차례 표시·여러 문단 필드·HWP 3.0 문단·다른 필드와 맞닿거나 안에 든 글에도 링크를
//! 넣고 고치고 풀며, 두 형식으로 저장해 다시 열어도 링크 범위·글·이웃 표지가 그대로인지 본다.
//! 한컴 12.30은 이런 문단의 글에도 [입력-하이퍼링크]를 건다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::hyperlink::HyperlinkTarget;
use rhwp::document_core::DocumentCore;
use rhwp::model::control::{Control, FieldType};
use rhwp::wasm_api::HwpDocument;
use std::io::{Cursor, Read, Write};

/// HWPX 로 저장한 본문 XML 을 고쳐 다시 연다.
fn rewrite_section(core: &DocumentCore, edit: impl Fn(&str) -> String) -> DocumentCore {
    let bytes = core.export_hwpx_native().unwrap();
    let mut input = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..input.len() {
        let mut entry = input.by_index(i).unwrap();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        let name = entry.name().expect("HWPX ZIP 엔트리 이름").to_string();
        if name == "Contents/section0.xml" {
            let xml = String::from_utf8(data).unwrap();
            let edited = edit(&xml);
            assert_ne!(edited, xml, "본문 XML 을 고치지 못했다");
            data = edited.into_bytes();
        }
        output
            .start_file(
                name,
                zip::write::SimpleFileOptions::default().compression_method(entry.compression()),
            )
            .unwrap();
        output.write_all(&data).unwrap();
    }
    DocumentCore::from_bytes(&output.finish().unwrap().into_inner()).unwrap()
}

/// 줄마다 한 문단인 빈 문서.
fn lines(texts: &[&str]) -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    for (i, text) in texts.iter().enumerate() {
        if i > 0 {
            let end = texts[i - 1].chars().count();
            doc.split_paragraph_native(0, i - 1, end, None).unwrap();
        }
        doc.insert_text_native(0, i, 0, text).unwrap();
    }
    doc
}

fn roundtrips(core: &DocumentCore) -> Vec<DocumentCore> {
    [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ]
    .iter()
    .map(|bytes| DocumentCore::from_bytes(bytes).unwrap())
    .collect()
}

/// 문단의 (링크 시작, 끝, 주소) 목록.
fn links(core: &DocumentCore, para: usize) -> Vec<(usize, usize, String)> {
    core.hyperlinks_native(&HyperlinkTarget::body(0, para))
        .unwrap()
        .into_iter()
        .map(|link| (link.start, link.end, link.uri))
        .collect()
}

fn texts(core: &DocumentCore) -> Vec<String> {
    core.document().sections[0]
        .paragraphs
        .iter()
        .map(|p| p.text.clone())
        .collect()
}

/// 하이퍼링크가 아닌 필드의 (문단, 시작 문단에서 닫히는지) 목록과 고아 끝 표지 문단.
fn other_fields(core: &DocumentCore) -> (Vec<(usize, bool)>, Vec<usize>) {
    let paragraphs = &core.document().sections[0].paragraphs;
    let begins = paragraphs
        .iter()
        .enumerate()
        .flat_map(|(index, p)| {
            p.controls
                .iter()
                .enumerate()
                .filter(
                    |(_, c)| matches!(c, Control::Field(f) if f.field_type != FieldType::Hyperlink),
                )
                .map(move |(ci, _)| {
                    (
                        index,
                        p.field_ranges.iter().any(|range| range.control_idx == ci),
                    )
                })
        })
        .collect();
    let ends = paragraphs
        .iter()
        .enumerate()
        .filter(|(_, p)| !p.orphan_field_ends.is_empty())
        .map(|(index, _)| index)
        .collect();
    (begins, ends)
}

#[test]
fn links_go_into_every_paragraph_of_a_multi_paragraph_field() {
    // 한컴 차례 만들기(필드로 넣기)는 차례 전체를 여러 문단에 걸친 필드로 감싼다.
    let doc = lines(&["첫째 차례", "둘째 차례", "셋째 차례"]);
    let mut core = rewrite_section(&doc, |xml| {
        let begin = r#"<hp:ctrl><hp:fieldBegin id="9" type="TABLEOFCONTENTS" name="" editable="0" dirty="0" zorder="-1" fieldid="9" metaTag=""><hp:parameters cnt="1" name=""><hp:integerParam name="Prop">8</hp:integerParam></hp:parameters></hp:fieldBegin></hp:ctrl><hp:t>첫째 차례</hp:t>"#;
        let end =
            r#"<hp:t>셋째 차례</hp:t><hp:ctrl><hp:fieldEnd beginIDRef="9" fieldid="9"/></hp:ctrl>"#;
        xml.replacen("<hp:t>첫째 차례</hp:t>", begin, 1)
            .replacen("<hp:t>셋째 차례</hp:t>", end, 1)
    });
    let fields = other_fields(&core);
    assert_eq!(fields, (vec![(0, false)], vec![2]));
    for para in 0..3 {
        core.insert_hyperlink_native(
            &HyperlinkTarget::body(0, para),
            0,
            2,
            &format!("https://example.com/{para}"),
        )
        .unwrap_or_else(|e| panic!("{para}번 문단: {e}"));
    }
    let expected: Vec<_> = (0..3)
        .map(|para| vec![(0, 2, format!("https://example.com/{para}"))])
        .collect();
    let saved = roundtrips(&core);
    for reopened in std::iter::once(&core).chain(&saved) {
        assert_eq!(texts(reopened), ["첫째 차례", "둘째 차례", "셋째 차례"]);
        assert_eq!(
            (0..3).map(|p| links(reopened, p)).collect::<Vec<_>>(),
            expected
        );
        assert_eq!(
            other_fields(reopened),
            fields,
            "차례 필드는 세 문단을 그대로 감싼다"
        );
    }
    // 고치고 풀기도 같은 문단에서 한다.
    let id = core
        .hyperlinks_native(&HyperlinkTarget::body(0, 2))
        .unwrap()[0]
        .field_id;
    assert!(core
        .update_hyperlink_native(&HyperlinkTarget::body(0, 2), id, "https://example.org")
        .unwrap());
    assert!(core
        .replace_hyperlink_text_native(&HyperlinkTarget::body(0, 2), id, "셋")
        .unwrap());
    let id = core
        .hyperlinks_native(&HyperlinkTarget::body(0, 1))
        .unwrap()[0]
        .field_id;
    core.remove_hyperlink_native(&HyperlinkTarget::body(0, 1), id)
        .unwrap();
    for reopened in roundtrips(&core) {
        assert_eq!(texts(&reopened), ["첫째 차례", "둘째 차례", "셋 차례"]);
        assert_eq!(links(&reopened, 1), []);
        assert_eq!(links(&reopened, 2), [(0, 1, "https://example.org".into())]);
        assert_eq!(other_fields(&reopened), fields);
    }
}

#[test]
fn links_go_beside_title_marks() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "제목 글자").unwrap();
    assert!(core.insert_title_mark_native(0, 0, 3, false).unwrap());
    let marks = |core: &DocumentCore| {
        core.document().sections[0].paragraphs[0]
            .title_marks
            .iter()
            .map(|mark| mark.char_idx)
            .collect::<Vec<_>>()
    };
    core.insert_hyperlink_native(&HyperlinkTarget::body(0, 0), 0, 5, "https://example.com")
        .unwrap();
    for reopened in roundtrips(&core) {
        assert_eq!(texts(&reopened), ["제목 글자"]);
        assert_eq!(links(&reopened, 0), [(0, 5, "https://example.com".into())]);
        assert_eq!(marks(&reopened), [3]);
    }
    let id = core
        .hyperlinks_native(&HyperlinkTarget::body(0, 0))
        .unwrap()[0]
        .field_id;
    core.remove_hyperlink_native(&HyperlinkTarget::body(0, 0), id)
        .unwrap();
    for reopened in roundtrips(&core) {
        assert_eq!(links(&reopened, 0), []);
        assert_eq!(marks(&reopened), [3]);
    }
}

#[test]
fn links_go_into_hwp3_paragraphs() {
    let bytes = std::fs::read("samples/hwp3-sample.hwp").unwrap();
    let mut core = DocumentCore::from_bytes(&bytes).unwrap();
    assert_eq!(core.document().header.version.major, 3);
    let para = core.document().sections[0]
        .paragraphs
        .iter()
        .position(|p| p.text.chars().count() >= 4 && p.controls.is_empty())
        .expect("글만 든 문단");
    let text = core.document().sections[0].paragraphs[para].text.clone();
    core.insert_hyperlink_native(&HyperlinkTarget::body(0, para), 1, 3, "https://example.com")
        .unwrap();
    for reopened in roundtrips(&core) {
        assert_eq!(reopened.document().sections[0].paragraphs[para].text, text);
        assert_eq!(
            links(&reopened, para),
            [(1, 3, "https://example.com".into())]
        );
    }
}

#[test]
fn links_nest_inside_or_around_other_fields_but_not_across_their_ends() {
    let target = HyperlinkTarget::body(0, 0);
    // (먼저 건 링크, 다음 링크): 안에 든 링크, 같은 처음에서 감싸는 링크, 같은 끝에서 감싸는 링크, 같은 범위.
    for (first, second) in [
        ((1, 5), (2, 4)),
        ((1, 3), (1, 5)),
        ((3, 5), (1, 5)),
        ((1, 5), (1, 5)),
    ] {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가나다라마바").unwrap();
        core.insert_hyperlink_native(&target, first.0, first.1, "https://a.example")
            .unwrap();
        core.insert_hyperlink_native(&target, second.0, second.1, "https://b.example")
            .unwrap_or_else(|e| panic!("{first:?} 뒤 {second:?}: {e}"));
        let mut expected = vec![
            (first.0, first.1, "https://a.example".to_string()),
            (second.0, second.1, "https://b.example".to_string()),
        ];
        expected.sort();
        let sorted = |core: &DocumentCore| {
            let mut found = links(core, 0);
            found.sort();
            found
        };
        let saved = roundtrips(&core);
        for reopened in std::iter::once(&core).chain(&saved) {
            assert_eq!(texts(reopened), ["가나다라마바"]);
            assert_eq!(sorted(reopened), expected, "{first:?} 뒤 {second:?}");
        }
    }
    // 다른 링크의 한쪽 끝에만 걸친 범위는 필드 표지가 엇갈리므로 받지 않는다.
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "가나다라마바").unwrap();
    core.insert_hyperlink_native(&target, 1, 4, "https://a.example")
        .unwrap();
    assert!(core
        .insert_hyperlink_native(&target, 2, 5, "https://b.example")
        .is_err());
}
