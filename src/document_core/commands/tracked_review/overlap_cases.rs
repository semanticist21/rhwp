//! 필드·문단 끝에 겹친 변경을 결정하는 시험. 저장 순서의 칸(글자, 필드 표지, 문단 끝)마다 덮은 변경을 따로 셈해 둔 답과
//! 견준다. 결정할 때마다 열린 문서와 HWP·HWPX로 저장해 다시 연 문서의 글, 글자 모양, 필드를 모두 본다.
use super::*;
use crate::document_core::hyperlink::HyperlinkTarget;
use crate::document_core::queries::BookmarkPlace;
use crate::serializer::body_text::{control_stream_slots, field_stream_ends};
use std::collections::{BTreeMap, BTreeSet};

const WHEN: &str = "2026-12-28T01:00:00Z";

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cell {
    Letter(char),
    Begin(usize),
    End(usize),
    Paragraph,
}

/// 변경 하나가 덮은 칸 `[from, to)`.
#[derive(Clone, Copy, Debug)]
struct Change {
    kind: u8,
    from: usize,
    to: usize,
}

#[derive(Clone, Debug)]
struct Case {
    cells: Vec<Cell>,
    fields: Vec<FieldType>,
    /// 삽입이 겹치면 짧은 것이, 범위가 같으면 뒤에 적은 것이 안쪽이다.
    changes: Vec<Change>,
}

/// 남은 칸 하나와 그것을 덮은 결정 전 변경. 넣은 글은 가장 안쪽 삽입의 것이다.
#[derive(Clone)]
struct Left {
    cell: Cell,
    size: i32,
    insert: Option<usize>,
    deletes: BTreeSet<usize>,
}

type State = Vec<Left>;

impl Case {
    /// `[ ]`·`{ }`는 갑·을의 삽입, `( )`·`\ /`는 병·정의 삭제, `< >`는 필드, `¶`는 문단 끝이다.
    fn read(text: &str, field: FieldType) -> Self {
        let mut case = Self {
            cells: Vec::new(),
            fields: Vec::new(),
            changes: Vec::new(),
        };
        let (mut open, mut fields) = (Vec::new(), Vec::new());
        for c in text.chars() {
            let at = case.cells.len();
            match c {
                '[' | '{' | '(' | '\\' => {
                    let kind = if "[{".contains(c) {
                        tc::INSERT
                    } else {
                        tc::DELETE
                    };
                    open.push((c, case.changes.len()));
                    case.changes.push(Change {
                        kind,
                        from: at,
                        to: at,
                    });
                }
                ']' | '}' | ')' | '/' => {
                    let begin = "[{(\\".as_bytes()["]})/".find(c).unwrap()] as char;
                    let found = open.iter().rposition(|o| o.0 == begin).unwrap();
                    case.changes[open.remove(found).1].to = at;
                }
                '<' => {
                    // 메모는 서로 안에 들 수 없다.
                    let outer = fields.is_empty();
                    fields.push(case.fields.len());
                    case.cells.push(Cell::Begin(case.fields.len()));
                    case.fields
                        .push(if outer { field } else { FieldType::Bookmark });
                }
                '>' => case.cells.push(Cell::End(fields.pop().unwrap())),
                '¶' => case.cells.push(Cell::Paragraph),
                _ => case.cells.push(Cell::Letter(c)),
            }
        }
        assert!(open.is_empty() && fields.is_empty());
        case.cells.push(Cell::Paragraph);
        case
    }

    fn state(&self) -> State {
        let cells = self.cells.iter().enumerate();
        cells
            .map(|(at, &cell)| {
                let covering = |kind: u8| {
                    let changes = self.changes.iter().enumerate();
                    changes.filter(move |(_, c)| c.kind == kind && c.from <= at && at < c.to)
                };
                Left {
                    cell,
                    size: 1000 + 100 * (at as i32 % 4),
                    insert: covering(tc::INSERT)
                        .min_by_key(|(index, c)| (c.to - c.from, std::cmp::Reverse(*index)))
                        .map(|(index, _)| index),
                    deletes: covering(tc::DELETE).map(|(index, _)| index).collect(),
                }
            })
            .collect()
    }

    /// 지운 글까지 모두 보이는 문서에 표지를 두고, 저장해 다시 열 때 숨게 한다.
    fn document(&self) -> Document {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        // 앞뒤의 구역 설정이 든 문단과 마지막 문단에는 변경을 두지 않는다.
        core.insert_text_native(0, 0, 0, "처음끝").unwrap();
        core.split_paragraph_native(0, 0, 2, None).unwrap();
        let rows: Vec<&[Cell]> = (self.cells)
            .split_inclusive(|c| *c == Cell::Paragraph)
            .collect();
        for (row, cells) in rows.iter().enumerate() {
            let text: String = (cells.iter())
                .filter_map(|c| match c {
                    Cell::Letter(c) => Some(*c),
                    _ => None,
                })
                .collect();
            if row > 0 {
                let last = core.document.sections[0].paragraphs[row]
                    .text
                    .chars()
                    .count();
                core.split_paragraph_native(0, row, last, None).unwrap();
            } else {
                core.split_paragraph_native(0, 0, 2, None).unwrap();
            }
            core.insert_text_native(0, row + 1, 0, &text).unwrap();
        }
        let shapes = &mut core.document.doc_info.char_shapes;
        let first = shapes.len() as u32;
        for step in 0..4 {
            let mut shape = shapes[0].clone();
            shape.raw_data = None;
            shape.base_size = 1000 + 100 * step;
            shapes.push(shape);
        }
        core.document.doc_info.raw_stream_dirty = true;
        core.document.doc_info.raw_stream = None;
        let mut base = 0;
        for (row, cells) in rows.iter().enumerate() {
            let para = row + 1;
            let letters = |to: usize| {
                let cells = cells[..to].iter();
                cells.filter(|c| matches!(c, Cell::Letter(_))).count()
            };
            // 바깥 필드부터 넣는다.
            for (at, cell) in cells.iter().enumerate() {
                let Cell::Begin(field) = *cell else {
                    continue;
                };
                let close = cells.iter().position(|c| *c == Cell::End(field)).unwrap();
                let (from, to) = (letters(at), letters(close));
                match self.fields[field] {
                    FieldType::Bookmark => {
                        let place = BookmarkPlace {
                            section: 0,
                            para,
                            cell_path: Vec::new(),
                            header_footer: None,
                        };
                        let name = format!("책{field}");
                        let made = core.add_block_bookmark_native(&place, from, para, to, &name);
                        assert!(made.unwrap().contains("true"));
                    }
                    FieldType::Hyperlink => {
                        let target = HyperlinkTarget::body(0, para);
                        core.insert_hyperlink_native(&target, from, to, "https://a.kr")
                            .unwrap();
                    }
                    _ => {
                        core.insert_memo_at(0, para, from, to, "정", "메모")
                            .unwrap();
                    }
                }
            }
            let p = &mut core.document.sections[0].paragraphs[para];
            for (index, (at, _)) in (cells.iter().enumerate())
                .filter(|(_, c)| matches!(c, Cell::Letter(_)))
                .enumerate()
            {
                let shape = first + (base + at) as u32 % 4;
                p.apply_char_shape_range(index, index + 1, shape);
            }
            // 칸마다 저장 축의 자리
            let (slots, ends) = (control_stream_slots(p), field_stream_ends(p));
            let mut places: Vec<(u32, u32)> = p.char_offsets.iter().map(|&at| (at, 1)).collect();
            places.extend(slots.iter().map(|slot| (slot.unwrap().0, 8)));
            places.extend(ends.iter().map(|end| (end.unwrap(), 8)));
            places.sort_unstable();
            places.push((p.stream_len(), 0));
            assert_eq!(places.len(), cells.len(), "{self:?}");
            let mut items = Vec::new();
            for at in 0..=cells.len() {
                let mut events = Vec::new();
                for (index, change) in self.changes.iter().enumerate() {
                    let from = change.from.max(base);
                    let to = change.to.min(base + cells.len());
                    if from >= to {
                        continue;
                    }
                    // 한 문단 안에서는 범위가 같아도 전체가 짧은 변경이 안쪽이다.
                    let width = change.to - change.from;
                    let mark = |item| TrackedAt { pos: 0, item };
                    let id = index as u32 + 1;
                    let kind = change.kind;
                    if to == base + at {
                        let end = TrackedItem::End {
                            kind,
                            change: id,
                            mark: id,
                            paraend: at == cells.len(),
                        };
                        events.push(((0, width, usize::MAX - index), mark(end)));
                    }
                    if from == base + at {
                        let begin = TrackedItem::Begin {
                            kind,
                            change: id,
                            mark: id,
                        };
                        events.push(((1, usize::MAX - width, index), mark(begin)));
                    }
                }
                events.sort_by_key(|(order, _)| *order);
                let pos = places.get(at).map_or(p.stream_len(), |place| place.0);
                items.extend(events.into_iter().map(|(_, mut entry)| {
                    entry.pos = pos;
                    entry
                }));
            }
            p.tracking = (!items.is_empty()).then(|| {
                Box::new(tc::ParagraphTracking {
                    items,
                    ..Default::default()
                })
            });
            p.invalidate_layout_inputs();
            base += cells.len();
        }
        for (index, change) in self.changes.iter().enumerate() {
            let info = &mut core.document.doc_info;
            let author = author_record(info, &format!("사람{index}")).unwrap();
            record(info, change.kind, author, WHEN);
        }
        core.document.sections[0].raw_stream = None;
        core.document
    }
}

/// 변경 `id`를 결정한 뒤의 답.
fn decided(case: &Case, state: &State, id: usize, accept: bool) -> State {
    let insert = case.changes[id].kind == tc::INSERT;
    let mut left: State = Vec::new();
    for cell in state {
        let mut cell = cell.clone();
        let own = if insert {
            cell.insert == Some(id)
        } else {
            cell.deletes.contains(&id)
        };
        if own && insert != accept {
            continue;
        }
        if insert && own {
            cell.insert = None;
        }
        cell.deletes.remove(&id);
        left.push(cell);
    }
    // 시작이나 끝 표지를 잃은 필드는 걷고 글을 남긴다.
    let whole = left.clone();
    left.retain(|cell| match cell.cell {
        Cell::Begin(f) => whole.iter().any(|c| c.cell == Cell::End(f)),
        Cell::End(f) => whole.iter().any(|c| c.cell == Cell::Begin(f)),
        _ => true,
    });
    let before = empty_links(case, state);
    // 글을 모두 지운 링크는 없앤다. 다른 삭제가 한쪽 표지만 덮고 있으면 `differs`가 남은 빈 링크도 받는다.
    while let Some(at) = left.windows(2).position(|pair| {
        empty_link(case, pair).is_some_and(|f| !before.contains(&f))
            && pair[0].deletes == pair[1].deletes
    }) {
        left.drain(at..at + 2);
    }
    left
}

/// 이어진 두 칸이 글을 모두 잃은 링크면 그 번호.
fn empty_link(case: &Case, pair: &[Left]) -> Option<usize> {
    match (pair[0].cell, pair[1].cell) {
        (Cell::Begin(f), Cell::End(g)) if f == g && case.fields[f] == FieldType::Hyperlink => {
            Some(f)
        }
        _ => None,
    }
}

/// 글을 모두 잃은 링크의 번호.
fn empty_links(case: &Case, state: &State) -> Vec<usize> {
    (state.windows(2))
        .filter_map(|pair| empty_link(case, pair))
        .collect()
}

/// 숨은 글과 숨은 문단 끝까지 저장 순서로 편 글.
fn unfolded(paragraphs: &[Paragraph]) -> String {
    let mut text = String::new();
    for p in paragraphs {
        let mut items = p.tracking.iter().flat_map(|t| &t.items).peekable();
        let mut letters = p.text.chars().zip(&p.char_offsets);
        loop {
            let letter = letters.next();
            while let Some(entry) = items.next_if(|e| letter.is_none_or(|(_, &at)| e.pos <= at)) {
                match &entry.item {
                    TrackedItem::Hidden(fragment) => text += &fragment.text,
                    TrackedItem::Break(_) => text.push('¶'),
                    _ => {}
                }
            }
            let Some((letter, _)) = letter else { break };
            text.push(letter);
        }
        text.push('¶');
    }
    text
}

/// 문서의 보이는 글과 글자 크기, 숨은 글, 필드가 답과 다르면 그 까닭.
fn differs(case: &Case, state: &State, document: &Document) -> Option<String> {
    let shown = |cell: &&Left| cell.deletes.is_empty();
    let mut want: Vec<(String, i32)> = vec![("¶".into(), 0)];
    want.extend(
        state
            .iter()
            .filter(shown)
            .filter_map(|cell| match cell.cell {
                Cell::Letter(c) => Some((c.to_string(), cell.size)),
                Cell::Paragraph => Some(("¶".into(), 0)),
                _ => None,
            }),
    );
    let mut got: Vec<(String, i32)> = Vec::new();
    let mut fields: BTreeMap<String, usize> = BTreeMap::new();
    let paragraphs = &document.sections[0].paragraphs;
    for p in paragraphs {
        if p.char_count != p.stream_len() + 1 {
            return Some(format!(
                "{}: 길이 {} {}",
                p.text,
                p.char_count,
                p.stream_len()
            ));
        }
        let chars: Vec<char> = p.text.chars().collect();
        for (at, c) in chars.iter().enumerate() {
            let shape = p.char_shape_id_at(at).unwrap_or_default() as usize;
            let size = document.doc_info.char_shapes[shape].base_size;
            got.push((c.to_string(), size));
        }
        got.push(("¶".into(), 0));
        for range in &p.field_ranges {
            let Some(Control::Field(field)) = p.controls.get(range.control_idx) else {
                return Some("필드가 아닌 범위".into());
            };
            let text: String = chars[range.start_char_idx..range.end_char_idx]
                .iter()
                .collect();
            *fields
                .entry(format!("{:?}{text}", field.field_type))
                .or_default() += 1;
        }
    }
    let got: Vec<_> = got[2..got.len() - 2].to_vec();
    let line = |list: &[(String, i32)]| list.iter().map(|(c, _)| c.as_str()).collect::<String>();
    if line(&got) != line(&want) {
        return Some(format!("글 {} 답 {}", line(&got), line(&want)));
    }
    if let Some((a, b)) = got.iter().zip(&want).find(|(a, b)| a != b) {
        return Some(format!("모양 {a:?} 답 {b:?} 글 {}", line(&got)));
    }
    let stored: String = (state.iter())
        .filter_map(|cell| match cell.cell {
            Cell::Letter(c) => Some(c),
            Cell::Paragraph => Some('¶'),
            _ => None,
        })
        .collect();
    let all = unfolded(&paragraphs[1..paragraphs.len() - 1]);
    if all != stored {
        return Some(format!("숨은 글 {all} 답 {stored}"));
    }
    let mut wanted: BTreeMap<String, usize> = BTreeMap::new();
    // 표지 한쪽이 숨은 채 글을 잃은 링크는 남아도 되고 없어져도 된다.
    let spare = empty_links(case, state);
    let mut halves = spare.len();
    for (index, kind) in case.fields.iter().enumerate() {
        if spare.contains(&index) {
            continue;
        }
        let place = |mark: Cell| state.iter().position(|c| c.cell == mark);
        let Some((from, to)) = place(Cell::Begin(index)).zip(place(Cell::End(index))) else {
            continue;
        };
        let visible = [from, to].map(|at| state[at].deletes.is_empty());
        if visible != [true; 2] {
            halves += usize::from(visible != [false; 2]);
            continue;
        }
        let text: String = (state[from..to].iter().filter(shown))
            .filter_map(|c| match c.cell {
                Cell::Letter(c) => Some(c),
                _ => None,
            })
            .collect();
        *wanted.entry(format!("{kind:?}{text}")).or_default() += 1;
    }
    let unclosed = |p: &Paragraph| {
        let fields = p.controls.iter().filter(|c| matches!(c, Control::Field(_)));
        fields.count() - p.field_ranges.len()
    };
    let loose: usize = (paragraphs.iter())
        .map(|p| p.orphan_field_ends.len() + unclosed(p))
        .sum();
    let name = format!("{:?}", FieldType::Hyperlink);
    for _ in &spare {
        if fields.get(&name) > wanted.get(&name) {
            let left = fields.remove(&name).unwrap() - 1;
            if left > 0 {
                fields.insert(name.clone(), left);
            }
        }
    }
    if fields != wanted {
        return Some(format!("필드 {fields:?} 답 {wanted:?}"));
    }
    (loose > halves).then(|| format!("짝 없는 필드 표지 {loose}"))
}

fn opened(bytes: &[u8]) -> Document {
    if bytes.starts_with(b"PK") {
        crate::parser::hwpx::parse_hwpx(bytes).unwrap()
    } else {
        crate::parser::parse_hwp(bytes).unwrap()
    }
}

fn saved(document: &Document) -> [Vec<u8>; 2] {
    [
        crate::serializer::serialize_document(document).unwrap(),
        crate::serializer::hwpx::serialize_hwpx(document).unwrap(),
    ]
}

/// 사람 이름으로 찾은 지금의 기록 번호.
fn number(document: &Document, id: usize) -> Option<u32> {
    let info = &document.doc_info;
    let name = format!("사람{id}");
    let author = tc::author_records(info)
        .position(|r| tc::author_from_record(&r.data).is_some_and(|a| a.name == name))?;
    let at = tc::change_records(info).position(|r| {
        tc::change_attrs_from_record(&r.data)
            .is_some_and(|a| usize::from(a.author_id) == author + 1)
    })?;
    Some(at as u32 + 1)
}

#[derive(Debug, PartialEq)]
enum Outcome {
    Right,
    Refused,
    Wrong(String),
}

/// 변경 하나를 결정해 답과 견주고, 맞으면 문서를 다음 상태로 바꾼다. `keep`은 이어 쓸 문서(그대로, HWP, HWPX)다.
fn decide(
    case: &Case,
    state: &mut State,
    document: &mut Document,
    (id, accept): (usize, bool),
    keep: usize,
) -> Outcome {
    let next = decided(case, state, id, accept);
    let covers = |c: &Left| c.insert == Some(id) || c.deletes.contains(&id);
    let Some(current) = number(document, id) else {
        // 덮은 글이 모두 사라진 변경은 기록도 없다. 글을 모두 잃어 없어졌을 수 있는 링크의 표지는 세지 않는다.
        let spare = empty_links(case, state);
        let marks =
            |c: &Left| matches!(c.cell, Cell::Begin(f) | Cell::End(f) if spare.contains(&f));
        return match state.iter().any(|c| covers(c) && !marks(c)) {
            true => Outcome::Wrong(format!("사람{id}의 기록이 없다")),
            false => Outcome::Right,
        };
    };
    let mut core = DocumentCore::new_empty();
    core.set_document(document.clone());
    let before = saved(&core.document);
    if core.decide_text_change(current, accept).is_err() {
        return if saved(&core.document) == before {
            Outcome::Refused
        } else {
            Outcome::Wrong("거절한 결정이 문서를 바꿨다".into())
        };
    }
    let [hwp, hwpx] = saved(&core.document).map(|bytes| opened(&bytes));
    let documents = [core.document.clone(), hwp, hwpx];
    for (name, document) in ["그대로", "HWP", "HWPX"].iter().zip(&documents) {
        if let Some(why) = differs(case, &next, document) {
            return Outcome::Wrong(format!("{name} {why}"));
        }
    }
    *state = next;
    *document = documents.into_iter().nth(keep).unwrap();
    Outcome::Right
}

/// 두 형식으로 저장해 연 문서마다 결정을 차례로 하고 결과를 모은다.
fn run(case: &Case, steps: &[(usize, bool)]) -> Vec<String> {
    let mut found = Vec::new();
    for (format, bytes) in saved(&case.document()).iter().enumerate() {
        for keep in 0..3 {
            let mut document = opened(bytes);
            let mut state = case.state();
            if let Some(why) = differs(case, &state, &document) {
                found.push(format!("{format}{keep} 열기 {why}"));
                continue;
            }
            for &step in steps {
                match decide(case, &mut state, &mut document, step, keep) {
                    Outcome::Right => {}
                    outcome => found.push(format!("{format}{keep} {step:?} {outcome:?}")),
                }
            }
        }
    }
    found
}

/// 재현한 사례를 순서와 수락·거절을 바꿔 가며 모두 맞게 처리하는가.
#[track_caller]
fn all_right(text: &str, field: FieldType, steps: &[&[(usize, bool)]]) {
    let case = Case::read(text, field);
    let wrong: Vec<String> = (steps.iter())
        .flat_map(|steps| {
            let found = run(&case, steps).into_iter();
            found.map(move |why| format!("{text} {field:?} {steps:?}: {why}"))
        })
        .collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

const FIELDS: [FieldType; 3] = [FieldType::Bookmark, FieldType::Hyperlink, FieldType::Memo];

#[test]
fn accepting_a_deletion_over_the_starts_of_nested_fields_keeps_later_changes_in_place() {
    for field in [FieldType::Bookmark, FieldType::Memo] {
        // 바깥 필드를 걷은 자리까지 헤아려야 을의 `거`가 제자리에 남는다.
        all_right(
            "가(나<다라<마)바>사아자차카타파하>거너{더}러머버",
            field,
            &[&[(0, true), (1, false)], &[(0, false), (1, true)]],
        );
    }
    all_right(
        "가나<다라<마바>사{거}아자차>카타",
        FieldType::Bookmark,
        &[&[(0, false)], &[(0, true)]],
    );
}

#[test]
fn rejecting_an_insertion_around_a_field_keeps_the_text_another_author_put_in_it() {
    for field in FIELDS {
        all_right(
            "앞[가<나{다}라>마]뒤",
            field,
            &[
                &[(0, false), (1, false)],
                &[(0, false), (1, true)],
                &[(1, false), (0, false)],
                &[(1, true), (0, false)],
                &[(0, true), (1, false)],
                &[(1, true), (0, true)],
            ],
        );
    }
}

#[test]
fn nested_insertions_over_the_same_paragraph_keep_their_order() {
    all_right(
        "앞[나{다¶라마¶바}사]뒤",
        FieldType::Bookmark,
        &[
            &[(1, false), (0, false)],
            &[(0, false), (1, false)],
            &[(1, true), (0, false)],
            &[(0, true), (1, false)],
        ],
    );
}

#[test]
fn a_deletion_over_only_the_start_of_a_field_leaves_no_loose_end() {
    for field in FIELDS {
        let text = "가나(다<라)마>바사아";
        let case = Case::read(text, field);
        let mut found = run(&case, &[(0, true)]);
        found.extend(run(&case, &[(0, false)]));
        // 링크의 한쪽 끝에만 걸친 삭제는 아직 받지 않는다.
        found.retain(|why| field != FieldType::Hyperlink || !why.ends_with("Refused"));
        assert!(found.is_empty(), "{field:?}\n{}", found.join("\n"));
    }
}

/// 앞 필드가 닫힌 자리에서 시작 표지가 숨은 필드가 닫히면, 두 끝 표지를 저장 순서대로 내야 숨은 시작과 짝이 맞는다.
#[test]
fn a_field_whose_start_is_hidden_closes_after_the_field_before_it() {
    for field in [FieldType::Bookmark, FieldType::Hyperlink] {
        for text in ["가<나다>(라<마)>바", "가<나다>[(라<마바)>사]아"] {
            let deletion = usize::from(text.contains('['));
            all_right(text, field, &[&[(deletion, false)]]);
        }
        all_right(
            "가<나다>{(라<[마]바[)>]사}",
            field,
            &[&[(0, true), (1, false)], &[(1, false), (0, false)]],
        );
    }
}

/// 글을 모두 지운 책갈피와 메모는 빈 채로 남고, 링크는 함께 없어진다.
#[test]
fn a_change_over_the_whole_text_of_a_field_is_decided() {
    let both = |id| [[(id, true)], [(id, false)]];
    for field in FIELDS {
        for text in [
            "가<[나다]>라",
            "<[나다]>",
            "[가]<{나다}>[라]",
            "가<[나]>¶라",
        ] {
            let steps = both(usize::from(text.contains('{')));
            all_right(text, field, &[&steps[0], &steps[1]]);
        }
        // 안쪽 글을 지우거나 넣은 다른 변경은 바깥 삽입과 어떤 차례로 결정해도 된다.
        let orders: Vec<[(usize, bool); 2]> = (0..8)
            .map(|n| {
                let [first, second] = [n & 1, (n & 1) ^ 1];
                [(first, n & 2 != 0), (second, n & 4 != 0)]
            })
            .collect();
        let orders: Vec<&[(usize, bool)]> = orders.iter().map(|o| &o[..]).collect();
        for text in ["가<[나]{다}>라", "가<[나{다}라]>마", "[가<{나다}>라]"] {
            all_right(text, field, &orders);
        }
    }
    // 삭제가 링크의 끝 표지에 걸쳐 있을 때 링크 글을 넣은 삽입을 거절한다.
    all_right("가<[나다](>라)마", FieldType::Hyperlink, &[&[(0, false)]]);
    all_right(
        "가<[나(다]>)라",
        FieldType::Hyperlink,
        &[&[(0, false), (1, true)], &[(0, false), (1, false)]],
    );
}

/// 문단 끝에 있는 필드의 글을 모두 지우고 HWPX로 저장해도 숨은 글은 필드 안에 남아야 한다.
/// 글이 하나도 남지 않은 링크에는 지운 글을 되돌리지 못해 거절한다.
#[test]
fn text_deleted_from_a_whole_field_returns_into_the_field() {
    for field in [FieldType::Bookmark, FieldType::Memo] {
        all_right(
            "가나<(다)>\\라마/",
            field,
            &[&[(1, false), (0, false)], &[(1, true), (0, false)]],
        );
    }
}

/// 문단을 이을 때 글 변경은 앞쪽 시작 표지의 번호로 짝을 맞추고, 글자 모양 변경의 번호는 모양을 가리키므로 두어야 한다.
#[test]
fn joining_paragraphs_keeps_the_shape_number_of_a_format_change() {
    let half = |kind: u8, mark: u32| tc::ParagraphTracking {
        items: markers(kind, 1, 0, 2)
            .into_iter()
            .map(|mut at| {
                if let TrackedItem::Begin { mark: m, .. } | TrackedItem::End { mark: m, .. } =
                    &mut at.item
                {
                    *m = mark;
                }
                at
            })
            .collect(),
        ..Default::default()
    };
    for (kind, want) in [(tc::INSERT, 5), (tc::DELETE, 5), (tc::CHAR_SHAPE, 9)] {
        let mut joined = half(kind, 5);
        joined.append(Some(&half(kind, 9)), 2);
        let marks: Vec<u32> = (joined.items.iter())
            .filter_map(|at| match at.item {
                TrackedItem::Begin { mark, .. } | TrackedItem::End { mark, .. } => Some(mark),
                _ => None,
            })
            .collect();
        assert_eq!(marks, [5, want], "{kind:#x}");
    }
}

/// 작은 의사 난수. 씨앗이 같으면 같은 사례가 나온다.
struct Dice(u64);

impl Dice {
    fn roll(&mut self, sides: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 11) as usize % sides
    }
}

fn random_case(dice: &mut Dice) -> Case {
    let count = 5 + dice.roll(10);
    let mut cells: Vec<Cell> = (0..count as u32)
        .map(|i| Cell::Letter(char::from_u32('가' as u32 + i * 28).unwrap()))
        .collect();
    for _ in 0..[0, 0, 1, 2][dice.roll(4)] {
        let at = 1 + dice.roll(cells.len() - 1);
        cells.insert(at, Cell::Paragraph);
    }
    cells.push(Cell::Paragraph);
    let mut fields = Vec::new();
    for _ in 0..dice.roll(3) {
        let from = dice.roll(cells.len());
        let to = from + 1 + dice.roll(8);
        let span = &cells[from..to.min(cells.len())];
        let letters = (span.iter()).any(|c| matches!(c, Cell::Letter(_)));
        let crosses = (0..fields.len())
            .any(|f| span.contains(&Cell::Begin(f)) != span.contains(&Cell::End(f)));
        if to > cells.len() || !letters || crosses || span.contains(&Cell::Paragraph) {
            continue;
        }
        let same_edge = |at: usize| matches!(cells.get(at), Some(Cell::Begin(_) | Cell::End(_)));
        // 같은 자리에서 열리거나 닫히는 필드는 넣는 차례에 따라 안팎이 달라져 쓰지 않는다.
        if same_edge(from)
            || same_edge(to)
            || (from > 0 && same_edge(from - 1))
            || same_edge(to - 1)
        {
            continue;
        }
        cells.insert(to, Cell::End(fields.len()));
        cells.insert(from, Cell::Begin(fields.len()));
        let mut field = FIELDS[dice.roll(3)];
        if fields.contains(&FieldType::Memo) && field == FieldType::Memo {
            field = FieldType::Bookmark;
        }
        fields.push(field);
    }
    let mut changes: Vec<Change> = Vec::new();
    let wanted = 1 + dice.roll(4);
    for _ in 0..40 {
        if changes.len() == wanted {
            break;
        }
        let kind = if dice.roll(3) == 0 {
            tc::DELETE
        } else {
            tc::INSERT
        };
        // 마지막 문단 끝은 덮지 않는다.
        let from = dice.roll(cells.len() - 1);
        let to = (from + 1 + dice.roll(cells.len())).min(cells.len() - 1);
        let laminar = changes.iter().all(|c| {
            c.kind != kind
                || to <= c.from
                || c.to <= from
                || (kind == tc::INSERT
                    && ((c.from <= from && to <= c.to) || (from <= c.from && c.to <= to)))
        });
        let span = &cells[from..to];
        let half = (0..fields.len())
            .any(|f| span.contains(&Cell::Begin(f)) != span.contains(&Cell::End(f)));
        if !laminar || (half && dice.roll(if kind == tc::INSERT { 12 } else { 2 }) != 0) {
            continue;
        }
        changes.push(Change { kind, from, to });
    }
    Case {
        cells,
        fields,
        changes,
    }
}

/// 다른 필드의 표지가 숨어 보이는 시작과 끝이 엇갈리는가. 파서는 보이는 표지끼리 안쪽부터 잇는다.
/// `a_half_hidden_field_is_not_joined_to_another`가 이 한계를 적어 둔다.
fn joins_two_fields(case: &Case) -> bool {
    let mut open = Vec::new();
    let state = case.state();
    let mut shown = state.iter().filter(|c| c.deletes.is_empty());
    shown.any(|c| match c.cell {
        Cell::Begin(f) => {
            open.push(f);
            false
        }
        Cell::End(f) => open.pop().is_some_and(|begin| begin != f),
        _ => false,
    })
}

/// 아직 구별하지 못하는 사례. 한 필드의 끝만 숨으면 뒤나 바깥에 있는 다른 필드의 보이는 끝과 이어진다.
#[test]
#[ignore = "한 필드의 끝만 숨으면 파서가 다른 필드의 보이는 끝과 잇는다"]
fn a_half_hidden_field_is_not_joined_to_another() {
    for text in ["가<나(다>라<마)바>사", "가<나<다(라>마)바>사"] {
        all_right(text, FieldType::Bookmark, &[&[(0, false)]]);
    }
}

/// 씨앗마다 무작위 사례를 무작위 차례로 결정한다. 처리하지 못해 거절하는 것은 괜찮지만 답과 다르면 안 된다.
fn random_run(seed: u64) -> Vec<String> {
    let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for _ in 0..8 {
        dice.roll(2);
    }
    let case = random_case(&mut dice);
    if joins_two_fields(&case) {
        return Vec::new();
    }
    let mut steps: Vec<(usize, bool)> = Vec::new();
    let mut left: Vec<usize> = (0..case.changes.len()).collect();
    while !left.is_empty() {
        let id = left.remove(dice.roll(left.len()));
        steps.push((id, dice.roll(2) == 0));
    }
    let keeps: Vec<usize> = steps.iter().map(|_| dice.roll(3)).collect();
    let show = || {
        let mut line = String::new();
        for (at, cell) in case.cells.iter().enumerate() {
            for (index, c) in case.changes.iter().enumerate() {
                let sign = if c.kind == tc::INSERT { "+" } else { "-" };
                if c.to == at {
                    line += &format!("{index}]");
                }
                if c.from == at {
                    line += &format!("[{index}{sign}");
                }
            }
            line += &match cell {
                Cell::Letter(c) => c.to_string(),
                Cell::Begin(f) => format!("<{:?}{f}:", case.fields[*f]),
                Cell::End(f) => format!(":{f}>"),
                Cell::Paragraph => "¶".into(),
            };
        }
        format!("{line} {steps:?} {keeps:?}")
    };
    let mut lines = Vec::new();
    for (format, bytes) in saved(&case.document()).iter().enumerate() {
        let name = ["hwp", "hwpx"][format];
        let mut document = opened(bytes);
        let mut state = case.state();
        if let Some(why) = differs(&case, &state, &document) {
            lines.push(format!("{seed} {name} open {why} | {}", show()));
            continue;
        }
        for (turn, (&step, &keep)) in steps.iter().zip(&keeps).enumerate() {
            let line = match decide(&case, &mut state, &mut document, step, keep) {
                Outcome::Right => format!("{seed} {name} {turn} right"),
                Outcome::Refused => format!("{seed} {name} {turn} refused | {}", show()),
                Outcome::Wrong(why) => {
                    lines.push(format!("{seed} {name} {turn} wrong {why} | {}", show()));
                    break;
                }
            };
            lines.push(line);
        }
    }
    lines
}

#[test]
fn random_decisions_never_give_a_wrong_document() {
    let number = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let (from, count) = (
        number("TRACKED_SEED_FROM").unwrap_or(1),
        number("TRACKED_SEEDS"),
    );
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() as u64);
    let next = std::sync::atomic::AtomicU64::new(from);
    let until = from + count.unwrap_or(60);
    let wrong = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            let work = || loop {
                let seed = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if seed >= until {
                    return;
                }
                let ran = std::panic::catch_unwind(|| random_run(seed));
                let lines = ran.unwrap_or_else(|_| vec![format!("{seed} - 0 wrong panic")]);
                if count.is_some() {
                    lines.iter().for_each(|line| println!("seed {line}"));
                }
                let bad = |line: &String| line.contains(" wrong ") || line.contains(" open ");
                wrong.lock().unwrap().extend(lines.into_iter().filter(bad));
            };
            let builder = std::thread::Builder::new().stack_size(64 << 20);
            builder.spawn_scoped(scope, work).unwrap();
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(
        wrong.is_empty(),
        "{}\n{}",
        wrong.len(),
        wrong[..wrong.len().min(40)].join("\n")
    );
}

/// 글자(나눈 자리는 `¶`), 넣은 사람, 지운 사람.
type Typed = (char, Option<usize>, Option<usize>);

/// 0번이 넣은 `ABCDEF`의 일부를 1번이 지우거나 그 안에 글을 넣고, 문단을 나눈 문서.
struct SplitText {
    core: DocumentCore,
    letters: Vec<Typed>,
    cell: Option<(usize, usize)>,
}

impl SplitText {
    fn new(in_cell: bool, edit: std::ops::Range<usize>) -> Self {
        let mut text = Self::typed(in_cell);
        text.edit(edit);
        text
    }

    /// 0번이 `가나다라` 안에 `ABCDEF`를 넣은 문서.
    fn typed(in_cell: bool) -> Self {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        let cell = in_cell.then(|| {
            let made = core.create_table_native(0, 0, 0, 1, 1).unwrap();
            let made: serde_json::Value = serde_json::from_str(&made).unwrap();
            let at = |name: &str| made[name].as_u64().unwrap() as usize;
            (at("paraIdx"), at("controlIdx"))
        });
        let (para, path) = place(cell, 0);
        match cell {
            Some(_) => core.insert_text_in_cell_by_path(0, para, &path, 0, "가나다라"),
            None => core.insert_text_native(0, 0, 0, "가나다라"),
        }
        .unwrap();
        let mut letters: Vec<Typed> = "가나ABCDEF다라".chars().map(|c| (c, None, None)).collect();
        letters[2..8].iter_mut().for_each(|c| c.1 = Some(0));
        let mut text = Self {
            core,
            letters,
            cell,
        };
        text.record(0, 2..2, "ABCDEF", 0).unwrap();
        text
    }

    fn record(
        &mut self,
        line: usize,
        at: std::ops::Range<usize>,
        text: &str,
        who: usize,
    ) -> Result<(), HwpError> {
        let (para, path) = place(self.cell, line);
        let who = format!("사람{who}");
        (self.core).record_text_edit(0, para, &path, at.start, at.end, text, &who, WHEN, true)
    }

    /// `edit`는 1번이 지운 글자 범위이거나, 빈 범위면 그 자리에 `XY`를 넣는다.
    fn edit(&mut self, edit: std::ops::Range<usize>) {
        if edit.is_empty() {
            self.record(0, edit.clone(), "XY", 1).unwrap();
            (self.letters).splice(edit, ['X', 'Y'].map(|c| (c, Some(1), None)));
        } else {
            self.record(0, edit.clone(), "", 1).unwrap();
            self.letters[edit].iter_mut().for_each(|c| c.2 = Some(1));
        }
    }

    /// 다른 사람의 표지가 없는 0번의 글 `at`을 0번이 지운다. 그 글만 흔적 없이 사라져야 한다.
    fn erase(&mut self, line: usize, at: std::ops::Range<usize>) -> Result<(), HwpError> {
        self.record(line, at.clone(), "", 0)?;
        let (mut row, mut shown) = (0, 0);
        self.letters.retain(|c| {
            let gone = row == line && c.0 != '¶' && c.2.is_none() && {
                shown += 1;
                at.contains(&(shown - 1))
            };
            row += usize::from(c.0 == '¶');
            !gone
        });
        Ok(())
    }

    /// 첫 문단의 글자 `at`에 링크를 건다.
    fn link(&mut self, at: std::ops::Range<usize>) {
        let (para, cell_path) = place(self.cell, 0);
        let target = HyperlinkTarget {
            section: 0,
            para,
            cell_path,
        };
        (self.core)
            .insert_hyperlink_native(&target, at.start, at.end, "https://example.com/")
            .unwrap();
    }

    /// `forms`가 고른 열린 문서와 다시 연 문서에서 자기 글을 지워 본다. `link`는 처음 글에서 링크를 건 글자다.
    fn try_erase(
        &self,
        name: &str,
        line: usize,
        cuts: &[std::ops::Range<usize>],
        link: &std::ops::Range<usize>,
        forms: std::ops::Range<usize>,
    ) -> Vec<String> {
        let linked: Vec<char> = "가나ABCDEF다라".chars().collect::<Vec<_>>()[link.clone()].to_vec();
        let mut wrong = Vec::new();
        let [hwp, hwpx] = saved(&self.core.document).map(|bytes| opened(&bytes));
        for (form, document) in [
            ("열린", self.core.document.clone()),
            ("HWP", hwp),
            ("HWPX", hwpx),
        ]
        .into_iter()
        .skip(forms.start)
        .take(forms.len())
        {
            let name = format!("{name} {cuts:?} {form}");
            let mut core = DocumentCore::new_empty();
            core.set_document(document);
            let mut text = Self {
                core,
                letters: self.letters.clone(),
                cell: self.cell,
            };
            if let Err(why) = cuts
                .iter()
                .try_for_each(|cut| text.erase(line, cut.clone()))
            {
                wrong.push(format!("{name} {why}"));
                continue;
            }
            let own = text.letters.iter().any(|c| c.1 == Some(0));
            if own != number(&text.core.document, 0).is_some() {
                wrong.push(format!("{name} 남은 기록 {}", text.history()));
            }
            // 앞에서 이어지는 링크의 끝만 덮은 삽입은 아직 거절하지 못한다.
            let covers_end = link.start < 2 && link.end < 8;
            let steps: &[&[(usize, bool)]] = &[&[(0, true), (2, true)], &[(0, false), (2, false)]];
            text.check(&name, &steps[..2 - usize::from(covers_end)], &mut wrong);
            let left: String = (text.letters.iter())
                .filter(|c| linked.contains(&c.0))
                .map(|c| c.0)
                .collect();
            for (form, document) in [("그대로", text.core.document.clone())].into_iter().chain(
                ["HWP", "HWPX"]
                    .into_iter()
                    .zip(saved(&text.core.document).map(|b| opened(&b))),
            ) {
                let found: Vec<String> = (lines(&document, self.cell.is_some()).iter())
                    .flat_map(|p| {
                        let chars: Vec<char> = p.text.chars().collect();
                        p.field_ranges
                            .iter()
                            .map(move |r| chars[r.start_char_idx..r.end_char_idx].iter().collect())
                    })
                    .collect();
                let want: Vec<String> = (!left.is_empty())
                    .then(|| left.clone())
                    .into_iter()
                    .collect();
                if found != want {
                    wrong.push(format!("{name} {form} 링크 {found:?} 바람 {want:?}"));
                }
            }
        }
        wrong
    }

    /// `line`번째 문단의 보이는 글자 `at` 앞에서 나눈다. 그 자리에 숨은 글은 어느 문단에 있어도 된다.
    fn split(&mut self, line: usize, at: usize) {
        let (para, path) = place(self.cell, line);
        match self.cell {
            Some(_) => (self.core).split_paragraph_in_cell_by_path(0, para, &path, at, None),
            None => self.core.split_paragraph_native(0, para, at, None),
        }
        .unwrap();
        let front = &lines(&self.core.document, self.cell.is_some())[..=line];
        let next = unfolded(front).chars().count() - 1;
        self.letters.insert(next, ('¶', None, None));
    }

    /// `who`가 `line`번째 문단의 `at`에서 나눈 것을 기록한다.
    fn enter(&mut self, line: usize, at: usize, who: usize) {
        self.split(line, at);
        let (para, path) = place(self.cell, line);
        let name = format!("사람{who}");
        (self.core)
            .record_paragraph_boundary(0, para, &path, at, None, &name, WHEN)
            .unwrap();
        let mut ends = self.letters.iter_mut().filter(|c| c.0 == '¶');
        ends.nth(line).unwrap().1 = Some(who);
    }

    fn join(&mut self, line: usize) {
        let (para, path) = place(self.cell, line + 1);
        match self.cell {
            Some(_) => self.core.merge_paragraph_in_cell_by_path(0, para, &path),
            None => self.core.merge_paragraph_native(0, para),
        }
        .unwrap();
        let mut seen = 0;
        self.letters.retain(|c| {
            seen += usize::from(c.0 == '¶');
            c.0 != '¶' || seen != line + 1
        });
    }

    /// 보이는 글과 숨은 글까지 편 글이 답과 다르면 그 글.
    fn differs(&self, document: &Document) -> Option<String> {
        let paragraphs = lines(document, self.cell.is_some());
        let shown: Vec<_> = paragraphs.iter().map(|p| p.text.as_str()).collect();
        let found = (shown.join("¶"), unfolded(paragraphs));
        let text = |all: bool| -> String {
            let letters = self.letters.iter().filter(|c| all || c.2.is_none());
            letters.map(|c| c.0).collect()
        };
        let wanted = (text(false), text(true) + "¶");
        (found != wanted).then(|| format!("{found:?} 답 {wanted:?}"))
    }

    /// 결정을 차례로 하며 열린 글을 보고, 모두 결정한 뒤에는 저장해 다시 연 글도 본다.
    fn decide(&self, document: Document, steps: &[(usize, bool)]) -> Option<String> {
        let mut core = DocumentCore::new_empty();
        core.set_document(document);
        let mut state = Self {
            core,
            letters: self.letters.clone(),
            cell: self.cell,
        };
        for &(id, accept) in steps {
            let own = |c: &Typed| c.1 == Some(id) || c.2 == Some(id);
            let Some(change) = number(&state.core.document, id) else {
                if state.letters.iter().any(own) {
                    return Some(format!("사람{id}의 기록이 없다"));
                }
                continue;
            };
            if state.core.decide_text_change(change, accept).is_err() {
                return Some(format!("사람{id} 거절됨"));
            }
            state.letters.retain_mut(|c| {
                let gone = (c.1 == Some(id) && !accept) || (c.2 == Some(id) && accept);
                c.1 = c.1.filter(|&by| by != id);
                c.2 = c.2.filter(|&by| by != id);
                !gone
            });
            if let Some(why) = state.differs(&state.core.document) {
                return Some(format!("사람{id} {accept} {why}"));
            }
        }
        (saved(&state.core.document).iter()).find_map(|bytes| state.differs(&opened(bytes)))
    }

    /// 열린 문서와 두 형식으로 다시 연 문서에서 수락과 거절을 차례를 바꿔 가며 해 본다.
    fn check(&self, name: &str, steps: &[&[(usize, bool)]], found: &mut Vec<String>) {
        let document = &self.core.document;
        let [hwp, hwpx] = saved(document).map(|bytes| opened(&bytes));
        for (format, document) in [("열린", document), ("HWP", &hwp), ("HWPX", &hwpx)] {
            if let Some(why) = self.differs(document) {
                found.push(format!("{name} {format} {why}"));
                continue;
            }
            for steps in steps {
                if let Some(why) = self.decide(document.clone(), steps) {
                    found.push(format!("{name} {format} {steps:?} {why}"));
                }
            }
        }
    }

    fn history(&self) -> String {
        let paragraphs = lines(&self.core.document, self.cell.is_some());
        format!(
            "{:?}",
            paragraphs.iter().map(|p| &p.tracking).collect::<Vec<_>>()
        )
    }
}

/// 칸이면 표가 든 문단과 칸 안 `line`번째 문단의 경로, 본문이면 그 문단.
fn place(cell: Option<(usize, usize)>, line: usize) -> (usize, Vec<(usize, usize, usize)>) {
    cell.map_or((line, Vec::new()), |(para, control)| {
        (para, vec![(control, 0, line)])
    })
}

fn lines(document: &Document, in_cell: bool) -> &[Paragraph] {
    let paragraphs = &document.sections[0].paragraphs;
    let table = (paragraphs.iter().flat_map(|p| &p.controls)).find_map(|c| match c {
        Control::Table(table) => Some(table),
        _ => None,
    });
    match table.filter(|_| in_cell) {
        Some(table) => &table.cells[0].paragraphs,
        None => paragraphs,
    }
}

const TWO: &[&[(usize, bool)]] = &[
    &[(0, false), (1, false)],
    &[(0, true), (1, false)],
    &[(0, false), (1, true)],
    &[(1, false), (0, false)],
    &[(1, true), (0, false)],
    &[(1, false), (0, true)],
];

const THREE: &[&[(usize, bool)]] = &[
    &[(0, false), (1, false), (2, false)],
    &[(0, false), (2, false), (1, false)],
    &[(1, false), (0, false), (2, false)],
    &[(2, false), (0, false), (1, false)],
    &[(0, true), (1, false), (2, false)],
    &[(1, true), (0, false), (2, true)],
    &[(2, true), (0, false), (1, true)],
];

/// 다른 사람이 끝을 지우거나 안에 글을 넣은 삽입을 나누면 두 문단의 글이 모두 그 삽입에 남아야 한다. 다시 이으면 나누기
/// 전과 같아야 한다.
#[test]
fn splitting_an_insertion_with_a_hidden_end_keeps_both_parts_in_it() {
    // 첫 글자, 끝 글자, 가운데, 앞뒤 원문까지 지운 것과 안에 넣은 글
    let edits = [2..3, 7..8, 4..6, 1..3, 7..9, 5..5];
    let edited = |in_cell: bool, edits: &[std::ops::Range<usize>]| -> Vec<SplitText> {
        (edits.iter())
            .map(|edit| SplitText::new(in_cell, edit.clone()))
            .collect()
    };
    let mut plain = edited(false, &edits);
    plain.extend(edited(true, &edits[..2]));
    for text in edited(false, &edits[..2]) {
        for bytes in saved(&text.core.document) {
            let mut core = DocumentCore::new_empty();
            core.set_document(opened(&bytes));
            plain.push(SplitText {
                core,
                letters: text.letters.clone(),
                cell: None,
            });
        }
    }
    let mut recorded = edited(false, &edits);
    recorded.extend(edited(true, &edits[..2]));
    let found = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        let texts = plain.into_iter().map(|text| (text, false));
        for (index, (text, enter)) in texts
            .chain(recorded.into_iter().map(|t| (t, true)))
            .enumerate()
        {
            let found = &found;
            let work = move || {
                let wrong = if enter {
                    entered_everywhere(index, text)
                } else {
                    split_everywhere(index, text)
                };
                found.lock().unwrap().extend(wrong);
            };
            let builder = std::thread::Builder::new().stack_size(64 << 20);
            builder.spawn_scoped(scope, work).unwrap();
        }
    });
    let found = found.into_inner().unwrap();
    let shown = &found[..found.len().min(400)];
    assert!(found.is_empty(), "{}\n{}", found.len(), shown.join("\n"));
}

/// 보이는 글자 사이마다 기록하지 않고 나누고, 잇고, 되돌리고, 다시 한다.
fn split_everywhere(index: usize, mut text: SplitText) -> Vec<String> {
    let mut found = Vec::new();
    let letters = text.letters.clone();
    let whole = text.history();
    let nested = letters.iter().any(|c| c.0 == 'X');
    let shown = letters.iter().filter(|c| c.2.is_none()).count();
    for at in 0..=shown {
        let name = format!("{index}번 자리 {at}");
        let undo = text.core.save_snapshot_native();
        text.split(0, at);
        text.check(&name, TWO, &mut found);
        let split = text.history();
        if nested && at + 1 < shown {
            // 두 번 나누면 두 삽입의 범위가 같은 문단이 생긴다.
            text.split(1, 1);
            text.check(&format!("{name} 두 번"), TWO, &mut found);
            text.join(1);
            if text.history() != split {
                found.push(format!("{name} 뒤만 이은 기록 {}", text.history()));
            }
        }
        text.join(0);
        if text.letters != letters || text.history() != whole {
            found.push(format!("{name} 이은 기록 {}", text.history()));
        }
        text.core.restore_snapshot_native(undo).unwrap();
        if text.history() != whole {
            found.push(format!("{name} 되돌린 기록"));
        }
        text.split(0, at);
        if text.history() != split {
            found.push(format!("{name} 다시 한 기록"));
        }
        text.core.restore_snapshot_native(undo).unwrap();
        text.letters.clone_from(&letters);
    }
    found
}

/// 보이는 글자 사이마다 나눈 것까지 기록한다.
fn entered_everywhere(index: usize, mut text: SplitText) -> Vec<String> {
    let mut found = Vec::new();
    let letters = text.letters.clone();
    let undo = text.core.save_snapshot_native();
    for at in 1..letters.iter().filter(|c| c.2.is_none()).count() {
        text.enter(0, at, 2);
        text.check(&format!("{index}번 기록한 자리 {at}"), THREE, &mut found);
        text.core.restore_snapshot_native(undo).unwrap();
        text.letters.clone_from(&letters);
    }
    found
}

/// 예전에 나눈 문서는 뒤 문단에 끝 표지만 남아 있다. 앞 문단의 글만 거절하고 기록을 없애면 뒤 문단의 넣은 글이 본문이 된다.
#[test]
fn an_insertion_left_open_across_paragraphs_is_not_half_rejected() {
    let mut text = SplitText::new(false, 2..3);
    text.enter(0, 5, 2);
    let paragraphs = &mut text.core.document.sections[0].paragraphs;
    let [front, back] = [0, 1].map(|at| paragraphs[at].tracking.clone().unwrap());
    let mark = |entry: &TrackedAt, begin: bool| match entry.item {
        TrackedItem::Begin { change, .. } => begin && change == 1,
        TrackedItem::End { change, .. } => !begin && change == 1,
        _ => false,
    };
    for (at, mut history, begin) in [(0, front, false), (1, back, true)] {
        let index = (history.items.iter()).position(|entry| mark(entry, begin));
        history.items.remove(index.unwrap());
        paragraphs[at].tracking = Some(history);
    }
    let [hwp, hwpx] = saved(&text.core.document);
    for document in [text.core.document.clone(), opened(&hwpx)] {
        let why = text.decide(document.clone(), &[(0, false)]);
        assert_eq!(why.as_deref(), Some("사람0 거절됨"));
        assert_eq!(text.decide(document, &[(0, true), (1, false)]), None);
    }
    // HWP는 이어진 범위를 문단마다 나누어 적는다.
    assert_eq!(text.decide(opened(&hwp), &[(0, false), (1, false)]), None);
}

/// 나눈 문단들에 걸친 자기 삽입에서 한 문단의 글을 모두 지우면 그 글만 사라지고 다른 문단의 글은 삽입으로 남아야 한다.
#[test]
fn deleting_one_piece_of_an_own_insertion_keeps_the_others() {
    let steps: &[&[(usize, bool)]] = &[
        &[(0, false), (1, false), (2, false), (3, false)],
        &[(2, false), (3, true), (1, true), (0, false)],
        &[(3, false), (0, true), (2, false), (1, false)],
    ];
    // 조각마다 (문단, 보이는 글자 범위)
    type Piece = (usize, std::ops::Range<usize>);
    let mut texts: Vec<(String, SplitText, Vec<Piece>)> = Vec::new();
    for in_cell in [false, true] {
        for enter in [false, true] {
            let name = format!("칸 {in_cell} 엔터 기록 {enter}");
            let cut = |text: &mut SplitText, line, at, who| match enter {
                true => text.enter(line, at, who),
                false => text.split(line, at),
            };
            let mut two = SplitText::typed(in_cell);
            cut(&mut two, 0, 5, 2);
            texts.push((format!("{name} 둘"), two, vec![(0, 2..5), (1, 0..3)]));
            let mut three = SplitText::typed(in_cell);
            cut(&mut three, 0, 4, 2);
            cut(&mut three, 1, 2, 3);
            let pieces = vec![(0, 2..4), (1, 0..2), (2, 0..2)];
            texts.push((format!("{name} 셋"), three, pieces));
            // 앞 조각 안에 다른 사람의 삭제나 삽입이 있다.
            let mut deleted = SplitText::new(in_cell, 3..4);
            cut(&mut deleted, 0, 4, 2);
            texts.push((format!("{name} 앞 조각에 삭제"), deleted, vec![(1, 0..3)]));
            let mut nested = SplitText::new(in_cell, 4..4);
            cut(&mut nested, 0, 7, 2);
            texts.push((format!("{name} 앞 조각에 삽입"), nested, vec![(1, 0..3)]));
        }
        // 안쪽 삽입을 수락하면 한 문단에서 두 조각이 된다.
        let mut same = SplitText::new(in_cell, 5..5);
        let inner = number(&same.core.document, 1).unwrap();
        same.core.decide_text_change(inner, true).unwrap();
        same.letters
            .iter_mut()
            .for_each(|c| c.1 = c.1.filter(|&by| by == 0));
        texts.push((
            format!("칸 {in_cell} 한 문단"),
            same,
            vec![(0, 2..5), (0, 7..10)],
        ));
    }
    let found = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|scope| {
        for (name, text, pieces) in texts {
            let found = &found;
            let work = move || {
                let documents = saved(&text.core.document).map(|bytes| opened(&bytes));
                let [hwp, hwpx] = documents;
                let mut wrong = Vec::new();
                for (form, document) in [
                    ("열린", text.core.document.clone()),
                    ("HWP", hwp),
                    ("HWPX", hwpx),
                ] {
                    let mut core = DocumentCore::new_empty();
                    core.set_document(document);
                    let text = SplitText {
                        core,
                        letters: text.letters.clone(),
                        cell: text.cell,
                    };
                    wrong.extend(erase_pieces(
                        &format!("{name} {form}"),
                        text,
                        &pieces,
                        steps,
                    ));
                }
                found.lock().unwrap().extend(wrong);
            };
            let builder = std::thread::Builder::new().stack_size(64 << 20);
            builder.spawn_scoped(scope, work).unwrap();
        }
    });
    let found = found.into_inner().unwrap();
    let shown = &found[..found.len().min(200)];
    assert!(found.is_empty(), "{}\n{}", found.len(), shown.join("\n"));
}

/// 조각마다 한꺼번에, 뒤에서부터, 앞에서부터 한 글자씩 지우고 되돌린 뒤 다시 지운다. 마지막에는 모든 조각을 지운다.
fn erase_pieces(
    name: &str,
    mut text: SplitText,
    pieces: &[(usize, std::ops::Range<usize>)],
    steps: &[&[(usize, bool)]],
) -> Vec<String> {
    let mut found = Vec::new();
    let letters = text.letters.clone();
    let whole = text.history();
    let undo = text.core.save_snapshot_native();
    for (line, at) in pieces {
        let back: Vec<_> = at.clone().rev().map(|i| i..i + 1).collect();
        let front = vec![at.start..at.start + 1; at.len()];
        let mut left = Vec::new();
        for (way, cuts) in [
            ("한꺼번에", vec![at.clone()]),
            ("뒤에서", back),
            ("앞에서", front),
        ] {
            let name = format!("{name} {line}째 {at:?} {way}");
            let erased = (cuts.into_iter()).try_for_each(|cut| text.erase(*line, cut));
            if let Err(why) = erased {
                found.push(format!("{name} {why}"));
            }
            text.check(&name, steps, &mut found);
            left.push(text.history());
            text.core.restore_snapshot_native(undo).unwrap();
            text.letters.clone_from(&letters);
            if text.history() != whole {
                found.push(format!("{name} 되돌린 기록"));
            }
        }
        if left.iter().any(|history| *history != left[0]) {
            found.push(format!(
                "{name} {line}째 지운 방법마다 기록이 다르다 {left:?}"
            ));
        }
    }
    for (line, at) in pieces.iter().rev() {
        if let Err(why) = text.erase(*line, at.clone()) {
            found.push(format!("{name} 모두 {why}"));
        }
    }
    text.check(&format!("{name} 모두"), steps, &mut found);
    let own = |c: &Typed| c.1 == Some(0);
    if text.letters.iter().any(own) != number(&text.core.document, 0).is_some() {
        found.push(format!("{name} 모두 지운 뒤 남은 기록 {}", text.history()));
    }
    found
}

/// 자기가 넣은 글의 안, 전체, 한쪽, 둘레에 링크가 있어도 자기 글을 지우면 그 글만 사라지고 남은 글의 링크는 남는다.
#[test]
fn deleting_own_text_in_or_across_a_link_removes_only_that_text() {
    let mut wrong = Vec::new();
    for in_cell in [false, true] {
        // `가나ABCDEF다라`에서 링크를 거는 글자 범위
        for link in [2..8, 4..6, 2..5, 5..8, 1..9, 1..4, 6..9] {
            for cut in [None, Some(5)] {
                if cut.is_some_and(|at| link.start < at && at < link.end) {
                    continue;
                }
                let mut text = SplitText::typed(in_cell);
                text.link(link.clone());
                if let Some(at) = cut {
                    text.enter(0, at, 2);
                }
                let front = 2..cut.unwrap_or(8);
                let back = cut.map(|at| (1, 0..8 - at));
                for (line, own) in std::iter::once((0, front)).chain(back) {
                    // 한꺼번에, 뒤에서부터, 앞에서부터 모두 지운다.
                    let mut ways = vec![
                        vec![own.clone()],
                        own.clone().rev().map(|at| at..at + 1).collect(),
                        vec![own.start..own.start + 1; own.len()],
                    ];
                    if !in_cell {
                        let parts = own
                            .clone()
                            .flat_map(|start| (start + 1..=own.end).map(move |end| start..end));
                        ways.extend(parts.map(|part| vec![part]));
                    }
                    for (way, cuts) in ways.iter().enumerate() {
                        // 일부만 지우는 범위는 열린 문서, HWP, HWPX에서 번갈아 지운다.
                        let forms = if way < 3 { 0..3 } else { way % 3..way % 3 + 1 };
                        let name = format!("칸 {in_cell} 링크 {link:?} 나눔 {cut:?} {line}째");
                        wrong.extend(text.try_erase(&name, line, cuts, &link, forms));
                    }
                }
            }
        }
    }
    println!("답 {}", wrong.join("\n답 "));
    assert!(wrong.is_empty(), "{}", wrong.len());
}

/// 링크에 닿은 자기 글을 모두 지워도 같은 삽입에 든 각주나 수식은 삽입으로 남아, 거절하면 사라지고 수락하면 남는다.
#[test]
fn deleting_own_text_at_a_link_keeps_an_object_in_the_insertion_tracked() {
    let objects = |document: &Document| {
        let controls = document.sections[0]
            .paragraphs
            .iter()
            .flat_map(|p| &p.controls);
        controls
            .filter(|c| matches!(c, Control::Footnote(_) | Control::Equation(_)))
            .count()
    };
    // 처음 글, 넣을 자리와 글, 개체 자리, 개체까지 덮도록 고친 표지, 링크, 차례로 지울 글자, 남는 글
    let cases = [
        ("가라", 1, "나다마", 2, None, 1..2, vec![3, 2, 1], "가라"),
        ("가라", 1, "나다마", 2, None, 1..2, vec![2, 2, 1], "가라"),
        ("가라", 1, "나다마", 3, None, 3..4, vec![1, 1, 1], "가라"),
        ("가라", 1, "나다마", 2, None, 1..4, vec![3, 2, 1], "가라"),
        ("갇", 0, "개", 0, Some([0, 9]), 1..2, vec![0], "갇"),
        ("갇", 1, "개", 2, Some([1, 10]), 0..1, vec![1], "갇"),
    ];
    for (base, at, typed, object, marks, link, cuts, left) in cases {
        for equation in [false, true] {
            let name = format!("{base} {typed} {object} {link:?} {cuts:?} 수식 {equation}");
            let mut core = DocumentCore::new_empty();
            core.create_blank_document_native().unwrap();
            core.insert_text_native(0, 0, 0, base).unwrap();
            let edit = |core: &mut DocumentCore, from, to, text: &str| {
                core.record_text_edit(0, 0, &[], from, to, text, "사람0", WHEN, true)
            };
            edit(&mut core, at, at, typed).unwrap();
            let shift = core.document.sections[0].paragraphs[0].char_offsets[0];
            if equation {
                core.insert_equation_native(0, 0, object, "x", 1000, 0)
                    .unwrap();
            } else {
                core.insert_footnote_native(0, 0, object).unwrap();
            }
            if let Some(marks) = marks {
                let p = &mut core.document.sections[0].paragraphs[0];
                let items = &mut p.tracking.as_mut().unwrap().items;
                items
                    .iter_mut()
                    .zip(marks)
                    .for_each(|(item, at)| item.pos = shift + at);
            }
            core.insert_hyperlink_native(
                &HyperlinkTarget::body(0, 0),
                link.start,
                link.end,
                "https://example.com/",
            )
            .unwrap();
            for &cut in &cuts {
                edit(&mut core, cut, cut + 1, "")
                    .unwrap_or_else(|why| panic!("{name} {cut} {why}"));
            }
            let [hwp, hwpx] = saved(&core.document).map(|bytes| opened(&bytes));
            for (form, document) in [
                ("열린", core.document.clone()),
                ("HWP", hwp),
                ("HWPX", hwpx),
            ] {
                let name = format!("{name} {form}");
                assert_eq!(document.sections[0].paragraphs[0].text, left, "{name}");
                assert_eq!(objects(&document), 1, "{name}");
                let change = number(&document, 0).unwrap_or_else(|| panic!("{name} 기록 없음"));
                for accept in [false, true] {
                    let mut core = DocumentCore::new_empty();
                    core.set_document(document.clone());
                    core.decide_text_change(change, accept).unwrap();
                    assert_eq!(core.document.sections[0].paragraphs[0].text, left, "{name}");
                    assert_eq!(objects(&core.document), usize::from(accept), "{name}");
                    assert_eq!(number(&core.document, 0), None, "{name}");
                }
            }
        }
    }
}

/// 0번이 다시 나눈 문단에서 엔터까지 0번의 것이거나, 지우는 조각 안에 다른 사람의 표지가 있어도 앞 문단의 글이 남는다.
#[test]
fn deleting_a_piece_never_touches_the_paragraph_before_it() {
    for in_cell in [false, true] {
        // 표지가 없는 것, 1번이 E를 지운 것, 1번이 D 뒤에 `XY`를 넣은 것
        for edit in [None, Some(6..7), Some(6..6)] {
            let mut text = SplitText::typed(in_cell);
            if let Some(edit) = edit.clone() {
                text.edit(edit);
            }
            text.enter(0, 5, 0);
            let visible = |text: &SplitText, document: &Document| -> Vec<String> {
                let lines = lines(document, text.cell.is_some()).iter();
                lines.map(|p| p.text.clone()).collect()
            };
            let mut line = visible(&text, &text.core.document)[1].clone();
            let undo = text.core.save_snapshot_native();
            let before = text.history();
            while let Some(at) = line.chars().position(|c| c.is_ascii_uppercase()) {
                text.record(1, at..at + 1, "", 0).unwrap();
                line.remove(line.char_indices().nth(at).unwrap().0);
                let want = ["가나ABC".to_string(), line.clone()];
                let document = &text.core.document;
                assert_eq!(visible(&text, document), want, "{in_cell} {edit:?}");
                for bytes in saved(document) {
                    assert_eq!(visible(&text, &opened(&bytes)), want, "{in_cell} {edit:?}");
                }
            }
            text.core.restore_snapshot_native(undo).unwrap();
            assert_eq!(text.history(), before);
        }
    }
}
