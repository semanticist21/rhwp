//! 관계형. 넣을 때 줄인 그림(imgDim = 픽셀×75가 원래 크기보다 큼)의 자르기와 그림 이미지 바꾸기.
//! 한컴 12.30은 줄인 그림도 자르기 양을 imgDim 단위로 보이고 적는다(3000px 그림을 150mm로 넣은 문서:
//! 확대/축소 비율 18.9%, 오른쪽 10mm 자르기 → imgClip 끝 222166 = 225000 − 10mm, 틀 너비 42520 → 41984). 그림 줄이기는 이미지를
//! 바꾸고 옛 BinData를 버린다(892 KB → 306 KB).
//! 기준: 자르기 양 = imgDim − imgClip 끝이고, 바꾼 이미지 바이트만 저장본에 남는다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::image::Picture;

const LOGO: &[u8] = include_bytes!("../../assets/logo/logo-16.png");

/// 16px 그림을 틀 `size`(HWPUNIT)로 넣은 문서와 그 그림의 (문단, 컨트롤).
fn with_picture(size: u32) -> (DocumentCore, usize, usize) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_picture_native(
        0,
        0,
        0,
        &[],
        LOGO,
        size,
        size,
        16,
        16,
        "png",
        "",
        None,
        None,
    )
    .unwrap();
    let (para, ctrl) = locate(&core);
    (core, para, ctrl)
}

fn locate(core: &DocumentCore) -> (usize, usize) {
    core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(pi, p)| {
            p.controls
                .iter()
                .position(|c| matches!(c, Control::Picture(_)))
                .map(|ci| (pi, ci))
        })
        .unwrap()
}

fn picture(core: &DocumentCore) -> &Picture {
    let (pi, ci) = locate(core);
    let Control::Picture(p) = &core.document().sections[0].paragraphs[pi].controls[ci] else {
        unreachable!()
    };
    p
}

fn crop_right_ui(core: &DocumentCore, para: usize, ctrl: usize) -> i64 {
    let v: serde_json::Value =
        serde_json::from_str(&core.get_picture_properties_native(0, para, ctrl).unwrap()).unwrap();
    v["cropRight"].as_i64().unwrap()
}

fn reopened(core: &DocumentCore) -> [(&'static str, DocumentCore); 2] {
    [
        (
            "HWP",
            DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap(),
        ),
        (
            "HWPX",
            DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap(),
        ),
    ]
}

#[test]
fn crop_amounts_use_img_dim_units_for_shrunk_pictures() {
    // 16px × 75 = 1200, 틀 600: 반으로 줄여 넣은 그림. 원래 크기(orgSz)는 틀과 같다(600).
    let (mut core, para, ctrl) = with_picture(600);
    assert_eq!(picture(&core).img_dim, (1200, 1200));
    assert_eq!(crop_right_ui(&core, para, ctrl), 0);
    let v: serde_json::Value =
        serde_json::from_str(&core.get_picture_properties_native(0, para, ctrl).unwrap()).unwrap();
    assert_eq!(
        (v["cropExtentWidth"].as_u64(), v["originalWidth"].as_u64()),
        (Some(1200), Some(600))
    );
    core.set_picture_properties_native(0, para, ctrl, r#"{"cropRight":150}"#)
        .unwrap();
    assert_eq!(
        picture(&core).crop.right,
        1200 - 150,
        "자르기 양은 imgDim 단위"
    );
    assert_eq!(crop_right_ui(&core, para, ctrl), 150);
    for (name, doc) in reopened(&core) {
        let (pi, ci) = locate(&doc);
        assert_eq!(picture(&doc).crop.right, 1050, "{name}");
        assert_eq!(crop_right_ui(&doc, pi, ci), 150, "{name}");
    }
    // 원래 끝을 넘어 되돌리면 원래 끝에서 멈춘다.
    core.set_picture_properties_native(0, para, ctrl, r#"{"cropRight":-50}"#)
        .unwrap();
    assert_eq!(picture(&core).crop.right, 1200);
}

#[test]
fn replacing_sole_picture_image_drops_old_bytes() {
    let (mut core, para, ctrl) = with_picture(600);
    let before = core.document().bin_data_content.len();
    let tiny: Vec<u8> = {
        // 같은 PNG의 바이트를 바꾼 다른 이미지로 둔다(디코딩은 검사하지 않는다).
        let mut v = LOGO.to_vec();
        v.extend_from_slice(b"shrunk");
        v
    };
    let r: serde_json::Value = serde_json::from_str(
        &core
            .replace_picture_image_native(0, para, &[], ctrl, &tiny, 8, 8, "png")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(r["replacedInPlace"], true);
    assert_eq!(core.document().bin_data_content.len(), before);
    let pic = picture(&core);
    assert_eq!(pic.img_dim, (600, 600));
    assert_eq!((pic.crop.right, pic.crop.bottom), (600, 600));
    assert_eq!(pic.shape_attr.original_width, 600, "원래 크기는 그대로");
    for (name, doc) in reopened(&core) {
        assert_eq!(doc.document().bin_data_content.len(), 1, "{name}");
        let pic = picture(&doc);
        let bytes = doc.document().bin_data_content[usize::from(pic.image_attr.bin_data_id) - 1]
            .data
            .load();
        assert_eq!(bytes, tiny, "{name}: 바꾼 이미지");
    }

    // HWP에서 연 그림(원본 꼬리 바이트가 있는 그림)도 새 imgDim으로 저장한다.
    let mut hwp = reopened(&core).into_iter().next().unwrap().1;
    let (pi, ci) = locate(&hwp);
    hwp.replace_picture_image_native(0, pi, &[], ci, LOGO, 16, 16, "png")
        .unwrap();
    for (name, doc) in reopened(&hwp) {
        let pic = picture(&doc);
        assert_eq!(pic.img_dim, (1200, 1200), "{name}");
        assert_eq!((pic.crop.right, pic.crop.bottom), (1200, 1200), "{name}");
    }

    // 같은 BinData를 두 그림이 쓰면 새 BinData를 달고 다른 그림은 그대로 둔다.
    let (mut core, _, _) = with_picture(600);
    let shared = picture(&core).image_attr.bin_data_id;
    core.insert_picture_native(0, 0, 0, &[], LOGO, 600, 600, 16, 16, "png", "", None, None)
        .unwrap();
    for p in &mut core.document_mut().sections[0].paragraphs {
        for c in &mut p.controls {
            if let Control::Picture(pic) = c {
                pic.image_attr.bin_data_id = shared;
            }
        }
    }
    let (para2, ctrl2) = locate(&core);
    let r: serde_json::Value = serde_json::from_str(
        &core
            .replace_picture_image_native(0, para2, &[], ctrl2, &tiny, 8, 8, "png")
            .unwrap(),
    )
    .unwrap();
    assert_eq!(r["replacedInPlace"], false);
    assert_ne!(r["binDataId"].as_u64().unwrap(), u64::from(shared));
}

/// HWPX에서 온 자르지 않은 그림을 HWP로 저장하면 한컴처럼 imgDim 자리에 0을 쓴다. 다시 열면 자르기 범위를
/// 원래 크기(orgSz)로 재지 않고 렌더러처럼 픽셀 크기에서 재야 한다. 한컴 12.30은 이 HWP의
/// 그림을 자르지 않은 전체로, 왼쪽을 자른 그림은 오른쪽 반으로 그린다.
#[test]
fn crop_extent_without_img_dim_follows_decoded_pixels() {
    // 16px × 75 = 1200 범위를 틀 20000으로 키워 넣는다. 저장은 앱(wasm exportHwp)과 같은 어댑터 경로다.
    let (core, para, ctrl) = with_picture(20000);
    let from_hwpx = |core: &DocumentCore| {
        let hwpx = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
        DocumentCore::from_bytes(&hwpx.export_hwp_with_adapter_snapshot().unwrap()).unwrap()
    };
    let props = |core: &DocumentCore| -> serde_json::Value {
        serde_json::from_str(&core.get_picture_properties_native(0, para, ctrl).unwrap()).unwrap()
    };
    let hwp = from_hwpx(&core);
    assert_eq!(picture(&hwp).img_dim, (0, 0), "HWPX→HWP는 imgDim 0을 쓴다");
    let v = props(&hwp);
    assert_eq!(
        (&v["cropExtentWidth"], &v["cropRight"], &v["cropBottom"]),
        (
            &serde_json::json!(1200),
            &serde_json::json!(0),
            &serde_json::json!(0)
        )
    );

    let mut hwpx = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    hwpx.set_picture_properties_native(0, para, ctrl, r#"{"cropLeft":600}"#)
        .unwrap();
    let hwp = DocumentCore::from_bytes(&hwpx.export_hwp_with_adapter_snapshot().unwrap()).unwrap();
    let v = props(&hwp);
    assert_eq!(
        (&v["cropExtentWidth"], &v["cropLeft"], &v["cropRight"]),
        (
            &serde_json::json!(1200),
            &serde_json::json!(600),
            &serde_json::json!(0)
        )
    );
}

/// 두 끝을 함께 자른 HWPX는 큰 쪽의 끝점조차 원본 크기가 아니다.
#[test]
fn hwpx_corner_crop_reference_survives_hwp_conversion() {
    let (mut core, para, ctrl) = with_picture(600);
    core.set_picture_properties_native(0, para, ctrl, r#"{"cropRight":300,"cropBottom":400}"#)
        .unwrap();
    let hwpx = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    let hwp = DocumentCore::from_bytes(&hwpx.export_hwp_with_adapter_snapshot().unwrap()).unwrap();
    for doc in [&hwpx, &hwp] {
        let pic = picture(doc);
        assert_eq!(pic.img_dim, (1200, 1200));
        assert_eq!((pic.crop.right, pic.crop.bottom), (900, 800));
        let (pi, ci) = locate(doc);
        assert_eq!(crop_right_ui(doc, pi, ci), 300);
    }
}

/// 옛 HWP 그림(한컴이 만든 머리말 그림 표본)은 imgDim 꼬리가 없고 자르기 끝점이 픽셀×75와 다르다
/// (2480×314px, 자르기 끝점 186000×23580). 한컴 12.30은 이 그림을 저장할 때 자르기 끝점을 imgDim으로
/// 쓴다. 자르면 그 기준을 imgDim으로 굳혀 자르기 범위가 바뀌지 않고, HWP·HWPX에 남는다.
#[test]
fn cropping_picture_without_img_dim_keeps_crop_extent() {
    let (core, para, ctrl) = with_picture(20000);
    for (tail_len, size) in [
        (1, (0, 0)),
        (5, (0, 0)),
        (9, (0, 0)),
        (17, (1200, 0)),
        (18, (0, 1215)),
    ] {
        let mut old = DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
        {
            let Control::Picture(p) =
                &mut old.document_mut().sections[0].paragraphs[para].controls[ctrl]
            else {
                unreachable!()
            };
            // 16px 그림을 옛 꼬리(원본 크기 없음)와 픽셀×75(1200)와 다른 자르기 끝점 1215로 만든다.
            p.img_dim = size;
            p.raw_picture_extra.truncate(tail_len);
            if tail_len >= 17 {
                p.raw_picture_extra[9..13].copy_from_slice(&size.0.to_le_bytes());
                p.raw_picture_extra[13..17].copy_from_slice(&size.1.to_le_bytes());
            }
            if tail_len == 18 {
                p.raw_picture_extra[17] = 128;
                p.image_attr.transparency = 50;
            }
            p.crop.bottom = 1215;
            p.shape_attr.original_width = 1200;
            p.shape_attr.original_height = 1215;
        }
        let props = |core: &DocumentCore| -> serde_json::Value {
            serde_json::from_str(&core.get_picture_properties_native(0, para, ctrl).unwrap())
                .unwrap()
        };
        assert_eq!(props(&old)["cropExtentHeight"], 1215);
        old.set_picture_properties_native(0, para, ctrl, r#"{"cropBottom":300}"#)
            .unwrap();
        assert_eq!(picture(&old).img_dim, (1200, 1215));
        assert_eq!(picture(&old).crop.bottom, 915);
        for (format, reopened) in reopened(&old) {
            let v = props(&reopened);
            assert_eq!(
                (&v["cropExtentHeight"], &v["cropBottom"]),
                (&serde_json::json!(1215), &serde_json::json!(300)),
                "{format}"
            );
            assert_eq!(picture(&reopened).img_dim, (1200, 1215), "{format}");
            if format == "HWP" && tail_len == 18 {
                assert_eq!(picture(&reopened).raw_picture_extra[17], 128);
            }
        }
    }
}

/// 한컴 12.30은 본문 너비로 줄여 넣은 그림의 원래 크기(orgSz)를 해상도로 잰 크기로 둔다(72dpi 1500px → 150000,
/// 틀 42520, 저장 배율 0.2835). `originalWidth`·`originalHeight`가 원래 크기와 그림 테두리 점을 바꾸고,
/// 화면은 그대로이며 HWP·HWPX에 남는다.
#[test]
fn original_size_can_differ_from_inserted_frame() {
    let (mut core, para, ctrl) = with_picture(600);
    let before = core.render_page_svg_native(0).unwrap();
    core.set_picture_properties_native(
        0,
        para,
        ctrl,
        r#"{"originalWidth":2400,"originalHeight":2400}"#,
    )
    .unwrap();
    assert_eq!(picture(&core).border_x, [0, 0, 2400, 0]);
    assert_eq!(core.render_page_svg_native(0).unwrap(), before);
    let props = |core: &DocumentCore| -> serde_json::Value {
        serde_json::from_str(&core.get_picture_properties_native(0, para, ctrl).unwrap()).unwrap()
    };
    for (format, reopened) in reopened(&core) {
        let v = props(&reopened);
        assert_eq!(
            (&v["originalWidth"], &v["width"], &v["cropExtentWidth"]),
            (
                &serde_json::json!(2400),
                &serde_json::json!(600),
                &serde_json::json!(1200)
            ),
            "{format}"
        );
        assert_eq!(
            reopened.render_page_svg_native(0).unwrap(),
            before,
            "{format}"
        );
    }
}

#[test]
fn transparency_completes_legacy_tail_without_duplicating_dimensions() {
    let (core, para, ctrl) = with_picture(600);
    for tail_len in [1, 5, 9, 17] {
        let mut old = DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
        let Control::Picture(p) =
            &mut old.document_mut().sections[0].paragraphs[para].controls[ctrl]
        else {
            unreachable!()
        };
        p.raw_picture_extra.truncate(tail_len);
        let expected_size = if tail_len == 17 { (1200, 1200) } else { (0, 0) };
        p.img_dim = expected_size;
        old.set_picture_properties_native(0, para, ctrl, r#"{"transparency":50}"#)
            .unwrap();
        let saved = DocumentCore::from_bytes(&old.export_hwp_native().unwrap()).unwrap();
        let p = picture(&saved);
        assert_eq!(p.raw_picture_extra.len(), 18);
        assert_eq!(p.img_dim, expected_size);
        assert_eq!(p.image_attr.transparency, 50);
    }
}

/// 두 그림이 함께 쓰던 이미지를 각각 같은 새 바이트로 바꾸면(그림 줄이기) 저장본에는 새 이미지 하나만 남는다.
/// 종전에는 첫 그림에 새 BinData를 단 뒤 둘째 그림에도 똑같은 이미지를 하나 더 넣었다.
#[test]
fn replacing_every_picture_that_shares_an_image_keeps_one_image() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    for _ in 0..3 {
        core.insert_picture_native(0, 0, 0, &[], LOGO, 600, 600, 16, 16, "png", "", None, None)
            .unwrap();
    }
    let places = |core: &DocumentCore| -> Vec<(usize, usize, u16)> {
        let mut out = Vec::new();
        for (pi, p) in core.document().sections[0].paragraphs.iter().enumerate() {
            for (ci, c) in p.controls.iter().enumerate() {
                if let Control::Picture(pic) = c {
                    out.push((pi, ci, pic.image_attr.bin_data_id));
                }
            }
        }
        out
    };
    let shared = places(&core)[0].2;
    for p in &mut core.document_mut().sections[0].paragraphs {
        for c in &mut p.controls {
            if let Control::Picture(pic) = c {
                pic.image_attr.bin_data_id = shared;
            }
        }
    }
    // 원본 문서처럼 함께 쓰는 이미지 하나만 든 파일에서 시작한다.
    let mut core = reopened(&core).into_iter().next().unwrap().1;
    assert_eq!(core.document().bin_data_content.len(), 1);

    let tiny = [LOGO, b"shrunk"].concat();
    for (pi, ci, _) in places(&core) {
        core.replace_picture_image_native(0, pi, &[], ci, &tiny, 8, 8, "png")
            .unwrap();
    }
    for (name, doc) in reopened(&core) {
        assert_eq!(doc.document().bin_data_content.len(), 1, "{name}");
        assert_eq!(
            doc.document().bin_data_content[0].data.load(),
            tiny,
            "{name}"
        );
        let ids: std::collections::BTreeSet<_> = places(&doc).iter().map(|p| p.2).collect();
        assert_eq!((places(&doc).len(), ids.len()), (3, 1), "{name}");
    }
    // 한 그림만 다시 바꾸면 나머지는 그대로다.
    let (pi, ci, _) = places(&core)[1];
    core.replace_picture_image_native(0, pi, &[], ci, LOGO, 16, 16, "png")
        .unwrap();
    for (name, doc) in reopened(&core) {
        let image = |(_, _, id): (usize, usize, u16)| {
            doc.document().bin_data_content[usize::from(id) - 1]
                .data
                .load()
        };
        let images: Vec<_> = places(&doc).into_iter().map(image).collect();
        assert_eq!(
            images,
            [tiny.clone(), LOGO.to_vec(), tiny.clone()],
            "{name}"
        );
    }
}
