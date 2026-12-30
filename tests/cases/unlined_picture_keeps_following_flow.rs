//! 저장 줄이 없는 문단(다시 연 HWPX의 글자처럼 취급한 그림) 앞뒤를 고쳐도 아래 문단은 늘고 준 만큼만 움직인다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::wasm_api::HwpDocument;

const PNG: &[u8] = include_bytes!("../../assets/logo/logo-32.png");
/// 글자처럼 취급한 그림만 든 문단.
const PICTURE: usize = 6;
const LINE: i32 = 1600;

fn tops(doc: &HwpDocument) -> Vec<Option<i32>> {
    let paragraphs = doc.document().sections[0].paragraphs.iter();
    paragraphs
        .map(|p| p.line_segs.first().map(|line| line.vertical_pos))
        .collect()
}

/// 그림 아래 네 문단의 자리. 위에서 문단을 넣고 빼도 끝에서부터 세면 같은 문단이다.
fn below(doc: &HwpDocument) -> Vec<i32> {
    let tops = tops(doc);
    tops[tops.len() - 4..]
        .iter()
        .map(|top| top.unwrap())
        .collect()
}

#[test]
fn paragraphs_below_a_picture_without_lines_move_only_by_the_edit() {
    let mut source = HwpDocument::create_empty();
    source.create_blank_document_native().unwrap();
    for para in 0..10 {
        source.insert_text_native(0, para, 0, "가나").unwrap();
        source.split_paragraph_native(0, para, 2, None).unwrap();
    }
    source.insert_text_native(0, 10, 0, "끝").unwrap();
    source.delete_text_native(0, PICTURE, 0, 2).unwrap();
    source
        .insert_picture_native(
            0,
            PICTURE,
            0,
            &[],
            PNG,
            7500,
            7500,
            32,
            32,
            "png",
            "",
            None,
            None,
        )
        .unwrap();
    source.document_mut().sections[0].paragraphs[PICTURE]
        .line_segs
        .clear();
    let hwp = source.export_hwp_with_adapter_snapshot().unwrap();
    let hwpx = source.export_hwpx_native().unwrap();
    for bytes in [&hwp, &hwpx] {
        assert_eq!(
            tops(&HwpDocument::from_bytes(bytes).unwrap())[PICTURE],
            None
        );
    }

    for (format, bytes) in [("HWP", &hwp), ("HWPX", &hwpx)] {
        let open = || HwpDocument::from_bytes(bytes).unwrap();
        let before = below(&open());
        let moved =
            |lines: i32| -> Vec<i32> { before.iter().map(|top| top + lines * LINE).collect() };
        for para in [0, 3, PICTURE - 1] {
            for offset in 0..=2 {
                let name = format!("{format} {para}:{offset}");
                let mut doc = open();
                doc.split_paragraph_native(0, para, offset, None).unwrap();
                assert_eq!(below(&doc), moved(1), "{name} 나누기");
                doc.merge_paragraph_native(0, para + 1).unwrap();
                assert_eq!(below(&doc), before, "{name} 다시 합치기");
            }
            let mut doc = open();
            doc.copy_selection_native(0, 0, 0, 2, 1).unwrap();
            doc.paste_internal_native(0, para, 1).unwrap();
            assert_eq!(below(&doc), moved(2), "{format} {para} 붙이기");
        }

        let mut doc = open();
        doc.insert_text_native(0, PICTURE + 1, 0, "다").unwrap();
        assert_eq!(below(&doc), before, "{format} 그림 다음 문단 입력");
        doc.split_paragraph_native(0, PICTURE + 1, 1, None).unwrap();
        assert_eq!(
            below(&doc)[1..],
            moved(1)[1..],
            "{format} 그림 다음 문단 나누기"
        );

        let mut doc = open();
        doc.split_paragraph_native(0, PICTURE, 0, None).unwrap();
        assert_eq!(tops(&doc)[PICTURE], Some(PICTURE as i32 * LINE), "{format}");
        assert_eq!(below(&doc), moved(1), "{format} 그림 앞에서 나누기");
    }
}

/// 저장 줄이 없는 문단이 이어져도, 그 문단을 고치면 아래는 늘어난 만큼만 움직이고 쪽 처음으로 되감기지 않는다.
#[test]
fn editing_a_paragraph_among_unlined_ones_moves_the_rest_by_the_edit() {
    let mut source = HwpDocument::create_empty();
    source.create_blank_document_native().unwrap();
    for para in 0..10 {
        source.insert_text_native(0, para, 0, "가나").unwrap();
        source.split_paragraph_native(0, para, 2, None).unwrap();
    }
    source.insert_text_native(0, 10, 0, "끝").unwrap();
    for para in 3..=6 {
        source.document_mut().sections[0].paragraphs[para]
            .line_segs
            .clear();
    }
    for bytes in [
        source.export_hwp_with_adapter_snapshot().unwrap(),
        source.export_hwpx_native().unwrap(),
    ] {
        let open = || HwpDocument::from_bytes(&bytes).unwrap();
        assert_eq!(tops(&open())[3..=6], [None; 4]);
        let before = below(&open());
        let moved: Vec<i32> = before.iter().map(|top| top + LINE).collect();
        for para in 2..=7 {
            let mut doc = open();
            doc.insert_text_native(0, para, 1, "다").unwrap();
            assert_eq!(below(&doc), before, "{para} 입력");
            doc.delete_text_native(0, para, 1, 1).unwrap();
            assert_eq!(below(&doc), before, "{para} 지우기");

            let mut doc = open();
            doc.split_paragraph_native(0, para, 1, None).unwrap();
            assert_eq!(below(&doc), moved, "{para} 나누기");
            let placed: Vec<i32> = tops(&doc).into_iter().flatten().collect();
            assert!(placed.is_sorted(), "{para} 나누기 {placed:?}");
            doc.merge_paragraph_native(0, para + 1).unwrap();
            assert_eq!(below(&doc), before, "{para} 다시 합치기");
        }
    }
}
