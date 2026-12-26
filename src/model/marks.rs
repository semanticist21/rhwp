//! 실행 중에만 두는 글자·문단 끝·개체의 표지.
//!
//! 표지는 프로세스를 통틀어 하나뿐인 번호다. 사본은 표지를 지키므로 스냅샷·삭제 조각과 지금 문서의 표지를 견주면
//! 글을 비교하지 않고 같은 자리를 찾는다. 문서에 한 벌 더 넣는 사본은 표지를 지워 새로 받는다
//! ([`clear_position_marks`]). 파일·직렬화에 싣지 않고, `Debug` 문자열을 문서 동일성으로 쓰는 검사에도 드러내지 않는다.
use std::ops::Range;
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};

use super::control::Control;
use super::identity::walk::{walk, Node};
use super::paragraph::Paragraph;

static NEXT: AtomicU64 = AtomicU64::new(1);

fn take(count: usize) -> u64 {
    NEXT.fetch_add(count as u64, Ordering::Relaxed)
}

/// 이어진 번호를 가진 글자들.
#[derive(Clone, Copy)]
pub(crate) struct MarkRun {
    pub first: u64,
    pub len: usize,
}

impl MarkRun {
    pub(crate) fn range(self) -> Range<u64> {
        self.first..self.first + self.len as u64
    }
}

#[derive(Clone)]
struct Marks {
    end: u64,
    runs: Vec<MarkRun>,
}

impl Marks {
    fn len(&self) -> usize {
        self.runs.iter().map(|run| run.len).sum()
    }

    fn push(&mut self, run: MarkRun) {
        match self.runs.last_mut() {
            _ if run.len == 0 => {}
            Some(last) if last.range().end == run.first => last.len += run.len,
            _ => self.runs.push(run),
        }
    }

    /// `at` 글자부터의 표지를 떼어 낸다.
    fn cut(&mut self, at: usize) -> Vec<MarkRun> {
        let mut seen = 0;
        let split = self.runs.iter().position(|run| {
            let here = seen + run.len > at;
            if !here {
                seen += run.len;
            }
            here
        });
        let Some(index) = split else {
            return Vec::new();
        };
        let mut tail = self.runs.split_off(index);
        let kept = at - seen;
        if kept > 0 {
            self.runs.push(MarkRun {
                len: kept,
                ..tail[0]
            });
            tail[0].first += kept as u64;
            tail[0].len -= kept;
        }
        tail
    }
}

/// 문단의 글자와 문단 끝 표지. 아직 받지 않았으면 비어 있고, 자리를 잡거나 스냅샷을 뜰 때 받는다.
#[derive(Clone, Default)]
pub struct ParagraphMarks(Option<Arc<Marks>>);

impl std::fmt::Debug for ParagraphMarks {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ParagraphMarks(..)")
    }
}

impl ParagraphMarks {
    pub(crate) fn end(&self) -> Option<u64> {
        self.0.as_ref().map(|marks| marks.end)
    }

    pub(crate) fn runs(&self) -> &[MarkRun] {
        self.0.as_ref().map_or(&[], |marks| &marks.runs)
    }

    /// 표지를 받았는데 글자 수와 맞지 않는지. 글을 직접 바꾸고 표지를 고치지 않은 곳이 있으면 어긋난다.
    pub(crate) fn mismatched(&self, chars: usize) -> bool {
        self.0.as_ref().is_some_and(|marks| marks.len() != chars)
    }

    /// 표지가 없으면 받는다. 글자 수와 어긋난 글자 표지는 어느 글자인지 모르므로 버리고 문단 끝만 남긴다.
    fn assign(&mut self, chars: usize) {
        if self.0.is_some() && !self.mismatched(chars) {
            return;
        }
        let first = take(chars + 1);
        let end = self.end().unwrap_or(first + chars as u64);
        let mut marks = Marks {
            end,
            runs: Vec::new(),
        };
        marks.push(MarkRun { first, len: chars });
        self.0 = Some(Arc::new(marks));
    }

    pub(crate) fn insert(&mut self, at: usize, count: usize) {
        self.replace(at, 0, 0, count);
    }

    pub(crate) fn delete(&mut self, at: usize, count: usize) {
        self.replace(at, 0, count, 0);
    }

    /// `at` 뒤 `kept` 글자는 두고 그다음 `removed` 글자를 새 글자 `added`개로 바꾼다.
    fn replace(&mut self, at: usize, kept: usize, removed: usize, added: usize) {
        let Some(marks) = self.0.as_mut().filter(|_| removed + added > 0) else {
            return;
        };
        let marks = Arc::make_mut(marks);
        let mut middle = Marks {
            end: 0,
            runs: marks.cut(at + kept),
        };
        let tail = middle.cut(removed);
        marks.push(MarkRun {
            first: take(added),
            len: added,
        });
        for run in tail {
            marks.push(run);
        }
    }

    /// `before`는 글을 바꾸기 전 표지다. `at`의 `old`를 `new`로 바꾼 결과를 새긴다. 처음과 끝에 그대로 남은 글자는
    /// 고치지 않은 글자로 보고 표지를 지킨다. 화면에 한 글자로 보이는 묶음은 가르지 않고, 처음과 끝은 겹치지 않는다.
    pub(crate) fn set_replaced(&mut self, before: Self, at: usize, old: &str, new: &str) {
        use unicode_segmentation::UnicodeSegmentation;
        let count = |text: &str| text.chars().count();
        let head: usize = old
            .graphemes(true)
            .zip(new.graphemes(true))
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len())
            .sum();
        let (old_rest, new_rest) = (&old[head..], &new[head..]);
        let tail: usize = old_rest
            .graphemes(true)
            .rev()
            .zip(new_rest.graphemes(true).rev())
            .take_while(|(a, b)| a == b)
            .map(|(a, _)| a.len())
            .sum();
        *self = before;
        self.replace(
            at,
            count(&old[..head]),
            count(&old_rest[..old_rest.len() - tail]),
            count(&new_rest[..new_rest.len() - tail]),
        );
    }

    /// 문단을 나눈다. 원래 문단 끝은 뒤 문단이 가진다.
    pub(crate) fn split(&mut self, at: usize) -> Self {
        let Some(marks) = self.0.as_mut() else {
            return Self::default();
        };
        let marks = Arc::make_mut(marks);
        let runs = marks.cut(at);
        let end = std::mem::replace(&mut marks.end, take(1));
        Self(Some(Arc::new(Marks { end, runs })))
    }

    /// 뒤 문단을 잇는다. 두 문단 사이의 끝은 사라지고 뒤 문단의 끝이 남는다. 뒤 문단이 아직 표지를 받지 않았으면
    /// 그 끝을 짚은 자리도 없으므로 앞 문단의 끝을 지킨다.
    pub(crate) fn join(&mut self, chars: usize, other: &Self, other_chars: usize) {
        if self.0.is_none() && other.0.is_none() {
            return;
        }
        let fresh = other.0.is_none();
        self.assign(chars);
        let mut other = other.clone();
        other.assign(other_chars);
        if let (Some(marks), Some(other)) = (self.0.as_mut(), other.0) {
            let marks = Arc::make_mut(marks);
            if !fresh {
                marks.end = other.end;
            }
            for &run in &other.runs {
                marks.push(run);
            }
        }
    }

    /// 빈 문단을 통째로 갈아 끼울 때 그 문단의 끝을 새 문단이 잇는다.
    pub(crate) fn take_end(&mut self, chars: usize, replaced: &Self) {
        if let Some(end) = replaced.end() {
            self.assign(chars);
            if let Some(marks) = self.0.as_mut() {
                Arc::make_mut(marks).end = end;
            }
        }
    }
}

/// 개체 하나의 표지.
#[derive(Clone, Copy, Default)]
pub struct ObjectMark(u64);
crate::storage::clone_copy!(ObjectMark);

impl std::fmt::Debug for ObjectMark {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ObjectMark(..)")
    }
}

impl ObjectMark {
    pub(crate) fn get(self) -> Option<u64> {
        (self.0 != 0).then_some(self.0)
    }

    /// 표지가 없으면 받는다.
    fn assign(&mut self) {
        if self.0 == 0 {
            self.0 = take(1);
        }
    }
}

/// 표지를 가질 수 있는 컨트롤의 표지. 글자처럼 한 칸을 차지하는 컨트롤은 모두 갖는다.
pub(crate) fn object_mark(control: &Control) -> Option<ObjectMark> {
    Some(match control {
        Control::Table(table) => table.common.mark,
        Control::Shape(shape) => shape.common().mark,
        Control::Picture(picture) => picture.common.mark,
        Control::Equation(equation) => equation.common.mark,
        Control::Form(form) => form.common.mark,
        Control::Footnote(note) => note.mark,
        Control::Endnote(note) => note.mark,
        Control::Ruby(ruby) => ruby.mark,
        Control::CharOverlap(overlap) => overlap.mark,
        _ => return None,
    })
}

fn object_mark_mut(control: &mut Control) -> Option<&mut ObjectMark> {
    Some(match control {
        Control::Table(table) => &mut table.common.mark,
        Control::Shape(shape) => &mut shape.common_mut().mark,
        Control::Picture(picture) => &mut picture.common.mark,
        Control::Equation(equation) => &mut equation.common.mark,
        Control::Form(form) => &mut form.common.mark,
        Control::Footnote(note) => &mut note.mark,
        Control::Endnote(note) => &mut note.mark,
        Control::Ruby(ruby) => &mut ruby.mark,
        Control::CharOverlap(overlap) => &mut overlap.mark,
        _ => return None,
    })
}

fn each(paragraphs: &mut [Paragraph], mut visit: impl FnMut(&mut Node<'_>)) {
    let walked = walk(paragraphs, |node| {
        visit(node);
        Ok(())
    });
    debug_assert!(walked.is_ok());
}

/// 아직 표지가 없는 글자·문단·개체에 새 표지를 준다. 글자 수와 어긋나 글자 표지를 버린 문단 수를 돌려준다.
pub(crate) fn assign_position_marks(paragraphs: &mut [Paragraph]) -> usize {
    let mut mismatched = 0;
    each(paragraphs, |node| match node {
        Node::Paragraph(para) => {
            let chars = para.text.chars().count();
            mismatched += usize::from(para.marks.mismatched(chars));
            para.marks.assign(chars);
        }
        Node::Control(control) => {
            if let Some(mark) = object_mark_mut(control) {
                mark.assign();
            }
        }
        _ => {}
    });
    mismatched
}

/// 문단에 놓인 표마다 표지를 준다. 높이를 잴 때마다 부르므로 글자와 칸 속은 보지 않는다.
pub(crate) fn mark_tables(paragraphs: &mut [Paragraph]) {
    for control in paragraphs.iter_mut().flat_map(|para| &mut para.controls) {
        if let Control::Table(table) = control {
            table.common.mark.assign();
        }
    }
}

/// 문서에 한 벌 더 넣을 사본의 표지를 지운다. 원본과 같은 표지가 둘이면 어느 쪽도 짚을 수 없다.
pub(crate) fn clear_position_marks(paragraphs: &mut [Paragraph]) {
    each(paragraphs, |node| match node {
        Node::Paragraph(para) => para.marks = ParagraphMarks::default(),
        Node::Control(control) => {
            if let Some(mark) = object_mark_mut(control) {
                *mark = ObjectMark::default();
            }
        }
        _ => {}
    });
}
