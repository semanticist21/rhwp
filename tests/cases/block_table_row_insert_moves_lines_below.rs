//! 관계형: 문단 기준 위아래 배치 표에 행을 넣은 뒤 표 아래 저장 줄이 새 표 아래 끝을 따르는지 견준다.
//! 주석 갱신: 2026-12-12 (Asia/Seoul). 새 파일이라 직전 파일 커밋이 없다.
//! 래스터 시각 일치율은 측정하지 않았다. 저장 줄 vpos와 표 아래 끝의 앞뒤 관계만 검사하며 절대 좌표를 고정하지 않는다.
//! 근거: `36374873_night_guard_log.hwpx`의 첫 표(글 위아래, 문단 기준)에 앱 AI 편집처럼 행 2개를
//! 넣은 저장본(`36374873_night_guard_log_edited.hwpx`)을 macOS 한컴 HWP에서 열면 뒤 문단은 커진 표
//! 아래에서 시작하고 겹치지 않는다(2026-12-12 화면 확인).
//!
//! 위아래 배치 표는 줄을 소유하지 않으므로 표가 홀로 소유한 줄의 높이를 고치는 경로를 타지 않는다.
//! 행을 넣어도 뒤 문단 vpos가 옛 표 아래 끝에 남으면, 저장 줄을 따르는 HWPX 재열기 조판이 뒤
//! 문단을 커진 표 안쪽 자리에 두어 HWP 저장본·편집 화면과 쪽 나눔이 갈린다.
use rhwp::model::control::Control;
use rhwp::DocumentCore;

const SAMPLE: &str = "samples/issue4599/36374873_night_guard_log.hwpx";

/// (표 문단, 표 컨트롤): 앱의 표 목록처럼 본문 첫 표.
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

/// 표 아래 끝(HWPUNIT)과 다음 문단 첫 줄 vpos.
fn bottom_and_next(core: &DocumentCore, (host, control): (usize, usize)) -> (i64, i64) {
    let paragraphs = &core.document().sections[0].paragraphs;
    let Control::Table(table) = &paragraphs[host].controls[control] else {
        panic!("표 문단");
    };
    assert!(
        !table.common.treat_as_char,
        "위아래 배치(글자처럼 취급 아님) 표"
    );
    let bottom = i64::from(paragraphs[host].line_segs[0].vertical_pos)
        + i64::from(table.common.vertical_offset as i32)
        + i64::from(table.common.height);
    (
        bottom,
        i64::from(paragraphs[host + 1].line_segs[0].vertical_pos),
    )
}

#[test]
fn rows_inserted_into_a_block_table_move_the_lines_below_it() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(SAMPLE);
    let mut core = DocumentCore::from_bytes(&std::fs::read(path).expect("sample")).expect("parse");
    let target = first_table(&core);
    let (bottom, next) = bottom_and_next(&core, target);
    assert!(
        next >= bottom,
        "원본도 뒤 문단이 표 아래에 있다: {next} < {bottom}"
    );

    for _ in 0..2 {
        let last = match &core.document().sections[0].paragraphs[target.0].controls[target.1] {
            Control::Table(table) => table.row_count - 1,
            _ => panic!("표"),
        };
        core.insert_table_row_native(0, target.0, target.1, last, true)
            .expect("행 넣기");
    }
    let (grown, moved) = bottom_and_next(&core, target);
    assert!(grown > bottom, "행을 넣으면 표가 자란다");
    assert_eq!(
        moved - next,
        grown - bottom,
        "뒤 문단은 표가 자란 만큼 내려간다"
    );

    let hwpx = core.export_hwpx_native().expect("HWPX 저장");
    let reopened = DocumentCore::from_bytes(&hwpx).expect("HWPX 다시 열기");
    let (bottom, next) = bottom_and_next(&reopened, target);
    assert!(
        next >= bottom,
        "HWPX 저장본도 뒤 문단이 표 아래: {next} < {bottom}"
    );
    assert_eq!(
        reopened.page_count(),
        core.page_count(),
        "HWPX 저장본과 편집 화면의 쪽 수"
    );
}
