//! 관계형 — 묶음을 풀어도 같은 문단 뒤 글의 글자 모양 경계와 범위 태그는 제자리에 남는다.
//! 시각 측정: 해당 없음 — 풀기 전후 글자마다의 글자 모양·범위 태그 글자 범위만 견준다.
//!
//! 묶음 하나가 자식 N개가 되면 묶음 뒤에 8유닛 갭이 N-1 개 생긴다. 예전에는 char_offsets 만
//! 밀어 글자 모양 경계·범위 태그가 옛 좌표에 남았고, 뒤 글의 굵게가 묶음 쪽으로 당겨졌다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::{Paragraph, RangeTag};

const TEXT: &str = "가나다라마바사아";

/// 글자마다 그 자리의 글자 모양 ID.
fn char_shape_per_char(para: &Paragraph) -> Vec<u32> {
    para.char_offsets
        .iter()
        .map(|&pos| {
            para.char_shapes
                .iter()
                .rfind(|cs| cs.start_pos <= pos)
                .map_or(0, |cs| cs.char_shape_id)
        })
        .collect()
}

/// 범위 태그가 덮는 글자 번호 범위.
fn tagged_chars(para: &Paragraph) -> Vec<usize> {
    let tag = &para.range_tags[0];
    (0..para.char_offsets.len())
        .filter(|&i| (tag.start..tag.end).contains(&para.char_offsets[i]))
        .collect()
}

fn rectangle(doc: &mut DocumentCore, x: u32) {
    doc.create_shape_control_native(
        0,
        0,
        0,
        4500,
        3000,
        x,
        1000,
        false,
        "InFrontOfText",
        "rectangle",
        false,
        false,
        &[],
    )
    .unwrap();
}

#[test]
fn ungrouping_keeps_char_shapes_and_range_tags_of_the_following_text() {
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().unwrap();
    doc.insert_text_native(0, 0, 0, TEXT).unwrap();
    rectangle(&mut doc, 2000);
    rectangle(&mut doc, 9000);
    let targets: Vec<_> = doc.document().sections[0].paragraphs[0]
        .controls
        .iter()
        .enumerate()
        .filter_map(|(index, c)| matches!(c, Control::Shape(_)).then_some((0, index)))
        .collect();
    assert_eq!(targets.len(), 2);
    doc.group_shapes_native(0, &targets).unwrap();
    // 묶음 뒤 글자 3..6 을 굵게 하고 범위 태그를 씌운다.
    doc.apply_char_format_native(0, 0, 3, 6, r#"{"bold":true}"#)
        .unwrap();
    {
        let para = &mut doc.document_mut().sections[0].paragraphs[0];
        let (start, end) = (para.char_offsets[3], para.char_offsets[6]);
        para.range_tags.push(RangeTag {
            start,
            end,
            tag: 0x0100_0000,
        });
    }
    let para = &doc.document().sections[0].paragraphs[0];
    let shapes = char_shape_per_char(para);
    assert_ne!(shapes[3], shapes[2], "정상 대조: 굵게 경계가 있다");
    assert_eq!(tagged_chars(para), vec![3, 4, 5]);

    let group = para
        .controls
        .iter()
        .position(|c| matches!(c, Control::Shape(_)))
        .unwrap();
    doc.ungroup_shape_native(0, 0, group).unwrap();

    let para = &doc.document().sections[0].paragraphs[0];
    assert_eq!(para.text, TEXT);
    assert_eq!(
        para.controls
            .iter()
            .filter(|c| matches!(c, Control::Shape(_)))
            .count(),
        2,
        "자식 도형 둘로 풀린다"
    );
    assert_eq!(
        char_shape_per_char(para),
        shapes,
        "글자 모양 경계는 제자리다"
    );
    assert_eq!(tagged_chars(para), vec![3, 4, 5], "범위 태그는 제자리다");
}
