//! 칸에 놓은 개체의 자리를 정하는 한컴 규칙. 칸 높이와 칸 글의 줄이 같은 자리를 읽는다.

use crate::model::border_paint::is_cell_frame_attributes;
use crate::model::control::Control;
use crate::model::shape::{Caption, CommonObjAttr, HorzAlign, TextWrap, VertAlign, VertRelTo};
use crate::renderer::composer::{captioned_shape_height_px, shape_caption_for_layout};
use crate::renderer::HWPUNIT_PER_INCH;

/// 칸 안쪽 왼쪽 위에서 잰 개체 상자(캡션과 바깥 여백 포함).
pub(crate) struct ObjectBox {
    pub(crate) left: i64,
    pub(crate) right: i64,
    pub(crate) top: i64,
    pub(crate) bottom: i64,
    /// 어울림. 글줄이 개체를 비켜 접힌다.
    pub(crate) square: bool,
    /// 자리 차지. 다음 문단이 개체 아래에서 시작한다.
    pub(crate) takes_place: bool,
    /// 앞서 놓인 같은 갈래의 개체와 겹치면 그 아래로 내려간다.
    pub(crate) stacks: bool,
}

impl ObjectBox {
    /// 칸 높이에 드는 개체의 상자. 글 앞·뒤로 놓은 개체도 든다. `쪽 영역 안으로 제한`을 끈 개체와 쪽·종이에 붙은
    /// 개체는 칸을 벗어나므로 들지 않는다. 세로 자리는 닻 줄에서 잰 값이고 줄 위로는 올라가지 않는다.
    /// ponytail: 가로 자리는 기준과 관계없이 칸 안쪽에서 잰다. 문단 왼쪽 여백이 다른 두 개체의 겹침만 달라진다.
    pub(crate) fn new(control: &Control, width: i64) -> Option<Self> {
        let common = common(control)?;
        if common.treat_as_char || !common.flow_with_text || common.vert_rel_to != VertRelTo::Para {
            return None;
        }
        if draws_cell_border(common) {
            return None;
        }
        let margin = outer_margin(control)?;
        let [margin_left, margin_right, margin_top, margin_bottom] = margin.map(i64::from);
        let box_width = i64::from(common.width) + margin_left + margin_right;
        let offset = i64::from(common.horizontal_offset as i32);
        let left = match common.horz_align.on_page(0) {
            HorzAlign::Right => width - box_width - offset,
            HorzAlign::Center => (width - box_width) / 2 + offset,
            _ => offset,
        };
        let top = match common.vert_align {
            // 셀에 붙은 그리기는 음수 오프셋으로 안 여백을 상쇄해 칸 경계에 놓인다(`para_overlay_vertical_offset_hu`).
            VertAlign::Top if is_cell_frame_attributes(common) => {
                i64::from(common.vertical_offset as i32)
            }
            VertAlign::Top => i64::from(common.vertical_offset as i32).max(0),
            _ => 0,
        };
        let height = captioned_shape_height_px(
            f64::from(common.height),
            &caption(control),
            HWPUNIT_PER_INCH,
        );
        let square = common.text_wrap == TextWrap::Square;
        let takes_place = common.text_wrap == TextWrap::TopAndBottom;
        Some(Self {
            left,
            right: left + box_width,
            top,
            bottom: top + margin_top + height.round() as i64 + margin_bottom,
            square,
            takes_place,
            stacks: !common.allow_overlap && (square || takes_place),
        })
    }

    pub(crate) fn move_down(&mut self, by: i64) {
        self.top += by;
        self.bottom += by;
    }

    /// 앞서 놓인 개체와 겹치면 그 아래 끝으로 내려간다. 위에 있는 개체부터 본다. 내려갔으면 true다.
    pub(crate) fn stack_below(&mut self, placed: &[Self]) -> bool {
        if !self.stacks {
            return false;
        }
        let top = self.top;
        let mut earlier: Vec<&Self> = placed.iter().filter(|earlier| earlier.stacks).collect();
        earlier.sort_by_key(|earlier| earlier.top);
        for earlier in earlier {
            if self.overlaps(earlier) {
                self.move_down(earlier.bottom - self.top);
            }
        }
        self.top > top
    }

    pub(crate) fn beside(&self, left: i64, right: i64) -> bool {
        self.right <= left || right <= self.left
    }

    fn overlaps(&self, other: &Self) -> bool {
        !self.beside(other.left, other.right) && self.top < other.bottom && other.top < self.bottom
    }
}

/// 칸 테두리를 대신하는 그림(PDF에서 가져온 표)인가. 칸 높이를 따라 늘어나므로 내용으로 세면 행이 줄지 못한다. 다른 표에
/// 붙여 테두리 노릇을 잃은 그림은 크기가 그대로라 내용이다.
pub(crate) fn draws_cell_border(common: &CommonObjAttr) -> bool {
    common.cell_border_paint.is_some()
}

/// 개체의 바깥 여백(왼쪽, 오른쪽, 위, 아래). 표는 제 자리에 적는다.
pub(crate) fn outer_margin(control: &Control) -> Option<[i16; 4]> {
    if let Control::Table(table) = control {
        return Some([
            table.outer_margin_left,
            table.outer_margin_right,
            table.outer_margin_top,
            table.outer_margin_bottom,
        ]);
    }
    let margin = &common(control)?.margin;
    Some([margin.left, margin.right, margin.top, margin.bottom])
}

fn caption(control: &Control) -> Option<Caption> {
    match control {
        Control::Table(table) => table.caption.clone(),
        Control::Picture(picture) => picture.caption.clone(),
        Control::Shape(shape) => shape_caption_for_layout(shape),
        _ => None,
    }
}

fn common(control: &Control) -> Option<&CommonObjAttr> {
    match control {
        Control::Table(table) => Some(&table.common),
        Control::Shape(shape) => Some(shape.common()),
        Control::Picture(picture) => Some(&picture.common),
        Control::Equation(equation) => Some(&equation.common),
        Control::Form(form) => Some(&form.common),
        _ => None,
    }
}
