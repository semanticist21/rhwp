//! 문서 한 곳이 어긋나거나 깨졌다고 문서 전체를 열지 못하면 안 된다. 읽을 수 있는 부분은 열고, 빠진
//! 내용이 있으면 `partially_read`로 알린다. 읽은 것이 없으면 빈 문서로 꾸미지 않고 오류로 끝낸다.

use std::io::{Cursor, Read, Write};
use std::path::Path;

use rhwp::document_core::DocumentCore;
use rhwp::parser::{parse_document_with_metadata, ParsedDocument};
use zip::write::SimpleFileOptions;

const DELETED: &str = r#"<hh:trackChanges itemCnt="2"><hh:trackChange type="Delete" date="2023-07-03T23:04:00Z" authorID="1" hide="1" id="1"/><hh:trackChange type="Insert" date="2023-07-03T23:04:00Z" authorID="1" hide="0" id="2"/></hh:trackChanges>"#;

fn sample(name: &str) -> Vec<u8> {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("samples")
        .join(name);
    std::fs::read(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
}

/// 빈 HWPX의 엔트리를 `edit`로 바꾼다. `None`을 돌려주면 그 엔트리를 뺀다.
fn hwpx(edit: impl Fn(&str, String) -> Option<(String, String)>) -> Vec<u8> {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let bytes = core.export_hwpx_native().unwrap();
    let mut source = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..source.len() {
        let mut entry = source.by_index(index).unwrap();
        let name = entry.name().unwrap().into_owned();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        let (name, data) = match String::from_utf8(data) {
            Ok(text) => match edit(&name, text) {
                Some((name, text)) => (name, text.into_bytes()),
                None => continue,
            },
            Err(error) => (name, error.into_bytes()),
        };
        out.start_file(name, SimpleFileOptions::default()).unwrap();
        out.write_all(&data).unwrap();
    }
    out.finish().unwrap().into_inner()
}

/// 본문 끝에 `body` 문단들을 더하고 머리에 변경 기록을 둔 HWPX.
fn with_body(changes: &str, body: &str) -> Vec<u8> {
    hwpx(|name, text| {
        let text = match name {
            "Contents/header.xml" => text.replace("</hh:head>", &format!("{changes}</hh:head>")),
            "Contents/section0.xml" => text.replace("</hs:sec>", &format!("{body}</hs:sec>")),
            _ => text,
        };
        Some((name.to_owned(), text))
    })
}

fn p(text: &str) -> String {
    format!(
        r#"<hp:p id="1" paraPrIDRef="0" styleIDRef="0" pageBreak="0" columnBreak="0" merged="0"><hp:run charPrIDRef="0"><hp:t>{text}</hp:t></hp:run></hp:p>"#
    )
}

fn texts(parsed: &ParsedDocument) -> Vec<String> {
    parsed
        .document
        .sections
        .iter()
        .flat_map(|section| &section.paragraphs)
        .map(|paragraph| paragraph.text.clone())
        .collect()
}

/// 첫(빈) 문단 뒤의 글.
fn body(bytes: &[u8]) -> (Vec<String>, bool) {
    let parsed = parse_document_with_metadata(bytes).expect("열려야 한다");
    let partially_read = parsed.partially_read;
    (texts(&parsed).split_off(1), partially_read)
}

/// 기대값은 같은 문서를 한컴 12.30으로 열어 본 화면이다.
#[test]
fn hidden_change_ranges_pair_like_hancom_and_never_reject_the_document() {
    let begin = r#"<hp:deleteBegin Id="1" TcId="1"/>"#;
    let end = r#"<hp:deleteEnd Id="1" TcId="1" paraend="0"/>"#;
    for (name, text, expected) in [
        ("짝이 맞는 영역", format!("가{begin}나{end}다"), "가다"),
        ("닫히지 않은 시작", format!("가{begin}나다"), "가나다"),
        (
            "끝의 기록 번호가 다르다",
            format!(r#"가{begin}나<hp:deleteEnd Id="1" TcId="0" paraend="0"/>다"#),
            "가다",
        ),
        (
            "같은 영역이 두 번 시작한다",
            format!("가{begin}나{begin}다{end}라"),
            "가나라",
        ),
        (
            "기록 번호가 없는 영역",
            format!(
                r#"가<hp:deleteBegin Id="9"/>나<hp:deleteEnd Id="9" paraend="0"/>다{begin}라{end}마"#
            ),
            "가나다마",
        ),
        (
            "영역 번호가 없는 시작",
            r#"가<hp:deleteBegin TcId="1"/>나다"#.to_owned(),
            "가나다",
        ),
        (
            "숨은 글 안에서 닫히지 않은 시작",
            format!(r#"가{begin}나<hp:deleteBegin Id="2" TcId="1"/>다{end}라"#),
            "가라",
        ),
    ] {
        let bytes = with_body(DELETED, &(p(&text) + &p("다음")));
        let expected = (vec![expected.to_owned(), "다음".to_owned()], false);
        assert_eq!(body(&bytes), expected, "{name}");
        // 저장하고 다시 열어도 보이던 글이 숨지 않는다.
        let core = DocumentCore::from_bytes(&bytes).unwrap();
        let hwpx = core.export_hwpx_native().unwrap();
        assert_eq!(body(&hwpx), expected, "{name}: HWPX");
        let hwp = core.export_hwp_native().unwrap();
        assert_eq!(body(&hwp), expected, "{name}: HWP");
    }
    // 시작과 끝이 다른 문단에 있으면 어느 쪽도 숨기지 않는다.
    let bytes = with_body(
        DELETED,
        &(p(&format!("가{begin}나")) + &p(&format!("다{end}라"))),
    );
    assert_eq!(body(&bytes).0, ["가나", "다라"]);
}

#[test]
fn odd_change_records_do_not_reject_the_document() {
    let text =
        p(r#"가<hp:deleteBegin Id="1" TcId="1"/>나<hp:deleteEnd Id="1" TcId="1" paraend="0"/>다"#);
    for (name, changes) in [
        ("겹친 번호", DELETED.replace(r#"id="2""#, r#"id="1""#)),
        ("숫자가 아닌 번호", DELETED.replace(r#"id="2""#, r#"id="""#)),
        ("번호 없는 숨은 기록", DELETED.replace(r#" id="1""#, "")),
    ] {
        assert_eq!(body(&with_body(&changes, &text)).0, ["가다"], "{name}");
    }
}

#[test]
fn bare_ampersand_keeps_the_text_after_it() {
    for changes in ["", DELETED] {
        let bytes = with_body(changes, &(p("R&D 계획 & 예산 &amp; &#44032;") + &p("다음")));
        assert_eq!(
            body(&bytes),
            (
                vec!["R&D 계획 & 예산 & 가".to_owned(), "다음".to_owned()],
                false
            )
        );
    }
}

#[test]
fn broken_section_opens_up_to_the_damage_and_says_so() {
    let bytes = with_body("", &(p("앞") + "<hp:p><hp:run></hp:wrong>" + &p("뒤")));
    assert_eq!(body(&bytes), (vec!["앞".to_owned()], true));
}

#[test]
fn unreadable_only_section_is_an_error_not_a_blank_document() {
    let bytes =
        hwpx(|name, text| (name != "Contents/section0.xml").then(|| (name.to_owned(), text)));
    assert!(parse_document_with_metadata(&bytes).is_err());
}

#[test]
fn package_paths_written_differently_still_open() {
    let section = |text: String| text.replace("</hs:sec>", &format!("{}</hs:sec>", p("본문")));
    let backslash = hwpx(|name, text| {
        let text = if name.ends_with("section0.xml") {
            section(text)
        } else {
            text
        };
        Some((name.replace('/', "\\"), text))
    });
    let undeclared = hwpx(|name, text| {
        let text = match name {
            "Contents/section0.xml" => section(text),
            "Contents/content.hpf" => text.replace("application/xml", "text/xml"),
            _ => text,
        };
        Some((name.to_owned(), text))
    });
    for bytes in [backslash, undeclared] {
        assert_eq!(body(&bytes), (vec!["본문".to_owned()], false));
    }
}

/// `damaged`가 원본 앞부분을 그대로 열고 빠진 것이 있다고 알리는지.
fn assert_prefix(original: &[u8], damaged: &[u8], name: &str) {
    let whole = parse_document_with_metadata(original).unwrap();
    assert!(!whole.partially_read, "{name}: 원본");
    let whole = texts(&whole);
    let opened =
        parse_document_with_metadata(damaged).unwrap_or_else(|error| panic!("{name}: {error}"));
    assert!(opened.partially_read, "{name}: 알리지 않음");
    let opened = texts(&opened);
    assert!(
        opened.len() > 1 && opened.len() < whole.len(),
        "{name}: {}",
        opened.len()
    );
    // 끊긴 자리의 마지막 문단은 온전하지 않을 수 있다.
    let kept = opened.len() - 1;
    assert_eq!(opened[..kept], whole[..kept], "{name}");
}

#[test]
fn hwp3_body_opens_up_to_the_damage() {
    let original = sample("hwp3-sample10.hwp");
    let cut = &original[..original.len() / 2];
    assert_prefix(&original, cut, "잘린 HWP3");
    let mut corrupt = original.clone();
    let middle = original.len() / 2;
    corrupt[middle..middle + 64].fill(0xff);
    assert_prefix(&original, &corrupt, "압축이 깨진 HWP3");
}

/// HWP의 스트림 하나를 바꾼 파일.
fn edit_stream(hwp: &[u8], path: &str, change: &dyn Fn(Vec<u8>) -> Vec<u8>) -> Vec<u8> {
    let mut file = cfb::CompoundFile::open(Cursor::new(hwp.to_vec())).unwrap();
    let mut stream = Vec::new();
    file.open_stream(path)
        .unwrap()
        .read_to_end(&mut stream)
        .unwrap();
    file.create_stream(path)
        .unwrap()
        .write_all(&change(stream))
        .unwrap();
    file.flush().unwrap();
    file.into_inner().into_inner()
}

/// 압축을 풀어 고친 뒤 다시 압축한 스트림.
fn edit_records(stream: &[u8], change: impl Fn(&mut Vec<u8>)) -> Vec<u8> {
    let mut plain = Vec::new();
    flate2::read::DeflateDecoder::new(stream)
        .read_to_end(&mut plain)
        .unwrap();
    change(&mut plain);
    let mut out = flate2::write::DeflateEncoder::new(Vec::new(), flate2::Compression::default());
    out.write_all(&plain).unwrap();
    out.finish().unwrap()
}

/// 변경 추적 영역이 문단 밖을 가리키는 HWP도 원문 그대로 열리고, 그 내용으로 저장된다.
#[test]
fn hwp5_change_range_outside_its_paragraph_still_opens_and_saves() {
    let original = sample("issue5169_viewtext_changetracking.hwp");
    let damaged = edit_stream(&original, "/ViewText/Section0", &|stream| {
        edit_records(&stream, |plain| {
            let mut at = 0;
            let mut moved = 0;
            while at + 4 <= plain.len() {
                let header = u32::from_le_bytes(plain[at..at + 4].try_into().unwrap());
                at += 4;
                let mut size = (header >> 20) as usize;
                if size == 0xfff {
                    size = u32::from_le_bytes(plain[at..at + 4].try_into().unwrap()) as usize;
                    at += 4;
                }
                if header & 0x3ff == u32::from(rhwp::parser::tags::HWPTAG_PARA_RANGE_TAG) {
                    for range in plain[at..at + size].chunks_exact_mut(12) {
                        range[4..8].copy_from_slice(&0xffffu32.to_le_bytes());
                        moved += 1;
                    }
                }
                at += size;
            }
            assert!(moved > 0);
        })
    });
    let opened = parse_document_with_metadata(&damaged).unwrap();
    assert!(!opened.partially_read);
    let shown = texts(&opened);
    assert!(shown.iter().any(|text| !text.is_empty()));
    let saved = DocumentCore::from_bytes(&damaged)
        .unwrap()
        .export_hwp_native()
        .unwrap();
    assert_eq!(texts(&parse_document_with_metadata(&saved).unwrap()), shown);
}

#[test]
fn hwp5_section_opens_up_to_the_damage() {
    let original = sample("hwp3-sample-hwp5.hwp");
    let edit =
        |change: &dyn Fn(Vec<u8>) -> Vec<u8>| edit_stream(&original, "/BodyText/Section0", change);
    let cut = edit(&|stream| edit_records(&stream, |plain| plain.truncate(plain.len() / 2 + 1)));
    assert_prefix(&original, &cut, "레코드가 잘린 구역");
    let corrupt = edit(&|mut stream| {
        let middle = stream.len() / 2;
        stream[middle..middle + 64].fill(0xff);
        stream
    });
    assert_prefix(&original, &corrupt, "압축이 깨진 구역");
    let empty = edit(&|_| vec![0xff; 64]);
    assert!(parse_document_with_metadata(&empty).is_err());
}

#[test]
fn hml_name_without_a_declaration_stays_as_written() {
    let hml = |prologue: &str| {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>{prologue}
<HWPML Style="embed" SubVersion="9.0.1.0" Version="2.9"><HEAD SecCnt="1"/><BODY><SECTION Id="0"><P ParaShape="0" Style="0"><TEXT CharShape="0"><CHAR>앞&copy;뒤</CHAR></TEXT></P></SECTION></BODY><TAIL/></HWPML>"#
        )
    };
    for prologue in ["", r#"<!DOCTYPE HWPML [<!ENTITY nbsp "&#160;">]>"#] {
        let parsed = parse_document_with_metadata(hml(prologue).as_bytes()).expect("열려야 한다");
        assert_eq!(texts(&parsed), ["앞&copy;뒤"]);
    }
    // 받지 않는 선언을 부르는 문서는 그대로 거절한다.
    let external = r#"<!DOCTYPE HWPML [<!ENTITY copy SYSTEM "file:///etc/hosts">]>"#;
    assert!(parse_document_with_metadata(hml(external).as_bytes()).is_err());
}
