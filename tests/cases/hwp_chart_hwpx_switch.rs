//! HWP 에서 온 차트를 HWPX 로 저장하면 `<hp:ole>` 하나로 나갔다. 한컴 12.30 은 같은 차트를
//! `<hp:switch>` 안의 `<hp:chart>`(`Chart/chartN.xml`)와 대체 `<hp:ole>` 로 저장한다
//! (`tests/fixtures/hancom_chart_insert/rchart-*.hwpx`). HWPX → HWP → HWPX 로 거친 차트도 같다.
#![cfg(not(target_arch = "wasm32"))]

use std::io::Read;

use rhwp::document_core::hyperlink::{HyperlinkDestination, HyperlinkTarget};
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::shape::{OleShape, ShapeObject};

fn fixture(name: &str) -> Vec<u8> {
    let path = format!(
        "{}/tests/fixtures/hancom_chart_insert/{name}",
        env!("CARGO_MANIFEST_DIR")
    );
    std::fs::read(&path).unwrap_or_else(|e| panic!("{path}: {e}"))
}

fn open(bytes: &[u8]) -> DocumentCore {
    DocumentCore::from_bytes(bytes).expect("문서 열기")
}

fn json(text: &str) -> serde_json::Value {
    serde_json::from_str(text).unwrap_or_else(|e| panic!("JSON {e}: {text}"))
}

fn part(hwpx: &[u8], name: &str) -> Option<String> {
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(hwpx)).unwrap();
    let mut text = String::new();
    zip.by_name(name).ok()?.read_to_string(&mut text).unwrap();
    Some(text)
}

/// 구역 XML 의 `<hp:switch>…</hp:switch>` 에서 개체마다 다른 번호(id)와 저장소 이름을 지운 것.
/// 한컴은 저장소를 `ole1`, 우리는 `image1` 로 부른다. 한컴 12.30 은 `image1.OLE` 를 가리키는
/// 차트도 제 차트로 열고 데이터 편집을 준다(2026-12-24 MacBook).
fn switch_markup(hwpx: &[u8]) -> String {
    let section = part(hwpx, "Contents/section0.xml").expect("구역");
    let start = section.find("<hp:switch>").expect("차트 switch");
    let end = section.find("</hp:switch>").expect("switch 끝");
    let mut markup = section[start..end].to_string();
    for tag in ["<hp:chart id=\"", "<hp:ole id=\"", "binaryItemIDRef=\""] {
        let at = markup
            .find(tag)
            .unwrap_or_else(|| panic!("{tag}: {markup}"))
            + tag.len();
        let len = markup[at..].find('"').unwrap();
        markup.replace_range(at..at + len, "");
    }
    markup
}

/// 차트 하나가 두 표현(Chart 파트와 OLE 저장소)에 같은 값을 지닌다.
fn assert_one_switch_chart(hwpx: &[u8], label: &str) -> serde_json::Value {
    assert!(
        part(hwpx, "Chart/chart1.xml").is_some_and(|xml| xml.contains("chartSpace")),
        "{label}: Chart/chart1.xml"
    );
    let core = open(hwpx);
    let list = json(&core.list_charts_native().unwrap());
    let list = list.as_array().unwrap();
    assert_eq!(list.len(), 1, "{label}");
    assert!(
        list[0]["zipPart"].is_number() && list[0]["nestedCopy"].is_number(),
        "{label}: {}",
        list[0]
    );
    let data = json(&core.get_chart_data_by_index_native(0).unwrap());
    assert_eq!(data["ok"], true, "{label}: {data}");
    data
}

#[test]
fn hancom_hwp_chart_saves_as_hancom_hwpx_switch() {
    // 한컴이 같은 차트를 두 형식으로 저장한 짝: 우리가 HWP 를 HWPX 로 옮긴 차트 표기가 한컴의 HWPX 와 같다.
    for name in ["rchart-body", "rchart-cell", "rchart-fn"] {
        let hwpx = open(&fixture(&format!("{name}.hwp")))
            .export_hwpx_native()
            .expect("HWPX 저장");
        let data = assert_one_switch_chart(&hwpx, name);
        assert_eq!(data["plot"], "bar", "{name}");
        assert_eq!(
            switch_markup(&hwpx),
            switch_markup(&fixture(&format!("{name}.hwpx"))),
            "{name}"
        );
    }
}

#[test]
fn hwpx_chart_survives_hwp_and_back_and_stays_editable() {
    let edits = serde_json::json!({
        "structure": true,
        "labels": ["1분기", "2분기"],
        "series": [{"name": "매출", "values": ["10", "20.5"]}]
    })
    .to_string();
    let assert_edited = |data: &serde_json::Value, label: &str| {
        assert_eq!(
            data["labels"],
            serde_json::json!(["1분기", "2분기"]),
            "{label}"
        );
        assert_eq!(data["series"][0]["name"], "매출", "{label}");
        assert_eq!(
            data["series"][0]["values"],
            serde_json::json!(["10", "20.5"]),
            "{label}"
        );
    };
    for name in ["rchart-body.hwpx", "rchart-line.hwpx", "rchart-pie.hwpx"] {
        let source = fixture(name);
        let plot = json(&open(&source).get_chart_data_by_index_native(0).unwrap())["plot"].clone();
        let as_hwp = open(&source)
            .export_hwp_with_adapter_snapshot()
            .expect("HWP 저장");

        // HWP 로 갔다 온 차트가 원본과 같은 표기로 돌아온다.
        let back = open(&as_hwp).export_hwpx_native().expect("HWPX 저장");
        assert_eq!(assert_one_switch_chart(&back, name)["plot"], plot, "{name}");
        assert_eq!(switch_markup(&back), switch_markup(&source), "{name}");

        // 돌아온 문서에서 고친 데이터가 두 형식 저장본에 모두 남는다.
        let mut core = open(&back);
        let result = json(&core.set_chart_data_by_index_native(0, &edits).unwrap());
        assert_eq!(result["ok"], true, "{name}: {result}");
        assert_edited(
            &assert_one_switch_chart(&core.export_hwpx_native().unwrap(), name),
            name,
        );
        let hwp = open(&core.export_hwp_with_adapter_snapshot().unwrap());
        assert_edited(&json(&hwp.get_chart_data_by_index_native(0).unwrap()), name);

        // HWP 에서 고친 데이터도 HWPX 로 저장하면 Chart 파트에 실린다.
        let mut core = open(&as_hwp);
        let result = json(&core.set_chart_data_by_index_native(0, &edits).unwrap());
        assert_eq!(result["ok"], true, "{name}: {result}");
        let hwpx = core.export_hwpx_native().unwrap();
        assert_edited(&assert_one_switch_chart(&hwpx, name), name);
        assert!(
            part(&hwpx, "Chart/chart1.xml").unwrap().contains("1분기"),
            "{name}: Chart 파트의 고친 값"
        );
    }
}

/// 본문의 차트와 그 자리. 묶음 안의 차트는 묶음의 자리를 준다.
fn chart(core: &DocumentCore) -> (usize, usize, &OleShape) {
    fn find(shape: &ShapeObject) -> Option<&OleShape> {
        match shape {
            ShapeObject::Ole(ole) => Some(ole),
            ShapeObject::Group(group) => group.children.iter().find_map(find),
            _ => None,
        }
    }
    let paragraphs = core.document().sections[0].paragraphs.iter().enumerate();
    paragraphs
        .flat_map(|(para, p)| (p.controls.iter().enumerate()).map(move |(c, at)| (para, c, at)))
        .find_map(|(para, control, at)| match at {
            Control::Shape(shape) => Some((para, control, find(shape)?)),
            _ => None,
        })
        .expect("차트")
}

fn props(core: &DocumentCore) -> serde_json::Value {
    let (para, control, _) = chart(core);
    json(&core.get_shape_properties_native(0, para, control).unwrap())
}

/// 한컴 HWP 차트에 `edit`을 하고 HWP로 저장해 다시 연 문서.
fn edited_hwp(edit: impl FnOnce(&mut DocumentCore, usize, usize)) -> DocumentCore {
    let mut core = open(&fixture("rchart-body.hwp"));
    let (para, control, _) = chart(&core);
    edit(&mut core, para, control);
    open(&core.export_hwp_native().unwrap())
}

fn section(hwpx: &[u8]) -> String {
    part(hwpx, "Contents/section0.xml").expect("구역")
}

#[test]
fn a_turned_or_flipped_chart_keeps_its_transform_in_hwpx() {
    for look in [
        r#"{"rotationAngle":30}"#,
        r#"{"horzFlip":true}"#,
        r#"{"vertFlip":true}"#,
        r#"{"rotationAngle":30,"horzFlip":true}"#,
    ] {
        let hwp = edited_hwp(|core, para, control| {
            core.set_shape_properties_native(0, para, control, look)
                .unwrap();
        });
        let before = props(&hwp);
        for (key, value) in json(look).as_object().unwrap() {
            assert_eq!(&before[key], value, "{look}: HWP {key}");
        }
        let hwpx = hwp.export_hwpx_native().unwrap();
        let after = open(&hwpx);
        for key in ["rotationAngle", "horzFlip", "vertFlip", "width", "height"] {
            assert_eq!(props(&after)[key], before[key], "{look}: {key}");
        }
        assert_eq!(
            json(&after.get_chart_data_by_index_native(0).unwrap())["series"],
            json(&hwp.get_chart_data_by_index_native(0).unwrap())["series"],
            "{look}"
        );
        // 회전을 풀면 다시 한컴의 `<hp:chart>`로 쓴다.
        let mut core = after;
        let (para, control, _) = chart(&core);
        core.set_shape_properties_native(
            0,
            para,
            control,
            r#"{"rotationAngle":0,"horzFlip":false,"vertFlip":false}"#,
        )
        .unwrap();
        assert!(section(&core.export_hwpx_native().unwrap()).contains("<hp:chart "));
    }
}

#[test]
fn a_linked_chart_keeps_its_link_in_hwpx() {
    let uri = "https://example.com/";
    let link = |core: &DocumentCore| {
        let (para, control, _) = chart(core);
        core.object_hyperlink_native(&HyperlinkTarget::body(0, para), control)
            .unwrap()
            .map(|link| link["uri"].clone())
    };
    let hwp = edited_hwp(|core, para, control| {
        core.set_object_hyperlink_native(
            &HyperlinkTarget::body(0, para),
            control,
            Some(&HyperlinkDestination::Uri { uri: uri.into() }),
            "",
        )
        .unwrap();
    });
    assert_eq!(link(&hwp), Some(uri.into()), "HWP");
    let hwpx = open(&hwp.export_hwpx_native().unwrap());
    assert_eq!(link(&hwpx), Some(uri.into()), "HWPX");
    assert!(hwpx.list_charts_native().unwrap().contains("nestedCopy"));
}

#[test]
fn a_chart_in_a_group_stays_in_the_group_in_hwpx() {
    fn grouped(core: &DocumentCore) -> &OleShape {
        (core.document().sections[0].paragraphs.iter())
            .flat_map(|p| &p.controls)
            .find_map(|control| match control {
                Control::Shape(shape) => match shape.as_ref() {
                    ShapeObject::Group(group) => group.children.iter().find_map(|child| {
                        let ShapeObject::Ole(ole) = child else {
                            return None;
                        };
                        Some(ole.as_ref())
                    }),
                    _ => None,
                },
                _ => None,
            })
            .expect("묶음 안 차트")
    }
    let hwp = {
        let mut core = open(&fixture("rchart-body.hwp"));
        let mut made = Vec::new();
        for x in [0, 20000] {
            let shape = core
                .create_shape_control_native(
                    0,
                    0,
                    0,
                    9000,
                    6000,
                    x,
                    0,
                    false,
                    "InFrontOfText",
                    "rectangle",
                    false,
                    false,
                    &[],
                )
                .unwrap();
            made.push(json(&shape)["paraIdx"].as_u64().unwrap() as usize);
        }
        let para = made[0];
        let rectangles: Vec<_> = (core.document().sections[0].paragraphs[para].controls.iter())
            .enumerate()
            .filter(|(_, control)| {
                matches!(control, Control::Shape(shape) if matches!(**shape, ShapeObject::Rectangle(_)))
            })
            .map(|(control, _)| (para, control))
            .collect();
        core.group_shapes_native(0, &rectangles).unwrap();
        // 묶음의 둘째 개체를 차트로 바꾼다.
        let mut ole = chart(&core).2.clone();
        for control in &mut core.document_mut().sections[0].paragraphs[para].controls {
            let Control::Shape(shape) = control else {
                continue;
            };
            let ShapeObject::Group(group) = shape.as_mut() else {
                continue;
            };
            let place = group.children[1].shape_attr();
            let own = &mut ole.drawing.shape_attr;
            (own.offset_x, own.offset_y) = (place.offset_x, place.offset_y);
            own.group_level = place.group_level;
            own.is_two_ctrl_id = false;
            group.children[1] = ShapeObject::Ole(Box::new(ole.clone()));
        }
        core
    };
    let hwpx = open(&hwp.export_hwpx_native().unwrap());
    let place = |ole: &OleShape| {
        let shape = &ole.drawing.shape_attr;
        (shape.group_level, shape.offset_x, shape.offset_y)
    };
    assert_eq!(place(grouped(&hwp)), (1, 20000, 0));
    assert_eq!(place(grouped(&hwpx)), place(grouped(&hwp)));
    let storage = |core: &DocumentCore| {
        let slot = usize::try_from(grouped(core).bin_data_id).unwrap() - 1;
        core.document().bin_data_content[slot].data.load().to_vec()
    };
    assert!(!storage(&hwp).is_empty());
    assert_eq!(storage(&hwpx), storage(&hwp));
    // 묶음 밖의 같은 차트는 한컴의 `<hp:chart>`로 쓴다.
    assert!(chart(&hwpx).2.chart_id_ref.is_some());
}

#[test]
fn a_hancom_hwpx_chart_keeps_what_the_hwp_chart_carried() {
    let look = r#"{"treatAsChar":false,"textWrap":"TopAndBottom","textFlow":"LeftOnly","numberingType":"Table",
        "description":"매출 차트","sizeProtect":true,"allowOverlap":true,"restrictInPage":false,
        "outerMarginLeft":100,"outerMarginTop":200,"outerMarginRight":300,"outerMarginBottom":400,
        "vertOffset":1500,"horzOffset":2500,"lineType":1,"borderColor":255,"borderWidth":100,
        "hasCaption":true,"captionDirection":"Bottom","captionSpacing":850}"#;
    let hwp = edited_hwp(|core, para, control| {
        core.set_shape_properties_native(0, para, control, look)
            .unwrap();
        // 캡션 글을 넣은 뒤 개체를 잠근다.
        let Control::Shape(shape) =
            &mut core.document_mut().sections[0].paragraphs[para].controls[control]
        else {
            panic!("차트");
        };
        let ShapeObject::Ole(ole) = shape.as_mut() else {
            panic!("차트");
        };
        let caption = ole.caption.as_mut().expect("캡션");
        caption.paragraphs[0].insert_text_at(0, "차트 캡션");
        ole.common.locked = true;
        ole.common.attr |= 1 << 30;
    });
    let before = props(&hwp);
    for key in ["description", "numberingType", "textWrap", "borderWidth"] {
        assert_eq!(before[key], json(look)[key], "HWP {key}");
    }
    let hwpx = hwp.export_hwpx_native().unwrap();
    assert_one_switch_chart(&hwpx, "속성이 많은 차트");
    // 한컴 저장본처럼 캡션을 `<hp:chart>`와 대체 `<hp:ole>`에 하나씩 쓴다.
    for half in switch_markup(&hwpx).split("<hp:default>") {
        assert_eq!(half.matches("<hp:caption ").count(), 1, "{half}");
        assert_eq!(half.matches("차트 캡션").count(), 1, "{half}");
    }
    let after = open(&hwpx);
    let keys = json(look)
        .as_object()
        .unwrap()
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    for key in keys.iter().map(String::as_str).chain(["width", "height"]) {
        assert!(!before[key].is_null(), "{key}");
        assert_eq!(props(&after)[key], before[key], "{key}");
    }
    let (was, is) = (chart(&hwp).2, chart(&after).2);
    assert!(was.common.locked && is.common.locked);
    let caption = |ole: &OleShape| ole.caption.as_ref().unwrap().paragraphs[0].text.clone();
    assert_eq!(caption(is), caption(was));
}
