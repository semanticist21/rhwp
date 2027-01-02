//! 필드 표지와 개체가 있는 문단에서 추적하며 편집해도 자리의 차례가 그대로인지 보는 시험. 문단을 저장 순서의 자리(글자, 필드
//! 표지, 개체)와 자리마다 덮은 변경으로 펴서 견주고, 편집할 때마다 HWP와 HWPX로 저장해 다시 연 문서와도 견준다.
use super::overlap_cases::{opened, saved, Dice, WHEN};
use super::*;
use crate::document_core::hyperlink::HyperlinkTarget;
use crate::document_core::queries::BookmarkPlace;
use std::collections::BTreeSet;

/// 자리 하나의 이름과 그 자리를 덮은 변경(`+갑`, `-을`). 필드 표지는 `<L1`·`L1>`처럼 만든 차례를 붙인다.
type Token = (String, BTreeSet<String>);

fn change_name(info: &DocInfo, kind: u8, change: u32) -> String {
    let author = (tc::change_records(info).nth(change as usize - 1))
        .and_then(|r| tc::change_attrs_from_record(&r.data))
        .and_then(|a| tc::author_records(info).nth(usize::from(a.author_id) - 1))
        .and_then(|r| tc::author_from_record(&r.data))
        .map_or_else(|| "?".into(), |a| a.name);
    let sign = if kind == tc::INSERT { "+" } else { "-" };
    format!("{sign}{author}")
}

/// 숨은 원문까지 저장 순서로 편 자리들. `begun`에는 지나온 필드의 번호와 이름을 적어 다른 조각에서 닫는 끝 표지의 이름을 찾는다.
fn tokens(
    info: &DocInfo,
    p: &Paragraph,
    open: &mut Vec<(u8, u32)>,
    begun: &mut Vec<(u32, String)>,
) -> Vec<Token> {
    let field = |index: usize| {
        let Control::Field(field) = &p.controls[index] else {
            return "?".into();
        };
        let number = |text: &str| text.chars().find(char::is_ascii_digit).map(String::from);
        match field.field_type {
            FieldType::Hyperlink => format!("L{}", number(&field.command).unwrap_or_default()),
            FieldType::Bookmark => "B".into(),
            _ => "M".into(),
        }
    };
    let mut places: Vec<(u32, String)> = (p.text.chars().zip(&p.char_offsets))
        .map(|(c, &at)| (at, c.to_string()))
        .collect();
    for entry in p.stream_slots(&mut Vec::new()) {
        let name = match entry.slot {
            StreamSlot::Control(i) => match &p.controls[i] {
                Control::SectionDef(_) | Control::ColumnDef(_) => continue,
                Control::Field(f) => {
                    begun.push((f.field_id, field(i)));
                    format!("<{}", field(i))
                }
                Control::Footnote(_) => "{fn}".into(),
                Control::Equation(_) => "{eq}".into(),
                _ => "{?}".into(),
            },
            StreamSlot::FieldEnd(i) => format!("{}>", field(p.field_ranges[i].control_idx)),
            StreamSlot::OrphanEnd(i) => {
                // 조각을 펴며 만난 차례가 저장 순서와 다를 수 있어, 이름은 문단을 다 편 뒤에 붙인다.
                format!("#{}>", p.orphan_field_ends[i].begin_id_ref)
            }
            StreamSlot::TitleMark(_) => "?>".into(),
        };
        places.push((entry.pos, name));
    }
    places.sort_by_key(|place| place.0);
    let mut out = Vec::new();
    let mut items = p.tracking.iter().flat_map(|t| &t.items).peekable();
    let mut places = places.into_iter();
    loop {
        let place = places.next();
        while let Some(entry) = items.next_if(|e| place.as_ref().is_none_or(|p| e.pos <= p.0)) {
            match &entry.item {
                TrackedItem::Begin { kind, change, .. } => open.push((*kind, *change)),
                TrackedItem::End { kind, change, .. } => {
                    let at = open.iter().rposition(|key| *key == (*kind, *change));
                    open.remove(at.expect("짝 없는 끝 표지"));
                }
                TrackedItem::Hidden(fragment) => out.extend(tokens(info, fragment, open, begun)),
                TrackedItem::Break(_) => out.push(("¶".into(), BTreeSet::new())),
            }
        }
        let Some((_, name)) = place else { break };
        let covers = open
            .iter()
            .map(|&(kind, change)| change_name(info, kind, change));
        out.push((name, covers.collect()));
    }
    out
}

fn read(document: &Document) -> Vec<Token> {
    let p = &document.sections[0].paragraphs[1];
    assert_eq!(p.stream_disagreement(), None);
    assert_eq!(p.char_count, p.stream_len() + 1, "{}", p.text);
    let mut open = Vec::new();
    let mut begun = Vec::new();
    let mut found = tokens(&document.doc_info, p, &mut open, &mut begun);
    for (name, _) in &mut found {
        if let Some(id) = name.strip_prefix('#').and_then(|n| n.strip_suffix('>')) {
            let own = begun.iter().find(|(begin, _)| begin.to_string() == id);
            *name = format!("{}>", own.map_or("?", |(_, name)| name));
        }
    }
    assert!(open.is_empty(), "닫지 않은 변경 {open:?}");
    found
}

/// 덮은 변경이 바뀌는 자리마다 `«»` 안에 적은 줄.
fn line(tokens: &[Token]) -> String {
    let mut text = String::new();
    let mut now = BTreeSet::new();
    for (name, covers) in tokens {
        if *covers != now {
            let names: Vec<&str> = covers.iter().map(String::as_str).collect();
            text += &format!("«{}»", names.join(" "));
            now.clone_from(covers);
        }
        text += name;
    }
    if !now.is_empty() {
        text += "«»";
    }
    text
}

/// 둘째 문단만 고치는 문서.
#[derive(Clone)]
struct Doc(Document);

impl Doc {
    fn new(text: &str) -> Self {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, &format!("앞{text}"))
            .unwrap();
        core.split_paragraph_native(0, 0, 1, None).unwrap();
        Self(core.document)
    }

    fn with<T>(&mut self, edit: impl FnOnce(&mut DocumentCore) -> T) -> T {
        let mut core = DocumentCore::new_empty();
        core.set_document(self.0.clone());
        let made = edit(&mut core);
        self.0 = core.document;
        made
    }

    /// `at`에 넣거나 `at`을 지운다. `after`는 새 글이 그 자리 개체의 뒤에 놓이는지다.
    fn edit(
        &mut self,
        who: &str,
        at: std::ops::Range<usize>,
        text: &str,
        after: Option<bool>,
    ) -> Result<(), HwpError> {
        self.with(|core| {
            core.record_text_edit_at(
                0,
                1,
                &[],
                at.start,
                at.end,
                text,
                who,
                WHEN,
                true,
                if at.is_empty() { [after; 2] } else { [None; 2] },
            )
        })
    }

    /// `L`은 링크, `B`는 책갈피, `M`은 메모.
    fn field(&mut self, kind: char, at: std::ops::Range<usize>, number: usize) -> bool {
        self.with(|core| match kind {
            'L' => (core)
                .insert_hyperlink_native(
                    &HyperlinkTarget::body(0, 1),
                    at.start,
                    at.end,
                    &format!("https://a{number}.kr"),
                )
                .is_ok(),
            'B' => {
                let place = BookmarkPlace {
                    section: 0,
                    para: 1,
                    cell_path: Vec::new(),
                    header_footer: None,
                };
                (core.add_block_bookmark_native(&place, at.start, 1, at.end, "책"))
                    .is_ok_and(|made| made.contains("true"))
            }
            _ => core
                .insert_memo_at(0, 1, at.start, at.end, "정", "메모")
                .is_ok(),
        })
    }

    fn object(&mut self, at: usize, equation: bool) {
        self.with(|core| match equation {
            true => core.insert_equation_native(0, 1, at, "x", 1000, 0),
            false => core.insert_footnote_native(0, 1, at),
        })
        .unwrap();
    }

    /// 모든 변경을 차례로 수락하거나 거절한다.
    fn decide(&self, accept: bool) -> Result<Self, HwpError> {
        let mut doc = self.clone();
        while tc::change_records(&doc.0.doc_info).count() > 0 {
            doc.with(|core| core.decide_text_change(1, accept))?;
        }
        Ok(doc)
    }

    /// 열린 문서와 두 형식으로 다시 연 문서의 자리, 모두 수락한 자리, 모두 거절한 자리가 답과 같다.
    #[track_caller]
    fn shows(&self, now: &str, accepted: &str, rejected: &str) {
        assert_eq!(line(&read(&self.0)), now, "열린 문서");
        let [hwp, hwpx] = saved(&self.0).map(|bytes| Self(opened(&bytes)));
        for (form, doc) in [("열린", self), ("HWP", &hwp), ("HWPX", &hwpx)] {
            assert_eq!(line(&read(&doc.0)), now, "{form}");
            for (accept, want) in [(true, accepted), (false, rejected)] {
                let left = doc.decide(accept).unwrap();
                assert_eq!(line(&read(&left.0)), want, "{form} 수락 {accept}");
            }
        }
    }
}

/// 링크 끝에 닿은 자기 글을 지우면 앞의 각주나 수식은 삽입에 남고 링크도 제자리에 남는다(한컴 12.30 측정).
#[test]
// 범위 하나도 자르는 차례의 목록이다.
#[allow(clippy::single_range_in_vec_init)]
fn an_object_before_own_text_stays_in_the_insertion_and_the_link() {
    for (equation, object) in [(false, "{fn}"), (true, "{eq}")] {
        for (at, cuts) in [
            (4, vec![4..6]),
            (4, vec![5..6, 4..5]),
            (5, vec![5..6, 4..5]),
        ] {
            let mut doc = Doc::new("가나다라사");
            doc.edit("갑", 4..4, "마바", None).unwrap();
            assert!(doc.field('L', 0..6, 1));
            doc.object(at, equation);
            for cut in cuts {
                doc.edit("갑", cut, "", None).unwrap();
            }
            doc.shows(
                &format!("<L1가나다라«+갑»{object}«»L1>사"),
                &format!("<L1가나다라{object}L1>사"),
                "<L1가나다라L1>사",
            );
        }
    }
}

/// 고른 범위 안에 끝 표지가 든 링크는 사라지고, 범위 앞의 각주는 삽입에 남는다(한컴 12.30 측정).
#[test]
fn erasing_across_the_end_of_an_own_link_removes_the_link() {
    let mut doc = Doc::new("가라");
    doc.edit("갑", 1..1, "나다마바", None).unwrap();
    assert!(doc.field('L', 0..3, 1));
    doc.object(1, false);
    doc.edit("갑", 1..5, "", None).unwrap();
    doc.shows("가«+갑»{fn}«»라", "가{fn}라", "가라");
}

/// 자기 글과 원문을 함께 지우면 자기 글만 사라지고 원문은 삭제로 남으며, 둘레의 책갈피는 제자리를 지킨다(한컴 12.30 측정).
#[test]
fn erasing_own_and_original_text_keeps_the_field_around_them() {
    let made = |kind: char| {
        let mut doc = Doc::new("갇갎걍");
        doc.edit("갑", 0..0, "강개", None).unwrap();
        assert!(doc.field(kind, 0..4, 0));
        assert!(doc.field('L', 1..2, 1));
        doc
    };
    let mut doc = made('B');
    doc.edit("갑", 1..4, "", None).unwrap();
    doc.shows("«+갑»<B강«-갑»갇갎«»B>걍", "<B강B>걍", "갇갎걍");
    // 한 글자씩 지우면 링크의 표지가 범위 안에 들지 않는다.
    let mut doc = made('B');
    doc.edit("갑", 1..2, "", None).unwrap();
    doc.edit("갑", 1..3, "", None).unwrap();
    doc.shows("«+갑»<B강<L1L1>«-갑»갇갎«»B>걍", "<B강<L1L1>B>걍", "갇갎걍");
    let mut doc = made('M');
    doc.edit("갑", 1..4, "", None).unwrap();
    doc.shows("<M«+갑»강«-갑»갇갎«»M>걍", "<M강M>걍", "<M갇갎M>걍");
}

/// 지워서 숨은 링크도 거절하면 돌아오므로 새 링크는 그 번호를 다시 쓰지 않는다.
#[test]
fn a_new_link_does_not_take_the_number_of_a_hidden_one() {
    let mut doc = Doc::new("갇갎걍걎걏");
    assert!(doc.field('L', 1..2, 1));
    doc.edit("갑", 0..3, "", None).unwrap();
    assert!(doc.field('L', 0..1, 2));
    let left = doc.decide(false).unwrap();
    let ids: Vec<u32> = (left.0.sections[0].paragraphs[1].controls.iter())
        .filter_map(|c| match c {
            Control::Field(field) => Some(field.field_id),
            _ => None,
        })
        .collect();
    assert_eq!(ids.len(), 2);
    assert_ne!(ids[0], ids[1]);
}

/// 원문 사이에 넣은 자기 글까지 한 번에 지우면 남는 삭제는 한 기록이라 한 번에 수락하고 거절한다.
#[test]
fn one_deletion_over_own_text_is_one_record() {
    let mut doc = Doc::new("갇갎걍걎");
    doc.edit("갑", 2..2, "강", None).unwrap();
    doc.edit("갑", 1..4, "", None).unwrap();
    assert_eq!(tc::change_records(&doc.0.doc_info).count(), 1);
    doc.shows("갇«-갑»갎걍«»걎", "갇걎", "갇갎걍걎");
}

/// 문단 처음에 친 글은 그 자리의 링크와 각주보다 앞에, 같은 삽입 안에 놓인다(한컴 12.30 측정).
#[test]
fn typing_before_an_emptied_link_joins_the_same_insertion() {
    for side in [None, Some(false)] {
        let mut doc = Doc::new("갇갎");
        doc.edit("갑", 0..0, "강", None).unwrap();
        assert!(doc.field('L', 0..1, 1));
        doc.object(0, false);
        doc.edit("갑", 0..1, "", None).unwrap();
        doc.shows("«+갑»<L1{fn}L1>«»갇갎", "<L1{fn}L1>갇갎", "갇갎");
        doc.edit("갑", 0..0, "갣갪", side).unwrap();
        doc.shows("«+갑»갣갪<L1{fn}L1>«»갇갎", "갣갪<L1{fn}L1>갇갎", "갇갎");
    }
}

/// 글을 모두 지운 링크는 기록하든 하지 않든 비어서 남는다(한컴 12.30 측정).
#[test]
// 범위 하나도 자르는 차례의 목록이다.
#[allow(clippy::single_range_in_vec_init)]
fn an_emptied_link_stays() {
    for cuts in [vec![1..3], vec![2..3, 1..2]] {
        let mut doc = Doc::new("가라");
        doc.edit("갑", 1..1, "강개", None).unwrap();
        assert!(doc.field('L', 1..3, 1));
        for cut in &cuts {
            doc.edit("갑", cut.clone(), "", None).unwrap();
        }
        doc.shows("가«+갑»<L1L1>«»라", "가<L1L1>라", "가라");
        let mut doc = Doc::new("가강개라");
        assert!(doc.field('L', 1..3, 1));
        for cut in cuts {
            doc.with(|core| core.delete_text_native(0, 1, cut.start, cut.len()))
                .unwrap();
        }
        doc.shows("가<L1L1>라", "가<L1L1>라", "가<L1L1>라");
    }
}

fn letters(tokens: &[Token]) -> Vec<usize> {
    let shown = tokens.iter().enumerate();
    shown
        .filter(|(_, (name, covers))| {
            name.chars().all(|c| ('가'..='힣').contains(&c))
                && !covers.iter().any(|c| c.starts_with('-'))
        })
        .map(|(at, _)| at)
        .collect()
}

/// 지운 뒤에 있어야 할 자리. 고른 글자 사이의 개체와 표지는 지워지거나 삭제에 덮일 수 있어 `None`이다.
fn erased(before: &[Token], span: (usize, usize), who: &str) -> Vec<Option<Token>> {
    let shown: BTreeSet<usize> = letters(before).into_iter().collect();
    let mut out = Vec::new();
    for (at, (name, covers)) in before.iter().enumerate() {
        let mut token = (name.clone(), covers.clone());
        if at < span.0 || at > span.1 {
            out.push(Some(token));
        } else if shown.contains(&at) {
            if !covers.contains(&format!("+{who}")) {
                token.1.insert(format!("-{who}"));
                out.push(Some(token));
            }
        } else if name.chars().all(|c| ('가'..='힣').contains(&c)) {
            out.push(Some(token));
        }
    }
    out
}

fn random_edits(seed: u64) -> Result<Vec<String>, String> {
    let mut dice = Dice(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1);
    for _ in 0..8 {
        dice.roll(2);
    }
    let mut syllables = (0..).map(|i| char::from_u32('가' as u32 + i * 5).unwrap());
    let base: String = syllables.by_ref().take(3 + dice.roll(4)).collect();
    let mut doc = Doc::new(&base);
    let mut log = vec![base];
    let (mut links, mut marked, mut refused) = (0, false, Vec::new());
    for _ in 0..4 + dice.roll(8) {
        let before = read(&doc.0);
        let count = letters(&before).len();
        let who = ["갑", "갑", "갑", "을"][dice.roll(4)];
        let from = dice.roll(count + 1);
        let to = (from + 1 + dice.roll(4)).min(count);
        let kind = dice.roll(8);
        let done = match kind {
            0..=2 => {
                let text: String = syllables.by_ref().take(1 + dice.roll(3)).collect();
                let side = [None, Some(false), Some(true)][dice.roll(3)];
                log.push(format!("{who} {from} {side:?} 입력 {text}"));
                doc.edit(who, from..from, &text, side).map(|()| {
                    let new = |name: &String| text.contains(name.as_str());
                    let found = read(&doc.0);
                    let own = format!("+{who}");
                    let typed = found.iter().filter(|(name, _)| new(name));
                    let typed: String = (typed.filter(|(_, covers)| covers.contains(&own)))
                        .map(|(name, _)| name.as_str())
                        .collect();
                    let left: Vec<Token> =
                        found.into_iter().filter(|(name, _)| !new(name)).collect();
                    typed == text && left == before
                })
            }
            3..=5 if from < to => {
                log.push(format!("{who} {from}..{to} 지움"));
                let shown = letters(&before);
                let span = (shown[from], shown[to - 1]);
                doc.edit(who, from..to, "", None).map(|()| {
                    let found = read(&doc.0);
                    // 표지가 고른 글자 사이에 든 링크, 책갈피, 메모는 두 표지가 함께 사라지거나 삭제에 덮인다.
                    let across: Vec<String> = (before[span.0..=span.1].iter())
                        .filter(|(name, covers)| {
                            name.contains(['L', 'B', 'M'])
                                && !covers.iter().any(|c| c.starts_with('-'))
                        })
                        .map(|(name, _)| name.trim_matches(['<', '>']).to_string())
                        .collect();
                    let left = (found.iter()).any(|(name, covers)| {
                        across.contains(&name.trim_matches(['<', '>']).into())
                            && !covers.contains(&format!("-{who}"))
                    });
                    let gone = |name: &str| across.contains(&name.trim_matches(['<', '>']).into());
                    let want: Vec<Token> = (erased(&before, span, who).into_iter().flatten())
                        .filter(|(name, _)| !gone(name))
                        .collect();
                    // 고른 글자 사이의 개체와 표지를 뺀 자리들이 차례까지 같아야 한다.
                    let mut rest = found.iter();
                    !left && want.iter().all(|token| rest.any(|found| found == token))
                })
            }
            6 if from < to => {
                let field = ['L', 'L', 'B', 'M'][dice.roll(4)];
                if field != 'L' && std::mem::replace(&mut marked, true) {
                    continue;
                }
                links += 1;
                let made = links < 10 && doc.field(field, from..to, links);
                log.push(format!("{field}{links} {from}..{to} {made}"));
                Ok(true)
            }
            7 => {
                let equation = dice.roll(2) == 0;
                log.push(format!("{from} 개체 {equation}"));
                doc.object(from, equation);
                Ok(true)
            }
            _ => continue,
        };
        let fail = |why: &str, now: &Document| {
            Err(format!(
                "{why} | {} | {} | {}",
                log.join(", "),
                line(&before),
                line(&read(now))
            ))
        };
        match done {
            Ok(true) => {}
            Ok(false) => return fail("차례가 바뀌었다", &doc.0),
            Err(_) if read(&doc.0) == before => {
                let edit = log.last().unwrap();
                refused.push(format!("{seed} {edit} | {}", line(&before)));
            }
            Err(_) => return fail("거절한 편집이 문단을 바꿨다", &doc.0),
        }
        let now = read(&doc.0);
        for (form, bytes) in ["HWP", "HWPX"].iter().zip(saved(&doc.0)) {
            let again = opened(&bytes);
            if read(&again) != now {
                return fail(&format!("{form} {}", line(&read(&again))), &doc.0);
            }
        }
        // 다음 편집은 열린 문서나 다시 연 문서에서 한다.
        match dice.roll(3) {
            0 => {}
            form => doc = Doc(opened(&saved(&doc.0)[form - 1])),
        }
    }
    let now = read(&doc.0);
    for accept in [true, false] {
        let Ok(left) = doc.decide(accept) else {
            return Err(format!(
                "결정 {accept} 거절됨 | {} | {}",
                log.join(", "),
                line(&now)
            ));
        };
        let sign = if accept { '-' } else { '+' };
        let gone = |covers: &BTreeSet<String>| covers.iter().any(|c| c.starts_with(sign));
        let bare = |name: &str| name.trim_matches(['<', '>']).to_string();
        let broken: BTreeSet<String> = (now.iter())
            .filter(|(name, covers)| name.contains(['<', '>']) && gone(covers))
            .map(|(name, _)| bare(name))
            .collect();
        let want: String = (now.iter())
            .filter(|(name, covers)| {
                !gone(covers) && !(name.contains(['<', '>']) && broken.contains(&bare(name)))
            })
            .map(|(name, _)| name.as_str())
            .collect();
        let found = line(&read(&left.0));
        if found != want {
            return Err(format!(
                "결정 {accept} {found} 답 {want} | {} | {}",
                log.join(", "),
                line(&now)
            ));
        }
    }
    Ok(refused)
}

/// 씨앗마다 글, 링크, 책갈피, 메모, 각주, 수식을 넣고 지운다. 고른 글자 밖의 자리는 차례와 덮은 변경이 그대로여야 한다.
#[test]
fn random_edits_keep_the_order_of_every_other_slot() {
    let number = |name: &str| std::env::var(name).ok().and_then(|v| v.parse::<u64>().ok());
    let from = number("TRACKED_SEED_FROM").unwrap_or(1);
    let until = from + number("TRACKED_SEEDS").unwrap_or(120);
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get() as u64);
    let next = std::sync::atomic::AtomicU64::new(from);
    let found = std::sync::Mutex::new((Vec::new(), Vec::new()));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            let work = || loop {
                let seed = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                if seed >= until {
                    return;
                }
                let ran = std::panic::catch_unwind(|| random_edits(seed));
                let ran = ran.unwrap_or_else(|_| Err("panic".into()));
                let mut found = found.lock().unwrap();
                match ran {
                    Ok(refused) => found.1.extend(refused),
                    Err(why) => found.0.push((seed, why)),
                }
            };
            let builder = std::thread::Builder::new().stack_size(64 << 20);
            builder.spawn_scoped(scope, work).unwrap();
        }
    });
    let (mut wrong, refused) = found.into_inner().unwrap();
    wrong.sort();
    println!(
        "답 거절한 편집 {}, 틀린 씨앗 {}",
        refused.len(),
        wrong.len()
    );
    for edit in refused.iter().take(60) {
        println!("답 거절 {edit}");
    }
    for (seed, why) in wrong.iter().take(80) {
        println!("답 {seed} {why}");
    }
    assert!(wrong.is_empty(), "{}", wrong.len());
}
