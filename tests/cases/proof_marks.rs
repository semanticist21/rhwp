//! 한컴 교정 부호 넣기(`insert_proof_mark_native`)와 범위 목록(`control_codes_native`의 `proof`).
//!
//! 종류·명령·순번은 한글 12.30 Mac의 도구 > 교정 부호 > 교정 부호 넣기가 저장한 HWPX에서 옮겼다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::hyperlink::HyperlinkTarget;
use rhwp::document_core::queries::BookmarkPlace;
use rhwp::document_core::DocumentCore;
use rhwp::wasm_api::HwpDocument;

const LINES: [&str; 4] = [
    "첫 줄 가나다라",
    "둘째 줄 마바사",
    "셋째 줄 아자차",
    "넷째 줄",
];

fn document() -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    for (i, text) in LINES.iter().enumerate() {
        if i > 0 {
            let end = LINES[i - 1].chars().count();
            doc.split_paragraph_native(0, i - 1, end, None).unwrap();
        }
        doc.insert_text_native(0, i, 0, text).unwrap();
    }
    doc
}

fn at(para: usize) -> BookmarkPlace {
    BookmarkPlace {
        section: 0,
        para,
        cell_path: Vec::new(),
        header_footer: None,
    }
}

/// 교정 부호마다 (문단, 시작, 끝 문단, 끝, 종류, 명령, 순번).
type Mark = (usize, usize, usize, usize, String, String, u32);

fn marks(core: &DocumentCore) -> Vec<Mark> {
    core.control_codes_native(&["교정 부호".to_string()])
        .into_iter()
        .map(|code| {
            let proof = code.proof.expect("교정 부호 범위");
            (
                code.para,
                code.offset,
                proof.end_para,
                proof.end,
                proof.mark,
                proof.command,
                proof.order,
            )
        })
        .collect()
}

fn texts(core: &DocumentCore) -> Vec<String> {
    core.document().sections[0]
        .paragraphs
        .iter()
        .map(|p| p.text.clone())
        .collect()
}

#[test]
fn proof_marks_keep_their_ranges_in_both_formats() {
    let mut doc = document();
    // (문단, 시작, 끝 문단, 끝, 종류, 명령, 순번). 한글 12.30은 범위 부호에만 1부터 순번을 매긴다.
    let cases = [
        (0, 2, 0, 2, "SIGN", "$RevisionSign;1;", 0),
        (0, 4, 0, 6, "DELETE", "$RevisionDelete;", 1),
        // 한컴처럼 여러 문단에 걸친 부호는 시작과 끝이 다른 문단에 놓인다.
        (1, 5, 2, 2, "LINELINK", "$RevisionLineLink;", 2),
        // 자리 바꿈표는 안쪽 나눔표가 바꿀 자리를, 그 명령 끝이 짝의 순번을 가리킨다.
        (3, 0, 3, 4, "TRANSFER", "$RevisionTransfer", 3),
        (3, 2, 3, 2, "SPLIT", "$RevisionSplit;65536;3;", 0),
    ];
    for (para, start, end_para, end, mark, command, order) in cases {
        let inserted = doc.insert_proof_mark_native(&at(para), start, end_para, end, mark, command);
        assert_eq!(inserted.unwrap(), Some(order));
    }
    let expected: Vec<_> = cases
        .iter()
        .map(|&(a, b, c, d, mark, command, order)| {
            (a, b, c, d, mark.to_string(), command.to_string(), order)
        })
        .collect();
    assert_eq!(marks(&doc), expected);
    assert_eq!(texts(&doc), LINES);
    let hwp = DocumentCore::from_bytes(&doc.export_hwp_native().unwrap()).unwrap();
    assert_eq!(marks(&hwp), expected, "HWP");
    let hwpx = DocumentCore::from_bytes(&hwp.export_hwpx_native().unwrap()).unwrap();
    assert_eq!(marks(&hwpx), expected, "HWP를 거친 HWPX");
    assert_eq!(texts(&hwpx), LINES);
    let mut direct = DocumentCore::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
    assert_eq!(marks(&direct), expected, "HWPX");
    // 조판 부호 지우기는 글을 남긴다.
    let all = ["교정 부호".to_string()];
    assert_eq!(direct.erase_control_codes_native(&all, None).unwrap(), 5);
    assert!(marks(&direct).is_empty());
    assert_eq!(texts(&direct), LINES);
}

#[test]
fn two_proof_marks_may_cover_the_same_text() {
    // 한글 12.30은 이미 부호를 넣은 글에 다른 부호를 겹쳐 넣는다.
    let mut doc = document();
    for (mark, command) in [
        ("THINKING", "$RevisionThinking;"),
        ("CLIPPING", "$RevisionClipping;"),
    ] {
        assert!(doc
            .insert_proof_mark_native(&at(0), 4, 0, 6, mark, command)
            .unwrap()
            .is_some());
    }
    let ranges = |core: &DocumentCore| {
        let mut out: Vec<_> = marks(core).into_iter().map(|m| (m.4, m.1, m.3)).collect();
        out.sort();
        out
    };
    let expected = vec![
        ("CLIPPING".to_string(), 4, 6),
        ("THINKING".to_string(), 4, 6),
    ];
    assert_eq!(ranges(&doc), expected);
    let hwp = DocumentCore::from_bytes(&doc.export_hwp_native().unwrap()).unwrap();
    assert_eq!(ranges(&hwp), expected, "HWP");
    let hwpx = DocumentCore::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
    assert_eq!(ranges(&hwpx), expected, "HWPX");
}

#[test]
fn hancom_hwp_marks_keep_their_kind_in_hwpx() {
    // 한글 12.30이 HWP로 저장한 교정 부호 문서. CTRL_HEADER는 모두 `%unk`이고 명령이 종류를 든다.
    let core =
        DocumentCore::from_bytes(include_bytes!("../fixtures/proof_marks_hancom.hwp")).unwrap();
    let found = marks(&core);
    let order = |mark: &str| found.iter().find(|m| m.4 == mark).map(|m| m.6);
    assert_eq!(found.len(), 20);
    assert_eq!(order("SIMPLECHANGE"), Some(1));
    assert_eq!(order("TRANSFER"), Some(9));
    assert_eq!(order("HYPERLINK"), Some(12));
    assert_eq!(order("LINELINK"), Some(14));
    assert!(found.iter().any(|m| m.5 == "$RevisionSplit;65536;9;"));
    let hwpx = DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
    assert_eq!(marks(&hwpx), found);
}

#[test]
fn a_memo_mark_stays_a_memo_and_a_proof_mark() {
    let mut doc = document();
    let reply: serde_json::Value =
        serde_json::from_str(&doc.insert_memo_at(0, 0, 4, 6, "글쓴이", "고칠 말").unwrap())
            .unwrap();
    doc.mark_memo_as_proof(reply["id"].as_u64().unwrap() as u32)
        .unwrap();
    let kinds = |core: &DocumentCore| {
        let memos: serde_json::Value = serde_json::from_str(&core.get_memo_list_json()).unwrap();
        let codes = core.control_codes_native(&["교정 부호:메모 고침표".to_string()]);
        (memos.to_string().contains("고칠 말"), codes.len())
    };
    assert_eq!(kinds(&doc), (true, 1));
    // 한글 12.30처럼 CTRL_HEADER는 메모의 `%unk`, 본문 시작·끝 표시는 `%%mr`·`%mr`이다.
    let stream = rhwp::serializer::body_text::serialize_section(&doc.document().sections[0]);
    assert!(stream
        .windows(8)
        .any(|w| w == [3, 0, b'r', b'm', b'%', b'%', 0, 0]));
    assert!(stream
        .windows(10)
        .any(|w| w == [4, 0, b'r', b'm', b'%', 0, 5, 0xff, 0xff, 0]));
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(kinds(&reopened), (true, 1));
        // 다른 형식으로 다시 저장해도 메모 글이 남는다.
        let again = reopened.export_hwpx_native().unwrap();
        assert_eq!(kinds(&DocumentCore::from_bytes(&again).unwrap()), (true, 1));
    }
}

#[test]
fn unknown_or_misplaced_proof_marks_are_refused() {
    let mut doc = document();
    assert!(doc
        .insert_proof_mark_native(&at(0), 0, 0, 2, "NOTHING", "$RevisionNothing;")
        .is_err());
    assert!(doc
        .insert_proof_mark_native(&at(0), 0, 0, 2, "SIGN", "$RevisionSign;1;")
        .is_err());
    assert!(doc
        .insert_proof_mark_native(&at(0), 2, 0, 2, "DELETE", "$RevisionDelete;")
        .is_err());
    assert!(marks(&doc).is_empty());
}

#[test]
fn field_ends_carry_the_order_in_hwp() {
    // 한글 12.30은 HWP에서 시작과 끝의 순번이 다르면 부호의 선을 그리지 않는다.
    let mut doc = document();
    let mut insert = |para: usize, end_para: usize, mark: &str, command: &str| {
        doc.insert_proof_mark_native(&at(para), 2, end_para, 4, mark, command)
            .unwrap()
            .unwrap()
    };
    assert_eq!(insert(0, 0, "CLIPPING", "$RevisionClipping;"), 1);
    assert_eq!(insert(1, 2, "LINELINK", "$RevisionLineLink;"), 2);
    let stream = rhwp::serializer::body_text::serialize_section(&doc.document().sections[0]);
    for order in [1u8, 2] {
        // 종류 끝 바이트는 비고(0x0025) 여섯째 칸이 순번이다.
        assert!(stream.windows(13).any(|w| {
            w[0..2] == [4, 0]
                && w[4..6] == [0x25, 0]
                && w[6..10] == [0; 4]
                && w[10..13] == [order, 0, 0]
        }));
    }
}

#[test]
fn a_link_becomes_a_proof_link_with_its_note() {
    let mut doc = document();
    let target = HyperlinkTarget::body(0, 0);
    let id = doc
        .insert_hyperlink_native(&target, 4, 6, "https://example.com/a|b")
        .unwrap();
    assert_eq!(
        doc.mark_hyperlink_as_proof_native(&target, id, "참고: 쪽;줄")
            .unwrap(),
        1
    );
    assert!(doc.hyperlinks_native(&target).unwrap().is_empty());
    for bytes in [
        doc.export_hwp_native().unwrap(),
        doc.export_hwpx_native().unwrap(),
    ] {
        let saved = DocumentCore::from_bytes(&bytes).unwrap();
        let codes = saved.control_codes_native(&["교정 부호:자료 연결".to_string()]);
        let proof = codes[0].proof.as_ref().unwrap();
        assert_eq!(
            proof.command,
            r"https\://example.com/a\|b|참고\: 쪽\;줄;1;0;0;"
        );
        assert_eq!((codes[0].offset, proof.end, proof.order), (4, 6, 1));
        assert_eq!(proof.link.as_ref().unwrap().uri, "https://example.com/a|b");
    }
}

#[test]
fn marks_and_bookmarks_keep_the_header_anchored_in_their_paragraph() {
    // 머리말 컨트롤은 첫 문단에 있다. 그 앞에 컨트롤을 넣어도 쪽은 머리말을 계속 그린다.
    let header = |doc: &HwpDocument| {
        doc.get_page_text_layout_native(0)
            .unwrap()
            .contains("\"text\":\"머리말\"")
    };
    let with_header = || {
        let mut doc = document();
        doc.create_header_footer_native(0, true, 0).unwrap();
        doc.insert_text_in_header_footer_native(0, true, 0, 0, 0, "머리말")
            .unwrap();
        // 머리말 컨트롤이 글 뒤에 놓이도록 한컴 형식으로 다시 연다.
        let doc = HwpDocument::from_bytes(&doc.export_hwpx_native().unwrap()).unwrap();
        assert!(header(&doc));
        doc
    };
    let mut doc = with_header();
    doc.insert_proof_mark_native(&at(0), 0, 0, 1, "DELETE", "$RevisionDelete;")
        .unwrap();
    assert!(header(&doc), "교정 부호");
    let mut doc = with_header();
    doc.add_bookmark_at_native(&at(0), 0, "책갈피").unwrap();
    assert!(header(&doc), "책갈피");
}
