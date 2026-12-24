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

/// 지운 글 바로 앞의 글을 링크로 감싸도 지운 글은 링크 밖에 남아 처리할 수 있다.
#[test]
fn a_link_up_to_deleted_text_leaves_that_text_outside() {
    use rhwp::document_core::hyperlink::HyperlinkTarget;
    let target = HyperlinkTarget::body(0, 0);
    // 지운 글(`다라`)은 2에 있다.
    for (start, end) in [(0, 2), (1, 2), (2, 4), (0, 1), (3, 4)] {
        for (accept, text) in [(false, "가나다라마바"), (true, "가나마바")] {
            let mut core = DocumentCore::new_empty();
            core.create_blank_document_native().unwrap();
            core.insert_text_native(0, 0, 0, "가나다라마바").unwrap();
            let date = "2026-12-24T06:15:00Z";
            core.record_text_edit(0, 0, &[], 2, 4, "", "박", date, true)
                .unwrap();
            core.insert_hyperlink_native(&target, start, end, "https://example.com")
                .unwrap();
            let links = |core: &DocumentCore| -> Vec<String> {
                let links = core.hyperlinks_native(&target).unwrap();
                links.into_iter().map(|link| link.text).collect()
            };
            let linked = links(&core);
            let files = [
                core.export_hwp_native().unwrap(),
                core.export_hwpx_native().unwrap(),
            ];
            let opened = files.map(|bytes| DocumentCore::from_bytes(&bytes).unwrap());
            for mut core in opened.into_iter().chain([core]) {
                core.decide_text_change(1, accept)
                    .unwrap_or_else(|error| panic!("{start}..{end} {accept}: {error}"));
                let shown = &core.document().sections[0].paragraphs[0].text;
                assert_eq!(shown, text, "{start}..{end}");
                assert_eq!(links(&core), linked, "{start}..{end}");
            }
        }
    }
}

/// 글과 함께 지운 그림은 저장하고 다시 연 뒤 거절해도 제 내용으로 돌아온다.
#[test]
fn rejecting_a_reopened_deletion_brings_its_picture_back() {
    use rhwp::model::control::Control;
    use rhwp::model::paragraph::Paragraph;
    let deleted: &[u8] = include_bytes!("../../assets/logo/logo-16.png");
    let kept: &[u8] = include_bytes!("../../assets/logo/logo-32.png");
    /// 문단 안 그림의 바이트 수.
    fn objects(core: &DocumentCore, para: &Paragraph) -> Vec<usize> {
        let contents = &core.document().bin_data_content;
        (para.controls.iter())
            .filter_map(|control| match control {
                Control::Picture(picture) => {
                    let id = usize::from(picture.image_attr.bin_data_id);
                    let bytes = (id.checked_sub(1)).and_then(|index| contents.get(index));
                    Some(bytes.map_or(0, |bytes| bytes.data.load().len()))
                }
                _ => None,
            })
            .collect()
    }
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let table = core.create_table_native(0, 0, 0, 1, 1).unwrap();
    let table: serde_json::Value = serde_json::from_str(&table).unwrap();
    let para = table["paraIdx"].as_u64().unwrap() as usize;
    let path = [(table["controlIdx"].as_u64().unwrap() as usize, 0, 0)];
    let put_picture = |core: &mut DocumentCore, at, bytes, size| {
        core.insert_picture_in_cell_native(
            0, para, at, &path, bytes, 1000, 1000, size, size, "png", "", None, None,
        )
        .unwrap();
    };
    core.insert_text_in_cell_native(0, para, path[0].0, 0, 0, 0, "abcdef")
        .unwrap();
    put_picture(&mut core, 2, deleted, 16);
    put_picture(&mut core, 6, kept, 32);
    let state = |core: &DocumentCore| {
        let Control::Table(table) =
            &core.document().sections[0].paragraphs[para].controls[path[0].0]
        else {
            panic!("표")
        };
        let cell = &table.cells[0].paragraphs[0];
        (cell.text.clone(), objects(core, cell))
    };
    let original = state(&core);
    core.record_text_edit(0, para, &path, 1, 4, "", "김", "2026-12-24T06:15:00Z", true)
        .unwrap();
    let shown = state(&core);
    assert_ne!(shown, original);
    let hwp = core.export_hwp_native().unwrap();
    let hwpx = core.export_hwpx_native().unwrap();
    let crossed = [
        open(&hwpx).export_hwp_native().unwrap(),
        open(&hwp).export_hwpx_native().unwrap(),
    ];
    for (name, mut core) in [
        ("화면", core),
        ("HWP", open(&hwp)),
        ("HWPX", open(&hwpx)),
        ("HWPX에서 HWP", open(&crossed[0])),
        ("HWP에서 HWPX", open(&crossed[1])),
    ] {
        assert_eq!(state(&core), shown, "{name}");
        core.decide_text_change(1, false).unwrap();
        assert_eq!(state(&core), original, "{name}");
        assert_eq!(state(&open(&core.export_hwp_native().unwrap())), original);
    }
}

/// 필드 값과 함께 지운 글은 저장하고 다시 연 뒤 거절해도 필드 안팎의 제자리로 돌아온다.
#[test]
fn rejecting_a_reopened_deletion_puts_the_value_back_into_its_field() {
    let date = "2026-12-24T06:15:00Z";
    let fields = |core: &DocumentCore| {
        let para = &core.document().sections[0].paragraphs[0];
        let ranges: Vec<_> = (para.field_ranges.iter())
            .map(|field| (field.start_char_idx, field.end_char_idx))
            .collect();
        (para.text.clone(), ranges)
    };
    let mut wrong = Vec::new();
    // 필드는 "값글"을 감싼다.
    for (text, memo) in [("ab값글끝", false), ("ab값글", false), ("ab값글끝", true)] {
        let length = text.chars().count();
        for (from, to) in [
            (0, length),
            (1, length),
            (2, length),
            (2, 4),
            (3, length),
            (0, 4),
        ] {
            for typed in ["", "접수"] {
                let mut core = DocumentCore::new_empty();
                core.create_blank_document_native().unwrap();
                core.insert_text_native(0, 0, 0, &text.replace("값글", ""))
                    .unwrap();
                if memo {
                    core.insert_text_native(0, 0, 2, "값글").unwrap();
                    core.insert_memo_at(0, 0, 2, 4, "저자", "메모").unwrap();
                } else {
                    let field = core
                        .insert_click_here_field_at(0, 0, 2, "안내", "", "이름", true)
                        .unwrap();
                    let field: serde_json::Value = serde_json::from_str(&field).unwrap();
                    core.set_field_value_by_id(field["fieldId"].as_u64().unwrap() as u32, "값글")
                        .unwrap();
                }
                let original = fields(&core);
                let case = format!("{text} 메모 {memo} {from}..{to} {typed:?}");
                // 앱처럼 필드에 걸친 범위는 필드 경계에서 나누어 뒤부터 지운다.
                let mut edges = vec![from, 2, 4, to];
                edges.retain(|edge| (from..=to).contains(edge));
                edges.dedup();
                for piece in edges.windows(2).rev() {
                    let typed = if piece[0] == from { typed } else { "" };
                    core.record_text_edit(0, 0, &[], piece[0], piece[1], typed, "김", date, true)
                        .unwrap();
                }
                let shown = fields(&core);
                for (name, bytes) in [
                    ("HWP", core.export_hwp_native().unwrap()),
                    ("HWPX", core.export_hwpx_native().unwrap()),
                ] {
                    let opened = open(&bytes);
                    if fields(&opened) != shown {
                        wrong.push(format!("{case} {name}: 연 뒤 {:?}", fields(&opened)));
                    }
                    // 앞 기록부터, 또는 뒤 기록부터 거절한다.
                    for (order, mut core) in [("앞", opened), ("뒤", open(&bytes))] {
                        loop {
                            let last =
                                track_change::change_records(&core.document().doc_info).count();
                            if last == 0 {
                                break;
                            }
                            let id = if order == "앞" { 1 } else { last as u32 };
                            core.decide_text_change(id, false).unwrap();
                        }
                        if fields(&core) != original {
                            wrong.push(format!(
                                "{case} {name} {order}: {:?} != {original:?}",
                                fields(&core)
                            ));
                        }
                    }
                }
            }
        }
    }
    assert!(wrong.is_empty(), "{}개\n{}", wrong.len(), wrong.join("\n"));
}

/// 고른 글 끝의 각주는 메모가 거기서 시작하거나 끝나도 함께 지워진다. 거절하면 메모와 각주가 모두 돌아온다.
#[test]
fn deleting_text_up_to_a_memo_takes_the_note_at_its_edge() {
    for (memo, at, from, to, sides, left) in [
        ((3, 5), 3, 1, 3, [Some(false), Some(true)], "가라마바"),
        ((3, 5), 5, 5, 6, [Some(false), Some(true)], "가나다라마"),
        ((1, 3), 3, 3, 5, [Some(false), Some(true)], "가나다바"),
        ((1, 3), 1, 0, 1, [Some(false), Some(true)], "나다라마바"),
    ] {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가나다라마바").unwrap();
        core.insert_memo_at(0, 0, memo.0, memo.1, "저자", "메모")
            .unwrap();
        core.insert_footnote_native(0, 0, at).unwrap();
        let date = "2026-12-24T06:15:00Z";
        core.record_text_edit_at(0, 0, &[], from, to, "", "박", date, true, sides)
            .unwrap();
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let mut core = DocumentCore::from_bytes(&bytes).unwrap();
            let count = |core: &DocumentCore, what: &str| {
                (core.document().sections[0].paragraphs[0].controls.iter())
                    .filter(|control| format!("{control:?}").starts_with(what))
                    .count()
            };
            let case = format!("{memo:?} {at} {from}..{to}");
            assert_eq!(
                core.document().sections[0].paragraphs[0].text,
                left,
                "{case}"
            );
            assert_eq!(
                (count(&core, "Footnote"), count(&core, "Field")),
                (0, 1),
                "{case}"
            );
            while track_change::change_records(&core.document().doc_info).count() > 0 {
                core.decide_text_change(1, false).unwrap();
            }
            assert_eq!(
                core.document().sections[0].paragraphs[0].text,
                "가나다라마바",
                "{case}"
            );
            assert_eq!(
                (count(&core, "Footnote"), count(&core, "Field")),
                (1, 1),
                "{case}"
            );
        }
    }
}

/// 덧말이나 글자 겹침으로 끝나는 문단도 기록하며 이을 수 있다.
#[test]
fn a_paragraph_that_ends_in_ruby_can_be_joined_while_recording() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "가").unwrap();
    core.split_paragraph_native(0, 0, 1, None).unwrap();
    core.insert_text_native(0, 1, 0, "나").unwrap();
    core.insert_ruby_native(0, 0, 1, r#"{"mainText":"본말","rubyText":"덧"}"#)
        .unwrap();
    core.record_boundary_before_merge(0, 0, &[], 1, "박", "2026-12-24T06:15:00Z")
        .unwrap();
    core.merge_paragraph_native(0, 1).unwrap();
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        for (accept, want) in [(true, vec!["가나"]), (false, vec!["가", "나"])] {
            let mut core = DocumentCore::from_bytes(&bytes).unwrap();
            core.decide_text_change(1, accept).unwrap();
            let paragraphs = &core.document().sections[0].paragraphs;
            assert_eq!(
                paragraphs
                    .iter()
                    .map(|p| p.text.as_str())
                    .collect::<Vec<_>>(),
                want
            );
            assert!((paragraphs[0].controls.iter())
                .any(|c| matches!(c, rhwp::model::control::Control::Ruby(_))));
        }
    }
}

/// 제목 차례 표시가 있는 문단에서도 기록한 글과 문단 끝을 거절할 수 있다. 표시는 제자리에 남는다.
#[test]
fn changes_beside_a_title_mark_can_be_rejected() {
    const DATE: &str = "2026-12-24T06:15:00Z";
    let build = |line: usize, mark: usize| {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "앞").unwrap();
        core.split_paragraph_native(0, 0, 1, None).unwrap();
        core.insert_text_native(0, 1, 0, "가나다").unwrap();
        assert!(core.insert_title_mark_native(0, line, mark, false).unwrap());
        core
    };
    let state = |core: &DocumentCore| -> Vec<_> {
        (core.document().sections[0].paragraphs.iter())
            .map(|p| {
                let marks: Vec<usize> = p.title_marks.iter().map(|mark| mark.char_idx).collect();
                (p.text.clone(), p.char_offsets.clone(), marks, p.char_count)
            })
            .collect()
    };
    let reject = |mut core: DocumentCore, original: &Vec<_>, case: &str| {
        let files = [
            ("HWP", core.export_hwp_native().unwrap()),
            ("HWPX", core.export_hwpx_native().unwrap()),
        ];
        core.decide_text_change(1, false)
            .unwrap_or_else(|error| panic!("{case}: {error}"));
        assert_eq!(&state(&core), original, "{case}");
        for (format, bytes) in files {
            let mut opened = DocumentCore::from_bytes(&bytes).unwrap();
            opened
                .decide_text_change(1, false)
                .unwrap_or_else(|error| panic!("{case} {format}: {error}"));
            assert_eq!(&state(&opened), original, "{case} {format}");
        }
    };
    for mark in [0, 1, 3] {
        for at in 0..=3 {
            // 앱은 붙인 글을 겹쳐 두고 그 안쪽을 기록한 뒤 바깥 글자를 지운다.
            let mut core = build(1, mark);
            let original = state(&core);
            core.insert_text_native(0, 1, at, "새새").unwrap();
            core.record_text_edit(0, 1, &[], at + 1, at + 1, "새", "박", DATE, true)
                .unwrap();
            core.delete_text_native(0, 1, at + 2, 1).unwrap();
            core.delete_text_native(0, 1, at, 1).unwrap();
            assert_eq!(state(&core)[1].0.chars().count(), 4);
            reject(core, &original, &format!("표시 {mark} 넣은 자리 {at}"));
        }
        for line in [0, 1] {
            if line == 0 && mark > 1 {
                continue;
            }
            let mut core = build(line, mark);
            let original = state(&core);
            core.record_boundary_before_merge(0, 0, &[], 1, "박", DATE)
                .unwrap();
            core.merge_paragraph_native(0, 1).unwrap();
            assert_eq!(state(&core)[0].0, "앞가나다");
            reject(core, &original, &format!("표시 {line}:{mark} 문단 끝"));
            // 기록하지 않고 이어도 뒤 글이 표시의 자리를 덮지 않는다.
            let mut core = build(line, mark);
            core.merge_paragraph_native(0, 1).unwrap();
            for bytes in [
                core.export_hwp_native().unwrap(),
                core.export_hwpx_native().unwrap(),
            ] {
                let opened = DocumentCore::from_bytes(&bytes).unwrap();
                assert_eq!(state(&opened), state(&core), "표시 {line}:{mark} 잇기");
            }
        }
    }
}

/// 블록 책갈피에 걸친 글은 책갈피 없이 복사된다. 빈 자리가 남으면 HWP로 저장할 때 붙인 글에 기록한 변경이 어긋난다.
#[test]
fn a_change_in_text_copied_from_inside_a_block_bookmark_can_be_rejected() {
    let date = "2026-12-24T06:15:00Z";
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "앞줄").unwrap();
    core.split_paragraph_native(0, 0, 2, None).unwrap();
    core.insert_text_native(0, 1, 0, "가나다라").unwrap();
    let place = rhwp::document_core::queries::BookmarkPlace {
        section: 0,
        para: 1,
        cell_path: vec![],
        header_footer: None,
    };
    core.add_block_bookmark_native(&place, 0, 1, 4, "블")
        .unwrap();
    // 앞 문단 끝부터 책갈피 중간까지 복사해 문서 끝에 붙인다.
    core.copy_selection_logical_native(0, 0, 1, 1, 2).unwrap();
    core.paste_internal_logical_native(0, 1, 4).unwrap();
    let texts = |core: &DocumentCore| -> Vec<String> {
        (core.document().sections[0].paragraphs.iter())
            .map(|p| p.text.clone())
            .collect()
    };
    assert_eq!(texts(&core), ["앞줄", "가나다라줄", "가나"]);
    core.record_text_edit(0, 2, &[], 1, 1, "새글", "김", date, true)
        .unwrap();
    assert_eq!(texts(&core)[2], "가새글나");
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let mut core = DocumentCore::from_bytes(&bytes).unwrap();
        core.decide_text_change(1, false).unwrap();
        assert_eq!(texts(&core), ["앞줄", "가나다라줄", "가나"]);
    }
}
