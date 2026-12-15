//! 관계형: 셀 논리 축 범위 지우기는 본문 `deleteRangeLogical`과 같은 경계 규칙으로 범위 안 개체만 지우고 HWP·HWPX 저장 뒤에도 같다.
//! 주석 갱신 2026-12-16T03:10:00+09:00. 새 파일.
//! 입력은 메모리에서 공개 편집 API로 만든 칸 문단이며 독립 Print의 실물 px 좌표나 golden을 고정하지 않는다.
//! 시각 raw 측정은 이 합성 편집 API 검사에 비해당이다.
//!
//! 기준(한/글 규칙): 선택 안의 개체는 지우고 밖의 개체는 남긴다. 문단 논리 끝의 개체는 거기서 끝나는
//! 범위에 들고 거기서 시작하는 범위에는 들지 않는다. 누름틀·숨은 설명은 본문처럼 범위의 끝 문단에서는
//! 남고, 통째로 고른 가운데 문단에서는 그 문단과 함께 지운다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;
use serde_json::Value;

type Step = (usize, usize, usize);

const PNG: &[u8] = include_bytes!("../../assets/logo/logo-16.png");
/// 문단 논리 끝을 뜻하는 글자 자리.
const END: usize = usize::MAX;

#[derive(Clone, Copy, Debug)]
enum Kind {
    Equation,
    Footnote,
    Endnote,
    Table,
    Picture,
    TextBox,
    ClickHere,
    HiddenComment,
}

impl Kind {
    /// 범위의 끝 문단에서도 지우는 개체인가. 누름틀·숨은 설명은 본문처럼 남는다.
    fn erasable(self) -> bool {
        !matches!(self, Kind::ClickHere | Kind::HiddenComment)
    }

    fn token(self) -> &'static str {
        match self {
            Kind::Equation => "[수식]",
            Kind::Footnote => "[각주]",
            Kind::Endnote => "[미주]",
            Kind::Table => "[표~]",
            Kind::Picture => "[그림~]",
            Kind::TextBox => "[도형~]",
            Kind::ClickHere => "[누름틀][/누름틀]",
            Kind::HiddenComment => "[숨은설명]",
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

/// 본문 둘째 문단에 1×1 표를 만들고, `nested`면 그 칸에 글자처럼 취급한 1×1 표를 하나 더 넣는다.
/// 반환: (표가 든 본문 문단, 글을 쓸 칸 경로).
fn cell_document(nested: bool) -> (DocumentCore, usize, Vec<Step>) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "앞").unwrap();
    core.split_paragraph_native(0, 0, 1, None).unwrap();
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

fn insert(
    core: &mut DocumentCore,
    parent: usize,
    path: &[Step],
    para: usize,
    offset: usize,
    kind: Kind,
) {
    let p = at(path, para);
    match kind {
        Kind::Equation => {
            ok(&core
                .insert_equation_by_path_native(0, parent, &p, offset, "x", 1000, 0)
                .unwrap());
        }
        Kind::Footnote => {
            ok(&core
                .insert_footnote_by_path_native(0, parent, &p, offset)
                .unwrap());
        }
        Kind::Endnote => {
            ok(&core
                .insert_endnote_by_path_native(0, parent, &p, offset)
                .unwrap());
        }
        Kind::Table => {
            // 칸 표 만들기는 표를 제 문단에 둔다. 앞뒤 문단을 합쳐 떠 있는 표를 글 사이에 둔다.
            let made = ok(&core
                .create_table_in_cell_by_path_native(0, parent, &p, offset, 1, 1, None, None, false)
                .unwrap());
            let table_para = made["cellParaIdx"].as_u64().unwrap() as usize;
            if table_para > para {
                ok(&core
                    .merge_paragraph_in_cell_by_path(0, parent, &at(path, table_para))
                    .unwrap());
            }
            ok(&core
                .merge_paragraph_in_cell_by_path(0, parent, &at(path, para + 1))
                .unwrap());
        }
        Kind::Picture => {
            ok(&core
                .insert_picture_in_cell_native(
                    0,
                    parent,
                    offset,
                    &p,
                    PNG,
                    1200,
                    1400,
                    16,
                    16,
                    "png",
                    "칸 그림",
                    None,
                    None,
                )
                .unwrap());
        }
        Kind::TextBox => {
            ok(&core
                .create_shape_control_by_path_native(
                    0,
                    parent,
                    &p,
                    offset,
                    (4252, 2126),
                    (0, 0),
                    false,
                    "Square",
                    "textbox",
                    (false, false),
                    &[],
                    None,
                )
                .unwrap());
        }
        Kind::ClickHere => {
            ok(&core
                .insert_click_here_field_at_by_path(
                    0,
                    parent,
                    &p,
                    offset,
                    "안내",
                    "",
                    "칸필드",
                    true,
                )
                .unwrap());
        }
        Kind::HiddenComment => {
            ok(&core
                .insert_hidden_comment_native(0, parent, &p, offset)
                .unwrap());
        }
    }
}

/// 칸 문단을 `texts`대로 만들고 (문단, 글자 자리, 종류)마다 개체를 넣는다.
fn build(
    nested: bool,
    texts: &[&str],
    objects: &[(usize, usize, Kind)],
) -> (DocumentCore, usize, Vec<Step>) {
    let (mut core, parent, path) = cell_document(nested);
    for (index, text) in texts.iter().enumerate() {
        if index > 0 {
            let previous = texts[index - 1].chars().count();
            ok(&core
                .split_paragraph_in_cell_by_path(0, parent, &at(&path, index - 1), previous, None)
                .unwrap());
        }
        if !text.is_empty() {
            ok(&core
                .insert_text_in_cell_by_path(0, parent, &at(&path, index), 0, text)
                .unwrap());
        }
    }
    for &(para, offset, kind) in objects {
        insert(&mut core, parent, &path, para, offset, kind);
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

/// 글자 자리 `text`의 그 자리 개체 앞 논리 자리. [`END`]는 문단 논리 끝이다.
fn logical(para: &Paragraph, text: usize) -> usize {
    let positions = para.control_text_positions();
    para.text.chars().count().min(text)
        + para
            .controls
            .iter()
            .zip(&positions)
            .filter(|&(control, &position)| control.is_logical_inline() && position < text)
            .count()
}

fn token(control: &Control) -> &'static str {
    let floating = |treat_as_char: bool, inline, float| if treat_as_char { inline } else { float };
    match control {
        Control::Table(t) => floating(t.common.treat_as_char, "[표]", "[표~]"),
        Control::Picture(p) => floating(p.common.treat_as_char, "[그림]", "[그림~]"),
        Control::Shape(s) => floating(s.common().treat_as_char, "[도형]", "[도형~]"),
        Control::Equation(e) => floating(e.common.treat_as_char, "[수식]", "[수식~]"),
        Control::Footnote(_) => "[각주]",
        Control::Endnote(_) => "[미주]",
        Control::Field(_) => "[누름틀]",
        Control::HiddenComment(_) => "[숨은설명]",
        _ => "[기타]",
    }
}

/// 칸 문단마다 글 사이에 개체를 놓인 글자 자리와 저장 차례대로 끼워 읽는다. 누름틀 끝은 `[/누름틀]`이다.
fn snapshot(paragraphs: &[Paragraph]) -> Vec<String> {
    paragraphs
        .iter()
        .map(|para| {
            // 누름틀은 짝 끝이 하나씩 있고 다른 문단으로 걸친 끝이 없다.
            assert!(para.orphan_field_ends.is_empty(), "고아 필드 끝");
            for (index, control) in para.controls.iter().enumerate() {
                let ranges = para
                    .field_ranges
                    .iter()
                    .filter(|range| range.control_idx == index)
                    .count();
                assert_eq!(ranges, usize::from(matches!(control, Control::Field(_))));
            }
            let positions = para.control_text_positions();
            let chars: Vec<char> = para.text.chars().collect();
            let mut out = String::new();
            for at in 0..=chars.len() {
                for (control, &position) in para.controls.iter().zip(&positions) {
                    if position == at {
                        out.push_str(token(control));
                    }
                }
                for range in &para.field_ranges {
                    if range.end_char_idx == at {
                        out.push_str("[/누름틀]");
                    }
                }
                out.extend(chars.get(at));
            }
            out
        })
        .collect()
}

/// 지운 직후와 HWP·HWPX로 저장해 다시 연 칸 문단이 `expected`인가.
fn assert_saved(
    core: &DocumentCore,
    parent: usize,
    path: &[Step],
    expected: &[String],
    label: &str,
) {
    assert_eq!(
        snapshot(cell_paragraphs(core, parent, path)),
        expected,
        "{label} 지운 직후"
    );
    for (format, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(
            snapshot(cell_paragraphs(&reopened, parent, path)),
            expected,
            "{label} {format} 다시 열기"
        );
    }
}

/// `(문단, 글자 자리)` 경계 앞 논리 자리부터 끝 경계까지 지우고 결과를 본다.
fn check(
    nested: bool,
    texts: &[&str],
    objects: &[(usize, usize, Kind)],
    (start_para, start_text): (usize, usize),
    (end_para, end_text): (usize, usize),
    expected: &[String],
    label: &str,
) {
    let (mut core, parent, path) = build(nested, texts, objects);
    let (start, end) = {
        let paragraphs = cell_paragraphs(&core, parent, &path);
        (
            logical(&paragraphs[start_para], start_text),
            logical(&paragraphs[end_para], end_text),
        )
    };
    let caret = ok(&core
        .delete_range_in_cell_logical_by_path(0, parent, &path, start_para, start, end_para, end)
        .unwrap());
    assert_eq!(
        (caret["paraIdx"].as_u64(), caret["charOffset"].as_u64()),
        (Some(start_para as u64), Some(start as u64)),
        "{label} 캐럿"
    );
    assert_saved(&core, parent, &path, expected, label);
}

/// 한 종류 개체를 범위 시작·끝·가운데·문단 끝과 여러 문단 범위의 경계에 두고 지운다.
fn matrix(kind: Kind, nested: bool) {
    let t = kind.token();
    let kept_or = |erased: &str, kept: &str| {
        if kind.erasable() {
            erased.to_owned()
        } else {
            kept.to_owned()
        }
    };
    let label = |case: &str| format!("{kind:?} 중첩={nested} {case}");
    // 한 문단 `가나다라마`의 [1, 4): 시작 자리 개체는 범위 안, 끝 자리 개체는 범위 밖이다.
    let one = ["가나다라마"];
    check(
        nested,
        &one,
        &[(0, 1, kind)],
        (0, 1),
        (0, 4),
        &[kept_or("가마", &format!("가{t}마"))],
        &label("범위 시작"),
    );
    check(
        nested,
        &one,
        &[(0, 4, kind)],
        (0, 1),
        (0, 4),
        &[format!("가{t}마")],
        &label("범위 끝"),
    );
    check(
        nested,
        &one,
        &[(0, 2, kind)],
        (0, 1),
        (0, 4),
        &[kept_or("가마", &format!("가{t}마"))],
        &label("범위 가운데"),
    );
    // 논리 끝에서 끝나는 범위는 문단 끝 개체를 담는다.
    check(
        nested,
        &one,
        &[(0, 5, kind)],
        (0, 1),
        (0, END),
        &[kept_or("가", &format!("가{t}"))],
        &label("문단 끝"),
    );
    // 논리 끝에서 시작하는 범위는 그 문단 끝 개체를 담지 않는다.
    check(
        nested,
        &["가나", "다라"],
        &[(0, 2, kind)],
        (0, END),
        (1, 1),
        &[format!("가나{t}라")],
        &label("논리 끝에서 시작"),
    );
    check(
        nested,
        &["가나", "다라"],
        &[(1, 2, kind)],
        (0, 1),
        (1, END),
        &[kept_or("가", &format!("가{t}"))],
        &label("끝 문단 논리 끝까지"),
    );
    check(
        nested,
        &["가나다", "라마"],
        &[(0, 2, kind)],
        (0, 1),
        (1, 1),
        &[kept_or("가마", &format!("가{t}마"))],
        &label("첫 문단 뒷부분"),
    );
    check(
        nested,
        &["가나", "다라마"],
        &[(1, 1, kind)],
        (0, 1),
        (1, 2),
        &[kept_or("가마", &format!("가{t}마"))],
        &label("끝 문단 앞부분"),
    );
    // 통째로 고른 가운데 문단은 누름틀·숨은 설명까지 함께 지운다.
    check(
        nested,
        &["가나", "다", "라마"],
        &[(1, 0, kind)],
        (0, 1),
        (2, 1),
        &["가마".to_owned()],
        &label("가운데 문단"),
    );
}

#[test]
fn equation_in_cell_range() {
    matrix(Kind::Equation, false);
    matrix(Kind::Equation, true);
}

#[test]
fn footnote_in_cell_range() {
    matrix(Kind::Footnote, false);
    matrix(Kind::Footnote, true);
}

#[test]
fn endnote_in_cell_range() {
    matrix(Kind::Endnote, false);
    matrix(Kind::Endnote, true);
}

#[test]
fn floating_table_in_cell_range() {
    matrix(Kind::Table, false);
    matrix(Kind::Table, true);
}

#[test]
fn floating_picture_in_cell_range() {
    matrix(Kind::Picture, false);
    matrix(Kind::Picture, true);
}

#[test]
fn floating_text_box_in_cell_range() {
    matrix(Kind::TextBox, false);
    matrix(Kind::TextBox, true);
}

#[test]
fn click_here_field_in_cell_range() {
    matrix(Kind::ClickHere, false);
    matrix(Kind::ClickHere, true);
}

#[test]
fn hidden_comment_in_cell_range() {
    matrix(Kind::HiddenComment, false);
    matrix(Kind::HiddenComment, true);
}

/// 가운데 문단과 함께 지운 각주 뒤 번호를 한/글처럼 다시 매긴다. 누름틀이 든 가운데 문단도 통째로 지운다.
/// 칸 문단 [떠 있는 `kind`만 든 빈 문단, "다라"].
fn objects_only_first_paragraph(nested: bool, kind: Kind) -> (DocumentCore, usize, Vec<Step>) {
    let (mut core, parent, path) = cell_document(nested);
    ok(&core
        .insert_text_in_cell_by_path(0, parent, &at(&path, 0), 0, "다라")
        .unwrap());
    if matches!(kind, Kind::Table) {
        // 빈 앞 조각 자리를 표 문단으로 바꾸고 글은 다음 문단으로 보낸다.
        ok(&core
            .create_table_in_cell_by_path_native(
                0,
                parent,
                &at(&path, 0),
                0,
                1,
                1,
                None,
                None,
                false,
            )
            .unwrap());
    } else {
        ok(&core
            .split_paragraph_in_cell_by_path(0, parent, &at(&path, 0), 0, None)
            .unwrap());
        insert(&mut core, parent, &path, 0, 0, kind);
    }
    assert_eq!(
        snapshot(cell_paragraphs(&core, parent, &path)),
        [kind.token(), "다라"],
        "{kind:?} 중첩={nested} 준비"
    );
    (core, parent, path)
}

/// 논리 끝이 0인 칸 문단(떠 있는 표·그림만 든 빈 문단)은 0이 문단 처음이기도 해서, 거기서 시작한
/// 범위는 처음을 따라 그 개체를 지운다(앱: 칸 안 표 문단 0 → 다음 문단 1 지우기·오리기).
#[test]
fn range_from_an_objects_only_cell_paragraph_takes_its_object() {
    for nested in [false, true] {
        for kind in [Kind::Table, Kind::Picture] {
            let (mut core, parent, path) = objects_only_first_paragraph(nested, kind);
            ok(&core
                .delete_range_in_cell_logical_by_path(0, parent, &path, 0, 0, 1, 1)
                .unwrap());
            let label = format!("{kind:?} 중첩={nested}");
            assert_saved(&core, parent, &path, &["라".to_owned()], &label);
        }
    }
}

/// 본문 문단에 바로 놓인 (표, 도형, 그림) 수. 칸 안 원본 개체는 세지 않는다.
fn body_objects(core: &DocumentCore) -> (usize, usize, usize) {
    let controls = || {
        core.document().sections[0]
            .paragraphs
            .iter()
            .flat_map(|p| &p.controls)
    };
    (
        controls()
            .filter(|c| matches!(c, Control::Table(_)))
            .count(),
        controls()
            .filter(|c| matches!(c, Control::Shape(_)))
            .count(),
        controls()
            .filter(|c| matches!(c, Control::Picture(_)))
            .count(),
    )
}

/// 복사한 칸 범위를 본문 첫 문단 끝에 붙인 뒤 본문 개체 수가 `want`인가(저장 후 다시 열어도).
fn assert_pasted(core: &mut DocumentCore, want: (usize, usize, usize), label: &str) {
    ok(&core.paste_internal_native(0, 0, 1).unwrap());
    assert_eq!(body_objects(core), want, "{label}");
    for (format, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(body_objects(&reopened), want, "{label} {format} 다시 열기");
    }
}

/// 셀 논리 복사도 지우기와 같은 시작 경계다. 글이 있는 문단의 논리 끝에서 시작하면 그 문단 끝 개체를
/// 담지 않고(오리기가 지우지 않은 개체를 겹쳐 붙이지 않는다), 논리 끝이 0인 표만 든 빈 문단에서는
/// 처음을 따라 표를 담는다. 본문 첫 문단 끝에 붙여 본문에 놓인 개체를 센다.
#[test]
fn cell_copy_takes_objects_by_the_delete_start_boundary() {
    for nested in [false, true] {
        let cases = [
            // "가나다" 끝의 떠 있는 글상자는 [가나다 끝, 라마 의 마 앞] 에 들지 않는다. 표는 칸을 품은 표 하나.
            (
                "글상자 앞 논리 끝에서",
                build(nested, &["가나다", "라마"], &[(0, 3, Kind::TextBox)]),
                (0, 3, 1, 1),
                (1, 0, 0),
            ),
            (
                "표만 든 빈 문단 처음에서",
                objects_only_first_paragraph(nested, Kind::Table),
                (0, 0, 1, 1),
                (2, 0, 0),
            ),
        ];
        for (case, (mut core, parent, path), (sp, so, ep, eo), want) in cases {
            ok(&core
                .copy_selection_in_cell_by_path_logical_native(0, parent, &path, sp, so, ep, eo)
                .unwrap());
            assert_pasted(&mut core, want, &format!("{case} 중첩={nested}"));
        }
    }
}

/// 칸 문단 ["가", 떠 있는 `kind`만 든 빈 문단, "나"].
fn float_between(nested: bool, kind: Kind) -> (DocumentCore, usize, Vec<Step>) {
    let (core, parent, path) = if matches!(kind, Kind::Table) {
        let (mut core, parent, path) = build(nested, &["가", "나"], &[]);
        // 칸 표 만들기는 "나" 앞 빈 조각 자리를 표 문단으로 바꾸고 "나"를 다음 문단으로 보낸다.
        ok(&core
            .create_table_in_cell_by_path_native(
                0,
                parent,
                &at(&path, 1),
                0,
                1,
                1,
                None,
                None,
                false,
            )
            .unwrap());
        (core, parent, path)
    } else {
        build(nested, &["가", "", "나"], &[(1, 0, kind)])
    };
    assert_eq!(
        snapshot(cell_paragraphs(&core, parent, &path)),
        ["가", kind.token(), "나"],
        "{kind:?} 중첩={nested} 준비"
    );
    (core, parent, path)
}

/// 개체만 든 빈 칸 문단 앞의 문단 나누기만 고른 범위는 문단 합치기처럼 개체를 남기고 복사하지 않는다.
/// 그 문단을 통째로 고르면 개체도 지우고 복사한다. 논리 끝이 0인 문단의 0은 개체 앞 경계다.
#[test]
fn a_range_ending_at_an_objects_only_cell_paragraph_leaves_its_object() {
    for nested in [false, true] {
        for kind in [Kind::Table, Kind::Picture, Kind::TextBox] {
            let t = kind.token();
            // 붙인 뒤 본문 개체 수. 칸을 품은 표 하나에 복사한 개체가 더해진다.
            let copied = match kind {
                Kind::Table => (2, 0, 0),
                Kind::TextBox => (1, 1, 0),
                _ => (1, 0, 1),
            };
            let cases = [
                (
                    "가 끝에서 다음 문단 처음까지",
                    (0, 1, 1, 0),
                    vec![format!("가{t}"), "나".to_owned()],
                    (1, 0, 0),
                ),
                (
                    "가 처음에서 다음 문단 처음까지",
                    (0, 0, 1, 0),
                    vec![t.to_owned(), "나".to_owned()],
                    (1, 0, 0),
                ),
                (
                    "가 끝에서 나 처음까지",
                    (0, 1, 2, 0),
                    vec!["가나".to_owned()],
                    copied,
                ),
            ];
            for (case, (sp, so, ep, eo), rows, pasted) in cases {
                let label = format!("{kind:?} 중첩={nested} {case}");
                let (mut core, parent, path) = float_between(nested, kind);
                ok(&core
                    .delete_range_in_cell_logical_by_path(0, parent, &path, sp, so, ep, eo)
                    .unwrap());
                assert_saved(&core, parent, &path, &rows, &label);
                let (mut core, parent, path) = float_between(nested, kind);
                ok(&core
                    .copy_selection_in_cell_by_path_logical_native(0, parent, &path, sp, so, ep, eo)
                    .unwrap());
                assert_pasted(&mut core, pasted, &format!("{label} 복사"));
            }
        }
    }
}

#[test]
fn drained_middle_paragraphs_renumber_notes_and_drop_fields() {
    for nested in [false, true] {
        let (mut core, parent, path) = build(
            nested,
            &["가나", "다", "라마바"],
            &[
                (0, 1, Kind::Footnote),
                (1, 0, Kind::Footnote),
                (1, 1, Kind::ClickHere),
                (2, 1, Kind::Footnote),
                (2, 3, Kind::ClickHere),
            ],
        );
        let numbers = |core: &DocumentCore| {
            cell_paragraphs(core, parent, &path)
                .iter()
                .flat_map(|para| &para.controls)
                .filter_map(|control| match control {
                    Control::Footnote(note) => Some(note.number),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(numbers(&core), [1, 2, 3]);
        // `가[각주]나`의 `나` 앞부터 `라[각주]마바`의 각주 앞까지.
        ok(&core
            .delete_range_in_cell_logical_by_path(0, parent, &path, 0, 2, 2, 1)
            .unwrap());
        let expected = ["가[각주][각주]마바[누름틀][/누름틀]".to_owned()];
        assert_saved(&core, parent, &path, &expected, &format!("중첩={nested}"));
        assert_eq!(numbers(&core), [1, 2]);
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            assert_eq!(numbers(&DocumentCore::from_bytes(&bytes).unwrap()), [1, 2]);
        }
    }
}

/// 빈 선택은 문단 끝 개체를 지우지 않고, 뒤집힌 범위와 논리 길이 밖 자리는 문서를 바꾸지 않고 거절한다.
#[test]
fn empty_inverted_and_out_of_range_selections_keep_the_cell() {
    let (mut core, parent, path) = build(false, &["가나"], &[(0, 2, Kind::TextBox)]);
    let before = core.export_hwp_native().unwrap();
    for logical in 0..=2 {
        ok(&core
            .delete_range_in_cell_logical_by_path(0, parent, &path, 0, logical, 0, logical)
            .unwrap());
    }
    assert!(core
        .delete_range_in_cell_logical_by_path(0, parent, &path, 0, 2, 0, 1)
        .is_err());
    assert!(core
        .delete_range_in_cell_logical_by_path(0, parent, &path, 0, 0, 0, 3)
        .is_err());
    assert!(core
        .delete_range_in_cell_logical_by_path(0, parent, &path, 0, 0, 1, 0)
        .is_err());
    assert_eq!(core.export_hwp_native().unwrap(), before);
    assert_eq!(
        snapshot(cell_paragraphs(&core, parent, &path)),
        ["가나[도형~]"]
    );
}
