//! 사용자 금칙 문자(한컴 환경 설정 > 일반 > 금칙 처리 설정)의 줄 나눔과 저장 계약.
//! 기준은 한컴 12.30 Mac 저장본(`tests/fixtures/user_forbidden_chars`)이다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::wasm_api::HwpDocument;
use serde_json::Value;

const DIR: &str = "tests/fixtures/user_forbidden_chars";
/// 한컴 기본 줄 뒤 금칙 목록에 `1`을 더해 글자 코드 차례로 늘어놓은 것(한컴 저장본의 값).
const LINE_END_1: &str = "$(1<[\\{¢£¤¥§৲৳฿‘“₠₡₢₣₤₥₦₧₨₩₪₫€〈《「『【〔〖〘〚＄（＜［＼｛￠￡￥￦";
/// 한컴 저장본의 줄 첫 글자 자리(구역·단 정의 조판 부호 16칸 포함).
const HANCOM_DEFAULT_ROWS: [u32; 6] = [0, 71, 126, 181, 236, 291];
const HANCOM_LINE_END_1_ROWS: [u32; 6] = [0, 71, 125, 179, 233, 287];

fn open(name: &str) -> HwpDocument {
    HwpDocument::from_bytes(&std::fs::read(format!("{DIR}/{name}")).unwrap()).unwrap()
}

fn forbidden(doc: &HwpDocument) -> Value {
    serde_json::from_str(&doc.get_forbidden_chars()).unwrap()
}

fn rows(doc: &HwpDocument) -> Vec<u32> {
    doc.document().sections[0].paragraphs[0]
        .line_segs
        .iter()
        .map(|seg| seg.text_start)
        .collect()
}

fn reopen(doc: &HwpDocument, hwpx: bool) -> HwpDocument {
    let bytes = if hwpx {
        doc.export_hwpx_native().unwrap()
    } else {
        doc.export_hwp_native().unwrap()
    };
    HwpDocument::from_bytes(&bytes).unwrap()
}

#[test]
fn hancom_saved_lists_load_from_hwp_and_hwpx() {
    for name in ["line_end_1.hwp", "line_end_1.hwpx"] {
        let doc = open(name);
        let lists = forbidden(&doc);
        assert_eq!(lists["lineStart"], "", "{name}");
        assert_eq!(lists["lineEnd"], LINE_END_1, "{name}");
    }
    let lists = forbidden(&open("default.hwp"));
    assert_eq!(lists["lineStart"], "");
    assert_eq!(lists["lineEnd"], "");
    assert!(lists["defaultLineEnd"]
        .as_str()
        .unwrap()
        .starts_with("(<[\\{"));
}

#[test]
fn line_end_list_moves_the_forbidden_char_to_the_next_line_like_hancom() {
    let mut doc = open("default.hwp");
    assert_eq!(rows(&doc), HANCOM_DEFAULT_ROWS);
    let default_end = forbidden(&doc)["defaultLineEnd"]
        .as_str()
        .unwrap()
        .to_owned();
    // 창에 적은 차례·겹친 글자·공백은 한컴 저장 꼴로 맞춘다.
    assert!(doc.set_forbidden_chars("", &format!("{default_end} 1 1")));
    assert_eq!(forbidden(&doc)["lineEnd"], LINE_END_1);
    assert_eq!(rows(&doc), HANCOM_LINE_END_1_ROWS);
    assert!(
        !doc.set_forbidden_chars("", LINE_END_1),
        "같은 값은 바꾸지 않는다"
    );

    for hwpx in [false, true] {
        let saved = reopen(&doc, hwpx);
        assert_eq!(forbidden(&saved)["lineEnd"], LINE_END_1, "hwpx={hwpx}");
        if !hwpx {
            // HWP는 줄 나눔(LINE_SEG)을 그대로 싣는다.
            assert_eq!(rows(&saved), HANCOM_LINE_END_1_ROWS);
        }
    }
    // HWP 출처를 HWPX로 쓰면 한컴과 같은 요소를 쓴다.
    let hwpx = doc.export_hwpx_native().unwrap();
    let header = header_xml(&hwpx);
    let hancom = header_xml(&std::fs::read(format!("{DIR}/line_end_1.hwpx")).unwrap());
    assert_eq!(word_list(&header), word_list(&hancom));

    // 기본 값으로 돌리면 한컴 기본 줄 나눔으로 돌아가고 기본 레코드(0 넷)를 쓴다.
    assert!(doc.set_forbidden_chars("", &default_end));
    assert_eq!(forbidden(&doc)["lineEnd"], "");
    assert_eq!(rows(&doc), HANCOM_DEFAULT_ROWS);
    assert!(!header_xml(&doc.export_hwpx_native().unwrap()).contains("forbiddenWordList"));
}

#[test]
fn hwpx_source_keeps_the_list_through_hwp_and_after_a_change() {
    let mut doc = open("line_end_1.hwpx");
    let via_hwp = reopen(&reopen(&doc, false), true);
    assert_eq!(forbidden(&via_hwp)["lineEnd"], LINE_END_1);
    // 줄 앞 금칙에서 `%`를 빼면 HWPX 머리 꼬리의 목록도 바뀐다.
    let start = forbidden(&doc)["defaultLineStart"]
        .as_str()
        .unwrap()
        .replace('%', "");
    assert!(doc.set_forbidden_chars(&start, LINE_END_1));
    let saved = reopen(&doc, true);
    let lists = forbidden(&saved);
    assert!(!lists["lineStart"].as_str().unwrap().contains('%'));
    assert!(lists["lineStart"].as_str().unwrap().contains(')'));
    assert_eq!(lists["lineEnd"], LINE_END_1);
    let header = header_xml(&doc.export_hwpx_native().unwrap());
    assert_eq!(header.matches("<hh:forbiddenWordList").count(), 1);
}

fn header_xml(hwpx: &[u8]) -> String {
    use std::io::Read;
    let mut zip = zip::ZipArchive::new(std::io::Cursor::new(hwpx)).unwrap();
    let mut xml = String::new();
    zip.by_name("Contents/header.xml")
        .unwrap()
        .read_to_string(&mut xml)
        .unwrap();
    xml
}

fn word_list(header: &str) -> &str {
    let start = header.find("<hh:forbiddenWordList").unwrap();
    let end = header.find("</hh:forbiddenWordList>").unwrap();
    &header[start..end]
}

/// 글상자·중첩 표도 본문처럼 설정을 바꾸자마자 다시 나눈다. 글을 더 치지 않고 저장한다.
#[test]
fn forbidden_line_end_reflows_text_box_and_nested_cell_before_saving() {
    use rhwp::model::control::Control;
    use serde_json::json;
    for nested in [false, true] {
        let mut doc = HwpDocument::create_empty();
        doc.create_blank_document_native().unwrap();
        let host = if nested {
            doc.create_table(0, 0, 0, 1, 1).unwrap()
        } else {
            doc.create_shape_control(r#"{"sectionIdx":0,"paraIdx":0,"charOffset":0,"shapeType":"textbox","width":19000,"height":30000,"textWrap":"InFrontOfText"}"#).unwrap()
        };
        let host: Value = serde_json::from_str(&host).unwrap();
        let ci = host["controlIdx"].as_u64().unwrap() as usize;
        let mut path = json!([{"controlIndex":ci,"cellIndex":0,"cellParaIndex":0}]);
        if nested {
            let table = doc
                .create_table_in_cell_by_path(
                    0,
                    0,
                    &path.to_string(),
                    0,
                    r#"{"rowCount":2,"colCount":1,"treatAsChar":true}"#,
                )
                .unwrap();
            path = serde_json::from_str::<Value>(&table).unwrap()["cellPath"].take();
            path[1]["cellIndex"] = json!(1);
        }
        let text = "가1".repeat(120);
        doc.insert_text_in_cell_by_path_api(0, 0, &path.to_string(), 0, &text)
            .unwrap();
        let starts = |doc: &HwpDocument| {
            let para = match &doc.document().sections[0].paragraphs[0].controls[ci] {
                Control::Table(outer) => {
                    let Control::Table(inner) = &outer.cells[0].paragraphs[0].controls[0] else {
                        panic!("중첩 표")
                    };
                    &inner.cells[1].paragraphs[0]
                }
                Control::Shape(shape) => {
                    &shape
                        .drawing()
                        .unwrap()
                        .text_box
                        .as_ref()
                        .unwrap()
                        .paragraphs[0]
                }
                _ => panic!("글상자 또는 표"),
            };
            assert_eq!(para.text, text);
            para.line_segs
                .iter()
                .skip(1)
                .map(|s| s.text_start)
                .collect::<Vec<_>>()
        };
        let mut inputs = vec![reopen(&doc, false), reopen(&doc, true)];
        if nested {
            // HWP에서 첫 칸에 문단 레코드가 없어도 다음 칸의 글을 다시 나눈다.
            let mut model = doc.document().clone();
            let Control::Table(outer) = &mut model.sections[0].paragraphs[0].controls[ci] else {
                unreachable!()
            };
            let Control::Table(inner) = &mut outer.cells[0].paragraphs[0].controls[0] else {
                unreachable!()
            };
            inner.cells[0].paragraphs.clear();
            let mut missing = HwpDocument::create_empty();
            missing.set_document(model);
            inputs.push(missing);
        }
        inputs.push(doc);
        for mut doc in inputs {
            let original = starts(&doc);
            assert!(original.iter().any(|i| i % 2 == 0), "{original:?}");
            assert!(doc.set_forbidden_chars("", LINE_END_1));
            let changed = starts(&doc);
            assert!(
                !changed.is_empty() && changed.iter().all(|i| i % 2 == 1),
                "nested={nested} {changed:?}"
            );
            for hwpx in [false, true] {
                let saved = reopen(&doc, hwpx);
                assert_eq!(starts(&saved), changed, "nested={nested} hwpx={hwpx}");
            }
            assert!(doc.set_forbidden_chars("", ""));
            assert_eq!(starts(&doc), original);
        }
    }
}

#[test]
fn table_caption_text_box_resolves_its_own_line_width() {
    use rhwp::model::control::Control;
    use serde_json::json;
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let table: Value = serde_json::from_str(&doc.create_table(0, 0, 0, 1, 1).unwrap()).unwrap();
    let ci = table["controlIdx"].as_u64().unwrap() as usize;
    doc.set_table_properties_native(0, 0, ci, r#"{"hasCaption":true}"#)
        .unwrap();
    let mut path = vec![json!({"controlIndex":ci,"cellIndex":65534,"cellParaIndex":0})];
    let shape: Value = serde_json::from_str(
        &doc.create_shape_control(
            &json!({
                "sectionIdx":0, "paraIdx":0, "charOffset":0, "cellPath":path,
                "shapeType":"textbox", "width":19000, "height":30000, "treatAsChar":true
            })
            .to_string(),
        )
        .unwrap(),
    )
    .unwrap();
    let index = shape["controlIdx"].as_u64().unwrap() as usize;
    path.push(json!({"controlIndex":index,"cellIndex":0,"cellParaIndex":0}));
    doc.insert_text_in_cell_by_path_api(0, 0, &json!(path).to_string(), 0, &"가1".repeat(120))
        .unwrap();
    let second = |doc: &HwpDocument| {
        let Control::Table(table) = &doc.document().sections[0].paragraphs[0].controls[ci] else {
            panic!("표")
        };
        let Control::Shape(shape) = &table.caption.as_ref().unwrap().paragraphs[0].controls[index]
        else {
            panic!("캡션의 글상자")
        };
        shape
            .drawing()
            .unwrap()
            .text_box
            .as_ref()
            .unwrap()
            .paragraphs[0]
            .line_segs[1]
            .text_start
    };
    let before = second(&doc);
    assert_eq!(before % 2, 0);
    assert!(doc.set_forbidden_chars("", LINE_END_1));
    assert_eq!(second(&doc), before - 1);
}
