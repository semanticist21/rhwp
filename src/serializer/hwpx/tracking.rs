//! 문단의 변경 추적 이력을 HWPX 구역에 되살린다.
//!
//! 보이는 문단은 원래 직렬화 경로로 쓰고, 이력 항목 자리마다 형광펜 표지 모양의 자리표를
//! 끼워 넣는다 — 형광펜 표지는 위치 축 위에서 컨트롤 슬롯 사이까지 제자리에 방출되기 때문이다.
//! 그 뒤 자리표를 실제 요소로 바꾼다.
//!
//! - 삽입·삭제 영역: `<hp:insertBegin>`·`<hp:deleteEnd paraend>` 등
//! - 글자 모양 변경: 그 영역 run 의 `charTcId` (경계에서 run 을 나눈다)
//! - 숨은 내용: 지금 run 을 닫고 조각 문단의 run 들을 쓴 뒤 같은 run 을 다시 연다
//! - 숨은 문단 경계: 지금 문단을 닫고 뒤 저장 문단을 연다(`merged`·`paraTcId` 포함)
//! - 문단 모양 변경: `<hp:p paraTcId>` (`section::render_hp_p_open_with_storage`)

use crate::model::paragraph::{CharShapeRef, MarkpenMark, Paragraph};
use crate::model::track_change::{
    ParagraphTracking, TrackedAt, TrackedItem, CHAR_SHAPE, DELETE, INSERT, PARA_SHAPE,
};

use super::context::SerializeContext;
use super::SerializeError;

/// 자리표 색 접두어 (`<hp:markpenBegin color="…">`).
const TOKEN: &str = "rhwpTC:";

pub(super) enum Token<'a> {
    Mark {
        begin: bool,
        kind: u8,
        change: u32,
        mark: u32,
        paraend: bool,
    },
    Char {
        begin: bool,
        change: u32,
        shape: Option<u32>,
        paragraph_end: bool,
    },
    Hidden(&'a Paragraph),
    /// 뒤 저장 문단의 머리와 그 문단 모양 변경 기록
    Break(&'a Paragraph, Option<u32>),
}

/// 이 문단을 이력과 함께 써야 하는가.
pub(super) fn has_inline_history(para: &Paragraph) -> bool {
    para.tracking.as_deref().is_some_and(|t| {
        t.items.iter().any(|t| {
            !matches!(
                t.item,
                TrackedItem::Begin {
                    kind: PARA_SHAPE,
                    ..
                } | TrackedItem::End {
                    kind: PARA_SHAPE,
                    ..
                }
            )
        })
    })
}

/// 첫 저장 문단의 문단 모양 변경 기록 번호.
pub(crate) fn para_change(para: &Paragraph) -> Option<u32> {
    para.tracking
        .as_deref()?
        .items
        .iter()
        .find_map(|t| match t.item {
            TrackedItem::Begin {
                kind: PARA_SHAPE,
                change,
                ..
            } => Some(Some(change)),
            TrackedItem::Break(_) => Some(None),
            _ => None,
        })?
}

/// 숨은 내용·문단 경계가 있어 보이는 문단과 저장 문단의 글 축이 다른가.
pub(super) fn restructures(para: &Paragraph) -> bool {
    para.tracking.as_deref().is_some_and(|t| {
        t.items
            .iter()
            .any(|t| matches!(t.item, TrackedItem::Hidden(_) | TrackedItem::Break(_)))
    })
}

/// 표지 번호가 없는(HWP 출처) 시작과 끝에 새 번호를 붙인다. 시작과 끝이 숨은 조각의 안팎에 나뉘어 있어도 같은 번호가 되게
/// 조각까지 저장 순서대로 훑는다.
pub(super) fn number_marks(
    items: &mut [TrackedAt],
    open: &mut Vec<(u8, u32, u32)>,
    ctx: &mut SerializeContext,
) {
    for entry in items {
        match &mut entry.item {
            TrackedItem::Begin { kind, change, mark } if matches!(*kind, INSERT | DELETE) => {
                if *mark == 0 {
                    ctx.track_mark_seq += 1;
                    *mark = ctx.track_mark_seq;
                }
                open.push((*kind, *change, *mark));
            }
            TrackedItem::End {
                kind, change, mark, ..
            } if matches!(*kind, INSERT | DELETE) => {
                let paired = open
                    .iter()
                    .rposition(|&(k, c, _)| k == *kind && c == *change)
                    .map(|i| open.remove(i).2);
                if *mark == 0 {
                    *mark = paired.unwrap_or(0);
                }
            }
            TrackedItem::Hidden(fragment) => {
                if let Some(tracking) = &mut fragment.tracking {
                    number_marks(&mut tracking.items, open, ctx);
                }
            }
            _ => {}
        }
    }
}

/// 자리표를 끼운 복제 문단과 자리표 목록.
pub(super) fn with_tokens<'a>(
    para: &Paragraph,
    tracking: &'a ParagraphTracking,
) -> (Paragraph, Vec<Token<'a>>) {
    let mut clone = para.clone();
    clone.tracking = None;
    let mut tokens = Vec::new();
    let mut previous_position = None;
    for (index, t) in tracking.items.iter().enumerate() {
        let token = match &t.item {
            TrackedItem::Begin { kind, change, .. } | TrackedItem::End { kind, change, .. }
                if *kind == PARA_SHAPE =>
            {
                let _ = change;
                continue;
            }
            TrackedItem::Begin { kind, change, mark } if *kind == CHAR_SHAPE => {
                let zero = tracking.items[index + 1..].iter()
                    .take_while(|next| next.pos == t.pos)
                    .find(|next| matches!(next.item, TrackedItem::Begin { kind: CHAR_SHAPE, .. } | TrackedItem::End { kind: CHAR_SHAPE, .. } | TrackedItem::Break(_)))
                    .is_some_and(|next| matches!(next.item, TrackedItem::End { kind: CHAR_SHAPE, change: end, .. } if end == *change));
                Token::Char {
                    begin: true,
                    change: *change,
                    shape: mark.checked_sub(1).filter(|_| zero),
                    paragraph_end: false,
                }
            }
            TrackedItem::End {
                kind,
                change,
                mark,
                paraend,
            } if *kind == CHAR_SHAPE => Token::Char {
                begin: false,
                change: *change,
                shape: mark.checked_sub(1),
                paragraph_end: *paraend,
            },
            TrackedItem::Begin { kind, change, mark } => Token::Mark {
                begin: true,
                kind: *kind,
                change: *change,
                mark: *mark,
                paraend: false,
            },
            TrackedItem::End {
                kind,
                change,
                mark,
                paraend,
            } => Token::Mark {
                begin: false,
                kind: *kind,
                change: *change,
                mark: *mark,
                paraend: *paraend,
            },
            TrackedItem::Hidden(fragment) => Token::Hidden(fragment),
            TrackedItem::Break(head) => {
                // 뒤 저장 문단의 문단 모양 변경은 경계 다음 항목에 있다.
                let next = tracking.items[index + 1..]
                    .iter()
                    .take_while(|n| !matches!(n.item, TrackedItem::Break(_)))
                    .find_map(|n| match n.item {
                        TrackedItem::Begin {
                            kind: PARA_SHAPE,
                            change,
                            ..
                        } => Some(change),
                        _ => None,
                    });
                Token::Break(head, next)
            }
        };
        // 문단 끝까지 이어지는 서식은 뒤에 나눌 글이 없다. 경계를 만들면
        // 같은 위치의 삽입 끝 표지만 별도 run으로 밀려 글자 모양이 중복된다.
        if matches!(
            token,
            Token::Char {
                paragraph_end: false,
                ..
            }
        ) {
            let id = clone
                .char_shapes
                .iter()
                .rev()
                .find(|cs| cs.start_pos <= t.pos)
                .or(clone.char_shapes.first())
                .map_or(0, |cs| cs.char_shape_id);
            if !clone.char_shapes.iter().any(|cs| cs.start_pos == t.pos) {
                let at = clone.char_shapes.partition_point(|cs| cs.start_pos < t.pos);
                clone.char_shapes.insert(
                    at,
                    CharShapeRef {
                        start_pos: t.pos,
                        char_shape_id: id,
                    },
                );
            }
        }
        let char_idx = clone.char_offsets.partition_point(|&o| o < t.pos);
        clone.markpen_marks.push(MarkpenMark {
            char_idx,
            color: Some(format!("{TOKEN}{}", tokens.len())),
            utf16_pos: Some(t.pos),
        });
        // HWP 영역 태그는 둘 다 같은 문단 끝에서 닫힐 수 있다. HWPX에서 삽입 끝이
        // 별도 run으로 밀리면 다시 열 때 글자 모양 변경이 문단 끝을 덮지 않는다.
        let keep_terminal_format = previous_position == Some(t.pos)
            && matches!(
                token,
                Token::Mark {
                    begin: false,
                    kind: INSERT,
                    paraend: true,
                    ..
                }
            )
            && matches!(
                tokens.last(),
                Some(Token::Char {
                    paragraph_end: true,
                    ..
                })
            );
        tokens.push(token);
        if keep_terminal_format {
            let end = tokens.len() - 1;
            tokens.swap(end - 1, end);
        }
        previous_position = Some(t.pos);
    }
    // 원래 형광펜 표지와 함께 위치순으로 둔다(같은 자리는 넣은 순서).
    clone.markpen_marks.sort_by_key(|m| m.stream_position(para));
    (clone, tokens)
}

fn kind_name(kind: u8) -> &'static str {
    if kind == INSERT {
        "insert"
    } else {
        debug_assert_eq!(kind, DELETE);
        "delete"
    }
}

fn with_char_change(tag: &str, change: Option<u32>) -> String {
    let base = strip_char_change(tag);
    match change {
        Some(change) => {
            let close = if base.ends_with("/>") { "/>" } else { ">" };
            format!(
                r#"{} charTcId="{change}"{close}"#,
                &base[..base.len() - close.len()]
            )
        }
        None => base,
    }
}

fn strip_char_change(tag: &str) -> String {
    match tag.find(" charTcId=\"") {
        Some(at) => {
            let end = at + 11 + tag[at + 11..].find('"').map_or(0, |e| e + 1);
            format!("{}{}", &tag[..at], &tag[end..])
        }
        None => tag.to_string(),
    }
}

// 여는 태그와 텍스트 감싸개만 나왔으면 아직 글이나 검토 표지를 쓰지 않았다.
fn empty_run_content(run: &str, text_tag: Option<&str>) -> bool {
    let Some((_, content)) = run.split_once('>') else {
        return false;
    };
    let mut rest = content;
    while let Some(after) = rest
        .strip_prefix("<hp:t/>")
        .or_else(|| rest.strip_prefix("<hp:t></hp:t>"))
    {
        rest = after;
    }
    rest.is_empty() || text_tag.is_some_and(|tag| rest == tag)
}

fn contains_only_inline_insert_ends(run: &str) -> bool {
    let Some((_, mut rest)) = run.split_once('>') else {
        return false;
    };
    let mut found = false;
    while !rest.is_empty() {
        if let Some(tail) = rest
            .strip_prefix("<hp:t>")
            .or_else(|| rest.strip_prefix("<hp:t/>"))
            .or_else(|| rest.strip_prefix("</hp:t>"))
        {
            rest = tail;
        } else if let Some((attrs, tail)) = rest
            .strip_prefix("<hp:insertEnd ")
            .and_then(|marker| marker.split_once("/>"))
        {
            if !attrs.ends_with(r#" paraend="0""#) {
                return false;
            }
            found = true;
            rest = tail;
        } else {
            return false;
        }
    }
    found
}

fn set_run_change(out: &mut String, at: usize, change: Option<u32>) {
    if let Some(end) = out[at..].find('>') {
        let range = at..at + end + 1;
        let tag = with_char_change(&out[range.clone()], change);
        out.replace_range(range, &tag);
    }
}

// 숨은 원문을 나간 뒤 다시 연 빈 감싸개가 실제 문단 끝의 모양을 덮지 않게 한다.
fn finish_paragraph_end(out: &mut String, from: usize, ending: Option<(u32, Option<u32>)>) {
    let Some((change, shape)) = ending else {
        return;
    };
    let change = format!(r#" charTcId="{change}""#);
    let shape = shape.map(|id| format!(r#" charPrIDRef="{id}""#));
    let mut end = out.len();
    let mut keep = None;
    while let Some(at) = out[from..end].rfind("<hp:run ") {
        let at = from + at;
        let Some(run) = out[at..end].strip_suffix("</hp:run>") else {
            break;
        };
        let Some((tag, _)) = run.split_once('>') else {
            break;
        };
        let matches = tag.contains(&change);
        let empty = empty_run_content(run, None);
        if matches && shape.as_ref().is_none_or(|shape| tag.contains(shape)) {
            if end == out.len() {
                return;
            }
            if keep.is_none() || !empty {
                keep = Some(end);
            }
        }
        if !empty || (!matches && tag.contains(" charTcId=")) {
            break;
        }
        end = at;
    }
    if let Some(keep) = keep {
        out.truncate(keep);
    }
}

/// 자리표를 실제 이력 요소로 바꾼다.
pub(super) fn resolve<S: crate::storage::Storage>(
    runs: &str,
    tokens: &[Token<'_>],
    source_lines: Option<&[crate::model::paragraph::LineSeg]>,
    vert_start: u32,
    ctx: &mut SerializeContext,
    storage: &S,
) -> Result<(String, String), SerializeError>
where
    S::Error: std::fmt::Display,
{
    let mut out = String::with_capacity(runs.len());
    let mut depth = 0usize;
    // 지금 문단 run 의 여는 태그(자리표 다음에 다시 열 때 쓴다)와 out 안 위치
    let mut run_tag = String::new();
    let mut run_at = 0usize;
    // 지금 문단 run 안의 열린 <hp:t> 여는 태그
    let mut t_tag: Option<String> = None;
    let mut active_char: Option<u32> = None;
    // 같은 위치에서 열고 닫아도 그 빈 run 자체가 글자 모양 변경의 대상이다.
    let mut char_opened_at = None;
    let mut lines = source_lines;
    let mut storage_start = 0;
    let mut ending = None;
    let mut rest = runs;
    while let Some(lt) = rest.find('<') {
        out.push_str(&rest[..lt]);
        rest = &rest[lt..];
        let gt = rest.find('>').map_or(rest.len(), |g| g + 1);
        let tag = &rest[..gt];
        let mut handled = false;
        if tag.starts_with("<hp:run ") || tag.starts_with("<hp:run>") || tag == "<hp:run/>" {
            let self_closing = tag.ends_with("/>");
            if depth == 0 {
                let tag = with_char_change(tag, active_char);
                if !self_closing {
                    run_at = out.len();
                    run_tag = strip_char_change(&tag);
                }
                out.push_str(&tag);
                handled = true;
            }
            if !self_closing {
                depth += 1;
            }
        } else if tag == "</hp:run>" {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                if active_char.is_some()
                    && char_opened_at != Some(run_at)
                    && empty_run_content(&out[run_at..], t_tag.as_deref())
                {
                    set_run_change(&mut out, run_at, None);
                }
                t_tag = None;
            }
        } else if depth == 1 && (tag.starts_with("<hp:t ") || tag == "<hp:t>") {
            t_tag = Some(tag.to_string());
        } else if depth == 1 && tag == "</hp:t>" {
            t_tag = None;
        } else if depth == 1 && tag.starts_with(r#"<hp:markpenBegin color=""#) {
            let value = &tag[r#"<hp:markpenBegin color=""#.len()..];
            if let Some(index) = value
                .strip_prefix(TOKEN)
                .and_then(|v| v.split('"').next())
                .and_then(|v| v.parse::<usize>().ok())
            {
                handled = true;
                let reopen = |out: &mut String, run_at: &mut usize, active: Option<u32>| {
                    *run_at = out.len();
                    out.push_str(&with_char_change(&run_tag, active));
                    if let Some(t) = &t_tag {
                        out.push_str(t);
                    }
                };
                match &tokens[index] {
                    Token::Mark {
                        begin,
                        kind,
                        change,
                        mark,
                        paraend,
                    } => {
                        let name = kind_name(*kind);
                        if *begin {
                            out.push_str(&format!(
                                r#"<hp:{name}Begin Id="{mark}" TcId="{change}"/>"#
                            ));
                        } else {
                            out.push_str(&format!(
                                r#"<hp:{name}End Id="{mark}" TcId="{change}" paraend="{}"/>"#,
                                u8::from(*paraend)
                            ));
                        }
                    }
                    Token::Char {
                        begin,
                        change,
                        shape,
                        paragraph_end,
                    } => {
                        if *paragraph_end {
                            ending = Some((*change, *shape));
                        }
                        let next = begin.then_some(*change);
                        let next_tags = &rest[gt..];
                        let closes_run = next_tags.starts_with("</hp:t></hp:run>")
                            || next_tags.starts_with("</hp:run>");
                        // 앞 글의 모양 변경을 물려받은 run에 삽입 끝 표지만 있으면 글자 모양은 그대로 두고 변경 번호만 뺀다.
                        if !*begin
                            && !*paragraph_end
                            && char_opened_at != Some(run_at)
                            && contains_only_inline_insert_ends(&out[run_at..])
                        {
                            set_run_change(&mut out, run_at, None);
                        }
                        let keep = !empty_run_content(&out[run_at..], t_tag.as_deref())
                            || char_opened_at == Some(run_at);
                        if !keep {
                            set_run_change(&mut out, run_at, next);
                        } else if *begin || !closes_run {
                            // 이미 쓴 앞 글과 삽입·삭제 표지의 서식은 바꾸지 않는다.
                            if t_tag.is_some() {
                                out.push_str("</hp:t>");
                            }
                            out.push_str("</hp:run>");
                            reopen(&mut out, &mut run_at, next);
                        }
                        if let Some(shape) = shape.filter(|_| *begin) {
                            // 같은 글 위치에 서로 다른 빈 run이 있으면 자리표는 다음 글의 run에 모인다.
                            // 입력 파일에 남은 빈 run 자신의 모양을 그 구간에만 쓴다.
                            let open = &out[run_at..];
                            if let Some(start) = open.find(" charPrIDRef=\"") {
                                let start = run_at + start + " charPrIDRef=\"".len();
                                if let Some(end) = out[start..].find('"') {
                                    out.replace_range(start..start + end, &shape.to_string());
                                }
                            }
                        }
                        active_char = next;
                        char_opened_at = begin.then_some(run_at);
                    }
                    Token::Hidden(fragment) => {
                        if t_tag.is_some() {
                            out.push_str("</hp:t>");
                        }
                        out.push_str("</hp:run>");
                        let (fragment_runs, _, _) =
                            super::section::render_paragraph_parts_with_storage(
                                fragment, vert_start, ctx, storage,
                            )?;
                        out.push_str(&fragment_runs);
                        reopen(&mut out, &mut run_at, active_char);
                    }
                    Token::Break(head, change) => {
                        if t_tag.is_some() {
                            out.push_str("</hp:t>");
                        }
                        out.push_str("</hp:run>");
                        finish_paragraph_end(&mut out, storage_start, ending.take());
                        out.push_str(&super::section::tracked_line_array(lines, storage)?);
                        out.push_str("</hp:p>");
                        lines = source_lines.and(
                            head.tracking
                                .as_deref()
                                .map(|t| t.hwpx_source_lines.as_slice()),
                        );
                        let pid = ctx.para_id(head);
                        let sid = ctx.effective_style_id(head.style_id);
                        let mut head = (*head).clone();
                        head.tracking = change.map(|change| {
                            Box::new(ParagraphTracking {
                                items: vec![TrackedAt {
                                    pos: 0,
                                    item: TrackedItem::Begin {
                                        kind: PARA_SHAPE,
                                        change,
                                        mark: 0,
                                    },
                                }],
                                ..Default::default()
                            })
                        });
                        out.push_str(&super::section::render_hp_p_open_with_storage(
                            &head,
                            pid,
                            ctx.effective_para_shape_id(head.para_shape_id),
                            sid,
                            storage,
                        )?);
                        storage_start = out.len();
                        reopen(&mut out, &mut run_at, active_char);
                    }
                }
            }
        }
        if !handled {
            out.push_str(tag);
        }
        rest = &rest[gt..];
    }
    out.push_str(rest);
    finish_paragraph_end(&mut out, storage_start, ending);
    Ok((out, super::section::tracked_line_array(lines, storage)?))
}

#[cfg(test)]
mod empty_format_ranges {
    use std::io::{Cursor, Read};

    fn section(bytes: &[u8]) -> String {
        let mut xml = String::new();
        zip::ZipArchive::new(Cursor::new(bytes))
            .unwrap()
            .by_name("Contents/section0.xml")
            .unwrap()
            .read_to_string(&mut xml)
            .unwrap();
        xml
    }

    #[test]
    fn adjacent_empty_format_runs_keep_their_own_character_shape() {
        let xml = r#"<hs:sec xmlns:hs="urn:sec" xmlns:hp="urn:p"><hp:p>
            <hp:run charPrIDRef="6"><hp:t>앞</hp:t></hp:run>
            <hp:run charPrIDRef="98" charTcId="39"><hp:t/></hp:run>
            <hp:run charPrIDRef="99" charTcId="35"><hp:t/></hp:run>
            <hp:run charPrIDRef="101"><hp:t>뒤</hp:t></hp:run>
        </hp:p></hs:sec>"#;
        let parsed = crate::parser::hwpx::section::parse_hwpx_section(xml).unwrap();
        let (runs, _, _) = super::super::section::render_paragraph_parts(
            &parsed.paragraphs[0],
            0,
            &mut super::SerializeContext::default(),
        );
        let xml = format!(r#"<root xmlns:hp="urn:p">{runs}</root>"#);
        let stored = roxmltree::Document::parse(&xml).unwrap();
        let marked: Vec<_> = stored
            .descendants()
            .filter_map(|run| {
                let id = run.attribute("charTcId")?;
                assert!(run.descendants().all(|n| !n.is_text()));
                Some((id, run.attribute("charPrIDRef").unwrap()))
            })
            .collect();
        assert_eq!(marked, [("39", "98"), ("35", "99")]);
        let text: String = stored
            .descendants()
            .filter(|n| n.is_text())
            .filter_map(|n| n.text())
            .collect();
        assert_eq!(text, "앞뒤");
    }
    #[test]
    fn empty_final_runs_keep_their_format_and_neighboring_changes_in_both_formats() {
        let source = include_bytes!("../../../tests/fixtures/issue5169_tracked_visibility/issue5169_viewtext_changetracking.hwpx");
        let expected = section(source);
        let doc = crate::parser::hwpx::parse_hwpx(source).unwrap();
        let via_hwp = crate::serializer::serialize_document(&doc).unwrap();
        let reopened = crate::parser::parse_hwp(&via_hwp).unwrap();
        fn fields(xml: &str) -> Vec<(usize, String, String)> {
            let doc = roxmltree::Document::parse(xml).unwrap();
            let mut found = vec![];
            for (index, p) in doc
                .descendants()
                .filter(|e| e.has_tag_name(("http://www.hancom.co.kr/hwpml/2011/paragraph", "p")))
                .enumerate()
            {
                for run in p
                    .children()
                    .filter(|e| e.is_element() && e.tag_name().name() == "run")
                {
                    let Some(id) = run.attribute("charTcId") else {
                        continue;
                    };
                    if ["63", "73", "75", "85", "87", "98", "99", "196"].contains(&id) {
                        assert!(!run
                            .descendants()
                            .any(|e| e.is_text() && !e.text().unwrap_or_default().is_empty()));
                        found.push((
                            index,
                            id.to_owned(),
                            run.attribute("charPrIDRef").unwrap().to_owned(),
                        ));
                    }
                }
            }
            found
        }
        fn endings(xml: &str) -> Vec<(usize, String, String)> {
            let doc = roxmltree::Document::parse(xml).unwrap();
            doc.descendants()
                .filter(|n| n.is_element() && n.tag_name().name() == "p")
                .enumerate()
                .filter_map(|(i, p)| {
                    let run = p
                        .children()
                        .rfind(|n| n.is_element() && n.tag_name().name() == "run")?;
                    Some((
                        i,
                        run.attribute("charTcId")?.to_owned(),
                        run.attribute("charPrIDRef")?.to_owned(),
                    ))
                })
                .collect()
        }
        let source_ends = endings(&expected);
        assert_eq!(source_ends.len(), 43);
        let original = fields(&expected);
        assert_eq!(original.len(), 16);
        for (model, from_binary) in [(&doc, false), (&reopened, true)] {
            let saved = section(&super::super::serialize_hwpx(model).unwrap());
            assert_eq!(fields(&saved), original);
            if from_binary {
                // 원본 이력과 CR을 단독으로 지운 기록이 겹친 이 문단은 한글도 끝 모양 링크를 쓰지 않는다.
                let saved_ends = endings(&saved);
                for end in source_ends.iter().filter(|end| end.0 != 35) {
                    assert!(
                        saved_ends.contains(end),
                        "문단 끝 서식을 잃었습니다: {end:?}"
                    );
                }
            } else {
                assert_eq!(endings(&saved), source_ends);
            }
            for tag in ["insertBegin", "insertEnd", "deleteBegin", "deleteEnd"] {
                let tag = format!("<hp:{tag} ");
                assert_eq!(saved.matches(&tag).count(), expected.matches(&tag).count());
            }
        }
    }

    #[test]
    fn unedited_hwpx_keeps_a_character_change_reviewable_across_an_insert_end() {
        use crate::document_core::DocumentCore;

        let source = include_bytes!(
            "../../../tests/fixtures/issue5169_tracked_visibility/issue5169_viewtext_changetracking.hwpx"
        );
        let original = DocumentCore::from_bytes(source).unwrap();
        let text = |doc: &DocumentCore| {
            doc.document().sections[0]
                .paragraphs
                .iter()
                .map(|p| p.text.clone())
                .collect::<Vec<_>>()
        };
        let expected = text(&original);
        assert_eq!(expected.len(), 99);
        let review = original.format_change_review_json(39).unwrap();
        let converted = original.export_hwpx_native().unwrap();
        let xml = section(&converted);
        let section = roxmltree::Document::parse(&xml).unwrap();
        let mark = section
            .descendants()
            .find(|node| {
                node.is_element()
                    && node.tag_name().name() == "insertEnd"
                    && node.attribute("Id") == Some("60")
                    && node.attribute("TcId") == Some("43")
            })
            .unwrap();
        let run = mark
            .ancestors()
            .find(|node| node.is_element() && node.tag_name().name() == "run")
            .unwrap();
        assert_eq!(run.attribute("charPrIDRef"), Some("99"));
        assert_eq!(run.attribute("charTcId"), None);
        for accept in [true, false] {
            let mut reopened = DocumentCore::from_bytes(&converted).unwrap();
            assert_eq!(reopened.format_change_review_json(39).unwrap(), review);
            reopened.decide_text_change(39, accept).unwrap();
            assert_eq!(text(&reopened), expected);
        }
    }

    #[test]
    fn rejected_character_change_restores_the_end_shape_after_hwp_roundtrip() {
        use crate::document_core::DocumentCore;

        let source = include_bytes!(
            "../../../tests/fixtures/issue5169_tracked_visibility/issue5169_viewtext_changetracking.hwpx"
        );
        let original = DocumentCore::from_bytes(source).unwrap();
        let binary = original.export_hwp_native().unwrap();
        let reopened = DocumentCore::from_bytes(&binary).unwrap();
        let converted = reopened.export_hwpx_native().unwrap();
        let cases = [
            (100, &[41, 52][..], 122),
            (40, &[49][..], 112),
            (104, &[45][..], 125),
            (49, &[51][..], 127),
            (144, &[59][..], 116),
        ];
        for (id, paragraphs, expected) in cases {
            let mut reviewed = DocumentCore::from_bytes(&converted).unwrap();
            reviewed.decide_text_change(id, false).unwrap();
            for &paragraph in paragraphs {
                let p = &reviewed.document().sections[0].paragraphs[paragraph];
                assert_eq!(
                    p.char_shape_id_at(p.char_offsets.len()),
                    Some(expected),
                    "{id}, {paragraph}"
                );
            }
        }
    }
}
