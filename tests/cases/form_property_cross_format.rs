//! 양식 개체 속성의 HWP·HWPX 교차 저장, BorderType 테두리, 콤보 상자 목록 스크립트 쓰기.
//!
//! 한컴 12.30 Mac에서 이름을 바꾼 HWPX를 HWP로 다시 저장해 확인한 번호:
//! BackStyle TRANSPARENT 0·OPAQUE 1, TabKeyBehavior NEXT_OBJECT 0·INSERT_TAB 1,
//! ScrollBars NONE 0·VERTICAL 1·HORIZONTAL 2·BOTH 3, AlignText LEFT 0·CENTER 1·RIGHT 2.
use rhwp::document_core::DocumentCore;
use rhwp::model::control::{Control, FormObject};
use rhwp::renderer::form_appearance::{form_drawing, FormPrimitive};
use rhwp::renderer::render_tree::{FormObjectNode, RenderNode, RenderNodeType};
use serde_json::Value;

const HWPX: &[u8] = include_bytes!("../../samples/hwpx/form-01.hwpx");
const HWP: &[u8] = include_bytes!("../../samples/form-01.hwp");

fn form(core: &mut DocumentCore, para: usize, control: usize) -> &mut FormObject {
    match &mut core.document_mut().sections[0].paragraphs[para].controls[control] {
        Control::Form(form) => form,
        _ => panic!("form-01의 양식 개체"),
    }
}

fn prop(core: &DocumentCore, para: usize, control: usize, key: &str) -> Option<String> {
    match &core.document().sections[0].paragraphs[para].controls[control] {
        Control::Form(form) => form.properties.get(key).cloned(),
        _ => panic!("form-01의 양식 개체"),
    }
}

#[test]
fn enum_form_properties_cross_formats_with_hancom_numbers() {
    let mut core = DocumentCore::from_bytes(HWPX).unwrap();
    let edit = form(&mut core, 8, 0);
    for (key, value) in [
        ("TabKeyBehavior", "INSERT_TAB"),
        ("ScrollBars", "HORIZONTAL"),
        ("AlignText", "CENTER"),
    ] {
        edit.properties.insert(key.into(), value.into());
    }
    form(&mut core, 2, 0)
        .properties
        .insert("BackStyle".into(), "TRANSPARENT".into());

    // HWPX 이름은 한컴 번호로 HWP에 쓴다. 예전에는 숫자로 읽지 못해 기본값으로 바뀌었다.
    let hwp = DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
    assert_eq!(prop(&hwp, 8, 0, "TabKeyBehavior").as_deref(), Some("1"));
    assert_eq!(prop(&hwp, 8, 0, "ScrollBars").as_deref(), Some("2"));
    assert_eq!(prop(&hwp, 8, 0, "AlignText").as_deref(), Some("1"));
    assert_eq!(prop(&hwp, 2, 0, "BackStyle").as_deref(), Some("0"));

    // HWP 번호는 OWPML 이름으로 HWPX에 쓴다. 예전에는 backStyle="0"처럼 스키마 밖 값을 썼다.
    let saved = hwp.export_hwpx_native().unwrap();
    let hwpx = DocumentCore::from_bytes(&saved).unwrap();
    assert_eq!(
        prop(&hwpx, 8, 0, "TabKeyBehavior").as_deref(),
        Some("INSERT_TAB")
    );
    assert_eq!(
        prop(&hwpx, 8, 0, "ScrollBars").as_deref(),
        Some("HORIZONTAL")
    );
    assert_eq!(prop(&hwpx, 8, 0, "AlignText").as_deref(), Some("CENTER"));
    assert_eq!(
        prop(&hwpx, 2, 0, "BackStyle").as_deref(),
        Some("TRANSPARENT")
    );

    // 원래 HWP 번호 문서도 그대로 HWPX 이름이 된다.
    let original = DocumentCore::from_bytes(HWP).unwrap();
    let hwpx = DocumentCore::from_bytes(&original.export_hwpx_native().unwrap()).unwrap();
    assert_eq!(prop(&hwpx, 2, 0, "BackStyle").as_deref(), Some("OPAQUE"));
    assert_eq!(
        prop(&hwpx, 8, 0, "TabKeyBehavior").as_deref(),
        Some("NEXT_OBJECT")
    );
}

fn push_button(node: &RenderNode) -> Option<(&FormObjectNode, &RenderNode)> {
    if let RenderNodeType::FormObject(form) = &node.node_type {
        if form.name == "PushButton" {
            return Some((form, node));
        }
    }
    node.children.iter().find_map(push_button)
}

/// 테두리 겹의 (위·왼쪽, 오른쪽·아래) 색. 배경 사각형은 빼고 네 변씩 묶는다.
fn rings(border_type: &str) -> Vec<(String, String)> {
    rings_on(border_type, 0xf0f0f0)
}

/// `back_color`는 0x00BBGGRR다.
fn rings_on(border_type: &str, back_color: u32) -> Vec<(String, String)> {
    let mut core = DocumentCore::from_bytes(HWPX).unwrap();
    let button = form(&mut core, 0, 2);
    button.back_color = back_color;
    button
        .properties
        .insert("BorderType".into(), border_type.into());
    let core = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    let tree = core.build_page_render_tree(0).unwrap();
    let (form, node) = push_button(&tree.root).expect("명령 단추 렌더 노드");
    let colors: Vec<String> = form_drawing(form, node.bbox)
        .primitives
        .into_iter()
        .skip(1)
        .map(|primitive| match primitive {
            FormPrimitive::Rect { color, .. } => color,
            other => panic!("명령 단추 테두리는 사각형만 쓴다: {other:?}"),
        })
        .collect();
    colors
        .chunks(4)
        .map(|ring| {
            assert_eq!(ring[0], ring[1], "위·왼쪽 변 색");
            assert_eq!(ring[2], ring[3], "오른쪽·아래 변 색");
            (ring[0].clone(), ring[2].clone())
        })
        .collect()
}

#[test]
fn push_button_draws_hancom_border_types() {
    let ring = |a: &str, b: &str| (a.to_string(), b.to_string());
    // 한컴 12.30 Mac PDF의 BorderType 0~6 모양: 없음, 평면, 볼록, 새김, 솟음, 들어감, (그리지 않음).
    assert!(rings("0").is_empty());
    assert_eq!(rings("1"), [ring("#404040", "#404040")]);
    assert_eq!(
        rings("2"),
        [ring("#f6f6f6", "#404040"), ring("#404040", "#f6f6f6")]
    );
    assert_eq!(
        rings("3"),
        [ring("#9f9f9f", "#fafafa"), ring("#fafafa", "#9f9f9f")]
    );
    assert_eq!(
        rings("4"),
        [ring("#fafafa", "#404040"), ring("#f6f6f6", "#9f9f9f")]
    );
    assert_eq!(
        rings("5"),
        [ring("#9f9f9f", "#fafafa"), ring("#404040", "#f6f6f6")]
    );
    assert!(rings("6").is_empty());
}

#[test]
fn push_button_edges_follow_the_background_color_like_hancom() {
    // 한컴 12.30 Mac이 인쇄한 PDF의 색: 배경(0xRRGGBB)마다 바깥 밝은 겹, 안쪽 밝은 겹, 안쪽 어두운 겹.
    for (back, light, inner, shade) in [
        (0x000000, "#bfbfbf", "#7f7f7f", "#000000"),
        (0x606060, "#d6d6d6", "#afafaf", "#3f3f3f"),
        (0xf0f0f0, "#fafafa", "#f6f6f6", "#9f9f9f"),
        (0xffffff, "#ffffff", "#ffffff", "#aaaaaa"),
        (0xff0000, "#ffbfbf", "#ff7f7f", "#aa0000"),
        (0x8080ff, "#dfdfff", "#bfbfff", "#0000ff"),
        (0x804020, "#edc9b7", "#db9471", "#552915"),
        (0x204080, "#b7caed", "#7196db", "#152b55"),
        (0xc0a060, "#eee6d6", "#decdae", "#886b36"),
        (0xece9d8, "#faf9f5", "#f5f3eb", "#b9ae71"),
        (0xa01080, "#f7b1e9", "#ef66d4", "#680a55"),
    ] {
        let bgr = (back & 0xff) << 16 | (back & 0xff00) | back >> 16;
        assert_eq!(
            rings_on("4", bgr),
            [
                (light.to_string(), "#404040".to_string()),
                (inner.to_string(), shade.to_string())
            ],
            "{back:06x}"
        );
    }
}

#[test]
fn long_push_button_caption_starts_at_the_left_edge_like_hancom() {
    let label_x = |caption: &str| {
        let mut core = DocumentCore::from_bytes(HWPX).unwrap();
        form(&mut core, 0, 2).caption = caption.into();
        let tree = core.build_page_render_tree(0).unwrap();
        let (form, node) = push_button(&tree.root).expect("명령 단추 렌더 노드");
        let label = form_drawing(form, node.bbox).label.expect("캡션");
        (label.x - node.bbox.x, node.bbox.width)
    };
    // 짧은 캡션은 가운데, 단추보다 긴 캡션은 한컴 12.30 PDF(`f/wrap-h.pdf`)처럼 앞부분부터 보인다.
    let (short, width) = label_x("명령");
    assert!(short > width / 4.0, "가운데 맞춤: {short}");
    let (long, _) = label_x("가나다라마바사아자차카타파하 가나다라마바사아자");
    assert!((0.0..=4.0).contains(&long), "앞부분부터: {long}");
}

fn items(core: &DocumentCore, para: usize) -> Vec<String> {
    let info: Value =
        serde_json::from_str(&core.get_form_object_info_native(0, para, 0).unwrap()).unwrap();
    let items: Vec<String> = serde_json::from_value(info["items"].clone()).unwrap();
    // 이름으로 읽는 목록(속성 창)도 같은 스크립트를 본다.
    let name = info["name"].as_str().unwrap();
    let by_name: Vec<String> = serde_json::from_str(&core.combo_box_items_native(name)).unwrap();
    assert_eq!(by_name, items);
    items
}

#[test]
fn combo_box_items_are_written_to_the_document_script() {
    let wanted = vec![
        "가".to_string(),
        "따옴표 \" 와 \\ 역빗금".to_string(),
        "다".to_string(),
    ];
    let json = serde_json::to_string(&wanted).unwrap();
    for bytes in [HWP, HWPX] {
        let mut core = DocumentCore::from_bytes(bytes).unwrap();
        assert_eq!(items(&core, 4), ["봄", "여름", "가을", "겨울"]);
        core.set_combo_box_items_native("ComboBox", &json).unwrap();
        assert_eq!(items(&core, 4), wanted);
        for saved in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let reopened = DocumentCore::from_bytes(&saved).unwrap();
            assert_eq!(items(&reopened, 4), wanted);
        }
    }

    // 스크립트에 없던 이름은 머리말 변수 선언과 끝 블록을 더한다. 기존 목록은 그대로다.
    let mut core = DocumentCore::from_bytes(HWP).unwrap();
    core.set_combo_box_items_native("새콤보", r#"["하나","둘"]"#)
        .unwrap();
    form(&mut core, 4, 0).name = "새콤보".into();
    let reopened = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    assert_eq!(items(&reopened, 4), ["하나", "둘"]);
    form(&mut core, 4, 0).name = "ComboBox".into();
    assert_eq!(items(&core, 4), ["봄", "여름", "가을", "겨울"]);

    // 빈 목록은 그 이름의 InsertString 줄을 지운다.
    core.set_combo_box_items_native("ComboBox", "[]").unwrap();
    assert!(items(&core, 4).is_empty());

    // 스크립트 이름이 될 수 없는 이름, 예약어·머리말 전역, 줄 바꿈이 든 항목은 거절한다.
    for name in ["콤보 상자", "if", "Document", "번호²"] {
        assert!(
            core.set_combo_box_items_native(name, r#"["가"]"#).is_err(),
            "{name}"
        );
    }
    let tab = core
        .set_combo_box_items_native("ComboBox", r#"["가\t나"]"#)
        .unwrap_err()
        .to_string();
    assert!(tab.contains("제어 문자"), "{tab}");
}

fn utf16(bytes: &[u8]) -> String {
    let units: Vec<u16> = bytes
        .chunks_exact(2)
        .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
        .collect();
    String::from_utf16(&units).unwrap()
}

/// HWPX 문서의 스크립트 파트(UTF-16).
fn script_part(core: &DocumentCore, part: &str) -> String {
    core.document()
        .hwpx_aux_entries
        .iter()
        .find(|(path, _)| path == part)
        .map(|(_, bytes)| utf16(bytes))
        .unwrap()
}

/// 본문 스크립트 파트를 바꾼다. 읽는 쪽(DefaultJScript)도 같은 글을 보게 HWPX로 저장해 다시 연다.
fn with_source(source: &str) -> DocumentCore {
    let mut core = DocumentCore::from_bytes(HWPX).unwrap();
    for (path, bytes) in &mut core.document_mut().hwpx_aux_entries {
        if path == "Scripts/sourceScripts" {
            *bytes = source.encode_utf16().flat_map(u16::to_le_bytes).collect();
        }
    }
    DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap()
}

#[test]
fn combo_box_script_lines_follow_hancom_and_keep_hand_written_scripts() {
    // 이스케이프는 JScript 규칙대로 읽는다.
    let core = with_source(
        "{\r\nComboBox.ResetContent();\r\nComboBox.InsertString(\"\\u00e9\\x41\", 0);\r\n}\r\n",
    );
    assert_eq!(items(&core, 4), ["éA"]);

    // 직접 짠 목록 줄(작은따옴표, 반복문, 한 줄에 여러 문장)은 지우지 않고 거절한다.
    for script in [
        "ComboBox.InsertString('봄', 0);\r\n",
        "for (i = 0; i < 3; i++) ComboBox.InsertString(list[i], i);\r\n",
        "ComboBox.InsertString(\"봄\",0); Other();\r\n",
    ] {
        let mut core = with_source(script);
        let error = core
            .set_combo_box_items_native("ComboBox", r#"["가"]"#)
            .unwrap_err()
            .to_string();
        assert!(error.contains("직접 짠 스크립트"), "{script}: {error}");
        assert_eq!(script_part(&core, "Scripts/sourceScripts"), script);
    }

    // \n과 \r\n이 섞인 스크립트도 목록 줄만 바꾼다.
    let mut core = with_source("var a = 1;\nComboBox.InsertString(\"봄\",0);\r\nOther();\n");
    core.set_combo_box_items_native("ComboBox", r#"["가","나"]"#)
        .unwrap();
    let source = script_part(&core, "Scripts/sourceScripts");
    assert!(source.starts_with("var a = 1;\n"), "{source:?}");
    assert!(source.ends_with("Other();\n"), "{source:?}");
    assert_eq!(items(&core, 4), ["가", "나"]);
}

#[test]
fn renaming_a_combo_box_list_clears_the_old_block() {
    let mut core = DocumentCore::from_bytes(HWPX).unwrap();
    let before = script_part(&core, "Scripts/sourceScripts");
    core.set_combo_box_items_native("새콤보", r#"["하나"]"#)
        .unwrap();
    assert_ne!(script_part(&core, "Scripts/sourceScripts"), before);
    // 옛 이름의 목록을 비우면 더했던 블록·변수 선언까지 사라져 처음 스크립트로 돌아간다.
    core.set_combo_box_items_native("새콤보", "[]").unwrap();
    assert_eq!(
        script_part(&core, "Scripts/sourceScripts").trim_end(),
        before.trim_end()
    );
    let header = script_part(&core, "Scripts/headerScripts");
    assert!(!header.contains("새콤보"), "{header}");
}

#[test]
fn writing_a_combo_box_list_marks_the_hwp_header_as_scripted() {
    // 한컴은 스크립트를 담은 HWP의 파일 머리 속성 bit 3을 켠다(form-01.hwp는 0x9).
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let blank = DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
    assert_eq!(blank.document().header.flags & 0x08, 0);
    core.set_combo_box_items_native("ComboBox", r#"["가"]"#)
        .unwrap();
    let reopened = DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
    assert_eq!(reopened.document().header.flags & 0x08, 0x08);
    assert_eq!(
        serde_json::from_str::<Vec<String>>(&reopened.combo_box_items_native("ComboBox")).unwrap(),
        ["가"]
    );
}

#[test]
fn non_hancom_script_parts_refuse_combo_box_lists() {
    // 다른 도구가 만든 `Scripts/headerScripts.js`만 있는 HWPX는 저장할 파트가 맞지 않아 거절한다.
    let mut core = DocumentCore::from_bytes(HWPX).unwrap();
    core.document_mut()
        .hwpx_aux_entries
        .retain(|(path, _)| path != "Scripts/sourceScripts");
    let error = core
        .set_combo_box_items_native("ComboBox", r#"["가"]"#)
        .unwrap_err()
        .to_string();
    assert!(error.contains("한컴 형식이 아닌"), "{error}");
}

#[test]
fn new_combo_box_keeps_auto_size_through_hwpx() {
    let mut core = DocumentCore::from_bytes(HWPX).unwrap();
    form(&mut core, 4, 0).properties.remove("AutoSize");
    let reopened = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    assert_eq!(prop(&reopened, 4, 0, "AutoSize").as_deref(), Some("1"));
}

#[test]
fn form_char_shape_finds_or_creates_and_survives_both_formats() {
    let mut core = DocumentCore::from_bytes(HWPX).unwrap();
    let before = core.document().doc_info.char_shapes.len();
    let base = r#"{"baseCharShapeId":0}"#;
    // 바탕 모양 그대로면 새로 만들지 않는다.
    let same = core.form_char_shape_native(base).unwrap();
    assert_eq!(core.document().doc_info.char_shapes.len(), before);
    let bold = core
        .form_char_shape_native(r#"{"baseCharShapeId":0,"bold":true,"fontSize":1400}"#)
        .unwrap();
    assert_ne!(bold, same);
    let props: Value =
        serde_json::from_str(&core.char_shape_properties_native(bold).unwrap()).unwrap();
    assert_eq!(props["bold"], true);
    assert_eq!(props["fontSize"], 1400);
    assert!(core.char_shape_properties_native(u32::MAX).is_err());

    form(&mut core, 8, 0)
        .properties
        .insert("CharShapeID".into(), bold.to_string());
    for saved in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&saved).unwrap();
        let id: u32 = prop(&reopened, 8, 0, "CharShapeID")
            .unwrap()
            .parse()
            .unwrap();
        let props: Value =
            serde_json::from_str(&reopened.char_shape_properties_native(id).unwrap()).unwrap();
        assert_eq!(props["bold"], true);
        assert_eq!(props["fontSize"], 1400);
    }
}
