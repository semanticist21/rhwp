//! 관계형: 개체가 든 범위를 지워도 범위 뒤 책갈피·숨은 설명은 제자리에 남고, 지운 표·글상자 안의
//! 각주까지 세어 남은 각주 번호를 다시 매긴다. 본문·칸 모두, HWP·HWPX 저장 뒤에도 같다.
//! 주석 갱신 2026-12-16T12:00:00+09:00. 새 파일.
//! 입력은 메모리에서 공개 편집 API로 만든 문단이며 독립 Print의 실물 px 좌표나 golden을 고정하지 않는다.
//! 시각 raw 측정은 이 합성 편집 API 검사에 비해당이다.
//!
//! 기준(한/글 규칙): 선택 밖의 표지는 선택을 지운 뒤에도 같은 글자 앞에 있다. 각주 번호는 문서에 남은
//! 각주 차례대로 1부터 매긴다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::queries::BookmarkPlace;
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use serde_json::Value;

type Step = (usize, usize, usize);

#[derive(Clone, Copy, Debug)]
enum Mark {
    Bookmark,
    HiddenComment,
}

impl Mark {
    fn token(self) -> &'static str {
        match self {
            Mark::Bookmark => "[책갈피]",
            Mark::HiddenComment => "[숨은설명]",
        }
    }
}

fn ok(text: &str) -> Value {
    let value: Value = serde_json::from_str(text).unwrap();
    assert_eq!(value["ok"], true, "{value}");
    value
}

fn at(path: &[Step], para: usize) -> Vec<Step> {
    let mut path = path.to_vec();
    path.last_mut().unwrap().2 = para;
    path
}

/// `앞` 문단 뒤 둘째 본문 문단부터 쓰는 빈 문서. 반환: (문서, 첫 글 문단).
fn body_document() -> (DocumentCore, usize) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "앞").unwrap();
    core.split_paragraph_native(0, 0, 1, None).unwrap();
    (core, 1)
}

/// 본문 둘째 문단에 1×1 표를 만들고, `nested`면 그 칸에 글자처럼 취급한 1×1 표를 하나 더 넣는다.
/// 반환: (표가 든 본문 문단, 글을 쓸 칸 경로).
fn cell_document(nested: bool) -> (DocumentCore, usize, Vec<Step>) {
    let (mut core, _) = body_document();
    let table = ok(&core.create_table_native(0, 1, 0, 1, 1).unwrap());
    let parent = table["paraIdx"].as_u64().unwrap() as usize;
    let mut path = vec![(table["controlIdx"].as_u64().unwrap() as usize, 0, 0)];
    if nested {
        let inner = ok(&core
            .create_table_in_cell_by_path_native(0, parent, &path, 0, 1, 1, None, None, true)
            .unwrap());
        path[0].2 = inner["cellParaIdx"].as_u64().unwrap() as usize;
        path.push((inner["controlIdx"].as_u64().unwrap() as usize, 0, 0));
    }
    (core, parent, path)
}

fn cell_paragraphs<'a>(core: &'a DocumentCore, parent: usize, path: &[Step]) -> &'a [Paragraph] {
    let mut paragraphs = std::slice::from_ref(&core.document().sections[0].paragraphs[parent]);
    let mut index = 0;
    for &(control, cell, para) in path {
        let Control::Table(table) = &paragraphs[index].controls[control] else {
            panic!("공개 삽입으로 만든 표 경로여야 한다");
        };
        paragraphs = &table.cells[cell].paragraphs;
        index = para;
    }
    paragraphs
}

fn token(control: &Control) -> &'static str {
    match control {
        Control::Equation(_) => "[수식]",
        Control::Bookmark(_) => "[책갈피]",
        Control::HiddenComment(_) => "[숨은설명]",
        Control::SectionDef(_) | Control::ColumnDef(_) => "",
        _ => "[기타]",
    }
}

/// 문단마다 글 사이에 개체를 놓인 글자 자리와 저장 차례대로 끼워 읽는다.
fn snapshot(paragraphs: &[Paragraph]) -> Vec<String> {
    paragraphs
        .iter()
        .map(|para| {
            let positions = para.control_text_positions();
            let chars: Vec<char> = para.text.chars().collect();
            let mut out = String::new();
            for at in 0..=chars.len() {
                for (control, &position) in para.controls.iter().zip(&positions) {
                    if position == at {
                        out.push_str(token(control));
                    }
                }
                out.extend(chars.get(at));
            }
            out
        })
        .collect()
}

/// 지운 직후와 HWP·HWPX로 저장해 다시 연 문서에서 `read`가 `expected`인가.
fn assert_saved<T: PartialEq + std::fmt::Debug>(
    core: &DocumentCore,
    read: impl Fn(&DocumentCore) -> T,
    expected: T,
    label: &str,
) {
    assert_eq!(read(core), expected, "{label} 지운 직후");
    for (format, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(read(&reopened), expected, "{label} {format} 다시 열기");
    }
}

fn mark_cell(core: &mut DocumentCore, parent: usize, path: &[Step], offset: usize, mark: Mark) {
    match mark {
        Mark::Bookmark => {
            let place = BookmarkPlace {
                section: 0,
                para: parent,
                cell_path: path.to_vec(),
                header_footer: None,
            };
            ok(&core
                .add_bookmark_at_native(&place, offset, "뒤표지")
                .unwrap());
        }
        Mark::HiddenComment => {
            ok(&core
                .insert_hidden_comment_native(0, parent, path, offset)
                .unwrap());
        }
    }
}

fn mark_body(core: &mut DocumentCore, para: usize, offset: usize, mark: Mark) {
    match mark {
        Mark::Bookmark => {
            ok(&core.add_bookmark_native(0, para, offset, "뒤표지").unwrap());
        }
        Mark::HiddenComment => {
            ok(&core
                .insert_hidden_comment_native(0, para, &[], offset)
                .unwrap());
        }
    }
}

/// 칸 `가나[수식]다라마[표지]바`의 논리 [1, 4)와, 두 문단 `가나다`/`라[수식]마바[표지]사`의
/// 0:1→1:2를 지우면 표지는 범위 뒤 `바`·`사` 앞에 남는다.
#[test]
fn cell_range_with_object_keeps_marks_after_range() {
    for mark in [Mark::Bookmark, Mark::HiddenComment] {
        for nested in [false, true] {
            let t = mark.token();
            let label = format!("{mark:?} 중첩={nested}");
            let (mut core, parent, path) = cell_document(nested);
            let p0 = at(&path, 0);
            ok(&core
                .insert_text_in_cell_by_path(0, parent, &p0, 0, "가나다라마바")
                .unwrap());
            ok(&core
                .insert_equation_by_path_native(0, parent, &p0, 2, "x", 1000, 0)
                .unwrap());
            mark_cell(&mut core, parent, &p0, 5, mark);
            assert_eq!(
                snapshot(cell_paragraphs(&core, parent, &path)),
                [format!("가나[수식]다라마{t}바")]
            );
            ok(&core
                .delete_range_in_cell_logical_by_path(0, parent, &path, 0, 1, 0, 4)
                .unwrap());
            assert_saved(
                &core,
                |core| snapshot(cell_paragraphs(core, parent, &path)),
                vec![format!("가라마{t}바")],
                &format!("{label} 한 문단"),
            );

            let (mut core, parent, path) = cell_document(nested);
            ok(&core
                .insert_text_in_cell_by_path(0, parent, &at(&path, 0), 0, "가나다")
                .unwrap());
            ok(&core
                .split_paragraph_in_cell_by_path(0, parent, &at(&path, 0), 3, None)
                .unwrap());
            let p1 = at(&path, 1);
            ok(&core
                .insert_text_in_cell_by_path(0, parent, &p1, 0, "라마바사")
                .unwrap());
            ok(&core
                .insert_equation_by_path_native(0, parent, &p1, 1, "x", 1000, 0)
                .unwrap());
            mark_cell(&mut core, parent, &p1, 3, mark);
            ok(&core
                .delete_range_in_cell_logical_by_path(0, parent, &path, 0, 1, 1, 2)
                .unwrap());
            assert_saved(
                &core,
                |core| snapshot(cell_paragraphs(core, parent, &path)),
                vec![format!("가마바{t}사")],
                &format!("{label} 끝 문단"),
            );
        }
    }
}

/// 본문 `deleteRangeLogical`도 같은 칸 규칙을 따른다.
#[test]
fn body_range_with_object_keeps_marks_after_range() {
    let body = |core: &DocumentCore, from: usize, count: usize| {
        snapshot(&core.document().sections[0].paragraphs[from..from + count])
    };
    for mark in [Mark::Bookmark, Mark::HiddenComment] {
        let t = mark.token();
        let (mut core, p) = body_document();
        core.insert_text_native(0, p, 0, "가나다라마바").unwrap();
        ok(&core.insert_equation_native(0, p, 2, "x", 1000, 0).unwrap());
        mark_body(&mut core, p, 5, mark);
        assert_eq!(body(&core, p, 1), [format!("가나[수식]다라마{t}바")]);
        ok(&core.delete_range_logical_native(0, p, 1, p, 4).unwrap());
        assert_saved(
            &core,
            |core| body(core, p, 1),
            vec![format!("가라마{t}바")],
            &format!("{mark:?} 본문 한 문단"),
        );

        let (mut core, p) = body_document();
        core.insert_text_native(0, p, 0, "가나다").unwrap();
        core.split_paragraph_native(0, p, 3, None).unwrap();
        core.insert_text_native(0, p + 1, 0, "라마바사").unwrap();
        ok(&core
            .insert_equation_native(0, p + 1, 1, "x", 1000, 0)
            .unwrap());
        mark_body(&mut core, p + 1, 3, mark);
        ok(&core.delete_range_logical_native(0, p, 1, p + 1, 2).unwrap());
        assert_saved(
            &core,
            |core| body(core, p, 1),
            vec![format!("가마바{t}사")],
            &format!("{mark:?} 본문 끝 문단"),
        );
    }
}

/// 문단들 안(표 칸·글상자 안까지) 각주 번호를 차례대로 모은다.
fn footnote_numbers(paragraphs: &[Paragraph], out: &mut Vec<u16>) {
    for control in paragraphs.iter().flat_map(|para| &para.controls) {
        match control {
            Control::Footnote(note) => out.push(note.number),
            Control::Table(table) => {
                for cell in &table.cells {
                    footnote_numbers(&cell.paragraphs, out);
                }
            }
            Control::Shape(shape) => {
                if let Some(text_box) = shape.drawing().and_then(|d| d.text_box.as_ref()) {
                    footnote_numbers(&text_box.paragraphs, out);
                }
            }
            _ => {}
        }
    }
}

fn numbers(core: &DocumentCore) -> Vec<u16> {
    let mut out = Vec::new();
    footnote_numbers(&core.document().sections[0].paragraphs, &mut out);
    out
}

/// 칸 `가`/[글자처럼 표(안에 각주)]/``/`나다[각주]`와 본문 뒤 각주: 표를 지우면 남은 각주가 1, 2다.
#[test]
fn deleting_a_cell_table_holding_a_footnote_renumbers_notes() {
    for (sp, so, ep, eo) in [(1, 0, 1, 1), (0, 1, 2, 0), (0, 1, 3, 0)] {
        let (mut core, parent, path) = cell_document(false);
        let p = |para: usize| at(&path, para);
        ok(&core
            .insert_text_in_cell_by_path(0, parent, &p(0), 0, "가")
            .unwrap());
        ok(&core
            .split_paragraph_in_cell_by_path(0, parent, &p(0), 1, None)
            .unwrap());
        ok(&core
            .split_paragraph_in_cell_by_path(0, parent, &p(1), 0, None)
            .unwrap());
        ok(&core
            .insert_text_in_cell_by_path(0, parent, &p(2), 0, "나다")
            .unwrap());
        ok(&core
            .insert_footnote_by_path_native(0, parent, &p(2), 2)
            .unwrap());
        let inner = ok(&core
            .create_table_in_cell_by_path_native(0, parent, &p(1), 0, 1, 1, None, None, true)
            .unwrap());
        let inner_path = vec![
            (
                path[0].0,
                0,
                inner["cellParaIdx"].as_u64().unwrap() as usize,
            ),
            (inner["controlIdx"].as_u64().unwrap() as usize, 0, 0),
        ];
        ok(&core
            .insert_text_in_cell_by_path(0, parent, &inner_path, 0, "안")
            .unwrap());
        ok(&core
            .insert_footnote_by_path_native(0, parent, &inner_path, 1)
            .unwrap());
        core.insert_text_native(0, parent + 1, 0, "뒤").unwrap();
        ok(&core.insert_footnote_native(0, parent + 1, 1).unwrap());
        assert_eq!(numbers(&core), [1, 2, 3]);
        assert_eq!(cell_paragraphs(&core, parent, &path).len(), 4);

        ok(&core
            .delete_range_in_cell_logical_by_path(0, parent, &p(sp), sp, so, ep, eo)
            .unwrap());
        let label = format!("[{sp},{so}]-[{ep},{eo}]");
        assert!(
            !cell_paragraphs(&core, parent, &path)
                .iter()
                .flat_map(|para| &para.controls)
                .any(|control| matches!(control, Control::Table(_))),
            "{label} 표를 지운다"
        );
        assert_saved(&core, numbers, vec![1, 2], &label);
    }
}

/// 본문 `가[글자처럼 글상자(안에 각주)]나`/`뒤[각주]`: 글상자를 지우면 남은 각주가 1이다.
#[test]
fn deleting_a_body_text_box_holding_a_footnote_renumbers_notes() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "가나").unwrap();
    let made = ok(&core
        .create_shape_control_native(
            0,
            0,
            1,
            8000,
            3000,
            0,
            0,
            true,
            "Square",
            "textbox",
            false,
            false,
            &[],
        )
        .unwrap());
    let box_path = [(made["controlIdx"].as_u64().unwrap() as usize, 0, 0)];
    ok(&core
        .insert_text_in_cell_by_path(0, 0, &box_path, 0, "속")
        .unwrap());
    ok(&core
        .insert_footnote_by_path_native(0, 0, &box_path, 1)
        .unwrap());
    core.split_paragraph_native(0, 0, 3, None).unwrap();
    core.insert_text_native(0, 1, 0, "뒤").unwrap();
    ok(&core.insert_footnote_native(0, 1, 1).unwrap());
    assert_eq!(numbers(&core), [1, 2]);

    ok(&core.delete_range_logical_native(0, 0, 1, 0, 2).unwrap());
    let first = &core.document().sections[0].paragraphs[0];
    assert_eq!(first.text, "가나");
    assert!(!first
        .controls
        .iter()
        .any(|control| matches!(control, Control::Shape(_))));
    assert_saved(&core, numbers, vec![1], "본문 글상자");
}
