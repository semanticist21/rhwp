//! 고정형(쪽 수)·관계형(편집 화면 = 저장 후 다시 연 문서): 쪽에 걸친 표의 다른 칸을 고친 뒤 저장해도 한 줄이 그림 양옆으로 나뉜 조각의 vpos와 표 높이(sz)를 그대로 둔다.
//! 주석 갱신: 2026-12-11 KST. 기준 쪽 수는 독립 한컴 2020 Print PDF
//! `pdf/issue6712/한국어_2026년 8호 가정통신문_여름철 영유아 감염병 예방-2020.pdf`의 2쪽이다.
//! 이 검사는 Visual Sweep 수치를 고정하지 않는다(미측정). 쪽 수와 저장 줄·표 높이의 보존만 본다.
//!
//! 셋째 행 칸은 그림을 가운데 둔 줄을 같은 vpos의 두 조각(앞 조각 FIRST, 뒤 조각 LAST)으로 저장한다.
//! 첫 칸을 고친 표의 저장 사다리 되쓰기가 뒤 조각을 되감김으로 읽어 앞 줄 높이만큼 내리면, 다시 연 문서의
//! 칸이 그만큼 길어져 2쪽 표가 3쪽으로 넘쳤다. 표 높이는 넘친 행이 없으면 한컴처럼 저장값을 둔다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::LineSeg;

const SAMPLE: &str = "samples/issue6712/한국어_2026년 8호 가정통신문_여름철 영유아 감염병 예방.hwp";

fn open(bytes: &[u8]) -> DocumentCore {
    DocumentCore::from_bytes(bytes).expect("문서를 연다")
}

/// 본문 문단 0의 표(컨트롤 2): 표 높이와 셋째 행 칸(칸 3)의 줄 사다리.
fn table_state(core: &DocumentCore) -> (u32, Vec<Vec<(u32, i32)>>) {
    let Control::Table(table) = &core.document().sections[0].paragraphs[0].controls[2] else {
        panic!("문단 0 컨트롤 2는 표다");
    };
    let ladder = table.cells[3]
        .paragraphs
        .iter()
        .map(|para| {
            para.line_segs
                .iter()
                .map(|seg: &LineSeg| (seg.text_start, seg.vertical_pos))
                .collect()
        })
        .collect();
    (table.common.height, ladder)
}

#[test]
fn edited_split_table_reopens_with_live_pages_and_fragment_rows() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(SAMPLE);
    let bytes = std::fs::read(&path).expect("표본을 읽는다");
    let original = open(&bytes);
    assert_eq!(original.page_count(), 2, "한컴 Print는 2쪽이다");
    let (height, ladder) = table_state(&original);
    assert!(
        ladder
            .iter()
            .flatten()
            .collect::<Vec<_>>()
            .windows(2)
            .any(|pair| pair[0].1 == pair[1].1),
        "표본의 셋째 행 칸에 같은 vpos로 나뉜 줄 조각이 있어야 한다"
    );

    let mut core = open(&bytes);
    core.insert_text_in_cell_native(0, 0, 2, 0, 0, 0, "무결성")
        .expect("첫 칸에 글을 넣는다");
    assert_eq!(core.page_count(), 2, "편집 화면은 2쪽이다");

    for (format, saved) in [
        ("HWP", core.export_hwp_native().expect("HWP로 저장한다")),
        ("HWPX", core.export_hwpx_native().expect("HWPX로 저장한다")),
    ] {
        let reopened = open(&saved);
        assert_eq!(
            reopened.page_count(),
            2,
            "{format} 저장본을 다시 열면 편집 화면과 같은 2쪽이다"
        );
        let (saved_height, saved_ladder) = table_state(&reopened);
        assert_eq!(
            saved_height, height,
            "{format}: 넘친 행이 없으면 표 높이(sz)를 그대로 둔다"
        );
        assert_eq!(
            saved_ladder, ladder,
            "{format}: 고치지 않은 칸의 줄 조각 vpos를 그대로 둔다"
        );
    }
}
