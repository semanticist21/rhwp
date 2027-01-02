//! 목록(content.hpf)의 경로와 ZIP 엔트리 이름이 어긋난 HWPX. 본문이 파일 안에 있으면 모두 열고, 정말 없으면
//! 어느 파일이 없는지 `missing_parts`로 알린다.

use std::io::{Cursor, Read, Write};

use rhwp::document_core::DocumentCore;
use rhwp::model::bin_data::{BinDataBytes, BinDataProbe, BinDataType};
use rhwp::parser::{
    detect_format, parse_document_with_metadata, FileFormat, ParseError, ParsedDocument,
};
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};
use rhwp::serializer::hwpx::package_check::check_package;
use zip::write::SimpleFileOptions;

const HPF: &str = "Contents/content.hpf";
const HEADER: &str = "Contents/header.xml";
const S0: &str = "Contents/section0.xml";
const S1: &str = "Contents/section1.xml";
const MASTER: &str = "Contents/masterpage0.xml";
const PICTURE: &str = "BinData/image1.png";
const PIXELS: &[u8] = b"\x89PNG\r\n\x1a\n-pixels";

/// 열고 미룬 그림 확인까지 마친다.
fn parse(bytes: &[u8]) -> Result<ParsedDocument, ParseError> {
    let mut parsed = parse_document_with_metadata(bytes)?;
    parsed.finish_bin_data_check();
    Ok(parsed)
}

#[derive(Clone)]
struct Package(Vec<(String, Vec<u8>)>);

impl Package {
    fn read(bytes: Vec<u8>) -> Self {
        let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
        let mut package = Self(Vec::new());
        for index in 0..zip.len() {
            let mut entry = zip.by_index(index).unwrap();
            let name = entry.name().unwrap().into_owned();
            let mut data = Vec::new();
            entry.read_to_end(&mut data).unwrap();
            package.0.push((name, data));
        }
        package
    }

    /// 구역 둘("첫 구역", "둘째 구역"), 둘째 구역의 바탕쪽("바탕"), 그림 하나가 든 문서.
    fn new() -> Self {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        let mut package = Self::read(core.export_hwpx_native().unwrap());
        let blank = package.text(S0);
        let with = |text: &str| blank.replace("</hs:sec>", &format!("{}</hs:sec>", p(text)));
        let second = with("둘째 구역")
            .replace(r#"masterPageCnt="0""#, r#"masterPageCnt="1""#)
            .replace(
                "</hp:secPr>",
                r#"<hp:masterPage idRef="masterpage0"/></hp:secPr>"#,
            );
        assert!(second.contains("idRef=\"masterpage0\""));
        package.edit(S0, |_| with("첫 구역"));
        package.add(S1, second.as_bytes());
        let master = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><masterPage xmlns:hp="http://www.hancom.co.kr/hwpml/2011/paragraph" xmlns="http://www.hancom.co.kr/hwpml/2011/master-page" id="masterpage0" type="BOTH" pageNumber="0" pageDuplicate="0" pageFront="0"><hp:subList id="" textDirection="HORIZONTAL" lineWrap="BREAK" vertAlign="TOP" linkListIDRef="0" linkListNextIDRef="0" textWidth="42520" textHeight="65764" hasTextRef="0" hasNumRef="0">{}</hp:subList></masterPage>"#,
            p("바탕")
        );
        package.add(MASTER, master.as_bytes());
        package.add(PICTURE, PIXELS);
        package.edit(HEADER, |xml| xml.replace(r#"secCnt="1""#, r#"secCnt="2""#));
        package.edit(HPF, |xml| {
            let items = [
                ("masterpage0", MASTER, "application/xml"),
                ("section1", S1, "application/xml"),
                ("image1", PICTURE, "image/png"),
            ]
            .map(|(id, href, media)| {
                format!(r#"<opf:item id="{id}" href="{href}" media-type="{media}" isEmbeded="1"/>"#)
            })
            .concat();
            xml.replace("</opf:manifest>", &format!("{items}</opf:manifest>"))
                .replace(
                    "</opf:spine>",
                    r#"<opf:itemref idref="section1"/></opf:spine>"#,
                )
        });
        package
    }

    fn add(&mut self, name: &str, data: &[u8]) {
        self.0.push((name.to_owned(), data.to_vec()));
    }

    fn text(&self, name: &str) -> String {
        let (_, data) = self.0.iter().find(|(n, _)| n == name).expect(name);
        String::from_utf8(data.clone()).unwrap()
    }

    fn edit(&mut self, name: &str, change: impl Fn(String) -> String) {
        let changed = change(self.text(name));
        assert_ne!(changed, self.text(name), "{name}: 바뀐 것이 없다");
        self.0.iter_mut().find(|(n, _)| n == name).unwrap().1 = changed.into_bytes();
    }

    fn without(mut self, names: &[&str]) -> Self {
        self.0.retain(|(name, _)| !names.contains(&name.as_str()));
        self
    }

    fn rename(mut self, from: &str, to: &str) -> Self {
        self.0.iter_mut().find(|(n, _)| n == from).expect(from).0 = to.to_owned();
        self
    }

    /// content.hpf가 적은 경로만 바꾼다.
    fn href(mut self, from: &str, to: &str) -> Self {
        self.edit(HPF, |xml| {
            xml.replace(&format!(r#"href="{from}""#), &format!(r#"href="{to}""#))
        });
        self
    }

    fn bytes(&self) -> Vec<u8> {
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, data) in &self.0 {
            out.start_file(name.clone(), SimpleFileOptions::default())
                .unwrap();
            out.write_all(data).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    /// `names`의 압축 데이터가 깨진 사본. `cut`이면 앞 절반만 남고 나머지는 0이다.
    fn damaged(&self, names: &[&str], cut: bool) -> Vec<u8> {
        let mut bytes = self.bytes();
        for name in names {
            let at = (30..bytes.len())
                .find(|&at| {
                    bytes[at - 30..].starts_with(b"PK\x03\x04")
                        && bytes[at..].starts_with(name.as_bytes())
                })
                .expect(name);
            let word = |at: usize| usize::from(u16::from_le_bytes([bytes[at], bytes[at + 1]]));
            let start = at + word(at - 4) + word(at - 2);
            let size = word(at - 12) + (word(at - 10) << 16);
            if cut {
                bytes[start + size / 2..start + size].fill(0);
            } else {
                // 압축은 풀리고 체크섬만 틀린다.
                bytes[at - 16] ^= 0xFF;
                let central = (at..bytes.len())
                    .find(|&at| {
                        bytes[at - 46..].starts_with(b"PK\x01\x02")
                            && bytes[at..].starts_with(name.as_bytes())
                    })
                    .expect(name);
                bytes[central - 30] ^= 0xFF;
            }
        }
        bytes
    }

    fn open(&self, name: &str) -> ParsedDocument {
        parse(&self.bytes()).unwrap_or_else(|e| panic!("{name}: {e}"))
    }
}

fn p(text: &str) -> String {
    format!(
        r#"<hp:p id="1" paraPrIDRef="0" styleIDRef="0" pageBreak="0" columnBreak="0" merged="0"><hp:run charPrIDRef="0"><hp:t>{text}</hp:t></hp:run></hp:p>"#
    )
}

/// 구역마다 글이 있는 문단.
fn body(parsed: &ParsedDocument) -> Vec<String> {
    let sections = parsed.document.sections.iter();
    sections
        .map(|section| {
            let texts = section.paragraphs.iter().map(|p| p.text.as_str());
            texts.filter(|text| !text.is_empty()).collect()
        })
        .collect()
}

fn masters(parsed: &ParsedDocument) -> Vec<String> {
    let sections = parsed.document.sections.iter();
    sections
        .flat_map(|section| &section.section_def.master_pages)
        .flat_map(|page| &page.paragraphs)
        .map(|paragraph| paragraph.text.clone())
        .collect()
}

/// 저장한 HWPX가 규격대로고, HWPX·HWP로 저장해 다시 열어도 글이 그대로며 더는 빠진 것이 없다.
fn assert_saves(package: &Package, name: &str) {
    assert_bytes_save(&package.bytes(), name);
}

fn assert_bytes_save(bytes: &[u8], name: &str) {
    let core = DocumentCore::from_bytes(bytes).unwrap();
    let opened = parse(bytes).unwrap();
    let hwpx = core.export_hwpx_native().unwrap();
    let report = check_package(&hwpx, core.document());
    assert!(report.is_ok(), "{name}: {}", report.summary());
    for (format, saved) in [("HWPX", hwpx), ("HWP", core.export_hwp_native().unwrap())] {
        let reopened = parse(&saved).unwrap();
        assert_eq!(body(&reopened), body(&opened), "{name}: {format}");
        assert_eq!(masters(&reopened), masters(&opened), "{name}: {format}");
        assert!(!reopened.partially_read, "{name}: {format}");
        assert!(reopened.missing_parts.is_empty(), "{name}: {format}");
    }
}

fn assert_whole(package: &Package, name: &str) {
    let parsed = package.open(name);
    assert_eq!(body(&parsed), ["첫 구역", "둘째 구역"], "{name}");
    assert_eq!(masters(&parsed), ["바탕"], "{name}");
    assert_eq!(parsed.missing_parts, [""; 0], "{name}");
    assert!(!parsed.partially_read, "{name}");
    let pictures = &parsed.document.bin_data_content;
    assert_eq!(pictures.len(), 1, "{name}");
    assert_eq!(pictures[0].data.load(), PIXELS, "{name}");
    assert_saves(package, name);
}

#[test]
fn content_in_the_package_opens_whole_however_the_list_writes_its_path() {
    let base = Package::new();
    assert_whole(&base, "원본");
    let parts = [HEADER, S0, S1, MASTER, PICTURE];
    let listed = |write: &dyn Fn(&str) -> String| {
        let package = parts.iter().filter(|part| part.starts_with("Contents/"));
        package.fold(base.clone(), |package, part| {
            package.href(part, &write(part))
        })
    };
    for (name, package) in [
        (
            "Contents 기준",
            listed(&|part| part.replace("Contents/", "")),
        ),
        ("앞 /", listed(&|part| format!("/{part}"))),
        ("앞 ./", listed(&|part| format!("./{part}"))),
        ("../", listed(&|part| format!("../{part}"))),
        ("역슬래시", listed(&|part| part.replace('/', "\\"))),
        ("퍼센트 인코딩", listed(&|part| part.replace('/', "%2F"))),
        (
            "대문자",
            listed(&|part| part.to_uppercase().replace(".XML", ".xml")),
        ),
        (
            "다른 폴더",
            listed(&|part| part.replace("Contents/", "Body/")),
        ),
        (
            "그림 경로",
            base.clone().href(PICTURE, "../BinData/IMAGE1.png"),
        ),
        ("그림 이름", base.clone().href(PICTURE, "media/image1.png")),
        (
            "역슬래시로 묶은 ZIP",
            Package(
                base.0
                    .iter()
                    .map(|(name, data)| (name.replace('/', "\\"), data.clone()))
                    .collect(),
            ),
        ),
        (
            "폴더째 묶은 ZIP",
            Package(
                [("version.xml".to_owned(), b"<other/>".to_vec())]
                    .into_iter()
                    .chain(
                        base.0
                            .iter()
                            .map(|(name, data)| (format!("문서/{name}"), data.clone())),
                    )
                    .collect(),
            ),
        ),
        (
            "맨 위에 놓인 구역",
            base.clone()
                .rename(S0, "section0.xml")
                .rename(S1, "section1.xml"),
        ),
        ("content.hpf 없음", base.clone().without(&[HPF])),
        (
            "맨 위에 놓인 content.hpf",
            base.clone().rename(HPF, "content.hpf"),
        ),
    ] {
        assert_whole(&package, name);
    }
}

#[test]
fn section_files_the_list_does_not_name_are_opened_in_number_order() {
    let base = Package::new();
    let mut one_listed = base.clone();
    unlist(&mut one_listed, "section0");
    let mut none_listed = one_listed.clone();
    unlist(&mut none_listed, "section1");
    for (name, package) in [
        ("하나만 적힘", one_listed),
        ("아무것도 안 적힘", none_listed.clone()),
        (
            "번호가 하나씩 밀림",
            base.clone().href(S1, "Contents/section2.xml").href(S0, S1),
        ),
        (
            "번호가 건너뜀",
            base.clone()
                .rename(S0, "Contents/section2.xml")
                .rename(S1, "Contents/section3.xml"),
        ),
        (
            "번호 앞 밑줄",
            base.clone()
                .rename(S0, "Contents/section_0.xml")
                .rename(S1, "Contents/section_1.xml"),
        ),
    ] {
        let parsed = package.open(name);
        assert_eq!(body(&parsed), ["첫 구역", "둘째 구역"], "{name}");
        assert_eq!(parsed.missing_parts, [""; 0], "{name}");
        assert!(!parsed.partially_read, "{name}");
        assert_saves(&package, name);
    }
    // 열 번째 구역은 둘째 구역 뒤다.
    let ten = none_listed.rename(S0, "Contents/section10.xml");
    assert_eq!(body(&ten.open("10번")), ["둘째 구역", "첫 구역"]);
}

#[test]
fn absent_section_is_named_and_the_rest_still_saves() {
    let base = Package::new();
    for (name, package, left, missing) in [
        ("앞 구역", base.clone().without(&[S0]), "둘째 구역", S0),
        ("뒤 구역", base.clone().without(&[S1]), "첫 구역", S1),
        (
            "목록 없이 뒤 구역",
            base.clone().without(&[S1, HPF]),
            "첫 구역",
            S1,
        ),
        (
            "목록 없이 앞 구역",
            base.clone().without(&[S0, HPF]),
            "둘째 구역",
            S0,
        ),
    ] {
        let parsed = package.open(name);
        assert_eq!(body(&parsed), [left], "{name}");
        assert_eq!(parsed.missing_parts, [missing], "{name}");
        assert!(parsed.partially_read, "{name}");
        assert_saves(&package, name);
    }
    // settings.xml에는 본문이 없어 목록에만 있어도 알리지 않는다.
    let parsed = (base.clone().without(&[MASTER, "settings.xml"])).open("바탕쪽");
    assert_eq!(body(&parsed), ["첫 구역", "둘째 구역"]);
    assert_eq!(parsed.missing_parts, [MASTER]);
    assert!(parsed.partially_read);
    // 목록이 다른 파일을 가리켜 이름을 몰라도 header.xml이 센 구역 수로 알린다.
    let parsed = base.clone().without(&[S1]).href(S1, "Contents/body.xml");
    let parsed = parsed.open("모르는 이름");
    assert_eq!(body(&parsed), ["첫 구역"]);
    assert_eq!(parsed.missing_parts, [S1]);
    // 본문이 하나도 없으면 빈 문서로 열지 않고 없는 파일을 말한다.
    let error = parse(&base.without(&[S0, S1]).bytes())
        .err()
        .expect("본문이 없다")
        .to_string();
    assert!(error.contains(S0), "{error}");
}

#[test]
fn lost_header_opens_every_text_with_default_formats() {
    let mut package = Package::new().without(&[HEADER]);
    package.edit(S1, |xml| {
        let text = p("먼 번호")
            .replace(r#"charPrIDRef="0""#, r#"charPrIDRef="40""#)
            .replace(r#"paraPrIDRef="0""#, r#"paraPrIDRef="33""#)
            .replace(r#"styleIDRef="0""#, r#"styleIDRef="30""#);
        xml.replace("</hs:sec>", &format!("{text}</hs:sec>"))
            .replacen(r#"borderFillIDRef="1""#, r#"borderFillIDRef="7""#, 1)
            .replace(r#"outlineShapeIDRef="1""#, r#"outlineShapeIDRef="4""#)
    });
    let parsed = package.open("header.xml 없음");
    assert_eq!(body(&parsed), ["첫 구역", "둘째 구역먼 번호"]);
    assert_eq!(masters(&parsed), ["바탕"]);
    assert_eq!(parsed.missing_parts, [HEADER]);
    assert!(parsed.partially_read);
    let info = &parsed.document.doc_info;
    assert!(info.char_shapes.len() > 40);
    assert!(info.para_shapes.len() > 33);
    assert!(info.styles.len() > 30);
    assert!(info.border_fills.len() >= 7);
    assert!(info.numberings.len() >= 4);
    assert_saves(&package, "header.xml 없음");

    // 목록과 header.xml을 모두 잃어도 본문은 모두 열린다.
    let parsed = Package::new().without(&[HEADER, HPF]).open("본문만 남음");
    assert_eq!(body(&parsed), ["첫 구역", "둘째 구역"]);
    assert_eq!(parsed.missing_parts, [HEADER]);
}

#[test]
fn two_entries_that_match_equally_are_never_guessed() {
    let base = Package::new();
    let other = base.text(S0).replace("첫 구역", "다른 글");
    // 적힌 이름과 똑같은 엔트리가 있으면 그것이다.
    let mut exact = base.clone();
    exact.add("CONTENTS/SECTION0.XML", other.as_bytes());
    assert_whole(&exact, "똑같은 이름");
    // 표기만 다른 둘, 파일 이름만 같은 둘은 고르지 않는다.
    for (first, second) in [
        ("contents/section0.xml", "CONTENTS/SECTION0.XML"),
        ("one/section0.xml", "two/section0.xml"),
        ("Contents/section_0.xml", "Contents/section-0.xml"),
    ] {
        let mut package = base.clone().rename(S0, first);
        package.add(second, other.as_bytes());
        let parsed = package.open(first);
        assert_eq!(body(&parsed), ["둘째 구역"], "{first}");
        assert_eq!(parsed.missing_parts, [S0], "{first}");
        assert!(parsed.partially_read, "{first}");
    }
}

#[test]
fn listed_paths_never_leave_the_package() {
    let secret = std::env::temp_dir().join("rhwp-outside-section.xml");
    std::fs::write(&secret, Package::new().text(S0)).unwrap();
    let outside = secret.to_str().unwrap().replace('\\', "/");
    let up = format!("{}{}", "../".repeat(40), outside.trim_start_matches('/'));
    for href in [outside.clone(), up.clone(), up.replace("../", "%2e%2e%2f")] {
        let package = Package::new().without(&[S0]).href(S0, &href);
        let parsed = package.open(&href);
        assert_eq!(body(&parsed), ["둘째 구역"], "{href}");
        assert_eq!(parsed.missing_parts, [href]);
    }
    std::fs::remove_file(&secret).unwrap();
    // 폴더째 묶은 패키지도 폴더 밖 엔트리를 본문으로 쓰지 않는다.
    let base = Package::new().without(&[S0]);
    let mut folder = Package(
        base.0
            .iter()
            .map(|(name, data)| (format!("문서/{name}"), data.clone()))
            .collect(),
    );
    folder.add("section0.xml", Package::new().text(S0).as_bytes());
    assert_eq!(folder.open("폴더 밖").missing_parts, [S0]);
}

/// content.hpf에서 항목 하나를 목록과 순서에서 모두 뺀다.
fn unlist(package: &mut Package, id: &str) {
    package.edit(HPF, |xml| {
        let xml = xml.replace(&format!(r#"<opf:itemref idref="{id}"/>"#), "");
        let start = xml.find(&format!(r#"<opf:item id="{id}""#)).unwrap();
        let end = start + xml[start..].find("/>").unwrap() + 2;
        format!("{}{}", &xml[..start], &xml[end..])
    });
}

#[test]
fn unlisted_sections_fill_only_what_the_header_counts() {
    let mut package = Package::new();
    package.edit(HEADER, |xml| xml.replace(r#"secCnt="2""#, r#"secCnt="1""#));
    let without_list = package.clone().without(&[HPF]);
    unlist(&mut package, "section0");
    unlist(&mut package, "section1");
    for (name, package) in [
        ("목록이 안 적음", package),
        ("content.hpf 없음", without_list),
    ] {
        let parsed = package.open(name);
        assert_eq!(body(&parsed), ["첫 구역"], "{name}");
        assert!(!parsed.partially_read, "{name}");
        assert_saves(&package, name);
    }
}

#[test]
fn one_entry_never_stands_for_two_listed_parts() {
    let backup = "Backup/section0.xml";
    let package = Package::new().without(&[S1]).href(S1, backup);
    let parsed = package.open("같은 이름의 구역");
    assert_eq!(body(&parsed), ["첫 구역"]);
    assert_eq!(parsed.missing_parts, [backup]);
    assert_saves(&package, "같은 이름의 구역");
    // 먼저 적힌 쪽이 아니라 적힌 그대로인 쪽이 갖는다.
    let package = Package::new()
        .without(&[S0])
        .href(S0, "Backup/section1.xml");
    let parsed = package.open("먼저 적힌 백업");
    assert_eq!(body(&parsed), ["둘째 구역"]);
    assert_eq!(parsed.missing_parts, ["Backup/section1.xml"]);
}

#[test]
fn a_file_in_another_folder_is_not_taken_by_its_name_alone() {
    let base = Package::new();
    let mut package = base.clone().rename(PICTURE, "Preview/image1.png");
    package = package.rename(S0, "Backup/section0.xml");
    let parsed = package.open("백업·미리보기 폴더");
    assert_eq!(body(&parsed), ["둘째 구역"]);
    assert_eq!(parsed.missing_parts, [PICTURE, S0]);
    assert!(parsed.partially_read);
}

#[test]
fn absent_picture_is_named_and_an_external_link_is_not() {
    let absent = Package::new().without(&[PICTURE]);
    let parsed = absent.open("없는 그림");
    assert_eq!(body(&parsed), ["첫 구역", "둘째 구역"]);
    assert_eq!(parsed.missing_parts, [PICTURE]);
    assert!(parsed.partially_read);
    let mut link = absent.href(PICTURE, "C:/사진/image1.png");
    link.edit(HPF, |xml| {
        let at = xml.find(r#"<opf:item id="image1""#).unwrap();
        let (head, tail) = xml.split_at(at);
        head.to_owned() + &tail.replacen(r#"isEmbeded="1""#, r#"isEmbeded="0""#, 1)
    });
    let parsed = link.open("바깥 그림");
    assert_eq!(parsed.missing_parts, [""; 0]);
    assert!(!parsed.partially_read);
}

/// 저장할 때부터 자료가 없던 그림은 경로가 비어 있다. 잃은 파일이 아니므로 이름 없는 알림을 내지 않는다.
#[test]
fn a_picture_without_a_path_is_not_a_missing_file() {
    let package = Package::new().without(&[PICTURE]).href(PICTURE, "");
    let mut link = package.clone();
    link.edit(HPF, |xml| {
        let at = xml.find(r#"<opf:item id="image1""#).unwrap();
        let (head, tail) = xml.split_at(at);
        head.to_owned() + &tail.replacen(r#"isEmbeded="1""#, r#"isEmbeded="0""#, 1)
    });
    for (name, package) in [("내장", package), ("연결", link)] {
        let parsed = package.open(name);
        assert_eq!(parsed.missing_parts, [""; 0], "{name}");
        assert!(!parsed.partially_read, "{name}");
        let list = &parsed.document.doc_info.bin_data_list;
        assert_eq!(list.len(), 1, "{name}");
        assert_eq!(list[0].data_type, BinDataType::Embedding, "{name}");
        assert_saves(&package, name);
    }
}

/// 경로만 잃고 파일은 남은 그림은 이름으로 찾아 연다. 다른 항목이 쓰는 파일은 가져오지 않는다.
#[test]
fn a_picture_that_lost_only_its_path_is_found_by_its_name() {
    let package = Package::new().href(PICTURE, "");
    let mut link = package.clone();
    link.edit(HPF, |xml| {
        let at = xml.find(r#"<opf:item id="image1""#).unwrap();
        let (head, tail) = xml.split_at(at);
        head.to_owned() + &tail.replacen(r#"isEmbeded="1""#, r#"isEmbeded="0""#, 1)
    });
    assert_whole(&package, "내장");
    assert_whole(&link, "연결");

    let mut taken = package;
    taken.edit(HPF, |xml| {
        xml.replace(
            r#"<opf:item id="image1""#,
            &format!(
                r#"<opf:item id="other" href="{PICTURE}" media-type="image/png" isEmbeded="1"/><opf:item id="image1""#
            ),
        )
    });
    let parsed = taken.open("다른 항목의 파일");
    let pictures = &parsed.document.bin_data_content;
    assert_eq!(pictures.len(), 2);
    assert_eq!(pictures[0].data.load(), PIXELS);
    assert!(pictures[1].data.load().is_empty());
}

#[test]
fn missing_picture_names_are_bounded() {
    let long = "가".repeat(5000);
    let mut package = Package::new();
    package.edit(HPF, |xml| {
        let items: String = (0..3000)
            .map(|n| {
                format!(
                    r#"<opf:item id="lost{n}" href="BinData/{n}{long}.png" media-type="image/png" isEmbeded="1"/>"#
                )
            })
            .collect();
        xml.replace("</opf:manifest>", &format!("{items}</opf:manifest>"))
    });
    let parsed = package.open("없는 그림 3,000개");
    assert!(parsed.partially_read);
    assert_eq!(parsed.missing_parts.len(), 1000);
    assert!(parsed
        .missing_parts
        .iter()
        .all(|name| name.chars().count() <= 1000));
}

#[test]
fn a_chart_is_missing_only_when_it_cannot_be_read() {
    let chart = |reference: &str| {
        let mut package = Package::new();
        let run = format!(
            r#"<hp:run charPrIDRef="0"><hp:chart id="1" zOrder="0" textWrap="SQUARE" chartIDRef="{reference}"><hp:sz width="32250" widthRelTo="ABSOLUTE" height="18750" heightRelTo="ABSOLUTE" protect="0"/></hp:chart><hp:t>첫 구역"#
        );
        package.edit(S0, |xml| {
            xml.replace(r#"<hp:run charPrIDRef="0"><hp:t>첫 구역"#, &run)
        });
        package
    };
    for (reference, files, missing) in [
        ("Chart/chart1.xml", &["Chart/chart1.xml"][..], false),
        ("chart1.xml", &["Chart/chart1.xml"], false),
        (
            "Chart/chart1.xml",
            &["Chart/chart1.xml", "chart/chart1.xml"],
            false,
        ),
        (
            "Chart/chart1.xml",
            &["CHART/chart1.xml", "chart/chart1.xml"],
            true,
        ),
        ("Chart/chart1.xml", &[], true),
    ] {
        let mut package = chart(reference);
        for file in files {
            package.add(file, b"<c:chartSpace/>");
        }
        let parsed = package.open(reference);
        assert_eq!(
            !parsed.missing_parts.is_empty(),
            missing,
            "{reference} {files:?}"
        );
        if missing {
            assert_saves(&package, reference);
        }
    }
}

/// `dir` 아래의 차트가 든 HWPX.
fn chart_files(dir: &std::path::Path, out: &mut Vec<(String, Package)>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            chart_files(&path, out);
        } else if path.extension().is_some_and(|ext| ext == "hwpx") {
            let package = Package::read(std::fs::read(&path).unwrap());
            if package.0.iter().any(|(name, _)| name.starts_with("Chart/")) {
                out.push((path.display().to_string(), package));
            }
        }
    }
}

/// 본문이 가리키는 차트 파트.
fn chart_refs(package: &Package) -> Vec<String> {
    let sections = package.0.iter().filter(|(name, _)| {
        name.starts_with("Contents/section") || name.starts_with("Contents/masterpage")
    });
    sections
        .flat_map(|(_, data)| {
            let xml = std::str::from_utf8(data).unwrap();
            let refs = xml.split("chartIDRef=\"").skip(1);
            refs.map(|rest| rest.split('"').next().unwrap().to_owned())
        })
        .collect()
}

/// 저장본은 차트를 모두 가리키고, 제 안에 없는 차트는 가리키지 않는다. 파트가 없던 차트는 대체 OLE에서
/// 꺼낸 파트를 가리킨다.
fn assert_charts_in_package(package: &Package, count: usize, name: &str) {
    let refs = chart_refs(package);
    assert_eq!(refs.len(), count, "{name}");
    for part in refs {
        assert!(
            package.0.iter().any(|(file, _)| *file == part),
            "{name}: {part}"
        );
    }
}

/// 차트 목록의 자료와 쪽마다 그린 SVG.
fn chart_view(bytes: &[u8]) -> (Vec<serde_json::Value>, Vec<String>) {
    let core = DocumentCore::from_bytes(bytes).unwrap();
    let list: serde_json::Value =
        serde_json::from_str(&core.list_charts_native().unwrap()).unwrap();
    let data = (0..list.as_array().unwrap().len()).map(|index| {
        let mut data: serde_json::Value =
            serde_json::from_str(&core.get_chart_data_by_index_native(index).unwrap()).unwrap();
        assert_eq!(data["ok"], true, "{data}");
        serde_json::json!([data["labels"].take(), data["series"].take()])
    });
    let data = data.collect();
    let pages = (0..core.page_count()).map(|page| core.render_page_svg_native(page).unwrap());
    (data, pages.collect())
}

#[test]
fn saved_copy_of_a_document_without_its_chart_part_opens_whole() {
    let mut files = Vec::new();
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for dir in [
        "chart_blank_value",
        "container_charts",
        "hancom_chart_insert",
        "inline-control-move",
    ] {
        chart_files(&fixtures.join(dir), &mut files);
    }
    assert!(files.len() > 20, "{}", files.len());
    for (name, package) in files {
        let refs = chart_refs(&package);
        assert!(!refs.is_empty(), "{name}");
        // 온전한 차트는 그대로 쓴다.
        let core = DocumentCore::from_bytes(&package.bytes()).unwrap();
        let whole = Package::read(core.export_hwpx_native().unwrap());
        assert_eq!(chart_refs(&whole), refs, "{name}");
        let (data, drawn) = chart_view(&package.bytes());

        let all: Vec<&str> = refs.iter().map(String::as_str).collect();
        let damaged = [true, false].map(|cut| package.damaged(&all, cut));
        let first = package.clone().without(&all[..1]).bytes();
        let lost = package.clone().without(&all).bytes();
        // 한컴은 대체 OLE에도 차트를 담는다. 차트 파일이 없거나 깨져도 거기서 되살리고, 사본이라고 알린다.
        for (case, bytes, count) in [
            ("하나 없음", &first, 1),
            ("모두 없음", &lost, refs.len()),
            ("깨짐", &damaged[0], refs.len()),
            ("체크섬", &damaged[1], refs.len()),
        ] {
            let name = format!("{name}: {case}");
            let parsed = parse(bytes).unwrap();
            let copies: std::collections::BTreeSet<String> = (refs[..count].iter())
                .map(|path| format!("{path}#copy"))
                .collect();
            assert!(parsed.missing_parts.iter().eq(&copies), "{name}");
            assert!(parsed.partially_read, "{name}");
            assert_bytes_save(bytes, &name);
            let core = DocumentCore::from_bytes(bytes).unwrap();
            let hwpx = core.export_hwpx_native().unwrap();
            let saved = Package::read(hwpx.clone());
            assert_eq!(chart_refs(&saved), refs, "{name}");
            assert_charts_in_package(&saved, refs.len(), &name);
            let hwp = core.export_hwp_native().unwrap();
            for (format, bytes) in [("연 문서", bytes), ("HWPX", &hwpx), ("HWP", &hwp)] {
                let view = chart_view(bytes);
                assert_eq!(view.0, data, "{name}: {format}");
                assert!(view.1 == drawn, "{name}: {format} 모양이 다르다");
            }
        }
    }
}

/// 차트가 하나인 한컴 문서와 그 이름, 차트 파일, 대체 OLE 파일.
fn one_chart() -> (String, Package, String, String) {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/hancom_chart_insert");
    let mut files = Vec::new();
    chart_files(&path, &mut files);
    let (name, package) = (files.into_iter())
        .find(|(_, package)| chart_refs(package).len() == 1)
        .unwrap();
    let chart = chart_refs(&package).remove(0);
    let ole = (package.0.iter())
        .find(|(name, _)| name.ends_with(".ole"))
        .map(|(name, _)| name.clone())
        .unwrap();
    (name, package, chart, ole)
}

/// 대체 OLE `ole`에서 차트 데이터를 빼고 그림만 남긴다.
fn leave_only_picture(package: &mut Package, ole: &str) {
    for (name, data) in &mut package.0 {
        if *name == ole {
            let at = data
                .windows(4)
                .position(|w| w == [0xD0, 0xCF, 0x11, 0xE0])
                .unwrap();
            let mut file = cfb::CompoundFile::open(Cursor::new(data[at..].to_vec())).unwrap();
            file.remove_stream("/OOXMLChartContents").unwrap();
            file.flush().unwrap();
            *data = file.into_inner().into_inner();
        }
    }
}

#[test]
fn a_missing_chart_is_never_replaced_by_one_with_the_same_number() {
    let (name, mut package, chart, ole) = one_chart();
    let data = chart_view(&package.bytes()).0;
    // 없는 `Chart/graph1.xml`을 가리키게 하고, 번호가 같은 다른 차트를 둔다.
    let absent = chart.replace("/chart", "/graph");
    package.edit(S0, |xml| xml.replace(&chart, &absent));
    package.edit(&chart, |xml| xml.replace("<c:v>", "<c:v>9"));
    // 제 사본이 대체 OLE에 있으면 그것을 그리고 사본이라고 알린다.
    let parsed = package.open(&name);
    assert_eq!(parsed.missing_parts, [format!("{absent}#copy")], "{name}");
    assert_eq!(chart_view(&package.bytes()).0, data, "{name}");
    assert_saves(&package, &name);
    // 없으면 빠졌다고 알려 원본을 지킨다.
    let mut picture_only = package.clone();
    leave_only_picture(&mut picture_only, &ole);
    for (package, missing) in [
        (picture_only, format!("{absent}#data")),
        (package.without(&[&ole]), absent),
    ] {
        let parsed = package.open(&name);
        assert_eq!(parsed.missing_parts, [missing], "{name}");
        assert!(parsed.partially_read, "{name}");
        assert_saves(&package, &name);
    }
}

#[test]
fn a_chart_hwp_cannot_carry_is_reported_when_saved() {
    let (name, package, chart, ole) = one_chart();
    let losses = |bytes: &[u8]| {
        let core = DocumentCore::from_bytes(bytes).unwrap();
        assert!(!core.is_partially_read(), "{name}");
        let saved = core.export_hwp_with_adapter_snapshot_with_report().unwrap();
        let encrypted = core
            .export_hwp_with_adapter_snapshot_with_password_and_report(b"1234")
            .unwrap();
        assert_eq!(saved.content_loss(), encrypted.content_loss());
        let hwpx = core.export_hwpx_native_with_report().unwrap();
        assert!(hwpx.content_loss().losses().is_empty(), "{name}");
        let losses = saved.content_loss().losses().iter();
        losses.map(|loss| loss.path.clone()).collect::<Vec<_>>()
    };
    assert_eq!(losses(&package.bytes()), [""; 0], "{name}");
    // 차트는 온전하고 HWP가 쓰는 대체 OLE만 깨졌다.
    assert_eq!(losses(&package.damaged(&[&ole], true)), [chart], "{name}");
}

#[test]
fn a_chart_drawn_from_an_ole_without_its_data_says_so() {
    let (name, package, chart, ole) = one_chart();
    let mut picture_only = package.clone().without(&[&chart]);
    leave_only_picture(&mut picture_only, &ole);
    let shown = |bytes: &[u8]| {
        let core = DocumentCore::from_bytes(bytes).unwrap();
        let page = core.render_page_svg_native(0).unwrap();
        assert_eq!(
            core.list_charts_native().unwrap(),
            "[]",
            "{name}: 데이터가 없다"
        );
        page
    };
    let bytes = picture_only.bytes();
    assert_eq!(
        parse(&bytes).unwrap().missing_parts,
        [format!("{chart}#data")],
        "{name}"
    );
    let nothing = package.clone().without(&[&chart, &ole]).bytes();
    assert!(shown(&bytes) != shown(&nothing), "{name}: 그리지 않았다");
    assert_bytes_save(&bytes, &name);
    let core = DocumentCore::from_bytes(&bytes).unwrap();
    for saved in [
        core.export_hwpx_native().unwrap(),
        core.export_hwp_native().unwrap(),
    ] {
        assert!(
            shown(&saved) == shown(&bytes),
            "{name}: 저장본 모양이 다르다"
        );
    }

    // 대체 OLE도 없거나 깨지면 그릴 것이 없다. 개체로 한 번 더 알리지 않는다.
    let without = package.clone().without(&[&chart, &ole]);
    let damaged = package.damaged(&[&chart, &ole], true);
    for bytes in [damaged, without.bytes()] {
        let parsed = parse(&bytes).unwrap();
        assert!(parsed.partially_read, "{name}");
        assert_eq!(parsed.missing_parts, [chart.as_str()], "{name}");
        assert_bytes_save(&bytes, &name);
    }
}

/// HWP의 첫 OLE를 풀어 `edit`한 뒤 다시 압축해 넣는다. 그 이름도 준다.
fn with_ole(hwp: &[u8], edit: impl Fn(&mut Vec<u8>)) -> (String, Vec<u8>) {
    let mut file = cfb::CompoundFile::open(Cursor::new(hwp.to_vec())).unwrap();
    let path = (file.walk())
        .map(|entry| entry.path().to_path_buf())
        .find(|path| path.extension().is_some_and(|ext| ext == "OLE"))
        .unwrap();
    let mut raw = Vec::new();
    let mut stream = file.open_stream(&path).unwrap();
    stream.read_to_end(&mut raw).unwrap();
    drop(stream);
    let mut ole = Vec::new();
    flate2::read::DeflateDecoder::new(&raw[..])
        .read_to_end(&mut ole)
        .unwrap();
    edit(&mut ole);
    let mut packed = flate2::write::DeflateEncoder::new(Vec::new(), Default::default());
    packed.write_all(&ole).unwrap();
    let mut stream = file.create_stream(&path).unwrap();
    stream.write_all(&packed.finish().unwrap()).unwrap();
    drop(stream);
    file.flush().unwrap();
    let name = path.file_name().unwrap().to_str().unwrap().to_owned();
    (name, file.into_inner().into_inner())
}

/// HWP의 압축에는 검사값이 없어 OLE가 풀려도 안의 차트가 깨졌을 수 있다.
#[test]
fn an_hwp_chart_broken_inside_its_ole_is_named() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/hancom_chart_insert/rchart-body.hwp"
    );
    let whole = std::fs::read(path).unwrap();
    let find = |ole: &[u8], text: &[u8]| ole.windows(text.len()).position(|w| w == text).unwrap();
    let (_, same) = with_ole(&whole, |_| {});
    let (name, no_data) = with_ole(&whole, |ole| {
        let at = find(ole, b"<c:plotArea");
        ole[at..at + 64].fill(b'<');
    });
    // 디렉터리가 깨지면 그릴 것도 찾지 못한다.
    let (_, nothing) = with_ole(&whole, |ole| {
        let magic = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
        let at = find(ole, &magic) + 8;
        ole[at..].fill(0xFF);
    });
    // 계열과 제목이 없는 차트는 그리지 못해도 온전하다.
    let (_, empty) = with_ole(&whole, |ole| {
        let start = find(ole, b"<c:chartSpace");
        let end = find(ole, b"</c:chartSpace>");
        let close = start + ole[start..end].iter().position(|b| *b == b'>').unwrap() + 1;
        ole[close..end].fill(b' ');
    });
    for (case, bytes, missing) in [
        ("원본", &whole, None),
        ("다시 압축", &same, None),
        ("빈 차트", &empty, None),
        ("데이터", &no_data, Some(format!("BinData/{name}#data"))),
        ("전체", &nothing, Some(format!("BinData/{name}"))),
    ] {
        let parsed = parse(bytes).unwrap();
        assert_eq!(parsed.partially_read, missing.is_some(), "{case}");
        let missing: Vec<String> = missing.into_iter().collect();
        assert_eq!(parsed.missing_parts, missing, "{case}");
        // 그린 뒤에 물어도 답이 같고, 확인해도 모양이 그대로다.
        let core = DocumentCore::from_bytes(bytes).unwrap();
        let drawn = core.render_page_svg_native(0).unwrap();
        assert_eq!(core.missing_parts(), missing, "{case}");
        assert!(core.render_page_svg_native(0).unwrap() == drawn, "{case}");
        // 읽지 못한 바이트도 저장본에 그대로 옮긴다.
        let saved = core.export_hwp_native().unwrap();
        assert_eq!(parse(&saved).unwrap().missing_parts, missing, "{case}");
    }
}

/// 쪽마다 그린 그림의 바이트. 빈 그림은 뺀다.
fn drawn(bytes: &[u8]) -> Vec<Vec<Vec<u8>>> {
    fn walk(node: &RenderNode, out: &mut Vec<Vec<u8>>) {
        if let RenderNodeType::Image(image) = &node.node_type {
            let data = image.data.as_ref().map(|data| data.to_vec());
            out.extend(data.filter(|data| !data.is_empty()));
        }
        node.children.iter().for_each(|child| walk(child, out));
    }
    let core = DocumentCore::from_bytes(bytes).unwrap();
    (0..core.page_count())
        .map(|page| {
            let mut out = Vec::new();
            walk(&core.build_page_render_tree(page).unwrap().root, &mut out);
            out
        })
        .collect()
}

#[test]
fn a_picture_the_list_lost_is_never_replaced_by_another() {
    let sample = concat!(env!("CARGO_MANIFEST_DIR"), "/samples/hwp3-sample-hwpx.hwpx");
    let base = Package::read(std::fs::read(sample).unwrap());
    let first = "BinData/image1.JPG";
    let (_, lost) = base.0.iter().find(|(name, _)| name == first).unwrap();
    let whole = drawn(&base.bytes());
    assert!(whole.iter().any(|page| page.contains(lost)));
    let mut others = whole.clone();
    for page in &mut others {
        page.retain(|data| data != lost);
    }
    let mut unlisted = base.clone();
    unlist(&mut unlisted, "image1");
    for (name, package, pictures, missing) in [
        ("목록만 잃음", unlisted.clone(), &whole, None),
        (
            "목록과 그림을 잃음",
            unlisted.without(&[first]),
            &others,
            Some("BinData/image1"),
        ),
        (
            "content.hpf와 그림을 잃음",
            base.clone().without(&[HPF, first]),
            &others,
            Some("BinData/image1"),
        ),
    ] {
        let parsed = package.open(name);
        assert_eq!(parsed.missing_parts, Vec::from_iter(missing), "{name}");
        assert_eq!(parsed.partially_read, missing.is_some(), "{name}");
        assert!(&drawn(&package.bytes()) == pictures, "{name}");
        let core = DocumentCore::from_bytes(&package.bytes()).unwrap();
        for saved in [
            core.export_hwpx_native().unwrap(),
            core.export_hwp_native().unwrap(),
        ] {
            assert!(&drawn(&saved) == pictures, "{name}: 저장");
        }
    }
}

#[test]
fn a_lost_background_picture_is_named_only_where_the_text_uses_it() {
    let mut package = Package::new();
    // 모양 번호는 목록의 차례다.
    let id = package.text(HEADER).matches("<hh:borderFill ").count() + 1;
    package.edit(HEADER, |xml| {
        let fill = r#"<hh:borderFill id="NEW" threeD="0" shadow="0" centerLine="NONE" breakCellSeparateLine="0"><hc:fillBrush><hc:imgBrush mode="TOTAL"><hc:img binaryItemIDRef="image9" bright="0" contrast="0" effect="REAL_PIC" alpha="0"/></hc:imgBrush></hc:fillBrush></hh:borderFill>"#;
        xml.replace("</hh:borderFills>", &format!("{}</hh:borderFills>", fill.replace("NEW", &id.to_string())))
    });
    // 저장기는 안 쓰는 그림을 빼고 그 그림을 가리키는 모양은 남긴다.
    assert_whole(&package, "안 쓰는 배경");
    package.edit(S1, |xml| {
        xml.replacen(
            r#"borderFillIDRef="1""#,
            &format!(r#"borderFillIDRef="{id}""#),
            1,
        )
    });
    let parsed = package.open("쓰는 배경");
    assert_eq!(parsed.missing_parts, ["BinData/image9"]);
    assert_saves(&package, "쓰는 배경");
}

/// 첫 구역에 `image1` 그림을 놓는다.
fn show_picture(package: &mut Package) {
    let picture = r#"<hp:run charPrIDRef="0"><hp:pic id="1" zOrder="0" numberingType="PICTURE" textWrap="TOP_AND_BOTTOM" textFlow="BOTH_SIDES" lock="0" dropcapstyle="None" href="" groupLevel="0" instid="2" reverse="0"><hp:offset x="0" y="0"/><hp:orgSz width="3000" height="3000"/><hp:curSz width="3000" height="3000"/><hp:imgRect><hc:pt0 x="0" y="0"/><hc:pt1 x="3000" y="0"/><hc:pt2 x="3000" y="3000"/><hc:pt3 x="0" y="3000"/></hp:imgRect><hp:imgClip left="0" right="3000" top="0" bottom="3000"/><hc:img binaryItemIDRef="image1" bright="0" contrast="0" effect="REAL_PIC" alpha="0"/><hp:sz width="3000" widthRelTo="ABSOLUTE" height="3000" heightRelTo="ABSOLUTE" protect="0"/><hp:pos treatAsChar="1" affectLSpacing="0" flowWithText="1" allowOverlap="0" holdAnchorAndSO="0" vertRelTo="PARA" horzRelTo="PARA" vertAlign="TOP" horzAlign="LEFT" vertOffset="0" horzOffset="0"/></hp:pic><hp:t>첫 구역"#;
    package.edit(S0, |xml| {
        xml.replace(r#"<hp:run charPrIDRef="0"><hp:t>첫 구역"#, picture)
    });
}

#[test]
fn a_picture_that_cannot_be_unpacked_is_missing_only_where_it_shows() {
    let hidden = Package::new();
    let mut shown = hidden.clone();
    show_picture(&mut shown);
    assert_whole(&shown, "온전한 그림");
    for cut in [true, false] {
        // 화면에 없는 그림은 알리지 않고 저장본에도 원본 바이트를 그대로 옮긴다.
        let bytes = hidden.damaged(&[PICTURE], cut);
        let parsed = parse(&bytes).unwrap();
        assert!(!parsed.partially_read, "{cut}");
        let stored = |parsed: &ParsedDocument| {
            let data = &parsed.document.bin_data_content[0].data;
            data.load_deflated_zip_entry().unwrap().compressed_bytes
        };
        let core = DocumentCore::from_bytes(&bytes).unwrap();
        let saved = parse(&core.export_hwpx_native().unwrap()).unwrap();
        assert_eq!(stored(&saved), stored(&parsed), "{cut}");

        let bytes = shown.damaged(&[PICTURE], cut);
        let parsed = parse(&bytes).unwrap();
        assert_eq!(parsed.missing_parts, [PICTURE], "{cut}");
        assert!(parsed.partially_read, "{cut}");
        assert_bytes_save(&bytes, "깨진 그림");
    }
}

#[test]
fn pictures_are_checked_after_opening_and_before_anything_is_saved() {
    let mut package = Package::new();
    show_picture(&mut package);
    // 알아볼 만큼 큰 그림이라야 나눠 확인한다.
    let mut pixels = PIXELS.to_vec();
    pixels.extend((0..200_000u32).map(|i| (i.wrapping_mul(i) >> 7) as u8));
    for (name, data) in &mut package.0 {
        if name == PICTURE {
            *data = pixels.clone();
        }
    }
    let bytes = package.damaged(&[PICTURE], false);
    // 여는 동안에는 확인하지 않는다.
    assert!(!parse_document_with_metadata(&bytes).unwrap().partially_read);
    let core = DocumentCore::from_bytes(&bytes).unwrap();
    let shown = core.render_page_svg_native(0).unwrap();
    let steps = (1..).find(|_| core.check_bin_data(40_000)).unwrap();
    assert!(steps > 3, "{steps}");
    assert!(core.is_partially_read());
    assert_eq!(core.missing_parts(), [PICTURE]);
    assert!(
        core.render_page_svg_native(0).unwrap() == shown,
        "확인한 뒤 모양이 달라졌다"
    );

    // 확인하기 전에 저장해도 확인을 마친 뒤와 똑같다.
    type Save = fn(&DocumentCore) -> Vec<u8>;
    for save in [
        (|core| core.export_hwpx_native().unwrap()) as Save,
        |core| core.export_hwp_native().unwrap(),
    ] {
        let saved = save(&DocumentCore::from_bytes(&bytes).unwrap());
        assert!(saved == save(&core));
        assert!(!parse(&saved).unwrap().partially_read);
    }

    // 그리느라 이미 푼 그림은 다시 풀지 않는다.
    let whole = parse_document_with_metadata(&package.bytes()).unwrap();
    let data = &whole.document.bin_data_content[0].data;
    let BinDataBytes::Lazy { resolver, key } = data else {
        panic!("그림을 여는 동안 풀었다");
    };
    assert!(matches!(
        resolver.probe(key, &mut 1),
        BinDataProbe::Inflate(_)
    ));
    assert_eq!(data.load(), pixels);
    let known = resolver.probe(key, &mut 1);
    assert!(matches!(known, BinDataProbe::Known { damaged: false }));
}

#[test]
fn a_damaged_background_picture_is_named_only_where_the_text_uses_it() {
    let mut package = Package::new();
    let id = package.text(HEADER).matches("<hh:borderFill ").count() + 1;
    package.edit(HEADER, |xml| {
        let fill = format!(
            r#"<hh:borderFill id="{id}" threeD="0" shadow="0" centerLine="NONE" breakCellSeparateLine="0"><hc:fillBrush><hc:imgBrush mode="TOTAL"><hc:img binaryItemIDRef="image1" bright="0" contrast="0" effect="REAL_PIC" alpha="0"/></hc:imgBrush></hc:fillBrush></hh:borderFill>"#
        );
        xml.replace("</hh:borderFills>", &format!("{fill}</hh:borderFills>"))
    });
    let bytes = package.damaged(&[PICTURE], true);
    let parsed = parse(&bytes).unwrap();
    assert_eq!(parsed.missing_parts, [""; 0]);
    package.edit(S1, |xml| {
        let used = format!(r#"borderFillIDRef="{id}""#);
        xml.replacen(r#"borderFillIDRef="1""#, &used, 1)
    });
    let bytes = package.damaged(&[PICTURE], true);
    let parsed = parse(&bytes).unwrap();
    assert_eq!(parsed.missing_parts, [PICTURE]);
    assert_bytes_save(&bytes, "쓰는 배경");
}

#[test]
fn a_hwp_picture_that_cannot_be_unpacked_is_missing() {
    let mut package = Package::new();
    show_picture(&mut package);
    let core = DocumentCore::from_bytes(&package.bytes()).unwrap();
    let hwp = core.export_hwp_native().unwrap();
    let picture = "/BinData/BIN0001.png";
    let with = |change: &dyn Fn(Vec<u8>) -> Vec<u8>| {
        let mut file = cfb::CompoundFile::open(Cursor::new(hwp.clone())).unwrap();
        let mut data = Vec::new();
        (file.open_stream(picture).unwrap().read_to_end(&mut data)).unwrap();
        let data = change(data);
        (file.create_stream(picture).unwrap().write_all(&data)).unwrap();
        file.flush().unwrap();
        file.into_inner().into_inner()
    };
    // 압축했다고 적고 그대로 담은 그림은 지금처럼 보인다.
    for (name, bytes) in [
        ("원본", with(&|data| data)),
        ("압축하지 않음", with(&|_| PIXELS.to_vec())),
    ] {
        let parsed = parse(&bytes).unwrap();
        assert!(!parsed.partially_read, "{name}");
        assert_eq!(
            parsed.document.bin_data_content[0].data.load(),
            PIXELS,
            "{name}"
        );
    }
    for (name, bytes) in [
        ("잘림", with(&|data| data[..data.len() / 2].to_vec())),
        ("깨짐", with(&|data| vec![0xFF; data.len()])),
    ] {
        let parsed = parse(&bytes).unwrap();
        assert_eq!(parsed.missing_parts, [&picture[1..]], "{name}");
        assert!(parsed.partially_read, "{name}");
        assert_bytes_save(&bytes, name);
    }
}

#[test]
fn picture_names_match_in_every_written_form() {
    let base = Package::new();
    for (listed, stored) in [
        (
            "BinData/그림각.png",
            "BinData/\u{1100}\u{1173}\u{1105}\u{1175}\u{11b7}\u{1100}\u{1161}\u{11a8}.png",
        ),
        ("BinData/그림 1.png", "BinData/%EA%B7%B8%EB%A6%BC%201.png"),
        ("BinData/a&amp;b.png", "BinData/a&b.png"),
    ] {
        let package = base.clone().rename(PICTURE, stored).href(PICTURE, listed);
        assert_whole(&package, listed);
    }
}

#[test]
fn unlisted_master_page_is_opened_or_named() {
    let mut package = Package::new();
    unlist(&mut package, "masterpage0");
    assert_whole(&package, "목록에 없는 바탕쪽");
    // 같은 바탕쪽을 두 번 가리켜도 한 번만 붙인다.
    let mut twice = package.clone();
    twice.edit(S1, |xml| {
        let reference = r#"<hp:masterPage idRef="masterpage0"/>"#;
        xml.replace(reference, &reference.repeat(2))
            .replace(r#"masterPageCnt="1""#, r#"masterPageCnt="2""#)
    });
    assert_eq!(masters(&twice.open("두 번 가리킴")), ["바탕"]);
    let parsed = package.without(&[MASTER]).open("어디에도 없는 바탕쪽");
    assert_eq!(body(&parsed), ["첫 구역", "둘째 구역"]);
    assert_eq!(parsed.missing_parts, [MASTER]);
}

#[test]
fn far_shape_numbers_without_a_header_still_save_a_file_that_opens() {
    let mut package = Package::new().without(&[HEADER]);
    package.edit(S1, |xml| {
        let text = p("끝 번호")
            .replace(r#"charPrIDRef="0""#, r#"charPrIDRef="65534""#)
            .replace(r#"paraPrIDRef="0""#, r#"paraPrIDRef="65534""#);
        xml.replace("</hs:sec>", &format!("{text}</hs:sec>"))
    });
    assert_eq!(package.open("65534").missing_parts, [HEADER]);
    assert_saves(&package, "65534");
}

#[test]
fn two_spellings_of_one_path_open_it_once() {
    let mut package = Package::new();
    package.edit(HPF, |xml| {
        xml.replace(
            "</opf:manifest>",
            r#"<opf:item id="again" href="/Contents/section0.xml" media-type="application/xml"/></opf:manifest>"#,
        )
        .replace("</opf:spine>", r#"<opf:itemref idref="again"/></opf:spine>"#)
    });
    package.edit(HEADER, |xml| xml.replace(r#"secCnt="2""#, r#"secCnt="3""#));
    let parsed = package.open("두 표기");
    assert_eq!(body(&parsed), ["첫 구역", "둘째 구역"]);
    package.edit(HEADER, |xml| xml.replace(r#" secCnt="3""#, ""));
    assert_whole(&package, "두 표기");
}

#[test]
fn listed_order_stays_when_an_unlisted_section_joins() {
    let mut package = Package::new()
        .href(S0, "swap")
        .href(S1, S0)
        .href("swap", S1);
    let third = package.text(S0).replace("첫 구역", "셋째 구역");
    package.add("Contents/section2.xml", third.as_bytes());
    package.edit(HEADER, |xml| xml.replace(r#"secCnt="2""#, r#"secCnt="3""#));
    let parsed = package.open("적힌 차례");
    assert_eq!(body(&parsed), ["둘째 구역", "첫 구역", "셋째 구역"]);
    assert!(!parsed.partially_read);
}

#[test]
fn a_huge_section_number_does_not_invent_missing_parts() {
    let mut package = Package::new()
        .without(&[HPF])
        .rename(S1, "Contents/section4294967295.xml");
    package.edit(HEADER, |xml| xml.replace(r#" secCnt="2""#, ""));
    let parsed = package.open("큰 번호");
    assert_eq!(body(&parsed), ["첫 구역", "둘째 구역"]);
    assert_eq!(parsed.missing_parts, [""; 0]);
}

#[test]
fn encrypted_package_inside_a_folder_does_not_ask_for_a_password() {
    let locked =
        rhwp::password_crypto::encrypt_hwpx_package(&Package::new().bytes(), b"1234").unwrap();
    let mut folder = Package::read(locked);
    for (name, _) in &mut folder.0 {
        name.insert_str(0, "문서/");
    }
    let error = parse(&folder.bytes()).err().unwrap();
    let error = error.to_string();
    assert!(error.contains("지원하지 않는 HWPX 암호화"), "{error}");
}

#[test]
fn declared_count_cannot_blow_up_the_missing_list() {
    let mut package = Package::new().without(&[HPF]);
    package.edit(HEADER, |xml| {
        xml.replace(r#"secCnt="2""#, r#"secCnt="4000000000""#)
    });
    let parsed = package.open("큰 secCnt");
    assert_eq!(body(&parsed), ["첫 구역", "둘째 구역"]);
    assert_eq!(parsed.missing_parts.len(), 100);
}

#[test]
fn other_zip_files_and_two_packages_in_one_zip_stay_unsupported() {
    let zip = |names: &[&str]| {
        let entries = names
            .iter()
            .map(|name| (name.to_string(), b"<x/>".to_vec()));
        detect_format(&Package(entries.collect()).bytes())
    };
    assert_eq!(
        zip(&["[Content_Types].xml", "word/document.xml"]),
        FileFormat::Unknown
    );
    assert_eq!(
        zip(&["Contents/Info.plist", "Contents/section.xml"]),
        FileFormat::Unknown
    );
    assert_eq!(
        zip(&["mimetype", "content.xml", "section0.xml"]),
        FileFormat::Unknown
    );
    assert_eq!(
        zip(&["a/Contents/section0.xml", "b/Contents/section0.xml"]),
        FileFormat::Unknown
    );
    assert_eq!(zip(&["a/Contents/section0.xml"]), FileFormat::Hwpx);
}
