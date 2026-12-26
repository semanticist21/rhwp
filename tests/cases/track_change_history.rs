//! 변경 추적 문서를 저장해도 기록·검토자가 그대로 남는다 (issue5169 대조군, HWP·HWPX).
//!
//! 한컴 2020 원본에는 기록 229개·검토자 4명이 있다. 종전에는 HWPX 저장이 둘을 모두 버렸다.

use std::collections::BTreeMap;
use std::io::{Cursor, Read};

use quick_xml::events::Event;
use quick_xml::Reader;
use rhwp::document_core::DocumentCore;
use rhwp::model::track_change;

const HWPX: &[u8] = include_bytes!(
    "../fixtures/issue5169_tracked_visibility/issue5169_viewtext_changetracking.hwpx"
);
/// 같은 문서의 한컴 HWP (README의 변환 원본).
const HWP: &[u8] = include_bytes!("../../samples/issue5169_viewtext_changetracking.hwp");

type Attrs = BTreeMap<String, String>;

fn entry(bytes: &[u8], path: &str) -> String {
    let mut zip = zip::ZipArchive::new(Cursor::new(bytes)).unwrap();
    let mut out = String::new();
    zip.by_name(path).unwrap().read_to_string(&mut out).unwrap();
    out
}

/// XML에서 `local` 요소들의 속성.
fn elements(xml: &str, local: &str) -> Vec<Attrs> {
    let mut reader = Reader::from_str(xml);
    let mut out = Vec::new();
    loop {
        match reader.read_event().unwrap() {
            Event::Start(e) | Event::Empty(e) if e.local_name().as_ref() == local => {
                out.push(
                    e.attributes()
                        .flatten()
                        .map(|a| {
                            (
                                a.key.local_name().as_ref().to_string(),
                                a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                                    .unwrap()
                                    .into_owned(),
                            )
                        })
                        .collect(),
                );
            }
            Event::Eof => break,
            _ => {}
        }
    }
    out
}

/// HWPX 머리의 기록·검토자.
fn header_history(hwpx: &[u8]) -> (Vec<Attrs>, Vec<Attrs>) {
    let header = entry(hwpx, "Contents/header.xml");
    (
        elements(&header, "trackChange"),
        elements(&header, "trackChangeAuthor"),
    )
}

/// 문서 모델의 기록·검토자를 HWPX 속성 모양으로.
fn model_history(core: &DocumentCore) -> (Vec<Attrs>, Vec<Attrs>) {
    let info = &core.document().doc_info;
    let changes = track_change::change_records(info)
        .enumerate()
        .map(|(i, r)| {
            let c = track_change::change_attrs_from_record(&r.data).unwrap();
            let mut attrs: Attrs = [
                ("type", c.kind),
                ("date", c.date),
                ("authorID", c.author_id.to_string()),
                ("hide", u8::from(c.hide).to_string()),
                ("id", (i + 1).to_string()),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect();
            if let Some(shape) = c.shape_id {
                let key = if attrs["type"] == "ParaShape" {
                    "parashapeID"
                } else {
                    "charshapeID"
                };
                attrs.insert(key.to_string(), shape.to_string());
            }
            attrs
        })
        .collect();
    let authors = track_change::author_records(info)
        .enumerate()
        .map(|(i, r)| {
            let a = track_change::author_from_record(&r.data).unwrap();
            [
                ("name", a.name),
                ("mark", u8::from(a.mark).to_string()),
                ("id", (i + 1).to_string()),
            ]
            .into_iter()
            .map(|(k, v)| (k.to_string(), v))
            .collect()
        })
        .collect();
    (changes, authors)
}

/// 구역 XML의 변경 추적 영역: (종류, 기록 번호, 문단 끝, 덮는 내용) 문서 순서대로.
/// 내용은 글자와 개체 요소 이름(`<tbl>`)과 문단 끝(`¶`)이다.
type Range = (String, String, String, String);

fn section_ranges(xml: &str) -> (Vec<Range>, Vec<(String, String)>, Vec<String>) {
    const SKIP: [&str; 8] = [
        "run",
        "t",
        "p",
        "linesegarray",
        "lineseg",
        "subList",
        "tr",
        "tc",
    ];
    let mut reader = Reader::from_str(xml);
    let mut stream = String::new();
    let mut open: Vec<(String, String, String, usize)> = Vec::new();
    let mut ranges: Vec<(usize, Range)> = Vec::new();
    // 글자 모양 변경 기록이 덮는 글: (기록 번호, 글) — 이웃한 같은 기록은 합친다.
    let mut char_changes: Vec<(String, String)> = Vec::new();
    let mut run_changes: Vec<String> = Vec::new();
    let mut para_changes = Vec::new();
    let mut in_t = 0usize;
    loop {
        let event = reader.read_event().unwrap();
        let (e, empty) = match &event {
            Event::Start(e) => (Some(e.clone()), false),
            Event::Empty(e) => (Some(e.clone()), true),
            _ => (None, false),
        };
        if let Some(e) = e {
            let name = e.local_name().as_ref().to_string();
            let attr = |key: &str| {
                e.attributes()
                    .flatten()
                    .find(|a| a.key.local_name().as_ref() == key)
                    .map(|a| {
                        a.normalized_value(quick_xml::XmlVersion::Implicit1_0)
                            .unwrap()
                            .into_owned()
                    })
                    .unwrap_or_default()
            };
            match name.as_str() {
                "insertBegin" | "deleteBegin" => open.push((
                    name[..6].to_string(),
                    attr("TcId"),
                    attr("Id"),
                    stream.len(),
                )),
                "insertEnd" | "deleteEnd" => {
                    let id = attr("Id");
                    if let Some(i) = open
                        .iter()
                        .rposition(|o| o.2 == id && name.starts_with(&o.0))
                    {
                        let (kind, tc, _, start) = open.remove(i);
                        ranges.push((
                            start,
                            (kind, tc, attr("paraend"), stream[start..].to_string()),
                        ));
                    }
                }
                "run" if !empty => run_changes.push(attr("charTcId")),
                "p" => {
                    let c = attr("paraTcId");
                    if !c.is_empty() && c != "0" {
                        para_changes.push(c);
                    }
                }
                _ if !SKIP.contains(&name.as_str()) => stream.push_str(&format!("<{name}>")),
                _ => {}
            }
            if name == "t" && !empty {
                in_t += 1;
            }
        }
        match &event {
            Event::Text(_) | Event::GeneralRef(_) if in_t > 0 => {
                let text = match &event {
                    Event::Text(t) => t.as_ref().to_string(),
                    Event::GeneralRef(r) => match r.as_ref() {
                        "apos" => "'".into(),
                        "quot" => "\"".into(),
                        "lt" => "<".into(),
                        "gt" => ">".into(),
                        "amp" => "&".into(),
                        _ => r
                            .resolve_char_ref()
                            .ok()
                            .flatten()
                            .unwrap_or('?')
                            .to_string(),
                    },
                    _ => unreachable!(),
                };
                stream.push_str(&text);
                let change = run_changes.last().cloned().unwrap_or_default();
                let change = if change == "0" { String::new() } else { change };
                match char_changes.last_mut() {
                    Some((c, t)) if *c == change => t.push_str(&text),
                    _ => char_changes.push((change, text)),
                }
            }
            Event::End(e) if e.local_name().as_ref() == "t" => in_t -= 1,
            Event::End(e) if e.local_name().as_ref() == "run" => {
                run_changes.pop();
            }
            Event::End(e) if e.local_name().as_ref() == "p" => stream.push('¶'),
            Event::Eof => break,
            _ => {}
        }
    }
    ranges.sort_by_key(|(start, _)| *start);
    (
        ranges.into_iter().map(|(_, r)| r).collect(),
        char_changes,
        para_changes,
    )
}

fn open(bytes: &[u8]) -> DocumentCore {
    DocumentCore::from_bytes(bytes).expect("문서를 연다")
}

#[test]
fn unchanged_hwpx_retains_stored_line_arrays_and_visible_pages() {
    let original = open(HWPX);
    let pages = |doc: &DocumentCore| {
        (0..doc.page_count())
            .map(|n| doc.extract_page_text_native(n).unwrap())
            .collect::<Vec<_>>()
    };
    let text = |doc: &DocumentCore| {
        doc.document().sections[0]
            .paragraphs
            .iter()
            .map(|p| p.text.clone())
            .collect::<Vec<_>>()
    };
    let expected = pages(&original);
    let paragraphs = text(&original);
    assert_eq!((paragraphs.len(), expected.len()), (99, 6));
    let mut file = original.export_hwpx_native().unwrap();
    for _ in 0..2 {
        let reopened = open(&file);
        assert_eq!(text(&reopened), paragraphs);
        assert_eq!(pages(&reopened), expected);
        file = reopened.export_hwpx_native().unwrap();
    }
}

#[test]
fn hwpx_history_is_kept_by_hwpx_and_hwp_save() {
    let original = header_history(HWPX);
    assert_eq!((original.0.len(), original.1.len()), (229, 4));
    let core = open(HWPX);
    assert_eq!(
        model_history(&core),
        original,
        "HWPX 머리를 모델에 그대로 싣는다"
    );

    let hwpx = core.export_hwpx_native().unwrap();
    assert_eq!(
        header_history(&hwpx),
        original,
        "HWPX 저장 뒤 기록·검토자가 같다"
    );
    assert_eq!(model_history(&open(&hwpx)), original);

    let hwp = core.export_hwp_native().unwrap();
    let reopened = open(&hwp);
    assert_eq!(
        model_history(&reopened),
        original,
        "HWP 저장 뒤 기록·검토자가 같다"
    );
    assert_ne!(
        reopened.document().header.flags & 0x4000,
        0,
        "변경 추적 문서 표시"
    );
}

/// 이 한컴 HWP 원본의 문단 모양 표에는 같은 문서의 한컴 HWPX보다 앞에 한 항목이 더 있다.
/// 두 원본을 비교할 때만 각 기록이 참조한 이전 모양의 값을 대조하고 그 표의 번호에 맞춘다.
fn hancom_binary_header() -> (Vec<Attrs>, Vec<Attrs>) {
    let (mut changes, authors) = header_history(HWPX);
    let binary = open(HWP);
    let xml = open(HWPX);
    for change in &mut changes {
        if let Some(id) = change.get_mut("parashapeID") {
            let index = id.parse::<usize>().unwrap();
            let previous = &xml.document().doc_info.para_shapes[index];
            let native = &binary.document().doc_info.para_shapes[index + 1];
            assert_eq!(previous.line_spacing, native.line_spacing);
            *id = (index + 1).to_string();
        }
    }
    (changes, authors)
}

#[test]
fn hwp_history_matches_the_hancom_hwpx_conversion() {
    let expected = hancom_binary_header();
    let core = open(HWP);
    assert_eq!(model_history(&core), expected);
    let hwpx = core.export_hwpx_native().unwrap();
    assert_eq!(header_history(&hwpx), expected);
    assert_eq!(
        model_history(&open(&core.export_hwp_native().unwrap())),
        expected
    );
}

/// 본문 최상위 문단 가운데 (이력 없는 글 문단, 숨은 조각 바로 앞 자리가 있는 글 문단).
/// 둘 다 컨트롤이 없어 글자 번호가 캐럿 자리와 같다.
fn edit_points(core: &DocumentCore) -> ((usize, usize), (usize, usize)) {
    use rhwp::model::track_change::TrackedItem;
    let paragraphs = &core.document().sections[0].paragraphs;
    let plain = paragraphs
        .iter()
        .position(|p| p.tracking.is_none() && p.controls.is_empty() && p.text.chars().count() > 4)
        .map(|i| (i, 2))
        .expect("이력 없는 글 문단");
    let tracked = paragraphs
        .iter()
        .enumerate()
        .filter(|(_, p)| p.controls.is_empty())
        .find_map(|(i, p)| {
            let t = p.tracking.as_deref()?;
            t.items.iter().find_map(|t| match t.item {
                TrackedItem::Hidden(_) if t.pos > 0 && (t.pos as usize) < p.char_offsets.len() => {
                    Some((i, p.char_offsets.partition_point(|&o| o < t.pos)))
                }
                _ => None,
            })
        })
        .expect("숨은 조각이 있는 글 문단");
    (plain, tracked)
}

/// 두 글자를 이력 없는 문단과, 숨은 삭제 내용 바로 앞 자리에 넣는다.
fn edit(core: &mut DocumentCore) {
    let ((plain, at), (tracked, before_hidden)) = edit_points(core);
    core.insert_text_native(0, plain, at, "가나").unwrap();
    core.insert_text_native(0, tracked, before_hidden, "다라")
        .unwrap();
}

fn section_text(bytes: &[u8]) -> String {
    entry(bytes, "Contents/section0.xml")
}

#[test]
fn edited_saves_keep_every_change_range_in_both_formats() {
    // HWPX 원본: 편집 뒤 HWPX·HWP 저장
    let mut core = open(HWPX);
    edit(&mut core);
    let hwpx = core.export_hwpx_native().unwrap();
    assert_edited_history(HWPX, &hwpx, "편집 뒤 HWPX 저장", false);
    let xml = section_text(&hwpx);
    assert!(
        xml.contains("가나") && xml.contains("다라"),
        "넣은 글이 저장된다"
    );
    let hwp = core.export_hwp_native().unwrap();
    assert_edited_history(
        HWPX,
        &open(&hwp).export_hwpx_native().unwrap(),
        "편집 뒤 HWP 저장",
        true,
    );

    // HWP 원본: 편집하지 않은 HWP를 같은 변환기로 바꾼 것과 대조한다.
    let baseline = open(HWP).export_hwpx_native().unwrap();
    let mut core = open(HWP);
    edit(&mut core);
    let hwp = core.export_hwp_native().unwrap();
    let reopened = open(&hwp);
    assert_edited_history(
        &baseline,
        &reopened.export_hwpx_native().unwrap(),
        "HWP 원본 편집 뒤 HWP 저장",
        false,
    );
    assert_eq!(
        model_history(&reopened),
        hancom_binary_header(),
        "기록·검토자"
    );
    assert!(section_text(&core.export_hwpx_native().unwrap()).contains("다라"));
}

#[test]
fn edits_next_to_hidden_content_leave_it_in_place() {
    use rhwp::model::track_change::TrackedItem;
    let mut core = open(HWPX);
    let (_, (para, at)) = edit_points(&core);
    let hidden_text = |core: &DocumentCore| {
        core.document().sections[0].paragraphs[para]
            .tracking
            .as_deref()
            .unwrap()
            .items
            .iter()
            .filter_map(|t| match &t.item {
                TrackedItem::Hidden(f) => Some((t.pos, f.text.clone())),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let before = hidden_text(&core);
    let text_before = core.document().sections[0].paragraphs[para].text.clone();
    core.insert_text_native(0, para, at, "다라").unwrap();
    let after = hidden_text(&core);
    assert_eq!(before.len(), after.len(), "숨은 조각 수");
    for ((p0, t0), (p1, t1)) in before.iter().zip(&after) {
        assert_eq!(t0, t1, "숨은 내용");
        // 넣은 자리 뒤에 있던 조각만 두 글자만큼 밀린다.
        let pushed = *p0 > core.document().sections[0].paragraphs[para].char_offsets[at];
        assert!(*p1 == *p0 || (pushed && *p1 == *p0 + 2), "{p0} → {p1}");
    }
    // 지우면 제자리로 돌아온다.
    core.delete_text_native(0, para, at, 2).unwrap();
    assert_eq!(
        core.document().sections[0].paragraphs[para].text,
        text_before
    );
    assert_eq!(hidden_text(&core), before);
    assert_same_history(HWPX, &core.export_hwpx_native().unwrap(), "넣었다 지운 뒤");
}

#[test]
fn tracked_saves_report_no_history_loss() {
    let tracked = |losses: &[rhwp::serializer::content_loss::ContentLoss]| losses.len();
    let mut core = open(HWPX);
    edit(&mut core);
    let saved = core.export_hwpx_native_with_report().unwrap();
    assert_eq!(tracked(saved.content_loss().losses()), 0);
    let saved = core.export_hwp_with_adapter_snapshot_with_report().unwrap();
    assert_eq!(tracked(saved.content_loss().losses()), 0);
}

/// 두 HWPX 구역의 변경 추적 영역·문단/글자 모양 변경이 같다.
fn assert_same_history(expected: &[u8], actual: &[u8], label: &str) {
    assert_history(expected, actual, label, false, true);
}

/// 넣은 글(`EDITS`)은 어느 변경 추적 영역에도 들지 않아야 하고, 그 밖은 같아야 한다.
fn assert_edited_history(expected: &[u8], actual: &[u8], label: &str, converted: bool) {
    assert_history(expected, actual, label, converted, true);
}

const EDITS: [&str; 2] = ["가나", "다라"];

/// HWP를 거친 변환은 문단 끝 표지를 덮는 영역을 `paraend="1"`로 쓴다. 한컴 HWPX는 같은 뜻을
/// `paraend="0"`과 다음 문단 `merged="1"`로도 쓰고 HWP에는 그 구분이 없다. 그 차이만 허용한다.
fn assert_converted_history(expected: &[u8], actual: &[u8], label: &str, char_runs: bool) {
    assert_history(expected, actual, label, true, char_runs);
}

fn assert_history(expected: &[u8], actual: &[u8], label: &str, converted: bool, char_runs: bool) {
    let original = section_ranges(&entry(expected, "Contents/section0.xml"));
    let mut after = section_ranges(&entry(actual, "Contents/section0.xml"));
    // 넣은 글은 변경 추적 밖이라 글자 모양 변경이 덮는 글에서만 걷어 낸다.
    for (_, text) in &mut after.1 {
        for edit in EDITS {
            *text = text.replace(edit, "");
        }
    }
    after.1.dedup_by(|b, a| {
        if a.0 == b.0 {
            a.1.push_str(&b.1);
            true
        } else {
            false
        }
    });
    after.1.retain(|(_, t)| !t.is_empty());
    for (i, (a, b)) in original.0.iter().zip(&after.0).enumerate() {
        // HWP는 메모 필드 끝도 싣는데 한컴 HWPX는 일부 메모 끝을 생략한다(변경 추적과 무관).
        let plain = |t: &str| t.replace("<ctrl><fieldEnd>", "");
        let same = if converted {
            (&a.0, &a.1, plain(&a.3)) == (&b.0, &b.1, plain(&b.3))
                && (a.2 == b.2 || (a.2 == "0" && b.2 == "1"))
        } else {
            a == b
        };
        if !same {
            let at =
                a.3.chars()
                    .zip(b.3.chars())
                    .take_while(|(x, y)| x == y)
                    .count();
            let window = |t: &str| {
                t.chars()
                    .skip(at.saturating_sub(30))
                    .take(80)
                    .collect::<String>()
            };
            panic!(
                "{label}: 영역 {i} {:?} / {:?}, 내용 {at}째 글자부터 {:?} / {:?}",
                (&a.0, &a.1, &a.2),
                (&b.0, &b.1, &b.2),
                window(&a.3),
                window(&b.3)
            );
        }
    }
    assert_eq!(after.0.len(), original.0.len(), "{label}: 영역 수");
    if after.2 != original.2 {
        let at = original
            .2
            .iter()
            .zip(&after.2)
            .take_while(|(a, b)| a == b)
            .count();
        panic!(
            "{label}: 문단 모양 변경 {}개 / {}개, {at}번째부터 {:?} / {:?}",
            original.2.len(),
            after.2.len(),
            &original.2[at..(at + 5).min(original.2.len())],
            &after.2[at..(at + 5).min(after.2.len())]
        );
    }
    if let Some(i) = (0..original.1.len().max(after.1.len()))
        .find(|&i| char_runs && original.1.get(i) != after.1.get(i))
    {
        let show = |v: &[(String, String)]| {
            v.get(i)
                .map(|(c, t)| format!("{c}:{}", t.chars().take(60).collect::<String>()))
        };
        panic!(
            "{label}: 글자 모양 변경이 덮는 글 {i}: {:?} / {:?}",
            show(&original.1),
            show(&after.1)
        );
    }
}

#[test]
fn unedited_hwpx_save_keeps_every_change_range() {
    let original = section_ranges(&entry(HWPX, "Contents/section0.xml"));
    assert_eq!(
        (
            original.0.iter().filter(|r| r.0 == "insert").count(),
            original.0.iter().filter(|r| r.0 == "delete").count()
        ),
        (328, 182)
    );
    let saved = open(HWPX).export_hwpx_native().unwrap();
    assert_same_history(HWPX, &saved, "HWPX 저장");
}

#[test]
fn hwp_and_hwpx_saves_carry_the_same_history_across_formats() {
    // HWPX 원본 → HWP 저장 → 다시 열어 HWPX
    let hwp = open(HWPX).export_hwp_native().unwrap();
    assert_converted_history(
        HWPX,
        &open(&hwp).export_hwpx_native().unwrap(),
        "HWPX→HWP",
        true,
    );
    // HWP 원본 → HWPX 저장은 한컴이 바꾼 HWPX와 같은 이력이다. 글자 모양 변경은 HWP 영역이
    // run 보다 잘게 나뉘어 있어(한컴 HWPX는 run 하나에 기록 하나만 남긴다) 덮는 글은 대조하지 않는다.
    let from_hwp = open(HWP).export_hwpx_native().unwrap();
    assert_converted_history(HWPX, &from_hwp, "HWP→HWPX", false);
}

#[test]
fn splitting_and_joining_a_tracked_paragraph_keeps_its_history() {
    let mut core = open(HWPX);
    let (_, (para, at)) = edit_points(&core);
    let paragraphs = core.document().sections[0].paragraphs.len();
    // Enter: 숨은 조각 자리에서 문단을 나눈다.
    core.split_paragraph_native(0, para, at, None).unwrap();
    assert_eq!(core.document().sections[0].paragraphs.len(), paragraphs + 1);
    let split = core.export_hwpx_native().unwrap();
    let joined_text = |bytes: &[u8]| {
        section_ranges(&entry(bytes, "Contents/section0.xml"))
            .0
            .iter()
            .map(|r| format!("{}{}{}", r.0, r.1, r.3))
            .collect::<String>()
    };
    assert_eq!(
        joined_text(&split),
        joined_text(HWPX),
        "나눈 뒤 영역이 덮는 내용"
    );
    // Backspace: 다시 합치면 원래 이력과 같다.
    core.merge_paragraph_native(0, para + 1).unwrap();
    assert_same_history(HWPX, &core.export_hwpx_native().unwrap(), "나눴다 합친 뒤");
}

/// 변경 추적 이력이 있는 HWP를 다시 써서(편집한 구역과 같은 경로) 다시 읽으면 IR이 그대로다.
/// 숨긴 변경이 없는 문서도 이력(보이는 영역 태그)을 지닌 채 같은 IR로 돌아와야 한다.
#[test]
fn rebuilt_hwp_history_reads_back_unchanged() {
    use rhwp::diagnostics::ir_field_sweep::sweep_hwp5_rebuild_roundtrip;
    for sample in [
        "samples/issue5169_viewtext_changetracking.hwp",
        "samples/issue6778/156757920-animal-welfare-husbandry-guidelines.hwp",
        "samples/task2070/1130000-201900011_D0150004-1-002_2017년기준 시장구조조사.hwp",
    ] {
        let bytes = std::fs::read(sample).unwrap();
        let report = sweep_hwp5_rebuild_roundtrip(&bytes).unwrap();
        assert_eq!(report.total(), 0, "{sample}: {:?}", report.counts());
    }
}

/// 지운 문단 끝이 문단 모양 변경 표지에 싸여 있어도, 그 앞에 넣은 글이 지운 글이 되지 않는다.
#[test]
fn typing_at_the_start_of_every_paragraph_survives_both_formats() {
    let texts = |core: &DocumentCore| -> Vec<String> {
        core.document().sections[0]
            .paragraphs
            .iter()
            .map(|p| p.text.clone())
            .collect()
    };
    for source in [HWPX, HWP] {
        let mut core = open(source);
        for at in 0..texts(&core).len() {
            core.insert_text_native(0, at, 0, "가").unwrap();
        }
        let want = texts(&core);
        assert_eq!(texts(&open(&core.export_hwpx_native().unwrap())), want);
        assert_eq!(texts(&open(&core.export_hwp_native().unwrap())), want);
    }
}

/// 두 검토자의 변경이 엇갈려도 저장한 파일은 화면과 같고, 어느 차례로 결정해도 제 글만 바뀐다.
#[test]
fn a_deletion_that_crosses_the_edge_of_an_insertion_keeps_that_edge() {
    /// 저장된 글자마다 넣은 기록인가, 지운 기록인가.
    fn visible(stored: &[(char, bool, bool)]) -> String {
        stored.iter().filter(|c| !c.2).map(|c| c.0).collect()
    }
    let date = "2026-12-24T06:15:00Z";
    let mut wrong = Vec::new();
    for (from, to) in (0..7).flat_map(|from| (from + 1..=7).map(move |to| (from, to))) {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "ab다라").unwrap();
        core.record_text_edit(0, 0, &[], 1, 1, "new", "박", date, true)
            .unwrap();
        core.record_text_edit(0, 0, &[], from, to, "", "김", date, true)
            .unwrap();
        let stored: Vec<_> = ("anewb다라".chars().enumerate())
            .map(|(i, c)| (c, (1..4).contains(&i), (from..to).contains(&i)))
            .collect();
        let open = |core: &DocumentCore| {
            [
                core.export_hwp_native().unwrap(),
                core.export_hwpx_native().unwrap(),
            ]
            .map(|bytes| DocumentCore::from_bytes(&bytes).unwrap())
        };
        let [hwp, hwpx] = open(&core);
        let [again, _] = open(&hwpx);
        let [_, crossed] = open(&hwp);
        for (source, mut core) in [
            ("화면", core),
            ("HWP", hwp),
            ("HWPX", hwpx),
            ("HWPX에서 HWP", again),
            ("HWP에서 HWPX", crossed),
        ] {
            let start = core.save_snapshot_native();
            for deletion_first in [true, false] {
                for (delete, insert) in [(true, true), (true, false), (false, true), (false, false)]
                {
                    core.restore_snapshot_native(start).unwrap();
                    let case = format!("{from}..{to} {source} {deletion_first} {delete} {insert}");
                    let mut want = stored.clone();
                    // 앞 기록을 결정하면 뒤 기록의 번호가 하나 줄어든다.
                    let steps = if deletion_first {
                        [(true, 2), (false, 1)]
                    } else {
                        [(false, 1), (true, 1)]
                    };
                    for (deletion, id) in steps {
                        if track_change::change_records(&core.document().doc_info).count()
                            < id as usize
                        {
                            continue;
                        }
                        let accept = if deletion { delete } else { insert };
                        if let Err(error) = core.decide_text_change(id, accept) {
                            wrong.push(format!("{case}: {error}"));
                            break;
                        }
                        match (deletion, accept) {
                            (true, true) => want.retain(|c| !c.2),
                            (true, false) => want.iter_mut().for_each(|c| c.2 = false),
                            (false, true) => {}
                            (false, false) => want.retain(|c| !c.1),
                        }
                        let text = &core.document().sections[0].paragraphs[0].text;
                        if *text != visible(&want) {
                            wrong.push(format!("{case}: {text:?} != {:?}", visible(&want)));
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}\n{}", wrong.len(), wrong.join("\n"));
}

/// 기록한 글을 링크로 감싸면 링크 표지까지 그 글의 기록에 든다. 기록한 글 옆의 링크는 그대로 남는다.
#[test]
fn a_link_around_recorded_text_follows_that_text() {
    use rhwp::document_core::hyperlink::HyperlinkTarget;
    let target = HyperlinkTarget::body(0, 0);
    // (기록한 범위, 링크 범위, 거절한 글, 거절 뒤 링크 글). 글은 `앞링크뒤`다.
    for (from, to, start, end, text, link) in [
        (1, 3, 1, 3, "앞뒤", None),
        (0, 4, 1, 3, "", None),
        (0, 1, 1, 3, "링크뒤", Some("링크")),
        (3, 4, 1, 3, "앞링크", Some("링크")),
        (1, 4, 1, 4, "앞", None),
    ] {
        for unlink in [false, true] {
            let mut core = DocumentCore::new_empty();
            core.create_blank_document_native().unwrap();
            let all: Vec<char> = "앞링크뒤".chars().collect();
            let rest: String = [&all[..from], &all[to..]].concat().iter().collect();
            let put: String = all[from..to].iter().collect();
            core.insert_text_native(0, 0, 0, &rest).unwrap();
            core.record_text_edit(
                0,
                0,
                &[],
                from,
                from,
                &put,
                "박",
                "2026-12-24T06:15:00Z",
                true,
            )
            .unwrap();
            let id = core
                .insert_hyperlink_native(&target, start, end, "https://example.com")
                .unwrap();
            if unlink {
                core.remove_hyperlink_native(&target, id).unwrap();
            }
            let files = [
                core.export_hwp_native().unwrap(),
                core.export_hwpx_native().unwrap(),
            ]
            .map(|bytes| DocumentCore::from_bytes(&bytes).unwrap());
            for (source, mut core) in ["HWP", "HWPX", "화면"]
                .into_iter()
                .zip(files.into_iter().chain([core]))
            {
                let case = format!("{from}..{to} 링크 {start}..{end} 풀기 {unlink} {source}");
                core.decide_text_change(1, false)
                    .unwrap_or_else(|error| panic!("{case}: {error}"));
                assert_eq!(
                    core.document().sections[0].paragraphs[0].text,
                    text,
                    "{case}"
                );
                let links = core.hyperlinks_native(&target).unwrap();
                let links: Vec<_> = links.iter().map(|link| link.text.as_str()).collect();
                let want: Vec<&str> = link.filter(|_| !unlink).into_iter().collect();
                assert_eq!(links, want, "{case}");
            }
        }
    }
}

/// 지운 문단 끝으로 이은 문단에 다른 문단을 이어도, 거절하면 저장 문단마다 제 서식이 돌아온다.
#[test]
fn joined_paragraphs_get_their_own_formats_back_after_a_visible_join() {
    const DATE: &str = "2026-12-02T06:15:00Z";
    type Step = fn(&mut DocumentCore);
    // 문단 끝을 지운 기록을 남기고 잇는다.
    fn delete_end(core: &mut DocumentCore, para: usize) {
        let end = (core.document().sections[0].paragraphs[para].text)
            .chars()
            .count();
        core.record_boundary_before_merge(0, para, &[], end, "검토자", DATE)
            .unwrap();
        core.merge_paragraph_native(0, para + 1).unwrap();
    }
    // 기록 없이 잇는다.
    fn join(core: &mut DocumentCore, para: usize) {
        core.merge_paragraph_native(0, para + 1).unwrap();
    }
    fn lines(core: &DocumentCore) -> Vec<(String, u16)> {
        (core.document().sections[0].paragraphs.iter())
            .map(|p| (p.text.clone(), p.para_shape_id))
            .collect()
    }
    // (이름, 편집, 모두 거절한 문단과 처음 서식의 주인)
    let cases: [(&str, Step, &[(&str, usize)]); 7] = [
        (
            "지운 끝 다음 그냥 잇기",
            |core| {
                delete_end(core, 0);
                join(core, 0);
                join(core, 0);
            },
            &[("가가", 0), ("나나다다라라", 1)],
        ),
        (
            "지운 끝이 있는 두 문단 잇기",
            |core| {
                delete_end(core, 2);
                delete_end(core, 0);
                join(core, 0);
            },
            &[("가가", 0), ("나나다다", 1), ("라라", 3)],
        ),
        (
            "지운 끝이 있는 문단을 앞 문단에 잇기",
            |core| {
                delete_end(core, 2);
                join(core, 1);
            },
            &[("가가", 0), ("나나다다", 1), ("라라", 3)],
        ),
        (
            "뒤에서부터 지운 끝",
            |core| {
                delete_end(core, 2);
                delete_end(core, 1);
                delete_end(core, 0);
            },
            &[("가가", 0), ("나나", 1), ("다다", 2), ("라라", 3)],
        ),
        (
            "앞에서부터 지운 끝",
            |core| {
                delete_end(core, 0);
                delete_end(core, 0);
                delete_end(core, 0);
            },
            &[("가가", 0), ("나나", 1), ("다다", 2), ("라라", 3)],
        ),
        (
            "이은 문단을 나누고 다시 잇기",
            |core| {
                delete_end(core, 1);
                core.split_paragraph_native(0, 1, 1, None).unwrap();
                join(core, 1);
            },
            &[("가가", 0), ("나나", 1), ("다다", 2), ("라라", 3)],
        ),
        (
            "이은 문단의 글 지우기",
            |core| {
                delete_end(core, 1);
                core.record_text_edit(0, 1, &[], 0, 1, "", "검토자", DATE, false)
                    .unwrap();
            },
            &[("가가", 0), ("나나", 1), ("다다", 2), ("라라", 3)],
        ),
    ];
    let mut failures = Vec::new();
    for (name, edit, rejected) in cases {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가가나나다다라라")
            .unwrap();
        for para in 0..3 {
            core.split_paragraph_native(0, para, 2, None).unwrap();
        }
        for para in 0..4 {
            let props = format!(r#"{{"lineSpacing":{}}}"#, 110 + 20 * para);
            core.apply_para_format_native(0, para, &props).unwrap();
        }
        let formats: Vec<u16> = lines(&core).into_iter().map(|line| line.1).collect();
        assert_eq!(
            formats
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len(),
            4
        );
        edit(&mut core);
        let edited = lines(&core);
        let rejected: Vec<_> = (rejected.iter())
            .map(|&(text, owner)| (text.to_string(), formats[owner]))
            .collect();
        for (kind, bytes) in [
            ("hwp", core.export_hwp_native().unwrap()),
            ("hwpx", core.export_hwpx_native().unwrap()),
        ] {
            let context = format!("{name} {kind}");
            for accept in [false, true] {
                let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
                if lines(&reopened) != edited {
                    failures.push(format!(
                        "{context}: 다시 열기 {:?} != {edited:?}",
                        lines(&reopened)
                    ));
                }
                let count = track_change::change_records(&reopened.document().doc_info).count();
                for id in (1..=count as u32).rev() {
                    reopened.decide_text_change(id, accept).unwrap();
                }
                let expected = if accept { &edited } else { &rejected };
                if &lines(&reopened) != expected {
                    failures.push(format!(
                        "{context}: 수락={accept} {:?} != {expected:?}",
                        lines(&reopened)
                    ));
                }
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// 문단마다 줄 간격이 다른 글과 그 문단 서식. 같은 줄 간격은 같은 서식이다.
fn spaced_lines(lines: &[(&str, u32)]) -> (DocumentCore, Vec<u16>) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    for (para, &(text, spacing)) in lines.iter().enumerate() {
        core.insert_text_native(0, para, 0, text).unwrap();
        if para + 1 < lines.len() {
            let end = text.chars().count();
            core.split_paragraph_native(0, para, end, None).unwrap();
        }
        core.apply_para_format_native(0, para, &format!(r#"{{"lineSpacing":{spacing}}}"#))
            .unwrap();
    }
    let formats = line_formats(&core).into_iter().map(|line| line.1).collect();
    (core, formats)
}

/// 글이 있는 문단의 글과 문단 서식.
fn line_formats(core: &DocumentCore) -> Vec<(String, u16)> {
    (core.document().sections[0].paragraphs.iter())
        .filter(|p| !p.text.is_empty())
        .map(|p| (p.text.clone(), p.para_shape_id))
        .collect()
}

/// 문단 끝을 지운 기록을 남기고 뒤 문단을 잇는다.
fn delete_paragraph_end(core: &mut DocumentCore, para: usize) {
    let end = (core.document().sections[0].paragraphs[para].text)
        .chars()
        .count();
    core.record_boundary_before_merge(0, para, &[], end, "검토자", "2026-12-26T00:00:00Z")
        .unwrap();
    core.merge_paragraph_native(0, para + 1).unwrap();
}

fn reject_all(core: &mut DocumentCore) {
    let count = track_change::change_records(&core.document().doc_info).count();
    for id in (1..=count as u32).rev() {
        core.decide_text_change(id, false).unwrap();
    }
}

fn removed_meta(merged: &str) -> Option<rhwp::model::paragraph::ParaMeta> {
    let merged: serde_json::Value = serde_json::from_str(merged).unwrap();
    Some(serde_json::from_value(merged["removedParaMeta"].clone()).unwrap())
}

/// 지운 문단 끝을 품은 문단을 앞 문단에 이었다가 되돌리면 두 문단의 서식이 모두 돌아온다.
#[test]
fn undoing_a_join_gives_both_paragraphs_their_formats_back() {
    let (mut core, formats) = spaced_lines(&[("가가", 110), ("나나", 130), ("다다", 150)]);
    delete_paragraph_end(&mut core, 1);
    let before = line_formats(&core);
    let removed = core.merge_paragraph_native(0, 1).unwrap();
    core.split_paragraph_native(0, 0, 2, removed_meta(&removed))
        .unwrap();
    assert_eq!(line_formats(&core), before);
    reject_all(&mut core);
    let want = [("가가", 0), ("나나", 1), ("다다", 2)];
    assert_eq!(
        line_formats(&core),
        want.map(|(text, owner)| (text.to_string(), formats[owner]))
    );
}

/// 칸 안에서도 같다.
#[test]
fn undoing_a_join_in_a_cell_gives_both_paragraphs_their_formats_back() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let made: serde_json::Value =
        serde_json::from_str(&core.create_table_native(0, 0, 0, 1, 1).unwrap()).unwrap();
    let [para, control] = ["paraIdx", "controlIdx"].map(|key| made[key].as_u64().unwrap() as usize);
    let formats = |core: &DocumentCore| -> Vec<(String, u16)> {
        let table = &core.document().sections[0].paragraphs[para].controls[control];
        let rhwp::model::control::Control::Table(table) = table else {
            panic!("표가 아니다");
        };
        (table.cells[0].paragraphs.iter())
            .map(|p| (p.text.clone(), p.para_shape_id))
            .collect()
    };
    for (at, text) in ["가가", "나나", "다다"].into_iter().enumerate() {
        if at > 0 {
            core.split_paragraph_in_cell_native(0, para, control, 0, at - 1, 2, None)
                .unwrap();
        }
        core.insert_text_in_cell_native(0, para, control, 0, at, 0, text)
            .unwrap();
        let props = format!(r#"{{"lineSpacing":{}}}"#, 110 + 20 * at);
        core.apply_para_format_in_cell_native(0, para, control, 0, at, &props)
            .unwrap();
    }
    let original = formats(&core);
    core.record_boundary_before_merge(
        0,
        para,
        &[(control, 0, 1)],
        2,
        "검토자",
        "2026-12-26T00:00:00Z",
    )
    .unwrap();
    core.merge_paragraph_in_cell_native(0, para, control, 0, 2)
        .unwrap();
    let before = formats(&core);
    let removed = core
        .merge_paragraph_in_cell_native(0, para, control, 0, 1)
        .unwrap();
    core.split_paragraph_in_cell_native(0, para, control, 0, 0, 2, removed_meta(&removed))
        .unwrap();
    assert_eq!(formats(&core), before);
    reject_all(&mut core);
    assert_eq!(formats(&core), original);
}

/// 이은 문단을 나누고 다시 이은 것을 되돌려도, 다음에 이을 때 첫 저장 문단의 서식을 되찾는다.
#[test]
fn undoing_a_rejoin_keeps_what_the_halves_remember() {
    let (mut core, formats) = spaced_lines(&[("나나", 130), ("다다", 150)]);
    delete_paragraph_end(&mut core, 0);
    // 나눈 앞쪽을 한 번 더 나눠도 두 조각이 모두 첫 저장 문단의 것이다.
    core.split_paragraph_native(0, 0, 1, None).unwrap();
    core.split_paragraph_native(0, 1, 0, None).unwrap();
    core.merge_paragraph_native(0, 1).unwrap();
    let removed = core.merge_paragraph_native(0, 1).unwrap();
    core.split_paragraph_native(0, 0, 1, removed_meta(&removed))
        .unwrap();
    core.merge_paragraph_native(0, 1).unwrap();
    reject_all(&mut core);
    assert_eq!(
        line_formats(&core),
        [
            ("나나".to_string(), formats[0]),
            ("다다".to_string(), formats[1])
        ]
    );
}

/// 나눈 앞쪽을 다른 문단에 이었다가 되돌려도, 뒤쪽을 다시 이을 때 나뉜 저장 문단의 서식을 되찾는다.
#[test]
fn undoing_a_join_of_the_front_half_keeps_what_it_remembers() {
    let (mut core, formats) = spaced_lines(&[("가가", 110), ("나나", 130), ("다다", 150)]);
    delete_paragraph_end(&mut core, 1);
    core.split_paragraph_native(0, 1, 1, None).unwrap();
    let removed = core.merge_paragraph_native(0, 1).unwrap();
    core.split_paragraph_native(0, 0, 2, removed_meta(&removed))
        .unwrap();
    core.merge_paragraph_native(0, 2).unwrap();
    reject_all(&mut core);
    let want = [("가가", 0), ("나나", 1), ("다다", 2)];
    assert_eq!(
        line_formats(&core),
        want.map(|(text, owner)| (text.to_string(), formats[owner]))
    );
}

/// 나눈 두 쪽을 다른 문단에 이으면 그 문단의 서식이 남는다. 보이는 서식이 우연히 같아도 그렇다.
#[test]
fn halves_joined_onto_another_paragraph_take_its_format() {
    let (mut core, formats) =
        spaced_lines(&[("가가", 110), ("나나", 130), ("다다", 110), ("라라", 150)]);
    assert_eq!(formats[0], formats[2]);
    delete_paragraph_end(&mut core, 1);
    core.split_paragraph_native(0, 1, 1, None).unwrap();
    core.merge_paragraph_native(0, 1).unwrap();
    core.merge_paragraph_native(0, 1).unwrap();
    reject_all(&mut core);
    let want = [("가가나나", 0), ("다다", 2), ("라라", 3)];
    assert_eq!(
        line_formats(&core),
        want.map(|(text, owner)| (text.to_string(), formats[owner]))
    );
}

/// 글을 모두 지운 이은 문단에 개체를 넣어도, 거절하면 숨은 저장 문단마다 제 서식이 돌아온다.
#[test]
fn an_object_put_in_place_of_deleted_lines_keeps_their_formats() {
    type Put = fn(&mut DocumentCore, usize);
    let cases: [(&str, Put); 3] = [
        ("표 넣기", |core, para| {
            core.create_table_native(0, para, 0, 1, 1).unwrap();
        }),
        ("표 붙이기", |core, para| {
            let made = core.create_table_native(0, para + 1, 0, 1, 1).unwrap();
            let made: serde_json::Value = serde_json::from_str(&made).unwrap();
            let [at, control] =
                ["paraIdx", "controlIdx"].map(|key| made[key].as_u64().unwrap() as usize);
            core.copy_control_native(0, at, &[], control).unwrap();
            core.paste_control_native(0, para, 0).unwrap();
        }),
        ("HTML 표 붙이기", |core, para| {
            core.paste_html_native(0, para, 0, "<table><tr><td>칸</td></tr></table>")
                .unwrap();
        }),
    ];
    let mut failures = Vec::new();
    for first in [false, true] {
        for (name, put) in cases {
            let mut source = vec![("나나", 130), ("다", 150), ("뒤", 110)];
            if !first {
                source.insert(0, ("앞", 110));
            }
            let para = usize::from(!first);
            let (mut core, formats) = spaced_lines(&source);
            // 스타일 번호도 문단 모양처럼 따라온다.
            core.apply_style_native(0, para + 1, 3).unwrap();
            let style = core.document().sections[0].paragraphs[para + 1].clone();
            for (at, len) in [(para, 2), (para + 1, 1)] {
                core.record_text_edit(
                    0,
                    at,
                    &[],
                    0,
                    len,
                    "",
                    "검토자",
                    "2026-12-26T00:00:00Z",
                    false,
                )
                .unwrap();
            }
            delete_paragraph_end(&mut core, para);
            put(&mut core, para);
            reject_all(&mut core);
            let got: Vec<_> = (core.document().sections[0].paragraphs.iter())
                .filter(|p| p.text == "나나" || p.text == "다")
                .map(|p| (p.text.as_str(), p.para_shape_id, p.style_id))
                .collect();
            let want = [
                ("나나", formats[para], 0),
                ("다", style.para_shape_id, style.style_id),
            ];
            if got != want {
                failures.push(format!("{name}, 첫 문단={first}: {got:?} != {want:?}"));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// 지운 두 줄 자리에 붙인 글은 숨은 첫 저장 문단에 이어지므로, 거절하면 붙인 문단 모양을 되찾는다. 거절하기 전에는 살아남은
/// 문단 끝의 모양으로 보이고, 저장하고 다시 열어도 그렇다.
#[test]
fn text_pasted_in_place_of_deleted_lines_gets_its_own_format_back() {
    const TEXT: &str = r#"<p align="center" style="text-align:center">가운데</p>"#;
    const TABLE: &str = "<table><tr><td>칸</td></tr></table>";
    let mut failures = Vec::new();
    for (name, html) in [
        ("표와 글", format!("{TABLE}{TEXT}")),
        ("글과 표와 글", format!("<p>앞글</p>{TABLE}{TEXT}")),
        ("글 두 문단", format!("<p>앞글</p>{TEXT}")),
    ] {
        let (mut core, formats) =
            spaced_lines(&[("가가", 110), ("나나", 130), ("다", 150), ("라라", 170)]);
        for (para, len) in [(1, 2), (2, 1)] {
            core.record_text_edit(
                0,
                para,
                &[],
                0,
                len,
                "",
                "검토자",
                "2026-12-26T00:00:00Z",
                false,
            )
            .unwrap();
        }
        delete_paragraph_end(&mut core, 1);
        core.paste_html_native(0, 1, 0, &html).unwrap();
        let pasted = |core: &DocumentCore, text: &str| {
            let para = (core.document().sections[0].paragraphs.iter())
                .find(|p| p.text.starts_with(text))
                .unwrap_or_else(|| panic!("{name}: {text} 없음"));
            let shape = &core.document().doc_info.para_shapes[usize::from(para.para_shape_id)];
            (para.para_shape_id, format!("{:?}", shape.alignment))
        };
        let shown = pasted(&core, "가운데").0;
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let saved = DocumentCore::from_bytes(&bytes).unwrap();
            let spacing = |core: &DocumentCore, id: u16| {
                core.document().doc_info.para_shapes[usize::from(id)].line_spacing
            };
            let (reopened, _) = pasted(&saved, "가운데");
            if spacing(&saved, reopened) != spacing(&core, shown) {
                failures.push(format!("{name}: 다시 열면 모양이 다르다"));
            }
        }
        reject_all(&mut core);
        let (_, alignment) = pasted(&core, "가운데");
        let last = pasted(&core, "다").0;
        if alignment != "Center" || last != formats[2] {
            failures.push(format!(
                "{name}: 거절 뒤 {alignment}, 다 {last} != {}",
                formats[2]
            ));
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// 지운 원문을 품은 빈 문단을 표나 OLE만 든 문단에 이었다가 되돌리면 이력과 서식이 제 문단으로 돌아온다.
#[test]
fn undoing_a_join_onto_an_object_paragraph_gives_the_history_back() {
    let state = |core: &DocumentCore| -> Vec<String> {
        (core.document().sections[0].paragraphs.iter())
            .map(|p| {
                let tracking = p
                    .tracking
                    .as_deref()
                    .map(|t| (&t.first_format, format!("{:?}", t.items)));
                format!(
                    "{:?} {} {} {} {tracking:?}",
                    p.text,
                    p.controls.len(),
                    p.para_shape_id,
                    p.style_id
                )
            })
            .collect()
    };
    let delete = |core: &mut DocumentCore, para: usize, len: usize| {
        core.record_text_edit(
            0,
            para,
            &[],
            0,
            len,
            "",
            "검토자",
            "2026-12-26T00:00:00Z",
            false,
        )
        .unwrap();
    };
    let mut failures = Vec::new();
    for ole in [false, true] {
        for joined in [false, true] {
            let name = format!("OLE={ole} 숨은 문단 끝={joined}");
            let mut core = if ole {
                DocumentCore::from_bytes(&std::fs::read("samples/한셀OLE.hwp").unwrap()).unwrap()
            } else {
                let mut core = DocumentCore::new_empty();
                core.create_blank_document_native().unwrap();
                core.create_table_native(0, 0, 0, 1, 1).unwrap();
                core
            };
            let anchor = (core.document().sections[0].paragraphs.iter())
                .position(|p| {
                    p.controls.iter().any(|c| {
                        matches!(
                            c,
                            rhwp::model::control::Control::Table(_)
                                | rhwp::model::control::Control::Shape(_)
                        )
                    })
                })
                .unwrap();
            if ole {
                core.split_paragraph_native(0, anchor, 0, None).unwrap();
            }
            core.insert_text_native(0, anchor + 1, 0, "나나").unwrap();
            core.split_paragraph_native(0, anchor + 1, 2, None).unwrap();
            core.insert_text_native(0, anchor + 2, 0, "다").unwrap();
            for (para, spacing) in [(anchor + 1, 130), (anchor + 2, 150)] {
                let format = format!(r#"{{"lineSpacing":{spacing}}}"#);
                core.apply_para_format_native(0, para, &format).unwrap();
            }
            let original = line_formats(&core);
            delete(&mut core, anchor + 1, 2);
            if joined {
                delete(&mut core, anchor + 2, 1);
                delete_paragraph_end(&mut core, anchor + 1);
            }
            let before = state(&core);
            let removed = core.merge_paragraph_native(0, anchor + 1).unwrap();
            let at: serde_json::Value = serde_json::from_str(&removed).unwrap();
            let at = at["charOffset"].as_u64().unwrap() as usize;
            core.split_paragraph_native(0, anchor, at, removed_meta(&removed))
                .unwrap();
            let after = state(&core);
            if after != before {
                let brief = |lines: &[String]| -> Vec<String> {
                    let short = |l: &String| l.chars().take(90).collect();
                    lines.iter().map(short).collect()
                };
                failures.push(format!(
                    "{name}: {:?} → {:?}",
                    brief(&before),
                    brief(&after)
                ));
            }
            for bytes in [
                core.export_hwp_native().unwrap(),
                core.export_hwpx_native().unwrap(),
            ] {
                let mut saved = DocumentCore::from_bytes(&bytes).unwrap();
                reject_all(&mut saved);
                let texts = |lines: &[(String, u16)]| -> Vec<String> {
                    lines.iter().map(|l| l.0.clone()).collect()
                };
                if texts(&line_formats(&saved)) != texts(&original) {
                    failures.push(format!("{name}: 저장 뒤 거절 {:?}", line_formats(&saved)));
                }
            }
            reject_all(&mut core);
            if line_formats(&core) != original {
                failures.push(format!(
                    "{name}: 거절 {:?} != {original:?}",
                    line_formats(&core)
                ));
            }
        }
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// 잇는 자리 양쪽에 지운 글이 있어도 되돌리면 저마다 제 문단에 남는다.
#[test]
fn undoing_a_join_leaves_deleted_text_at_the_seam_with_its_own_paragraph() {
    let (mut core, _) = spaced_lines(&[("가나", 110), ("다라", 130)]);
    for (para, start) in [(0, 1), (1, 0)] {
        core.record_text_edit(
            0,
            para,
            &[],
            start,
            start + 1,
            "",
            "검토자",
            "2026-12-26T00:00:00Z",
            false,
        )
        .unwrap();
    }
    let removed = core.merge_paragraph_native(0, 1).unwrap();
    core.split_paragraph_native(0, 0, 1, removed_meta(&removed))
        .unwrap();
    reject_all(&mut core);
    let texts: Vec<_> = line_formats(&core).into_iter().map(|line| line.0).collect();
    assert_eq!(texts, ["가나", "다라"]);
}

/// 스타일을 지우거나 옮기면 지운 문단 끝 뒤에 숨은 저장 문단의 스타일 번호도 따라간다.
#[test]
fn deleting_a_style_renumbers_the_hidden_paragraphs_too() {
    let mut doc = rhwp::wasm_api::HwpDocument::create_empty();
    doc.create_blank_document_native().unwrap();
    let ids: Vec<u8> = ["하나", "둘", "셋"]
        .iter()
        .map(|name| doc.create_style(&format!(r#"{{"name":"{name}","type":0}}"#)) as u8)
        .collect();
    for (para, text) in ["나나", "다다", "라라"].into_iter().enumerate() {
        doc.insert_text_native(0, para, 0, text).unwrap();
        doc.split_paragraph_native(0, para, 2, None).unwrap();
        doc.apply_style_native(0, para, usize::from(ids[[1, 2, 1][para]]))
            .unwrap();
    }
    delete_paragraph_end(&mut doc, 0);
    delete_paragraph_end(&mut doc, 0);
    assert!(doc.delete_style(u32::from(ids[0])));
    reject_all(&mut doc);
    let styles: Vec<_> = (doc.document().sections[0].paragraphs.iter())
        .take(3)
        .map(|p| (p.text.as_str(), p.style_id))
        .collect();
    assert_eq!(
        styles,
        [
            ("나나", ids[1] - 1),
            ("다다", ids[2] - 1),
            ("라라", ids[1] - 1)
        ]
    );
}
