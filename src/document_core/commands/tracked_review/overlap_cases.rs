//! 필드·문단 끝에 겹친 변경을 결정하는 시험. 저장 순서의 칸(글자, 필드 표지, 문단 끝)마다 덮은 변경을 따로 셈해 둔 답과
//! 견준다. 결정할 때마다 열린 문서와 HWP·HWPX로 저장해 다시 연 문서의 글, 글자 모양, 필드를 모두 본다.
use super::*;
use crate::document_core::hyperlink::HyperlinkTarget;
use crate::document_core::queries::BookmarkPlace;
use crate::model::control::FieldType;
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
    left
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
    let mut halves = 0;
    for (index, kind) in case.fields.iter().enumerate() {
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
        // 덮은 글이 모두 사라진 변경은 기록도 없다.
        return match state.iter().any(covers) {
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
