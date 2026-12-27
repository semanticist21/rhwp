//! 편집 후 저장 사다리의 컷과 재작성한 블록 호스트 줄의 출처.

use std::collections::BTreeSet;

use crate::model::{
    control::Control,
    paragraph::{LineSeg, Paragraph},
    table::Cell,
};
use crate::renderer::layout::table_layout::CellUnitLineAnchor;

pub(super) struct CellFrameWriteback {
    pub(super) section_idx: usize,
    pub(super) para_idx: usize,
    pub(super) control_idx: usize,
    pub(super) cell_idx: usize,
    pub(super) keep_source_before: usize,
    pub(super) nested_frames: Vec<crate::renderer::layout::table_layout::ReflowedNestedSourceFrame>,
    pub(super) resets: Vec<(usize, usize)>,
    pub(super) uncharged_hosts: BTreeSet<usize>,
    pub(super) generated_host_lines: Vec<(usize, usize)>,
    pub(super) preserved_frames: Vec<((usize, usize), (usize, usize))>,
}

/// 저장 줄이 없는 문단에 불러올 때 만들어 준 줄이 앞줄보다 위를 가리키는가. 그 자리는 0부터 매긴 것이라 쪽
/// 맨 앞을 뜻하지 않는다.
pub(super) fn is_unplaced_line(line: &LineSeg, previous: i32) -> bool {
    line.tag & LineSeg::TAG_IMPLEMENTATION_PROPERTY != 0 && line.vertical_pos < previous
}

/// 칸의 저장 줄이 중간에서 쪽 맨 앞으로 되감기는가. 문단마다 0에서 시작하는 생성 문서는 문단 사이가 모두
/// 되감기므로 쪽 경계로 보지 않는다.
pub(super) fn has_old_page_break(paragraphs: &[Paragraph]) -> bool {
    let (mut previous, mut continues, mut restarts) = (None, false, false);
    for para in paragraphs {
        for (index, line) in para.line_segs.iter().enumerate() {
            if let Some(previous) = previous {
                if is_unplaced_line(line, previous) {
                    continue;
                }
                let back = line.vertical_pos < previous;
                if index == 0 {
                    continues |= !back;
                    restarts |= back;
                } else if back && !crate::renderer::has_declared_fragment_boundary(para, index) {
                    return true;
                }
            }
            previous = Some(line.vertical_pos);
        }
    }
    continues && restarts
}

pub(super) fn write_reflowed_nested_source_frames(
    outer: &mut Cell,
    frames: &[crate::renderer::layout::table_layout::ReflowedNestedSourceFrame],
) {
    for frame in frames {
        let [Control::Table(child)] = outer.paragraphs[frame.paragraph].controls.as_mut_slice()
        else {
            continue;
        };
        child.sync_ctrl_height(frame.height);
        if let Some((row, height)) = frame.closed_row {
            for cell in child.cells.iter_mut() {
                if usize::from(cell.row) == row && cell.row_span == 1 {
                    cell.height = height;
                }
            }
        }
        for (ci, cell) in child.cells.iter_mut().enumerate() {
            if !frame
                .starts
                .iter()
                .chain(&frame.former_starts)
                .any(|&(idx, _)| idx == ci)
            {
                continue;
            }
            let mut previous: Option<(i32, i32, i32)> = None;
            for (pi, paragraph) in cell.paragraphs.iter_mut().enumerate() {
                paragraph.source_line_seg_vertical_pos = None;
                for (li, segment) in paragraph.line_segs.iter_mut().enumerate() {
                    let source = segment.vertical_pos;
                    let old = frame.former_starts.contains(&(ci, (pi, li)));
                    let current = frame.starts.contains(&(ci, (pi, li)));
                    if old {
                        segment.tag &=
                            !(LineSeg::TAG_FIRST_LINE_OF_PAGE | LineSeg::TAG_FIRST_LINE_OF_COLUMN);
                    }
                    if current {
                        segment.vertical_pos = 0;
                        segment.tag |= LineSeg::TAG_FIRST_LINE_OF_PAGE;
                    } else if let Some((previous_source, origin, advance)) = previous {
                        let gap = if old {
                            advance
                        } else {
                            source.saturating_sub(previous_source)
                        };
                        segment.vertical_pos = origin.saturating_add(gap);
                    }
                    previous = Some((
                        source,
                        segment.vertical_pos,
                        segment.line_height.saturating_add(segment.line_spacing),
                    ));
                }
            }
        }
    }
}

/// 여러 물리 유닛이 공유하는 빈 블록 표 호스트 줄은 부모 LINE_SEG 한 개로
/// 내부 컷을 표현할 수 없다. 원본 사다리를 다른 컷에 이어 붙인 뒤에도 이 줄을
/// 한컴 저장 프레임으로 신뢰하면, 존재하지 않는 닫힌 프레임의 뒤 간격을 복원한다.
/// 실제 컷과 같은 cell_units의 줄 소유를 사용해 그런 재작성 줄만 구분한다.
/// 글자 줄·인라인 표·단일 유닛은 원래 저장 줄의 조성 정보를 보존한다.
pub(super) fn generated_block_host_lines(
    cell: &Cell,
    anchors: &[CellUnitLineAnchor],
) -> Vec<(usize, usize)> {
    match generated_block_host_lines_with_storage(cell, anchors, &crate::storage::Unbounded) {
        Ok(v) => v,
        Err(never) => match never {},
    }
}

pub(crate) fn generated_block_host_lines_with_storage<S: crate::storage::Storage>(
    cell: &Cell,
    anchors: &[CellUnitLineAnchor],
    storage: &S,
) -> Result<Vec<(usize, usize)>, S::Error> {
    Ok({
        let mut opened = None;
        let mut generated = BTreeSet::new();
        for anchor in anchors {
            match *anchor {
                CellUnitLineAnchor::Opens(para, line) => opened = Some((para, line)),
                CellUnitLineAnchor::InsideAnOpenLine => {
                    if let Some((para, line)) = opened {
                        if cell.paragraphs.get(para).is_some_and(|host| {
                            host.text.is_empty()
                                && host.controls.iter().any(|control| {
                                    matches!(control, Control::Table(table)
                                    if !table.common.treat_as_char)
                                })
                        }) {
                            storage.insert_tree_set(&mut generated, (para, line))?;
                        }
                    }
                }
                CellUnitLineAnchor::NoLineOfItsOwn => {}
            }
        }
        storage.collect(generated)?
    })
}

pub(super) fn mark_generated_host_lines(
    cell: &mut Cell,
    original: &Cell,
    lines: &[(usize, usize)],
) {
    for &(para, line) in lines {
        if let Some(segment) = cell
            .paragraphs
            .get_mut(para)
            .and_then(|host| host.line_segs.get_mut(line))
        {
            // 다른 줄의 컷을 되썼다는 이유로 그대로 재사용한 원본 호스트의
            // 계보까지 바꾸지 않는다. 실제 줄 메트릭이 바뀐 호스트만 생성 줄이다.
            if original
                .paragraphs
                .get(para)
                .and_then(|host| host.line_segs.get(line))
                == Some(&*segment)
            {
                continue;
            }
            // 저장 텍스트·줄 메트릭·기존 tag는 보존한다. 독립 한컴 프레임이 아니라
            // 재작성된 부모 호스트라는 출처만 싣는다. reader의 기존 합성 줄 계약을 쓴다.
            segment.tag |= LineSeg::TAG_IMPLEMENTATION_PROPERTY;
        }
    }
}
