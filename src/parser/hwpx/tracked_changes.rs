//! Apply saved tracking visibility before section parsing, including owned lists.
//! The official OWPML model defines type/hide, Id/TcId, paraend and merged.
//! Hidden spans affect text and objects; paint and pagination consume one IR.

use super::{utils::local_name, HwpxError};
use quick_xml::{
    events::{BytesStart, Event},
    Reader, Writer,
};
use std::collections::{HashMap, HashSet};

pub(super) struct Visibility {
    hidden: HashMap<String, String>,
    // HWP5는 기록의 순서를, HWPX는 헤더에 선언된 번호를 가리킨다.
    numbers: HashMap<String, (String, String)>,
}
impl Visibility {
    pub(super) fn from_header(xml: &str) -> Result<Self, HwpxError> {
        let mut reader = Reader::from_str(xml);
        let mut hidden = HashMap::new();
        let mut numbers = HashMap::new();
        let mut count = 0usize;
        loop {
            match reader.read_event().map_err(xml_error)? {
                Event::Start(e) | Event::Empty(e)
                    if local_name(e.name().as_ref()) == b"trackChange" =>
                {
                    count += 1;
                    let ordinal = count.to_string();
                    let kind = attribute(&e, b"type")?.unwrap_or_default();
                    let hidden_text =
                        matches!(attribute(&e, b"hide")?.as_deref(), Some("1" | "true"))
                            && matches!(kind.as_str(), "Insert" | "Delete");
                    if hidden_text {
                        hidden.insert(ordinal.clone(), kind.clone());
                    }
                    // 번호가 없으면 순서를 쓴다. 번호가 숫자가 아니거나 겹치는 기록은 가리킬 수
                    // 없을 뿐이고, 한컴은 그런 문서도 앞 기록으로 연다.
                    let declared = attribute(&e, b"id")?.unwrap_or_else(|| ordinal.clone());
                    if let Some(id) = super::utils::reference_number(&declared) {
                        numbers.entry(id.to_owned()).or_insert((ordinal, kind));
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
        Ok(Self { hidden, numbers })
    }

    /// 검토 번호를 기록 순서로 맞추고 숨긴 변경을 뺀 XML. 뒤의 값이 `None`이면 뺄 것이 없다.
    ///
    /// 숨김은 화면 상태일 뿐이다. 적용하지 못하면 문서를 버리지 않고 숨긴 내용까지 보이는 원문으로 연다.
    pub(super) fn apply(&self, xml: String) -> (String, Option<String>) {
        if self.numbers.is_empty() {
            return (xml, None);
        }
        let applied = self
            .normalize_references(xml.clone())
            .and_then(|normalized| Ok((self.project(&normalized)?, normalized)));
        match applied {
            Ok((projected, normalized)) => (normalized, projected),
            Err(error) => {
                eprintln!("경고: 변경 추적을 적용하지 못해 원문으로 연다: {error}");
                (xml, None)
            }
        }
    }

    fn normalize_references(&self, xml: String) -> Result<String, HwpxError> {
        if self.numbers.is_empty() {
            return Ok(xml);
        }
        let mut reader = Reader::from_str(&xml);
        let mut out = String::new();
        let mut copied = 0;
        loop {
            let tag = match reader.read_event().map_err(xml_error)? {
                Event::Start(tag) | Event::Empty(tag) => tag,
                Event::Eof => break,
                _ => continue,
            };
            let name = tag.name();
            let (key, kind) = match local_name(name.as_ref()) {
                b"deleteBegin" | b"deleteEnd" => ("TcId", "Delete"),
                b"insertBegin" | b"insertEnd" => ("TcId", "Insert"),
                b"p" => ("paraTcId", "ParaShape"),
                b"run" => ("charTcId", "CharShape"),
                _ => continue,
            };
            let Some(attr) = tag
                .try_get_attribute(key)
                .map_err(|e| structure(&e.to_string()))?
            else {
                continue;
            };
            let value = attr
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map_err(xml_error)?;
            let id = super::utils::reference_number(&value).unwrap_or(&value);
            let number = self
                .numbers
                .get(id)
                .filter(|(_, expected)| expected == kind)
                .map_or("0", |(ordinal, _)| ordinal.as_str());
            let raw = attr.value.as_ref();
            if number == raw {
                continue;
            }
            // 문자열 리더의 속성 값은 원본의 부분 문자열이다. 따옴표·다른 속성까지 다시 쓰지 않는다.
            let start = raw
                .as_ptr()
                .addr()
                .checked_sub(xml.as_ptr().addr())
                .filter(|&start| xml.get(start..).is_some_and(|rest| rest.starts_with(raw)))
                .ok_or_else(|| structure("invalid review attribute span"))?;
            out.push_str(&xml[copied..start]);
            out.push_str(number);
            copied = start + raw.len();
        }
        if copied == 0 {
            return Ok(xml);
        }
        out.push_str(&xml[copied..]);
        Ok(out)
    }
    fn project(&self, xml: &str) -> Result<Option<String>, HwpxError> {
        if self.hidden.is_empty() {
            return Ok(None);
        }
        // A header can retain unused history. Such a section must keep its
        // original parsing path and stored paragraph/line partition.
        let mut scan = Reader::from_str(xml);
        let mut used = false;
        loop {
            match scan.read_event().map_err(xml_error)? {
                Event::Start(e) | Event::Empty(e) => {
                    let name = e.name();
                    let local = local_name(name.as_ref());
                    let kind = match local {
                        b"insertBegin" => "Insert",
                        b"deleteBegin" => "Delete",
                        _ => continue,
                    };
                    if attribute(&e, b"TcId")?
                        .is_some_and(|id| self.hidden.get(&id).is_some_and(|k| k == kind))
                    {
                        used = true;
                        break;
                    }
                }
                Event::Eof => break,
                _ => {}
            }
        }
        if !used {
            return Ok(None);
        }
        let mut reader = Reader::from_str(xml);
        let mut stack: Vec<Node> = Vec::new();
        let mut roots = Vec::new();
        let mut node_count = 0usize;
        loop {
            let event = reader.read_event().map_err(xml_error)?.into_owned();
            // Bound the additional tree allocation independently of ZIP byte
            // limits; tiny tags otherwise amplify memory in this input path.
            node_count += 1;
            if node_count > 512 * 1024 {
                return Err(structure("tracking XML node budget"));
            }
            match event {
                Event::Start(start) => {
                    if stack.len() >= 256 {
                        return Err(structure("tracking XML nesting limit"));
                    }
                    stack.push(Node {
                        start: Some(start),
                        children: Vec::new(),
                        event: None,
                    });
                }
                Event::End(_) => {
                    let node = stack.pop().ok_or_else(|| structure("unbalanced XML end"))?;
                    append(&mut stack, &mut roots, node);
                }
                Event::Eof => break,
                event => append(
                    &mut stack,
                    &mut roots,
                    Node {
                        start: None,
                        children: Vec::new(),
                        event: Some(event),
                    },
                ),
            }
        }
        if !stack.is_empty() {
            return Err(structure("unclosed XML element"));
        }
        project_lists(&mut roots, self)?;
        let mut writer = Writer::new(Vec::new());
        for node in &roots {
            node.write(&mut writer)?;
        }
        String::from_utf8(writer.into_inner())
            .map(Some)
            .map_err(|e| structure(&e.to_string()))
    }
}
fn xml_error(error: quick_xml::Error) -> HwpxError {
    HwpxError::XmlError(format!("tracking: {error}"))
}
fn structure(message: &str) -> HwpxError {
    HwpxError::XmlError(format!("tracking structure: {message}"))
}
fn attribute(e: &BytesStart<'_>, key: &[u8]) -> Result<Option<String>, HwpxError> {
    for a in e.attributes() {
        let a = a.map_err(|e| structure(&e.to_string()))?;
        if a.key.as_ref().as_bytes() == key {
            return a
                .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                .map(|v| Some(v.into_owned()))
                .map_err(xml_error);
        }
    }
    Ok(None)
}
#[derive(Clone)]
struct Node {
    start: Option<BytesStart<'static>>,
    children: Vec<Node>,
    event: Option<Event<'static>>,
}
impl Node {
    fn element(&self) -> Option<&BytesStart<'_>> {
        self.start.as_ref().or(match &self.event {
            Some(Event::Empty(e)) => Some(e),
            _ => None,
        })
    }
    fn is(&self, name: &[u8]) -> bool {
        self.element()
            .is_some_and(|e| local_name(e.name().as_ref()) == name)
    }
    /// 영역 표지면 종류와 시작인지를 돌려준다.
    fn range_mark(&self) -> Option<(&'static str, bool)> {
        match local_name(self.element()?.name().as_ref()) {
            b"insertBegin" => Some(("Insert", true)),
            b"insertEnd" => Some(("Insert", false)),
            b"deleteBegin" => Some(("Delete", true)),
            b"deleteEnd" => Some(("Delete", false)),
            _ => None,
        }
    }
    /// 속성 하나를 바꾸거나 더한 빈 요소.
    fn with_attribute(&self, key: &str, value: &str) -> Self {
        let element = self.element().unwrap();
        let mut changed = BytesStart::new(element.name().as_ref().to_owned());
        for a in element.attributes().flatten() {
            if a.key.as_ref() != key {
                changed.push_attribute(a);
            }
        }
        changed.push_attribute((key, value));
        Self {
            start: None,
            children: Vec::new(),
            event: Some(Event::Empty(changed.into_owned())),
        }
    }
    fn is_xml_spacing(&self) -> bool {
        matches!(&self.event, Some(Event::Text(text))
            if text.as_ref().bytes().all(|b| matches!(b, b' ' | b'\t' | b'\r' | b'\n')))
    }
    fn write(&self, writer: &mut Writer<Vec<u8>>) -> Result<(), HwpxError> {
        if let Some(start) = &self.start {
            writer
                .write_event(Event::Start(start.clone()))
                .map_err(|e| structure(&e.to_string()))?;
            for child in &self.children {
                child.write(writer)?;
            }
            writer
                .write_event(Event::End(start.to_end()))
                .map_err(|e| structure(&e.to_string()))?;
        } else if let Some(event) = &self.event {
            writer
                .write_event(event.clone())
                .map_err(|e| structure(&e.to_string()))?;
        }
        Ok(())
    }
}
fn append(stack: &mut [Node], roots: &mut Vec<Node>, node: Node) {
    if let Some(parent) = stack.last_mut() {
        parent.children.push(node);
    } else {
        roots.push(node);
    }
}
/// 숨긴 위치까지 포함하는 원래 줄을 조판 입력에서 빼고 해당 저장 문단의 검토 이력으로 넘긴다.
fn preserve_source_lines(node: &mut Node) {
    fn line(node: &Node) -> Option<Node> {
        if !node.is(b"lineseg") {
            return None;
        }
        let mut tag = node.element()?.clone();
        tag.set_name("hp:rhwpHistoryLine");
        Some(Node {
            start: None,
            children: Vec::new(),
            event: Some(Event::Empty(tag.into_owned())),
        })
    }
    let mut kept = Vec::with_capacity(node.children.len());
    for child in std::mem::take(&mut node.children) {
        if child.is(b"linesegarray") {
            kept.extend(child.children.iter().filter_map(line));
        } else if let Some(mark) = line(&child) {
            kept.push(mark);
        } else {
            kept.push(child);
        }
    }
    node.children = kept;
}

/// The surviving paragraph mark owns the joined paragraph's formatting.
/// Keep the first paragraph's identity and page/column boundary attributes.
fn inherit_paragraph_format(first: &mut Node, next: &Node) -> Result<(), HwpxError> {
    let next_start = next
        .element()
        .ok_or_else(|| structure("missing paragraph element"))?;
    let first_start = first
        .start
        .as_mut()
        .ok_or_else(|| structure("missing joined paragraph start"))?;
    let is_format = |key: &str| matches!(key, "paraPrIDRef" | "styleIDRef");
    let mut attributes = Vec::new();
    for attribute in first_start.attributes() {
        let attribute = attribute.map_err(|e| structure(&e.to_string()))?;
        if !is_format(attribute.key.as_ref()) {
            attributes.push((
                attribute.key.as_ref().to_owned(),
                attribute
                    .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                    .map_err(xml_error)?
                    .into_owned(),
            ));
        }
    }
    for attribute in next_start.attributes() {
        let attribute = attribute.map_err(|e| structure(&e.to_string()))?;
        if is_format(attribute.key.as_ref()) {
            attributes.push((
                attribute.key.as_ref().to_owned(),
                attribute
                    .normalized_value(quick_xml::XmlVersion::Implicit1_0)
                    .map_err(xml_error)?
                    .into_owned(),
            ));
        }
    }
    // 첫 저장 문단의 서식은 저장할 때 되살리도록 한 번만 따로 적는다.
    if attribute(first_start, b"rhwpFirstParaPr")?.is_none() {
        for (own, name) in [
            (&b"paraPrIDRef"[..], "rhwpFirstParaPr"),
            (b"styleIDRef", "rhwpFirstStyle"),
        ] {
            let value = attribute(first_start, own)?.unwrap_or_else(|| "0".into());
            attributes.push((name.to_owned(), value.into()));
        }
    }
    first_start.clear_attributes();
    for (key, value) in &attributes {
        first_start.push_attribute((key.as_str(), value.as_str()));
    }
    Ok(())
}

/// One paragraph of a list after projection, on the stored text axis.
struct Piece {
    merged: bool,
    hidden_end: bool,
    /// Stored axis length without the paragraph mark, hidden content included.
    total: u32,
    /// Stored axis offset of the first visible unit, if any.
    first_visible: Option<u32>,
    /// Stored line starts (`lineseg textpos`) before projection.
    starts: Vec<u32>,
}
/// Stored `merged` paragraphs share the line array of the first one. Its
/// text positions run over the whole chain, one unit per paragraph mark.
struct Chain {
    starts: Vec<u32>,
    pos: u32,
}
fn stored_line_starts(node: &Node) -> Result<Vec<u32>, HwpxError> {
    let mut starts = Vec::new();
    for array in node.children.iter().filter(|n| n.is(b"linesegarray")) {
        for seg in array.children.iter().filter(|n| n.is(b"lineseg")) {
            if let Some(pos) = attribute(seg.element().unwrap(), b"textpos")? {
                if let Ok(pos) = pos.parse() {
                    starts.push(pos);
                }
            }
        }
    }
    Ok(starts)
}
/// Stored axis position of the first visible unit at or after `start`, where
/// `start` is the first unit of the merged paragraph `index`. A visible
/// paragraph mark counts as a unit; a hidden one continues into the next
/// merged paragraph.
fn first_visible_position(
    pieces: &[Option<Piece>],
    spacing: &[bool],
    index: usize,
    start: u32,
) -> u32 {
    let mut pos = start;
    for (offset, piece) in pieces[index..].iter().enumerate() {
        let Some(piece) = piece else {
            if spacing[index + offset] {
                continue;
            }
            break;
        };
        if offset > 0 && !piece.merged {
            break;
        }
        if let Some(visible) = piece.first_visible {
            return pos + visible;
        }
        if !piece.hidden_end {
            return pos + piece.total;
        }
        pos += piece.total + 1;
    }
    pos.saturating_sub(1)
}

fn project_lists(nodes: &mut Vec<Node>, visibility: &Visibility) -> Result<(), HwpxError> {
    for node in nodes.iter_mut() {
        project_lists(&mut node.children, visibility)?;
    }
    let mut pieces: Vec<Option<Piece>> = Vec::with_capacity(nodes.len());
    let mut spacing: Vec<bool> = Vec::with_capacity(nodes.len());
    for node in nodes.iter_mut() {
        spacing.push(node.is_xml_spacing());
        if !node.is(b"p") {
            pieces.push(None);
            continue;
        }
        let merged = matches!(
            attribute(node.element().unwrap(), b"merged")?.as_deref(),
            Some("1" | "true")
        );
        let starts = stored_line_starts(node)?;
        let mut ranges = Ranges::paired(&node.children, visibility)?;
        let mut axis = Axis::default();
        let mut capture = Capture::new(node.element().unwrap());
        let (changed, hidden_end) = project_content(
            &mut node.children,
            &mut ranges,
            Some(&mut axis),
            false,
            &mut capture,
            &[],
        )?;
        capture.fill(&mut node.children)?;
        if changed {
            preserve_source_lines(node);
        }
        pieces.push(Some(Piece {
            merged,
            hidden_end,
            total: axis.total,
            first_visible: axis.first_visible,
            starts,
        }));
    }
    let mut output: Vec<Node> = Vec::new();
    let mut hidden_end = false;
    let mut chain: Option<Chain> = None;
    for (index, mut node) in std::mem::take(nodes).into_iter().enumerate() {
        let Some(piece) = &pieces[index] else {
            output.push(node);
            if !spacing[index] {
                hidden_end = false;
                chain = None;
            }
            continue;
        };
        // Paragraphs join only inside one list. No joining across a cell,
        // caption, note or other owner. Formatting whitespace between sibling
        // elements is not a paragraph boundary. Keep it in XML, while
        // resolving the preceding list owner.
        let previous = output
            .iter()
            .rposition(|n| !n.is_xml_spacing())
            .filter(|&i| output[i].is(b"p"));
        let chained = piece.merged && previous.is_some();
        let start = match (&chain, chained) {
            (Some(chain), true) => Some((chain.pos, chain.starts.as_slice())),
            _ => None,
        };
        // A hidden paragraph mark joins the next paragraph into the same
        // line. A visible mark before a stored `merged` paragraph follows
        // the stored lines of the chain: Hancom Print keeps them, and they
        // start a line at the first visible unit after the mark only when
        // the mark breaks the line. Without stored lines the mark breaks.
        let deleted_boundary = hidden_end;
        let join = previous.is_some()
            && (deleted_boundary
                || start.is_some_and(|(start, starts)| {
                    let line = starts.iter().copied().filter(|&s| s >= start).min();
                    match line {
                        Some(line) => {
                            line != first_visible_position(&pieces, &spacing, index, start)
                        }
                        None => !starts.is_empty(),
                    }
                }));
        chain = Some(match (chain.take(), chained) {
            (Some(chain), true) => Chain {
                pos: chain.pos + piece.total + 1,
                ..chain
            },
            _ => Chain {
                starts: piece.starts.clone(),
                pos: piece.total + 1,
            },
        });
        hidden_end = piece.hidden_end;
        if let Some(previous) = previous.filter(|_| join || chained) {
            // The stored lines of the chain no longer describe either part.
            preserve_source_lines(&mut output[previous]);
            preserve_source_lines(&mut node);
            if join {
                if let Some(Event::Empty(start)) = output[previous].event.take() {
                    output[previous].start = Some(start);
                }
                // 저장 문단 경계는 뒤 문단의 머리 속성과 함께 남겨 저장할 때 되살린다.
                let mut head = node.element().unwrap().to_owned();
                head.set_name("hp:rhwpBreak");
                if deleted_boundary {
                    inherit_paragraph_format(&mut output[previous], &node)?;
                    // 지운 문단 끝의 글자 모양은 뒤 문단의 첫 run이 대신한다. 빈 run도 서식 변경 이력을
                    // 지니므로 여기서 버리지 않고 파서가 그 자리의 모양만 바꾼다.
                    head.push_attribute(("rhwpDeletedEnd", "1"));
                }
                output[previous].children.push(Node {
                    start: None,
                    children: Vec::new(),
                    event: Some(Event::Empty(head)),
                });
                output[previous].children.extend(node.children);
                continue;
            }
        }
        output.push(node);
    }
    *nodes = output;
    Ok(())
}
/// Stored text axis of one paragraph: a control takes 8 units, a character
/// its UTF-16 length. Range marks and highlight marks take none.
#[derive(Default)]
struct Axis {
    total: u32,
    first_visible: Option<u32>,
}
impl Axis {
    fn add(&mut self, units: u32, visible: bool) {
        if visible && units > 0 {
            self.first_visible.get_or_insert(self.total);
        }
        self.total += units;
    }
}
fn text_units(text: &str) -> u32 {
    text.chars()
        .map(|c| if (c as u32) > 0xFFFF { 2 } else { 1 })
        .sum()
}
fn element_units(local: &[u8]) -> u32 {
    match local {
        b"markpenBegin" | b"markpenEnd" | b"linesegarray" | b"lineseg" | b"p" => 0,
        b"lineBreak" | b"columnBreak" | b"nbSpace" | b"fwSpace" | b"hypen" | b"hyphen"
        | b"softHyphen" => 1,
        _ => 8,
    }
}
/// Hidden ranges open in one paragraph. Only an open range hides content.
/// Hancom can store an end that closes no open range: a repeat at a later run
/// split, or an end whose begin is absent from the whole document. Such an
/// end encloses nothing, so it adds no content boundary (Hancom Print keeps
/// the text before it).
///
/// 한컴 12.30은 시작과 끝을 종류와 `Id`로만 짝짓는다. 끝의 `TcId`는 보지 않고, 문단 안에서
/// 닫히지 않은 시작은 없는 것으로 보아 뒤 글을 그대로 보이며, 같은 `Id`가 다시 시작하면 뒤의
/// 시작만 쓴다. 저장기는 종류와 `TcId`로 짝짓고 닫히지 않은 영역을 문단 끝까지 덮으므로, 여기서 정한
/// 짝을 표지에 맞춰 둔다. 그대로 넘기면 HWP로 저장할 때 보이던 글이 숨는다.
#[derive(Default)]
struct Ranges {
    /// 열린 숨김 영역과 그 시작의 `TcId`.
    active: HashMap<(String, String), String>,
    /// 문단 안 표지의 차례로 가리키는, 닫히는 숨김 시작.
    begins: HashSet<usize>,
    /// 닫히지 않아 없는 것으로 보는 숨김 시작.
    unclosed: HashSet<usize>,
    next_mark: usize,
}
impl Ranges {
    fn paired(nodes: &[Node], visibility: &Visibility) -> Result<Self, HwpxError> {
        fn collect(
            nodes: &[Node],
            visibility: &Visibility,
            next: &mut usize,
            open: &mut HashMap<(String, String), Option<usize>>,
            ranges: &mut Ranges,
        ) -> Result<(), HwpxError> {
            for node in nodes {
                if node.is(b"p") {
                    continue;
                }
                if let Some((kind, begin)) = node.range_mark() {
                    let index = *next;
                    *next += 1;
                    let element = node.element().unwrap();
                    let hidden = begin
                        && attribute(element, b"TcId")?.is_some_and(|id| {
                            visibility.hidden.get(&id).is_some_and(|k| k == kind)
                        });
                    if hidden {
                        ranges.unclosed.insert(index);
                    }
                    let Some(id) = attribute(element, b"Id")? else {
                        continue;
                    };
                    let key = (kind.to_owned(), id);
                    if begin {
                        open.insert(key, hidden.then_some(index));
                    } else if let Some(Some(index)) = open.remove(&key) {
                        ranges.unclosed.remove(&index);
                        ranges.begins.insert(index);
                    }
                    continue;
                }
                // 본문 흐름만 영역을 연다. 표·글상자 안의 문단은 제 문단에서 짝짓는다.
                if node.is(b"run") || node.is(b"t") {
                    collect(&node.children, visibility, next, open, ranges)?;
                }
            }
            Ok(())
        }
        let mut ranges = Self::default();
        let mut next = 0;
        collect(
            nodes,
            visibility,
            &mut next,
            &mut HashMap::new(),
            &mut ranges,
        )?;
        Ok(ranges)
    }
}
/// 문단 하나에서 숨긴 내용을 조각으로 모은다. 조각 자리에는 `<hp:rhwpHidden>`을 남기고,
/// 문단을 다 본 뒤 그 자리에 조각 원문(`<hp:p>` 하나)을 싣는다. 파서는 이 조각을 보이는 문단의
/// 변경 추적 이력으로 읽고, 저장기는 그 자리에 되살린다.
struct Capture {
    /// 조각 문단의 머리 — 원래 문단의 문단 모양·스타일만 쓴다.
    head: BytesStart<'static>,
    fragments: Vec<Vec<Node>>,
    /// 지금 모으는 조각과, 그 조각 안 깊이별 마지막 run·t 문맥 번호
    open: Option<(usize, Vec<usize>)>,
    next_context: usize,
}

impl Capture {
    fn new(paragraph: &BytesStart<'_>) -> Self {
        let mut head = BytesStart::new("hp:p");
        for a in paragraph.attributes().flatten() {
            if matches!(a.key.as_ref(), "paraPrIDRef" | "styleIDRef") {
                head.push_attribute(a);
            }
        }
        Self {
            head: head.into_owned(),
            fragments: Vec::new(),
            open: None,
            next_context: 0,
        }
    }

    fn context(&mut self) -> usize {
        self.next_context += 1;
        self.next_context
    }

    /// 새 조각을 열고 그 자리 표시를 돌려준다.
    fn start(&mut self) -> Node {
        let index = self.fragments.len();
        self.fragments.push(Vec::new());
        self.open = Some((index, Vec::new()));
        let mut mark = BytesStart::new("hp:rhwpHidden");
        mark.push_attribute(("k", index.to_string().as_str()));
        Node {
            start: None,
            children: Vec::new(),
            event: Some(Event::Empty(mark.into_owned())),
        }
    }

    /// 숨은 노드를 지금 조각의 같은 run·t 아래에 담는다.
    fn push(&mut self, path: &[(usize, BytesStart<'static>)], node: Node) {
        let Some((index, ids)) = &mut self.open else {
            return;
        };
        let mut list = &mut self.fragments[*index];
        for (depth, (id, start)) in path.iter().enumerate() {
            if ids.get(depth) != Some(id) || list.is_empty() {
                ids.truncate(depth);
                ids.push(*id);
                list.push(Node {
                    start: Some(start.clone()),
                    children: Vec::new(),
                    event: None,
                });
            }
            list = &mut list.last_mut().unwrap().children;
        }
        list.push(node);
    }

    fn close(&mut self) {
        self.open = None;
    }

    /// 자리 표시마다 조각 원문을 싣는다. 안쪽 문단 목록은 제 문단에서 이미 채웠다.
    fn fill(&self, nodes: &mut [Node]) -> Result<(), HwpxError> {
        for node in nodes {
            if node.is(b"p") {
                continue;
            }
            if let Some(Event::Empty(e)) = &mut node.event {
                if local_name(e.name().as_ref()) == b"rhwpHidden" {
                    let Some(index) = attribute(e, b"k")?.and_then(|k| k.parse::<usize>().ok())
                    else {
                        continue;
                    };
                    let mut writer = Writer::new(Vec::new());
                    let paragraph = Node {
                        start: Some(self.head.clone()),
                        children: self.fragments[index].clone(),
                        event: None,
                    };
                    paragraph.write(&mut writer)?;
                    let xml = String::from_utf8(writer.into_inner())
                        .map_err(|e| structure(&e.to_string()))?;
                    let mut filled = BytesStart::new("hp:rhwpHidden");
                    filled.push_attribute(("xml", xml.as_str()));
                    *e = filled.into_owned();
                }
            }
            self.fill(&mut node.children)?;
        }
        Ok(())
    }
}

fn project_content(
    nodes: &mut Vec<Node>,
    ranges: &mut Ranges,
    mut axis: Option<&mut Axis>,
    in_text: bool,
    capture: &mut Capture,
    path: &[(usize, BytesStart<'static>)],
) -> Result<(bool, bool), HwpxError> {
    let mut output = Vec::new();
    let mut changed = false;
    let mut hidden_end = false;
    for mut node in std::mem::take(nodes) {
        if let Some(element) = node.element() {
            let name = element.name();
            let local = local_name(name.as_ref());
            if let Some((kind, begin)) = node.range_mark() {
                let index = ranges.next_mark;
                ranges.next_mark += 1;
                let key = (
                    kind.to_owned(),
                    attribute(element, b"Id")?.unwrap_or_default(),
                );
                if ranges.unclosed.contains(&index) {
                    continue;
                }
                if begin && ranges.begins.contains(&index) {
                    let change = attribute(element, b"TcId")?.unwrap_or_default();
                    ranges.active.insert(key, change);
                    if capture.open.is_none() {
                        output.push(capture.start());
                        changed = true;
                    }
                    capture.push(path, node);
                } else if let Some(change) = (!begin).then(|| ranges.active.remove(&key)).flatten()
                {
                    hidden_end |= matches!(
                        attribute(element, b"paraend")?.as_deref(),
                        Some("1" | "true")
                    );
                    if attribute(element, b"TcId")?.as_ref() != Some(&change) {
                        node = node.with_attribute("TcId", &change);
                    }
                    capture.push(path, node);
                    if ranges.active.is_empty() {
                        capture.close();
                    }
                } else if capture.open.is_some() {
                    // Encloses no open range: no boundary, no paragraph-end merge.
                    capture.push(path, node);
                } else {
                    // 보이는 영역 표지는 제자리에 두어 파서가 이력으로 읽게 한다.
                    output.push(node);
                }
                continue;
            }
            // Child paragraph lists were projected in their own ownership scope.
            if node.is(b"p") {
                output.push(node);
                continue;
            }
            let flow = matches!(local, b"run" | b"t");
            let hidden = !ranges.active.is_empty() && !flow;
            let child_in_text = local == b"t";
            if !flow {
                if let Some(axis) = axis.as_deref_mut() {
                    axis.add(element_units(local), !hidden);
                }
            }
            if hidden {
                changed = true;
                capture.push(path, node);
                continue;
            }
            let child_axis = if flow { axis.as_deref_mut() } else { None };
            let mut child_path = path.to_vec();
            if flow {
                let start = element.to_owned();
                child_path.push((capture.context(), start));
            }
            let (child_changed, child_end) = project_content(
                &mut node.children,
                ranges,
                child_axis,
                child_in_text,
                capture,
                &child_path,
            )?;
            changed |= child_changed;
            hidden_end |= child_end;
            output.push(node);
        } else {
            let content = match &node.event {
                Some(Event::Text(text)) => Some(text_units(text.as_ref())),
                Some(Event::CData(text)) => Some(text_units(text.as_ref())),
                Some(Event::GeneralRef(_)) => Some(1),
                _ => None,
            };
            let hidden = !ranges.active.is_empty() && content.is_some();
            if let (Some(axis), Some(units), true) = (axis.as_deref_mut(), content, in_text) {
                axis.add(units, !hidden);
            }
            if hidden {
                changed = true;
                capture.push(path, node);
            } else {
                output.push(node);
            }
        }
    }
    *nodes = output;
    Ok((changed, hidden_end))
}

#[cfg(test)]
mod reference_tests {
    use super::*;

    #[test]
    fn stored_marker_number_uses_xml_integer_semantics_and_preserves_unrelated_bytes() {
        let ids =
            Visibility::from_header(r#"<hh:trackChange id="1" type="Delete" hide="1"/>"#).unwrap();
        let xml = r#"<?xml version="1.0"?> <hp:sec><hp:p><hp:run><hp:t>앞<hp:deleteBegin Id="7" ext:label='그는 "예"라고 함'  TcId  = '  +001 '/>안<hp:deleteEnd Id="7" TcId="01"/>뒤</hp:t></hp:run></hp:p></hp:sec>"#;
        let expected = xml
            .replace("  +001 ", "1")
            .replace(r#"TcId="01""#, r#"TcId="1""#);
        let normalized = ids.normalize_references(xml.to_owned()).unwrap();
        assert_eq!(normalized, expected);
        assert!(ids.project(&normalized).unwrap().is_some());
        assert_eq!(
            ids.normalize_references(expected.clone()).unwrap(),
            expected
        );
    }

    #[test]
    fn sparse_review_ids_bind_markers_and_shapes_to_the_declared_record() {
        let ids = Visibility::from_header(
            r#"<hh:head>
            <hh:trackChange id="8" type="Delete" hide="1"/>
            <hh:trackChange id="999999999999999999999" type="Insert" hide="0"/>
            <hh:trackChange id="0" type="CharShape" hide="0"/>
            <hh:trackChange id="44" type="ParaShape" hide="0"/>
        </hh:head>"#,
        )
        .unwrap();
        let xml = r#"<hp:sec><hp:p paraTcId="0044"><hp:run charTcId="0"><hp:t>앞<hp:deleteBegin Id="56" TcId="8"/>원문<hp:deleteEnd Id="56" TcId="8"/><hp:insertBegin Id="57" TcId="999999999999999999999"/>제안<hp:insertEnd Id="57" TcId="999999999999999999999"/>뒤</hp:t></hp:run><hp:run charTcId="1"><hp:t>기록 밖</hp:t></hp:run></hp:p></hp:sec>"#;
        let normalized = ids.normalize_references(xml.into()).unwrap();
        assert!(normalized.contains(r#"paraTcId="4""#));
        assert!(normalized.contains(r#"charTcId="3""#));
        assert!(normalized.contains(r#"charTcId="0""#));
        assert_eq!(normalized.matches(r#"Id="56" TcId="1""#).count(), 2);
        assert_eq!(normalized.matches(r#"Id="57" TcId="2""#).count(), 2);
        assert!(ids.project(&normalized).unwrap().is_some());
    }
}
