//! 저장 줄이 없는 문단(다시 연 HWPX에서 글자처럼 취급한 그림 등) 가까이를 고친 모습은 저장한 적 없는 문서를 똑같이
//! 고친 모습과 같다. 고친 뒤 저장했다가 다시 열어도 같다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::wasm_api::HwpDocument;

const PNG: &[u8] = include_bytes!("../../assets/logo/logo-32.png");
/// 고치는 문단.
const EDITED: usize = 4;
/// 둘째 쪽까지 이어지는 문단 수.
const COUNT: usize = 60;
const LINES: [usize; 4] = [1, 2, 3, 5];

/// 문단마다 첫 글자의 쪽과 세로 자리(px).
fn layout(doc: &HwpDocument) -> Vec<(u64, f64)> {
    (0..doc.document().sections[0].paragraphs.len())
        .map(|para| {
            let rect = doc.get_cursor_rect_native(0, para, 0).unwrap();
            let rect: serde_json::Value = serde_json::from_str(&rect).unwrap();
            (
                rect["pageIndex"].as_u64().unwrap(),
                rect["y"].as_f64().unwrap(),
            )
        })
        .collect()
}

/// 저장한 적 없는 문서. 고치는 문단은 `lines`줄이고, `picture` 문단에는 글자처럼 취급한 그림만 있다.
fn fresh(lines: usize, picture: Option<usize>) -> HwpDocument {
    let mut doc = HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    for para in 0..COUNT {
        if picture != Some(para) {
            doc.insert_text_native(0, para, 0, "가나").unwrap();
        }
        if para + 1 < COUNT {
            let end = if picture == Some(para) { 0 } else { 2 };
            doc.split_paragraph_native(0, para, end, None).unwrap();
        }
    }
    let count = |doc: &HwpDocument| {
        doc.document().sections[0].paragraphs[EDITED]
            .line_segs
            .len()
    };
    while count(&doc) < lines {
        doc.insert_text_native(0, EDITED, 0, "다라 마바사 ")
            .unwrap();
    }
    assert_eq!(count(&doc), lines);
    if let Some(para) = picture {
        doc.insert_picture_native(
            0,
            para,
            0,
            &[],
            PNG,
            7500,
            7500,
            32,
            32,
            "png",
            "",
            None,
            None,
        )
        .unwrap();
    }
    doc
}

/// 처음으로 어긋난 문단.
fn difference(found: &[(u64, f64)], want: &[(u64, f64)]) -> Option<String> {
    if found.len() != want.len() {
        return Some(format!("문단 {}개, 기대 {}개", found.len(), want.len()));
    }
    let at = found
        .iter()
        .zip(want)
        .position(|(a, b)| a.0 != b.0 || (a.1 - b.1).abs() > 1.0)?;
    Some(format!("문단 {at}: {:?}, 기대 {:?}", found[at], want[at]))
}

/// `unlined` 문단의 줄을 빼고 저장한 문서를 다시 열어 `edit`한 결과를, 저장한 적 없는 문서를 `edit`한 결과와 견준다.
fn compare(
    failures: &mut Vec<String>,
    name: &str,
    fresh: impl Fn() -> HwpDocument,
    unlined: &[usize],
    edit: impl Fn(&mut HwpDocument),
) {
    let mut want = fresh();
    let opened = layout(&want);
    edit(&mut want);
    let want = layout(&want);
    let mut source = fresh();
    for &para in unlined {
        source.document_mut().sections[0].paragraphs[para]
            .line_segs
            .clear();
    }
    for (format, bytes) in [
        ("HWP", source.export_hwp_with_adapter_snapshot().unwrap()),
        ("HWPX", source.export_hwpx_native().unwrap()),
    ] {
        let mut doc = HwpDocument::from_bytes(&bytes).unwrap();
        for &para in unlined {
            let paragraph = &doc.document().sections[0].paragraphs[para];
            assert!(paragraph.line_segs.is_empty(), "{name} {format} {para}");
        }
        assert_eq!(difference(&layout(&doc), &opened), None, "{name} {format}");
        edit(&mut doc);
        let saved = match format {
            "HWP" => doc.export_hwp_with_adapter_snapshot().unwrap(),
            _ => doc.export_hwpx_native().unwrap(),
        };
        let reopened = HwpDocument::from_bytes(&saved).unwrap();
        for (step, doc) in [("고친 뒤", &doc), ("저장한 뒤", &reopened)] {
            if let Some(difference) = difference(&layout(doc), &want) {
                failures.push(format!("{name} {format} {step}: {difference}"));
            }
        }
    }
}

/// 고치는 문단의 바로 아래와 바로 위에 그림을 두고, 줄 수마다 문단의 처음과 끝에서 고친다.
fn around_a_picture(edit: impl Fn(&mut HwpDocument, usize)) {
    let mut failures = Vec::new();
    for (side, picture) in [("그림 위", EDITED + 1), ("그림 아래", EDITED - 1)] {
        for lines in LINES {
            let fresh = || fresh(lines, Some(picture));
            let end = fresh().document().sections[0].paragraphs[EDITED]
                .text
                .chars()
                .count();
            for (place, offset) in [("처음", 0), ("끝", end)] {
                let name = format!("{side} {lines}줄 {place}");
                compare(&mut failures, &name, fresh, &[picture], |doc| {
                    edit(doc, offset)
                });
            }
        }
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}

#[test]
#[ignore = "저장 줄 없는 문단 아래의 자리는 wip/layout-readonly가 조판에서 정한다"]
fn enter_moves_the_text_below_by_one_line() {
    around_a_picture(|doc, offset| {
        doc.split_paragraph_native(0, EDITED, offset, None).unwrap();
    });
}

#[test]
#[ignore = "저장 줄 없는 문단 아래의 자리는 wip/layout-readonly가 조판에서 정한다"]
fn enter_and_backspace_three_times_leave_everything_in_place() {
    around_a_picture(|doc, offset| {
        for _ in 0..3 {
            doc.split_paragraph_native(0, EDITED, offset, None).unwrap();
            doc.merge_paragraph_native(0, EDITED + 1).unwrap();
        }
    });
}

/// 위에서 복사한 두 문단과 아래에서 복사한 두 문단을 붙인다.
#[test]
#[ignore = "저장 줄 없는 문단 아래의 자리는 wip/layout-readonly가 조판에서 정한다"]
fn pasting_two_paragraphs_moves_the_text_below_by_what_was_added() {
    for from in [0, COUNT - 3] {
        around_a_picture(|doc, offset| {
            doc.copy_selection_native(0, from, 0, from + 1, 2).unwrap();
            doc.paste_internal_native(0, EDITED, offset).unwrap();
        });
    }
}

#[test]
#[ignore = "저장 줄 없는 문단 아래의 자리는 wip/layout-readonly가 조판에서 정한다"]
fn typing_in_the_middle_of_three_unlined_paragraphs_keeps_the_page_starts() {
    let mut failures = Vec::new();
    for lines in LINES {
        let unlined = [EDITED - 1, EDITED, EDITED + 1];
        let name = format!("{lines}줄");
        compare(
            &mut failures,
            &name,
            || fresh(lines, None),
            &unlined,
            |doc| {
                doc.insert_text_native(0, EDITED, 1, "라").unwrap();
            },
        );
    }
    assert!(failures.is_empty(), "\n{}", failures.join("\n"));
}
