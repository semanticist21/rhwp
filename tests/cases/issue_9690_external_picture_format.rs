use rhwp::wasm_api::HwpDocument;
use std::io::{Cursor, Read, Write};

const MANIFEST: &str = "Contents/content.hpf";

fn image_bytes(format: image::ImageFormat) -> Vec<u8> {
    let mut bytes = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(2, 3)
        .write_to(&mut bytes, format)
        .unwrap();
    bytes.into_inner()
}

fn replacements() -> [(Vec<u8>, &'static str, &'static str); 9] {
    let svg = br#"<svg xmlns="http://www.w3.org/2000/svg" width="2" height="3"><rect width="2" height="3" fill="red"/></svg>"#;
    let wmf = include_bytes!("../fixtures/wmf_monthly_trade_curve.wmf");
    let mut disk_wmf = wmf.to_vec();
    assert_eq!(&disk_wmf[..4], b"\x01\x00\x09\x00");
    disk_wmf[0] = 2;
    // 사각형 하나를 그리는 EMF. 헤더 88바이트, EMR_RECTANGLE 24바이트, EMR_EOF 20바이트다.
    let emf = [
        1u32,
        88,
        0,
        0,
        100,
        100,
        0,
        0,
        2540,
        2540,
        0x464D_4520,
        0x0001_0000,
        132,
        3,
        1,
        0,
        0,
        0,
        1920,
        1080,
        508,
        286,
        0x2B,
        24,
        10,
        10,
        90,
        80,
        0x0E,
        20,
        0,
        0,
        20,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    [
        (image_bytes(image::ImageFormat::Png), "png", "image/png"),
        (image_bytes(image::ImageFormat::Bmp), "bmp", "image/bmp"),
        (image_bytes(image::ImageFormat::Gif), "gif", "image/gif"),
        (image_bytes(image::ImageFormat::Jpeg), "jpg", "image/jpeg"),
        (image_bytes(image::ImageFormat::Tiff), "tiff", "image/tiff"),
        (svg.to_vec(), "svg", "image/svg+xml"),
        (wmf.to_vec(), "wmf", "image/wmf"),
        (disk_wmf, "wmf", "image/wmf"),
        (emf, "emf", "image/emf"),
    ]
}

fn document_with_png_link() -> Vec<u8> {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document().unwrap();
    doc.insert_picture(
        0,
        0,
        0,
        "",
        &image_bytes(image::ImageFormat::Png),
        3000,
        3000,
        2,
        3,
        "png",
        "fixture",
        None,
        None,
    )
    .unwrap();

    let mut source = zip::ZipArchive::new(Cursor::new(doc.export_hwpx().unwrap())).unwrap();
    let mut output = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let mut relinked = false;
    for index in 0..source.len() {
        let mut entry = source.by_index(index).unwrap();
        let name = entry.name().unwrap().to_string();
        if entry.is_dir() || name.starts_with("BinData/") {
            continue;
        }
        let options =
            zip::write::SimpleFileOptions::default().compression_method(entry.compression());
        output.start_file(&name, options).unwrap();
        if name == MANIFEST {
            let mut xml = String::new();
            entry.read_to_string(&mut xml).unwrap();
            assert!(xml.contains(r#"href="BinData/image1.png""#));
            let linked = xml.replace(
                r#"href="BinData/image1.png" media-type="image/png" isEmbeded="1""#,
                r#"href="C:/fixtures/missing.png" media-type="image/png" isEmbeded="0""#,
            );
            assert_ne!(linked, xml);
            output.write_all(linked.as_bytes()).unwrap();
            relinked = true;
        } else {
            std::io::copy(&mut entry, &mut output).unwrap();
        }
    }
    assert!(relinked);
    output.finish().unwrap().into_inner()
}

fn picture_location(doc: &HwpDocument) -> (u32, u32, u32) {
    let layout: serde_json::Value =
        serde_json::from_str(&doc.get_page_control_layout(0).unwrap()).unwrap();
    let pictures: Vec<_> = layout["controls"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| item["type"] == "image")
        .collect();
    assert_eq!(pictures.len(), 1);
    let picture = pictures[0];
    let index = |key: &str| picture[key].as_u64().unwrap() as u32;
    (index("secIdx"), index("paraIdx"), index("controlIdx"))
}

fn rendered_picture_bytes(doc: &HwpDocument) -> Vec<u8> {
    let (section, paragraph, control) = picture_location(doc);
    doc.get_control_image_data(section, paragraph, "", control)
        .unwrap()
}

fn embedded_picture(source: &[u8], replacement: &[u8], by_key: bool, refresh: bool) -> HwpDocument {
    let mut doc = HwpDocument::from_bytes(source).unwrap();
    let png = image_bytes(image::ImageFormat::Png);
    let first = if refresh { &png } else { replacement };
    let injected = if by_key {
        doc.inject_external_image_by_key("binData:1", first, "")
    } else {
        doc.inject_external_image("missing.png", first, "")
    };
    assert_eq!(injected, 1);
    if refresh {
        assert_eq!(
            doc.reload_external_image_by_key("binData:1", replacement, ""),
            1
        );
    }
    assert_eq!(rendered_picture_bytes(&doc), replacement);
    let mut linked = zip::ZipArchive::new(Cursor::new(doc.export_hwpx().unwrap())).unwrap();
    let mut manifest = String::new();
    linked
        .by_name(MANIFEST)
        .unwrap()
        .read_to_string(&mut manifest)
        .unwrap();
    assert!(
        manifest.contains(r#"href="C:/fixtures/missing.png" media-type="image/png" isEmbeded="0""#),
        "{manifest}"
    );
    assert!(!linked
        .file_names()
        .any(|name| name.expect("링크 패키지 항목 이름").starts_with("BinData/")));

    let (section, paragraph, control) = picture_location(&doc);
    doc.embed_picture_image(section, paragraph, "", control)
        .unwrap();
    doc
}

#[test]
fn explicit_embedding_persists_replacement_extension_and_mime() {
    let source = document_with_png_link();
    for (replacement, extension, mime) in replacements() {
        for (by_key, refresh) in [(false, false), (true, false), (true, true)] {
            let doc = embedded_picture(&source, &replacement, by_key, refresh);
            let saved = doc.export_hwpx().unwrap();
            let mut zip = zip::ZipArchive::new(Cursor::new(&saved)).unwrap();
            let mut manifest = String::new();
            zip.by_name(MANIFEST)
                .unwrap()
                .read_to_string(&mut manifest)
                .unwrap();
            let href = format!("BinData/image1.{extension}");
            let expected = format!(r#"href="{href}" media-type="{mime}" isEmbeded="1""#);
            assert!(
                manifest.contains(&expected),
                "{extension}, by key: {by_key}, refresh: {refresh}"
            );
            if extension != "png" {
                assert!(!manifest.contains("BinData/image1.png"));
            }

            let mut bytes = Vec::new();
            zip.by_name(&href).unwrap().read_to_end(&mut bytes).unwrap();
            assert_eq!(bytes, replacement);
            let reopened = HwpDocument::from_bytes(&saved).unwrap();
            assert_eq!(rendered_picture_bytes(&reopened), replacement);
        }
    }
}

#[test]
fn hwp_reopen_after_embedding_preserves_replacement_format() {
    let source = document_with_png_link();
    for (replacement, extension, _) in replacements() {
        for (by_key, refresh) in [(false, false), (true, false), (true, true)] {
            let doc = embedded_picture(&source, &replacement, by_key, refresh);

            let via_hwpx = HwpDocument::from_bytes(&doc.export_hwpx().unwrap()).unwrap();
            for embedded in [&doc, &via_hwpx] {
                let saved = embedded.export_hwp().unwrap();
                let parsed = rhwp::parse_document(&saved).unwrap();
                let contents = &parsed.bin_data_content;
                assert_eq!(contents.len(), 1);
                assert_eq!(contents[0].data.load(), replacement);
                assert!(
                    contents[0].extension.eq_ignore_ascii_case(extension),
                    "{extension}, by key: {by_key}, refresh: {refresh}"
                );
                let reopened = HwpDocument::from_bytes(&saved).unwrap();
                assert_eq!(rendered_picture_bytes(&reopened), replacement);
            }
        }
    }
}

#[test]
fn changing_a_link_writes_the_new_file_path_without_including_its_bytes() {
    let source = document_with_png_link();
    let as_hwp = HwpDocument::from_bytes(&source)
        .unwrap()
        .export_hwp()
        .unwrap();
    let new_path = "D:/이동한 그림/달라진 그림.jpg";
    let picture = image_bytes(image::ImageFormat::Jpeg);
    for source in [&source, &as_hwp] {
        for loaded in [false, true] {
            let mut doc = HwpDocument::from_bytes(source).unwrap();
            if loaded {
                assert_eq!(
                    doc.inject_external_image_by_key(
                        "binData:1",
                        &image_bytes(image::ImageFormat::Png),
                        "",
                    ),
                    1
                );
            }
            doc.set_image_data_link(1, new_path).unwrap();
            let links =
                serde_json::from_str::<serde_json::Value>(&doc.get_external_image_references())
                    .unwrap();
            assert_eq!(links[0]["originalPath"], new_path);
            assert_eq!(links[0]["loaded"], false);
            assert_eq!(
                doc.reload_external_image_by_key("binData:1", &picture, new_path),
                1
            );

            let hwpx = doc.export_hwpx().unwrap();
            let archive = zip::ZipArchive::new(Cursor::new(&hwpx)).unwrap();
            assert!(!archive
                .file_names()
                .any(|name| name.expect("링크 패키지 항목 이름").starts_with("BinData/")));
            for saved in [hwpx, doc.export_hwp().unwrap()] {
                let mut reopened = HwpDocument::from_bytes(&saved).unwrap();
                let links = serde_json::from_str::<serde_json::Value>(
                    &reopened.get_external_image_references(),
                )
                .unwrap();
                assert_eq!(links[0]["originalPath"], new_path);
                assert_eq!(links[0]["loaded"], false);
                assert_eq!(
                    reopened.inject_external_image_by_key("binData:1", &picture, new_path),
                    1
                );
                assert_eq!(rendered_picture_bytes(&reopened), picture);
            }
        }
    }
}

#[test]
fn missing_embed_before_a_link_cannot_overwrite_the_following_embedding() {
    let png = image_bytes(image::ImageFormat::Png);
    let jpg = image_bytes(image::ImageFormat::Jpeg);
    let original_path = "C:/fixtures/original.png";
    let new_path = "C:/fixtures/other.png";
    let mut source = HwpDocument::create_empty();
    source.create_blank_document().unwrap();
    for paragraph in 0..2 {
        source.split_paragraph(0, paragraph, 0, None).unwrap();
    }
    let mut link_at = None;
    for (slot, (bytes, ext)) in [(&png, "png"), (&png, "png"), (&jpg, "jpg")]
        .into_iter()
        .enumerate()
    {
        let placed = source
            .insert_picture(
                0,
                slot as u32,
                0,
                "",
                bytes,
                3000,
                3000,
                2,
                3,
                ext,
                "",
                None,
                None,
            )
            .unwrap();
        if slot == 1 {
            let item: serde_json::Value = serde_json::from_str(&placed).unwrap();
            let paragraph = item["paraIdx"].as_u64().unwrap() as u32;
            let control = item["controlIdx"].as_u64().unwrap() as u32;
            link_at = Some((paragraph as usize, control as usize));
            source
                .link_picture_image(0, paragraph, "", control, original_path)
                .unwrap();
        }
    }
    {
        // HWP 연결은 스토리지 번호가 없다. 다음 삽입 그림은 우연히 같은 번호를 쓴다.
        let model = source.document_mut();
        model.doc_info.bin_data_list[1].storage_id = 0;
        model.doc_info.bin_data_list[2].storage_id = 2;
        model.bin_data_content[2].id = 2;
    }
    let mut container = cfb::CompoundFile::open(Cursor::new(source.export_hwp().unwrap())).unwrap();
    container.remove_stream("/BinData/BIN0001.png").unwrap();
    let broken = container.into_inner().into_inner();
    // 스트림이 없는 그림도 자리를 지키므로 연결 그림은 제자리에 읽히고 뒤 그림은 그대로다.
    let mut doc = HwpDocument::from_bytes(&broken).unwrap();
    let contents = &doc.document().bin_data_content;
    assert_eq!(contents.len(), 3);
    assert!(contents[0].data.is_empty());
    assert_eq!(contents[2].data.load(), jpg);
    assert_eq!(
        doc.inject_external_image_by_key("binData:2", &png, original_path),
        1
    );
    let contents = &doc.document().bin_data_content;
    assert_eq!(contents[1].data.load(), png);
    assert_eq!(contents[2].data.load(), jpg);

    // 자리가 어긋난 모델에서는 뒤 그림을 덮어쓰지 않게 거절한다.
    let mut doc = HwpDocument::from_bytes(&broken).unwrap();
    doc.document_mut().bin_data_content.remove(0);
    let previous = doc.get_external_image_references();
    assert_eq!(doc.document().bin_data_content.len(), 2);
    assert_eq!(doc.document().bin_data_content[1].id, 2);
    assert_eq!(doc.document().bin_data_content[1].data.load(), jpg);
    assert!(doc.set_image_data_link_native(2, new_path).is_err());
    assert!(doc.set_image_data_link_native(2, "").is_err());
    let (para, ctrl) = link_at.unwrap();
    assert!(doc.embed_picture_image_native(0, para, &[], ctrl).is_err());
    assert_eq!(
        doc.reload_external_image_by_key("binData:2", &png, new_path),
        0
    );
    assert_eq!(
        doc.inject_external_image_by_key("binData:2", &png, original_path),
        0
    );
    assert_eq!(doc.get_external_image_references(), previous);
    assert_eq!(doc.document().bin_data_content[1].data.load(), jpg);

    let reopened = rhwp::parse_document(&doc.export_hwp().unwrap()).unwrap();
    assert!(reopened
        .bin_data_content
        .iter()
        .any(|content| content.id == 2 && content.data.load() == jpg));

    let hwpx = doc.export_hwpx().unwrap();
    let mut zip = zip::ZipArchive::new(Cursor::new(&hwpx)).unwrap();
    let preserved = (0..zip.len()).any(|index| {
        let mut part = zip.by_index(index).unwrap();
        let name = part.name().unwrap();
        if !name.starts_with("BinData/") || !name.ends_with(".jpg") {
            return false;
        }
        let mut bytes = Vec::new();
        part.read_to_end(&mut bytes).unwrap();
        bytes == jpg
    });
    assert!(
        preserved,
        "뒤 그림의 원래 JPEG는 HWPX 내보내기에 남아야 한다"
    );
}
