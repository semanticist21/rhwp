//! 개인 정보 찾기의 깊은 문단 목록(`private_info_paragraphs_deep_native`).
//!
//! 한컴 Windows 도구 > 개인 정보 바꾸기의 모두 바꾸기는 문서 전체를 다룬다. 캐럿을 둘 수 없는 숨은 설명과
//! 바탕쪽(그 안 표 칸 포함)의 글도 문단 주소로 찾아 `mask_text_at_path`로 바꾸고, HWP·HWPX로 저장해
//! 다시 열어도 원래 글이 남지 않는다. 입력은 빈 문서에 만든 합성 문서다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::hyperlink::HyperlinkTarget;
use rhwp::document_core::{MASTER_PAGE_APPLY_BASE, MASTER_PAGE_ROOT_PARA};
use rhwp::model::control::Control;
use rhwp::wasm_api::HwpDocument;

const BODY: &str = "010-1111-0001";
const COMMENT: &str = "010-1111-0002";
const MASTER: &str = "010-1111-0003";
const MASTER_CELL: &str = "010-1111-0004";

/// 본문, 본문의 숨은 설명, 바탕쪽, 바탕쪽 표 칸에 전화번호를 하나씩 둔 문서.
fn document() -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, BODY).unwrap();

    doc.insert_hidden_comment_native(0, 0, &[], 0).unwrap();
    let control = doc.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .position(|c| matches!(c, Control::HiddenComment(_)))
        .unwrap();
    let mut sub = HwpDocument::from(doc.hidden_comment_document(0, 0, &[], control).unwrap());
    sub.insert_text_native(0, 0, 0, COMMENT).unwrap();
    // 숨은 설명 안 글의 앞 세 글자에 링크를 건다.
    sub.insert_hyperlink_native(&HyperlinkTarget::body(0, 0), 0, 3, "tel:01011110002")
        .unwrap();
    doc.set_hidden_comment_from(0, 0, &[], control, sub.document())
        .unwrap();

    // 바탕쪽 첫 문단에 표를 만들고 그 칸과 문단에 글을 넣는다.
    doc.create_master_page_native(0, r#"{"applyTo":0}"#)
        .unwrap();
    let root = [(0, 0, 0)];
    doc.create_table_in_cell_by_path_native(
        0,
        MASTER_PAGE_ROOT_PARA,
        &root,
        0,
        1,
        1,
        None,
        None,
        true,
    )
    .unwrap();
    let table = doc.document().sections[0].section_def.master_pages[0].paragraphs[0]
        .controls
        .iter()
        .position(|c| matches!(c, Control::Table(_)))
        .unwrap();
    let cell = [(0, 0, 0), (table, 0, 0)];
    doc.insert_text_in_cell_by_path(0, MASTER_PAGE_ROOT_PARA, &cell, 0, MASTER_CELL)
        .unwrap();
    doc.insert_text_in_header_footer_native(0, true, MASTER_PAGE_APPLY_BASE, 0, 0, MASTER)
        .unwrap();
    doc
}

fn deep_texts(doc: &HwpDocument) -> Vec<(Option<usize>, String)> {
    doc.private_info_paragraphs_deep_native()
        .into_iter()
        .map(|p| (p.master, p.text))
        .collect()
}

#[test]
fn deep_list_adds_hidden_comments_and_master_pages() {
    let doc = document();
    let shallow: Vec<String> = doc
        .private_info_paragraphs_native()
        .into_iter()
        .map(|p| p.text)
        .collect();
    assert_eq!(shallow, [BODY], "얕은 목록은 그대로 본문만 준다");
    assert_eq!(
        deep_texts(&doc),
        [
            (None, BODY.to_string()),
            (None, COMMENT.to_string()),
            (Some(0), MASTER.to_string()),
            (Some(0), MASTER_CELL.to_string()),
        ]
    );
    let json = serde_json::to_value(doc.private_info_paragraphs_deep_native()).unwrap();
    assert!(
        json[0].get("master").is_none(),
        "본문 문단에는 master가 없다"
    );
    assert_eq!(json[1]["path"][0]["area"], "hiddenComment");
    assert_eq!(
        json[1]["fields"],
        serde_json::json!([[0, 3]]),
        "숨은 설명 안 링크의 범위를 알린다"
    );
    assert!(json[0].get("fields").is_none(), "필드가 없으면 싣지 않는다");
    assert_eq!(json[2]["master"], 0);
    assert_eq!(json[3]["path"][0]["area"], "cell");
}

/// 숨은 설명 안 글도 목록의 주소로 보호하고, 저장해 다시 연 문서에서 암호를 바꾸고 푼다.
#[test]
fn protection_inside_a_hidden_comment_is_counted_and_lifted() {
    let mut doc = document();
    let comment = doc
        .private_info_paragraphs_deep_native()
        .into_iter()
        .find(|p| p.text == COMMENT)
        .unwrap();
    // 앞 세 글자의 링크 뒤부터 보호한다.
    let ranges: Vec<rhwp::document_core::PrivateInfoRange> =
        serde_json::from_value(serde_json::json!([{
            "section": comment.section, "para": comment.para, "path": comment.path,
            "offset": 3, "length": 10,
        }]))
        .unwrap();
    doc.protect_private_info_native(&ranges, "secret1", '*')
        .unwrap();
    let texts = |doc: &HwpDocument| -> Vec<String> {
        deep_texts(doc).into_iter().map(|(_, text)| text).collect()
    };
    for (label, bytes) in [
        ("HWP", doc.export_hwp_native().unwrap()),
        ("HWPX", doc.export_hwpx_native().unwrap()),
    ] {
        let mut back = HwpDocument::from_bytes(&bytes).unwrap();
        assert!(texts(&back).contains(&"010**********".into()), "{label}");
        assert_eq!(back.private_info_count_native(), 1, "{label}");
        back.change_private_info_password_native("secret1", "next123")
            .unwrap();
        assert_eq!(back.unprotect_private_info_native("next123").unwrap(), 1);
        assert_eq!(back.private_info_count_native(), 0, "{label}");
        assert!(texts(&back).contains(&COMMENT.into()), "{label}");
        back.check_position_marks_native().unwrap();
    }
}

#[test]
fn listed_addresses_mask_every_place_and_saved_files_keep_no_original() {
    let mut doc = document();
    for p in doc.private_info_paragraphs_deep_native() {
        let steps: Vec<(usize, usize, usize)> = p
            .path
            .iter()
            .map(|s| (s.control_index, s.cell_index, s.cell_para_index))
            .collect();
        // 바탕쪽 문단은 바탕쪽 번호로, 그 안 개체의 문단은 바탕쪽 뿌리 경로로 짚는다.
        let (para, path, master) = match p.master {
            Some(slot) if steps.is_empty() => (p.para, steps, Some(slot as u8)),
            Some(slot) => {
                let mut path = vec![(slot, 0, p.para)];
                path.extend(steps);
                (MASTER_PAGE_ROOT_PARA, path, None)
            }
            None => (p.para, steps, None),
        };
        doc.mask_text_at_path(p.section, para, &path, master, 0, &p.text, '*')
            .unwrap_or_else(|e| panic!("{:?} {:?}: {e}", p.master, p.path));
    }
    let masked = "*".repeat(BODY.chars().count());
    let expected = [
        (None, masked.clone()),
        (None, masked.clone()),
        (Some(0), masked.clone()),
        (Some(0), masked.clone()),
    ];
    assert_eq!(deep_texts(&doc), expected);
    for (label, bytes) in [
        ("HWP", doc.export_hwp_native().unwrap()),
        ("HWPX", doc.export_hwpx_native().unwrap()),
    ] {
        let reopened = HwpDocument::from_bytes(&bytes).unwrap();
        assert_eq!(deep_texts(&reopened), expected, "{label} 다시 열기");
    }
}
