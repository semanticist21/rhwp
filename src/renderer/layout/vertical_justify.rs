//! 세로쓰기 칸·글상자의 한 열에서 글자 사이를 벌리는 몫과 열 머리에서 비우는 길이.
//!
//! 한컴 12.30 인쇄본(8504HU 세로 글상자·세로 칸, 10pt)에서 잰 규칙이다.
//! - 양쪽 정렬: 문단 끝과 강제 줄 나눔 열은 그대로 두고, 나머지는 남는 길이를 낱말 사이 빈칸에 고르게
//!   나눈다. 빈칸이 없으면 글자 사이에 나눈다.
//! - 나눔 정렬: 문단 끝 열까지 빈칸에만 나눈다.
//! - 배분 정렬: 모든 열의 글자와 빈칸 사이에 나눈다.
//! - 글자처럼 놓인 개체는 길이만 차지하고 벌릴 자리는 더하지 않는다.
//! - 열 끝에 매달린 빈칸은 어느 정렬에서도 길이에 넣지 않는다.

use crate::model::style::Alignment;

/// `slots`는 열의 (글자, 전진, 그 전진에 든 자간), `objects`는 글자처럼 놓인 개체의 길이 합, `room`은 열 길이(px)다.
/// (열 머리에서 비울 길이, 글자마다 그 뒤에 더할 길이)를 준다.
pub(super) fn column_spacing(
    slots: impl Iterator<Item = (char, f64, f64)>,
    objects: f64,
    room: f64,
    alignment: Alignment,
    natural_end: bool,
) -> (f64, Vec<f64>) {
    let slots: Vec<_> = slots.collect();
    let mut gaps = vec![0.0; slots.len()];
    let first = slots.iter().position(|(ch, ..)| !ch.is_whitespace());
    let last = slots.iter().rposition(|(ch, ..)| !ch.is_whitespace());
    let end = last.map_or(slots.len(), |last| last + 1);
    let used: f64 = slots[..end].iter().map(|slot| slot.1).sum();
    let free = room - objects - used;
    let spare = free.max(0.0);
    match alignment {
        Alignment::Center => return (spare / 2.0, gaps),
        Alignment::Right => return (spare, gaps),
        Alignment::Left => return (0.0, gaps),
        Alignment::Justify if natural_end => return (0.0, gaps),
        Alignment::Justify | Alignment::Split | Alignment::Distribute => {}
    }
    if let (Some(first), Some(last)) = (first, last) {
        let between = first..last;
        let mut open: Vec<usize> = if alignment == Alignment::Distribute {
            Vec::new()
        } else {
            between
                .clone()
                .filter(|&at| slots[at].0.is_whitespace())
                .collect()
        };
        if open.is_empty() && alignment != Alignment::Split {
            open = between.collect();
        }
        // 벌린 열의 끝 글자 뒤에는 자간도 남기지 않는다.
        let extra = (free + slots[last].2.max(0.0)).max(0.0) / open.len().max(1) as f64;
        for at in open {
            gaps[at] = extra;
        }
    }
    (0.0, gaps)
}
