//! 관계형 — 한/글이 적은 꼴의 수평선·수직선은 HWPX로 열고 HWP·HWPX로 여러 번 저장해도 크기 0과 그린 끝점이 그대로다.
//! 주석 갱신: 2026-12-23T21:50:00+09:00 (새 파일).
//! 실물 인쇄 좌표·픽셀을 대상으로 하는 검사는 없다. 그린 끝점은 처음 연 문서와 저장본 사이의 관계만 본다.
//!
//! 한/글 12.30(Mac)은 선을 `orgSz` 100×100으로 두고 배율로 늘린다. 눕힌 선은 `curSz height="0"`, `scaMatrix e5="0"`,
//! `hp:sz height="0"`이다. 크기를 바꾸지 않은 도형은 `curSz`가 0이어도 배율이 0이 아니어서 `orgSz`가 현재 크기다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::shape::ShapeObject;
use rhwp::wasm_api::HwpDocument;
use std::io::{Cursor, Read, Write};

/// 빈 문서 첫 문단에 개체 XML을 넣어 연다.
fn open(object: &str) -> DocumentCore {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, "글").unwrap();
    let mut input = zip::ZipArchive::new(Cursor::new(doc.export_hwpx_native().unwrap())).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for i in 0..input.len() {
        let mut entry = input.by_index(i).unwrap();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).unwrap();
        let name = entry.name().expect("HWPX ZIP 엔트리 이름").to_string();
        if name == "Contents/section0.xml" {
            let xml = String::from_utf8(data).unwrap();
            let edited = xml.replacen("<hp:t>글", &format!("{object}<hp:t>글"), 1);
            assert_ne!(edited, xml, "본문 XML 을 고치지 못했다");
            data = edited.into_bytes();
        }
        let options =
            zip::write::SimpleFileOptions::default().compression_method(entry.compression());
        output.start_file(name, options).unwrap();
        output.write_all(&data).unwrap();
    }
    DocumentCore::from_bytes(&output.finish().unwrap().into_inner()).unwrap()
}

const UNIT: &str = r#"e1="1" e2="0" e3="0" e4="0" e5="1" e6="0""#;
const COMMON: &str = r#"numberingType="NONE" textWrap="IN_FRONT_OF_TEXT" textFlow="BOTH_SIDES" lock="0" dropcapstyle="None" href="""#;

fn place(width: i32, height: i32, inline: bool) -> String {
    let (inline, relative) = if inline { (1, "PARA") } else { (0, "PAPER") };
    format!(
        r#"<hp:sz width="{width}" widthRelTo="ABSOLUTE" height="{height}" heightRelTo="ABSOLUTE" protect="0"/><hp:pos treatAsChar="{inline}" affectLSpacing="0" flowWithText="0" allowOverlap="1" holdAnchorAndSO="0" vertRelTo="{relative}" horzRelTo="{relative}" vertAlign="TOP" horzAlign="LEFT" vertOffset="20000" horzOffset="12000"/><hp:outMargin left="0" right="0" top="0" bottom="0"/>"#
    )
}

/// 한/글처럼 100×100 원본을 배율로 늘린 선. `child`면 묶음 안 선이다(크기·자리 요소가 없고 묶음 배율이 뒤따른다).
fn line(connector: bool, width: i32, height: i32, placed: &str, child: bool) -> String {
    let (tag, kind, start, end) = if connector {
        (
            "hp:connectLine",
            r#" type="STRAIGHT_NOARROW""#,
            r#"<hp:startPt x="0" y="0" subjectIDRef="0" subjectIdx="0"/>"#,
            r#"<hp:endPt x="100" y="100" subjectIDRef="0" subjectIdx="0"/>"#,
        )
    } else {
        (
            "hp:line",
            "",
            r#"<hc:startPt x="0" y="0"/>"#,
            r#"<hc:endPt x="100" y="100"/>"#,
        )
    };
    let level = i32::from(child);
    let group = if child {
        format!("<hc:scaMatrix {UNIT}/><hc:rotMatrix {UNIT}/>")
    } else {
        String::new()
    };
    let (e1, e5) = (f64::from(width) / 100.0, f64::from(height) / 100.0);
    format!(
        r##"<{tag} id="0" zOrder="0" {COMMON} groupLevel="{level}" instid="77"{kind} isReverseHV="0"><hp:offset x="0" y="0"/><hp:orgSz width="100" height="100"/><hp:curSz width="{width}" height="{height}"/><hp:flip horizontal="0" vertical="0"/><hp:rotationInfo angle="0" centerX="{}" centerY="{}" rotateimage="1"/><hp:renderingInfo><hc:transMatrix {UNIT}/><hc:scaMatrix e1="{e1}" e2="0" e3="0" e4="0" e5="{e5}" e6="0"/><hc:rotMatrix {UNIT}/>{group}</hp:renderingInfo><hp:lineShape color="#FF0000" width="141" style="SOLID" endCap="FLAT" headStyle="NORMAL" tailStyle="NORMAL" headfill="0" tailfill="0" headSz="SMALL_SMALL" tailSz="SMALL_SMALL" outlineStyle="NORMAL" alpha="0"/><hp:shadow type="NONE" color="#B2B2B2" offsetX="0" offsetY="0" alpha="0"/>{start}{end}{placed}</{tag}>"##,
        width / 2,
        height / 2,
    )
}

/// 12000×9000 사각형과 선을 묶은 개체.
fn group(child: &str, inline: bool) -> String {
    let rect = format!(
        r##"<hp:rect id="0" zOrder="0" {COMMON} groupLevel="1" instid="78" ratio="0"><hp:offset x="0" y="0"/><hp:orgSz width="12000" height="9000"/><hp:curSz width="0" height="0"/><hp:flip horizontal="0" vertical="0"/><hp:rotationInfo angle="0" centerX="6000" centerY="4500" rotateimage="1"/><hp:renderingInfo><hc:transMatrix {UNIT}/><hc:scaMatrix {UNIT}/><hc:rotMatrix {UNIT}/><hc:scaMatrix {UNIT}/><hc:rotMatrix {UNIT}/></hp:renderingInfo><hp:lineShape color="#000000" width="33" style="SOLID" endCap="FLAT" headStyle="NORMAL" tailStyle="NORMAL" headfill="1" tailfill="1" headSz="MEDIUM_MEDIUM" tailSz="MEDIUM_MEDIUM" outlineStyle="NORMAL" alpha="0"/><hp:shadow type="NONE" color="#B2B2B2" offsetX="0" offsetY="0" alpha="0"/><hc:pt0 x="0" y="0"/><hc:pt1 x="12000" y="0"/><hc:pt2 x="12000" y="9000"/><hc:pt3 x="0" y="9000"/></hp:rect>"##
    );
    format!(
        r#"<hp:container id="79" zOrder="0" {COMMON} groupLevel="0" instid="79"><hp:offset x="0" y="0"/><hp:orgSz width="12000" height="9000"/><hp:curSz width="0" height="0"/><hp:flip horizontal="0" vertical="0"/><hp:rotationInfo angle="0" centerX="6000" centerY="4500" rotateimage="1"/><hp:renderingInfo><hc:transMatrix {UNIT}/><hc:scaMatrix {UNIT}/><hc:rotMatrix {UNIT}/></hp:renderingInfo>{rect}{child}{}</hp:container>"#,
        place(12000, 9000, inline)
    )
}

/// 도형마다 (공통 폭·높이, 현재 폭·높이). 묶음은 안의 도형까지 편다. HWP는 묶음 안 도형의 공통 크기를 저장하지 않아 0으로 둔다.
fn sizes(core: &DocumentCore) -> Vec<[u32; 4]> {
    fn walk(shape: &ShapeObject, child: bool, out: &mut Vec<[u32; 4]>) {
        let (common, attr) = (shape.common(), shape.shape_attr());
        let (width, height) = if child {
            (0, 0)
        } else {
            (common.width, common.height)
        };
        out.push([width, height, attr.current_width, attr.current_height]);
        if let ShapeObject::Group(group) = shape {
            group
                .children
                .iter()
                .for_each(|child| walk(child, true, out));
        }
    }
    let mut out = Vec::new();
    for control in &core.document().sections[0].paragraphs[0].controls {
        if let Control::Shape(shape) = control {
            walk(shape, false, &mut out);
        }
    }
    out
}

/// 첫 쪽에 그린 빨간 선의 끝점.
fn drawn(core: &DocumentCore) -> Vec<[f64; 4]> {
    let svg = core.render_page_svg_native(0).unwrap();
    svg.split("<line ")
        .skip(1)
        .map(|tag| tag.split('>').next().unwrap())
        .filter(|tag| tag.to_ascii_lowercase().contains("#ff0000"))
        .map(|tag| {
            ["x1", "y1", "x2", "y2"].map(|name| {
                let value = tag.split(&format!("{name}=\"")).nth(1).unwrap();
                value.split('"').next().unwrap().parse().unwrap()
            })
        })
        .collect()
}

#[test]
fn flat_lines_keep_zero_size_and_end_points_over_saves() {
    let px = |hu: i32| f64::from(hu) * 96.0 / 7200.0;
    for (width, height) in [(14755, 0), (0, 9000), (8000, 5000)] {
        for connector in [false, true] {
            for inline in [false, true] {
                for grouped in [false, true] {
                    let label = format!(
                        "{width}×{height} 연결선={connector} 글자처럼={inline} 묶음={grouped}"
                    );
                    let first = open(&if grouped {
                        group(&line(connector, width, height, "", true), inline)
                    } else {
                        line(
                            connector,
                            width,
                            height,
                            &place(width, height, inline),
                            false,
                        )
                    });
                    let (size, ends) = (sizes(&first), drawn(&first));
                    let own = size.last().unwrap();
                    assert_eq!(
                        own[2..],
                        [width as u32, height as u32],
                        "{label}: 현재 크기"
                    );
                    if !grouped {
                        assert_eq!(own[..2], own[2..], "{label}: 공통 크기");
                    }
                    assert_eq!(ends.len(), 1, "{label}: 선 하나");
                    let [x1, y1, x2, y2] = ends[0];
                    assert!(
                        (x2 - x1 - px(width)).abs() < 0.02 && (y2 - y1 - px(height)).abs() < 0.02,
                        "{label}: 그린 끝점 {ends:?}"
                    );
                    // 두 번 왕복: 같은 형식으로 거듭, 그리고 형식을 번갈아 저장한다.
                    for formats in [["hwpx"; 4], ["hwp"; 4], ["hwpx", "hwp", "hwpx", "hwp"]] {
                        let mut bytes = None;
                        for (step, format) in formats.into_iter().enumerate() {
                            let opened = bytes
                                .as_ref()
                                .map(|bytes: &Vec<u8>| DocumentCore::from_bytes(bytes).unwrap());
                            let core = opened.as_ref().unwrap_or(&first);
                            let saved = match format {
                                "hwp" => core.export_hwp_native(),
                                _ => core.export_hwpx_native(),
                            }
                            .unwrap();
                            let reopened = DocumentCore::from_bytes(&saved).unwrap();
                            let at = format!("{label}: {formats:?} {step}번째");
                            assert_eq!(sizes(&reopened), size, "{at} 크기");
                            let now = drawn(&reopened);
                            assert_eq!(now.len(), 1, "{at} 선 하나");
                            for (a, b) in now[0].iter().zip(&ends[0]) {
                                assert!((a - b).abs() < 0.02, "{at} 끝점 {now:?} ≠ {ends:?}");
                            }
                            bytes = Some(saved);
                        }
                    }
                }
            }
        }
    }
}

/// 한/글은 눕힌 선의 `hp:sz`를 1로도 적는다. 그 값은 두고 현재 크기만 0으로 읽는다.
#[test]
fn flat_lines_keep_an_object_size_of_one() {
    for (width, height) in [(14755, 0), (0, 9000)] {
        let (w, h) = (width.max(1), height.max(1));
        let first = open(&line(false, width, height, &place(w, h, false), false));
        let want = [[w, h, width, height].map(|v| v as u32)];
        assert_eq!(sizes(&first), want);
        let hwp = DocumentCore::from_bytes(&first.export_hwp_native().unwrap()).unwrap();
        assert_eq!(sizes(&hwp), want, "HWP");
        let hwpx = DocumentCore::from_bytes(&hwp.export_hwpx_native().unwrap()).unwrap();
        assert_eq!(sizes(&hwpx), want, "HWPX");
    }
}

/// 크기를 바꾸지 않은 도형의 `curSz` 0은 크기가 없다는 뜻이 아니다. 한 축만 0이어도 배율이 0이 아니면 `orgSz`를 쓴다.
#[test]
fn unscaled_shapes_still_take_their_original_size() {
    let shape = |current: &str, scale: &str| {
        let object = line(false, 100, 100, &place(12000, 8000, false), false)
            .replace(
                r#"<hp:orgSz width="100" height="100"/>"#,
                r#"<hp:orgSz width="12000" height="8000"/>"#,
            )
            .replace(r#"<hp:curSz width="100" height="100"/>"#, current)
            .replace(
                r#"<hc:endPt x="100" y="100"/>"#,
                r#"<hc:endPt x="12000" y="8000"/>"#,
            )
            .replace(
                r#"<hc:scaMatrix e1="1" e2="0" e3="0" e4="0" e5="1" e6="0"/>"#,
                scale,
            );
        assert!(object.contains(current) && object.contains(scale));
        sizes(&open(&object))
    };
    let unit = format!("<hc:scaMatrix {UNIT}/>");
    for current in [
        r#"<hp:curSz width="0" height="0"/>"#,
        r#"<hp:curSz width="0" height="8000"/>"#,
        r#"<hp:curSz width="12000" height="0"/>"#,
    ] {
        assert_eq!(
            shape(current, &unit),
            [[12000, 8000, 12000, 8000]],
            "{current}"
        );
    }
    // 배율을 모두 0으로 적은 잘못된 파일도 크기를 잃지 않는다.
    let broken = r#"<hc:scaMatrix e1="0" e2="0" e3="0" e4="0" e5="0" e6="0"/>"#;
    assert_eq!(
        shape(r#"<hp:curSz width="0" height="0"/>"#, broken),
        [[12000, 8000, 12000, 8000]]
    );
}

/// 개체 크기와 현재 크기를 바꿔 HWP로 저장해 다시 연다.
fn hwp_with_sizes(object: &str, common: [i32; 2], current: [i32; 2]) -> DocumentCore {
    let mut core = open(object);
    let document = core.document_mut();
    for control in &mut document.sections[0].paragraphs[0].controls {
        let Control::Shape(shape) = control else {
            continue;
        };
        let ShapeObject::Line(line) = shape.as_mut() else {
            panic!("선")
        };
        [line.common.width, line.common.height] = common.map(|v| v as u32);
        let attr = &mut line.drawing.shape_attr;
        [attr.current_width, attr.current_height] = current.map(|v| v as u32);
    }
    document.sections[0].raw_stream = None;
    DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap()
}

/// 구판은 눕힌 선의 0을 원래 크기 100으로 바꿔 저장했다. 배율은 0으로 남아 있어 그 파일을 열면 바로 편다.
/// `damaged`는 (성한 선 XML, 개체 크기가 100인 XML, 100이 된 크기)로 구판 파일을 만든다.
fn check_opens_flat(damaged: impl Fn(&str, &str, [i32; 2]) -> DocumentCore) {
    for connector in [false, true] {
        for (width, height) in [(14755, 0), (0, 9000)] {
            let (w, h) = (width.max(100), height.max(100));
            let object = |w, h| line(connector, width, height, &place(w, h, false), false);
            let good = object(width, height);
            let core = damaged(&good, &object(w, h), [w, h]);
            // 성한 파일과 견주기만 하면 앞뒤가 함께 틀려도 드러나지 않아, 바른 크기를 값으로 못 박는다.
            let flat = [[width, height, width, height].map(|v| v as u32)];
            assert_eq!(sizes(&core), flat, "연결선={connector}");
            assert_eq!(drawn(&core), drawn(&open(&good)), "연결선={connector}");
        }
    }
}

#[test]
fn hwpx_lines_saved_slanted_by_older_versions_open_flat_again() {
    check_opens_flat(|_, slanted, _| open(slanted));
}

#[test]
fn hwp_lines_saved_slanted_by_older_versions_open_flat_again() {
    check_opens_flat(|good, _, size| hwp_with_sizes(good, size, size));
}

/// 정말 높이가 100인 선(배율 1)과, 개체 크기가 1이고 현재 크기만 100인 표본 HWP의 꼴은 그대로 둔다.
#[test]
fn lines_that_are_not_damaged_keep_their_size() {
    let object = line(false, 14755, 100, &place(14755, 100, false), false);
    let real = [[14755, 100, 14755, 100]];
    assert_eq!(sizes(&open(&object)), real);
    let saved = hwp_with_sizes(&object, [14755, 100], [14755, 100]);
    assert_eq!(sizes(&saved), real);
    let flat = line(false, 14755, 0, &place(14755, 0, false), false);
    let kept = hwp_with_sizes(&flat, [14755, 1], [14755, 100]);
    assert_eq!(sizes(&kept), [[14755, 1, 14755, 100]]);
}
