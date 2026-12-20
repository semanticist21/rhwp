//! 메모 칸에서 받은 전체 글 중 바뀐 부분만 문단 편집기로 고친다.

use crate::model::paragraph::Paragraph;

/// 같은 앞뒤 글을 제외한 부분에만 원래 글자 모양을 자리별로 잇는다.
fn replace_line(para: &mut Paragraph, line: &str) {
    if para.text == line {
        return;
    }
    // 앞뒤에 글을 동시에 더해도 가운데 남은 원문을 덮어쓰지 않는다.
    if !para.text.is_empty() && line.len() > para.text.len() {
        if let Some((before, after)) = line.split_once(para.text.as_str()) {
            para.insert_text_at(para.text.chars().count(), after);
            para.insert_text_at(0, before);
            para.invalidate_layout_inputs();
            return;
        }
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

/// 같은 앞글이나 뒷글이 줄을 넘었는지 본다. 줄마다 독립적으로 고쳤다면 원래 문단에서 편집한다.
fn crosses_break(
    old: impl Iterator<Item = (usize, char)>,
    new: impl Iterator<Item = (usize, char)>,
) -> bool {
    old.zip(new)
        .take_while(|((_, a), (_, b))| a == b)
        .any(|((from, _), (to, _))| from != to)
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

/// 앞뒤의 같은 문단은 그대로 둔다. 바꾼 부분은 줄바꿈을 뺀 글에서 실제로 바뀐
/// 글자만 고친 다음 새 줄바꿈 위치에서 나눠, 문단을 넘긴 글자의 모양도 유지한다.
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

    let old = changed
        .iter()
        .enumerate()
        .flat_map(|(i, p)| p.text.chars().map(move |c| (i, c)));
    let new = lines
        .iter()
        .enumerate()
        .flat_map(|(i, line)| line.chars().map(move |c| (i, c)));
    let same_breaks = changed.len() == lines.len()
        && !crosses_break(old.clone(), new.clone())
        && !crosses_break(old.rev(), new.rev());

    if same_breaks {
        for (mut para, line) in changed.into_iter().zip(lines) {
            replace_line(&mut para, line);
            paragraphs.push(para);
        }
    } else if changed.is_empty() {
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
        // 줄마다 따로 고치면 ‘가/나/다’를 ‘가나/다!’로 바꿀 때 ‘나’를 새 글로 여기게 된다.
        join(&mut changed);
        let mut para = std::mem::take(&mut changed[0]);
        replace_line(&mut para, &lines.concat());
        let first = paragraphs.len();
        split(para, lines, &mut paragraphs);

        // 문단 모양은 같은 줄에 남기고 새로 늘어난 줄은 마지막 문단을 따른다.
        if changed.len() > 1 {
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
