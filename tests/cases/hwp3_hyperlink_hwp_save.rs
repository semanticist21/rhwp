//! 관계형 — HWP3 하이퍼링크가 HWP·HWPX 저장과 다시 열기를 거쳐 같은 자리에 하이퍼링크 필드로 남는다.
//! 주석 갱신: 2026-12-10 18:20 KST (직전 파일 변경 2026-12-10 14:10:42 +0900 4f958ede5b)
//! 시각 측정: 해당 없음 — 저장 모델의 필드 보존만 견준다.
//!
//! HWP3 하이퍼링크를 HWP로 저장해 다시 열어도 같은 자리에 하이퍼링크가 남는지 본다.
//! HWP5 쓰기가 HWP3 하이퍼링크 자리에 짝 레코드 없는 개체 문자만 남겨 목차 네 곳의 링크를
//! 잃었고, 저장 자기 검증이 그 저장을 막았다(hwp3-sample16).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::hyperlink::HyperlinkTarget;
use rhwp::model::control::{Control, FieldType};
use rhwp::DocumentCore;
use std::path::PathBuf;

/// 본문 문단마다 하이퍼링크의 (문단, 글자 자리, 필드 번호).
fn links(core: &DocumentCore) -> Vec<(usize, usize, Option<u32>)> {
    let mut out = Vec::new();
    for (p, para) in core
        .document()
        .sections
        .iter()
        .flat_map(|s| &s.paragraphs)
        .enumerate()
    {
        let positions = para.control_text_positions();
        for (c, ctrl) in para.controls.iter().enumerate() {
            match ctrl {
                Control::Hyperlink(_) => out.push((p, positions[c], None)),
                Control::Field(f) if f.field_type == FieldType::Hyperlink => {
                    out.push((p, positions[c], Some(f.field_id)))
                }
                _ => {}
            }
        }
    }
    out
}

#[test]
fn hwp3_hyperlinks_survive_hwp_save() {
    let source = "samples/hwp3-sample16.hwp";
    let bytes =
        std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(source)).expect(source);
    let core = DocumentCore::from_bytes(&bytes).expect("문서 로드");
    let at = |l: &[(usize, usize, Option<u32>)]| -> Vec<(usize, usize)> {
        l.iter().map(|&(p, c, _)| (p, c)).collect()
    };
    let before = links(&core);
    assert_eq!(before.len(), 4, "표본의 목차 하이퍼링크: {before:?}");

    let hwp = DocumentCore::from_bytes(&core.export_hwp_native().expect("HWP 저장"))
        .expect("HWP 저장본 로드");
    let saved = links(&hwp);
    assert_eq!(at(&saved), at(&before), "HWP 저장본의 하이퍼링크 자리");
    let mut ids: Vec<_> = saved
        .iter()
        .map(|l| l.2.expect("하이퍼링크 필드"))
        .collect();
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(
        ids.len(),
        saved.len(),
        "필드 번호가 겹치지 않는다: {saved:?}"
    );
    assert_eq!(
        hwp.document().sections[0].paragraphs[27].text,
        core.document().sections[0].paragraphs[27]
            .text
            .replace('\u{FFFC}', ""),
        "글은 자리표만 빠진다"
    );

    // 끝 표지가 차지한 자리만큼 서식 경계도 함께 밀려, 링크 문단의 글자마다 글자 모양이 같다.
    for &(p, _) in &at(&before) {
        let source = &core.document().sections[0].paragraphs[p];
        let reopened = &hwp.document().sections[0].paragraphs[p];
        let shapes = |para: &rhwp::model::paragraph::Paragraph| -> Vec<Option<u32>> {
            (0..para.text.chars().count())
                .map(|i| para.char_shape_id_at(i))
                .collect()
        };
        let mut expected = shapes(source);
        // 원본의 자리표(U+FFFC)는 저장본에서 빠진다.
        let placeholders: Vec<usize> = source
            .text
            .chars()
            .enumerate()
            .filter(|(_, c)| *c == '\u{FFFC}')
            .map(|(i, _)| i)
            .collect();
        for i in placeholders.into_iter().rev() {
            expected.remove(i);
        }
        assert_eq!(shapes(reopened), expected, "문단 {p}의 글자 모양");
    }

    // 다시 HWP로 저장해도 그대로다.
    let again = DocumentCore::from_bytes(&hwp.export_hwp_native().expect("HWP 다시 저장"))
        .expect("다시 저장본 로드");
    assert_eq!(links(&again), saved, "HWP 다시 저장본");
}

/// 저장한 하이퍼링크 필드의 번호는 문서의 기존 필드 번호 뒤에 매기고, HWPX는 끝도 함께 적어
/// 범위를 갖는다. 종전에는 `u32::MAX`부터 내려 매겨, 다시 연 문서에 링크를 새로 넣으면 필드
/// 번호가 소진됐다고 거절했다.
#[test]
fn saved_hwp3_hyperlinks_have_ranges_and_leave_room_for_new_links() {
    let bytes = std::fs::read("samples/hwp3-sample16.hwp").expect("샘플");
    let core = DocumentCore::from_bytes(&bytes).expect("문서 로드");
    for (format, saved) in [
        ("hwp", core.export_hwp_native().expect("HWP 저장")),
        ("hwpx", core.export_hwpx_native().expect("HWPX 저장")),
    ] {
        let mut reopened = DocumentCore::from_bytes(&saved).expect("저장본 로드");
        let saved_links = links(&reopened);
        assert_eq!(saved_links.len(), 4, "{format}: {saved_links:?}");
        for &(p, _, id) in &saved_links {
            let para = &reopened.document().sections[0].paragraphs[p];
            let ranged = para.field_ranges.iter().any(|range| {
                matches!(para.controls.get(range.control_idx),
                    Some(Control::Field(f)) if Some(f.field_id) == id)
            });
            assert!(ranged, "{format} 문단 {p}: 하이퍼링크 필드에 범위가 있다");
            assert!(
                id.expect("필드 번호") < u32::MAX,
                "{format}: 번호를 올려 매긴다"
            );
        }
        let plain = reopened.document().sections[0]
            .paragraphs
            .iter()
            .position(|para| {
                para.field_ranges.is_empty()
                    && para.controls.is_empty()
                    && para.text.chars().filter(|c| !c.is_whitespace()).count() >= 2
            })
            .expect("링크 없는 글 문단");
        let target = HyperlinkTarget::body(0, plain);
        reopened
            .insert_hyperlink_native(&target, 0, 1, "https://example.com")
            .unwrap_or_else(|e| panic!("{format}: 새 링크를 넣을 수 있다: {e}"));
    }
}

/// 저장 검증은 HWP3 하이퍼텍스트가 하이퍼링크 필드로 바뀐 형태를 차이로 보지 않는다. 표 칸 안,
/// 한 문단의 여러 링크, 그림 옆 링크도 같다. 원본에 하이퍼텍스트가 없으면 걷지 않는다.
#[test]
fn verify_ignores_only_hyperlink_fields_added_for_hwp3_sources() {
    use rhwp::serializer::hwpx::roundtrip::{strip_hwp3_hyperlink_fields, IrDiff, IrDifference};
    let controls = |path: &str, expected: &str, actual: &str| IrDifference::ParagraphControls {
        section: 0,
        paragraph: 1,
        path: path.into(),
        expected: expected.into(),
        actual: actual.into(),
    };
    let diff = || IrDiff {
        differences: vec![
            controls("", "[]", "[field]"),
            controls("/t0/c3/p0", "[]", "[field]"),
            controls("", "[]", "[field,field]"),
            controls("", "[pic]", "[pic,field]"),
            controls("", "[pic]", "[field]"),
        ],
    };
    let hwp3 = DocumentCore::from_bytes(&std::fs::read("samples/hwp3-sample16.hwp").expect("샘플"))
        .expect("HWP3 로드");
    let left = strip_hwp3_hyperlink_fields(hwp3.document(), diff());
    assert_eq!(
        left.differences.len(),
        1,
        "그림이 사라진 차이는 남는다: {left:?}"
    );

    let plain = DocumentCore::from_bytes(&std::fs::read("samples/para-unit-01.hwp").expect("샘플"))
        .expect("HWP5 로드");
    assert_eq!(
        strip_hwp3_hyperlink_fields(plain.document(), diff())
            .differences
            .len(),
        5
    );

    // 끝 표지만큼 8 배수로 밀린 서식 경계만 걷고, 다른 크기·모양 차이는 남긴다.
    let shapes = |expected: &str, actual: &str| IrDifference::ParagraphCharShapes {
        section: 0,
        paragraph: 27,
        path: String::new(),
        expected: expected.into(),
        actual: actual.into(),
    };
    let shifted = strip_hwp3_hyperlink_fields(
        hwp3.document(),
        IrDiff {
            differences: vec![
                shapes("[(0,3),(25,151)]", "[(0,3),(33,151)]"),
                shapes("[(0,3),(25,151)]", "[(0,3),(26,151)]"),
                shapes("[(0,3),(25,151)]", "[(0,3),(33,152)]"),
            ],
        },
    );
    assert_eq!(shifted.differences.len(), 2, "{shifted:?}");

    // 링크가 하나인 문단에 생긴 빈 범위 하나만 걷고, 글자를 감싼 범위·남는 범위·사라진 범위는 남긴다.
    let scope = |detail: &str| IrDifference::FieldContent {
        section: 0,
        paragraph: 27,
        path: String::new(),
        detail: format!("fieldScope: {detail}"),
    };
    let scopes = strip_hwp3_hyperlink_fields(
        hwp3.document(),
        IrDiff {
            differences: vec![
                scope("expected=([], []) actual=([(11, 11)], [])"),
                scope("expected=([], []) actual=([(11, 12)], [])"),
                scope("expected=([], []) actual=([(11, 11), (12, 12)], [])"),
                scope("expected=([(11, 11)], []) actual=([], [])"),
            ],
        },
    );
    assert_eq!(scopes.differences.len(), 3, "{scopes:?}");

    // 실제 HWP 저장본 대조도 비어 있다.
    let snapshot = hwp3.prepare_hwp_export_snapshot();
    let saved = hwp3.export_hwp_native().expect("HWP 저장");
    let reloaded = DocumentCore::from_bytes(&saved).expect("저장본 로드");
    let real = rhwp::serializer::hwpx::roundtrip::diff_exported_hwp_documents(
        snapshot.document(),
        reloaded.document(),
    );
    let real = strip_hwp3_hyperlink_fields(snapshot.document(), real);
    assert!(
        !real.differences.iter().any(|d| matches!(
            d,
            IrDifference::ParagraphControls { .. }
                | IrDifference::ParagraphCharShapes { .. }
                | IrDifference::FieldContent { .. }
        )),
        "{real:?}"
    );

    // HWPX 저장본도 같다.
    let saved = hwp3.export_hwpx_native().expect("HWPX 저장");
    let reloaded = DocumentCore::from_bytes(&saved).expect("저장본 로드");
    let real = rhwp::serializer::hwpx::roundtrip::strip_hwp3_to_hwpx_noise(
        hwp3.document(),
        reloaded.document(),
        rhwp::serializer::hwpx::roundtrip::diff_exported_hwpx_documents(
            hwp3.document(),
            reloaded.document(),
        ),
    );
    assert!(
        !real
            .differences
            .iter()
            .any(|d| matches!(d, IrDifference::FieldContent { .. })),
        "{real:?}"
    );
}
