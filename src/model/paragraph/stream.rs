//! 문단 스트림의 자리 순서.
//!
//! 필드 끝·다단락 필드 끝·제목 차례 표시는 스트림 위치를 스스로 지니고, 컨트롤은 남은 8유닛 자리를
//! `controls` 차례대로 채운다. 저장기와 편집이 이 순서 하나를 함께 쓴다.

use super::{Paragraph, CTRL_CHAR_CODE_UNITS};
use crate::model::control::Control;

/// 글자가 아닌 8유닛 자리의 주인.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StreamSlot {
    /// `controls` 번호
    Control(usize),
    /// `field_ranges` 번호의 끝 표지
    FieldEnd(usize),
    /// `orphan_field_ends` 번호
    OrphanEnd(usize),
    /// `title_marks` 번호
    TitleMark(usize),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StreamEntry {
    /// 자리가 시작하는 스트림 위치. 자리를 차지하지 않는 컨트롤은 놓인 곳의 위치다.
    pub pos: u32,
    /// 이 자리가 앞에 놓인 글자 번호. 글자가 그 컨트롤의 자리표면 그 글자다.
    pub char_idx: usize,
    pub slot: StreamSlot,
}

/// 저장된 위치가 글자 위치와 맞지 않는 곳.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum StreamFault {
    /// 주인 없는 자리 (위치, 폭)
    Hole(u32, u32),
    /// 글자나 다른 자리와 겹친 표지의 위치
    Overlap(u32),
    /// 들어갈 자리가 없는 컨트롤 번호
    NoRoom(usize),
}

impl Paragraph {
    /// 위치를 지닌 표지를 스트림 순서로.
    fn stream_marks(&self) -> Vec<(u32, StreamSlot)> {
        let mut marks: Vec<_> = (self.field_ranges.iter().enumerate())
            .map(|(i, r)| (r.end_pos, StreamSlot::FieldEnd(i)))
            .chain(
                (self.orphan_field_ends.iter().enumerate())
                    .map(|(i, e)| (e.pos, StreamSlot::OrphanEnd(i))),
            )
            .chain(
                (self.title_marks.iter().enumerate())
                    .map(|(i, m)| (m.pos, StreamSlot::TitleMark(i))),
            )
            .collect();
        marks.sort_by_key(|&(pos, _)| pos);
        marks
    }

    /// 글자가 아닌 자리를 스트림 순서로 모두 돌려준다. 맞지 않는 곳은 `faults`에 적는다.
    pub(crate) fn stream_slots(&self, faults: &mut Vec<StreamFault>) -> Vec<StreamEntry> {
        const WIDTH: u32 = CTRL_CHAR_CODE_UNITS;
        let chars: Vec<char> = self.text.chars().collect();
        let marks = self.stream_marks();
        let mut marks = marks.into_iter().peekable();
        let mut out = Vec::with_capacity(self.controls.len() + marks.len());
        let (mut cursor, mut next_control) = (0u32, 0usize);
        for char_idx in 0..=chars.len() {
            let limit = self.char_offsets.get(char_idx).copied();
            // 문단 끝에서는 남은 표지와 컨트롤이 모두 끝날 때까지 채운다.
            loop {
                let mark = marks
                    .peek()
                    .map(|&(pos, _)| pos)
                    .filter(|&pos| limit.is_none_or(|limit| pos < limit));
                if let Some(pos) = mark.filter(|&pos| pos <= cursor) {
                    if pos < cursor {
                        faults.push(StreamFault::Overlap(pos));
                    }
                    let (_, slot) = marks.next().unwrap();
                    out.push(StreamEntry {
                        pos: cursor,
                        char_idx,
                        slot,
                    });
                    cursor += WIDTH;
                    continue;
                }
                let stop = mark.or(limit);
                let room = stop.is_none_or(|stop| cursor + WIDTH <= stop);
                match self.controls.get(next_control) {
                    Some(control) if !control.occupies_ctrl_char_slot() => {
                        out.push(StreamEntry {
                            pos: cursor,
                            char_idx,
                            slot: StreamSlot::Control(next_control),
                        });
                        next_control += 1;
                    }
                    Some(_) if room => {
                        if stop.is_none() && cursor + WIDTH >= self.char_count.max(1) {
                            faults.push(StreamFault::NoRoom(next_control));
                        }
                        out.push(StreamEntry {
                            pos: cursor,
                            char_idx,
                            slot: StreamSlot::Control(next_control),
                        });
                        next_control += 1;
                        cursor += WIDTH;
                    }
                    _ => {
                        let Some(stop) = stop else { break };
                        if stop > cursor {
                            faults.push(StreamFault::Hole(cursor, stop - cursor));
                            cursor = stop;
                        }
                        if mark.is_none() {
                            break;
                        }
                    }
                }
            }
            let (Some(&ch), Some(offset)) = (chars.get(char_idx), limit) else {
                continue;
            };
            // 자리표 글자는 8유닛을 통째로 쓴다. 다음에 확실히 아는 위치까지의 거리로 가린다.
            let next = self
                .char_offsets
                .get(char_idx + 1)
                .copied()
                .into_iter()
                .chain(marks.peek().map(|&(pos, _)| pos))
                .min()
                .unwrap_or(self.char_count.saturating_sub(1));
            let owns = next > offset
                && (next - offset).is_multiple_of(WIDTH)
                && match self.controls.get(next_control) {
                    Some(Control::AutoNumber(_) | Control::NewNumber(_)) => {
                        matches!(ch, ' ' | '\u{FFFC}')
                    }
                    Some(_) => ch == '\u{FFFC}',
                    None => false,
                };
            if owns {
                out.push(StreamEntry {
                    pos: offset,
                    char_idx,
                    slot: StreamSlot::Control(next_control),
                });
                next_control += 1;
                cursor = offset + WIDTH;
            } else {
                cursor = offset + Self::char_stream_len(ch);
            }
        }
        if cursor + 1 < self.char_count {
            faults.push(StreamFault::Hole(cursor, self.char_count - 1 - cursor));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::document::Document;
    use crate::model::track_change::TrackedItem;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Mutex;

    fn collect(dir: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                collect(&path, out);
            } else if path.extension().is_some_and(|e| {
                ["hwp", "hwpx"].contains(&e.to_string_lossy().to_lowercase().as_str())
            }) {
                out.push(path);
            }
        }
    }

    /// 글자 사이에 놓인 자리의 순서. 글자는 번호로만 적는다.
    fn order(p: &Paragraph, faults: &mut Vec<StreamFault>) -> String {
        let mut out = String::new();
        for entry in p.stream_slots(faults) {
            let slot = match entry.slot {
                StreamSlot::Control(i) => format!("{:?}", std::mem::discriminant(&p.controls[i]))
                    .replace("Discriminant", "C"),
                StreamSlot::FieldEnd(i) => {
                    let begin = (p.controls[..p.field_ranges[i].control_idx].iter())
                        .filter(|c| matches!(c, Control::Field(_)))
                        .count();
                    format!("E{begin}")
                }
                StreamSlot::OrphanEnd(_) => "O".into(),
                StreamSlot::TitleMark(i) => format!("T{}", u8::from(p.title_marks[i].ignore)),
            };
            out += &format!("{}:{slot} ", entry.char_idx);
        }
        out
    }

    fn orders(doc: &Document, faults: &mut Vec<(usize, StreamFault)>) -> Vec<String> {
        fn add(list: &[Paragraph], out: &mut Vec<String>, faults: &mut Vec<(usize, StreamFault)>) {
            crate::document_core::hyperlink::walk_paragraphs(list, &mut |p| {
                let mut found = Vec::new();
                out.push(order(p, &mut found));
                faults.extend(found.into_iter().map(|f| (out.len() - 1, f)));
                for entry in p.tracking.iter().flat_map(|t| &t.items) {
                    if let TrackedItem::Hidden(f) | TrackedItem::Break(f) = &entry.item {
                        add(std::slice::from_ref(f.as_ref()), out, faults);
                    }
                }
            });
        }
        let mut out = Vec::new();
        for section in &doc.sections {
            add(&section.paragraphs, &mut out, faults);
        }
        out
    }

    /// 실제 파일마다 두 형식으로 저장해 다시 열어도 자리 순서가 원본 그대로다.
    #[test]
    fn saving_keeps_the_slot_order_of_every_sample() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("samples");
        let mut files = Vec::new();
        collect(&root, &mut files);
        files.sort();
        let (next, read) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let lines = Mutex::new(Vec::new());
        let check = |path: &Path| -> Option<Vec<String>> {
            let name = path.strip_prefix(&root).unwrap().display().to_string();
            let doc = crate::parser::parse_document(&std::fs::read(path).ok()?).ok()?;
            read.fetch_add(1, Ordering::Relaxed);
            let mut out = Vec::new();
            let mut faults = Vec::new();
            let want = orders(&doc, &mut faults);
            if !faults.is_empty() {
                let shown = &faults[..faults.len().min(4)];
                out.push(format!("SOURCE {name}: {} {shown:?}", faults.len()));
            }
            for (kind, saved) in [
                ("HWP", crate::serializer::serialize_document(&doc)),
                ("HWPX", crate::serializer::hwpx::serialize_hwpx(&doc)),
            ] {
                let again = saved
                    .map_err(|e| format!("save {e:?}"))
                    .and_then(|b| crate::parser::parse_document(&b).map_err(|e| format!("{e:?}")));
                let got = match again {
                    Ok(again) => orders(&again, &mut Vec::new()),
                    Err(e) => {
                        out.push(format!("FAIL {kind} {name}: {e}"));
                        continue;
                    }
                };
                if got.len() != want.len() {
                    out.push(format!("COUNT {kind} {name}: {} {}", want.len(), got.len()));
                    continue;
                }
                let moved: Vec<_> = (want.iter().zip(&got).enumerate())
                    .filter(|(_, (a, b))| a != b)
                    .collect();
                if let Some((at, (a, b))) = moved.first() {
                    out.push(format!(
                        "ORDER {kind} {name}: {} paragraphs, first {at}\n    {a}\n    {b}",
                        moved.len()
                    ));
                }
            }
            Some(out)
        };
        std::thread::scope(|scope| {
            for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
                std::thread::Builder::new()
                    .stack_size(64 << 20)
                    .spawn_scoped(scope, || {
                        while let Some(path) = files.get(next.fetch_add(1, Ordering::Relaxed)) {
                            let found = check(path).unwrap_or_default();
                            lines.lock().unwrap().extend(found);
                        }
                    })
                    .unwrap();
            }
        });
        let mut lines = lines.into_inner().unwrap();
        lines.sort();
        let count = |kind: &str| lines.iter().filter(|l| l.starts_with(kind)).count();
        println!("{}", lines.join("\n"));
        println!(
            "samples {} read {} | order HWP {} HWPX {} | count HWP {} HWPX {} | fail {} | source faults {}",
            files.len(),
            read.load(Ordering::Relaxed),
            count("ORDER HWP "),
            count("ORDER HWPX "),
            count("COUNT HWP "),
            count("COUNT HWPX "),
            count("FAIL"),
            count("SOURCE"),
        );
        assert_eq!(count("ORDER"), 0);
    }
}
