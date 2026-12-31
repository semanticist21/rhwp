//! 관계형. 보호하거나 보호를 풀어도 같은 글에 걸린 다른 필드의 글자 범위는 그대로다.
//!
//! 종전에는 글자를 지우고 다시 넣어 바꾸었다. 마지막 글자를 바꾸면 거기서 끝나는 링크가 빈 링크가 되었고,
//! 전화번호에 단 메모는 끝 표지와 범위가 어긋나 문서 전체의 `모두 보호`가 실패했다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::hyperlink::HyperlinkTarget;
use rhwp::document_core::queries::BookmarkPlace;
use rhwp::document_core::{DocumentCore, PrivateInfoRange};
use rhwp::model::control::{Control, FieldType};
use rhwp::model::paragraph::Paragraph;

/// 본문 첫 문단의 주소.
const FIRST: BookmarkPlace = BookmarkPlace {
    section: 0,
    para: 0,
    cell_path: Vec::new(),
    header_footer: None,
};

const PASSWORD: &str = "secret1";
/// "연락 "(3) 뒤 전화번호 11글자, " 또는 "(4) 뒤 전화번호 11글자. 둘째 번호에는 UTF-16 두 단위 글자가 있다.
const TEXT: &str = "연락 01012345678 또는 010😀7654321 끝";
const LEN: usize = 11;
const MATCHES: [usize; 2] = [3, 18];

type Path = Vec<(usize, usize, usize)>;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Area {
    Body,
    Cell,
    Note,
    Header,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Memo,
    Link,
    ClickHere,
    Bookmark,
}

fn blank() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core
}

fn number(json: &str, key: &str) -> usize {
    let value: serde_json::Value = serde_json::from_str(json).unwrap();
    value[key].as_u64().unwrap() as usize
}

/// 영역에 `text`를 넣은 문서와 그 문단의 주소.
fn document(area: Area, text: &str) -> (DocumentCore, usize, Path) {
    let mut core = blank();
    match area {
        Area::Body => {
            core.insert_text_native(0, 0, 0, text).unwrap();
            (core, 0, vec![])
        }
        Area::Cell => {
            let table = core.create_table_native(0, 0, 0, 1, 1).unwrap();
            let para = number(&table, "paraIdx");
            let path = vec![(number(&table, "controlIdx"), 0, 0)];
            core.insert_text_in_cell_by_path(0, para, &path, 0, text)
                .unwrap();
            (core, para, path)
        }
        Area::Note => {
            let note = core.insert_footnote_native(0, 0, 0).unwrap();
            let (para, control) = (number(&note, "paraIdx"), number(&note, "controlIdx"));
            core.insert_text_in_footnote_native(0, para, control, 0, 0, text)
                .unwrap();
            (core, para, vec![(control, 0, 0)])
        }
        Area::Header => {
            core.create_header_footer_native(0, true, 0).unwrap();
            core.insert_text_in_header_footer_native(0, true, 0, 0, 0, text)
                .unwrap();
            (core, 0, vec![])
        }
    }
}

fn bookmark(
    core: &mut DocumentCore,
    area: Area,
    para: usize,
    path: &[(usize, usize, usize)],
    from: usize,
    (end_para, to): (usize, usize),
) {
    let steps: Vec<_> = path.iter().map(|&(a, b, c)| [a, b, c]).collect();
    let mut place = serde_json::json!({ "section": 0, "para": para, "cellPath": steps });
    if area == Area::Header {
        place["headerFooter"] = serde_json::json!({ "isHeader": true, "applyTo": 0 });
    }
    let place = serde_json::from_value(place).unwrap();
    let result = core
        .add_block_bookmark_native(&place, from, end_para, to, &format!("표시{from}"))
        .unwrap();
    assert!(result.contains("\"ok\":true"), "{result}");
}

/// `TEXT`의 `spans`마다 `kind` 필드를 건 문서. 누름틀은 그 자리의 글이 값이다.
fn with_fields(area: Area, kind: Kind, spans: &[(usize, usize)]) -> DocumentCore {
    let chars: Vec<char> = TEXT.chars().collect();
    let outside = chars.iter().enumerate().filter(|(at, _)| {
        kind != Kind::ClickHere || !spans.iter().any(|&(from, to)| (from..to).contains(at))
    });
    let text: String = outside.map(|(_, c)| c).collect();
    let (mut core, para, path) = document(area, &text);
    for (index, &(from, to)) in spans.iter().enumerate() {
        match kind {
            Kind::Memo if path.is_empty() => {
                core.insert_memo_at(0, para, from, to, "쓴이", "메모")
                    .unwrap();
            }
            Kind::Memo => {
                core.insert_memo_by_path(0, para, &path, from, to, "쓴이", "메모")
                    .unwrap();
            }
            Kind::Link => {
                let target = HyperlinkTarget {
                    section: 0,
                    para,
                    cell_path: path.clone(),
                };
                core.insert_hyperlink_native(&target, from, to, "https://example.com")
                    .unwrap();
            }
            Kind::ClickHere => {
                let name = format!("틀{index}");
                core.insert_click_here_field_at(0, para, from, "안내", "", &name, true)
                    .unwrap();
                let value: String = chars[from..to].iter().collect();
                core.set_field_value_by_name(&name, &value).unwrap();
                core.clear_active_field();
            }
            Kind::Bookmark => bookmark(&mut core, area, para, &path, from, (para, to)),
        }
    }
    core
}

/// 번호가 든 문단에서 시작 자리마다 보호한다.
fn protect(core: &mut DocumentCore, starts: &[usize]) -> Result<usize, String> {
    let owner = core
        .private_info_paragraphs_native()
        .into_iter()
        .find(|p| p.text.contains("0101"))
        .unwrap();
    let ranges: Vec<PrivateInfoRange> = starts
        .iter()
        .map(|offset| {
            serde_json::from_value(serde_json::json!({
                "section": owner.section, "para": owner.para, "path": owner.path,
                "offset": offset, "length": LEN
            }))
            .unwrap()
        })
        .collect();
    core.protect_private_info_native(&ranges, PASSWORD, '*')
        .map_err(|e| e.to_string())
}

fn paragraphs(core: &DocumentCore, area: Area) -> &[Paragraph] {
    let body = &core.document().sections[0].paragraphs;
    if area == Area::Body {
        return body;
    }
    body.iter()
        .flat_map(|p| &p.controls)
        .find_map(|control| match (area, control) {
            (Area::Cell, Control::Table(table)) => Some(&table.cells[0].paragraphs[..]),
            (Area::Note, Control::Footnote(note)) => Some(&note.paragraphs[..]),
            (Area::Header, Control::Header(header)) => Some(&header.paragraphs[..]),
            _ => None,
        })
        .unwrap()
}

/// 영역의 글과, 보호 필드가 아닌 필드의 종류·글자 범위, 다른 문단에서 열린 필드의 끝 자리.
#[derive(Clone, Debug, PartialEq)]
struct Look {
    text: Vec<String>,
    fields: Vec<(String, usize, usize)>,
    ends: Vec<usize>,
}

fn look(core: &DocumentCore, area: Area) -> Look {
    let paragraphs = paragraphs(core, area);
    let mut fields: Vec<_> = paragraphs
        .iter()
        .flat_map(|p| p.field_ranges.iter().map(move |r| (p, r)))
        .filter_map(|(p, r)| match &p.controls[r.control_idx] {
            Control::Field(f) if f.field_type != FieldType::PrivateInfoSecurity => Some((
                format!("{:?}", f.field_type),
                r.start_char_idx,
                r.end_char_idx,
            )),
            _ => None,
        })
        .collect();
    fields.sort();
    Look {
        text: paragraphs.iter().map(|p| p.text.clone()).collect(),
        fields,
        ends: paragraphs
            .iter()
            .flat_map(|p| p.orphan_field_ends.iter().map(|end| end.char_idx))
            .collect(),
    }
}

fn reopened(core: &DocumentCore) -> [(&'static str, DocumentCore); 2] {
    [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ]
    .map(|(name, bytes)| (name, DocumentCore::from_bytes(&bytes).unwrap()))
}

/// `core`의 `starts`를 보호하고, 되돌리기·다시 실행·보호 풀기·다시 열기 모두 보호하지 않은 문서와 견준다.
fn assert_ranges_kept(mut core: DocumentCore, area: Area, starts: &[usize], case: &str) {
    // 앞선 편집이 글자·개체의 자리 표지를 빠뜨리거나 겹치지 않았다.
    core.check_position_marks_native()
        .unwrap_or_else(|e| panic!("{case}: {e}"));
    let plain = look(&core, area);
    let mut masked = plain.clone();
    let line = masked.text.iter_mut().find(|t| t.contains("0101")).unwrap();
    let inside = |at: usize| starts.iter().any(|&from| (from..from + LEN).contains(&at));
    *line = line
        .chars()
        .enumerate()
        .map(|(at, c)| if inside(at) { '*' } else { c })
        .collect();

    let before = core.save_snapshot_native();
    // 보호는 어긋난 슬롯을 다시 놓으므로, 편집한 문단의 표지가 이미 맞는지는 누름틀을 넣어 본다.
    if area == Area::Body {
        let para = plain.text.iter().position(|t| t.contains("0101")).unwrap();
        core.insert_click_here_field_at(0, para, 0, "안내", "", "검사", true)
            .unwrap_or_else(|e| panic!("{case} 필드 넣기: {e}"));
        core.clear_active_field();
        core.restore_snapshot_native(before).unwrap();
    }
    let count = protect(&mut core, starts).unwrap_or_else(|e| panic!("{case}: {e}"));
    assert_eq!(count, starts.len(), "{case}");
    assert_eq!(look(&core, area), masked, "{case} 보호");
    let after = core.save_snapshot_native();
    core.restore_snapshot_native(before).unwrap();
    assert_eq!(look(&core, area), plain, "{case} 되돌리기");
    core.restore_snapshot_native(after).unwrap();
    assert_eq!(look(&core, area), masked, "{case} 다시 실행");

    for (format, mut opened) in reopened(&core) {
        assert_eq!(look(&opened, area), masked, "{case} {format}");
        opened.unprotect_private_info_native(PASSWORD).unwrap();
        assert_eq!(look(&opened, area), plain, "{case} {format} 풀기");
        // 표지와 범위가 맞아야 다시 보호할 수 있다.
        protect(&mut opened, starts).unwrap_or_else(|e| panic!("{case} {format} 다시: {e}"));
        assert_eq!(look(&opened, area), masked, "{case} {format} 다시 보호");
    }
    core.unprotect_private_info_native(PASSWORD).unwrap();
    assert_eq!(look(&core, area), plain, "{case} 풀기");
    for (format, opened) in reopened(&core) {
        assert_eq!(look(&opened, area), plain, "{case} 풀고 {format}");
    }
}

#[test]
fn fields_beside_or_over_the_protected_text_keep_their_ranges() {
    // 번호 앞뒤로 필드가 더 품는 글자 수. 마지막은 번호 바로 앞에서 끝나는 필드다.
    let shapes: [(&str, fn(usize) -> (usize, usize)); 5] = [
        ("같은 범위", |at| (at, at + LEN)),
        ("끝에서 끝남", |at| (at - 2, at + LEN)),
        ("시작에서 시작", |at| (at, at + LEN + 2)),
        ("감쌈", |at| (at - 1, at + LEN + 1)),
        ("바로 앞에서 끝남", |at| (at - 2, at)),
    ];
    let all = [Kind::Memo, Kind::Link, Kind::ClickHere, Kind::Bookmark];
    let areas: [(Area, &[Kind]); 4] = [
        (Area::Body, &all),
        (Area::Cell, &[Kind::Memo, Kind::Link, Kind::Bookmark]),
        (Area::Note, &[Kind::Bookmark]),
        (Area::Header, &[Kind::Bookmark]),
    ];
    for (area, kinds) in areas {
        for &kind in kinds {
            for (name, shape) in shapes {
                let spans = MATCHES.map(shape);
                for starts in [&MATCHES[..1], &MATCHES[1..], &MATCHES[..]] {
                    let core = with_fields(area, kind, &spans);
                    let case = format!("{area:?} {kind:?} {name} {starts:?}");
                    assert_eq!(look(&core, area).fields.len(), 2, "{case}");
                    assert_ranges_kept(core, area, starts, &case);
                }
            }
        }
    }
}

/// 앞 문단에서 연 필드가 보호한 글의 앞이나 끝에서 닫혀도 닫는 자리는 그대로다.
#[test]
fn a_field_closing_on_a_later_line_keeps_its_end() {
    for (name, end) in [
        ("책갈피 앞", Some(MATCHES[0])),
        ("책갈피 끝", Some(MATCHES[0] + LEN)),
        ("차례", None),
    ] {
        let mut core = blank();
        core.insert_text_native(0, 0, 0, "첫 줄").unwrap();
        core.split_paragraph_native(0, 0, 3, None).unwrap();
        core.insert_text_native(0, 1, 0, "연락 01012345678")
            .unwrap();
        match end {
            Some(end) => bookmark(&mut core, Area::Body, 0, &[], 0, (1, end)),
            None => {
                core.wrap_table_of_contents_native(&FIRST, 1, "{}").unwrap();
            }
        }
        assert_eq!(
            look(&core, Area::Body).ends,
            [end.unwrap_or(MATCHES[0] + LEN)],
            "{name}"
        );
        assert_ranges_kept(core, Area::Body, &MATCHES[..1], name);
    }
}

/// 되살릴 수 없게 가려도 같은 범위의 필드는 그대로이고, 보호한 글을 가리면 암호화한 원문도 남지 않는다.
#[test]
fn irreversible_masking_keeps_the_ranges_of_fields_over_the_same_text() {
    let (from, to) = (MATCHES[1], MATCHES[1] + LEN);
    for kind in [Kind::Link, Kind::Memo, Kind::ClickHere, Kind::Bookmark] {
        for mask in ['#', '🔒'] {
            for protected in [false, true] {
                let case = format!("{kind:?} {mask} 보호={protected}");
                let mut core = with_fields(Area::Body, kind, &[(from, to)]);
                let plain = look(&core, Area::Body);
                if protected {
                    protect(&mut core, &[from]).unwrap();
                }
                let shown = look(&core, Area::Body).text[0].clone();
                let original: String = shown.chars().skip(from).take(LEN).collect();
                let mut masked = plain.clone();
                masked.text[0] = shown.replace(&original, &mask.to_string().repeat(LEN));
                let before = core.save_snapshot_native();
                core.mask_text_at_path(0, 0, &[], None, from, &original, mask)
                    .unwrap_or_else(|e| panic!("{case}: {e}"));
                assert_eq!(look(&core, Area::Body), masked, "{case}");
                assert_eq!(core.private_info_count_native(), 0, "{case}");
                for (format, mut opened) in reopened(&core) {
                    assert_eq!(look(&opened, Area::Body), masked, "{case} {format}");
                    // 표지와 범위가 맞아야 필드를 더 넣을 수 있다.
                    opened
                        .insert_memo_at(0, 0, 0, 1, "쓴이", "다음")
                        .unwrap_or_else(|e| panic!("{case} {format}: {e:?}"));
                }
                core.insert_memo_at(0, 0, 0, 1, "쓴이", "다음")
                    .unwrap_or_else(|e| panic!("{case}: {e:?}"));
                core.restore_snapshot_native(before).unwrap();
                assert_eq!(
                    look(&core, Area::Body).fields,
                    plain.fields,
                    "{case} 되돌리기"
                );
            }
        }
    }
}

/// `lines`를 줄마다 한 문단으로 넣은 본문.
fn body_lines(lines: &[&str]) -> DocumentCore {
    let mut core = blank();
    for (para, line) in lines.iter().enumerate() {
        if para > 0 {
            let end = lines[para - 1].chars().count();
            core.split_paragraph_native(0, para - 1, end, None).unwrap();
        }
        if !line.is_empty() {
            core.insert_text_native(0, para, 0, line).unwrap();
        }
    }
    core
}

/// 첫 문단 처음부터 둘째 문단 `end`까지 거는 필드. 차례는 늘 둘째 문단 끝에서 닫힌다.
fn over_two_lines(core: &mut DocumentCore, kind: &str, end: usize) {
    match kind {
        "차례" => {
            core.wrap_table_of_contents_native(&FIRST, 1, "{}").unwrap();
        }
        "메모" => {
            core.insert_memo_json_native(0, 0, 0, end, r#"{"text":"메모","endParaIndex":1}"#)
                .unwrap();
        }
        _ => bookmark(core, Area::Body, 0, &[], 0, (1, end)),
    }
    assert_eq!(look(core, Area::Body).ends, [end], "{kind}");
}

fn assert_reopens(core: &DocumentCore, area: Area, case: &str) {
    let expected = look(core, area);
    for (format, opened) in reopened(core) {
        assert_eq!(look(&opened, area), expected, "{case} {format}");
    }
}

/// 앞 문단의 필드가 닫힌 바로 뒤에서 다른 필드가 열려도, 다시 열 때 두 필드의 끝이 뒤바뀌지 않는다.
#[test]
fn a_field_opening_where_another_closes_keeps_both_ends_when_reopened() {
    let (from, to) = (MATCHES[0], MATCHES[0] + LEN);
    for outer in ["책갈피", "메모"] {
        for kind in [Kind::Memo, Kind::Link, Kind::Bookmark] {
            let mut core = body_lines(&["첫 줄", "연락 01012345678 끝"]);
            over_two_lines(&mut core, outer, from);
            match kind {
                Kind::Memo => {
                    core.insert_memo_at(0, 1, from, to, "쓴이", "메모").unwrap();
                }
                Kind::Link => {
                    let target = HyperlinkTarget {
                        section: 0,
                        para: 1,
                        cell_path: vec![],
                    };
                    core.insert_hyperlink_native(&target, from, to, "https://example.com")
                        .unwrap();
                }
                _ => bookmark(&mut core, Area::Body, 1, &[], from, (1, to)),
            }
            let case = format!("{outer} 뒤 {kind:?}");
            let shown = look(&core, Area::Body);
            assert_eq!(
                (shown.ends.as_slice(), shown.fields.len()),
                (&[from][..], 1),
                "{case}"
            );
            assert_eq!((shown.fields[0].1, shown.fields[0].2), (from, to), "{case}");
            assert_reopens(&core, Area::Body, &case);
        }
    }
}

/// 자동 번호가 뒤에 있는 문단에서 공백 바로 뒤에 필드가 끝나도, 그 공백을 번호 자리로 읽지 않는다. 번호
/// 자리표도 공백이라 글만 견주면 번호가 앞 공백으로 옮겨도 같으므로 번호 자리도 견준다.
#[test]
fn a_space_before_a_field_end_is_not_the_place_of_a_note_number() {
    let number_at = |core: &DocumentCore| {
        let para = &paragraphs(core, Area::Note)[0];
        let number = |c: &Control| matches!(c, Control::AutoNumber(_));
        para.control_text_positions()[para.controls.iter().position(number).unwrap()]
    };
    // 번호와 떨어진 공백, 번호 바로 앞 공백.
    for (text, span) in [(TEXT, (17, 30)), ("그림 ", (0, 3))] {
        let (mut core, para, path) = document(Area::Note, text);
        assert_eq!(number_at(&core), text.chars().count(), "{text}");
        bookmark(&mut core, Area::Note, para, &path, span.0, (para, span.1));
        assert_eq!(number_at(&core), text.chars().count(), "{text}");
        assert_reopens(&core, Area::Note, text);
        for (format, opened) in reopened(&core) {
            assert_eq!(number_at(&opened), number_at(&core), "{text} {format}");
        }
    }
}

/// 앞 문단에서 연 필드가 닫히는 빈 줄에 친 글은 그 필드 뒤에 놓이고, 그 글을 보호할 수 있다.
#[test]
fn text_typed_on_an_empty_closing_line_can_be_protected() {
    for kind in ["차례", "메모", "책갈피"] {
        let mut core = body_lines(&["첫 줄", ""]);
        over_two_lines(&mut core, kind, 0);
        core.insert_text_native(0, 1, 0, "연락 01012345678")
            .unwrap();
        assert_eq!(look(&core, Area::Body).ends, [0], "{kind}");
        assert_ranges_kept(core, Area::Body, &MATCHES[..1], kind);
    }
}

/// 앞 문단의 필드가 닫히는 빈 줄에서 뒤 문단까지 가는 필드가 열리면, 친 글은 두 필드 사이에 놓인다.
#[test]
fn text_typed_between_a_closing_and_an_opening_field_stays_out_of_both() {
    let opening_at = |core: &DocumentCore| {
        let para = &core.document().sections[0].paragraphs[1];
        let opening = para.controls.iter().enumerate().position(|(ci, control)| {
            matches!(control, Control::Field(_))
                && !para.field_ranges.iter().any(|r| r.control_idx == ci)
        });
        para.control_text_positions()[opening.unwrap()]
    };
    for closing in [None, Some("차례"), Some("메모"), Some("책갈피")] {
        for opening in ["메모", "책갈피"] {
            if closing == Some("책갈피") && opening == "책갈피" {
                continue; // 도우미가 붙이는 책갈피 이름이 겹친다.
            }
            let case = format!("{closing:?} {opening}");
            let mut core = body_lines(&["첫 줄", "", "셋째 줄"]);
            if let Some(kind) = closing {
                over_two_lines(&mut core, kind, 0);
            }
            if opening == "메모" {
                core.insert_memo_json_native(0, 1, 0, 2, r#"{"text":"메모","endParaIndex":2}"#)
                    .unwrap();
            } else {
                bookmark(&mut core, Area::Body, 1, &[], 0, (2, 2));
            }
            core.insert_text_native(0, 1, 0, "연락 01012345678")
                .unwrap();
            assert_eq!(opening_at(&core), MATCHES[0] + LEN, "{case}");
            core.insert_memo_at(0, 1, 0, 1, "쓴이", "다음")
                .unwrap_or_else(|e| panic!("{case}: {e:?}"));
            protect(&mut core, &MATCHES[..1]).unwrap_or_else(|e| panic!("{case}: {e}"));
            assert_eq!(opening_at(&core), MATCHES[0] + LEN, "{case} 보호");
            assert_reopens(&core, Area::Body, &case);
            for (format, opened) in reopened(&core) {
                assert_eq!(opening_at(&opened), MATCHES[0] + LEN, "{case} {format}");
            }
        }
    }
}

/// 입력 경로로 글자를 바꾼다. 이 경로는 한 번에 8자까지 받으므로 나머지는 친 글 가운데에 이어 친다.
fn type_over(core: &mut DocumentCore, para: usize, at: usize, count: usize, text: &str) {
    let chars: Vec<char> = text.chars().collect();
    let (head, tail) = (chars.len() - 9, chars.len() - 2);
    let first: String = chars[..head].iter().chain(&chars[tail..]).collect();
    let rest: String = chars[head..tail].iter().collect();
    core.replace_body_text_local_native(0, para, at, count, &first)
        .unwrap();
    core.insert_text_native(0, para, at + head, &rest).unwrap();
}

#[test]
fn text_replacing_the_whole_last_line_of_a_field_can_be_protected() {
    for kind in ["메모", "책갈피"] {
        for typed in [false, true] {
            let case = format!("{kind} 입력={typed}");
            let mut core = body_lines(&["첫 줄", "둘째 줄"]);
            over_two_lines(&mut core, kind, 4);
            core.save_snapshot_native();
            let text = "연락 01012345678";
            if typed {
                type_over(&mut core, 1, 0, 4, text);
            } else {
                core.replace_text_native(0, 1, 0, 4, text).unwrap();
            }
            assert_eq!(look(&core, Area::Body).ends, [0], "{case}");
            assert_ranges_kept(core, Area::Body, &MATCHES[..1], &case);
        }
    }
}

/// 메모를 단 글을 통째로 바꾸면 메모가 새 글을 품고, 표지도 새 글을 감싸 그 글을 보호할 수 있다.
#[test]
fn text_replacing_the_whole_memo_can_be_protected() {
    let link = |core: &mut DocumentCore, from, to| {
        let target = HyperlinkTarget {
            section: 0,
            para: 0,
            cell_path: vec![],
        };
        core.insert_hyperlink_native(&target, from, to, "https://example.com")
            .unwrap();
    };
    type Around<'a> = &'a dyn Fn(&mut DocumentCore);
    // (이름, 글, 메모 시작, 메모보다 먼저 거는 필드, 바꾼 뒤 그 필드의 범위)
    let cases: [(&str, &str, usize, Around, Option<(usize, usize)>); 7] = [
        ("가운데", "앞 대표 뒤", 2, &|_| {}, None),
        ("끝", "앞 대표", 2, &|_| {}, None),
        ("처음", "대표 뒤", 0, &|_| {}, None),
        ("문단 전체", "대표", 0, &|_| {}, None),
        (
            "뒤 링크",
            "앞 대표 뒤",
            2,
            &|c| link(c, 4, 6),
            Some((13, 15)),
        ),
        (
            "같은 자리에서 연 링크",
            "앞 대표 뒤",
            2,
            &|c| link(c, 2, 6),
            Some((2, 15)),
        ),
        (
            "같은 자리에서 연 책갈피",
            "앞 대표 뒤",
            2,
            &|c| bookmark(c, Area::Body, 0, &[], 2, (0, 6)),
            Some((2, 15)),
        ),
    ];
    for (name, text, at, around, other) in cases {
        for typed in [false, true] {
            let case = format!("{name} 입력={typed}");
            let mut core = body_lines(&[text]);
            around(&mut core);
            core.insert_memo_at(0, 0, at, at + 2, "쓴이", "메모")
                .unwrap();
            core.save_snapshot_native();
            let number = "01012345678";
            if typed {
                type_over(&mut core, 0, at, 2, number);
            } else {
                core.replace_text_native(0, 0, at, 2, number).unwrap();
            }
            let shown = look(&core, Area::Body);
            assert_eq!(shown.text, [text.replace("대표", number)], "{case}");
            let ranges = |memo: bool| {
                (shown.fields.iter())
                    .filter(|f| (f.0 == "Memo") == memo)
                    .map(|f| (f.1, f.2))
                    .collect::<Vec<_>>()
            };
            assert_eq!(ranges(true), [(at, at + LEN)], "{case}");
            assert_eq!(ranges(false), Vec::from_iter(other), "{case}");
            assert_ranges_kept(core, Area::Body, &[at], &case);
        }
    }
}

/// 빈 메모가 있는 문단 끝이나 개체 앞에 친 글도 메모 뒤에 놓이고 보호할 수 있다.
#[test]
fn text_typed_at_a_memo_without_text_can_be_protected() {
    for (name, line, at) in [("빈 문단", "", 0), ("문단 끝", "앞 ", 2)] {
        let mut core = body_lines(&[line]);
        core.insert_memo_at(0, 0, at, at, "쓴이", "메모").unwrap();
        core.save_snapshot_native();
        core.insert_text_native(0, 0, at, "01012345678").unwrap();
        assert_eq!(
            look(&core, Area::Body).fields,
            [("Memo".to_string(), at, at)],
            "{name}"
        );
        assert_ranges_kept(core, Area::Body, &[at], name);
    }
}

/// 문단 끝의 빈 메모 바로 앞에 있는 점 책갈피·새 번호는 메모와 함께 친 글 앞에 남는다.
#[test]
fn a_mark_before_an_empty_memo_stays_before_text_typed_at_the_paragraph_end() {
    for number in [false, true] {
        let case = format!("새 번호={number}");
        let mut core = body_lines(&["앞 "]);
        if number {
            core.insert_new_number_native(0, 0, 2, 7).unwrap();
        } else {
            core.add_bookmark_native(0, 0, 2, "점").unwrap();
        }
        core.insert_memo_at(0, 0, 2, 2, "쓴이", "메모").unwrap();
        core.save_snapshot_native();
        core.insert_text_native(0, 0, 2, "01012345678").unwrap();
        core.check_position_marks_native()
            .unwrap_or_else(|e| panic!("{case}: {e}"));
        let para = &core.document().sections[0].paragraphs[0];
        let mark = |c: &Control| matches!(c, Control::Bookmark(_) | Control::NewNumber(_));
        let mark = para.controls.iter().position(mark).unwrap();
        assert_eq!(para.control_text_positions()[mark], 2, "{case}");
        assert_eq!(
            look(&core, Area::Body).fields,
            [("Memo".to_string(), 2, 2)],
            "{case}"
        );
        // 보호는 어긋난 슬롯을 다시 놓으므로, 표지가 맞는지는 메모를 더 넣어 본다.
        core.insert_memo_at(0, 0, 3, 5, "쓴이", "다음")
            .unwrap_or_else(|e| panic!("{case}: {e:?}"));
        assert_reopens(&core, Area::Body, &case);
    }
}

/// 앞에 글을 넣거나 지우면 제목 차례 표시도 제 글자를 따라가고, 그 문단의 글을 보호할 수 있다.
#[test]
fn title_marks_follow_their_text_so_the_paragraph_can_be_protected() {
    let mut core = body_lines(&["연락 01012345678 끝"]);
    let marks = |core: &DocumentCore| -> Vec<usize> {
        let para = &core.document().sections[0].paragraphs[0];
        para.title_marks.iter().map(|m| m.char_idx).collect()
    };
    assert!(core.insert_title_mark_native(0, 0, 14, false).unwrap());
    core.insert_text_native(0, 0, 0, "새 ").unwrap();
    assert_eq!(marks(&core), [16]);
    core.delete_text_native(0, 0, 0, 2).unwrap();
    assert_eq!(marks(&core), [14]);
    let end = 16;
    core.insert_text_native(0, 0, end, " 꼬리").unwrap();
    assert_eq!(marks(&core), [14]);
    protect(&mut core, &MATCHES[..1]).unwrap();
    for (format, opened) in reopened(&core) {
        assert_eq!(marks(&opened), [14], "{format}");
        assert_eq!(
            look(&opened, Area::Body),
            look(&core, Area::Body),
            "{format}"
        );
    }
}

/// 누름틀이 있는 문단에 친 글은 앞 문단에서 연 필드의 끝을 친 글자 수만큼만 민다.
#[test]
fn typing_beside_a_click_here_field_moves_a_later_field_end_once() {
    let mut core = body_lines(&["첫 줄", "연락 01012345678 끝"]);
    over_two_lines(&mut core, "책갈피", 15);
    core.insert_click_here_field_at(0, 1, 0, "안내", "", "틀", true)
        .unwrap();
    core.clear_active_field();
    let before = look(&core, Area::Body).ends[0];
    core.insert_text_native(0, 1, 2, "처").unwrap();
    assert_eq!(look(&core, Area::Body).ends, [before + 1]);
    core.delete_text_native(0, 1, 2, 1).unwrap();
    assert_eq!(look(&core, Area::Body).ends, [before]);
    protect(&mut core, &MATCHES[..1]).unwrap();
    assert_reopens(&core, Area::Body, "누름틀");
}

/// 슬롯이 필드 범위와 어긋난 문단이 하나 있어도 모두 보호가 멈추지 않는다.
#[test]
fn a_paragraph_with_misplaced_slots_does_not_stop_the_batch() {
    let mut core = with_fields(Area::Body, Kind::Memo, &[(MATCHES[0], MATCHES[0] + LEN)]);
    let plain = look(&core, Area::Body);
    // 메모의 끝 표지가 문단 끝에 놓인 문단.
    let mut document = core.document().clone();
    for offset in &mut document.sections[0].paragraphs[0].char_offsets[MATCHES[0] + LEN..] {
        *offset -= 8;
    }
    core.set_document(document);
    assert_eq!(protect(&mut core, &MATCHES), Ok(2));
    assert_eq!(look(&core, Area::Body).fields, plain.fields);
    assert_reopens(&core, Area::Body, "보호");
    core.unprotect_private_info_native(PASSWORD).unwrap();
    assert_eq!(look(&core, Area::Body), plain);
}

/// 보호한 글을 되살릴 수 없게 가려도 뒤에 있는 검토 기록은 제 글에 남는다.
#[test]
fn irreversible_masking_keeps_a_tracked_change_behind_the_protection() {
    for mask in ['#', '🔒'] {
        let mut core = body_lines(&["01012345678 뒤 지울 글 끝"]);
        protect(&mut core, &[0]).unwrap();
        core.propose_text_change(0, 0, &[], 14, 18, "", "검토자", "2026-12-23T00:00:00Z")
            .unwrap();
        let shown = look(&core, Area::Body).text[0].clone();
        let original: String = shown.chars().take(LEN).collect();
        core.mask_text_at_path(0, 0, &[], None, 0, &original, mask)
            .unwrap();
        let before = core.save_snapshot_native();
        let hidden = mask.to_string().repeat(LEN);
        for (accept, rest) in [(false, " 뒤 지울 글 끝"), (true, " 뒤  끝")] {
            core.restore_snapshot_native(before).unwrap();
            core.decide_text_change(1, accept).unwrap();
            assert_eq!(look(&core, Area::Body).text, [format!("{hidden}{rest}")]);
        }
    }
}
