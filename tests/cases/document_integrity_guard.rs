//! 관계형 — 조판은 저장한 것의 함수다: 편집 화면과 그 문서를 HWP·HWPX로 저장해 다시 연 문서가
//! 쪽 수와 쪽마다 시작하는 문단에서 갈리지 않고, 편집을 모두 되돌리면 원본과 같다.
//! 주석 갱신: 2026-12-12 (Asia/Seoul). 새 파일이라 직전 파일 커밋이 없다.
//! 시각 측정(Visual Sweep)은 하지 않았다: 쪽 수·쪽 시작 자리·줄 좌표·저장 XML의 관계만 검사한다.
//!
//! 앱 무결성 검사(`desktop/scripts/template-integrity.ts`)가 53개 샘플에서 찾은 쪽 수 불일치
//! (편집 화면 n쪽, 저장본을 다시 열면 n±1쪽)를 엔진에서 다시는 놓치지 않으려고 둔다. 편집은 그
//! 검사의 `edit()`(첫 표 첫 칸에 글, 글이 있는 첫 본문 문단 앞에 글·굵게, 그 문단 끝에서 나누고 새
//! 문단에 글)와 AI 편집의 줄 넣기(첫 표 끝에 두 줄)이고, 단계마다 화면과 두 저장본을 견준다.
//! 되돌리기는 앱 이력과 같게 뒤에서부터 줄 넣기·칸 글은 스냅샷 복원, 본문 편집은 역연산(글 지우기·
//! 문단 합치기·글자 모양 되돌리기)이다. 역연산만 거친 상태도 따로 견준다.
//!
//! `samples/integrity/composite.{hwp,hwpx}`는 이 검사용 종합 문서다. 의미 없는 시험 글로 엔진이 뼈대를
//! 만들고 macOS 한컴 12.30에서 열어 HWP·HWPX로 각각 저장했다(한컴이 계산한 줄 배치 캐시가 든다). 담은 것:
//! 머리말·꼬리말, 각주 둘, 쪽 경계에서 다음 쪽으로 넘어간 글자처럼 취급하는 표(첫 표라 줄 넣기로 커진다),
//! 쪽 기준 쪽 아래 어울림 표, 한 줄 남김을 켠 긴 문단, 쪽 아래 가까운 문단 기준 위아래 배치 표,
//! 그림만 든 어울림 문단, 쪽을 넘어 나뉘는 표와 그 칸의 중첩 표, 쪽 나누기, 2단 구역과 그 안의 표.
//! 2026-12-12 한컴 상태 표시줄 쪽 수는 두 파일 모두 8쪽이다(`HANCOM_PAGES`). 저장자 이름은 지웠다.
//!
//! 아직 고치지 못한 결함은 `EXPECTED_FAILURES`에 (문서, 단계)와 까닭으로 둔다. 적은 단계만 실패해도
//! 되고 다른 단계는 통과해야 하며, 적은 단계가 통과하면 목록에서 지우라고 실패한다. 목록은 줄기만 한다.

#![cfg(not(target_arch = "wasm32"))]

use rhwp::model::control::Control;
use rhwp::DocumentCore;
use std::io::{Cursor, Read};

const MARK: &str = "무결성";
const NEW_PARAGRAPH: &str = "새 문단";
/// 종합 문서를 한컴 12.30에서 연 상태 표시줄 쪽 수.
const HANCOM_PAGES: &[(&str, u32)] = &[
    ("samples/integrity/composite.hwp", 8),
    ("samples/integrity/composite.hwpx", 8),
];

/// 앞 단계부터 견주는 단계 이름. 실패 문구는 `단계: ...`로 시작한다.
const STEPS: &[&str] = &[
    "연 그대로",
    "편집 뒤",
    "줄 넣기 뒤",
    "본문 편집 되돌린 뒤",
    "모두 되돌린 뒤",
];

/// 아직 고치지 못한 (문서, 단계)와 까닭. 그 단계만 실패해도 되고, 고쳐지면 테스트가 지우라고 알린다.
const EXPECTED_FAILURES: &[(&str, &str, &str)] = &[
    (
        "samples/byeolpyo4.hwp",
        "줄 넣기 뒤",
        "쪽 수 화면 25 · HWP 저장본 26 · HWPX 저장본 26",
    ),
    (
        "samples/hwp3-empty-cell.hwp",
        "본문 편집 되돌린 뒤",
        "문단 0 줄 좌표가 되돌리기 전과 다르다",
    ),
    (
        "samples/hwp3-sample.hwp",
        "줄 넣기 뒤",
        "HWP 저장본 11쪽 시작 문단이 화면과 다르다(93 → 98)",
    ),
    (
        "samples/hwp3-sample.hwp",
        "본문 편집 되돌린 뒤",
        "HWPX 구역 XML이 바이트 2888부터 다르다",
    ),
    (
        "samples/hwp3-sample10.hwp",
        "연 그대로",
        "HWP 저장본 40쪽 시작 문단이 화면과 다르다(1735 → 1734)",
    ),
    (
        "samples/hwp3-sample10.hwp",
        "편집 뒤",
        "HWP 저장본 2쪽 시작 문단이 화면과 다르다(24 → 23)",
    ),
    (
        "samples/hwp3-sample10.hwp",
        "줄 넣기 뒤",
        "HWP 저장본 2쪽 시작 문단이 화면과 다르다(24 → 23)",
    ),
    (
        "samples/hwp3-sample11.hwp",
        "본문 편집 되돌린 뒤",
        "같은 모양 글 조각이 합쳐져 HWPX 구역 XML이 바이트 5059부터 다르다",
    ),
    (
        "samples/hwp3-sample19.hwp",
        "본문 편집 되돌린 뒤",
        "HWPX 구역 XML이 바이트 9869부터 다르다",
    ),
    (
        "samples/hwpx/hwpx-02.hwpx",
        "모두 되돌린 뒤",
        "문단 5 줄 좌표가 원본과 다르다",
    ),
    (
        "samples/hwpx/issue2019_floating_form_74312.hwpx",
        "연 그대로",
        "HWP 저장본 5쪽 시작 문단이 화면과 다르다(72 → 73)",
    ),
    (
        "samples/hwpx/issue2019_floating_form_74312.hwpx",
        "편집 뒤",
        "HWP 저장본 6쪽 시작 문단이 화면과 다르다(73 → 74)",
    ),
    (
        "samples/hwpx/issue2019_floating_form_74312.hwpx",
        "줄 넣기 뒤",
        "HWP 저장본 6쪽 시작 문단이 화면과 다르다(73 → 74)",
    ),
    (
        "samples/hwpx/issue2019_floating_form_74312.hwpx",
        "본문 편집 되돌린 뒤",
        "문단 1 줄 좌표가 되돌리기 전과 다르다",
    ),
    (
        "samples/issue1891/80168_regulatory_analysis.hwpx",
        "본문 편집 되돌린 뒤",
        "문단 8 줄 좌표가 되돌리기 전과 다르다",
    ),
    (
        "samples/issue1949_giant_cell_nested_tables_perf.hwpx",
        "줄 넣기 뒤",
        "거대 셀 중첩 표: 쪽 수 화면 115 · HWP 저장본 116 · HWPX 저장본 116(고치는 중)",
    ),
    (
        "samples/issue2808_single_table_form_physical_ladder.hwpx",
        "본문 편집 되돌린 뒤",
        "쪽 수 되돌릴 상태 1 → 되돌린 화면 2",
    ),
    (
        "samples/issue4599/36374873_night_guard_log.hwpx",
        "본문 편집 되돌린 뒤",
        "같은 모양 글 조각이 합쳐져 HWPX 구역 XML이 바이트 59288부터 다르다",
    ),
    (
        "samples/issue5162_field_wraps_table.hwpx",
        "본문 편집 되돌린 뒤",
        "쪽 수 되돌릴 상태 1 → 되돌린 화면 2",
    ),
    (
        "samples/issue5880/rowbreak_fragment_overfill.hwpx",
        "본문 편집 되돌린 뒤",
        "문단 1 줄 좌표가 되돌리기 전과 다르다",
    ),
    (
        "samples/issue6111/56345_regulatory_impact_analysis.hwp",
        "편집 뒤",
        "HWP·HWPX 저장본 9쪽 시작 문단이 화면과 다르다(122 → 123)",
    ),
    (
        "samples/issue6111/56345_regulatory_impact_analysis.hwp",
        "줄 넣기 뒤",
        "HWP·HWPX 저장본 9쪽 시작 문단이 화면과 다르다(122 → 123)",
    ),
    (
        "samples/issue6111/56345_regulatory_impact_analysis.hwp",
        "본문 편집 되돌린 뒤",
        "쪽 수 되돌릴 상태 21 → 되돌린 화면 22",
    ),
    (
        "samples/issue6124/2737927_housing_evaluation_guideline.hwpx",
        "본문 편집 되돌린 뒤",
        "문단 1 줄 좌표가 되돌리기 전과 다르다",
    ),
    (
        "samples/issue6266/seizure_list_form_button.hwp",
        "본문 편집 되돌린 뒤",
        "같은 모양 글 조각이 합쳐져 HWPX 구역 XML이 바이트 2818부터 다르다",
    ),
    (
        "samples/issue8080/cell_nested_table_rows.hwp",
        "본문 편집 되돌린 뒤",
        "문단 1 줄 좌표가 되돌리기 전과 다르다",
    ),
    (
        "samples/issue8596/idol_goods_trimmed.hwpx",
        "본문 편집 되돌린 뒤",
        "HWPX 구역 XML이 바이트 4182부터 다르다",
    ),
    (
        "samples/issue8715/20579561_sangju_ltc_designation_criteria.hwp",
        "편집 뒤",
        "HWP·HWPX 저장본 9쪽 시작 문단이 화면과 다르다(13 → 11)",
    ),
    (
        "samples/issue8926/6540000-202500049-post-table-line-stored-page-reset.hwp",
        "본문 편집 되돌린 뒤",
        "문단 0 줄 좌표가 되돌리기 전과 다르다",
    ),
    (
        "samples/issue9032/tax_relief_form_date_code.hwp",
        "줄 넣기 뒤",
        "HWP 저장본 3쪽 시작 문단이 화면과 다르다(4 → 5)",
    ),
    (
        "samples/issue9032/tax_relief_form_date_code.hwp",
        "본문 편집 되돌린 뒤",
        "HWPX 구역 XML이 바이트 3290부터 다르다",
    ),
    (
        "samples/issue9216/regulatory-impact-nested-row-restart.hwp",
        "본문 편집 되돌린 뒤",
        "쪽 수 되돌릴 상태 10 → 되돌린 화면 11",
    ),
    (
        "samples/issue9807/narrow-portrait.hwp",
        "모두 되돌린 뒤",
        "문단 0 줄 좌표가 원본과 다르다",
    ),
    (
        "samples/issue_265.hwp",
        "줄 넣기 뒤",
        "HWP 저장본 11쪽 시작 문단이 화면과 다르다(93 → 98)",
    ),
    (
        "samples/issue_265.hwp",
        "본문 편집 되돌린 뒤",
        "HWPX 구역 XML이 바이트 2888부터 다르다",
    ),
    (
        "samples/section_column_spacing/multicol-first-5669.hwp",
        "모두 되돌린 뒤",
        "문단 1 줄 좌표가 원본과 다르다",
    ),
    (
        "samples/task2093/saved_single_line_spacing_after.hwpx",
        "모두 되돌린 뒤",
        "문단 1 줄 좌표가 원본과 다르다",
    ),
    (
        "samples/integrity/composite.hwp",
        "편집 뒤",
        "HWP·HWPX 저장본 3쪽 시작 문단이 화면과 다르다(24 → 23)",
    ),
    (
        "samples/integrity/composite.hwp",
        "줄 넣기 뒤",
        "HWP·HWPX 저장본 3쪽 시작 문단이 화면과 다르다(24 → 23)",
    ),
];

macro_rules! documents {
    ($($name:ident => $path:literal,)*) => {
        $(
            #[test]
            fn $name() {
                check($path);
            }
        )*
        const DOCUMENTS: &[&str] = &[$($path),*];
    };
}

documents! {
    byeolpyo1 => "samples/byeolpyo1.hwp",
    byeolpyo4 => "samples/byeolpyo4.hwp",
    hwp3_empty_cell => "samples/hwp3-empty-cell.hwp",
    hwp3_pagedef_1915 => "samples/hwp3-pagedef-1915.hwp",
    hwp3_sample => "samples/hwp3-sample.hwp",
    hwp3_sample10 => "samples/hwp3-sample10.hwp",
    hwp3_sample11 => "samples/hwp3-sample11.hwp",
    hwp3_sample19 => "samples/hwp3-sample19.hwp",
    hwp3_sample5_hwp5_v2018 => "samples/hwp3-sample5-hwp5-v2018.hwp",
    hwp3_sample5_hwp5_v2024 => "samples/hwp3-sample5-hwp5-v2024.hwp",
    hwp3_sample5_hwp5 => "samples/hwp3-sample5-hwp5.hwp",
    hwpx_2024_overseas_investment => "samples/hwpx/2024년 연간 해외직접투자 보도자료 _ ff.hwpx",
    hwpx_2025_q1_overseas_investment_hwp => "samples/hwpx/hancom-hwp/2025년 1분기 해외직접투자 보도자료f.hwp",
    hwpx_h_03_hwp => "samples/hwpx/hancom-hwp/hwpx-h-03.hwp",
    hwpx_02 => "samples/hwpx/hwpx-02.hwpx",
    issue2019_floating_form => "samples/hwpx/issue2019_floating_form_74312.hwpx",
    issue1891_regulatory_analysis => "samples/issue1891/80168_regulatory_analysis.hwpx",
    issue1949_giant_cell => "samples/issue1949_giant_cell_nested_tables_perf.hwpx",
    issue2808_single_table_form => "samples/issue2808_single_table_form_physical_ladder.hwpx",
    issue4599_night_guard_log => "samples/issue4599/36374873_night_guard_log.hwpx",
    issue5162_field_wraps_table => "samples/issue5162_field_wraps_table.hwpx",
    issue5524_compat_letterhead => "samples/issue5524_hangul2024_compat_letterhead.hwp",
    issue5880_rowbreak_fragment => "samples/issue5880/rowbreak_fragment_overfill.hwpx",
    issue6111_regulatory_impact => "samples/issue6111/56345_regulatory_impact_analysis.hwp",
    issue6124_housing_guideline => "samples/issue6124/2737927_housing_evaluation_guideline.hwpx",
    issue6266_seizure_list => "samples/issue6266/seizure_list_form_button.hwp",
    issue6542_mid_para_vpos_rewind => "samples/issue6542/156678235_mid_para_vpos_rewind.hwp",
    issue6712_home_letter => "samples/issue6712/한국어_2026년 8호 가정통신문_여름철 영유아 감염병 예방.hwp",
    issue6778_animal_welfare => "samples/issue6778/156757920-animal-welfare-husbandry-guidelines.hwp",
    issue7418_condense_letter_spacing => "samples/issue7418/condense_letter_spacing_m20-hancom-2024.hwpx",
    issue8080_cell_nested_table_rows => "samples/issue8080/cell_nested_table_rows.hwp",
    issue8478_span_page_bottom => "samples/issue8478/span_page_bottom-2020.hwp",
    issue8596_idol_goods => "samples/issue8596/idol_goods_trimmed.hwpx",
    issue8715_sangju_criteria => "samples/issue8715/20579561_sangju_ltc_designation_criteria.hwp",
    issue8855_host_below_header_table => "samples/issue8855/36388005-host-below-header-table.hwpx",
    issue8926_post_table_line_reset => "samples/issue8926/6540000-202500049-post-table-line-stored-page-reset.hwp",
    issue9032_tax_relief_form => "samples/issue9032/tax_relief_form_date_code.hwp",
    issue9216_nested_row_restart => "samples/issue9216/regulatory-impact-nested-row-restart.hwp",
    issue9419_kaf_appendix => "samples/issue9419/kaf_appendix_2020.hwpx",
    issue9807_narrow_portrait_converted => "samples/issue9807/narrow-portrait-converted.hwpx",
    issue9807_narrow_portrait_grouped => "samples/issue9807/narrow-portrait-grouped.hwpx",
    issue9807_narrow_portrait => "samples/issue9807/narrow-portrait.hwp",
    issue9807_paper_shapes_after => "samples/issue9807/paper-shapes-after-rhwp-conversion.hwpx",
    issue9807_paper_shapes_before => "samples/issue9807/paper-shapes-before-conversion.hwp",
    issue9807_same_page_shapes_after => "samples/issue9807/same-page-shapes-after-rhwp-group.hwpx",
    issue9807_same_page_shapes_before => "samples/issue9807/same-page-shapes-before-group.hwpx",
    issue_265 => "samples/issue_265.hwp",
    multi_table_001 => "samples/multi-table-001.hwp",
    para_unit_01 => "samples/para-unit-01.hwp",
    multicol_first_5669 => "samples/section_column_spacing/multicol-first-5669.hwp",
    task1725_footnote_tail => "samples/task1725/text_footnote_tail_overpagination.hwpx",
    task2093_single_line_spacing_after => "samples/task2093/saved_single_line_spacing_after.hwpx",
    task2097_eogu_geumji => "samples/task2097/18095317_eogu_geumji.hwp",
    integrity_composite_hwp => "samples/integrity/composite.hwp",
    integrity_composite_hwpx => "samples/integrity/composite.hwpx",
}

#[test]
fn composite_opens_with_hancom_page_count() {
    for (path, pages) in HANCOM_PAGES {
        let bytes = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path))
            .expect("샘플 읽기");
        let core = DocumentCore::from_bytes(&bytes).expect("문서 열기");
        assert_eq!(core.page_count(), *pages, "{path}: 한컴 쪽 수");
    }
}

#[test]
fn expected_failures_name_listed_documents() {
    for (path, step, _) in EXPECTED_FAILURES {
        assert!(
            DOCUMENTS.contains(path),
            "{path}: 검사 문서 목록에 없는 기대 실패입니다"
        );
        assert!(STEPS.contains(step), "{path}: 없는 단계 {step}");
    }
}

fn check(path: &str) {
    let failures = integrity_failures(path);
    let expected: Vec<_> = EXPECTED_FAILURES
        .iter()
        .filter(|(p, _, _)| *p == path)
        .collect();
    let at = |step: &str, failure: &String| failure.starts_with(&format!("{step}: "));
    let unexpected: Vec<_> = failures
        .iter()
        .filter(|f| !expected.iter().any(|(_, step, _)| at(step, f)))
        .map(String::as_str)
        .collect();
    assert!(
        unexpected.is_empty(),
        "{path}: 편집 화면과 저장본이 갈립니다\n  {}",
        unexpected.join("\n  ")
    );
    for (_, step, reason) in expected {
        assert!(
            failures.iter().any(|f| at(step, f)),
            "{path} {step}: 이제 통과합니다. EXPECTED_FAILURES 목록에서 지워 주세요 (적어 둔 까닭: {reason})"
        );
    }
}

/// 모든 구역 문단의 저장 줄 세로 좌표. 문단 번호는 구역을 가로질러 이어 센다.
fn line_positions(core: &DocumentCore) -> Vec<Vec<i32>> {
    core.document()
        .sections
        .iter()
        .flat_map(|section| &section.paragraphs)
        .map(|para| para.line_segs.iter().map(|ls| ls.vertical_pos).collect())
        .collect()
}

/// 쪽마다 처음 놓인 본문 문단(구역을 가로질러 이어 센 번호). 쪽 수가 같아도 쪽 나눔 자리가 갈리면 드러난다.
/// 글자 자리는 보지 않는다: 저장 형식에 따라 문단 앞 개체 수가 달라 같은 줄도 자리 값이 다르다.
fn page_starts(core: &DocumentCore) -> Vec<String> {
    // 본문에 설 자리가 없는 쪽은 null이다. 쪽 차례가 밀리지 않게 빈 자리로 둔다.
    let json = core
        .page_caret_starts()
        .expect("쪽 시작 자리")
        .replace("null", "{\"para\":-,}");
    json.split("\"para\":")
        .skip(1)
        .map(|s| s.split(',').next().unwrap_or("").to_string())
        .collect()
}

fn paragraph_count(core: &DocumentCore) -> usize {
    core.document()
        .sections
        .iter()
        .map(|section| section.paragraphs.len())
        .sum()
}

fn export(core: &DocumentCore, hwpx: bool) -> Result<Vec<u8>, String> {
    // 앱 저장(exportHwpWithReport·exportHwpxWithReport)과 같은 직렬화 경로다.
    if hwpx {
        core.export_hwpx_native()
    } else {
        core.export_hwp_with_adapter_snapshot()
    }
    .map_err(|e| format!("{e:?}"))
}

/// HWPX 저장본의 구역 XML. 쪽 원점·줄 좌표(lineseg)가 여기에 적힌다.
fn section_xml(hwpx: &[u8]) -> Vec<(String, String)> {
    let mut archive = zip::ZipArchive::new(Cursor::new(hwpx)).expect("HWPX ZIP");
    let mut sections = Vec::new();
    for index in 0..archive.len() {
        let mut file = archive.by_index(index).expect("ZIP 항목");
        let name = file.name().expect("항목 이름").into_owned();
        if name.starts_with("Contents/section") {
            let mut xml = String::new();
            file.read_to_string(&mut xml).expect("구역 XML 읽기");
            sections.push((name, xml));
        }
    }
    sections.sort();
    sections
}

/// 편집 화면과 두 저장본을 다시 연 문서의 쪽 수와 쪽 시작 자리를 견준다.
fn compare_saved(core: &DocumentCore, step: &str, failures: &mut Vec<String>) {
    let live = core.page_count();
    let live_starts = page_starts(core);
    let live_paragraphs = paragraph_count(core);
    let mut pages = Vec::new();
    for (format, hwpx) in [("HWP", false), ("HWPX", true)] {
        let reopened = export(core, hwpx).and_then(|bytes| {
            DocumentCore::from_bytes(&bytes).map_err(|e| format!("다시 열기 {e:?}"))
        });
        match reopened {
            Ok(saved) => {
                pages.push(saved.page_count().to_string());
                let saved_starts = page_starts(&saved);
                // HWP3 원본을 HWP로 저장하면 합성 문단 수가 달라질 수 있어, 문단 수가 같을 때만 견준다.
                if saved.page_count() == live
                    && paragraph_count(&saved) == live_paragraphs
                    && saved_starts != live_starts
                {
                    let page = live_starts
                        .iter()
                        .zip(&saved_starts)
                        .position(|(a, b)| a != b)
                        .unwrap_or(0);
                    failures.push(format!(
                        "{step}: {format} 저장본 {}쪽 시작 문단 화면 {} → 저장본 {}",
                        page + 1,
                        live_starts[page],
                        saved_starts[page]
                    ));
                }
            }
            Err(error) => {
                pages.push("?".into());
                failures.push(format!("{step}: {format} 저장 실패 {error}"));
            }
        }
    }
    if pages.iter().any(|p| *p != live.to_string()) {
        failures.push(format!(
            "{step}: 쪽 수 화면 {live} · HWP 저장본 {} · HWPX 저장본 {}",
            pages[0], pages[1]
        ));
    }
}

fn first_table(core: &DocumentCore) -> Option<(usize, usize)> {
    core.document().sections[0]
        .paragraphs
        .iter()
        .enumerate()
        .find_map(|(para, p)| {
            p.controls
                .iter()
                .position(|c| matches!(c, Control::Table(_)))
                .map(|control| (para, control))
        })
}

fn table_rows(core: &DocumentCore, (para, control): (usize, usize)) -> u16 {
    match &core.document().sections[0].paragraphs[para].controls[control] {
        Control::Table(table) => table.row_count,
        _ => unreachable!("표 컨트롤"),
    }
}

/// 되돌린 문서가 견줄 상태: 쪽 수, 저장 줄 좌표, HWPX 구역 XML.
struct State {
    pages: u32,
    lines: Vec<Vec<i32>>,
    xml: Result<Vec<(String, String)>, String>,
}

fn state(core: &DocumentCore) -> State {
    State {
        pages: core.page_count(),
        lines: line_positions(core),
        xml: export(core, true).map(|b| section_xml(&b)),
    }
}

/// 되돌린 문서가 `want`와 쪽 수·줄 좌표·HWPX 구역 XML에서 같은지 본다.
fn compare_state(core: &DocumentCore, want: &State, step: &str, failures: &mut Vec<String>) {
    let got = state(core);
    if got.pages != want.pages {
        failures.push(format!(
            "{step}: 쪽 수 되돌릴 상태 {} → 되돌린 화면 {}",
            want.pages, got.pages
        ));
    }
    if got.lines != want.lines {
        let para = got
            .lines
            .iter()
            .zip(&want.lines)
            .position(|(a, b)| a != b)
            .unwrap_or(got.lines.len().min(want.lines.len()));
        failures.push(format!(
            "{step}: 이어 센 문단 {para} 줄 좌표 {:?} → {:?}",
            want.lines.get(para),
            got.lines.get(para)
        ));
    }
    match (&want.xml, &got.xml) {
        (Ok(want), Ok(got)) => {
            if let Some(((name, a), (_, b))) = want.iter().zip(got).find(|((_, a), (_, b))| a != b)
            {
                let at = a.bytes().zip(b.bytes()).take_while(|(x, y)| x == y).count();
                let around = |s: &str| {
                    let from = s.floor_char_boundary(at.saturating_sub(80));
                    let to = s.ceil_char_boundary((at + 80).min(s.len()));
                    s[from..to].to_string()
                };
                failures.push(format!(
                    "{step}: HWPX {name} 바이트 {at}부터 다름\n    되돌릴 상태 …{}…\n    되돌림 …{}…",
                    around(a),
                    around(b)
                ));
            } else if want.len() != got.len() {
                failures.push(format!(
                    "{step}: HWPX 구역 수 {} → {}",
                    want.len(),
                    got.len()
                ));
            }
        }
        (Err(e), _) | (_, Err(e)) => failures.push(format!("{step}: HWPX 저장 실패 {e}")),
    }
}

fn integrity_failures(path: &str) -> Vec<String> {
    let bytes = std::fs::read(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(path))
        .expect("샘플 읽기");
    let mut core = DocumentCore::from_bytes(&bytes).expect("문서 열기");
    let mut failures = Vec::new();

    // 1. 연 그대로 저장
    let original = state(&core);
    compare_saved(&core, "연 그대로", &mut failures);

    // 2. 앱 무결성 검사의 `edit()`: 첫 표 첫 칸 글, 글이 있는 첫 본문 문단 앞 글·굵게·끝에서 나누기·새 문단 글.
    let paragraphs = &core.document().sections[0].paragraphs;
    let table = first_table(&core);
    let text_para = paragraphs.iter().position(|p| !p.text.trim().is_empty());
    let mark = MARK.chars().count();
    // 앱은 칸 타자와 줄 넣기를 스냅샷으로 되돌린다(`#snapshotEdit`). 그 앞 상태를 잡아 둔다.
    let before_cell = table.map(|_| core.save_snapshot_native());
    if let Some((host, control)) = table {
        core.insert_text_in_cell_native(0, host, control, 0, 0, 0, MARK)
            .expect("칸 글 넣기");
    }
    let before_body = table.map(|_| state(&core));
    let mut plain_shape = 0;
    if let Some(index) = text_para {
        core.insert_text_native(0, index, 0, MARK).expect("글 넣기");
        plain_shape = core.document().sections[0].paragraphs[index]
            .char_shape_id_at(0)
            .expect("넣은 글의 글자 모양");
        core.apply_char_format_native(0, index, 0, mark, r#"{"bold":true}"#)
            .expect("굵게");
        let end = core.document().sections[0].paragraphs[index]
            .text
            .chars()
            .count();
        core.split_paragraph_native(0, index, end, None)
            .expect("문단 나누기");
        core.insert_text_native(0, index + 1, 0, NEW_PARAGRAPH)
            .expect("새 문단 글");
    }
    compare_saved(&core, "편집 뒤", &mut failures);

    // 3. 앱 AI 편집의 `doc.table_rows`(count 2, 위치 생략)처럼 첫 표 끝 줄 뒤에 두 줄을 넣는다.
    // 본문 편집이 표 문단을 옮겼을 수 있어 다시 찾는다.
    let before_rows = table
        .and_then(|_| first_table(&core))
        .map(|(host, control)| {
            let snapshot = core.save_snapshot_native();
            for _ in 0..2 {
                let last = table_rows(&core, (host, control)) - 1;
                core.insert_table_row_native(0, host, control, last, true)
                    .expect("줄 넣기");
            }
            compare_saved(&core, "줄 넣기 뒤", &mut failures);
            snapshot
        });

    // 4. 앱 이력처럼 뒤에서부터 되돌린다: 줄 넣기는 스냅샷, 본문 편집은 역연산, 칸 글은 스냅샷.
    if let Some(snapshot) = before_rows {
        core.restore_snapshot_native(snapshot)
            .expect("줄 넣기 되돌리기");
    }
    if let Some(index) = text_para {
        core.delete_text_native(0, index + 1, 0, NEW_PARAGRAPH.chars().count())
            .expect("새 문단 글 지우기");
        core.merge_paragraph_native(0, index + 1)
            .expect("문단 합치기");
        core.set_char_shape_id_native(0, index, 0, mark, plain_shape)
            .expect("굵게 되돌리기");
        core.delete_text_native(0, index, 0, mark)
            .expect("글 지우기");
    }
    match (before_cell, before_body) {
        (Some(snapshot), Some(before_body)) => {
            compare_state(&core, &before_body, "본문 편집 되돌린 뒤", &mut failures);
            core.restore_snapshot_native(snapshot)
                .expect("칸 글 되돌리기");
            compare_state(&core, &original, "모두 되돌린 뒤", &mut failures);
        }
        _ => compare_state(&core, &original, "모두 되돌린 뒤", &mut failures),
    }
    failures
}
