//! 문단 번호를 세는 순서. 배치와 재시작 명령의 조회·편집이 같은 문단을 거친다.

use crate::model::{control::Control, document::Section, paragraph::Paragraph, shape::ShapeObject};

pub(crate) fn counts(para: &Paragraph) -> bool {
    !super::para_is_empty_topbottom_table_anchor(para)
}

// 한/글 2020 Print (#10045)는 표 캡션 두 개 뒤의 본문 번호를 〈표 2-3〉으로 센다.
// 캡션은 셀보다 먼저, 머리말·꼬리말은 본문 조판부호 자리에서 진행한다.
// 한/글 12.30 Print에서 첫 머리말의 번호·개요가 1·2, 뒤 본문이 3·4다.
// 각주·미주는 참조 자리에서, 글상자는 묶음 안에서도 문서 순서대로 본문과 함께 센다.
// 한/글 12.30에서 본문 1. 다음의 글상자가 2., 이어지는 본문이 3.이다.
macro_rules! numbering_walk {
    ($walk:ident, $controls:ident, $borrow:ident, $drawing:ident, $hf:ident $(, $m:tt)?) => {
        pub(crate) fn $walk(
            section: &$($m)? Section,
            index: usize,
            visit: &mut impl FnMut(&$($m)? Paragraph, bool),
        ) {
            let root = &$($m)? section.paragraphs[index];
            visit(root, false);
            // 한글 12.30은 첫 문단에 속한 바탕쪽을 문서에서 한 번만 센다. 본문 1. 뒤에
            // 바탕쪽 2.·◆·3.·4.가 오면 둘째 본문은 5.다. 조판 부호 안의 사본은 세지 않는다.
            if index == 0 {
                for master in &$($m)? section.section_def.master_pages {
                    for para in &$($m)? master.paragraphs {
                        visit(para, true);
                        $controls(para, &mut |p| visit(p, true));
                    }
                }
            }
            $controls(root, &mut |p| visit(p, false));
        }

        fn $controls(para: &$($m)? Paragraph, visit: &mut impl FnMut(&$($m)? Paragraph)) {
            fn child(para: &$($m)? Paragraph, visit: &mut impl FnMut(&$($m)? Paragraph)) {
                visit(para);
                $controls(para, visit);
            }

            fn walk_textboxes(
                shape: &$($m)? ShapeObject,
                visit: &mut impl FnMut(&$($m)? Paragraph),
            ) {
                if let ShapeObject::Group(group) = shape {
                    for child in &$($m)? group.children {
                        walk_textboxes(child, visit);
                    }
                } else if let Some(textbox) = shape.$drawing().and_then(|d| d.text_box.$borrow()) {
                    for p in &$($m)? textbox.paragraphs {
                        child(p, visit);
                    }
                }
            }

            for control in &$($m)? para.controls {
                let caption = match control {
                    Control::Table(t) => t.caption.$borrow(),
                    Control::Picture(p) => p.caption.$borrow(),
                    Control::Shape(shape) => match shape.$borrow() {
                        ShapeObject::Picture(p) => p.caption.$borrow(),
                        other => other.$drawing().and_then(|d| d.caption.$borrow()),
                    },
                    _ => None,
                };
                if let Some(caption) = caption {
                    for p in &$($m)? caption.paragraphs {
                        child(p, visit);
                    }
                }
                if let Control::Table(table) = control {
                    for cell in &$($m)? table.cells {
                        for p in &$($m)? cell.paragraphs {
                            child(p, visit);
                        }
                    }
                } else if let Control::Shape(shape) = control {
                    walk_textboxes(shape, visit);
                } else {
                    let paragraphs = match control {
                        Control::Footnote(note) => Some(&$($m)? note.paragraphs),
                        Control::Endnote(note) => Some(&$($m)? note.paragraphs),
                        _ => control.$hf(),
                    };
                    if let Some(paragraphs) = paragraphs {
                        for p in paragraphs {
                            child(p, visit);
                        }
                    }
                }
            }
        }
    };
}

numbering_walk!(
    walk,
    walk_controls,
    as_ref,
    drawing,
    header_footer_paragraphs
);
numbering_walk!(
    walk_mut,
    walk_controls_mut,
    as_mut,
    drawing_mut,
    header_footer_paragraphs_mut,
    mut
);
