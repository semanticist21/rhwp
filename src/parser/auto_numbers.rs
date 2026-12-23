//! 자동 번호를 실제 note 소속과 원본 표제의 저장 번호에 따라 할당한다.

use crate::model::{control::AutoNumberType, document::Document};

fn counter_index_for_notes(t: AutoNumberType) -> Option<usize> {
    match t {
        AutoNumberType::Page => Some(0),
        AutoNumberType::Footnote => Some(1),
        AutoNumberType::Endnote => Some(2),
        AutoNumberType::Picture => Some(3),
        AutoNumberType::Table => Some(4),
        AutoNumberType::Equation => Some(5),
        // 총 쪽수는 페이지네이션이 끝난 뒤 결정되는 표시값이다. 일반 자동번호
        // 카운터를 증가시키거나 NewNumber로 재설정할 대상이 아니다.
        AutoNumberType::TotalPage => None,
    }
}

fn non_note_counter_index(kind: AutoNumberType) -> Option<usize> {
    match kind {
        AutoNumberType::Footnote | AutoNumberType::Endnote => None,
        _ => counter_index_for_notes(kind),
    }
}

fn footnote_counter_index(kind: AutoNumberType) -> Option<usize> {
    if kind == AutoNumberType::Endnote {
        None
    } else {
        counter_index_for_notes(kind)
    }
}

fn endnote_counter_index(kind: AutoNumberType) -> Option<usize> {
    if kind == AutoNumberType::Footnote {
        None
    } else {
        counter_index_for_notes(kind)
    }
}

/// 저장된 개체 번호 범주와 실제 note 소속에 따라 표시 번호를 할당한다.
pub(crate) fn assign_auto_numbers(doc: &mut Document) {
    assign_auto_numbers_with_source(doc, true, true);
}

/// HWPX의 각주·쪽 번호 캐시는 보존하고 개체에 종속된 표시 번호만 해석한다.
pub(crate) fn assign_object_numbers(doc: &mut Document) {
    assign_object_numbers_with_changes(doc, |_, _| {});
}

/// 개체 번호의 표시값이 바뀐 본문 문단을 알린다. 칸과 캡션은 소유 문단에 포함한다.
pub(crate) fn assign_object_numbers_with_changes(
    doc: &mut Document,
    changed: impl FnMut(usize, usize),
) {
    let mut counters = new_counters(doc, true, false);
    walk_sections(doc, &mut counters, changed);
}

/// 개체 번호 범주를 갖지 않는 입력의 필드 순서 계약을 보존한다.
/// 해당 형식의 암묵적 개체 번호는 그 형식의 파서에서 정규화한다.
pub(crate) fn assign_auto_numbers_from_fields(doc: &mut Document) {
    assign_auto_numbers_with_source(doc, false, true);
}

struct AutoNumberCounters {
    values: [u16; 6],
    current_objects: [Option<u16>; 3],
    object_number_changed: bool,
    use_object_categories: bool,
    assign_other_fields: bool,
    /// 틀 번호만 모으는 읽기 전용 순회. 켜면 표시 번호를 쓰지 않는다.
    record: bool,
    /// 지금 순회하는 문단: 본문 (구역, 문단)과 그 안 칸·글상자·머리말·꼬리말 문단까지의 경로.
    /// 캡션·주석으로 내려가면 비운다.
    at: Option<(usize, usize, CellSteps)>,
    found: Vec<BodyObjectNumber>,
    /// 지금 순회하는 주석의 종류와 번호. 번호가 없는 주석이나 주석 밖이면 없다.
    note: Option<(AutoNumberType, u16)>,
}

/// 본문 문단에서 안쪽 문단까지의 (컨트롤, 칸, 문단) 걸음. 머리말·꼬리말은 칸 번호가 0이다.
type CellSteps = Vec<(usize, usize, usize)>;

/// 본문과 그 안 칸·글상자에 놓인 개체의 틀 번호. 한컴 차례 만들기는 캡션 없는 개체를 이 번호로 적는다.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct BodyObjectNumber {
    pub section: usize,
    pub para: usize,
    /// 개체가 든 칸·글상자 문단까지의 경로. 본문 문단이면 비어 있다.
    pub path: CellSteps,
    pub control: usize,
    /// `table`·`picture`·`equation`·`shape`
    pub kind: &'static str,
    /// 번호 종류(그림·표·수식) 안의 번호
    pub number: u16,
}

/// 본문과 그 안 칸·글상자의 표·그림·도형·수식 틀 번호를 문서 차례로 모은다. 번호 종류가 없는 개체는 뺀다.
/// 표시 번호를 매기는 순회와 같은 카운터를 쓰되 문서는 바꾸지 않는다.
pub fn body_object_numbers(doc: &mut Document) -> Vec<BodyObjectNumber> {
    let mut counters = new_counters(doc, true, false);
    counters.record = true;
    walk_sections(doc, &mut counters, |_, _| {});
    counters.found
}

fn new_counters(
    doc: &Document,
    use_object_categories: bool,
    assign_other_fields: bool,
) -> AutoNumberCounters {
    // 번호 종류별 카운터 — DocProperties 시작번호로 초기화
    AutoNumberCounters {
        values: [
            doc.doc_properties.page_start_num.saturating_sub(1),
            doc.doc_properties.footnote_start_num.saturating_sub(1),
            doc.doc_properties.endnote_start_num.saturating_sub(1),
            doc.doc_properties.picture_start_num.saturating_sub(1),
            doc.doc_properties.table_start_num.saturating_sub(1),
            doc.doc_properties.equation_start_num.saturating_sub(1),
        ],
        current_objects: [None; 3],
        object_number_changed: false,
        use_object_categories,
        assign_other_fields,
        record: false,
        at: None,
        found: Vec::new(),
        note: None,
    }
}

impl AutoNumberCounters {
    /// 주석 안 자동 번호는 몇 개든 그 주석의 번호다. 구역이나 쪽마다 새로 매긴 번호도 그대로 따른다.
    /// 번호가 없는 주석은 차례로 센다.
    fn enter_note(&mut self, kind: AutoNumberType, number: u16) {
        self.note = (number > 0).then_some((kind, number));
    }

    fn enter_object(&mut self, control: &crate::model::control::Control) -> Option<u16> {
        use crate::model::{control::Control, shape::ObjectNumberingType};
        if !self.use_object_categories {
            return None;
        }
        let category = match control {
            // 공통 속성의 원본 범주 6은 일반 NONE(0)이 아니다. HWP5
            // 독립 Print에서 이 표들은 캡션 없는 개체까지 표 순번을 소비한다.
            // 공개 enum으로 낮추면서 미정의 값이 NONE이 된 경우에만 원본을 쓴다.
            Control::Table(table)
                if table.common.numbering_type == ObjectNumberingType::None
                    && (table.common.attr >> 26) & 7 == 6 =>
            {
                ObjectNumberingType::Table
            }
            Control::Table(table) => table.common.numbering_type,
            Control::Picture(picture) => picture.common.numbering_type,
            Control::Shape(shape) => shape.common().numbering_type,
            Control::Equation(equation) => equation.common.numbering_type,
            _ => return None,
        };
        let index = match category {
            ObjectNumberingType::None => return Some(1),
            ObjectNumberingType::Picture => 3,
            ObjectNumberingType::Table => 4,
            ObjectNumberingType::Equation => 5,
        };
        self.values[index] = self.values[index].saturating_add(1);
        self.current_objects[index - 3] = Some(self.values[index]);
        Some(self.values[index])
    }
}

fn assign_auto_numbers_with_source(
    doc: &mut Document,
    use_object_categories: bool,
    assign_other_fields: bool,
) {
    let mut counters = new_counters(doc, use_object_categories, assign_other_fields);
    walk_sections(doc, &mut counters, |_, _| {});
}

fn walk_sections(
    doc: &mut Document,
    counters: &mut AutoNumberCounters,
    mut changed: impl FnMut(usize, usize),
) {
    // 모든 섹션, 문단, 컨트롤 순회
    for (section_index, section) in doc.sections.iter_mut().enumerate() {
        // 구역별 시작번호 반영: 0이 아니면 해당 카운터를 리셋
        let sd = &section.section_def;
        if sd.picture_num > 0 {
            counters.values[3] = sd.picture_num.saturating_sub(1);
        }
        if sd.table_num > 0 {
            counters.values[4] = sd.table_num.saturating_sub(1);
        }
        if sd.equation_num > 0 {
            counters.values[5] = sd.equation_num.saturating_sub(1);
        }
        if sd.page_num > 0 {
            counters.values[0] = sd.page_num.saturating_sub(1);
        }

        // 본문 문단
        for (para_index, para) in section.paragraphs.iter_mut().enumerate() {
            counters.object_number_changed = false;
            if counters.record {
                counters.at = Some((section_index, para_index, Vec::new()));
            }
            assign_auto_numbers_in_controls(
                &mut para.controls,
                counters,
                non_note_counter_index,
                None,
            );
            if counters.object_number_changed {
                changed(section_index, para_index);
            }
        }
    }
}

fn assign_auto_numbers_in_controls(
    controls: &mut [crate::model::control::Control],
    counters: &mut AutoNumberCounters,
    counter_index: fn(crate::model::control::AutoNumberType) -> Option<usize>,
    caption_number: Option<u16>,
) {
    use crate::model::control::Control;

    fn inner(
        at: &Option<(usize, usize, CellSteps)>,
        control: usize,
        cell: usize,
        para: usize,
    ) -> Option<(usize, usize, CellSteps)> {
        let (section, body, path) = at.as_ref()?;
        let mut path = path.clone();
        path.push((control, cell, para));
        Some((*section, *body, path))
    }

    fn assign_caption_auto_numbers(
        caption: &mut Option<crate::model::shape::Caption>,
        counters: &mut AutoNumberCounters,
        counter_index: fn(crate::model::control::AutoNumberType) -> Option<usize>,
        object_number: u16,
    ) {
        if let Some(caption) = caption {
            for para in &mut caption.paragraphs {
                assign_auto_numbers_in_controls(
                    &mut para.controls,
                    counters,
                    counter_index,
                    Some(object_number),
                );
            }
        }
    }

    fn assign_text_box_auto_numbers(
        text_box: &mut Option<crate::model::shape::TextBox>,
        counters: &mut AutoNumberCounters,
        counter_index: fn(crate::model::control::AutoNumberType) -> Option<usize>,
        at: &Option<(usize, usize, CellSteps)>,
        control_index: usize,
    ) {
        if let Some(text_box) = text_box {
            for (index, para) in text_box.paragraphs.iter_mut().enumerate() {
                counters.at = inner(at, control_index, 0, index);
                assign_auto_numbers_in_controls(&mut para.controls, counters, counter_index, None);
            }
        }
    }

    // 캡션·주석 안 개체는 모으지 않는다.
    let at = counters.at.take();
    for (control_index, ctrl) in controls.iter_mut().enumerate() {
        let before = counters.values;
        let object_number = counters.enter_object(ctrl).unwrap_or(1);
        if let Some((section, para, path)) = at.as_ref().filter(|_| before != counters.values) {
            counters.found.push(BodyObjectNumber {
                section: *section,
                para: *para,
                path: path.clone(),
                control: control_index,
                kind: match ctrl {
                    Control::Table(_) => "table",
                    Control::Picture(_) => "picture",
                    Control::Equation(_) => "equation",
                    _ => "shape",
                },
                number: object_number,
            });
        }
        match ctrl {
            Control::AutoNumber(an) => {
                // 독립 Print: 캡션은 개체 번호를 반복 표시하고, 개체 밖의 필드는
                // 현재 번호를 읽는다. 필드 개수는 개체 순번을 증가시키지 않는다.
                // NONE 개체의 캡션은 시작 번호와 무관하게 기본 표시1을 소유한다.
                if counters.use_object_categories
                    && matches!(
                        an.number_type,
                        AutoNumberType::Picture | AutoNumberType::Table | AutoNumberType::Equation
                    )
                {
                    if counters.record {
                        continue;
                    }
                    let index = counter_index_for_notes(an.number_type).unwrap();
                    let assigned = caption_number
                        .or(counters.current_objects[index - 3])
                        .unwrap_or(1);
                    counters.object_number_changed |= an.assigned_number != assigned;
                    an.assigned_number = assigned;
                    // 저장된 number는 캐시이므로 표시 번호로 원본 값을 덮어쓰지 않는다.
                    continue;
                }
                if !counters.assign_other_fields {
                    continue;
                }
                // 실제 note 본문에 속하지 않은 표제는 원본에 저장된 번호를 표시한다.
                // 각주/미주 본문에서는 owner의 카운터로 순차 번호를 할당한다.
                if matches!(
                    an.number_type,
                    AutoNumberType::Footnote | AutoNumberType::Endnote
                ) && counter_index(an.number_type).is_none()
                    && an.number > 0
                {
                    an.assigned_number = an.number;
                    continue;
                }
                let index = counter_index(an.number_type).or_else(|| {
                    matches!(
                        an.number_type,
                        AutoNumberType::Footnote | AutoNumberType::Endnote
                    )
                    .then(|| counter_index_for_notes(an.number_type))
                    .flatten()
                });
                if let Some(idx) = index {
                    counters.values[idx] = match counters.note {
                        Some((kind, number)) if kind == an.number_type => number,
                        _ => counters.values[idx] + 1,
                    };
                    an.assigned_number = counters.values[idx];
                    an.number = counters.values[idx];
                }
            }
            Control::Table(table) => {
                // 표 내부 셀의 문단도 처리
                for (cell_index, cell) in table.cells.iter_mut().enumerate() {
                    for (index, para) in cell.paragraphs.iter_mut().enumerate() {
                        counters.at = inner(&at, control_index, cell_index, index);
                        assign_auto_numbers_in_controls(
                            &mut para.controls,
                            counters,
                            counter_index,
                            None,
                        );
                    }
                }
                // 표 캡션 처리
                assign_caption_auto_numbers(
                    &mut table.caption,
                    counters,
                    counter_index,
                    object_number,
                );
            }
            Control::Picture(pic) => {
                // 그림 캡션 처리
                assign_caption_auto_numbers(
                    &mut pic.caption,
                    counters,
                    counter_index,
                    object_number,
                );
            }
            Control::Equation(eq) => {
                // 수식 캡션 처리
                assign_caption_auto_numbers(
                    &mut eq.caption,
                    counters,
                    counter_index,
                    object_number,
                );
            }
            Control::Shape(shape) => {
                use crate::model::shape::ShapeObject;

                match shape.as_mut() {
                    ShapeObject::Line(s) => {
                        assign_caption_auto_numbers(
                            &mut s.drawing.caption,
                            counters,
                            counter_index,
                            object_number,
                        );
                        assign_text_box_auto_numbers(
                            &mut s.drawing.text_box,
                            counters,
                            counter_index,
                            &at,
                            control_index,
                        );
                    }
                    ShapeObject::Rectangle(s) => {
                        assign_caption_auto_numbers(
                            &mut s.drawing.caption,
                            counters,
                            counter_index,
                            object_number,
                        );
                        assign_text_box_auto_numbers(
                            &mut s.drawing.text_box,
                            counters,
                            counter_index,
                            &at,
                            control_index,
                        );
                    }
                    ShapeObject::Ellipse(s) => {
                        assign_caption_auto_numbers(
                            &mut s.drawing.caption,
                            counters,
                            counter_index,
                            object_number,
                        );
                        assign_text_box_auto_numbers(
                            &mut s.drawing.text_box,
                            counters,
                            counter_index,
                            &at,
                            control_index,
                        );
                    }
                    ShapeObject::Arc(s) => {
                        assign_caption_auto_numbers(
                            &mut s.drawing.caption,
                            counters,
                            counter_index,
                            object_number,
                        );
                        assign_text_box_auto_numbers(
                            &mut s.drawing.text_box,
                            counters,
                            counter_index,
                            &at,
                            control_index,
                        );
                    }
                    ShapeObject::Polygon(s) => {
                        assign_caption_auto_numbers(
                            &mut s.drawing.caption,
                            counters,
                            counter_index,
                            object_number,
                        );
                        assign_text_box_auto_numbers(
                            &mut s.drawing.text_box,
                            counters,
                            counter_index,
                            &at,
                            control_index,
                        );
                    }
                    ShapeObject::Curve(s) => {
                        assign_caption_auto_numbers(
                            &mut s.drawing.caption,
                            counters,
                            counter_index,
                            object_number,
                        );
                        assign_text_box_auto_numbers(
                            &mut s.drawing.text_box,
                            counters,
                            counter_index,
                            &at,
                            control_index,
                        );
                    }
                    ShapeObject::Group(s) => {
                        assign_caption_auto_numbers(
                            &mut s.caption,
                            counters,
                            counter_index,
                            object_number,
                        );
                    }
                    ShapeObject::Picture(s) => {
                        assign_caption_auto_numbers(
                            &mut s.caption,
                            counters,
                            counter_index,
                            object_number,
                        );
                    }
                    ShapeObject::Chart(s) => {
                        if s.caption.is_some() {
                            assign_caption_auto_numbers(
                                &mut s.caption,
                                counters,
                                counter_index,
                                object_number,
                            );
                        } else {
                            assign_caption_auto_numbers(
                                &mut s.drawing.caption,
                                counters,
                                counter_index,
                                object_number,
                            );
                        }
                        assign_text_box_auto_numbers(
                            &mut s.drawing.text_box,
                            counters,
                            counter_index,
                            &at,
                            control_index,
                        );
                    }
                    ShapeObject::Ole(s) => {
                        if s.caption.is_some() {
                            assign_caption_auto_numbers(
                                &mut s.caption,
                                counters,
                                counter_index,
                                object_number,
                            );
                        } else {
                            assign_caption_auto_numbers(
                                &mut s.drawing.caption,
                                counters,
                                counter_index,
                                object_number,
                            );
                        }
                        assign_text_box_auto_numbers(
                            &mut s.drawing.text_box,
                            counters,
                            counter_index,
                            &at,
                            control_index,
                        );
                    }
                }
            }
            Control::Header(h) => {
                for (index, para) in h.paragraphs.iter_mut().enumerate() {
                    counters.at = inner(&at, control_index, 0, index);
                    assign_auto_numbers_in_controls(
                        &mut para.controls,
                        counters,
                        counter_index,
                        None,
                    );
                }
            }
            Control::Footer(f) => {
                for (index, para) in f.paragraphs.iter_mut().enumerate() {
                    counters.at = inner(&at, control_index, 0, index);
                    assign_auto_numbers_in_controls(
                        &mut para.controls,
                        counters,
                        counter_index,
                        None,
                    );
                }
            }
            Control::Footnote(fn_) => {
                counters.enter_note(AutoNumberType::Footnote, fn_.number);
                for para in &mut fn_.paragraphs {
                    assign_auto_numbers_in_controls(
                        &mut para.controls,
                        counters,
                        footnote_counter_index,
                        None,
                    );
                }
                counters.note = None;
            }
            Control::Endnote(en) => {
                counters.enter_note(AutoNumberType::Endnote, en.number);
                for para in &mut en.paragraphs {
                    assign_auto_numbers_in_controls(
                        &mut para.controls,
                        counters,
                        endnote_counter_index,
                        None,
                    );
                }
                counters.note = None;
            }
            Control::NewNumber(nn) => {
                if let Some(idx) = counter_index_for_notes(nn.number_type) {
                    counters.values[idx] = nn.number.saturating_sub(1);
                }
            }
            _ => {}
        }
    }
}
