//! 메모 칸에서 받은 전체 글 중 바뀐 부분만 문단 편집기로 고친다.

use crate::model::paragraph::Paragraph;

/// 같은 앞뒤 글을 제외한 부분에만 원래 글자 모양을 자리별로 잇는다.
fn replace_line(para: &mut Paragraph, line: &str) {
    if para.text == line {
        return;
    }
    let prefix = para
        .text
        .chars()
        .zip(line.chars())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum::<usize>();
    let suffix = common_tail(&para.text[prefix..], &line[prefix..]);
    let at = para.text[..prefix].chars().count();
    let delete = para.text[prefix..para.text.len() - suffix].chars().count();
    para.replace_text_inheriting_char_shapes(at, delete, &line[prefix..line.len() - suffix]);
    para.has_para_text = !para.text.is_empty();
    para.invalidate_layout_inputs();
}

fn common_tail(old: &str, new: &str) -> usize {
    old.chars()
        .rev()
        .zip(new.chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(a, _)| a.len_utf8())
        .sum()
}

// 긴 메모에서 여러 줄을 한 번에 합치거나 나눠도 같은 앞 글을 매번 복사하지 않게 반씩 처리한다.
fn join(paragraphs: &mut [Paragraph]) {
    if paragraphs.len() > 1 {
        let (left, right) = paragraphs.split_at_mut(paragraphs.len() / 2);
        join(left);
        join(right);
        left[0].merge_from(&right[0]);
    }
}

fn split(mut para: Paragraph, lines: &[&str], out: &mut Vec<Paragraph>) {
    if lines.len() == 1 {
        out.push(para);
        return;
    }
    let (left, right) = lines.split_at(lines.len() / 2);
    let at = left.iter().map(|line| line.chars().count()).sum();
    let tail = para.split_at(at);
    split(para, left, out);
    split(tail, right, out);
}

/// 앞뒤의 같은 문단은 그대로 두고 기존 문단을 짝지어 고친다. 줄 수가 바뀐 곳은
/// 원래 글자 모양을 버리지 않도록 문단을 먼저 합쳐 고치고 최종 줄바꿈 위치에서 나눈다.
pub(super) fn edit(mut paragraphs: Vec<Paragraph>, text: &str) -> Vec<Paragraph> {
    let lines: Vec<_> = text.split('\n').collect();
    let same = paragraphs
        .iter()
        .zip(&lines)
        .take_while(|(p, line)| p.text == **line)
        .count();
    let tail = paragraphs[same..]
        .iter()
        .rev()
        .zip(lines[same..].iter().rev())
        .take_while(|(p, line)| p.text == **line)
        .count();
    let mut unchanged = paragraphs.split_off(paragraphs.len() - tail);
    let mut changed = paragraphs.split_off(same);
    let lines = &lines[same..lines.len() - tail];

    if changed.is_empty() {
        for line in lines {
            let mut para = paragraphs
                .last()
                .or_else(|| unchanged.first())
                .map(Paragraph::new_empty_like)
                .unwrap_or_else(Paragraph::new_empty);
            replace_line(&mut para, line);
            paragraphs.push(para);
        }
    } else if !lines.is_empty() {
        // 줄바꿈만 옮기면 다른 문단으로 넘어간 글자도 원래 모양을 유지한다.
        let common_lines = changed.len().min(lines.len());
        let moved_breaks = common_lines > 1
            && changed
                .iter()
                .flat_map(|p| p.text.bytes())
                .eq(lines.iter().flat_map(|line| line.bytes()));
        let paired = if moved_breaks { 0 } else { common_lines - 1 };
        for (mut para, line) in changed.drain(..paired).zip(lines) {
            replace_line(&mut para, line);
            paragraphs.push(para);
        }
        join(&mut changed);
        let mut para = std::mem::take(&mut changed[0]);
        let lines = &lines[paired..];
        replace_line(&mut para, &lines.concat());
        let first = paragraphs.len();
        split(para, lines, &mut paragraphs);
        if moved_breaks {
            // 문단 모양은 같은 줄에 남기고 새로 늘어난 줄은 마지막 문단을 따른다.
            for (i, line) in paragraphs[first..].iter_mut().enumerate().skip(1) {
                let template = &changed[i.min(changed.len() - 1)];
                line.para_shape_id = template.para_shape_id;
                line.style_id = template.style_id;
            }
        }
    }
    paragraphs.append(&mut unchanged);
    paragraphs
}
