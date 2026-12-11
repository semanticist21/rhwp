//! 관계형 — 맨 앞 문단 끝에서 나눈 뒤 다시 합치면(되돌리기) 저장 줄 좌표와 쪽 수가 원본과 같다.
//! 주석 갱신: 2026-12-12T12:00:00+09:00. 시각 측정(Visual Sweep)은 하지 않았다: 줄 좌표와 쪽 수 관계만 검사한다.
//!
//! 쪽이 가득 찬 문서의 첫 쪽에서 문단을 나누면 뒤 내용이 한 줄 밀려 본문 바닥을 넘고, 뒤 쪽들의
//! 저장 쪽 원점(vpos 되감김)은 옛 경계라 흐름에 이어진다. 합치기는 한 줄을 도로 당길 뿐 그 쪽
//! 원점을 다시 만들 수 없어, 되돌린 문서가 저장 쪽 경계 대신 자체 흐름으로 쪽을 나눴다
//! (hwp3-sample5-hwp5: 64쪽 → 되돌린 뒤 65쪽).

#![cfg(not(target_arch = "wasm32"))]

use rhwp::DocumentCore;
use std::path::PathBuf;

fn line_positions(core: &DocumentCore) -> Vec<Vec<i32>> {
    core.document().sections[0]
        .paragraphs
        .iter()
        .map(|para| para.line_segs.iter().map(|ls| ls.vertical_pos).collect())
        .collect()
}

fn page_origins(positions: &[Vec<i32>]) -> usize {
    positions
        .iter()
        .flatten()
        .skip(1)
        .filter(|&&vpos| vpos == 0)
        .count()
}

#[test]
fn undoing_top_split_restores_stored_page_origins() {
    for source in [
        "samples/hwp3-sample5-hwp5.hwp",
        "samples/hwp3-sample5-hwp5-v2018.hwp",
        "samples/hwp3-sample5-hwp5-v2024.hwp",
    ] {
        let bytes =
            std::fs::read(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(source)).expect(source);
        let mut core = DocumentCore::from_bytes(&bytes).expect("문서 로드");
        let pages = core.page_count();
        let original = line_positions(&core);
        let end = core.document().sections[0].paragraphs[0]
            .text
            .chars()
            .count();

        core.split_paragraph_native(0, 0, end, None)
            .expect("문단 나누기");
        let split = line_positions(&core);
        assert!(
            page_origins(&split) < page_origins(&original),
            "{source}: 나누기가 뒤 쪽 저장 원점을 흐름에 잇지 않아 검사 전제가 성립하지 않는다"
        );

        core.merge_paragraph_native(0, 1).expect("문단 합치기");
        assert_eq!(
            line_positions(&core),
            original,
            "{source}: 되돌린 문서의 줄 좌표"
        );
        assert_eq!(core.page_count(), pages, "{source}: 되돌린 문서의 쪽 수");
    }
}
