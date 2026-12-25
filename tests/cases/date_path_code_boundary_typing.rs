//! 관계형 회귀: 날짜·경로 필드 경계 입력의 소속·필드 값·왕복 내용 보존. 실물 절대 배치 핀은 없다.
//! 주석 갱신: 2026-11-06T08:25:01+09:00 (Asia/Seoul).
//! 직전 파일 변경: 5172f2d55c73b2ed33d4d3657d81e769bc9004c2, 작성 2026-11-06T08:13:58+09:00, 커밋 2026-11-06T08:13:58+09:00.
//! 측정일: 2026-11-06 KST. 제품 source 86709ac16711820e61baa3b87e2c4ddaac23573e.
//! Print 프로필·96 DPI·PDFium·색상 경계 보정 전 2px raw. 독립 PDF와 전체 쪽수가 같다.
//! 대응 실문서·API 저장본의 전쪽 결과이며 입력 개입·합성 분기의 전수 시각 측정으로 주장하지 않는다.
//! date-path-context-before.hwp (8564-.result.9d14e579-4810-4dc8-b9db-a0cf0bb4bd23.partial-hwp-2022): 전 1쪽, Native 최저 91.81401%, fresh WASM 최저 91.17272%.
//! date-path-context-edited.hwp (api-8564-context-after): 전 1쪽, Native 최저 92.01038%, fresh WASM 최저 92.28612%.
//! 원본·PDF SHA, 명령·원본별 전쪽 TSV·정밀 raw·대표 PNG:
//! mydocs/pr/assets/semanticist21_20261105/validation-r6/README.md 및 measurements.md.
//! 원본 형식 계약:
//! 날짜·파일 경로 코드 경계에서 친 글자는 코드 밖에 둔다.
//!
//! 한/글(12.30 Mac)은 날짜 코드(`%dte`)와 파일 경로 코드(`%pat`)의 글을 문서를 열 때와
//! 다른 이름으로 저장할 때 다시 쓴다. 코드 바로 앞·뒤에서 친 글자가 코드 안에 들어가면
//! 그때 사라진다. 코드 가운데에서 친 글자는 한/글처럼 코드의 글이다.
//!
//! 고정 문서는 한/글에서 만든 두 문단이다: `A` + 날짜 코드(`2026년 11월 4일`) + `B`,
//! 파일 이름 코드(`date-codes.hwpx`) + `C`.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::FieldType;

const FIXTURE: &str = "tests/fixtures/date_path_codes/hancom-date-path-codes.hwpx";
const DATE: &str = "2026년 11월 4일";
const PATH: &str = "date-codes.hwpx";

fn open() -> DocumentCore {
    DocumentCore::from_bytes(&std::fs::read(FIXTURE).unwrap()).unwrap()
}

/// 문단 글과 코드(종류·글).
type Paragraphs = Vec<String>;
type Codes = Vec<(FieldType, String)>;

fn state(core: &DocumentCore) -> (Paragraphs, Codes) {
    (
        core.document().sections[0]
            .paragraphs
            .iter()
            .map(|para| para.text.clone())
            .collect(),
        core.collect_all_fields()
            .into_iter()
            .map(|info| (info.field.field_type, info.value))
            .collect(),
    )
}

/// 편집한 문서와 그 HWP·HWPX 저장본이 같은 글과 코드를 가진다.
fn check(core: DocumentCore, paragraphs: &[&str], codes: &[(FieldType, &str)]) {
    let expected = (
        paragraphs.iter().map(|text| text.to_string()).collect(),
        codes
            .iter()
            .map(|(ty, text)| (*ty, text.to_string()))
            .collect(),
    );
    let saved = [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ];
    let reopened = saved
        .iter()
        .map(|bytes| DocumentCore::from_bytes(bytes).unwrap());
    for (format, result) in ["memory", "hwp", "hwpx"]
        .into_iter()
        .zip(std::iter::once(core).chain(reopened))
    {
        assert_eq!(state(&result), expected, "{format}");
    }
}

#[test]
fn hancom_codes_load_as_date_and_path_fields() {
    let core = open();
    assert_eq!(
        state(&core),
        (
            vec![format!("A{DATE}B"), format!("{PATH}C")],
            vec![
                (FieldType::Date, DATE.to_string()),
                (FieldType::Path, PATH.to_string())
            ],
        )
    );
}

#[test]
fn typing_at_code_boundaries_stays_outside_the_code() {
    let mut core = open();
    // 날짜 코드 뒤(문단 가운데)와 앞, 파일 이름 코드 앞(문단 맨 앞)과 뒤.
    core.insert_text_native(0, 0, 13, "뒤").unwrap();
    core.insert_text_native(0, 0, 1, "앞").unwrap();
    core.insert_text_native(0, 1, 15, "뒤").unwrap();
    core.insert_text_native(0, 1, 0, "앞").unwrap();
    check(
        core,
        &[&format!("A앞{DATE}뒤B"), &format!("앞{PATH}뒤C")],
        &[(FieldType::Date, DATE), (FieldType::Path, PATH)],
    );
}

#[test]
fn typing_after_code_at_paragraph_end_stays_outside() {
    let mut core = open();
    core.delete_text_native(0, 1, 15, 1).unwrap();
    core.insert_text_native(0, 1, 15, "끝").unwrap();
    check(
        core,
        &[&format!("A{DATE}B"), &format!("{PATH}끝")],
        &[(FieldType::Date, DATE), (FieldType::Path, PATH)],
    );
}

#[test]
fn typing_inside_code_stays_in_the_code() {
    let mut core = open();
    core.insert_text_native(0, 0, 5, "!").unwrap();
    check(
        core,
        &[&format!("A2026!년 11월 4일B"), &format!("{PATH}C")],
        &[
            (FieldType::Date, "2026!년 11월 4일"),
            (FieldType::Path, PATH),
        ],
    );
}

#[test]
fn typing_beside_code_in_clickhere_paragraph_stays_outside() {
    // 누름틀이 있는 문단은 원시 슬롯을 지키는 다른 입력 경로를 쓴다.
    let mut core = open();
    core.insert_click_here_field_at(0, 0, 14, "안내", "", "", false)
        .unwrap();
    core.insert_text_native(0, 0, 13, "뒤").unwrap();
    core.insert_text_native(0, 0, 1, "앞").unwrap();
    check(
        core,
        &[&format!("A앞{DATE}뒤B"), &format!("{PATH}C")],
        &[
            (FieldType::Date, DATE),
            (FieldType::ClickHere, ""),
            (FieldType::Path, PATH),
        ],
    );
}

#[test]
fn typing_into_emptied_code_fills_the_code() {
    // 글을 모두 지운 코드에 친 글자는 그 코드의 글이다(누름틀 문단의 첫 빈 필드 규칙과 같다).
    let mut core = open();
    core.delete_text_native(0, 0, 1, 12).unwrap();
    core.insert_text_native(0, 0, 1, "X").unwrap();
    check(
        core,
        &["AXB", &format!("{PATH}C")],
        &[(FieldType::Date, "X"), (FieldType::Path, PATH)],
    );
}

/// 문서 요약 코드(한/글 입력 > 상용구, `%smr`)도 저장할 때 다시 쓰이므로 경계의 입력은 밖에 둔다.
#[test]
fn typing_at_summary_code_boundaries_stays_outside_the_code() {
    use rhwp::model::control::Control;
    let mut core = open();
    // 날짜 코드를 한/글 상용구의 만든 날짜 코드로 바꾼다.
    let para = &mut core.document_mut().sections[0].paragraphs[0];
    for (index, control) in para.controls.iter_mut().enumerate() {
        if let Control::Field(field) = control {
            if field.field_type == FieldType::Date {
                field.field_type = FieldType::Summary;
                field.ctrl_id = rhwp::parser::tags::FIELD_SUMMARY;
                field.command = "$createtime".into();
                for range in &mut para.field_ranges {
                    if range.control_idx == index {
                        range.end_field_id = rhwp::parser::tags::FIELD_SUMMARY;
                    }
                }
            }
        }
    }
    core.insert_text_native(0, 0, 13, ", ").unwrap();
    core.insert_text_native(0, 0, 1, "앞").unwrap();
    check(
        core,
        &[&format!("A앞{DATE}, B"), &format!("{PATH}C")],
        &[(FieldType::Summary, DATE), (FieldType::Path, PATH)],
    );
}

/// '양식 모드에서 편집 가능'한 코드를 활성 필드로 고르면 처음·끝에 친 글과 모두 지우고 친 글도 그 코드의 글이다.
/// 속성이 없는 코드는 고를 수 없고, 고르지 않은 코드의 경계 입력은 그대로 밖에 둔다.
#[test]
fn active_form_editable_code_keeps_typing_at_its_edges() {
    use rhwp::model::control::Control;
    let place = r#"{"section":0,"para":1}"#;
    let mut core = open();
    let para = &mut core.document_mut().sections[0].paragraphs[1];
    let index = para
        .controls
        .iter()
        .position(|control| matches!(control, Control::Field(f) if f.field_type == FieldType::Path))
        .unwrap();
    let set = |core: &mut DocumentCore, on: bool| {
        if let Control::Field(field) =
            &mut core.document_mut().sections[0].paragraphs[1].controls[index]
        {
            field.properties = (field.properties & !1) | u32::from(on);
        }
    };
    let place = serde_json::from_str(place).unwrap();
    set(&mut core, false);
    assert!(!core.set_active_field_at(&place, index).unwrap());
    set(&mut core, true);
    core.insert_text_native(0, 1, 15, "밖").unwrap();
    assert!(core.set_active_field_at(&place, index).unwrap());
    core.insert_text_native(0, 1, 15, "끝").unwrap();
    core.insert_text_native(0, 1, 0, "앞").unwrap();
    let edited = format!("앞{PATH}끝");
    assert_eq!(state(&core).1[1], (FieldType::Path, edited.clone()));
    core.delete_text_native(0, 1, 0, edited.chars().count())
        .unwrap();
    core.insert_text_native(0, 1, 0, "새 이름").unwrap();
    check(
        core,
        &[&format!("A{DATE}B"), "새 이름밖C"],
        &[(FieldType::Date, DATE), (FieldType::Path, "새 이름")],
    );
}

/// 각주 문단의 입력도 고른 코드의 처음·끝에서 그 코드에 든다.
#[test]
fn active_form_editable_code_in_a_footnote_keeps_typing_at_its_edges() {
    use rhwp::model::control::Control;
    let mut core = open();
    let code = core.document().sections[0].paragraphs[1].clone();
    core.insert_footnote_native(0, 0, 14).unwrap();
    let host = &mut core.document_mut().sections[0].paragraphs[0];
    let note = host
        .controls
        .iter()
        .position(|control| matches!(control, Control::Footnote(_)))
        .unwrap();
    let Control::Footnote(footnote) = &mut host.controls[note] else {
        unreachable!()
    };
    footnote.paragraphs = vec![code];
    let index = footnote.paragraphs[0]
        .controls
        .iter()
        .position(|control| matches!(control, Control::Field(_)))
        .unwrap();
    if let Control::Field(field) = &mut footnote.paragraphs[0].controls[index] {
        field.properties |= 1;
    }
    let place = serde_json::from_str(&format!(
        r#"{{"section":0,"para":0,"cellPath":[[{note},0,0]]}}"#
    ))
    .unwrap();
    assert!(core.set_active_field_at(&place, index).unwrap());
    core.insert_text_in_footnote_native(0, 0, note, 0, 15, "끝")
        .unwrap();
    core.insert_text_in_footnote_native(0, 0, note, 0, 0, "앞")
        .unwrap();
    let values: Vec<String> = core
        .field_targets_native()
        .into_iter()
        .filter(|target| !target.cell_path.is_empty())
        .map(|target| target.value)
        .collect();
    assert_eq!(values, vec![format!("앞{PATH}끝")]);
}

/// 고른 코드의 글을 모두 지우고 친 글은 바로 뒤에 붙은 누름틀이 아니라 그 코드에 든다.
#[test]
fn an_emptied_active_code_keeps_typing_beside_a_clickhere_field() {
    use rhwp::model::control::Control;
    let mut core = open();
    core.insert_click_here_field_at(0, 1, 15, "안내", "", "", true)
        .unwrap();
    let para = &mut core.document_mut().sections[0].paragraphs[1];
    let index = para
        .controls
        .iter()
        .position(|control| matches!(control, Control::Field(f) if f.field_type == FieldType::Path))
        .unwrap();
    if let Control::Field(field) = &mut para.controls[index] {
        field.properties |= 1;
    }
    let code = para.clone();
    core.insert_footnote_native(0, 0, 14).unwrap();
    let host = &mut core.document_mut().sections[0].paragraphs[0];
    let note = host
        .controls
        .iter()
        .position(|control| matches!(control, Control::Footnote(_)))
        .unwrap();
    let Control::Footnote(footnote) = &mut host.controls[note] else {
        unreachable!()
    };
    footnote.paragraphs = vec![code];

    let body = serde_json::from_str(r#"{"section":0,"para":1}"#).unwrap();
    assert!(core.set_active_field_at(&body, index).unwrap());
    core.delete_text_native(0, 1, 0, 15).unwrap();
    core.insert_text_native(0, 1, 0, "새").unwrap();
    let place = serde_json::from_str(&format!(
        r#"{{"section":0,"para":0,"cellPath":[[{note},0,0]]}}"#
    ))
    .unwrap();
    assert!(core.set_active_field_at(&place, index).unwrap());
    core.delete_text_in_footnote_native(0, 0, note, 0, 0, 15)
        .unwrap();
    core.insert_text_in_footnote_native(0, 0, note, 0, 0, "새")
        .unwrap();
    let values: Vec<(bool, String)> = core
        .field_targets_native()
        .into_iter()
        .filter(|target| target.field_type != "date")
        .map(|target| (target.cell_path.is_empty(), target.value))
        .collect();
    for in_body in [true, false] {
        let of: Vec<&str> = values
            .iter()
            .filter(|(body, _)| *body == in_body)
            .map(|(_, value)| value.as_str())
            .collect();
        assert_eq!(of, ["새", ""], "body {in_body}: {values:?}");
    }
}

/// 문단 끝 코드의 글을 통째로 바꿔도 코드의 시작 표지가 새 글과 끝 표지 앞에 놓인다.
#[test]
fn text_typed_over_a_code_at_the_paragraph_end_stays_between_its_marks() {
    let mut core = open();
    for (para, start, code) in [(0, 1, DATE), (1, 0, PATH)] {
        let length = code.chars().count();
        core.delete_text_native(0, para, start + length, 1).unwrap();
        core.delete_text_native(0, para, start, length).unwrap();
        core.insert_text_native(0, para, start, "새글").unwrap();
    }
    check(
        core,
        &["A새글", "새글"],
        &[(FieldType::Date, "새글"), (FieldType::Path, "새글")],
    );
}

/// 문단 끝 개체들 뒤에 글을 모두 지운 코드가 있어도, 그 개체들 앞에 친 글은 모든 개체 앞에 놓인다.
#[test]
fn text_typed_before_an_object_stays_before_it_when_an_emptied_code_follows() {
    use rhwp::model::control::Control;
    let mut core = open();
    let length = DATE.chars().count();
    core.delete_text_native(0, 0, 1 + length, 1).unwrap();
    core.split_paragraph_native(0, 0, 1, None).unwrap();
    core.insert_footnote_native(0, 0, 1).unwrap();
    core.insert_equation_native(0, 0, 1, "x", 1000, 0).unwrap();
    core.merge_paragraph_native(0, 1).unwrap();
    core.delete_text_native(0, 0, 1, length).unwrap();
    core.insert_text_native(0, 0, 1, "새").unwrap();
    let saved = [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ]
    .map(|bytes| DocumentCore::from_bytes(&bytes).unwrap());
    for (format, doc) in ["화면", "HWP", "HWPX"]
        .into_iter()
        .zip(std::iter::once(&core).chain(&saved))
    {
        let para = &doc.document().sections[0].paragraphs[0];
        let objects: Vec<usize> = (para.controls.iter())
            .zip(para.control_text_positions())
            .filter(|(c, _)| matches!(c, Control::Footnote(_) | Control::Equation(_)))
            .map(|(_, position)| position)
            .collect();
        assert_eq!(
            (para.text.as_str(), objects.as_slice()),
            ("A새", &[2, 2][..]),
            "{format}"
        );
    }
}

/// 글을 모두 지운 코드·블록 책갈피가 개체 뒤에 있을 때 개체 앞에 친 글은 그 필드에 들지 않는다. 들면 범위가 자기
/// 시작 표지보다 앞서고, HWPX로 저장할 때 필드 끝이 사라진다.
#[test]
fn text_typed_before_an_object_keeps_both_marks_of_an_emptied_field_after_it() {
    use rhwp::document_core::queries::BookmarkPlace;
    for ty in [FieldType::Date, FieldType::Path, FieldType::Bookmark] {
        // 첫 문단은 `A`, 둘째 문단은 필드로 시작한다.
        let (mut core, length) = match ty {
            FieldType::Date => {
                let mut core = open();
                core.split_paragraph_native(0, 0, 1, None).unwrap();
                (core, DATE.chars().count())
            }
            FieldType::Path => {
                let mut core = open();
                core.split_paragraph_native(0, 1, 0, None).unwrap();
                core.delete_paragraph_native(0, 0).unwrap();
                core.insert_text_native(0, 0, 0, "A").unwrap();
                (core, PATH.chars().count())
            }
            _ => {
                let mut core = DocumentCore::new_empty();
                core.create_blank_document_native().unwrap();
                core.insert_text_native(0, 0, 0, "A책갈피").unwrap();
                core.split_paragraph_native(0, 0, 1, None).unwrap();
                let place = BookmarkPlace {
                    section: 0,
                    para: 1,
                    cell_path: Vec::new(),
                    header_footer: None,
                };
                core.add_block_bookmark_native(&place, 0, 1, 3, "이름")
                    .unwrap();
                (core, 3)
            }
        };
        core.insert_equation_native(0, 0, 1, "x", 1000, 0).unwrap();
        core.merge_paragraph_native(0, 1).unwrap();
        core.delete_text_native(0, 0, 1, length).unwrap();
        core.insert_text_native(0, 0, 1, "새").unwrap();
        let saved = [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ]
        .map(|bytes| DocumentCore::from_bytes(&bytes).unwrap());
        for (format, doc) in ["화면", "HWP", "HWPX"]
            .into_iter()
            .zip(std::iter::once(&core).chain(&saved))
        {
            let para = &doc.document().sections[0].paragraphs[0];
            let marks: Vec<_> = (para.field_ranges.iter())
                .map(|range| (range.start_char_idx, range.end_char_idx))
                .collect();
            assert!(
                para.text.starts_with("A새"),
                "{ty:?} {format}: {}",
                para.text
            );
            assert_eq!(marks, [(2, 2)], "{ty:?} {format}");
        }
    }
}
