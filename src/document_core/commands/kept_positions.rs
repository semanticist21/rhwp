//! 맡긴 자리를 편집 뒤 문서에서 다시 찾는다.
//!
//! 편집 앞에 자리를 맡기면([`DocumentCore::capture_positions_native`]) 그때 문서의 표지를 적어 두고, 편집 뒤에
//! ([`DocumentCore::resolve_positions_native`]) 지금 문서의 표지와 견준다. 넣기·지우기·되돌리기·다시 실행을 가리지 않는다.
//! 글은 비교하지 않으므로 같은 글이 되풀이돼도 다른 곳을 가리키지 않고, 가릴 수 없으면 `lost`로 알린다.
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;

use serde::Deserialize;
use serde_json::{json, Value};

use super::control_codes::child_lists;
use crate::document_core::helpers::logical_to_text_slot;
use crate::document_core::{DocumentCore, MASTER_PAGE_ROOT_PARA};
use crate::error::HwpError;
use crate::model::control::Control;
use crate::model::document::Document;
use crate::model::marks::{assign_position_marks, object_mark, MarkRun};
use crate::model::paragraph::Paragraph;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Step {
    control_index: usize,
    cell_index: usize,
    cell_para_index: usize,
}

/// 엔진 셀 경로로 짚은 자리. `control`이 있으면 그 문단의 개체이고, 아니면 논리 글자 자리 `offset`이다.
#[derive(Deserialize)]
struct Address {
    section: usize,
    para: usize,
    #[serde(default)]
    path: Vec<Step>,
    #[serde(default)]
    offset: usize,
    control: Option<usize>,
    /// 고른 범위의 시작처럼 뒤 글자에 붙는 자리. 바로 그 자리에 넣은 글은 앞에 온다.
    #[serde(default)]
    next: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum Parent {
    Body(usize),
    Master {
        section: usize,
        slot: usize,
    },
    Control {
        para: usize,
        control: usize,
        cell: usize,
    },
}

/// 문단 목록 하나. 문단 번호는 문서 전체에서 `first`부터 이어 센다.
struct List {
    parent: Parent,
    first: usize,
    len: usize,
}

struct Run {
    marks: MarkRun,
    para: usize,
    offset: usize,
}

/// 문서의 표지가 어디 있는지.
struct MarkIndex {
    lists: Vec<List>,
    ends: Vec<Option<u64>>,
    /// 문단 차례. `run_starts[p]..run_starts[p + 1]`이 문단 `p`의 것이다.
    runs: Vec<Run>,
    run_starts: Vec<usize>,
    runs_by_mark: Vec<usize>,
    ends_by_mark: Vec<(u64, usize)>,
    /// (표지, 문단, 컨트롤 번호)
    objects: Vec<(u64, usize, usize)>,
    /// 문서에 두 번 있는 글자 표지. 표지를 지우지 않고 복사한 곳이 있을 때만 생긴다.
    repeated: Vec<std::ops::Range<u64>>,
}

enum Found<T> {
    At(T),
    Twice,
    Gone,
}

impl MarkIndex {
    fn new(document: &Document) -> (Self, Vec<&Paragraph>) {
        let mut index = Self {
            lists: Vec::new(),
            ends: Vec::new(),
            runs: Vec::new(),
            run_starts: Vec::new(),
            runs_by_mark: Vec::new(),
            ends_by_mark: Vec::new(),
            objects: Vec::new(),
            repeated: Vec::new(),
        };
        let mut paragraphs: Vec<&Paragraph> = Vec::new();
        let mut pending = std::collections::VecDeque::new();
        for (section, content) in document.sections.iter().enumerate() {
            pending.push_back((Parent::Body(section), content.paragraphs.as_slice()));
            for (slot, master) in content.section_def.master_pages.iter().enumerate() {
                pending.push_back((
                    Parent::Master { section, slot },
                    master.paragraphs.as_slice(),
                ));
            }
        }
        while let Some((parent, list)) = pending.pop_front() {
            index.lists.push(List {
                parent,
                first: paragraphs.len(),
                len: list.len(),
            });
            for paragraph in list {
                let para = paragraphs.len();
                paragraphs.push(paragraph);
                index.run_starts.push(index.runs.len());
                index.ends.push(paragraph.marks.end());
                if let Some(end) = paragraph.marks.end() {
                    index.ends_by_mark.push((end, para));
                }
                if !paragraph.marks.mismatched(paragraph.text.chars().count()) {
                    let mut offset = 0;
                    for &marks in paragraph.marks.runs() {
                        index.runs.push(Run {
                            marks,
                            para,
                            offset,
                        });
                        offset += marks.len;
                    }
                }
                for (control, item) in paragraph.controls.iter().enumerate() {
                    if let Some(mark) = object_mark(item).and_then(|mark| mark.get()) {
                        index.objects.push((mark, para, control));
                    }
                    for (cell, _, _, child) in child_lists(item, false) {
                        let parent = Parent::Control {
                            para,
                            control,
                            cell,
                        };
                        pending.push_back((parent, child));
                    }
                }
            }
        }
        index.run_starts.push(index.runs.len());
        index.runs_by_mark = (0..index.runs.len()).collect();
        let runs = &index.runs;
        index
            .runs_by_mark
            .sort_unstable_by_key(|&run| runs[run].marks.first);
        index.ends_by_mark.sort_unstable();
        index.objects.sort_unstable();
        let mut end = 0;
        for &run in &index.runs_by_mark {
            let marks = index.runs[run].marks.range();
            if marks.start < end {
                index.repeated.push(marks.start..marks.end.min(end));
            }
            end = end.max(marks.end);
        }
        (index, paragraphs)
    }

    fn list_of(&self, para: usize) -> &List {
        &self.lists[self.lists.partition_point(|list| list.first <= para) - 1]
    }

    /// 표지를 가진 글자의 문단과 글자 자리.
    fn character(&self, mark: u64) -> Found<(usize, usize)> {
        if self.repeated.iter().any(|range| range.contains(&mark)) {
            return Found::Twice;
        }
        let after = self
            .runs_by_mark
            .partition_point(|&run| self.runs[run].marks.first <= mark);
        match after
            .checked_sub(1)
            .map(|i| &self.runs[self.runs_by_mark[i]])
        {
            Some(run) if run.marks.range().contains(&mark) => {
                Found::At((run.para, run.offset + (mark - run.marks.first) as usize))
            }
            _ => Found::Gone,
        }
    }

    fn runs_of(&self, para: usize) -> &[Run] {
        &self.runs[self.run_starts[para]..self.run_starts[para + 1]]
    }

    /// `marks` 가운데 문서에 남은 가장 앞 번호.
    fn first_of(&self, marks: std::ops::Range<u64>) -> Option<u64> {
        let after = self
            .runs_by_mark
            .partition_point(|&run| self.runs[run].marks.range().end <= marks.start);
        let run = self.runs[*self.runs_by_mark.get(after)?].marks;
        (run.first < marks.end).then_some(run.first.max(marks.start))
    }

    /// `marks` 가운데 문서에 남은 가장 뒤 번호.
    fn last_of(&self, marks: std::ops::Range<u64>) -> Option<u64> {
        let after = self
            .runs_by_mark
            .partition_point(|&run| self.runs[run].marks.first < marks.end);
        let run = self.runs[self.runs_by_mark[after.checked_sub(1)?]].marks;
        let last = run.range().end.min(marks.end) - 1;
        (last >= marks.start).then_some(last)
    }

    fn object(&self, mark: u64) -> Found<(usize, usize)> {
        let from = self.objects.partition_point(|item| item.0 < mark);
        match self.objects[from..]
            .iter()
            .take_while(|item| item.0 == mark)
            .collect::<Vec<_>>()[..]
        {
            [] => Found::Gone,
            [&(_, para, control)] => Found::At((para, control)),
            _ => Found::Twice,
        }
    }

    fn paragraph_end(&self, mark: Option<u64>) -> Found<usize> {
        let Some(mark) = mark else {
            return Found::Gone;
        };
        let from = self.ends_by_mark.partition_point(|item| item.0 < mark);
        match self
            .ends_by_mark
            .get(from..(from + 2).min(self.ends_by_mark.len()))
        {
            Some([(a, _), (b, _)]) if *a == mark && *b == mark => Found::Twice,
            Some([(a, para), ..]) if *a == mark => Found::At(*para),
            _ => Found::Gone,
        }
    }

    /// 문서에 두 번 있는 표지 묶음 수. 복사본의 표지를 지우지 않은 곳이 있으면 0이 아니다.
    /// 글자 묶음, 문단 끝, 개체의 차례다.
    fn repeats(&self) -> [usize; 3] {
        let ends = self.ends_by_mark.windows(2).filter(|p| p[0].0 == p[1].0);
        let objects = self.objects.windows(2).filter(|p| p[0].0 == p[1].0);
        [self.repeated.len(), ends.count(), objects.count()]
    }

    fn contains(&self, mark: u64) -> bool {
        !matches!(self.character(mark), Found::Gone) || !matches!(self.object(mark), Found::Gone)
    }

    /// 자리 주소의 문단 번호.
    fn find(&self, address: &Address) -> Option<usize> {
        let mut steps = address.path.iter();
        let (mut parent, mut index) = if address.para == MASTER_PAGE_ROOT_PARA {
            let root = steps.next().filter(|step| step.cell_index == 0)?;
            let slot = root.control_index;
            (
                Parent::Master {
                    section: address.section,
                    slot,
                },
                root.cell_para_index,
            )
        } else {
            (Parent::Body(address.section), address.para)
        };
        loop {
            let list = self.lists.iter().find(|list| list.parent == parent)?;
            if index >= list.len {
                return None;
            }
            let para = list.first + index;
            let Some(step) = steps.next() else {
                return Some(para);
            };
            parent = Parent::Control {
                para,
                control: step.control_index,
                cell: step.cell_index,
            };
            index = step.cell_para_index;
        }
    }

    /// [`Self::find`]의 역. 문단 번호를 엔진 셀 경로로 적는다.
    fn address(&self, mut para: usize) -> (usize, usize, Vec<Value>) {
        let step = |control: usize, cell: usize, para: usize| json!({"controlIndex": control, "cellIndex": cell, "cellParaIndex": para});
        let mut path = Vec::new();
        loop {
            let list = self.list_of(para);
            let index = para - list.first;
            let (section, root) = match list.parent {
                Parent::Control {
                    para: host,
                    control,
                    cell,
                } => {
                    path.push(step(control, cell, index));
                    para = host;
                    continue;
                }
                Parent::Body(section) => (section, index),
                Parent::Master { section, slot } => {
                    path.push(step(slot, 0, index));
                    (section, MASTER_PAGE_ROOT_PARA)
                }
            };
            path.reverse();
            return (section, root, path);
        }
    }
}

/// 문단의 논리 자리마다 그 자리 뒤에 놓인 글자나 개체의 표지. 표지가 없으면 0이다.
fn logical_marks(paragraph: &Paragraph) -> Vec<u64> {
    let chars = paragraph.text.chars().count();
    let mut marks: Vec<u64> = if paragraph.marks.mismatched(chars) {
        vec![0; chars]
    } else {
        let runs = paragraph.marks.runs().iter();
        runs.flat_map(|run| run.range()).collect()
    };
    marks.resize(chars, 0);
    let positions = paragraph.control_text_positions();
    let mut inline: Vec<(usize, u64)> = paragraph
        .controls
        .iter()
        .enumerate()
        .filter(|(_, control)| control.is_logical_inline())
        .filter_map(|(index, control)| {
            let mark = object_mark(control).and_then(|mark| mark.get());
            Some((
                (*positions.get(index)?).min(chars),
                mark.unwrap_or_default(),
            ))
        })
        .collect();
    inline.sort_by_key(|&(position, _)| position);
    for (before, (position, mark)) in inline.into_iter().enumerate() {
        marks.insert(position + before, mark);
    }
    marks
}

/// 맡긴 자리가 든 문단 하나. 바깥 문단이면 `gap`은 안쪽 문단을 품은 개체 자리다.
struct Level {
    para: usize,
    marks: Vec<u64>,
    gap: usize,
    /// 표 칸의 문단이면 (표의 표지, 행, 열)
    cell: Option<(u64, u16, u16)>,
}

struct Captured {
    section: usize,
    /// 자리 문단부터 바깥 문단 차례. 비었으면 맡길 때 이미 그 주소에 문단이 없었다.
    levels: Vec<Level>,
    /// 개체를 맡겼으면 그 표지. 표지를 갖지 않는 갈래면 안쪽이 `None`이다.
    object: Option<Option<u64>>,
    /// 뒤 글자에 붙는다([`Address::next`]).
    next: bool,
}

/// 맡긴 자리 한 묶음.
pub(crate) struct PositionCapture {
    id: u32,
    source: MarkIndex,
    positions: Vec<Option<Captured>>,
}

#[derive(Clone, Copy, PartialEq)]
enum State {
    Kept,
    Removed,
    Lost,
}

/// 지금 문서에서 찾은 자리.
struct Place {
    para: usize,
    gap: usize,
    control: Option<usize>,
    state: State,
}

struct Resolver<'a> {
    source: &'a MarkIndex,
    target: MarkIndex,
    paragraphs: Vec<&'a Paragraph>,
    marks: RefCell<HashMap<usize, Rc<Vec<u64>>>>,
}

impl Resolver<'_> {
    fn marks(&self, para: usize) -> Rc<Vec<u64>> {
        Rc::clone(
            self.marks
                .borrow_mut()
                .entry(para)
                .or_insert_with(|| Rc::new(logical_marks(self.paragraphs[para]))),
        )
    }

    /// 글자나 개체 앞의 논리 자리. 글자 흐름을 떠난 개체는 그것이 걸린 자리다.
    fn before(&self, mark: u64) -> Found<(usize, usize)> {
        let (para, control) = match self.target.character(mark) {
            Found::At((para, _)) => (para, None),
            Found::Twice => return Found::Twice,
            Found::Gone => match self.target.object(mark) {
                Found::At((para, control)) => (para, Some(control)),
                Found::Twice => return Found::Twice,
                Found::Gone => return Found::Gone,
            },
        };
        if let Some(gap) = self.marks(para).iter().position(|&each| each == mark) {
            return Found::At((para, gap));
        }
        let gap = control.and_then(|control| {
            let positions = self.paragraphs[para].logical_control_positions();
            positions.get(control).copied()
        });
        gap.map_or(Found::Gone, |gap| Found::At((para, gap)))
    }

    fn end(&self, source: usize) -> Found<(usize, usize)> {
        match self.target.paragraph_end(self.source.ends[source]) {
            Found::At(para) => Found::At((para, self.marks(para).len())),
            Found::Twice => Found::Twice,
            Found::Gone => Found::Gone,
        }
    }

    /// 문단 처음에 맡긴 자리가 갈 곳. 앞에 온 것이 모두 맡길 때 없던 것이면 그 앞(문단 처음)이고, 앞 문단과
    /// 합쳐졌으면 이음매다.
    fn start(&self, (para, gap): (usize, usize)) -> (usize, usize) {
        let marks = self.marks(para);
        let merged = marks[..gap]
            .iter()
            .any(|&mark| mark != 0 && self.source.contains(mark));
        (para, if merged { gap } else { 0 })
    }

    /// 칸만 지우고 표가 남았으면 그 행·열에 온 이웃 칸의 처음.
    fn neighbour(&self, (table, row, col): (u64, u16, u16)) -> Option<(usize, usize)> {
        let Found::At((para, control)) = self.target.object(table) else {
            return None;
        };
        let Control::Table(table) = &self.paragraphs[para].controls[control] else {
            return None;
        };
        let row = row.min(table.row_count.checked_sub(1)?);
        let col = col.min(table.col_count.checked_sub(1)?);
        let cell = table.cells.iter().position(|cell| {
            (cell.row..cell.row.saturating_add(cell.row_span.max(1))).contains(&row)
                && (cell.col..cell.col.saturating_add(cell.col_span.max(1))).contains(&col)
        })?;
        let parent = Parent::Control {
            para,
            control,
            cell,
        };
        let list = self
            .target
            .lists
            .iter()
            .find(|list| list.parent == parent)?;
        (list.len > 0).then_some((list.first, 0))
    }

    fn place(&self, levels: &[Level], removed: bool, sticks_next: bool) -> Option<Place> {
        let twice = Cell::new(false);
        let take = |found: Found<(usize, usize)>| match found {
            Found::At(at) => Some(at),
            Found::Twice => {
                twice.set(true);
                None
            }
            Found::Gone => None,
        };
        let before = |&mark: &u64| take(self.before(mark));
        let after = |mark: &u64| {
            before(mark).map(|(para, gap)| {
                // 글자처럼 취급을 끈 개체는 이제 칸을 차지하지 않는다.
                let inline = self.marks(para).get(gap) == Some(mark);
                (para, gap + usize::from(inline))
            })
        };
        let mut removed = removed;
        for (depth, level) in levels.iter().enumerate() {
            let sticks_next = sticks_next && depth == 0;
            let (left, right) = level.marks.split_at(level.gap.min(level.marks.len()));
            let next = || {
                let found = right.iter().find_map(before);
                found.or_else(|| take(self.end(level.para)))
            };
            let held = match right.first() {
                _ if !sticks_next => None,
                Some(first) => before(first),
                None => take(self.end(level.para)),
            };
            // 왼쪽 글자 뒤에 붙어 있다. 그 자리에 넣은 글은 뒤에 온다. 왼쪽을 지웠으면 오른쪽 글자 앞이다.
            // 뒤 글자에 붙는 자리는 그 글자를 먼저 찾고, 그것만 바꿨으면 바꾼 글 앞인 왼쪽 글자 뒤다.
            let beside = held.or_else(|| match left.last() {
                None => {
                    let place = next().map(|at| self.start(at));
                    // 첫 글자를 지웠어도 문단이 그 자리에서 시작하면 그대로다. 앞 문단과 합쳐졌으면 지운 자리다.
                    let first = right.first().is_none_or(|first| before(first).is_some());
                    removed |= !first && place.is_some_and(|(_, gap)| gap > 0);
                    place
                }
                Some(last) => after(last).or_else(|| match right.first() {
                    Some(first) => before(first),
                    None => take(self.end(level.para)),
                }),
            });
            let place = beside.or_else(|| {
                removed = true;
                // 뒤 글자에 붙는 자리는 앞뒤를 함께 바꾼 글을 지나 뒤에 남은 글자로 간다.
                (sticks_next.then(next).flatten())
                    .or_else(|| left.iter().rev().find_map(after))
                    .or_else(|| next().map(|at| self.start(at)))
                    // 문단이 통째로 사라졌다. 지운 자리는 같은 목록에 남은 다음 문단 처음이나 앞 문단에 남은 글 끝이다.
                    .or_else(|| {
                        let list = self.source.list_of(level.para);
                        (level.para + 1..list.first + list.len)
                            .find_map(|next| {
                                let first = self.source.runs_of(next).iter().find_map(|run| {
                                    self.target
                                        .first_of(run.marks.range())
                                        .as_ref()
                                        .and_then(before)
                                });
                                first.or_else(|| take(self.end(next)))
                            })
                            .map(|at| self.start(at))
                            .or_else(|| {
                                let mut previous = (list.first..level.para).rev();
                                // 앞 문단도 끝이 지워졌으면 그 문단에 남은 마지막 글자 뒤다.
                                previous.find_map(|previous| {
                                    take(self.end(previous)).or_else(|| {
                                        self.source.runs_of(previous).iter().rev().find_map(|run| {
                                            self.target
                                                .last_of(run.marks.range())
                                                .as_ref()
                                                .and_then(after)
                                        })
                                    })
                                })
                            })
                    })
                    .or_else(|| level.cell.and_then(|cell| self.neighbour(cell)))
            });
            if let Some((para, gap)) = place {
                return Some(Place {
                    para,
                    gap,
                    control: None,
                    state: match (twice.get(), removed) {
                        (true, _) => State::Lost,
                        (_, true) => State::Removed,
                        _ => State::Kept,
                    },
                });
            }
            // 이 목록을 품은 개체가 사라졌다. 바깥 문단에서 그 개체가 있던 자리로 물러난다.
        }
        None
    }

    fn resolve(&self, captured: &Captured) -> Value {
        let place = match captured.object {
            Some(Some(mark)) => match self.target.object(mark) {
                Found::At((para, control)) => {
                    let positions = self.paragraphs[para].logical_control_positions();
                    Some(Place {
                        para,
                        gap: positions.get(control).copied().unwrap_or_default(),
                        control: Some(control),
                        state: State::Kept,
                    })
                }
                Found::Gone => self.place(&captured.levels, true, captured.next),
                Found::Twice => self
                    .place(&captured.levels, true, captured.next)
                    .map(|place| Place {
                        state: State::Lost,
                        ..place
                    }),
            },
            Some(None) => self
                .place(&captured.levels, true, captured.next)
                .map(|place| Place {
                    state: State::Lost,
                    ..place
                }),
            None => self.place(&captured.levels, false, captured.next),
        };
        let place = place.unwrap_or_else(|| {
            // 품은 본문까지 사라졌거나 맡길 때 이미 없던 주소다. 가까운 구역 처음에 둔다.
            let section =
                |list: &&List| matches!(list.parent, Parent::Body(at) if at <= captured.section);
            Place {
                para: (self.target.lists.iter().rfind(section)).map_or(0, |list| list.first),
                gap: 0,
                control: None,
                state: if captured.levels.is_empty() {
                    State::Lost
                } else {
                    State::Removed
                },
            }
        });
        let Some(paragraph) = self.paragraphs.get(place.para) else {
            return Value::Null;
        };
        let (section, para, path) = self.target.address(place.para);
        let mut value = json!({
            "section": section,
            "para": para,
            "path": path,
            "offset": place.gap,
            "textOffset": logical_to_text_slot(paragraph, place.gap).0,
            "state": match place.state {
                State::Kept => "kept",
                State::Removed => "removed",
                State::Lost => "lost",
            },
        });
        if let Some(control) = place.control {
            value["control"] = control.into();
        }
        value
    }
}

impl DocumentCore {
    /// 자리를 견줄 상태(스냅샷·삭제 조각·맡긴 자리)를 잡기 전에 표지가 없는 글자·개체에 새 표지를 준다.
    pub(crate) fn assign_position_marks(&mut self) {
        let mut mismatched = 0;
        for section in &mut self.document.sections {
            mismatched += assign_position_marks(&mut section.paragraphs);
            for master in &mut section.section_def.master_pages {
                mismatched += assign_position_marks(&mut master.paragraphs);
            }
        }
        if mismatched > 0 {
            self.record_diagnostic(format!("position-marks-mismatched paragraphs={mismatched}"));
        }
    }

    /// 편집 앞의 자리들을 맡기고 번호를 준다. 자리마다 엔진 셀 경로와 논리 글자 자리(`offset`)나 개체 번호(`control`)를
    /// 적고, 뒤 글자에 붙을 자리는 `next`를 켠다. `null`은 그대로 `null`로 돌려준다. 번호는 [`Self::resolve_positions_native`]나
    /// [`Self::discard_positions_native`]로 놓는다.
    pub fn capture_positions_native(&mut self, positions: &str) -> Result<u32, HwpError> {
        let positions: Vec<Option<Address>> = serde_json::from_str(positions)
            .map_err(|error| HwpError::RenderError(format!("맡길 자리 형식 오류: {error}")))?;
        self.assign_position_marks();
        let (source, paragraphs) = MarkIndex::new(&self.document);
        let level = |para: usize, gap: usize| Level {
            para,
            marks: logical_marks(paragraphs[para]),
            gap,
            cell: match source.list_of(para).parent {
                Parent::Control {
                    para: host,
                    control,
                    cell,
                } => match &paragraphs[host].controls[control] {
                    Control::Table(table) => (table.cells.get(cell))
                        .and_then(|cell| Some((table.common.mark.get()?, cell.row, cell.col))),
                    _ => None,
                },
                _ => None,
            },
        };
        let positions = positions
            .into_iter()
            .map(|address| {
                let address = address?;
                let found = source.find(&address).filter(|&para| {
                    let controls = paragraphs[para].controls.len();
                    address.control.is_none_or(|control| control < controls)
                });
                let object = found.and(address.control);
                let slot = |para: usize, control: usize| {
                    let positions = paragraphs[para].logical_control_positions();
                    positions.get(control).copied().unwrap_or_default()
                };
                let mut levels = Vec::new();
                if let Some(mut para) = found {
                    levels.push(level(
                        para,
                        object.map_or(address.offset, |control| slot(para, control)),
                    ));
                    while let Parent::Control {
                        para: host,
                        control,
                        ..
                    } = source.list_of(para).parent
                    {
                        levels.push(level(host, slot(host, control)));
                        para = host;
                    }
                }
                Some(Captured {
                    section: address.section,
                    next: address.next,
                    object: object.map(|control| {
                        let control = &paragraphs[levels[0].para].controls[control];
                        object_mark(control).and_then(|mark| mark.get())
                    }),
                    levels,
                })
            })
            .collect();
        let id = self.next_position_capture_id;
        self.next_position_capture_id = id.wrapping_add(1);
        self.position_captures.push(PositionCapture {
            id,
            source,
            positions,
        });
        Ok(id)
    }

    /// 맡긴 자리들이 지금 문서에서 간 곳을 맡긴 차례로 돌려주고 번호를 놓는다. `state`는 자리 곁의 글자·문단·개체가
    /// 남아 정확한 자리면 `kept`, 그것을 지워 지운 자리로 모았으면 `removed`, 가릴 수 없으면 `lost`다.
    pub fn resolve_positions_native(&mut self, id: u32) -> Result<String, HwpError> {
        let at = self
            .position_captures
            .iter()
            .position(|capture| capture.id == id)
            .ok_or_else(|| HwpError::RenderError(format!("맡긴 자리 {id} 없음")))?;
        let capture = self.position_captures.remove(at);
        let (target, paragraphs) = MarkIndex::new(&self.document);
        let resolver = Resolver {
            source: &capture.source,
            target,
            paragraphs,
            marks: RefCell::default(),
        };
        let repeated = resolver.target.repeats();
        let places: Vec<Value> = capture
            .positions
            .iter()
            .map(|captured| {
                let captured = captured.as_ref();
                captured.map_or(Value::Null, |captured| resolver.resolve(captured))
            })
            .collect();
        self.note_repeated_marks(repeated);
        Ok(Value::from(places).to_string())
    }

    /// 겹친 표지가 있으면 진단으로 남기고 참을 준다.
    fn note_repeated_marks(&self, [chars, ends, objects]: [usize; 3]) -> bool {
        let repeated = chars + ends + objects > 0;
        if repeated {
            self.record_diagnostic(format!(
                "position-marks-repeated chars={chars} ends={ends} objects={objects}"
            ));
        }
        repeated
    }

    /// 내용을 복사하는 편집 바로 뒤에 겹친 표지를 찾는다. 자리를 맡길 때까지 미루면 어느 편집이 겹치게 했는지 알 수 없다.
    /// 표지를 새로 매기지 않고 읽기만 한다.
    pub fn check_repeated_marks_native(&self) -> bool {
        self.note_repeated_marks(MarkIndex::new(&self.document).0.repeats())
    }

    /// 편집하지 않고 끝나 쓰지 않을 맡긴 자리를 놓는다.
    pub fn discard_positions_native(&mut self, id: u32) {
        self.position_captures.retain(|capture| capture.id != id);
    }

    /// 표지 불변식을 검사한다. 같은 표지가 둘이면 복사본의 표지를 지우지 않은 곳이, 글자 수와 어긋나면 글을 바꾸고
    /// 표지를 고치지 않은 곳이 있다. 검사용이며 편집 경로는 부르지 않는다.
    #[doc(hidden)]
    pub fn check_position_marks_native(&self) -> Result<(), String> {
        let (index, paragraphs) = MarkIndex::new(&self.document);
        let at = |para: usize| {
            let (section, root, path) = index.address(para);
            format!("구역 {section} 문단 {root} {}", Value::from(path))
        };
        for (para, paragraph) in paragraphs.iter().enumerate() {
            let chars = paragraph.text.chars().count();
            if paragraph.marks.mismatched(chars) {
                return Err(format!("{}: 글자 {chars}개와 표지 수가 다르다", at(para)));
            }
        }
        if let Some(range) = index.repeated.first() {
            let mut holders = index.runs.iter().filter(|run| {
                let marks = run.marks.range();
                marks.start < range.end && range.start < marks.end
            });
            let first = holders.next().map(|run| at(run.para));
            let second = holders.next().map(|run| at(run.para));
            return Err(format!("같은 글자 표지: {first:?}, {second:?}"));
        }
        if let Some(pair) = index
            .ends_by_mark
            .windows(2)
            .find(|pair| pair[0].0 == pair[1].0)
        {
            return Err(format!(
                "같은 문단 끝 표지: {}, {}",
                at(pair[0].1),
                at(pair[1].1)
            ));
        }
        if let Some(pair) = index.objects.windows(2).find(|pair| pair[0].0 == pair[1].0) {
            return Err(format!(
                "같은 개체 표지: {}#{}, {}#{}",
                at(pair[0].1),
                pair[0].2,
                at(pair[1].1),
                pair[1].2
            ));
        }
        Ok(())
    }
}
