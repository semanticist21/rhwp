//! 문서에 포함하지 않은(연결) 그림의 복사. 한컴 2024는 다른 문서에 붙여도 연결한 채 자리·크기·자르기를 지킨다.
//! 표본은 한컴 2024에서 만든 것으로, 자른 그림 하나가 `C:\Users\Public\hplink\linkpic.png`에 연결돼 있다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::model::bin_data::BinDataType;
use rhwp::model::control::Control;
use rhwp::model::image::Picture;
use rhwp::wasm_api::HwpDocument;
use serde_json::Value;

const PNG: &[u8] = include_bytes!("../../assets/logo/logo-32.png");
const LINK: &str = r"C:\Users\Public\hplink\linkpic.png";
const SOURCES: [(&str, &[u8]); 2] = [
    (
        "hwp",
        include_bytes!("../fixtures/linked_picture_copy/source.hwp"),
    ),
    (
        "hwpx",
        include_bytes!("../fixtures/linked_picture_copy/source.hwpx"),
    ),
];

fn pictures(doc: &HwpDocument) -> Vec<(usize, usize, &Picture)> {
    let paragraphs = doc.document().sections[0].paragraphs.iter().enumerate();
    paragraphs
        .flat_map(|(para, p)| {
            p.controls
                .iter()
                .enumerate()
                .map(move |(i, c)| (para, i, c))
        })
        .filter_map(|(para, i, c)| match c {
            Control::Picture(picture) => Some((para, i, picture.as_ref())),
            _ => None,
        })
        .collect()
}

fn references(doc: &HwpDocument) -> Vec<Value> {
    serde_json::from_str(&doc.get_external_image_references()).unwrap()
}

/// 자리·크기·자르기.
fn shape(picture: &Picture) -> String {
    let common = &picture.common;
    format!(
        "{:?}",
        (
            (common.width, common.height, common.treat_as_char),
            (common.vertical_offset, common.horizontal_offset),
            (common.vert_rel_to, common.horz_rel_to),
            &picture.crop,
        )
    )
}

fn assert_linked(doc: &HwpDocument, want: &str, count: usize, name: &str) {
    let found = pictures(doc);
    assert_eq!(found.len(), count, "{name}");
    for (_, _, picture) in found {
        assert_eq!(shape(picture), want, "{name}");
        assert_eq!(
            picture.image_attr.external_path.as_deref(),
            Some(LINK),
            "{name}"
        );
        let id = usize::from(picture.image_attr.bin_data_id);
        let record = &doc.document().doc_info.bin_data_list[id - 1];
        assert_eq!(record.data_type, BinDataType::Link, "{name}");
        assert_eq!(record.abs_path.as_deref(), Some(LINK), "{name}");
    }
}

/// 그림이 든 문단을 복사한 조각과 그 그림의 모양.
fn copied(source: &mut HwpDocument) -> (String, HwpDocument) {
    let (para, _, picture) = pictures(source)[0];
    let want = shape(picture);
    assert!(picture.crop.left > 0, "자른 그림이어야 한다");
    let paragraph = &source.document().sections[0].paragraphs[para];
    let end = paragraph.text.chars().count();
    source.copy_selection_native(0, para, 0, para, end).unwrap();
    let fragment = source.export_clipboard_native().unwrap();
    (want, HwpDocument::from_bytes(&fragment).unwrap())
}

fn blank() -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc
}

#[test]
fn a_linked_picture_stays_linked_in_another_document() {
    for (format, bytes) in SOURCES {
        let mut source = HwpDocument::from_bytes(bytes).unwrap();
        let (want, fragment) = copied(&mut source);

        // 같은 문서와 다른 문서에 붙인다.
        for (name, mut target, count) in [
            ("같은 문서", HwpDocument::from_bytes(bytes).unwrap(), 2),
            ("다른 문서", blank(), 1),
        ] {
            let name = format!("{format} {name}");
            target.insert_text_native(0, 0, 0, "앞").unwrap();
            let before = target.export_hwpx_native().unwrap();
            let snapshot = target.save_snapshot_native();
            target.import_clipboard_native(fragment.document()).unwrap();
            let out = target.paste_internal_native(0, 0, 1).unwrap();
            assert!(out.contains("\"ok\":true"), "{name}: {out}");
            assert_linked(&target, &want, count, &name);
            for (step, saved) in [
                ("HWP", target.export_hwp_with_adapter_snapshot().unwrap()),
                ("HWPX", target.export_hwpx_native().unwrap()),
            ] {
                let reopened = HwpDocument::from_bytes(&saved).unwrap();
                assert_linked(&reopened, &want, count, &format!("{name} {step}"));
            }
            target.restore_snapshot_native(snapshot).unwrap();
            assert_eq!(target.export_hwpx_native().unwrap(), before, "{name}");
        }
    }
}

/// 들일 조각이 연결 파일의 바이트를 가지고 있으면 붙인 그림도 그 그림을 보이고, 저장본에는 경로만 남는다.
#[test]
fn a_loaded_link_keeps_showing_after_the_import() {
    for (format, bytes) in SOURCES {
        let mut source = HwpDocument::from_bytes(bytes).unwrap();
        let (want, mut fragment) = copied(&mut source);
        let key = references(&fragment)[0]["key"]
            .as_str()
            .unwrap()
            .to_string();
        assert_eq!(fragment.inject_external_image_by_key(&key, PNG, LINK), 1);
        let mut target = blank();
        // 두 번째로 붙인 그림은 같은 연결을 함께 쓴다.
        for count in 1..=2 {
            target.import_clipboard_native(fragment.document()).unwrap();
            let out = target.paste_internal_native(0, 0, 0).unwrap();
            assert!(out.contains("\"ok\":true"), "{format}: {out}");
            assert_linked(&target, &want, count, format);
            assert_eq!(references(&target).len(), 1, "{format}");
            assert_eq!(references(&target)[0]["loaded"], true, "{format}");
        }
        for (para, control, _) in pictures(&target) {
            let shown = target.get_control_image_data_native(0, para, &[], control);
            assert_eq!(shown.unwrap(), PNG, "{format}");
        }
        for saved in [
            target.export_hwp_with_adapter_snapshot().unwrap(),
            target.export_hwpx_native().unwrap(),
        ] {
            let reopened = HwpDocument::from_bytes(&saved).unwrap();
            assert_linked(&reopened, &want, 2, format);
            assert_eq!(references(&reopened)[0]["loaded"], false, "{format}");
        }
    }
}

/// 차트 파트는 레코드 없이 콘텐츠 목록에 있다. 차트가 있는 HWPX에도 연결 그림과 넣은 그림이 붙고, 그림과 차트는
/// 저장한 뒤에도 제 자료를 가리킨다.
#[test]
fn pictures_are_pasted_into_a_document_with_charts() {
    const CHART: &[u8] = include_bytes!("../fixtures/chart_blank_value/filled.hwpx");
    // HWP에는 차트 파트가 없어 읽은 곳(source)은 다르다.
    let chart = |doc: &HwpDocument| {
        let data = doc.get_chart_data_by_index_native(0).unwrap();
        let data: Value = serde_json::from_str(&data).unwrap();
        (data["labels"].clone(), data["series"].clone())
    };
    let insert = |doc: &mut HwpDocument| {
        let out =
            doc.insert_picture_native(0, 0, 0, &[], PNG, 2400, 2400, 32, 32, "png", "", None, None);
        out.unwrap();
    };
    // 그림마다 연결 경로와 그 그림이 보이는 바이트. 차례는 보지 않는다.
    let shown = |doc: &HwpDocument| -> Vec<(Option<String>, Option<Vec<u8>>)> {
        let mut shown: Vec<_> = pictures(doc)
            .into_iter()
            .map(|(_, _, picture)| {
                let bytes = doc.get_bin_data_image_data_native(picture.image_attr.bin_data_id);
                let path = picture.image_attr.external_path.clone();
                (path, bytes.ok().filter(|bytes| !bytes.is_empty()))
            })
            .collect();
        shown.sort();
        shown
    };
    let link = |bytes: Option<&[u8]>| (Some(LINK.to_string()), bytes.map(<[u8]>::to_vec));
    let own = || (None, Some(PNG.to_vec()));
    for (format, bytes) in SOURCES {
        for loaded in [false, true] {
            // 차트 문서에 그림을 먼저 넣어 두어도 같다.
            for first in [false, true] {
                let name = format!("{format} 읽음 {loaded} 그림 먼저 {first}");
                let mut source = HwpDocument::from_bytes(bytes).unwrap();
                let (_, mut linked) = copied(&mut source);
                if loaded {
                    let key = references(&linked)[0]["key"].as_str().unwrap().to_string();
                    assert_eq!(linked.inject_external_image_by_key(&key, PNG, LINK), 1);
                }
                let mut embedded = blank();
                insert(&mut embedded);
                embedded.copy_selection_native(0, 0, 0, 0, 1).unwrap();
                let embedded =
                    HwpDocument::from_bytes(&embedded.export_clipboard_native().unwrap()).unwrap();

                let mut target = HwpDocument::from_bytes(CHART).unwrap();
                let values = chart(&target);
                let mut before = shown(&target);
                if first {
                    insert(&mut target);
                    before.push(own());
                }
                for fragment in [&linked, &embedded] {
                    target.import_clipboard_native(fragment.document()).unwrap();
                    let out = target.paste_internal_native(0, 0, 0).unwrap();
                    assert!(out.contains("\"ok\":true"), "{name}: {out}");
                }
                before.push(own());
                let want = |bytes| {
                    let mut want = before.clone();
                    want.push(link(bytes));
                    want.sort();
                    want
                };
                assert_eq!(shown(&target), want(loaded.then_some(PNG)), "{name}");
                assert_eq!(references(&target)[0]["loaded"], loaded, "{name}");
                assert_eq!(chart(&target), values, "{name}");
                for (step, saved) in [
                    ("HWP", target.export_hwp_with_adapter_snapshot().unwrap()),
                    ("HWPX", target.export_hwpx_native().unwrap()),
                ] {
                    let reopened = HwpDocument::from_bytes(&saved).unwrap();
                    assert_eq!(shown(&reopened), want(None), "{name} {step}");
                    assert_eq!(chart(&reopened), values, "{name} {step}");
                }
            }
        }
    }
}

/// 그림 하나를 첫 문단 앞에 넣는다.
fn insert(doc: &mut HwpDocument, image: &[u8], size: u32) {
    doc.insert_picture_native(
        0,
        0,
        0,
        &[],
        image,
        size,
        size,
        32,
        32,
        "png",
        "",
        None,
        None,
    )
    .unwrap();
}

/// 그림 하나를 새 그림으로 들이는 세 길. 넣기, 앱 안의 붙이기, 다른 문서 내용 붙이기.
fn add(doc: &mut HwpDocument, way: usize, image: &[u8], size: u32) {
    if way == 0 {
        return insert(doc, image, size);
    }
    let mut source = blank();
    insert(&mut source, image, size);
    if way == 2 {
        let foreign = source.document().clone();
        doc.paste_foreign_document_native(0, 0, 0, foreign).unwrap();
        return;
    }
    source.copy_selection_native(0, 0, 0, 0, 1).unwrap();
    let fragment = HwpDocument::from_bytes(&source.export_clipboard_native().unwrap()).unwrap();
    doc.import_clipboard_native(fragment.document()).unwrap();
    doc.paste_internal_native(0, 0, 0).unwrap();
}

/// 폭마다 그 그림이 보이는 바이트. 자료가 없으면 `None`이다.
fn shown(doc: &HwpDocument) -> Vec<(u32, Option<Vec<u8>>)> {
    let mut shown: Vec<_> = pictures(doc)
        .into_iter()
        .map(|(_, _, picture)| {
            let bytes = doc.get_bin_data_image_data_native(picture.image_attr.bin_data_id);
            let bytes = bytes.ok().filter(|bytes| !bytes.is_empty());
            (picture.common.width, bytes)
        })
        .collect();
    shown.sort();
    shown
}

/// 문서와 두 형식으로 저장해 다시 연 문서.
fn with_saved(doc: &HwpDocument) -> Vec<(&'static str, Vec<(u32, Option<Vec<u8>>)>)> {
    let hwp = doc.export_hwp_with_adapter_snapshot().unwrap();
    let hwpx = doc.export_hwpx_native().unwrap();
    vec![
        ("문서", shown(doc)),
        ("HWP", shown(&HwpDocument::from_bytes(&hwp).unwrap())),
        ("HWPX", shown(&HwpDocument::from_bytes(&hwpx).unwrap())),
    ]
}

/// 자료가 없는 그림의 번호가 다음에 실릴 자리나 차트 파트의 순번과 겹쳐도, 새로 넣거나 붙인 그림이 그 그림에
/// 나타나지 않는다.
#[test]
fn a_picture_without_data_does_not_take_the_next_picture() {
    const CHART: &[u8] = include_bytes!("../fixtures/chart_blank_value/filled.hwpx");
    const OTHER: &[u8] = include_bytes!("../../assets/logo/logo-16.png");
    const NEW: u32 = 3000;
    let own = blank();
    for (kind, bytes) in [
        ("차트", CHART.to_vec()),
        ("HWP", own.export_hwp_with_adapter_snapshot().unwrap()),
        ("HWPX", own.export_hwpx_native().unwrap()),
    ] {
        for way in 0..3 {
            let mut target = HwpDocument::from_bytes(&bytes).unwrap();
            insert(&mut target, OTHER, 2400);
            let next = target.document().doc_info.bin_data_list.len() as u16 + 1;
            for paragraph in &mut target.document_mut().sections[0].paragraphs {
                for control in &mut paragraph.controls {
                    if let Control::Picture(picture) = control {
                        picture.image_attr.bin_data_id = next;
                    }
                }
            }
            let mut want: Vec<_> = pictures(&target)
                .iter()
                .map(|(_, _, picture)| (picture.common.width, None))
                .collect();
            add(&mut target, way, PNG, NEW);
            want.push((NEW, Some(PNG.to_vec())));
            want.sort();
            for (step, found) in with_saved(&target) {
                assert_eq!(found, want, "{kind} 길 {way} {step}");
            }
        }
    }
}

/// 스트림이 빠진 HWP에서도 그림은 제 번호의 자료를 보인다. 빠진 그림은 비어 있고, 뒤 그림과 새로 넣은 그림은 제 것을
/// 보이며 저장해도 같다.
#[test]
fn a_missing_picture_stream_keeps_its_place() {
    const OTHER: &[u8] = include_bytes!("../../assets/logo/logo-16.png");
    let mut source = blank();
    insert(&mut source, OTHER, 2400);
    insert(&mut source, PNG, 2700);
    for (missing, first, second) in [(1, None, Some(PNG)), (2, Some(OTHER), None)] {
        let saved = source.export_hwp_with_adapter_snapshot().unwrap();
        let mut container = cfb::CompoundFile::open(std::io::Cursor::new(saved)).unwrap();
        container
            .remove_stream(format!("/BinData/BIN{missing:04X}.png"))
            .unwrap();
        let broken = container.into_inner().into_inner();
        let own = |bytes: Option<&[u8]>| bytes.map(<[u8]>::to_vec);
        let mut want = vec![(2400, own(first)), (2700, own(second))];
        let opened = HwpDocument::from_bytes(&broken).unwrap();
        for (step, found) in with_saved(&opened) {
            assert_eq!(found, want, "{missing}번 {step}");
        }
        want.push((3000, own(Some(OTHER))));
        for way in 0..3 {
            let mut target = HwpDocument::from_bytes(&broken).unwrap();
            add(&mut target, way, OTHER, 3000);
            for (step, found) in with_saved(&target) {
                assert_eq!(found, want, "{missing}번 길 {way} {step}");
            }
        }
    }
}

/// 한컴처럼 HWP의 연결 그림을 HWPX로 저장하면 그림 종류를 경로에서 얻는다.
#[test]
fn a_link_from_hwp_is_saved_with_its_picture_type() {
    let doc = HwpDocument::from_bytes(SOURCES[0].1).unwrap();
    let hwpx = doc.export_hwpx_native().unwrap();
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(hwpx)).unwrap();
    let mut manifest = String::new();
    let mut part = zip.by_name("Contents/content.hpf").unwrap();
    std::io::Read::read_to_string(&mut part, &mut manifest).unwrap();
    let item = manifest
        .split("<opf:item ")
        .find(|item| item.contains("linkpic.png"));
    let item = item.unwrap();
    assert!(item.contains(r#"media-type="image/png""#), "{item}");
    assert!(item.contains(r#"isEmbeded="0""#), "{item}");
}
