//! 편집한 자리 아래의 본문은 사용자가 나눈 자리까지 새로 흐른다. 저장된 자동 쪽 시작은 위 내용이 그대로일 때만
//! 쪽을 연다. 기댓값은 한컴 2024에서 같은 편집을 한 화면, HWP 저장본, HWPX 저장본의 쪽 시작이다(2026-12-30 측정,
//! 셋이 같다).
//! 주석 갱신: 2026-12-31 KST(+09:00).
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;

const PNG: [u8; 65] = [
    0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A, 0x00, 0x00, 0x00, 0x0D, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1F, 0x15, 0xC4,
    0x89, 0x00, 0x00, 0x00, 0x0A, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9C, 0x63, 0x00, 0x01, 0x00, 0x00,
    0x05, 0x00, 0x01, 0x0D, 0x0A, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4E, 0x44, 0xAE, 0x42, 0x60,
    0x82,
];

/// 쪽마다 맨 앞에 놓인 문단.
fn page_starts(doc: &DocumentCore) -> Vec<usize> {
    (0..doc.page_count())
        .map(|page| {
            let items = doc.dump_page_items(Some(page));
            let at = items.find(" pi=").expect("쪽의 첫 문단") + 4;
            let digits = items[at..].bytes().take_while(u8::is_ascii_digit).count();
            items[at..at + digits].parse().expect("문단 번호")
        })
        .collect()
}

#[derive(Clone, Copy)]
enum Edit {
    Enters(usize),
    Picture(u32),
}

/// (표 문단, 편집, 1부터 센 첫 쪽, 그 쪽부터의 쪽 시작).
type Case = (usize, Edit, usize, &'static [usize]);

fn check((host, edit, first, starts): Case) {
    let bytes = std::fs::read("samples/hwp3-sample16.hwp").expect("샘플");
    let mut doc = DocumentCore::from_bytes(&bytes).expect("열기");
    assert_eq!(doc.page_count(), 64);
    match edit {
        Edit::Enters(count) => {
            for _ in 0..count {
                doc.split_paragraph_in_cell_native(0, host, 0, 0, 0, 0, None)
                    .expect("칸 엔터");
            }
        }
        Edit::Picture(height) => {
            doc.insert_picture_in_cell_native(
                0,
                host,
                0,
                &[(0, 0, 0)],
                &PNG,
                3000,
                height,
                1,
                1,
                "png",
                "",
                None,
                None,
            )
            .expect("칸 그림");
        }
    }
    let live = page_starts(&doc);
    assert_eq!(&live[first - 1..][..starts.len()], starts, "{host}");
    assert_eq!(live.len(), 65, "{host}");
    for saved in [doc.export_hwp_native(), doc.export_hwpx_native()] {
        let opened = DocumentCore::from_bytes(&saved.expect("저장")).expect("다시 열기");
        assert_eq!(page_starts(&opened), live, "{host} 다시 연 문서");
    }
}

#[test]
fn a_picture_in_the_table_at_414_moves_the_page_starts_below() {
    let starts = &[414, 425, 437, 448, 458, 470];
    check((414, Edit::Picture(5325), 20, starts));
    check((414, Edit::Picture(12000), 20, starts));
}

#[test]
fn one_enter_in_the_table_at_430_moves_the_page_starts_below() {
    let starts = &[426, 439, 449, 460, 472, 486];
    check((430, Edit::Enters(1), 21, starts));
}

#[test]
fn a_taller_table_at_605_moves_the_page_starts_below() {
    let starts = &[600, 606, 609, 611, 615, 623];
    check((605, Edit::Enters(3), 35, starts));
    check((605, Edit::Picture(8000), 35, starts));
}

#[test]
fn a_taller_table_at_197_moves_the_page_starts_below() {
    check((197, Edit::Enters(3), 9, &[197, 202, 228, 250, 270]));
    check((197, Edit::Picture(18000), 9, &[197, 200, 224, 247, 266]));
}

#[test]
fn a_tall_picture_in_the_table_at_758_moves_the_page_starts_below() {
    let starts = &[760, 774, 781, 790, 804];
    check((758, Edit::Picture(30000), 48, starts));
}
