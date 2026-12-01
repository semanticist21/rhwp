//! 부동 개체의 기준 영역과 실제 가로 원점을 연결한다.

use std::cell::Cell;

use crate::model::shape::HorzAlign;

thread_local! {
    /// 지금 조판·렌더링하는 쪽이 짝수 쪽인지. 쪽 레이아웃을 정할 때 함께 정한다.
    static EVEN_PAGE: Cell<bool> = const { Cell::new(false) };
}

/// 이제부터 읽는 가로 정렬의 쪽 홀짝을 정한다.
pub(crate) fn set_page_parity(even_page: bool) {
    EVEN_PAGE.with(|cell| cell.set(even_page));
}

/// 지금 읽는 가로 정렬의 쪽이 짝수 쪽인지.
pub(crate) fn page_parity() -> bool {
    EVEN_PAGE.with(Cell::get)
}

/// 범위 동안만 쪽 홀짝을 바꾸고 끝나면 앞 값으로 돌린다(편집 명령이 개체 쪽을 따를 때).
pub(crate) struct PageParityScope(bool);

impl PageParityScope {
    pub(crate) fn enter(even_page: bool) -> Self {
        Self(EVEN_PAGE.with(|cell| cell.replace(even_page)))
    }
}

impl Drop for PageParityScope {
    fn drop(&mut self) {
        set_page_parity(self.0);
    }
}

/// 안쪽·바깥쪽을 지금 쪽의 왼쪽·오른쪽으로 바꾼다. 한컴은 한쪽·맞쪽 제본 모두
/// 홀수 쪽에서 안쪽을 왼쪽, 짝수 쪽에서 오른쪽에 둔다.
pub(crate) fn page_horz_align(alignment: HorzAlign) -> HorzAlign {
    let even = page_parity();
    match alignment {
        HorzAlign::Inside if even => HorzAlign::Right,
        HorzAlign::Inside => HorzAlign::Left,
        HorzAlign::Outside if even => HorzAlign::Left,
        HorzAlign::Outside => HorzAlign::Right,
        other => other,
    }
}

/// 개체가 기준 영역보다 넓어도 중점·우단 정렬과 원본 오프셋을 보존한다.
/// 너비 차이는 여유 공간의 부호 있는 값이며, 개체 폭을 줄이는 예산이 아니다.
pub(crate) fn aligned_horizontal_origin(
    reference_x: f64,
    reference_width: f64,
    object_width: f64,
    alignment: HorzAlign,
    offset: f64,
) -> f64 {
    match page_horz_align(alignment) {
        HorzAlign::Left | HorzAlign::Inside => reference_x + offset,
        HorzAlign::Center => reference_x + (reference_width - object_width) / 2.0 + offset,
        HorzAlign::Right | HorzAlign::Outside => {
            reference_x + reference_width - object_width - offset
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inside_and_outside_swap_on_even_pages() {
        let origin = |align| aligned_horizontal_origin(10.0, 100.0, 20.0, align, 5.0);
        let _odd = PageParityScope::enter(false);
        assert_eq!(origin(HorzAlign::Inside), 15.0);
        assert_eq!(origin(HorzAlign::Outside), 85.0);
        {
            let _even = PageParityScope::enter(true);
            assert_eq!(origin(HorzAlign::Inside), 85.0);
            assert_eq!(origin(HorzAlign::Outside), 15.0);
            assert_eq!(origin(HorzAlign::Left), 15.0);
        }
        assert_eq!(page_horz_align(HorzAlign::Inside), HorzAlign::Left);
    }

    /// 한컴 12.30처럼 종이 기준 안쪽 정렬 도형은 홀수 쪽 왼쪽, 짝수 쪽 오른쪽에 놓이고
    /// 바깥쪽은 그 반대다. 쪽을 옮겨 그려도 홀짝이 섞이지 않는다.
    #[test]
    fn rendered_inside_shape_moves_to_the_right_on_even_pages() {
        use crate::document_core::DocumentCore;
        use crate::renderer::render_tree::{RenderNode, RenderNodeType};

        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().expect("빈 문서");
        core.insert_page_break_native(0, 0, 0).expect("쪽 나누기");
        let mut add = |para: usize, align: &str| {
            let result = core
                .create_shape_control_native(
                    0,
                    para,
                    0,
                    7200,
                    3600,
                    0,
                    0,
                    false,
                    "InFrontOfText",
                    "rectangle",
                    false,
                    false,
                    &[],
                )
                .expect("사각형");
            let value: serde_json::Value = serde_json::from_str(&result).expect("JSON");
            let (para, ctrl) = (
                value["paraIdx"].as_u64().unwrap() as usize,
                value["controlIdx"].as_u64().unwrap() as usize,
            );
            core.set_shape_properties_native(
                0,
                para,
                ctrl,
                &format!(
                    r#"{{"horzRelTo":"Paper","horzAlign":"{align}","horzOffset":1000,"vertRelTo":"Paper","vertOffset":1000}}"#
                ),
            )
            .expect("정렬");
        };
        add(0, "Inside");
        add(1, "Inside");
        add(1, "Outside");
        fn rects(node: &RenderNode, out: &mut Vec<f64>) {
            if matches!(node.node_type, RenderNodeType::Rectangle(_)) {
                out.push(node.bbox.x);
            }
            node.children.iter().for_each(|child| rects(child, out));
        }
        let xs = |page| {
            let tree = core.build_page_tree(page).expect("쪽 트리");
            let mut out = Vec::new();
            rects(&tree.root, &mut out);
            out.sort_by(f64::total_cmp);
            (out, tree.root.bbox.width)
        };
        let unit = crate::renderer::hwpunit_to_px(1000, crate::renderer::DEFAULT_DPI);
        let width = crate::renderer::hwpunit_to_px(7200, crate::renderer::DEFAULT_DPI);
        let (second, paper) = xs(1);
        let (first, _) = xs(0);
        let near = |a: f64, b: f64| (a - b).abs() < 0.5;
        assert!(near(first[0], unit), "{first:?}");
        assert_eq!(second.len(), 2, "{second:?}");
        assert!(near(second[0], unit), "바깥쪽은 짝수 쪽 왼쪽 {second:?}");
        assert!(
            near(second[1], paper - width - unit),
            "안쪽은 짝수 쪽 오른쪽 {second:?}"
        );
    }
}
