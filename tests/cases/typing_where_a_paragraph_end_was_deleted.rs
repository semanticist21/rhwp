//! 글과 문단 끝을 지운 기록이 있는 자리에 친 글은 저장해 다시 열어도 남는다. 다시 연 문서는 지운 문단 끝을 원문 조각에
//! 담는데, 친 글이 그 조각과 뒤 문단 머리 사이에 놓이면 HWP에서는 지운 글에 들어가 사라진다.
use rhwp::document_core::DocumentCore;
use rhwp::model::paragraph::Paragraph;
use rhwp::model::track_change::{self, TrackedItem};

const DATE: &str = "2026-12-24T07:00:00Z";
const AUTHOR: &str = "김";

type Edit = fn(&mut DocumentCore);

fn texts(core: &DocumentCore) -> Vec<String> {
    (core.document().sections[0].paragraphs.iter())
        .map(|para| para.text.clone())
        .collect()
}

fn reopened(core: &mut DocumentCore, format: usize) -> DocumentCore {
    let bytes = match format {
        0 => core.export_hwp_native(),
        _ => core.export_hwpx_native(),
    };
    DocumentCore::from_bytes(&bytes.unwrap()).unwrap()
}

/// 보이는 글과, 모두 받거나 거절한 글.
fn outcome(core: &mut DocumentCore) -> [Vec<String>; 3] {
    let shown = texts(core);
    let bytes = core.export_hwpx_native().unwrap();
    let [accepted, rejected] = [true, false].map(|accept| {
        let mut copy = DocumentCore::from_bytes(&bytes).unwrap();
        let count = track_change::change_records(&copy.document().doc_info).count();
        for id in (1..=count).rev() {
            copy.decide_text_change(id as u32, accept).unwrap();
        }
        texts(&copy)
    });
    [shown, accepted, rejected]
}

fn delete(core: &mut DocumentCore, para: usize, from: usize, to: usize) {
    core.record_text_edit(0, para, &[], from, to, "", AUTHOR, DATE, true)
        .unwrap();
}

/// 문단의 끝을 지운다.
fn join(core: &mut DocumentCore, para: usize) {
    let end = core.document().sections[0].paragraphs[para]
        .text
        .chars()
        .count();
    core.record_boundary_before_merge(0, para, &[], end, AUTHOR, DATE)
        .unwrap();
    core.merge_paragraph_native(0, para + 1).unwrap();
}

/// 글과 문단 끝을 한 변경으로 지운다. 한컴이 여러 문단을 골라 지운 기록이다.
fn delete_at_once(core: &mut DocumentCore) {
    delete(core, 0, 0, 2);
    join(core, 0);
    let para = &mut core.document_mut().sections[0].paragraphs[0];
    let items = &mut para.tracking.as_mut().unwrap().items;
    let end = items
        .iter()
        .position(|entry| matches!(entry.item, TrackedItem::End { paraend: true, .. }))
        .unwrap();
    items.drain(end - 1..=end);
    let TrackedItem::Hidden(original) = &mut items[end - 2].item else {
        panic!("{items:?}")
    };
    let marks = &mut original.tracking.as_mut().unwrap().items;
    let Some(TrackedItem::End { paraend, .. }) = marks.last_mut().map(|entry| &mut entry.item)
    else {
        panic!("{marks:?}")
    };
    *paraend = true;
    // 문단 끝만 가리키던 변경은 이제 없다.
    let records = &mut core.document_mut().doc_info.extra_records;
    let last = (records.iter()).rposition(|r| r.tag_id == rhwp::parser::tags::HWPTAG_TRACK_CHANGE);
    records.remove(last.unwrap());
}

/// (이름, 지우기, 글을 칠 자리)
const DELETIONS: [(&str, Edit, usize); 5] = [
    (
        "글과 끝",
        |core| {
            delete(core, 0, 0, 2);
            join(core, 0);
        },
        0,
    ),
    (
        "뒤 글자와 끝",
        |core| {
            delete(core, 0, 1, 2);
            join(core, 0);
        },
        1,
    ),
    ("끝", |core| join(core, 0), 2),
    (
        "두 문단",
        |core| {
            for para in [1, 0] {
                delete(core, para, 0, 2);
                join(core, para);
            }
        },
        0,
    ),
    ("한 변경으로", delete_at_once, 0),
];

/// (이름, 글 치기)
const TYPINGS: [(&str, fn(&mut DocumentCore, usize)); 3] = [
    ("기록", |core, at| {
        core.record_text_edit(0, 0, &[], at, at, "qw", AUTHOR, DATE, true)
            .unwrap();
    }),
    ("다른 사람", |core, at| {
        core.record_text_edit(0, 0, &[], at, at, "qw", "이", DATE, true)
            .unwrap();
    }),
    ("기록하지 않음", |core, at| {
        core.insert_text_native(0, 0, at, "qw").unwrap();
    }),
];

fn subject() -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    for (para, text) in ["가나", "라마", "바사"].iter().enumerate() {
        core.insert_text_native(0, para, 0, text).unwrap();
        if para < 2 {
            core.split_paragraph_native(0, para, 2, None).unwrap();
        }
    }
    core
}

#[test]
fn text_typed_where_a_paragraph_end_was_deleted_is_kept_by_both_formats() {
    let mut wrong = Vec::new();
    for (deletion, erase, at) in DELETIONS {
        for (typing, put) in TYPINGS {
            // 저장하지 않은 문서와 HWP·HWPX를 다시 연 문서에 친다.
            for source in 0..3 {
                let mut core = subject();
                erase(&mut core);
                if source > 0 {
                    core = reopened(&mut core, source - 1);
                }
                put(&mut core, at);
                let shown = texts(&core);
                if !shown[0].contains("qw") {
                    wrong.push(format!("{deletion} {typing} {source}: 친 글 {shown:?}"));
                }
                let wanted = outcome(&mut core);
                // 지운 글을 되살리면 처음 글에 친 글만 더해진다.
                let mut rejected = wanted[2].join("/");
                if typing == "기록하지 않음" {
                    rejected = rejected.replace("qw", "");
                }
                if rejected != "가나/라마/바사" {
                    wrong.push(format!("{deletion} {typing} {source}: 거절 {rejected}"));
                }
                for format in 0..2 {
                    let mut again = reopened(&mut core, format);
                    let result = outcome(&mut again);
                    if result != wanted || result[0] != shown {
                        wrong.push(format!(
                            "{deletion} {typing} {source} -> {format}: {result:?}, 화면 {wanted:?}"
                        ));
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}

/// 저장하지 않은 문서와 다시 연 문서는 친 글을 같은 문단에 둔다.
#[test]
fn text_typed_after_reopening_goes_before_the_deleted_paragraph_end() {
    let hidden = |para: &Paragraph| {
        let items = &para.tracking.as_ref().unwrap().items;
        let typed = items
            .iter()
            .position(|entry| {
                matches!(entry.item, TrackedItem::Begin { kind, .. } if kind == track_change::INSERT)
            })
            .unwrap();
        items[..typed]
            .iter()
            .filter(|entry| matches!(entry.item, TrackedItem::Break(_)))
            .count()
    };
    for source in 0..3 {
        let mut core = subject();
        DELETIONS[0].1(&mut core);
        if source > 0 {
            core = reopened(&mut core, source - 1);
        }
        TYPINGS[0].1(&mut core, 0);
        assert_eq!(hidden(&core.document().sections[0].paragraphs[0]), 0);
    }
}
