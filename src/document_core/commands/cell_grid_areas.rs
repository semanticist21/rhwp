//! 원고지 구역의 본문 밖 문단(칸·글상자·캡션·주석·머리말·꼬리말·바탕쪽)에 칸 격자를 건다.
//!
//! 한/글 12.30(Mac)은 줄 격자를 쓰는 문단이면 어디에 있든 본문과 같은 칸 조판을 한다: 그 상자에 드는
//! 칸 수로 줄을 나누고 한 줄이 줄 격자 높이의 배수를 차지한다. 격자를 건 문단은 줄을 다시 짤 때마다
//! (`reflow_line_segs`) 칸으로 나뉜다.

use super::char_style::visit_nested_paragraphs;
use crate::model::control::Control;
use crate::model::document::Section;
use crate::model::paragraph::Paragraph;
use crate::model::style::ParaShape;
use crate::renderer::cell_grid;
use crate::renderer::composer::{reflow_line_segs, ParagraphBox};
use crate::renderer::style_resolver::ResolvedStyleSet;

/// 구역 안 문단의 격자 표시를 지금 구역 설정·문단 모양에 맞춘다. 표시가 바뀐 문단만 줄을 고친다.
/// `stored`는 파일에서 막 읽은 줄이라 나눔은 믿고 높이만 격자로 올린다.
pub(crate) fn mark(
    section: &mut Section,
    para_shapes: &[ParaShape],
    styles: &ResolvedStyleSet,
    dpi: f64,
    stored: bool,
) {
    let grid = section.section_def.cell_grid();
    let body_width = section.section_def.page_def.layout_body_width();
    let header_width = section.section_def.page_def.layout_header_width();
    let mut mark = |para: &mut Paragraph, vertical: bool| {
        let next = grid.filter(|_| !vertical && cell_grid::shape_takes_grid(para, para_shapes));
        if para.layout_cell_grid == next {
            return;
        }
        para.layout_cell_grid = next;
        let Some(line) = para.line_segs.first() else {
            return;
        };
        if let (Some(grid), true) = (next, stored) {
            cell_grid::raise_rows(para, grid);
            return;
        }
        let style = styles.para_styles.get(para.para_shape_id as usize);
        let width = crate::renderer::hwpunit_to_px(line.column_start + line.segment_width, dpi)
            + style.map_or(0.0, |style| style.margin_right);
        let content = ParagraphBox::content_for_style(width, style, dpi);
        reflow_line_segs(para, content, styles, dpi);
    };
    for para in &mut section.paragraphs {
        visit_nested_paragraphs(&mut para.controls, &mut mark);
    }
    if stored && grid.is_some() {
        // 저장 줄 없이 연 쪽 영역 문단은 그 영역 폭에서 줄을 짓는다. 표 칸·글상자·캡션은 개체가 짓는다.
        let mut fill = |para: &mut Paragraph| {
            for control in &mut para.controls {
                let (paragraphs, width) = match control {
                    Control::Header(header) => (&mut header.paragraphs, header_width),
                    Control::Footer(footer) => (&mut footer.paragraphs, header_width),
                    Control::Footnote(note) => (&mut note.paragraphs, body_width),
                    Control::Endnote(note) => (&mut note.paragraphs, body_width),
                    _ => continue,
                };
                for para in paragraphs {
                    if para.layout_cell_grid.is_some() && para.line_segs.is_empty() {
                        let style = styles.para_styles.get(para.para_shape_id as usize);
                        let width = crate::renderer::hwpunit_to_px(width, dpi);
                        let content = ParagraphBox::content_for_style(width, style, dpi);
                        reflow_line_segs(para, content, styles, dpi);
                    }
                }
            }
        };
        for para in &mut section.paragraphs {
            fill(para);
            visit_nested_paragraphs(&mut para.controls, &mut |para, _| fill(para));
        }
    }
    for master in &mut section.section_def.master_pages {
        for para in &mut master.paragraphs {
            mark(para, false);
            visit_nested_paragraphs(&mut para.controls, &mut mark);
        }
    }
}
