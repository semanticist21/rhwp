//! 관계형: 행을 넣은 HWP3 문서의 편집 화면과 HWP·HWPX 저장본을 표 쪽 소속·표 줄 높이·쪽 수로 견준다.
//! 주석 갱신: 2026-12-12 21:57 KST. 직전 변경은 2026-12-12 02:19 KST, afe85055d1.
//! 래스터 시각 일치율은 측정하지 않았다. 쪽 소속과 쪽 수의 일치만 검사하며 절대 좌표를 고정하지 않는다.
//! 근거: 행 2개 넣기를 포함한 앱 AI 편집의 저장본을 macOS 한컴 HWP에서 열면 HWP·HWPX 모두
//! `hwp3-pagedef-1915`는 2쪽(커진 표는 앞 문단 다음 쪽에서 시작), `hwp3-sample19`는 2쪽이다
//! (2026-12-12 상태줄·화면 확인). 편집 화면과 두 저장본이 표 쪽과 쪽 수에서 갈리지 않아야 한다.
//! 본문보다 높은 표의 쪽 나눔은 조판 경로마다 다르게 다뤄 `hwp3-pagedef-1915`는 표가 시작하는 쪽만 견준다.
//!
//! 한컴은 행을 넣으면 표가 홀로 소유한 줄의 높이와 뒤 문단 vpos를 함께 다시 적는다. 행 삽입이
//! 옛 줄 높이를 남기면 저장 줄을 따르는 조판(HWP3 원본과 그 HWPX 저장본)은 커진 표를 옛 높이로
//! 앞 문단의 쪽에 끼워 1쪽으로 그리고, HWP 저장본은 표를 다음 쪽으로 넘겨 2쪽이 된다.
//! 표가 자라 앞 쪽이 넘치면 파서가 HWP3 자연 쪽 경계에서 만든 합성 쪽 나눔도 옛 자리다.
//! 남기면 넘친 문단만 든 쪽이 하나 더 생겨, 합성 나눔을 쓰지 않는 HWP 저장본보다 한 쪽 많다
//! (`hwp3-sample11`: 줄 높이만 고치고 나눔을 두면 편집 화면·HWPX 152쪽, HWP 151쪽).
use rhwp::model::control::Control;
use rhwp::DocumentCore;

fn load(sample: &str) -> DocumentCore {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(sample);
    DocumentCore::from_bytes(&std::fs::read(path).expect("sample")).expect("parse")
}

/// 앱의 표 목록처럼 본문 첫 표를 고른다.
fn first_table(core: &DocumentCore) -> (usize, usize) {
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
        .expect("본문 표")
}

/// 앱의 `doc.table_rows`(count 2, 위치 생략)처럼 마지막 행 뒤에 두 행을 넣는다.
fn insert_two_rows(core: &mut DocumentCore, (para, control): (usize, usize)) {
    for _ in 0..2 {
        let last = match &core.document().sections[0].paragraphs[para].controls[control] {
            Control::Table(table) => table.row_count - 1,
            _ => panic!("표"),
        };
        core.insert_table_row_native(0, para, control, last, true)
            .expect("행 넣기");
    }
}

fn reopened(core: &DocumentCore) -> [DocumentCore; 2] {
    let hwp = core.export_hwp_native().expect("HWP 저장");
    let hwpx = core.export_hwpx_native().expect("HWPX 저장");
    [
        DocumentCore::from_bytes(&hwp).expect("HWP 다시 열기"),
        DocumentCore::from_bytes(&hwpx).expect("HWPX 다시 열기"),
    ]
}

fn page_of(core: &DocumentCore, para: usize) -> u32 {
    let json = core.get_page_of_position_native(0, para).expect("쪽");
    let page = json.split("\"page\":").nth(1).expect("page 필드");
    page.trim_end_matches('}').parse().expect("쪽 번호")
}

/// 표 줄 높이가 표 외곽 높이와 같고, 표가 앞 문단 다음 쪽에서 시작하는가.
fn owned_line_layout(core: &DocumentCore, (host, control): (usize, usize), label: &str) -> u32 {
    let para = &core.document().sections[0].paragraphs[host];
    let Control::Table(table) = &para.controls[control] else {
        panic!("{label}: 표 문단");
    };
    assert!(table.common.treat_as_char, "{label}: 글자처럼 취급 표");
    let outer = i64::from(table.common.height)
        + i64::from(table.outer_margin_top)
        + i64::from(table.outer_margin_bottom);
    assert_eq!(
        i64::from(para.line_segs[0].line_height),
        outer,
        "{label}: 표가 소유한 줄의 높이"
    );
    let table_page = page_of(core, host);
    assert!(
        table_page > page_of(core, host - 1),
        "{label}: 본문보다 높은 표는 앞 문단 다음 쪽에서 시작"
    );
    table_page
}

#[test]
fn inserted_rows_resize_owned_tac_line_and_survive_save() {
    let mut core = load("samples/hwp3-pagedef-1915.hwp");
    let table = first_table(&core);
    insert_two_rows(&mut core, table);
    let live = owned_line_layout(&core, table, "편집 화면");
    for (saved, label) in reopened(&core).iter().zip(["HWP 저장본", "HWPX 저장본"]) {
        assert_eq!(
            owned_line_layout(saved, table, label),
            live,
            "{label}: 표 쪽"
        );
    }
}

#[test]
fn overflow_from_inserted_rows_drops_stale_hwp3_natural_break() {
    for sample in ["samples/hwp3-sample11.hwp", "samples/hwp3-sample19.hwp"] {
        let mut core = load(sample);
        let table = first_table(&core);
        insert_two_rows(&mut core, table);
        let live = core.page_count();
        for (saved, label) in reopened(&core).iter().zip(["HWP", "HWPX"]) {
            assert_eq!(saved.page_count(), live, "{sample}: {label} 저장본 쪽 수");
        }
    }
}

#[test]
fn a_moved_table_keeps_its_following_line_when_the_line_fits() {
    let mut core = load("samples/issue9032/tax_relief_form_date_code.hwp");
    let table = first_table(&core);
    insert_two_rows(&mut core, table);
    for doc in std::iter::once(&core).chain(reopened(&core).iter()) {
        let host = table.0;
        let page = page_of(doc, host);
        assert!(page > page_of(doc, host - 1));
        // 표만 다음 쪽으로 넘어갔을 때 이미 쓴 줄간격을 한 번 더 더하면
        // 바로 뒤 담당자 줄도 밀린다. 그다음 줄은 같은 쪽에 들어갈 자리가 없다.
        assert_eq!(page_of(doc, host + 1), page);
        assert!(page_of(doc, host + 2) > page);
    }
}
