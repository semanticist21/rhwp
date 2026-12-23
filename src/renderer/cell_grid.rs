//! 원고지 칸 조판.
//!
//! 줄 격자·글자 격자가 있고 원고지 정서법(`wonggojiFormat`)이 켜진 구역에서 한/글 12.30(Mac)은
//! 본문 글자를 칸에 하나씩 놓는다. 아래 규칙은 한/글이 만든 200자 원고지(B5, 칸 2863HU·줄 3968HU,
//! 함초롬바탕 19.2pt) 문서의 인쇄 PDF 글자 원점과 저장 줄(`linesegarray`)에서 읽었다.
//!
//! - 한 칸에 한 글자. 한글·한자·전각 기호·공백·라틴 대문자·`-`·`(`·`"`·`!`·`?` 같은 기호는 한 칸이다.
//! - 라틴 소문자·숫자·`.`·`,`는 이어지면 두 자가 한 칸에 든다(`20|24`, `ap|py`, `t.`, `3,|00|0`).
//!   두 자의 폭이 칸보다 넓으면 따로 든다(`m|n`, `m|o`. `w|w`는 한 칸).
//! - 글리프는 칸 가운데에 놓는다(둘이면 두 전진폭의 합을 가운데에). 홀로 칸을 차지한 `.`·`,`는
//!   숫자 둘이 들 자리의 왼쪽에 놓인다.
//! - 줄은 칸 수로 나눈다. 한글은 글자마다 끊고, 라틴·숫자 낱말은 본래 폭으로 남은 칸에 드는지 본 뒤
//!   칸에 놓는다(그래서 대문자 낱말은 줄 끝을 넘칠 수 있다). 공백과 줄 머리 금칙 글자는 줄 끝에 매단다.
//! - 각주·미주 번호와 자동 번호는 자릿수와 상관없이 한 칸이다. 주석 번호는 줄이 다 차도 다음 줄로
//!   넘기지 않고 줄 끝에 매단다.
//! - 글자처럼 둔 개체는 폭을 칸으로 올린 만큼 차지하고 첫 칸 왼쪽에 붙는다. 남은 칸에 다 들지 않으면
//!   다음 줄로 넘긴다.
//! - 문단 왼쪽 여백·첫 줄 들여쓰기·내어쓰기는 저마다 칸으로 올리고 오른쪽 여백을 뺀 칸 수는 내린다.
//! - 가운데·오른쪽 정렬은 들여쓰기 칸을 뺀 빈칸의 절반(내림)·전부만큼 줄을 민다. 나머지 정렬은 왼쪽에 둔다.
//! - 줄은 줄 격자 높이의 배수를 차지하고 글자는 그 가운데에 선다.
//! - 어울림·자리차지 개체는 걸친 칸을 모두 비운다. 줄이 개체와 만나는지는 격자 높이가 아니라 줄 위끝부터
//!   글자 높이까지로 본다. 자리차지 개체에 막힌 줄은 개체 뒤 첫 격자 줄로 내려간다(빈 줄도 그렇다).
//! - 개체 옆 좁은 줄에서는 남은 칸에 본래 폭으로 다 들지 않는 라틴 낱말을 칸이 차는 자리에서 끊는다.
//! - 표는 위아래 바깥 여백까지의 높이를 줄 격자 줄 수로 올린 띠를 차지한다. 표만 든 문단의 글자처럼 취급한
//!   표는 띠 가운데, 들인 칸 다음 칸 왼쪽에 놓이고, 자리 차지 표는 띠 위에 놓인 뒤 문단 줄이 한 줄을 더 쓴다.
//!   글 위에 놓인 자리 차지 표는 글이 띠 다음 줄부터 칸에 놓인다.

use crate::model::control::Control;
use crate::model::paragraph::CellGrid;

/// 줄을 나눌 때 각주·미주 번호가 선 자리.
const NOTE_MARK: char = '\u{FFF9}';
/// 줄을 나눌 때 자동 번호가 선 자리.
const NUMBER_MARK: char = '\u{FFFC}';
/// 글자처럼 둔 개체가 선 자리. 전진폭을 칸으로 올린 만큼 칸을 차지하고 첫 칸 왼쪽에 붙는다.
const OBJECT_MARK: char = '\u{FFFA}';

/// 이어지면 두 자가 한 칸에 드는 반각 글자.
pub(crate) fn pairs_in_cell(ch: char) -> bool {
    ch.is_ascii_lowercase() || ch.is_ascii_digit() || ch == '.' || ch == ','
}

/// 라틴 낱말을 이루는 글자(공백이 아닌 ASCII 글자·기호).
fn in_latin_word(ch: char) -> bool {
    ch.is_ascii_graphic()
}

/// 한 줄 글자들의 칸 배치. `cell[i]`는 i번째 글자가 든 칸(줄 첫 칸이 0), `offset[i]`는 그 칸
/// 왼쪽에서 글리프 원점까지의 거리, `cells`는 줄이 차지한 칸 수다.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct LinePlacement {
    pub cell: Vec<usize>,
    pub offset: Vec<f64>,
    pub cells: usize,
}

/// 한 줄을 칸에 놓는다. `advances[i]`는 i번째 글자의 전진폭, `digit_advances[i]`는 그 글자 글꼴의
/// 숫자 폭(홀로 선 `.`·`,` 자리), `cols`는 줄의 칸 수, `cell`은 칸 폭이다. 단위는 셋이 같으면 된다.
/// 줄이 비운 `first_cell`칸 뒤로 `cols`칸까지 칸에 놓고, 그 너머 글자는 다음 칸 왼쪽부터 본래 폭으로 잇는다.
/// `odd_cell`은 칸 폭이 홀수 HWPUNIT이라는 뜻이다.
pub(crate) fn place_line(
    chars: &[char],
    advances: &[f64],
    digit_advances: &[f64],
    first_cell: usize,
    cols: usize,
    cell: f64,
    odd_cell: bool,
) -> LinePlacement {
    let mut placement = LinePlacement {
        cell: vec![0; chars.len()],
        offset: vec![0.0; chars.len()],
        cells: first_cell,
    };
    let advance = |i: usize| advances.get(i).copied().unwrap_or(0.0);
    let mut i = 0;
    // 한/글 12.30은 첫 줄을 한 칸 들이면 스물한째 칸까지, 두 칸 들이면 스물두째 칸까지 칸에 놓는다.
    let limit = cols + first_cell;
    // 바로 앞 칸이 반각 짝이었는가.
    let mut after_pair = false;
    while i < chars.len() {
        let k = placement.cells;
        let pair = pairs_in_cell(chars[i])
            && chars.get(i + 1).copied().is_some_and(pairs_in_cell)
            && advance(i) + advance(i + 1) <= cell + 0.01;
        // 한/글 12.30은 칸 폭이 홀수 HWPUNIT이면 반각 짝 바로 뒤의 낱자 하나에 칸을 다 쓴 뒤에도 칸을 준다
        // (`10|0%`의 0, `ab|C`의 C). 칸 폭이 짝수면 주지 않는다. 2026-12-23에 칸 폭만 바꾼 문서를 인쇄해
        // 2551·2863에서는 주고 2466·2700·2800에서는 주지 않음을 봤다. 반 칸을 내림해 세는 것으로 보인다.
        let extra = k == limit && odd_cell && after_pair && !pair && chars[i] != OBJECT_MARK;
        if k >= limit && !extra {
            // 칸을 넘친 글자는 칸 없이 본래 폭으로 잇는다(한/글 `E|FG`).
            let mut x = 0.0;
            for j in i..chars.len() {
                placement.cell[j] = k;
                placement.offset[j] = x;
                x += advance(j);
            }
            placement.cells = k + 1;
            break;
        }
        after_pair = pair;
        if chars[i] == OBJECT_MARK {
            placement.cell[i] = k;
            placement.cells = k + cells_for(advance(i), cell);
            i += 1;
            continue;
        }
        if pair {
            let start = (cell - advance(i) - advance(i + 1)) / 2.0;
            placement.cell[i] = k;
            placement.cell[i + 1] = k;
            placement.offset[i] = start;
            placement.offset[i + 1] = start + advance(i);
            i += 2;
        } else {
            placement.cell[i] = k;
            placement.offset[i] = if chars[i] == NOTE_MARK {
                // 한/글 12.30은 각주·미주 번호를 칸 왼쪽에 붙인다(본문의 번호도 주석 글 앞의 번호도).
                0.0
            } else if matches!(chars[i], '.' | ',') {
                (cell - 2.0 * digit_advances.get(i).copied().unwrap_or(0.0)) / 2.0
            } else {
                (cell - advance(i)) / 2.0
            };
            i += 1;
        }
        placement.cells = k + 1;
    }
    placement
}

/// 길이 `length`를 덮는 칸 수(올림). 화면 좌표의 반올림 오차는 넘친 것으로 보지 않는다.
pub(crate) fn cells_for(length: f64, cell: f64) -> usize {
    if cell <= 0.0 {
        return 0;
    }
    (length / cell - 1e-3).ceil().max(0.0) as usize
}

/// 글자 차례 `chars`(라틴 낱말 하나)를 `room`칸까지 놓았을 때 든 글자 수와 칸 수.
fn fill_word(chars: &[char], natural: &[i32], cell: i32, room: usize) -> (usize, usize) {
    let width = |i: usize| natural.get(i).copied().unwrap_or(cell);
    let mut cells = 0;
    let mut i = 0;
    while i < chars.len() && cells < room {
        let pair = pairs_in_cell(chars[i])
            && chars.get(i + 1).copied().is_some_and(pairs_in_cell)
            && width(i) + width(i + 1) <= cell;
        i += if pair { 2 } else { 1 };
        cells += 1;
    }
    (i, cells)
}

/// 문단을 줄로 나눈다. 돌려주는 값은 줄마다 첫 글자 차례다(첫 줄은 0).
///
/// `natural[i]`는 i번째 글자의 본래 전진폭(HWPUNIT, 반각 두 자가 한 칸에 드는지 볼 때만 쓴다),
/// `width`는 줄 폭(칸 수는 내림한다), `first_cells`·`rest_cells`는 첫 줄·나머지 줄이 비우는 칸 수다. `\n`은 강제 줄 바꿈이다.
pub(crate) fn line_starts(
    chars: &[char],
    natural: &[i32],
    width: i32,
    cell: i32,
    first_cells: usize,
    rest_cells: usize,
) -> Vec<usize> {
    let mut starts = vec![0];
    let mut first = first_cells;
    loop {
        let from = starts.last().copied().unwrap_or(0);
        let end = line_end(chars, natural, from, width, cell, first);
        if end >= chars.len() && (end == from || chars.last() != Some(&'\n')) {
            return starts;
        }
        starts.push(end);
        first = rest_cells;
    }
}

/// 줄 끝 너머에 매달 수 있는 라틴 글자 수. 한/글 12.30(2026-12-23 인쇄)은 `AB|CDE`·`…io|na`·`AB|C!`를
/// 한 줄에 두고 `III|IIII`·`ab|cdef`는 칸이 찬 자리에서 끊는다.
const HUNG_TAIL: usize = 3;

/// 줄의 칸이 찬 뒤 남은 라틴 꼬리 `tail`에서 그 줄에 매다는 글자 수.
/// 영숫자 낱말은 통째로만 매달고(넘치면 칸이 찬 자리에서 끊는다), 여는 괄호와 매단 문장부호 뒤에서 새로
/// 시작하는 낱말은 다음 줄로 넘긴다(한/글 `ABCDE|.`·`AB|(가)`).
fn hung_len(tail: &[char]) -> usize {
    let mut over = 0;
    while over < tail.len() {
        let ch = tail[over];
        let len = if ch.is_ascii_alphanumeric() {
            if over > 0 {
                return over;
            }
            tail.iter()
                .take_while(|ch| ch.is_ascii_alphanumeric())
                .count()
        } else if crate::renderer::composer::is_line_end_forbidden(ch) {
            return over;
        } else {
            1
        };
        if over + len > HUNG_TAIL {
            return over;
        }
        over += len;
    }
    over
}

/// `from`에서 시작하는 줄의 끝 글자 차례. 폭 `width`에서 `first`칸을 비우고 채운다.
fn line_end(
    chars: &[char],
    natural: &[i32],
    from: usize,
    width: i32,
    cell: i32,
    first: usize,
) -> usize {
    let cols = (width / cell.max(1)).max(1) as usize;
    let mut k = first;
    let mut i = from;
    while i < chars.len() {
        let ch = chars[i];
        if ch == '\n' {
            // 문단 끝의 강제 줄 바꿈도 빈 줄 하나를 연다(캐럿이 설 줄).
            return i + 1;
        }
        if ch == ' ' || ch == '\t' || ch == NOTE_MARK {
            // 줄 끝을 넘는 공백과 주석 번호는 그 줄에 매달고 다음 줄을 공백으로 시작하지 않는다.
            k += 1;
            i += 1;
            continue;
        }
        let hangs = crate::renderer::composer::is_line_start_forbidden(ch);
        if in_latin_word(ch) && !(hangs && k >= cols) {
            // 줄 끝을 이미 넘은 뒤에 시작하는 낱말은 다음 줄로 간다(한/글 `ABC| D`·`100%| (`).
            if k > cols && i > from {
                return i;
            }
            // 낱말을 어절로 지키는 문단 모양이어도 한/글은 원고지에서 라틴 낱말을 칸이 찬 자리에서 끊는다.
            let end = (i..chars.len())
                .find(|&j| !in_latin_word(chars[j]))
                .unwrap_or(chars.len());
            let word = (&chars[i..end], natural.get(i..end).unwrap_or(&[]));
            let (placed, cells) = fill_word(word.0, word.1, cell, cols.saturating_sub(k));
            let stop = i + placed + hung_len(&word.0[placed..]);
            if stop < end {
                return if stop == from { end } else { stop };
            }
            let tail = (&word.0[placed..], word.1.get(placed..).unwrap_or(&[]));
            k += cells + fill_word(tail.0, tail.1, cell, usize::MAX).1;
            i = end;
            continue;
        }
        if ch == OBJECT_MARK {
            let cells = cells_for(
                f64::from(natural.get(i).copied().unwrap_or(cell)),
                f64::from(cell),
            );
            if k + cells > cols && i > from {
                return i;
            }
            k += cells;
            i += 1;
            continue;
        }
        if k >= cols && i > from && !hangs {
            return i;
        }
        k += 1;
        i += 1;
    }
    i
}

/// 들여쓰기·내어쓰기가 첫 줄과 나머지 줄에서 비우는 칸 수.
pub(crate) fn indent_cells(indent: f64, cell: f64) -> (usize, usize) {
    if indent < 0.0 {
        (0, cells_for(-indent, cell))
    } else {
        (cells_for(indent, cell), 0)
    }
}

/// 글자 높이 `height`(HWPUNIT)의 줄이 차지하는 줄 격자 높이.
pub(crate) fn line_pitch(height: i32, grid: CellGrid) -> i32 {
    let steps = if height <= 0 {
        1
    } else {
        height.saturating_add(grid.line - 1) / grid.line
    };
    steps.max(1).saturating_mul(grid.line)
}

/// 줄에 글자처럼 놓인 개체. `x`는 바깥 여백까지 담은 왼쪽(px)이고 칸에 놓으며 새 자리로 바뀐다.
pub(crate) struct LineObject {
    pub x: f64,
    pub width: f64,
}

/// 한 줄이 놓일 칸 자리. `origin`은 줄 첫 칸 왼쪽, `width`는 거기서 문단 오른쪽 여백까지의 폭(px)이고
/// 줄은 `first_cells`칸을 비우고 시작한다. `number_chars`는 줄 앞에 글자로 붙인 미주 번호의 글자 수이고,
/// `note_number`는 줄의 첫 자동 번호가 각주 글 앞의 각주 번호라는 뜻이다.
pub(crate) struct LineFrame {
    pub grid: CellGrid,
    pub origin: f64,
    pub width: f64,
    pub first_cells: usize,
    pub number_chars: usize,
    pub note_number: bool,
    pub alignment: crate::model::style::Alignment,
    pub dpi: f64,
}

/// 문단 배치가 만든 한 줄의 글자 런과 개체를 칸에 놓는다. 양쪽 정렬 등으로 벌린 간격은 버린다. 커서·선택·그리기가
/// 모두 런의 `layout_positions`를 읽으므로 글자 자리는 여기 한 곳에서 정해진다.
pub(crate) fn place_line_runs(
    line: &mut crate::renderer::render_tree::RenderNode,
    objects: &mut [LineObject],
    frame: &LineFrame,
    next_id: &mut dyn FnMut() -> crate::renderer::render_tree::NodeId,
) {
    use crate::renderer::layout::{compute_char_positions, estimate_text_width};
    use crate::renderer::render_tree::RenderNodeType;

    let &LineFrame {
        grid,
        origin,
        width,
        first_cells,
        number_chars,
        note_number,
        alignment,
        dpi,
    } = frame;
    let cell = crate::renderer::hwpunit_to_px(grid.cell, dpi);
    if cell <= 0.0 {
        return;
    }
    // 표시 글자가 원문과 다른 런(필드 결과·글자 겹침)은 칸 수를 셀 수 없어 줄째로 둔다.
    // 자리표 한 글자로 그리는 자동 번호는 그 글자처럼 한 칸이다.
    let single = |run: &crate::renderer::render_tree::TextRunNode| run.text.chars().count() == 1;
    if line.children.iter().any(|child| match &child.node_type {
        RenderNodeType::TextRun(run) => {
            run.char_overlap.is_some() || (run.display_text.is_some() && !single(run))
        }
        _ => false,
    }) {
        return;
    }
    let mut chars = Vec::new();
    let mut advances = Vec::new();
    let mut digits = Vec::new();
    // 개체 앞뒤 글자는 자연 배치의 가로 차례로 안다.
    let mut object_at = vec![0; objects.len()];
    let mut pending = 0;
    let mut object_before =
        |x: f64, chars: &mut Vec<char>, advances: &mut Vec<f64>, digits: &mut Vec<f64>| {
            while objects
                .get(pending)
                .is_some_and(|object| object.x <= x + 0.5)
            {
                object_at[pending] = chars.len();
                chars.push(OBJECT_MARK);
                advances.push(objects[pending].width);
                digits.push(0.0);
                pending += 1;
            }
        };
    for child in &mut line.children {
        let width = child.bbox.width;
        if matches!(
            child.node_type,
            RenderNodeType::TextRun(_) | RenderNodeType::FootnoteMarker(_)
        ) {
            object_before(child.bbox.x, &mut chars, &mut advances, &mut digits);
        }
        let leading_note = note_number && !chars.contains(&NOTE_MARK);
        let mut mark = |ch: char| {
            chars.push(ch);
            advances.push(width);
            digits.push(0.0);
        };
        let run = match &mut child.node_type {
            RenderNodeType::TextRun(run) => run,
            RenderNodeType::FootnoteMarker(_) => {
                mark(NOTE_MARK);
                continue;
            }
            _ => continue,
        };
        run.style.extra_word_spacing = 0.0;
        run.style.extra_char_spacing = 0.0;
        run.style.extra_dash_advance = 0.0;
        if run.display_text.is_some() {
            // 각주 글 앞의 번호는 본문의 주석 번호처럼 칸 왼쪽에 붙는다.
            mark(if leading_note { NOTE_MARK } else { NUMBER_MARK });
            continue;
        }
        let positions = compute_char_positions(&run.text, &run.style);
        let digit = estimate_text_width("0", &run.style);
        for (i, ch) in run.text.chars().enumerate() {
            chars.push(ch);
            advances.push(positions.get(i + 1).copied().unwrap_or(0.0) - positions[i]);
            digits.push(digit);
        }
    }
    object_before(f64::INFINITY, &mut chars, &mut advances, &mut digits);
    let cols = (width / cell + 1e-3).floor().max(1.0) as usize;
    let odd_cell = grid.cell % 2 != 0;
    // 미주 번호는 글자 수와 상관없이 본문의 주석 번호처럼 한 칸이고 칸 왼쪽에 붙는다.
    let number = number_chars.min(chars.len());
    let mut placement = if number > 1 {
        let width: f64 = advances[..number].iter().sum();
        let one = |rest: &[f64], first: f64| [&[first][..], &rest[number..]].concat();
        let mut placement = place_line(
            &[&[NOTE_MARK][..], &chars[number..]].concat(),
            &one(&advances, width),
            &one(&digits, 0.0),
            first_cells,
            cols,
            cell,
            odd_cell,
        );
        let (at, mut left) = (placement.cell[0], placement.offset[0]);
        placement.cell.splice(..1, vec![at; number]);
        let offsets: Vec<f64> = advances[..number]
            .iter()
            .map(|advance| {
                left += advance;
                left - advance
            })
            .collect();
        placement.offset.splice(..1, offsets);
        placement
    } else {
        place_line(
            &chars,
            &advances,
            &digits,
            first_cells,
            cols,
            cell,
            odd_cell,
        )
    };
    let free = cols.saturating_sub(placement.cells);
    let shift = match alignment {
        crate::model::style::Alignment::Center => free / 2,
        crate::model::style::Alignment::Right => free,
        _ => 0,
    };
    placement.cells += shift;
    for at in &mut placement.cell {
        *at += shift;
    }
    // 런을 칸마다 나눈다. 한 런 안의 글자 경계가 본래 전진폭이어야 그리기의 글리프 폭 맞춤
    // (SVG textLength·Canvas scaleX)이 칸 사이 빈자리만큼 글리프를 늘이지 않는다.
    let mut next = 0;
    for mut child in std::mem::take(&mut line.children) {
        while chars.get(next) == Some(&OBJECT_MARK) {
            next += 1;
        }
        // 칸으로 나눈 조각은 원래 런을 본뜬다.
        let RenderNodeType::TextRun(run) = &mut child.node_type else {
            if matches!(child.node_type, RenderNodeType::FootnoteMarker(_)) {
                child.bbox.x = origin + placement.cell[next] as f64 * cell + placement.offset[next];
                next += 1;
            } else if let Some((object, &at)) =
                objects.iter().zip(&object_at).find(|(object, _)| {
                    child.bbox.x >= object.x - 0.5 && child.bbox.x < object.x + object.width + 0.5
                })
            {
                let x = origin + placement.cell[at] as f64 * cell;
                crate::renderer::layout::vertical_body::translate(&mut child, x - object.x, 0.0);
            }
            line.children.push(child);
            continue;
        };
        let text: Vec<char> = run.text.chars().collect();
        if text.is_empty() {
            // 문단 끝 표시 런은 다음 칸 왼쪽에 둔다.
            child.bbox.x = origin + placement.cells as f64 * cell;
            line.children.push(child);
            continue;
        }
        // 누름틀 경계 표지는 나누면 자리가 흐트러져 런째로 둔다.
        let splittable = matches!(
            run.field_marker,
            crate::renderer::render_tree::FieldMarkerType::None
        );
        let mut start = 0;
        while start < text.len() {
            let mut end = start + 1;
            while end < text.len()
                && (!splittable || placement.cell[next + end] == placement.cell[next + start])
            {
                end += 1;
            }
            let x = |i: usize| {
                origin + placement.cell[next + i] as f64 * cell + placement.offset[next + i]
            };
            let left = x(start);
            let mut positions = Vec::with_capacity(end - start + 1);
            let mut previous = 0.0f64;
            for i in start..end {
                previous = previous.max(x(i) - left);
                positions.push(previous);
            }
            positions.push(previous.max(x(end - 1) - left + advances[next + end - 1]));
            let mut piece = child.clone();
            if start > 0 {
                piece.id = next_id();
            }
            if let RenderNodeType::TextRun(part) = &mut piece.node_type {
                if start > 0 || end < text.len() {
                    part.text = text[start..end].iter().collect();
                    part.char_start = part.char_start.map(|first| first + start);
                }
                if end < text.len() {
                    part.is_para_end = false;
                    part.is_line_break_end = false;
                }
            }
            piece.bbox.x = left;
            piece.bbox.width = positions[end - start];
            if let RenderNodeType::TextRun(part) = &mut piece.node_type {
                part.layout_positions = Some(positions);
            }
            line.children.push(piece);
            start = end;
        }
        next += text.len();
    }
    for (object, &at) in objects.iter_mut().zip(&object_at) {
        object.x = origin + placement.cell[at] as f64 * cell;
    }
}

/// 칸에 맞춰 짜는 본문 문단인가: 문단 모양이 줄 격자를 쓰고(문단 모양 bit 8) 칸에 놓을 수 있는
/// 개체나 글을 비키게 하는 그림·도형, 글 위에 놓인 자리 차지 표([`row_band_table`])만 든 글 문단이다. 그 밖의
/// 표가 든 문단은 칸에 짜지 않는다.
pub(crate) fn paragraph_takes_grid(
    para: &crate::model::paragraph::Paragraph,
    para_shapes: &[crate::model::style::ParaShape],
) -> bool {
    !para.line_segs.is_empty() && !para.layout_float_band && body_takes_grid(para, para_shapes)
}

/// 줄과 상관없이 문단 모양·개체로 본 본문의 칸 조판 대상인가. 저장 줄 없이 연 문단에 줄을 지을지 정한다.
pub(crate) fn body_takes_grid(
    para: &crate::model::paragraph::Paragraph,
    para_shapes: &[crate::model::style::ParaShape],
) -> bool {
    takes_grid(para, para_shapes, true)
}

/// 표 칸·글상자처럼 본문 밖 문단이 칸 조판 대상인가. 글을 비키게 하는 개체가 든 문단은 지금처럼 짠다.
pub(crate) fn shape_takes_grid(
    para: &crate::model::paragraph::Paragraph,
    para_shapes: &[crate::model::style::ParaShape],
) -> bool {
    takes_grid(para, para_shapes, false)
}

/// 글을 비키게 하는 그림·도형인가.
fn pushes_text(control: &Control) -> bool {
    use crate::model::shape::TextWrap;
    let common = match control {
        Control::Picture(picture) => &picture.common,
        Control::Shape(shape) => shape.common(),
        _ => return false,
    };
    !common.treat_as_char
        && !matches!(
            common.text_wrap,
            TextWrap::BehindText | TextWrap::InFrontOfText
        )
}

fn takes_grid(
    para: &crate::model::paragraph::Paragraph,
    para_shapes: &[crate::model::style::ParaShape],
    beside_objects: bool,
) -> bool {
    para_shapes
        .get(para.para_shape_id as usize)
        .is_some_and(|shape| shape.attr1 & (1 << 8) != 0)
        && para.controls.iter().all(|control| {
            use crate::model::shape::TextWrap;
            if beside_objects && pushes_text(control) {
                return true;
            }
            // 글 위에 놓인 자리 차지 표: 글은 표 띠 다음 줄부터 칸에 놓인다.
            if beside_objects
                && matches!(control, Control::Table(table) if !table.common.treat_as_char)
                && !para.text.trim().is_empty()
                && row_band_table(para, para_shapes).is_some()
            {
                return true;
            }
            let common = match control {
                // 머리말·꼬리말은 첫 문단에 붙지만 글 사이에 자리를 차지하지 않고, 주석 번호는 한 칸이다.
                Control::Header(_)
                | Control::Footer(_)
                | Control::Footnote(_)
                | Control::Endnote(_) => return true,
                Control::Picture(picture) => &picture.common,
                Control::Shape(shape) => shape.common(),
                Control::Equation(equation) => &equation.common,
                _ => return crate::renderer::composer::control_is_width_neutral_marker(control),
            };
            common.treat_as_char
                || matches!(
                    common.text_wrap,
                    TextWrap::BehindText | TextWrap::InFrontOfText
                )
        })
}

/// 원고지 본문에서 줄 격자 띠를 차지하는 표([`row_band_table`])와 그 잰 크기.
pub(crate) struct RowBandTable {
    pub paragraph: usize,
    pub control: usize,
    /// 잰 표 높이(HWPUNIT, 바깥 여백 제외).
    pub height: i32,
    /// 표를 칸에 놓을 때 쓰는 첫 줄 들여쓰기(HWPUNIT). 왼쪽·양쪽 정렬이 아니면 0이다.
    pub indent: i32,
    /// 표만 든 문단에서 자리 차지 표 아래에 문단이 갖는 줄의 높이(HWPUNIT). 없으면 0이다.
    pub tail: i32,
}

/// 원고지 본문 문단에 개체가 표 하나뿐이고 그 표가 줄 격자 띠를 차지하면 그 표의 차례. 문단 위끝에 붙인
/// 자리 차지 표(글이 함께 있어도 된다)와, 표만 든 문단의 글자처럼 취급한 표만 본다(다른 배치는 한/글
/// 규칙을 재지 않았다).
pub(crate) fn row_band_table(
    para: &crate::model::paragraph::Paragraph,
    para_shapes: &[crate::model::style::ParaShape],
) -> Option<usize> {
    use crate::model::shape::{TextWrap, VertRelTo};
    let on_grid = para_shapes
        .get(para.para_shape_id as usize)
        .is_some_and(|shape| shape.attr1 & (1 << 8) != 0);
    if !on_grid {
        return None;
    }
    let mut objects = para.controls.iter().enumerate().filter(|(_, control)| {
        !crate::renderer::composer::control_is_width_neutral_marker(control)
    });
    let (index, Control::Table(table)) = objects.next()? else {
        return None;
    };
    if objects.next().is_some() {
        return None;
    }
    let common = &table.common;
    let above_text = !common.treat_as_char
        && common.text_wrap == TextWrap::TopAndBottom
        && common.vert_rel_to == VertRelTo::Para
        && common.vertical_offset == 0;
    // 글과 함께 든 글자처럼 취급한 표는 재지 않았다.
    (above_text || (common.treat_as_char && para.text.trim().is_empty())).then_some(index)
}

/// 렌더 사본에서 [`row_band_table`] 표가 차지하는 자리를 줄 격자에 맞춘다.
///
/// 한/글 12.30은 표와 위아래 바깥 여백의 높이를 줄 격자 줄 수로 올린 띠를 비운다. 글자처럼 취급한 표는
/// 그 띠 가운데, 들인 칸 다음 칸 왼쪽에 놓는다. 자리 차지 표는 띠 위에 놓고 표가 걸린 문단의 줄이 그
/// 아래 한 줄을 차지한다. 글과 한 문단에 든 자리 차지 표는 글이 띠 다음 줄부터 칸에 놓인다(2026-12-24
/// 200자 B5에서 줄 수와 안팎 여백을 바꾼 표 10개와 글과 함께 든 표 4개의 인쇄 PDF, 한/글이 다시 저장한 줄).
/// 띠에서 남는 높이와 칸까지의 거리는 표 바깥 여백에 담아 표 배치가 그대로 쓰게 한다.
/// 쪽을 넘어 나뉘는 표도 전체 높이로 띠를 잡는다(조각마다의 띠는 재지 않았다).
fn fit_table_rows(
    para: &mut crate::model::paragraph::Paragraph,
    fit: &RowBandTable,
    grid: CellGrid,
) {
    let Some(Control::Table(table)) = para.controls.get_mut(fit.control) else {
        return;
    };
    let inline = table.common.treat_as_char;
    let occupied = fit
        .height
        .saturating_add(i32::from(table.outer_margin_top))
        .saturating_add(i32::from(table.outer_margin_bottom));
    let slack = line_pitch(occupied, grid) - occupied;
    let above = if inline { slack / 2 } else { 0 };
    // 표 아래 문단 줄은 표 배치가 제 높이로 더하므로 줄 격자까지 모자란 만큼을 함께 담는다. 그 줄을
    // 줄 격자 높이로 키우면 표 높이와 같아질 때 표 배치가 표의 줄로 읽는다.
    let below = slack - above
        + if !inline && fit.tail > 0 {
            line_pitch(fit.tail, grid) - fit.tail
        } else {
            0
        };
    let left = if inline && fit.indent > 0 {
        let (cells, _) = indent_cells(f64::from(fit.indent), f64::from(grid.cell));
        cells as i32 * grid.cell - fit.indent
    } else {
        0
    };
    let grow = |margin: i16, by: i32| {
        i16::try_from(i32::from(margin).saturating_add(by)).unwrap_or(i16::MAX)
    };
    table.outer_margin_top = grow(table.outer_margin_top, above);
    table.outer_margin_bottom = grow(table.outer_margin_bottom, below);
    table.outer_margin_left = grow(table.outer_margin_left, left);
    table.common.margin.top = table.outer_margin_top;
    table.common.margin.bottom = table.outer_margin_bottom;
    table.common.margin.left = table.outer_margin_left;
    if inline {
        // 표가 든 줄은 띠가 이미 줄 격자를 채운다. 표를 넣기 전 빈 줄일 때 담아 둔 격자 나머지를 버린다.
        for line in &mut para.line_segs {
            line.line_spacing = 0;
        }
    }
}

/// 렌더 정규화본의 원고지 문단에 칸 격자를 붙이고 줄을 줄 격자 높이로 바꾼다.
///
/// 저장 줄의 높이·기준선은 글자 크기(한/글도 그렇게 저장한다)라 렌더 사본에서만 줄 상자를 격자
/// 높이로 키우고 기준선을 그 가운데로 내린다. 세로 위치는 앞 문단 끝에서 이어 붙이되, 저장 위치가
/// 앞 문단보다 작아진 곳(쪽 첫 줄)은 저장값을 따른다. 바꾼 문단 차례를 돌려준다.
pub(crate) fn project_section_rows(
    paragraphs: &mut [crate::model::paragraph::Paragraph],
    para_shapes: &[crate::model::style::ParaShape],
    grid: CellGrid,
    tables: &[RowBandTable],
) -> Vec<usize> {
    let mut changed = Vec::new();
    let mut next_y: Option<i32> = None;
    let mut previous_first: Option<i32> = None;
    // 글을 비키게 하는 개체 뒤로는 문단 사이 틈도 한/글이 저장한 자리다.
    let mut beside_objects = false;
    for (index, para) in paragraphs.iter_mut().enumerate() {
        if let Some(table) = tables.iter().find(|table| table.paragraph == index) {
            fit_table_rows(para, table, grid);
            changed.push(index);
        }
        let Some(first) = para.line_segs.first().map(|line| line.vertical_pos) else {
            continue;
        };
        let host = para.controls.iter().any(pushes_text);
        beside_objects |= host;
        if !paragraph_takes_grid(para, para_shapes) {
            next_y = para.line_segs.last().map(|line| {
                line.vertical_pos
                    .saturating_add(line.line_height)
                    .saturating_add(line.line_spacing)
            });
            previous_first = Some(first);
            continue;
        }
        para.line_segs[0].vertical_pos = match (next_y, previous_first) {
            (_, Some(previous)) if first < previous => first,
            (Some(end), _)
                if beside_objects && !crate::renderer::para_has_no_stored_line_segs(para) =>
            {
                end.max(first)
            }
            (Some(end), _) => end,
            _ => first,
        };
        raise_rows(para, grid);
        para.layout_cell_grid = Some(grid);
        if host {
            // 개체를 비키는 자리는 저장한 줄이 아니라 쪽을 짤 때 같은 칸 규칙으로 정한다.
            for line in &mut para.line_segs {
                line.tag |= crate::model::paragraph::LineSeg::TAG_IMPLEMENTATION_PROPERTY;
            }
        }
        next_y = para
            .line_segs
            .last()
            .map(|line| line.vertical_pos.saturating_add(line.line_height));
        previous_first = Some(first);
        changed.push(index);
    }
    changed
}

/// 글자와 그 사이 주석 번호·글자처럼 둔 개체를 문서 차례로 늘어놓은 문단 글.
struct GridText {
    chars: Vec<char>,
    natural: Vec<i32>,
    /// 자리마다 (원문 글자 차례, UTF-16 자리). 주석 번호와 개체는 글자 차례가 없다.
    slots: Vec<(Option<usize>, u32)>,
    /// 글자처럼 둔 개체의 (UTF-16 자리, 폭, 높이).
    objects: Vec<(u32, i32, i32)>,
    end: u32,
}

impl GridText {
    fn new(
        para: &crate::model::paragraph::Paragraph,
        grid: CellGrid,
        styles: &crate::renderer::style_resolver::ResolvedStyleSet,
        dpi: f64,
    ) -> Self {
        let mut objects: Vec<(u32, i32, i32)> = Vec::new();
        // 글자와 그 사이 주석 번호·개체를 문서 차례로 늘어놓는다: (글자, 글자 차례, UTF-16 자리).
        let mut slots: Vec<(char, Option<usize>, u32)> = para
            .text
            .chars()
            .enumerate()
            .map(|(i, ch)| {
                let offset = para.char_offsets.get(i).copied().unwrap_or(i as u32);
                (ch, Some(i), offset)
            })
            .collect();
        let end = slots.last().map_or(0, |&(ch, _, offset)| {
            offset + crate::model::paragraph::Paragraph::char_stream_len(ch)
        });
        let offsets = para.control_utf16_positions();
        for (index, control) in para.controls.iter().enumerate() {
            let Some(&offset) = offsets.get(index) else {
                continue;
            };
            match control {
                Control::Footnote(_) | Control::Endnote(_) => {
                    let at = slots.partition_point(|slot| slot.2 < offset);
                    slots.insert(at, (NOTE_MARK, None, offset));
                }
                Control::AutoNumber(_) => {
                    if let Some(slot) = slots.iter_mut().find(|slot| slot.2 == offset) {
                        slot.0 = NUMBER_MARK;
                    }
                }
                Control::Picture(_) | Control::Shape(_) | Control::Equation(_) => {
                    if let Some((width, height)) =
                        crate::renderer::composer::inline_control_occupied_size_hwp(
                            control, styles, dpi,
                        )
                    {
                        let at = slots.partition_point(|slot| slot.2 < offset);
                        slots.insert(at, (OBJECT_MARK, None, offset));
                        objects.push((offset, width, height));
                    }
                }
                _ => {}
            }
        }
        let chars: Vec<char> = slots.iter().map(|slot| slot.0).collect();
        let natural: Vec<i32> = slots
            .iter()
            .map(|&(ch, at, offset)| {
                if ch == OBJECT_MARK && at.is_none() {
                    return objects
                        .iter()
                        .find(|object| object.0 == offset)
                        .map_or(grid.cell, |object| object.1);
                }
                if !ch.is_ascii_graphic() {
                    return grid.cell;
                }
                let style = crate::renderer::layout::resolved_to_text_style(
                    styles,
                    at.and_then(|i| para.char_shape_id_at(i)).unwrap_or(0),
                    1,
                );
                let mut buf = [0u8; 4];
                let px =
                    crate::renderer::layout::estimate_text_width(ch.encode_utf8(&mut buf), &style);
                crate::renderer::px_to_hwpunit(px, dpi)
            })
            .collect();
        Self {
            chars,
            natural,
            slots: slots.iter().map(|slot| (slot.1, slot.2)).collect(),
            objects,
            end,
        }
    }

    fn offset(&self, index: usize) -> u32 {
        self.slots.get(index).map_or(self.end, |slot| slot.1)
    }

    /// 그 자리들에서 가장 큰 글자 크기·개체 높이. 글자도 개체도 없으면 `None`이다.
    fn height(
        &self,
        range: std::ops::Range<usize>,
        para: &crate::model::paragraph::Paragraph,
        styles: &crate::renderer::style_resolver::ResolvedStyleSet,
        dpi: f64,
    ) -> Option<i32> {
        let slots = &self.slots[range];
        slots
            .iter()
            .filter_map(|slot| {
                let id = para.char_shape_id_at(slot.0?)?;
                styles.char_styles.get(id as usize)
            })
            .map(|style| crate::renderer::px_to_hwpunit(style.font_size, dpi))
            .chain(slots.iter().filter_map(|slot| {
                let object = self.objects.iter().find(|object| object.0 == slot.1)?;
                slot.0.is_none().then_some(object.2)
            }))
            .max()
            .filter(|height| *height > 0)
    }
}

/// 떠 있는 개체가 막은 자리를 비켜 원고지 문단의 줄을 짠다. 줄은 격자 높이로 올린 렌더용이고 세로 위치는
/// 문단 첫 줄에서 센다. `column_width`는 단 폭, 막은 자리의 가로는 단 왼쪽에서, 세로는 첫 줄 위끝에서 센다.
/// 줄과 마지막 줄 아래끝을 돌려준다.
pub(crate) fn rows_beside(
    para: &crate::model::paragraph::Paragraph,
    grid: CellGrid,
    column_width: i32,
    styles: &crate::renderer::style_resolver::ResolvedStyleSet,
    dpi: f64,
    exclusions: &[crate::renderer::layout_frame::FrameExclusion],
    // 앞쪽에서 이어지는 문단은 이 UTF-16 자리부터 짠다.
    from: u32,
) -> (Vec<crate::model::paragraph::LineSeg>, i32) {
    use crate::model::paragraph::LineSeg;
    let _forbidden = crate::renderer::composer::ForbiddenScope::enter(styles);
    let style = styles.para_styles.get(para.para_shape_id as usize);
    let cell_px = crate::renderer::hwpunit_to_px(grid.cell, dpi);
    let (first_cells, rest_cells) = indent_cells(style.map_or(0.0, |style| style.indent), cell_px);
    let margins = style.map_or((0.0, 0.0), |style| (style.margin_left, style.margin_right));
    let left = cells_for(margins.0.max(0.0), cell_px) as i32 * grid.cell;
    let full =
        (column_width - crate::renderer::px_to_hwpunit(margins.1, dpi) - left).max(grid.cell);
    let lane = left..left + full / grid.cell * grid.cell;
    let text = GridText::new(para, grid, styles, dpi);
    let mark_height = para
        .char_shapes
        .last()
        .and_then(|shape| styles.char_styles.get(shape.char_shape_id as usize))
        .map(|style| crate::renderer::px_to_hwpunit(style.font_size, dpi))
        .filter(|height| *height > 0)
        .unwrap_or(1000);
    let len = text.chars.len();
    let mut rows: Vec<LineSeg> = Vec::new();
    let mut at = text.slots.partition_point(|slot| slot.1 < from);
    let mut y = 0;
    loop {
        let probe = text
            .height(at..len.min(at + 1), para, styles, dpi)
            .unwrap_or(mark_height);
        let mut frame =
            crate::renderer::layout_frame::LayoutFrame::new(lane.clone(), y, exclusions.to_vec());
        frame.minimum_width = grid.cell;
        let intervals = frame.carve(probe).to_vec();
        if frame.top > y {
            // 막힌 줄은 개체 뒤 첫 격자 줄로 내려간다.
            y = frame
                .top
                .div_euclid(grid.line)
                .saturating_add(i32::from(frame.top.rem_euclid(grid.line) > 0))
                * grid.line;
            continue;
        }
        let indent = if rows.is_empty() && from == 0 {
            first_cells
        } else {
            rest_cells
        };
        let mut pitch = grid.line;
        let mut finished = false;
        for (nth, interval) in intervals.iter().enumerate() {
            let narrowed = *interval != lane;
            let start = cells_for(f64::from(interval.start - left), f64::from(grid.cell)) as i32;
            let stop = (interval.end - left) / grid.cell;
            let width = if narrowed {
                (stop - start) * grid.cell
            } else {
                full
            };
            if width <= 0 {
                continue;
            }
            let empty = if nth == 0 { indent } else { 0 };
            // 들여쓰기만으로 차는 좁은 자리에는 글이 들지 않는다.
            let full_of_indent = narrowed && empty as i32 * grid.cell >= width;
            let end = if full_of_indent {
                at
            } else {
                line_end(&text.chars, &text.natural, at, width, grid.cell, empty)
            };
            let height = text
                .height(at..end, para, styles, dpi)
                .unwrap_or(mark_height);
            pitch = pitch.max(line_pitch(height, grid));
            rows.push(LineSeg {
                text_start: if rows.is_empty() {
                    from
                } else {
                    text.offset(at)
                },
                vertical_pos: y,
                line_height: height,
                text_height: height,
                baseline_distance: (f64::from(height) * 0.85).round() as i32,
                line_spacing: line_pitch(height, grid) - height,
                column_start: left + start * grid.cell,
                segment_width: width,
                tag: LineSeg::TAG_IMPLEMENTATION_PROPERTY
                    | if nth == 0 {
                        LineSeg::TAG_FIRST_SEGMENT
                    } else {
                        0
                    }
                    | if nth + 1 == intervals.len() {
                        LineSeg::TAG_LAST_SEGMENT
                    } else {
                        0
                    }
                    | if nth == 0 && indent > 0 {
                        LineSeg::TAG_INDENTATION
                    } else {
                        0
                    },
            });
            let broke = end > at && text.chars[end - 1] == '\n';
            // 강제 줄 나눔 뒤의 글은 같은 줄에서 개체 건너편 구간으로 이어진다.
            at = end;
            finished = !full_of_indent && at >= len && !broke;
            if finished {
                break;
            }
        }
        y += pitch;
        if finished {
            break;
        }
    }
    raise_lines(&mut rows, grid);
    (rows, y)
}

/// 편집으로 다시 짠 원고지 문단의 줄을 칸 수로 다시 나눈다. 줄 높이·기준선은 방금 짠 첫 줄을
/// 따르고 세로 위치는 줄 격자 한 칸씩 내려간다. `width_hu`는 문단 여백을 뺀 줄 폭이다.
pub(crate) fn rebreak_paragraph(
    para: &mut crate::model::paragraph::Paragraph,
    grid: CellGrid,
    width_hu: i32,
    styles: &crate::renderer::style_resolver::ResolvedStyleSet,
    dpi: f64,
) {
    use crate::model::paragraph::LineSeg;
    let _forbidden = crate::renderer::composer::ForbiddenScope::enter(styles);
    let Some(template) = para.line_segs.first().cloned() else {
        return;
    };
    let style = styles.para_styles.get(para.para_shape_id as usize);
    let cell_px = crate::renderer::hwpunit_to_px(grid.cell, dpi);
    let (first_cells, rest_cells) = indent_cells(style.map_or(0.0, |style| style.indent), cell_px);
    // 왼쪽 여백을 칸으로 올리며 줄어든 폭.
    let margin = style.map_or(0.0, |style| style.margin_left.max(0.0));
    let inset =
        crate::renderer::px_to_hwpunit(cells_for(margin, cell_px) as f64 * cell_px - margin, dpi);
    let text = GridText::new(para, grid, styles, dpi);
    let starts = line_starts(
        &text.chars,
        &text.natural,
        width_hu - inset,
        grid.cell,
        first_cells,
        rest_cells,
    );
    let follow_tag = para
        .line_segs
        .get(1)
        .map_or(template.tag & !LineSeg::TAG_INDENTATION, |line| line.tag);
    // 줄마다 가장 큰 글자 크기·개체 높이가 줄 높이다(글자도 개체도 없는 줄은 첫 줄 높이).
    let mut y = template.vertical_pos;
    let mut lines = Vec::with_capacity(starts.len());
    for (n, &start) in starts.iter().enumerate() {
        let end = starts.get(n + 1).copied().unwrap_or(text.chars.len());
        let height = text
            .height(start..end, para, styles, dpi)
            .unwrap_or(template.line_height);
        let pitch = line_pitch(height, grid);
        lines.push(LineSeg {
            text_start: if n == 0 {
                template.text_start
            } else {
                text.offset(start)
            },
            vertical_pos: y,
            line_height: height,
            text_height: height,
            baseline_distance: (f64::from(height) * 0.85).round() as i32,
            line_spacing: pitch - height,
            column_start: template.column_start + inset,
            segment_width: template.segment_width - inset,
            tag: if n == 0 { template.tag } else { follow_tag },
        });
        y = y.saturating_add(pitch);
    }
    para.line_segs = lines;
    // 줄 단위 공백 폭 기록은 옛 줄을 가리킨다. 칸 배치는 공백도 한 칸이라 쓰지 않는다.
    para.layout_space_metrics.clear();
}

/// 본문 밖 문단의 줄을 칸 수로 다시 나누고 줄 격자 높이로 올린다.
pub(crate) fn rebreak_area_paragraph(
    para: &mut crate::model::paragraph::Paragraph,
    grid: CellGrid,
    width_hu: i32,
    styles: &crate::renderer::style_resolver::ResolvedStyleSet,
    dpi: f64,
) {
    rebreak_paragraph(para, grid, width_hu, styles, dpi);
    raise_rows(para, grid);
}

/// 줄 상자를 줄 격자 높이로 키우고 기준선을 그 가운데로 내린다. 이미 올린 줄은 그대로다.
pub(crate) fn raise_rows(para: &mut crate::model::paragraph::Paragraph, grid: CellGrid) {
    raise_lines(&mut para.line_segs, grid);
}

/// 개체 옆에서 나뉜 같은 줄의 조각은 함께 두고, 개체가 줄 사이에 벌린 틈은 지킨다.
fn raise_lines(lines: &mut [crate::model::paragraph::LineSeg], grid: CellGrid) {
    let Some(mut y) = lines.first().map(|line| line.vertical_pos) else {
        return;
    };
    let mut previous: Option<(i32, i32)> = None;
    for line in lines {
        let pitch = line_pitch(line.line_height, grid);
        let top = line.vertical_pos;
        let row = match previous {
            Some((last, height)) if top == last => height.max(pitch),
            Some((last, height)) => {
                y = y.saturating_add(height.max(top.saturating_sub(last)));
                pitch
            }
            None => pitch,
        };
        previous = Some((top, row));
        line.baseline_distance = line
            .baseline_distance
            .saturating_add((pitch - line.line_height) / 2);
        line.line_height = pitch;
        line.text_height = pitch;
        line.line_spacing = 0;
        line.vertical_pos = y;
    }
}

/// 원고지 구역이면 방금 짠 본문 문단을 칸 수로 다시 나누고 구역 줄 간격을 격자에 맞춘다.
/// 본문 문단을 다시 짜는 모든 편집(글·글자/문단 모양·스타일·쪽 설정)이 거친다.
pub(crate) fn fit_body_paragraph(
    section: &mut crate::model::document::Section,
    para_shapes: &[crate::model::style::ParaShape],
    para_idx: usize,
    column_width_px: f64,
    styles: &crate::renderer::style_resolver::ResolvedStyleSet,
    dpi: f64,
) {
    let Some(grid) = section.section_def.cell_grid() else {
        return;
    };
    if let Some(para) = section.paragraphs.get_mut(para_idx) {
        if let (true, Some(style)) = (
            paragraph_takes_grid(para, para_shapes),
            styles.para_styles.get(para.para_shape_id as usize),
        ) {
            let width = crate::renderer::px_to_hwpunit(
                column_width_px - style.margin_left - style.margin_right,
                dpi,
            );
            rebreak_paragraph(para, grid, width, styles, dpi);
        }
    }
    fit_section_spacing(&mut section.paragraphs, para_shapes, grid);
}

/// 구역 원고지 문단의 저장 줄 간격을 줄 격자 높이에 맞춘다. 한/글은 글자 높이(줄 간격 0)로
/// 적고 세로 위치만 격자로 띄우는데, 문단 세로 위치를 다시 셈하는 곳은 줄 높이+줄 간격으로
/// 다음 문단을 놓으므로 간격에 격자 나머지를 담아 둔다. 바꾼 줄이 있으면 참이다.
pub(crate) fn fit_section_spacing(
    paragraphs: &mut [crate::model::paragraph::Paragraph],
    para_shapes: &[crate::model::style::ParaShape],
    grid: CellGrid,
) -> bool {
    let mut changed = false;
    for para in paragraphs.iter_mut() {
        if !paragraph_takes_grid(para, para_shapes) {
            continue;
        }
        for line in &mut para.line_segs {
            let spacing = line_pitch(line.line_height, grid) - line.line_height;
            if line.line_spacing != spacing {
                line.line_spacing = spacing;
                changed = true;
            }
        }
    }
    changed
}

/// 저장할 구역 사본의 원고지 줄 간격을 한/글처럼 0으로 되돌린다([`fit_section_spacing`]의 반대).
///
/// 한/글 12.30은 원고지 줄을 글자 높이·줄 간격 0으로 적고, 줄 높이+줄 간격을 줄 격자 한 칸의 가운데에
/// 놓는다. 격자 나머지를 줄 간격에 담은 채 저장하면 한/글이 글자를 칸 위로 그만큼의 절반 올려 그린다
/// (200자 B5에서 2048HU를 적으면 1024HU, 2026-12-23 인쇄 PDF). 바꿀 줄이 없으면 구역을 그대로 돌려준다.
pub(crate) fn stored_section<'a>(
    section: std::borrow::Cow<'a, crate::model::document::Section>,
    para_shapes: &[crate::model::style::ParaShape],
) -> std::borrow::Cow<'a, crate::model::document::Section> {
    let Some(grid) = section.section_def.cell_grid() else {
        return section;
    };
    if !section
        .paragraphs
        .iter()
        .any(|para| fitted_lines(para, para_shapes, grid).next().is_some())
    {
        return section;
    }
    let mut staged = section.into_owned();
    clear_fitted_spacing(&mut staged.paragraphs, para_shapes, grid);
    std::borrow::Cow::Owned(staged)
}

/// 원고지 본문 문단에서 줄 간격에 격자 나머지를 담은 줄을 0으로 되돌린다.
pub(crate) fn clear_fitted_spacing(
    paragraphs: &mut [crate::model::paragraph::Paragraph],
    para_shapes: &[crate::model::style::ParaShape],
    grid: CellGrid,
) {
    for para in paragraphs.iter_mut() {
        let fitted: Vec<usize> = fitted_lines(para, para_shapes, grid).collect();
        for index in fitted {
            para.line_segs[index].line_spacing = 0;
        }
    }
}

/// 줄 간격이 격자 나머지인 줄의 차례.
fn fitted_lines<'a>(
    para: &'a crate::model::paragraph::Paragraph,
    para_shapes: &[crate::model::style::ParaShape],
    grid: CellGrid,
) -> impl Iterator<Item = usize> + 'a {
    let takes_grid = paragraph_takes_grid(para, para_shapes);
    para.line_segs
        .iter()
        .enumerate()
        .filter(move |(_, line)| {
            takes_grid
                && line.line_spacing != 0
                && line.line_spacing == line_pitch(line.line_height, grid) - line.line_height
        })
        .map(|(index, _)| index)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// SVG에서 그 글자를 그린 text 요소의 (x, y)
    fn glyphs(svg: &str, ch: char) -> Vec<(f64, f64)> {
        let needle = format!(">{}</text>", ch);
        svg.match_indices(&needle)
            .filter_map(|(end, _)| {
                let tag = &svg[svg[..end].rfind("<text")?..end];
                let attr = |name: &str| -> Option<f64> {
                    let start = tag.find(&format!(" {}=\"", name))? + name.len() + 3;
                    tag[start..].split('"').next()?.parse().ok()
                };
                Some((attr("x")?, attr("y")?))
            })
            .collect()
    }

    const CELL: i32 = 2863;

    fn natural(text: &str) -> (Vec<char>, Vec<i32>) {
        // 함초롬바탕 19.2pt 전진폭(HWPUNIT): 한글 1864, 숫자 1056, 공백 576, '.' 616.
        let chars: Vec<char> = text.chars().collect();
        let widths = chars
            .iter()
            .map(|&ch| match ch {
                '0'..='9' => 1056,
                ' ' => 576,
                '.' | ',' | '!' | '"' | '(' | ')' => 616,
                'A' => 1356,
                'B' => 1160,
                'C' => 1316,
                'D' => 1380,
                'E' => 1204,
                'F' => 1184,
                'G' => 1312,
                'H' => 1408,
                'a' => 1092,
                'p' => 1148,
                'y' => 1044,
                'x' => 1040,
                '-' | '*' | '~' => 1056,
                '@' | '%' => 1592,
                '#' => 1172,
                '&' => 1392,
                '[' | ']' | '\'' => 616,
                c if c.is_ascii() => 1100,
                _ => 1864,
            })
            .collect();
        (chars, widths)
    }

    /// 스무 칸 줄로 나눈 결과. 첫 줄은 `first`칸을 들인다.
    fn rows(text: &str, first: usize) -> Vec<String> {
        let (chars, widths) = natural(text);
        let starts = line_starts(&chars, &widths, 20 * CELL, CELL, first, 0);
        starts
            .iter()
            .enumerate()
            .map(|(n, &s)| {
                let e = starts.get(n + 1).copied().unwrap_or(chars.len());
                chars[s..e].iter().collect()
            })
            .collect()
    }

    fn lines(text: &str) -> Vec<String> {
        rows(text, 1)
    }

    /// 한글 `n`자.
    fn hangul(n: usize) -> String {
        "가나다라마바사아자차카타파하거너더러머버"
            .chars()
            .take(n)
            .collect()
    }

    /// 한/글 12.30이 200자 B5 원고지를 인쇄한 줄(2026-12-23). 라틴 낱말은 칸이 찬 자리에서 끊되 남는
    /// 꼬리가 세 글자 이하면 줄 끝 너머에 매단다.
    #[test]
    fn latin_words_break_at_cell_fill_or_hang_a_short_tail_like_hancom() {
        // (첫 줄 들임, 한글 글자 수, 뒤 글, 첫 줄에 남는 뒤 글의 글자 수)
        for (first, n, tail, kept) in [
            (0, 18, "ABCDE나", 5),
            (0, 17, "IIIIIII 나", 3),
            (0, 15, "internationa 나", 13),
            (0, 16, "MMMMMMM 나", 8),
            (0, 19, "abcdef나", 2),
            (0, 20, "AB나", 2),
            (0, 20, "abc나", 3),
            (0, 19, "ABCDE나", 1),
            // 줄 끝을 넘은 뒤에 시작하는 낱말은 넘긴다. 줄 끝에서 시작하면 매단다.
            (0, 18, "ABC D나", 4),
            (0, 19, " AB나", 3),
            (0, 20, " AB나", 1),
            (0, 17, "AB CD EF나", 6),
            (0, 19, "A BC나", 2),
            (0, 14, " ABCDEFG 12", 9),
            // 문장부호는 매단 글자가 셋을 넘지 않을 때만 매달고 여는 괄호는 넘긴다.
            (0, 18, "ABCDE.나", 5),
            (0, 18, "AB(가)나", 2),
            (0, 18, "ABC!나", 4),
            (0, 17, "abcde, 나", 7),
            (0, 16, "3,000,000원", 9),
            // 첫 줄을 한 칸 들인 문단(본문 열아홉 칸)
            (1, 19, "AB나", 2),
            (1, 18, "ABCDE나", 1),
            (1, 16, " 1234567나", 8),
            (1, 16, " ABCDEF 나", 3),
            (1, 15, "abcdefghijk나", 11),
            (1, 15, "abcdefghijkl나", 8),
        ] {
            let text = format!("{}{tail}", hangul(n));
            let want: String = text.chars().take(n + kept).collect();
            assert_eq!(rows(&text, first)[0], want, "{first}칸 들임 {text}");
        }
        assert_eq!(
            rows(
                "가,나.다 a.b,c 3.14, 끝. Supercalifragilistic 한글과English섞기 100% (괄호) 「낫표」 —줄표— 끝!",
                0
            ),
            [
                "가,나.다 a.b,c 3.14, 끝. Super",
                "califragilistic 한글과English섞기 100% ",
                "(괄호) 「낫표」 —줄표— 끝!",
            ]
        );
    }

    #[test]
    fn breaks_like_hancom_200_cell_manuscript() {
        // 한/글 12.30 저장 줄: textpos 0·21·43 (구역·단 정의 16칸 제외).
        assert_eq!(
            lines("우리 집 강아지는 2024년 봄에 태어났다. 이름은 Happy이고, 아주 귀엽다! 하루에 산책을 세 번 한다."),
            [
                "우리 집 강아지는 2024년 봄에 태어",
                "났다. 이름은 Happy이고, 아주 귀엽",
                "다! 하루에 산책을 세 번 한다.",
            ]
        );
        // 대문자 낱말은 본래 폭으로 들어가는지 보고 칸에 놓여 줄 끝을 넘는다.
        assert_eq!(
            lines("\"안녕?\" 하고 인사했다. ABCDEFG 1234567890 끝, 그리고 마지막 줄입니다."),
            [
                "\"안녕?\" 하고 인사했다. ABCDEFG ",
                "1234567890 끝, 그리고 마지막 줄입니",
                "다.",
            ]
        );
    }

    #[test]
    fn mixed_latin_words_fit_by_natural_width() {
        // 한/글 12.30: `3,000`은 본래 폭으로 남은 두 칸에 들어 세 칸에 놓인다(한 칸 넘침).
        assert_eq!(
            lines("abc ABC Abc 12 a1 x-y (가) [나] '따' “큰” 1.5 3,000 @#%&*~ 2024.11.5."),
            [
                "abc ABC Abc 12 a1 x-y (",
                "가) [나] '따' “큰” 1.5 3,000 ",
                "@#%&*~ 2024.11.5.",
            ]
        );
    }

    #[test]
    fn trailing_line_break_opens_an_empty_line() {
        let (chars, widths) = natural("가나\n");
        assert_eq!(line_starts(&chars, &widths, 20 * CELL, CELL, 1, 0), [0, 3]);
    }

    #[test]
    fn line_start_forbidden_mark_hangs_and_space_does_not_start_a_line() {
        assert_eq!(
            lines("가나다라마바사아자차카타파하가나다라마."),
            ["가나다라마바사아자차카타파하가나다라마."]
        );
        assert_eq!(
            lines("가나다라마바사아자차카타파하가나다라마바 사과"),
            ["가나다라마바사아자차카타파하가나다라마", "바 사과"]
        );
    }

    #[test]
    fn pairs_half_width_runs_and_centres_glyphs() {
        let text: Vec<char> = "H2024. 다.".chars().collect();
        let adv: Vec<f64> = text
            .iter()
            .map(|&c| match c {
                'H' => 1408.0,
                '0'..='9' => 1056.0,
                '.' => 616.0,
                ' ' => 576.0,
                _ => 1864.0,
            })
            .collect();
        let p = place_line(&text, &adv, &vec![1056.0; text.len()], 1, 20, 2863.0, true);
        // H | 20 | 24 | . | 공백 | 다 | .
        assert_eq!(p.cell, [1, 2, 2, 3, 3, 4, 5, 6, 7]);
        assert_eq!(p.cells, 8);
        assert_eq!(p.offset[0], (2863.0 - 1408.0) / 2.0);
        assert_eq!(p.offset[1], (2863.0 - 2112.0) / 2.0);
        assert_eq!(p.offset[2], p.offset[1] + 1056.0);
        // 홀로 선 마침표는 숫자 둘 자리의 왼쪽
        assert_eq!(p.offset[5], (2863.0 - 2112.0) / 2.0);
        assert_eq!(p.offset[7], (2863.0 - 1864.0) / 2.0);
    }

    /// `text`의 칸 배치에서 마지막 `last`글자의 (칸, 칸 왼쪽에서의 거리). 칸 폭 2863이면 홀수, 2800이면 짝수다.
    fn placed_tail(first: usize, cell: i32, text: &str, last: usize) -> Vec<(usize, f64)> {
        let (chars, widths) = natural(text);
        let adv: Vec<f64> = widths.iter().map(|&w| f64::from(w)).collect();
        let p = place_line(
            &chars,
            &adv,
            &vec![1056.0; chars.len()],
            first,
            20,
            f64::from(cell),
            cell % 2 != 0,
        );
        let from = chars.len() - last;
        p.cell[from..]
            .iter()
            .copied()
            .zip(p.offset[from..].iter().copied())
            .collect()
    }

    /// 한/글 12.30 인쇄(2026-12-23): 줄이 들인 칸 뒤로 스무 칸까지 칸에 놓고, 그 너머는 다음 칸
    /// 왼쪽에서 본래 폭으로 잇는다.
    #[test]
    fn overflow_past_twenty_cells_flows_at_natural_width() {
        let centred = |advance: f64| (2863.0 - advance) / 2.0;
        let line = |n: usize, tail: &str| format!("{}{tail}", hangul(n));
        // 한 칸 들인 줄: A~D가 16~19칸, E가 20칸, F·G는 21칸 왼쪽부터 본래 폭.
        assert_eq!(
            placed_tail(1, 2863, &line(15, "ABCDEFG"), 4),
            [
                (19, centred(1380.0)),
                (20, centred(1204.0)),
                (21, 0.0),
                (21, 1184.0)
            ]
        );
        // 들이지 않은 줄: E가 19칸, F·G는 20칸 왼쪽부터.
        assert_eq!(
            placed_tail(0, 2863, &line(15, "ABCDEFG"), 3),
            [(19, centred(1204.0)), (20, 0.0), (20, 1184.0)]
        );
        // 두 칸 들인 줄: E 20칸, F 21칸, G는 22칸 왼쪽.
        assert_eq!(
            placed_tail(2, 2863, &line(14, "ABCDEFG"), 3),
            [(20, centred(1204.0)), (21, centred(1184.0)), (22, 0.0)]
        );
        // 넘친 글자는 짝이든 문장부호든 칸 왼쪽에서 본래 폭으로 잇는다.
        assert_eq!(
            placed_tail(0, 2863, &line(20, "bcd"), 3),
            [(20, 0.0), (20, 1100.0), (20, 2200.0)]
        );
        assert_eq!(placed_tail(0, 2863, &line(20, ","), 1), [(20, 0.0)]);
        assert_eq!(placed_tail(0, 2863, &line(20, "d"), 1), [(20, 0.0)]);
    }

    /// 한/글 12.30 인쇄(2026-12-23): 칸 폭이 홀수 HWPUNIT(200자 2863)이면 반각 짝 바로 뒤의 낱자 하나는
    /// 칸을 다 쓴 뒤에도 칸을 받고, 짝수(400자 2466, 칸 폭만 2800으로 바꾼 문서)면 받지 않는다.
    #[test]
    fn single_after_a_pair_takes_one_more_cell_only_on_odd_cells() {
        let centred = |cell: f64, advance: f64| (cell - advance) / 2.0;
        let line = |n: usize, tail: &str| format!("{}{tail}", hangul(n));
        // `bc|d`(한 칸 들인 줄), `10|0%`, `bc|D`, `bc|.`
        assert_eq!(
            placed_tail(1, 2863, &line(19, "bcd"), 1),
            [(21, centred(2863.0, 1100.0))]
        );
        assert_eq!(
            placed_tail(0, 2863, &line(19, "100%"), 2),
            [(20, centred(2863.0, 1056.0)), (21, 0.0)]
        );
        assert_eq!(
            placed_tail(0, 2863, &line(19, "bcD"), 1),
            [(20, centred(2863.0, 1380.0))]
        );
        assert_eq!(
            placed_tail(0, 2863, &line(19, "bc."), 1),
            [(20, centred(2863.0, 2112.0))]
        );
        // 짝 뒤에 전각 글자가 오면 다시 칸에 맞아 낱자는 넘친다.
        assert_eq!(
            placed_tail(0, 2863, &format!("bc{}d", hangul(19)), 1),
            [(20, 0.0)]
        );
        // 짝수 칸 폭
        assert_eq!(placed_tail(1, 2800, &line(19, "bcd"), 1), [(21, 0.0)]);
        assert_eq!(
            placed_tail(0, 2800, &line(19, "100%"), 2),
            [(20, 0.0), (20, 1056.0)]
        );
        assert_eq!(placed_tail(0, 2800, &line(19, "bcD"), 1), [(20, 0.0)]);
    }

    /// 원고지 정서법을 켠 빈 문서에 글을 넣으면 칸 수로 줄이 나뉘고, 글자는 칸 폭·줄 격자 간격으로
    /// 그려지며, HWP·HWPX 저장 뒤에도 정서법과 격자가 남는다.
    #[test]
    fn manuscript_section_lays_text_on_cells_and_survives_both_formats() {
        use crate::document_core::DocumentCore;

        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.set_section_def_native(
            0,
            r#"{"lineGrid":3968,"charGrid":2863,"wonggojiFormat":true}"#,
        )
        .unwrap();
        // A4 본문 폭 42520 HU = 14칸. 25자는 14 + 11자 두 줄이다.
        let text = "가나다라마바사아자차카타파하거너더러머버서어저처커터퍼허";
        // 앱 입력처럼 쪽 안 빠른 경로로 한 글자씩 넣는다. 원고지 구역은 칸 배치가 렌더 정규화본에만
        // 있어 이 경로도 쪽을 미루지 않아야 칸에 그린다.
        for (offset, ch) in text.chars().take(25).enumerate() {
            let result = core
                .replace_body_text_local_native(0, 0, offset, 0, &ch.to_string())
                .unwrap();
            assert!(
                result.contains("\"documentPaginationPending\":false"),
                "{result}"
            );
        }
        let lines = &core.document.sections[0].paragraphs[0].line_segs;
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[1].vertical_pos - lines[0].vertical_pos, 3968);

        // 숫자 둘이 한 칸에 들고, 칸으로 나눈 런이라 글리프를 칸 사이만큼 늘이지 않는다.
        core.replace_body_text_local_native(0, 0, 25, 0, "2024")
            .unwrap();
        let svg = core.render_page_svg_native(0).unwrap();
        for fit in svg.split("textLength=\"").skip(1) {
            let width: f64 = fit.split('"').next().unwrap().parse().unwrap();
            assert!(width < 10.0, "글리프 폭 {width}");
        }
        let cell = 2863.0 / 75.0;
        let (ga, na) = (glyphs(&svg, '가')[0], glyphs(&svg, '나')[0]);
        assert!(
            (na.0 - ga.0 - cell).abs() < 0.05,
            "칸 폭 간격: {ga:?} {na:?}"
        );
        // 둘째 줄 첫 글자(거)는 첫 줄 첫 글자와 같은 칸, 줄 격자 한 칸 아래
        let geo = glyphs(&svg, '거')[0];
        assert!((geo.0 - ga.0).abs() < 0.05 && (geo.1 - ga.1 - 3968.0 / 75.0).abs() < 0.05);

        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let reopened = DocumentCore::from_bytes(&bytes).unwrap();
            let sd = &reopened.document.sections[0].section_def;
            assert_eq!(
                sd.cell_grid(),
                Some(CellGrid {
                    line: 3968,
                    cell: 2863
                })
            );
            assert_eq!(
                reopened.document.sections[0].paragraphs[0].line_segs.len(),
                2
            );
        }
    }

    /// 분할로 만든 문단과 저장 줄 없이 연 문단(HWPX)도 칸 수로 나눈 줄 그대로 그린다.
    /// 글자 본래 폭의 프레임에서 다시 짜면 한 줄로 합쳐져 칸 밖으로 넘친다.
    #[test]
    fn split_and_unlined_paragraphs_draw_their_cell_lines() {
        use crate::document_core::DocumentCore;

        let mut blank = DocumentCore::new_empty();
        blank.create_blank_document_native().unwrap();
        blank
            .set_section_def_native(
                0,
                r#"{"lineGrid":3968,"charGrid":2863,"wonggojiFormat":true}"#,
            )
            .unwrap();
        // 원고지 서식처럼 저장 줄(linesegarray) 없는 HWPX로 연 문서에서 쓴다.
        blank.document.sections[0].paragraphs[0].line_segs.clear();
        let mut core = DocumentCore::from_bytes(&blank.export_hwpx_native().unwrap()).unwrap();
        // 14칸 줄: 한글 10자, 공백, Tauri 세 칸, 매단 공백 뒤 2026은 둘째 줄이다.
        core.insert_text_native(0, 0, 0, "가").unwrap();
        core.split_paragraph_native(0, 0, 1, None).unwrap();
        core.insert_text_native(0, 1, 0, "나다라마바사아자차카 Tauri 2026 ok.")
            .unwrap();
        let pitch = 3968.0 / 75.0;
        let check = |core: &DocumentCore| {
            let svg = core.render_page_svg_native(0).unwrap();
            let (ga, na, two) = (
                glyphs(&svg, '가')[0],
                glyphs(&svg, '나')[0],
                glyphs(&svg, '2')[0],
            );
            assert!(
                (na.1 - ga.1 - pitch).abs() < 0.05,
                "둘째 문단: {ga:?} {na:?}"
            );
            assert!(
                (two.1 - na.1 - pitch).abs() < 0.05 && (two.0 - na.0).abs() < 2863.0 / 75.0,
                "둘째 문단 둘째 줄: {na:?} {two:?}"
            );
        };
        check(&core);
        check(&DocumentCore::from_bytes(&core.export_hwp_native().unwrap()).unwrap());
        check(&DocumentCore::from_bytes(&core.export_hwpx_native().unwrap()).unwrap());
    }

    /// 글을 쓴 뒤 격자를 켜도, 서식을 바꾸거나 머리말을 넣어도 문단이 칸 수로 나뉘고 세로 위치가 겹치지 않는다.
    #[test]
    fn formatting_header_and_turning_the_grid_on_keep_cell_lines() {
        use crate::document_core::DocumentCore;

        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        let line = "가나다라마바사아자차카타파하거너더러머버서어저처커";
        core.insert_text_native(0, 0, 0, line).unwrap();
        core.split_paragraph_native(0, 0, 25, None).unwrap();
        core.insert_text_native(0, 1, 0, line).unwrap();
        core.split_paragraph_native(0, 1, 25, None).unwrap();
        core.insert_text_native(0, 2, 0, line).unwrap();
        // A4 본문 42520 HU = 14칸: 25자 문단은 두 줄
        core.set_section_def_native(
            0,
            r#"{"lineGrid":3968,"charGrid":2863,"wonggojiFormat":true}"#,
        )
        .unwrap();
        let check = |core: &DocumentCore, what: &str| {
            let paragraphs = &core.document.sections[0].paragraphs;
            let mut end = paragraphs[0].line_segs[0].vertical_pos;
            for (index, para) in paragraphs.iter().enumerate() {
                assert_eq!(para.line_segs.len(), 2, "{what}: 문단 {index} 줄 수");
                assert_eq!(
                    para.line_segs[0].vertical_pos, end,
                    "{what}: 문단 {index} 시작"
                );
                assert_eq!(
                    para.line_segs[1].text_start, para.char_offsets[14],
                    "{what}"
                );
                end = para.line_segs[1].vertical_pos + 3968;
            }
        };
        check(&core, "격자 켜기");
        core.apply_char_format_native(0, 1, 0, 5, r#"{"bold":true}"#)
            .unwrap();
        check(&core, "진하게");
        core.create_header_footer_native(0, true, 0).unwrap();
        assert!(paragraph_takes_grid(
            &core.document.sections[0].paragraphs[0],
            &core.document.doc_info.para_shapes,
        ));
        check(&core, "머리말");
    }

    #[test]
    fn indent_and_pitch_snap_to_the_grid() {
        let grid = CellGrid {
            line: 3968,
            cell: 2863,
        };
        assert_eq!(indent_cells(1920.0, 2863.0), (1, 0));
        assert_eq!(indent_cells(0.0, 2863.0), (0, 0));
        assert_eq!(indent_cells(-2863.0, 2863.0), (0, 1));
        assert_eq!(indent_cells(-3000.0, 2863.0), (0, 2));
        assert_eq!(line_pitch(1920, grid), 3968);
        assert_eq!(line_pitch(4000, grid), 7936);
    }
}
