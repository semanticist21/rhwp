//! 세로쓰기 칸에 글자처럼 둔 그림과 글의 자리. 기대 값은 한/글 12.30 Mac이 `unsaved.hwpx`를 열어 인쇄한 PDF의
//! 글자·그림 자리이고(2026-12-24), `hancom.hwpx`는 그때 저장한 문서다. `unsaved.hwpx`에는 줄 정보가 없어서
//! 열을 우리가 나눈다.
//!
//! 칸은 모두 10000×8504HU, 10pt다. 1~2줄: 문단 정렬 여섯 가지와 칸 정렬 위·아래, 3줄: 열보다 넓은 그림,
//! 한 열의 그림 둘, 칸보다 넓은 그림, 4줄: 다음 열로 넘어가는 그림, 칸보다 긴 그림, 문단 맨 앞·맨 끝 그림,
//! 5줄: 영문 세움, 글자보다 작은 그림, 자간 50%, 바깥 여백 300HU.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::DocumentCore;
use rhwp::renderer::render_tree::{RenderNode, RenderNodeType};

const UNSAVED: &[u8] = include_bytes!("../fixtures/vertical_cell_pictures/unsaved.hwpx");
const HANCOM: &[u8] = include_bytes!("../fixtures/vertical_cell_pictures/hancom.hwpx");

/// (열 가운데 x, 열의 한글, 첫 글자 y, 끝 글자 y). 칸 왼쪽 위에서 잰 HWPUNIT.
type Column = (i32, &'static str, i32, i32);
/// (x, y, 폭, 높이). 칸 왼쪽 위에서 잰 HWPUNIT.
type Picture = (i32, i32, i32, i32);

#[rustfmt::skip]
const PRINTED: [(&[Column], &[Picture]); 20] = [
    (&[(6606, "가나다라마바", 147, 7359), (4746, "사아자차카타파", 147, 7359), (3150, "하가나다라마바", 147, 6639)], &[(5852, 3280, 1500, 2004)]),
    (&[(6602, "가나다라마바", 147, 7143), (4754, "사아자차카타파", 147, 6639), (3146, "하가나다라마바", 147, 6639)], &[(5848, 3148, 1500, 2004)]),
    (&[(6598, "가나다라마바", 255, 7251), (4750, "사아자차카타파", 507, 6999), (3154, "하가나다라마바", 507, 6999)], &[(5856, 3256, 1500, 2004)]),
    (&[(6606, "가나다라마바", 363, 7359), (4746, "사아자차카타파", 867, 7359), (3150, "하가나다라마바", 867, 7359)], &[(5851, 3364, 1500, 2004)]),
    (&[(6606, "가나다라마바", 139, 7363), (4746, "사아자차카타파", 139, 7363), (3150, "하가나다라마바", 139, 7363)], &[(5852, 3272, 1500, 2004)]),
    (&[(6602, "가나다라마바", 139, 7147), (4754, "사아자차카타파", 139, 7363), (3146, "하가나다라마바", 139, 7363)], &[(5848, 3140, 1500, 2004)]),
    (&[(8746, "가나다라마바", 139, 7363), (6886, "사아자차카타파", 139, 7363), (5290, "하가나다라마바", 139, 6643)], &[(7992, 3272, 1500, 2004)]),
    (&[(4458, "가나다라마바", 139, 7363), (2610, "사아자차카타파", 139, 7363), (1014, "하가나다라마바", 139, 6643)], &[(3715, 3272, 1500, 2004)]),
    (&[(5802, "가나다라마바", 143, 7367), (2706, "사아자차", 143, 3143)], &[(3800, 3756, 3996, 1200)]),
    (&[(7490, "가나다라마바", 659, 6851), (4394, "사아자차", 2255, 5255)], &[(5488, 3660, 3996, 1200)]),
    (&[(3610, "가나다라마", 143, 7367), (1006, "바사아", 143, 2147)], &[(2112, 2556, 3000, 1200), (3108, 4956, 996, 1200)]),
    (&[(3486, "가나다라마", 143, 5339)], &[(-2512, 3144, 12000, 1200)]),
    (&[(6846, "가나다라", 147, 7359), (4998, "마바", 6147, 7359), (3150, "사아자차카", 147, 4647)], &[(4256, 147, 1500, 6000)]),
    (&[(6854, "가나", 147, 7359), (3146, "다라마", 147, 2139)], &[(4252, 147, 1500, 9996)]),
    (&[(8746, "라마바사아", 2859, 7359), (6886, "자차카타파하가", 363, 7359), (5290, "나다라마바", 3363, 7359)], &[(7992, 867, 1500, 2004)]),
    (&[(3114, "가나다라마바사", 507, 6999), (1266, "아자", 2259, 3255)], &[(511, 4251, 1500, 2004)]),
    (&[(6606, "가나다", 139, 6319), (4746, "라마바사아", 139, 7363), (3150, "자차카", 139, 2143)], &[(5852, 4315, 1500, 2004)]),
    (&[(6602, "가나다라마바사", 139, 7363), (5006, "아자차카타파하", 139, 7363), (3398, "가나다라마바", 139, 5143)], &[(6352, 3139, 504, 504)]),
    (&[(8206, "가나다라", 139, 7363), (6346, "마바사아자", 139, 7363), (4750, "차카타파하", 139, 7363), (3154, "가나다라마", 139, 7363), (1546, "바", 139, 139)], &[(7452, 5359, 1500, 2004)]),
    (&[(6606, "가나다라마바", 139, 7363), (4446, "사아자차카타파", 139, 7363), (2850, "하가나다라마바", 139, 6643)], &[(5851, 3511, 1500, 1500)]),
];

/// 칸마다 (한글과 자리, 그림 상자).
type Cell = (Vec<(String, i32, i32)>, Vec<Picture>);

fn cells(doc: &DocumentCore) -> Vec<Cell> {
    fn walk(node: &RenderNode, origin: (f64, f64), out: &mut Vec<Cell>) {
        let hu = |px: f64| (px * 75.0).round() as i32;
        let b = node.bbox;
        let mut origin = origin;
        match &node.node_type {
            RenderNodeType::TableCell(_) => {
                origin = (b.x, b.y);
                out.push(Cell::default());
            }
            RenderNodeType::TextRun(run) if run.is_vertical => {
                if run.text.chars().all(|ch| ('가'..='힣').contains(&ch)) {
                    let x = hu(b.x + b.width / 2.0 - origin.0);
                    let letter = (run.text.clone(), x, hu(b.y - origin.1));
                    out.last_mut().unwrap().0.push(letter);
                }
            }
            RenderNodeType::Image(_) => out.last_mut().unwrap().1.push((
                hu(b.x - origin.0),
                hu(b.y - origin.1),
                hu(b.width),
                hu(b.height),
            )),
            _ => {}
        }
        for child in &node.children {
            walk(child, origin, out);
        }
    }
    let mut out = Vec::new();
    let tree = doc.build_page_render_tree(0).unwrap();
    walk(&tree.root, (0.0, 0.0), &mut out);
    out
}

#[test]
fn letters_and_inline_pictures_stand_where_hancom_prints_them() {
    for (name, bytes) in [("줄 정보 없음", UNSAVED), ("한컴 저장본", HANCOM)] {
        let hwpx = DocumentCore::from_bytes(bytes).unwrap();
        let hwp = DocumentCore::from_bytes(&hwpx.export_hwp_native().unwrap()).unwrap();
        for (format, doc) in [("HWPX", hwpx), ("HWP", hwp)] {
            let cells = cells(&doc);
            assert_eq!(cells.len(), PRINTED.len());
            for (index, ((letters, pictures), (columns, boxes))) in
                cells.iter().zip(PRINTED).enumerate()
            {
                let at = format!("{name} {format} {}줄 {}칸", index / 4 + 1, index % 4 + 1);
                let mut letters = letters.iter();
                for (x, text, first, last) in columns {
                    let column: Vec<_> = letters.by_ref().take(text.chars().count()).collect();
                    let drawn: String = column.iter().map(|letter| letter.0.as_str()).collect();
                    assert_eq!(&drawn, text, "{at}");
                    assert!(
                        column.iter().all(|letter| (letter.1 - x).abs() <= 40)
                            && (column[0].2 - first).abs() <= 40
                            && (column[column.len() - 1].2 - last).abs() <= 40,
                        "{at} 열 {x} {first}~{last}: {column:?}"
                    );
                }
                assert_eq!(letters.next(), None, "{at}");
                assert_eq!(pictures.len(), boxes.len(), "{at}");
                for (got, want) in pictures.iter().zip(boxes) {
                    let off = [
                        got.0 - want.0,
                        got.1 - want.1,
                        got.2 - want.2,
                        got.3 - want.3,
                    ];
                    assert!(off.iter().all(|d| d.abs() <= 12), "{at} {want:?}: {got:?}");
                }
            }
        }
    }
}
