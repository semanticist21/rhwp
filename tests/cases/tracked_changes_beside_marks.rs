//! 메모·책갈피·링크·제목 차례 표시와 닿은 변경 기록을 거절하면 글과 표지가 기록하기 전으로 돌아온다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::queries::BookmarkPlace;
use rhwp::document_core::DocumentCore;
use rhwp::model::control::{Control, FieldType};
use rhwp::model::track_change;

const DATE: &str = "2026-12-24T06:15:00Z";
const TEXT: &str = "가나다라마바사아";

fn blank(text: &str) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, text).unwrap();
    core
}

fn mark(core: &mut DocumentCore, kind: &str, from: usize, to: usize) {
    if kind == "메모" {
        core.insert_memo_at(0, 0, from, to, "저자", "메모").unwrap();
    } else {
        let place = BookmarkPlace {
            section: 0,
            para: 0,
            cell_path: vec![],
            header_footer: None,
        };
        let name = format!("표{from}");
        core.add_block_bookmark_native(&place, from, 0, to, &name)
            .unwrap();
    }
}

/// 문단마다 글과 제목 차례 표시, (필드 종류, 시작, 끝)들.
#[allow(clippy::type_complexity)]
fn state(core: &DocumentCore) -> Vec<(String, Vec<usize>, Vec<(bool, usize, usize)>)> {
    let paragraphs = core.document().sections[0].paragraphs.iter();
    paragraphs
        .map(|p| {
            let mut fields: Vec<_> = (p.field_ranges.iter())
                .map(|range| {
                    let Control::Field(field) = &p.controls[range.control_idx] else {
                        panic!("필드")
                    };
                    let bookmark = field.field_type == FieldType::Bookmark;
                    (bookmark, range.start_char_idx, range.end_char_idx)
                })
                .collect();
            fields.sort_unstable();
            let titles = p.title_marks.iter().map(|mark| mark.char_idx).collect();
            (p.text.clone(), titles, fields)
        })
        .collect()
}

fn record(core: &mut DocumentCore, from: usize, to: usize, text: &str) {
    core.record_text_edit(0, 0, &[], from, to, text, "박", DATE, true)
        .unwrap();
}

/// 화면과 HWP·HWPX로 저장해 다시 연 문서에서 모든 기록을 처리한 결과가 `want`와 같은지 본다.
fn decide_everywhere(
    core: DocumentCore,
    accept: bool,
    want: &[(String, Vec<usize>, Vec<(bool, usize, usize)>)],
    case: &str,
    wrong: &mut Vec<String>,
) {
    let files = [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ];
    let opened = files.map(|(name, bytes)| (name, DocumentCore::from_bytes(&bytes).unwrap()));
    for (name, mut core) in opened.into_iter().chain([("화면", core)]) {
        while track_change::change_records(&core.document().doc_info).count() > 0 {
            if let Err(error) = core.decide_text_change(1, accept) {
                wrong.push(format!("{case} {name} 수락 {accept}: {error}"));
                break;
            }
        }
        if state(&core) != want {
            wrong.push(format!(
                "{case} {name} 수락 {accept}: {:?} != {want:?}",
                state(&core)
            ));
        }
    }
}

/// 겹친 표지 안의 글을 지웠다 되살리면 안쪽 표지와 바깥 표지가 닫히는 순서까지 돌아온다.
#[test]
fn text_deleted_between_nested_marks_comes_back_in_its_place() {
    let mut wrong = Vec::new();
    for (inner, outer) in [("책갈피", "책갈피"), ("책갈피", "메모"), ("메모", "책갈피")]
    {
        for (inner_at, outer_at) in [((2, 4), (1, 6)), ((2, 4), (2, 6))] {
            for from in 0..TEXT.chars().count() {
                for to in from + 1..=TEXT.chars().count() {
                    // 표지를 가르는 범위는 앱이 표지에서 나누어 기록한다.
                    let cuts = |at: usize| from < at && at < to;
                    if [inner_at.0, inner_at.1, outer_at.0, outer_at.1]
                        .into_iter()
                        .any(cuts)
                    {
                        continue;
                    }
                    let mut core = blank(TEXT);
                    mark(&mut core, inner, inner_at.0, inner_at.1);
                    mark(&mut core, outer, outer_at.0, outer_at.1);
                    let original = state(&core);
                    record(&mut core, from, to, "");
                    let case =
                        format!("{inner}{inner_at:?} in {outer}{outer_at:?} 지움 {from}..{to}");
                    decide_everywhere(core, false, &original, &case, &mut wrong);
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}개\n{}", wrong.len(), wrong.join("\n"));
}

/// 넣은 글에 메모나 책갈피를 달아도 그 삽입을 거절하고 수락할 수 있다. 시작이나 끝 표지가 넣은 글 안에 든 필드는 글을
/// 지울 때처럼 함께 사라진다. 삽입이 시작하는 자리에서 여는 메모는 삽입 밖에, 책갈피는 안에 놓인다(한컴 2024
/// c3m-3·c3-3). 삽입에 닿기만 한 필드는 남는다.
#[test]
fn a_mark_over_recorded_text_does_not_block_the_decision() {
    let mut wrong = Vec::new();
    // `가나다라마바` 가운데 2..4(`다라`)를 넣었다.
    let (from, to) = (2, 4);
    for kind in ["메모", "책갈피"] {
        for start in 0..6 {
            for end in start + 1..=6 {
                let mut core = blank("가나마바");
                record(&mut core, from, from, "다라");
                mark(&mut core, kind, start, end);
                let case = format!("{kind} {start}..{end}");
                let accepted = state(&core);
                let left = |at: usize| at.min(from) + at.saturating_sub(to);
                let opens_inside = (from..to).contains(&start) && (kind != "메모" || start > from);
                let closes_inside = from < end && end < to;
                let span = (kind != "메모", left(start), left(end));
                let stays = !opens_inside && !closes_inside;
                let rejected = vec![(
                    "가나마바".to_string(),
                    vec![],
                    stays.then_some(span).into_iter().collect(),
                )];
                let copy = DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap();
                decide_everywhere(core, false, &rejected, &case, &mut wrong);
                decide_everywhere(copy, true, &accepted, &case, &mut wrong);
            }
        }
    }
    assert!(wrong.is_empty(), "{}개\n{}", wrong.len(), wrong.join("\n"));
}

/// 제목 차례 표시와 닿지 않은 글은 지우거나 바꿔도 거절하면 돌아오고, 표시는 제자리에 남는다.
#[test]
fn text_away_from_a_title_mark_can_be_deleted_and_replaced() {
    let mut wrong = Vec::new();
    let text = "가나다라마";
    let length = text.chars().count();
    for title in [0, 2, length] {
        for from in 0..length {
            for to in from + 1..=length {
                if (from..=to).contains(&title) {
                    continue;
                }
                for typed in ["", "새글"] {
                    let mut core = blank(text);
                    assert!(core.insert_title_mark_native(0, 0, title, false).unwrap());
                    let original = state(&core);
                    record(&mut core, from, to, typed);
                    let case = format!("표시 {title} 고침 {from}..{to} {typed:?}");
                    let accepted = state(&core);
                    let copy =
                        DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap();
                    decide_everywhere(core, false, &original, &case, &mut wrong);
                    decide_everywhere(copy, true, &accepted, &case, &mut wrong);
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}개\n{}", wrong.len(), wrong.join("\n"));
}

/// 제목 차례 표시가 있는 문단 끝에서 Enter로 나눈 기록도 거절하면 다시 이어진다.
#[test]
fn a_paragraph_split_after_a_title_mark_can_be_rejected() {
    let mut wrong = Vec::new();
    for title in [0, 2, 4] {
        for at in [4, 3] {
            let mut core = blank("가나다라");
            assert!(core.insert_title_mark_native(0, 0, title, false).unwrap());
            let original = state(&core);
            core.split_paragraph_native(0, 0, at, None).unwrap();
            core.record_paragraph_boundary(0, 0, &[], at, None, "박", DATE)
                .unwrap();
            let case = format!("표시 {title} 나눔 {at}");
            decide_everywhere(core, false, &original, &case, &mut wrong);
        }
    }
    assert!(wrong.is_empty(), "{}개\n{}", wrong.len(), wrong.join("\n"));
}

/// 고른 글에 든 글자처럼 놓은 그림은 본문에서도 저장한 뒤 거절하면 돌아온다.
#[test]
fn a_body_picture_deleted_with_text_comes_back_after_a_save() {
    let picture: &[u8] = include_bytes!("../../assets/logo/logo-16.png");
    for (from, to) in [(1, 4), (2, 3), (1, 2)] {
        let mut core = blank("가나다라");
        core.insert_picture_native(
            0,
            0,
            2,
            &[],
            picture,
            1000,
            1000,
            16,
            16,
            "png",
            "",
            None,
            None,
        )
        .unwrap();
        let paragraphs = &core.document().sections[0].paragraphs;
        let is_picture = |control: &Control| matches!(control, Control::Picture(_));
        let para = (paragraphs.iter())
            .position(|p| p.controls.iter().any(is_picture))
            .unwrap();
        let control = paragraphs[para].controls.iter().position(is_picture);
        core.set_picture_properties_native(0, para, control.unwrap(), r#"{"treatAsChar":true}"#)
            .unwrap();
        while core.document().sections[0].paragraphs.len() > 1 {
            core.merge_paragraph_native(0, 1).unwrap();
        }
        let shown = |core: &DocumentCore| {
            let para = &core.document().sections[0].paragraphs[0];
            let sizes: Vec<_> = (para.controls.iter())
                .filter_map(|control| match control {
                    Control::Picture(picture) => {
                        let id = usize::from(picture.image_attr.bin_data_id);
                        let content = core.document().bin_data_content.get(id.checked_sub(1)?)?;
                        Some(content.data.load().len())
                    }
                    _ => None,
                })
                .collect();
            (para.text.clone(), sizes)
        };
        let original = shown(&core);
        assert_eq!(original.1, [picture.len()]);
        core.record_text_edit_at(
            0,
            0,
            &[],
            from,
            to,
            "",
            "박",
            DATE,
            true,
            [Some(false), Some(true)],
        )
        .unwrap();
        assert!(shown(&core).1.is_empty(), "{from}..{to}");
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let mut core = DocumentCore::from_bytes(&bytes).unwrap();
            core.decide_text_change(1, false).unwrap();
            assert_eq!(shown(&core), original, "{from}..{to}");
        }
    }
}

/// 메모 안에 넣은 누름틀은 뒤 글을 지워 메모와 같은 자리에서 끝나도 메모 안에서 닫힌다.
#[test]
fn a_field_put_into_a_memo_still_closes_inside_it() {
    let mut core = blank(TEXT);
    mark(&mut core, "메모", 1, 6);
    let field = core
        .insert_click_here_field_at(0, 0, 3, "안내", "", "이름", true)
        .unwrap();
    let field: serde_json::Value = serde_json::from_str(&field).unwrap();
    core.set_field_value_by_id(field["fieldId"].as_u64().unwrap() as u32, "값")
        .unwrap();
    core.delete_text_native(0, 0, 4, 3).unwrap();
    let shown = state(&core);
    assert_eq!(shown[0].2, [(false, 1, 4), (false, 3, 4)]);
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        assert_eq!(state(&DocumentCore::from_bytes(&bytes).unwrap()), shown);
    }
}
