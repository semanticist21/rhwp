//! 관계형: 같은 글자 자리에 여러 개체가 있는 문단·셀 경계 삭제.
//! 기준(한/글): 문단 경계나 선택 삭제는 늘 된다. 범위 안에 놓인 개체만 함께 지우고, 같은 자리의
//! 개체는 저장 순서로 줄을 세워 범위 밖 개체를 그 순서대로 남긴다. 필드·범위 태그·형광펜은
//! 줄거나 옮겨지며, 되돌리기와 HWP·HWPX 저장 뒤 다시 열기에서도 같다.
#![cfg(not(target_arch = "wasm32"))]
use rhwp::document_core::DocumentCore;
use rhwp::model::control::{Control, FormObject, FormType};
use rhwp::model::paragraph::{MarkpenMark, Paragraph, RangeTag};
use rhwp::model::shape::TextWrap;

const PNG: &[u8] = include_bytes!("../../assets/logo/logo-16.png");
/// 노란 형광펜(종류 2, 하위 24비트 BGR).
const MARKPEN: u32 = 0x0200_FFFF;

#[derive(Clone, Copy)]
enum Obj {
    FloatTable,
    FloatPicture,
    InlinePicture,
    FloatShape,
    InlineForm,
}

struct Templates {
    picture: Control,
    shape: Control,
    table: Control,
    host: Paragraph,
    first: Paragraph,
}

fn templates(core: &mut DocumentCore) -> Templates {
    let first = core.document().sections[0].paragraphs[0].clone();
    let find = |core: &DocumentCore, pick: fn(&Control) -> bool| {
        core.document().sections[0]
            .paragraphs
            .iter()
            .find_map(|p| {
                p.controls
                    .iter()
                    .find(|c| pick(c))
                    .map(|c| (c.clone(), p.clone()))
            })
            .unwrap()
    };
    core.insert_picture_native(0, 0, 0, &[], PNG, 1200, 1400, 16, 16, "png", "", None, None)
        .unwrap();
    let (picture, _) = find(core, |c| matches!(c, Control::Picture(_)));
    core.create_shape_control_native(
        0,
        0,
        0,
        2400,
        1200,
        0,
        0,
        false,
        "Square",
        "rectangle",
        false,
        false,
        &[],
    )
    .unwrap();
    let (shape, _) = find(core, |c| matches!(c, Control::Shape(_)));
    core.create_table_native(0, 0, 0, 1, 2).unwrap();
    let (table, host) = find(core, |c| matches!(c, Control::Table(_)));
    Templates {
        picture,
        shape,
        table,
        host,
        first,
    }
}

fn object(t: &Templates, kind: Obj, name: &str) -> Control {
    let mut control = match kind {
        Obj::FloatTable => t.table.clone(),
        Obj::FloatPicture | Obj::InlinePicture => t.picture.clone(),
        Obj::FloatShape => t.shape.clone(),
        Obj::InlineForm => {
            let mut form = FormObject {
                form_type: FormType::CheckBox,
                name: name.into(),
                caption: name.into(),
                enabled: true,
                width: 4252,
                height: 992,
                ..Default::default()
            };
            form.common.width = form.width;
            form.common.height = form.height;
            form.common.treat_as_char = true;
            return Control::Form(Box::new(form));
        }
    };
    let common = match &mut control {
        Control::Table(table) => &mut table.common,
        Control::Picture(picture) => &mut picture.common,
        Control::Shape(shape) => shape.common_mut(),
        _ => unreachable!(),
    };
    common.description = name.into();
    common.treat_as_char = matches!(kind, Obj::InlinePicture);
    if !common.treat_as_char {
        common.text_wrap = TextWrap::Square;
    }
    control
}

/// 글자 자리 `at`의 갭에 개체를 저장 순서대로 끼운 문단.
fn paragraph(t: &Templates, text: &str, items: &[(usize, Obj, &str)]) -> Paragraph {
    let mut p = Paragraph::new_empty_like(&t.first);
    let mut unit = 0u32;
    let mut items = items.iter().peekable();
    for (i, ch) in text.chars().enumerate() {
        while let Some((_, kind, name)) = items.next_if(|(at, _, _)| *at == i) {
            p.controls.push(object(t, *kind, name));
            unit += 8;
        }
        p.char_offsets.push(unit);
        unit += ch.len_utf16() as u32;
    }
    for (_, kind, name) in items {
        p.controls.push(object(t, *kind, name));
        unit += 8;
    }
    p.text = text.into();
    p.char_count = unit + 1;
    p.has_para_text = true;
    p.align_ctrl_data_records();
    p
}

/// 문단 0은 구역 정의만 둔 빈 문단이고, 시험 문단은 1·2다. `in_cell`이면 두 문단을 문단 1의
/// 표 첫 칸에 넣는다.
fn document(
    first: &str,
    second: &str,
    items: &[(usize, Obj, &str)],
    in_cell: bool,
) -> DocumentCore {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    let t = templates(&mut core);
    let mut doc = core.document().clone();
    let paragraphs = vec![paragraph(&t, first, &[]), paragraph(&t, second, items)];
    let mut body = vec![t.first.clone()];
    if in_cell {
        let Control::Table(mut table) = t.table.clone() else {
            unreachable!()
        };
        table.cells[0].paragraphs = paragraphs;
        let mut host = t.host.clone();
        host.controls = vec![Control::Table(table)];
        body.push(host);
        body.push(Paragraph::new_empty_like(&t.first));
    } else {
        body.extend(paragraphs);
    }
    doc.sections[0].paragraphs = body;
    doc.sections[0].raw_stream = None;
    core.set_document(doc);
    core
}

fn cell_paragraphs(core: &DocumentCore) -> &[Paragraph] {
    let Control::Table(table) = &core.document().sections[0].paragraphs[1].controls[0] else {
        panic!("표 문단")
    };
    &table.cells[0].paragraphs
}

fn label(control: &Control) -> String {
    match control {
        Control::Table(_) => "표".into(),
        Control::Picture(p) => format!("그림:{}", p.common.description),
        Control::Shape(s) => format!("도형:{}", s.common().description),
        Control::Form(f) => format!("양식:{}", f.name),
        Control::Field(_) => "필드".into(),
        other => format!("{other:?}").chars().take(12).collect(),
    }
}

/// 형광펜·범위 태그가 덮은 글자. 형광펜 표지가 있으면(HWPX) 그것을, 없으면 범위 태그를 본다.
fn highlighted(p: &Paragraph) -> String {
    let chars: Vec<char> = p.text.chars().collect();
    let mut covered = vec![false; chars.len()];
    if p.markpen_marks.is_empty() {
        for tag in &p.range_tags {
            for (i, &offset) in p.char_offsets.iter().enumerate() {
                covered[i] |= tag.start <= offset && offset < tag.end;
            }
        }
    } else {
        let mut from = None;
        for mark in &p.markpen_marks {
            match (&mark.color, from) {
                (Some(_), _) => from = Some(mark.char_idx),
                (None, Some(start)) => {
                    for c in covered.iter_mut().take(mark.char_idx).skip(start) {
                        *c = true;
                    }
                    from = None;
                }
                (None, None) => {}
            }
        }
    }
    chars
        .iter()
        .zip(covered)
        .filter_map(|(c, on)| on.then_some(*c))
        .collect()
}

/// (글, [(개체, 글자 자리)], 형광펜 글자) 문단 목록과 (값, 시작, 끝) 필드 목록.
type Summary = (
    Vec<(String, Vec<(String, usize)>, String)>,
    Vec<(String, u64, u64)>,
);

fn summarize(core: &DocumentCore, in_cell: bool) -> Summary {
    let paragraphs = if in_cell {
        cell_paragraphs(core)
    } else {
        &core.document().sections[0].paragraphs[1..]
    };
    let paragraphs = paragraphs
        .iter()
        .map(|p| {
            let positions = p.control_text_positions();
            let controls = p
                .controls
                .iter()
                .enumerate()
                .filter(|(_, c)| !matches!(c, Control::Field(_)))
                .map(|(i, c)| (label(c), positions[i]))
                .collect();
            (p.text.clone(), controls, highlighted(p))
        })
        .collect();
    let fields: Vec<serde_json::Value> = serde_json::from_str(&core.get_field_list_json()).unwrap();
    let fields = fields
        .iter()
        .map(|f| {
            (
                f["value"].as_str().unwrap().to_owned(),
                f["startCharIdx"].as_u64().unwrap(),
                f["endCharIdx"].as_u64().unwrap(),
            )
        })
        .collect();
    (paragraphs, fields)
}

#[derive(Clone, Copy, Debug)]
enum Op {
    /// 다음 문단 처음의 Backspace(앱: 문단 합치기).
    Backspace,
    /// 앞 문단 끝의 Delete. 본문은 문단 나누기만 덮는 범위 삭제, 셀은 셀 범위 삭제로 지운다.
    DeleteAtEnd,
    /// (앞 문단 자리, 다음 문단 자리) 선택 삭제. 본문은 캐럿(논리) 자리, 셀은 글자 자리다.
    Select(usize, usize),
    /// 다음 문단 안 (시작, 끝) 캐럿 자리 삭제. 개체 칸 하나를 지우는 Backspace다.
    Within(usize, usize),
}

type Expected<'a> = (
    &'a str,
    &'a [(&'a str, usize)],
    &'a str,
    &'a [(&'a str, u64, u64)],
);

fn run(build: &dyn Fn() -> DocumentCore, in_cell: bool, op: Op, expected: Expected) {
    let mut core = build();
    let before = summarize(&core, in_cell);
    let first_len = before.0[0].0.chars().count();
    let snapshot = core.save_snapshot_native();
    let fragment = match op {
        _ if in_cell => None,
        Op::Backspace => None,
        Op::Within(..) => Some(core.capture_delete_range_native(0, 2, 2).unwrap()),
        _ => Some(core.capture_delete_range_native(0, 1, 2).unwrap()),
    };
    let result = match (op, in_cell) {
        (Op::Backspace, false) => core.merge_paragraph_native(0, 2),
        (Op::Backspace, true) => core.merge_paragraph_in_cell_native(0, 1, 0, 0, 1),
        (Op::DeleteAtEnd, false) => core.delete_range_logical_native(0, 1, first_len, 2, 0),
        (Op::DeleteAtEnd, true) => core.delete_range_native(0, 0, first_len, 1, 0, Some((1, 0, 0))),
        (Op::Select(from, to), false) => core.delete_range_logical_native(0, 1, from, 2, to),
        (Op::Select(from, to), true) => {
            core.delete_range_native(0, 0, from, 1, to, Some((1, 0, 0)))
        }
        (Op::Within(from, to), false) => core.delete_range_logical_native(0, 2, from, 2, to),
        (Op::Within(from, to), true) => {
            core.delete_range_native(0, 1, from, 1, to, Some((1, 0, 0)))
        }
    };
    result.unwrap_or_else(|e| panic!("{op:?}: {e}"));
    let (text, controls, marked, fields) = expected;
    let want_paragraph = (
        text.to_owned(),
        controls
            .iter()
            .map(|(n, at)| (n.to_string(), *at))
            .collect::<Vec<_>>(),
        marked.to_owned(),
    );
    let want_fields: Vec<_> = fields
        .iter()
        .map(|(v, s, e)| (v.to_string(), *s, *e))
        .collect();
    let after = summarize(&core, in_cell);
    let joined = if matches!(op, Op::Within(..)) {
        // 같은 문단 안 삭제는 앞 문단을 그대로 둔다.
        assert_eq!(after.0.len(), 2, "{op:?}");
        assert_eq!(after.0[0], before.0[0], "{op:?}");
        &after.0[1]
    } else {
        assert_eq!(after.0.len(), 1, "{op:?}: 두 문단이 하나로 합쳐진다");
        &after.0[0]
    };
    assert_eq!(joined, &want_paragraph, "{op:?}");
    assert_eq!(after.1, want_fields, "{op:?} 필드");
    for (format, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(
            summarize(&reopened, in_cell),
            after,
            "{op:?} {format} 다시 열기"
        );
    }
    // 앱과 같은 되돌리기: 본문 범위 삭제는 조각, 문단 합치기는 같은 이음매 나누기, 셀은 스냅숏.
    match (op, fragment) {
        (_, Some(fragment)) => {
            core.restore_delete_fragment_native(fragment).unwrap();
        }
        (Op::Backspace, None) if !in_cell => {
            core.split_paragraph_native(0, 1, first_len, None).unwrap();
        }
        _ => {
            core.restore_snapshot_native(snapshot).unwrap();
        }
    }
    assert_eq!(summarize(&core, in_cell), before, "{op:?} 되돌리기");
}

#[test]
fn floating_table_and_picture_at_one_position() {
    let items = [(1, Obj::FloatTable, "표"), (1, Obj::FloatPicture, "그림")];
    let build = || document("가나", "다라마", &items, false);
    let both: &[(&str, usize)] = &[("표", 3), ("그림:그림", 3)];
    run(&build, false, Op::Backspace, ("가나다라마", both, "", &[]));
    run(
        &build,
        false,
        Op::DeleteAtEnd,
        ("가나다라마", both, "", &[]),
    );
    // 개체의 글자(`라`)까지 고르면 같은 자리의 두 개체를 함께 지운다.
    run(&build, false, Op::Select(1, 2), ("가마", &[], "", &[]));
    // `다`까지만 고르면 개체는 남아 앞 문단으로 저장 순서대로 옮겨진다.
    let kept: &[(&str, usize)] = &[("표", 1), ("그림:그림", 1)];
    run(&build, false, Op::Select(1, 1), ("가라마", kept, "", &[]));
}

#[test]
fn floating_shape_between_inline_pictures() {
    // 저장 순서: 글자처럼 취급한 앞 그림, 떠 있는 도형, 글자처럼 취급한 뒤 그림. 캐럿 자리는
    // 다(0) 앞그림(1) 뒷그림(2) 라(3) 마(4).
    let items = [
        (1, Obj::InlinePicture, "앞"),
        (1, Obj::FloatShape, "도형"),
        (1, Obj::InlinePicture, "뒤"),
    ];
    let build = || document("가나", "다라마", &items, false);
    let all: &[(&str, usize)] = &[("그림:앞", 3), ("도형:도형", 3), ("그림:뒤", 3)];
    run(&build, false, Op::Backspace, ("가나다라마", all, "", &[]));
    run(&build, false, Op::DeleteAtEnd, ("가나다라마", all, "", &[]));
    // 앞 그림 칸만 지우면 도형은 앞 그림 뒤에 있으므로 남는다.
    let rest: &[(&str, usize)] = &[("도형:도형", 1), ("그림:뒤", 1)];
    run(&build, false, Op::Within(1, 2), ("다라마", rest, "", &[]));
    // 뒤 그림 칸 범위(앞 그림 뒤 ~ 뒤 그림 뒤)에는 저장 순서상 도형도 든다. 복사와 같은 경계다.
    run(
        &build,
        false,
        Op::Within(2, 3),
        ("다라마", &[("그림:앞", 1)], "", &[]),
    );
    run(&build, false, Op::Select(1, 2), ("가라마", rest, "", &[]));
    run(&build, false, Op::Select(1, 4), ("가마", &[], "", &[]));
}

#[test]
fn inline_form_next_to_floating_table() {
    // 캐럿 자리: 다(0) 양식(1) 라(2) 마(3). 떠 있는 표는 양식 뒤에 저장된다.
    let items = [(1, Obj::InlineForm, "양식"), (1, Obj::FloatTable, "표")];
    let build = || document("가나", "다라마", &items, false);
    let both: &[(&str, usize)] = &[("양식:양식", 3), ("표", 3)];
    run(&build, false, Op::Backspace, ("가나다라마", both, "", &[]));
    run(
        &build,
        false,
        Op::DeleteAtEnd,
        ("가나다라마", both, "", &[]),
    );
    run(
        &build,
        false,
        Op::Within(1, 2),
        ("다라마", &[("표", 1)], "", &[]),
    );
    run(
        &build,
        false,
        Op::Select(1, 2),
        ("가라마", &[("표", 1)], "", &[]),
    );
    run(&build, false, Op::Select(1, 3), ("가마", &[], "", &[]));
}

fn cell_with_field() -> DocumentCore {
    let items = [(1, Obj::FloatTable, "표"), (1, Obj::FloatPicture, "그림")];
    let mut core = document("가나", "다라마", &items, true);
    let json = core
        .insert_click_here_field_at_in_cell(0, 1, 0, 0, 1, 2, false, "안내", "", "이름", true)
        .unwrap();
    let v: serde_json::Value = serde_json::from_str(&json).unwrap();
    core.set_field_value_by_id(v["fieldId"].as_u64().unwrap() as u32, "값")
        .unwrap();
    core.clear_active_field();
    core
}

#[test]
fn cell_boundary_with_a_field_and_two_objects() {
    assert_eq!(
        summarize(&cell_with_field(), true).1,
        vec![("값".to_owned(), 2, 3)]
    );
    let both: &[(&str, usize)] = &[("표", 3), ("그림:그림", 3)];
    let moved: &[(&str, u64, u64)] = &[("값", 4, 5)];
    run(
        &cell_with_field,
        true,
        Op::Backspace,
        ("가나다라값마", both, "", moved),
    );
    run(
        &cell_with_field,
        true,
        Op::DeleteAtEnd,
        ("가나다라값마", both, "", moved),
    );
    run(
        &cell_with_field,
        true,
        Op::Select(1, 2),
        ("가값마", &[], "", &[("값", 1, 2)]),
    );
    let kept: &[(&str, usize)] = &[("표", 1), ("그림:그림", 1)];
    run(
        &cell_with_field,
        true,
        Op::Select(1, 1),
        ("가라값마", kept, "", &[("값", 2, 3)]),
    );
    run(
        &cell_with_field,
        true,
        Op::Within(0, 2),
        ("값마", &[], "", &[("값", 0, 1)]),
    );
}

/// 앞 문단 `나`와 다음 문단 `라마`에 형광펜(범위 태그 또는 HWPX 형광펜 표지)을 칠한다.
fn marked(in_cell: bool, hwpx: bool) -> DocumentCore {
    let items = [(1, Obj::FloatTable, "표"), (1, Obj::InlinePicture, "그림")];
    let mut core = document("가나", "다라마", &items, in_cell);
    let mut doc = core.document().clone();
    let paragraphs = if in_cell {
        let Control::Table(table) = &mut doc.sections[0].paragraphs[1].controls[0] else {
            unreachable!()
        };
        &mut table.cells[0].paragraphs[..]
    } else {
        &mut doc.sections[0].paragraphs[1..]
    };
    for (p, (from, to)) in paragraphs.iter_mut().zip([(1, 2), (1, 3)]) {
        let end = p.char_offsets.get(to).copied().unwrap_or(p.char_count - 1);
        let start = p.char_offsets[from];
        if hwpx {
            p.markpen_marks = vec![
                MarkpenMark {
                    char_idx: from,
                    color: Some("#FFFF00".into()),
                    utf16_pos: Some(start),
                },
                MarkpenMark {
                    char_idx: to,
                    color: None,
                    utf16_pos: Some(end),
                },
            ];
        } else {
            p.range_tags = vec![RangeTag {
                start,
                end,
                tag: MARKPEN,
            }];
        }
    }
    core.set_document(doc);
    let bytes = if hwpx {
        core.export_hwpx_native().unwrap()
    } else {
        core.export_hwp_native().unwrap()
    };
    let reopened = DocumentCore::from_bytes(&bytes).unwrap();
    let summary = summarize(&reopened, in_cell);
    assert_eq!(
        (summary.0[0].2.as_str(), summary.0[1].2.as_str()),
        ("나", "라마")
    );
    reopened
}

#[test]
fn paragraphs_with_range_tags_or_markpen() {
    for in_cell in [false, true] {
        for hwpx in [false, true] {
            let build = || marked(in_cell, hwpx);
            let both: &[(&str, usize)] = &[("표", 3), ("그림:그림", 3)];
            run(
                &build,
                in_cell,
                Op::Backspace,
                ("가나다라마", both, "나라마", &[]),
            );
            run(
                &build,
                in_cell,
                Op::DeleteAtEnd,
                ("가나다라마", both, "나라마", &[]),
            );
            if in_cell {
                // 셀은 글자 자리로 지운다. `나`부터 `라` 앞까지: 같은 자리 두 개체는 범위 끝에 있어 남는다.
                let kept: &[(&str, usize)] = &[("표", 1), ("그림:그림", 1)];
                run(
                    &build,
                    true,
                    Op::Select(1, 1),
                    ("가라마", kept, "라마", &[]),
                );
                run(&build, true, Op::Select(1, 2), ("가마", &[], "마", &[]));
            } else {
                // 그림 칸 하나만 지우면 앞에 저장된 떠 있는 표도 범위 안이다(캐럿 다(0) 그림(1) 라(2)).
                run(
                    &build,
                    false,
                    Op::Within(1, 2),
                    ("다라마", &[], "라마", &[]),
                );
                let kept: &[(&str, usize)] = &[("표", 1), ("그림:그림", 1)];
                run(
                    &build,
                    false,
                    Op::Select(1, 1),
                    ("가라마", kept, "라마", &[]),
                );
                run(&build, false, Op::Select(1, 3), ("가마", &[], "마", &[]));
            }
        }
    }
}
