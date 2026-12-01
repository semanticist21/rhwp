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
const HWP: &[u8] = include_bytes!(
    "../fixtures/issue5169_tracked_visibility/issue5169_viewtext_changetracking.hwp"
);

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

fn open(bytes: &[u8]) -> DocumentCore {
    DocumentCore::from_bytes(bytes).expect("문서를 연다")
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

#[test]
fn hwp_history_matches_the_hancom_hwpx_conversion() {
    // 같은 문서를 한컴이 HWPX로 바꾼 머리와 HWP 레코드가 같은 기록·검토자를 뜻한다.
    let core = open(HWP);
    assert_eq!(model_history(&core), header_history(HWPX));
    let hwpx = core.export_hwpx_native().unwrap();
    assert_eq!(header_history(&hwpx), header_history(HWPX));
    assert_eq!(
        model_history(&open(&core.export_hwp_native().unwrap())),
        header_history(HWPX)
    );
}

#[test]
fn saving_tracked_history_that_is_not_kept_reports_the_loss() {
    use rhwp::serializer::content_loss::ContentLossSubject;
    let tracked = |report: &rhwp::serializer::content_loss::ContentLossReport| {
        report
            .losses()
            .iter()
            .any(|loss| loss.subject == ContentLossSubject::TrackChanges)
    };
    let core = open(HWPX);
    let saved = core.export_hwpx_native_with_report().unwrap();
    assert!(tracked(saved.content_loss()), "HWPX 저장은 손실을 알린다");
    let saved = core.export_hwp_with_adapter_snapshot_with_report().unwrap();
    assert!(
        tracked(saved.content_loss()),
        "HWPX 원본의 HWP 저장도 손실을 알린다"
    );

    // 손대지 않은 HWP 원본은 이력 스트림을 그대로 다시 써 잃는 것이 없다.
    let mut hwp = open(HWP);
    let saved = hwp.export_hwp_with_adapter_snapshot_with_report().unwrap();
    assert!(
        !tracked(saved.content_loss()),
        "편집하지 않은 HWP 저장은 이력을 지킨다"
    );
    hwp.insert_text_native(0, 3, 0, "가나").unwrap();
    let saved = hwp.export_hwp_with_adapter_snapshot_with_report().unwrap();
    assert!(
        tracked(saved.content_loss()),
        "편집한 HWP 저장은 손실을 알린다"
    );
}
