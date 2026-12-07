//! 관계형 회귀: 떠 있는 그림은 앵커가 놓인 줄 위끝에 걸리고, 글은 그림을 비켜난다.
//! 한/글 12.30이 저장한 문서를 그대로 열었을 때와 저장 줄을 모두 지우고 열었을 때, 표 칸·글상자의 글줄이
//! 한/글 줄 자리(HWPUNIT)에 놓이고 그림이 글을 덮지 않는지 본다. 고정 rhwp는 문단 첫 줄이 아닌 줄에 걸린
//! 그림과 글이 있는 문단의 자리차지 그림을 글 위에 그렸다.
//! 주석 갱신: 2026-12-05 KST(+09:00).
#![cfg(not(target_arch = "wasm32"))]

use std::io::{Cursor, Read, Write};

use rhwp::document_core::DocumentCore;
use serde_json::Value;

const FIXTURES: [&[u8]; 3] = [
    include_bytes!("../fixtures/float_anchor_line/hancom-cell-offsets.hwpx"),
    include_bytes!("../fixtures/float_anchor_line/hancom-cell-and-box.hwpx"),
    include_bytes!("../fixtures/float_anchor_line/hancom-topbottom.hwpx"),
];
const SECTION: &str = "Contents/section0.xml";
/// 글자 높이. 줄 간격은 그림과 겹쳐도 된다.
const INK: i32 = 1000;

/// 한/글이 저장한 한 그릇(표 칸·글상자): 바깥 문단 번호, 제목, 문단마다 줄 (문단, 왼끝, 위끝).
struct Area {
    para: usize,
    title: String,
    rows: Vec<(i64, i32, i32)>,
}

fn section_xml(bytes: &[u8]) -> String {
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    let mut xml = String::new();
    archive
        .by_name(SECTION)
        .expect("구역")
        .read_to_string(&mut xml)
        .expect("UTF-8");
    xml
}

/// 저장 줄이 없는 같은 문서.
fn without_stored_lines(bytes: &[u8]) -> Vec<u8> {
    let mut xml = section_xml(bytes);
    while let Some(start) = xml.find("<hp:linesegarray>") {
        const END: &str = "</hp:linesegarray>";
        let end = xml[start..].find(END).expect("줄 목록 끝") + start + END.len();
        xml.replace_range(start..end, "");
    }
    let mut archive = zip::ZipArchive::new(Cursor::new(bytes)).expect("zip");
    let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
    for index in 0..archive.len() {
        let mut entry = archive.by_index(index).expect("항목");
        let name = entry.name().expect("이름").to_string();
        let mut data = Vec::new();
        entry.read_to_end(&mut data).expect("읽기");
        if name == SECTION {
            data = xml.clone().into_bytes();
        }
        out.start_file(name, zip::write::SimpleFileOptions::default())
            .expect("쓰기");
        out.write_all(&data).expect("쓰기");
    }
    out.finish().expect("zip").into_inner()
}

fn hancom_areas(bytes: &[u8]) -> Vec<Area> {
    let xml = section_xml(bytes);
    let doc = roxmltree::Document::parse(&xml).expect("XML");
    let named = |node: roxmltree::Node, name: &str| node.tag_name().name() == name;
    let paragraphs: Vec<_> = doc
        .root_element()
        .children()
        .filter(|node| named(*node, "p"))
        .collect();
    let text = |node: roxmltree::Node| -> String {
        node.descendants()
            .filter(|n| named(*n, "t"))
            .filter_map(|n| n.text())
            .collect()
    };
    let number = |node: roxmltree::Node, name: &str| -> i32 {
        node.attribute(name)
            .and_then(|v| v.parse().ok())
            .expect(name)
    };
    (1..paragraphs.len())
        .filter_map(|para| {
            let list = paragraphs[para]
                .descendants()
                .find(|n| named(*n, "subList"))?;
            let inner: Vec<_> = list.children().filter(|n| named(*n, "p")).collect();
            // 글 없는 그림 문단은 칸 세로 정렬을 따르는 다른 규칙이다.
            let hosts_text = inner
                .iter()
                .any(|p| p.descendants().any(|n| named(n, "pic")) && !text(*p).trim().is_empty());
            let rows = inner
                .iter()
                .enumerate()
                .flat_map(|(index, p)| {
                    p.descendants()
                        .filter(|n| named(*n, "lineseg"))
                        .map(move |seg| {
                            (index as i64, number(seg, "horzpos"), number(seg, "vertpos"))
                        })
                })
                .collect();
            hosts_text.then(|| Area {
                para,
                title: text(paragraphs[para - 1]),
                rows,
            })
        })
        .collect()
}

fn hu(value: &Value, key: &str) -> i32 {
    (value[key].as_f64().expect(key) * 75.0).round() as i32
}

/// 바깥 문단 `para`의 그릇 안 글줄 (문단, x, y)과 그림 (x, y, 너비, 높이).
fn drawn(doc: &DocumentCore, para: usize) -> (Vec<(i64, i32, i32)>, (i32, i32, i32, i32)) {
    let (mut rows, mut picture) = (Vec::<(i64, i32, i32)>::new(), None);
    for page in 0..doc.page_count() {
        let parse = |json: String| serde_json::from_str::<Value>(&json).expect("JSON");
        let text = parse(doc.get_page_text_layout_native(page).expect("글 배치"));
        for run in text["runs"].as_array().expect("글") {
            if run["parentParaIdx"] == para && run["cellParaIdx"].is_i64() {
                let row = (
                    run["cellParaIdx"].as_i64().expect("문단"),
                    hu(run, "x"),
                    hu(run, "y"),
                );
                if rows.last().is_none_or(|last| last.2 != row.2) {
                    rows.push(row);
                }
            }
        }
        let layout = parse(doc.get_page_control_layout_native(page).expect("개체 배치"));
        for control in layout["controls"].as_array().expect("개체") {
            let owner = control.get("parentParaIdx").unwrap_or(&control["paraIdx"]);
            if control["type"] == "image" && owner == para {
                picture = Some((
                    hu(control, "x"),
                    hu(control, "y"),
                    hu(control, "w"),
                    hu(control, "h"),
                ));
            }
        }
    }
    (rows, picture.expect("그림"))
}

fn check(doc: &DocumentCore, area: &Area, how: &str) -> Result<(), String> {
    let (rows, (x, y, width, height)) = drawn(doc, area.para);
    let fail = |why: &str| {
        Err(format!(
            "{how} {}: {why}\n  한컴 {:?}\n  결과 {rows:?}\n  그림 {:?}",
            area.title,
            area.rows,
            (x, y, width, height)
        ))
    };
    // 세로 정렬과 그릇 여백은 첫 줄 자리로 맞춘다.
    let (Some(first), Some(want)) = (rows.first(), area.rows.first()) else {
        return fail("줄이 없다");
    };
    let (left, top) = (first.1 - want.1, first.2 - want.2);
    let close = |a: i32, b: i32| (a - b).abs() <= 25;
    if rows.len() != area.rows.len()
        || rows.iter().zip(&area.rows).any(|(got, want)| {
            got.0 != want.0 || !close(got.1 - left, want.1) || !close(got.2 - top, want.2)
        })
    {
        return fail("줄 자리가 다르다");
    }
    if !close(x, left) {
        return fail("그림이 왼끝에 있지 않다");
    }
    // 옆으로 비켜난 줄만 그림과 나란하다.
    let beside = |row: &(i64, i32, i32)| row.2 + 25 < y + height && y + 25 < row.2 + INK;
    if rows
        .iter()
        .any(|row| beside(row) != (row.1 - left > 0) || (beside(row) && row.1 + 25 < x + width))
    {
        return fail("그림이 글을 덮거나 글과 떨어졌다");
    }
    // 옆 글이 없는 그림은 바로 아래 줄을 민다.
    if !rows.iter().any(beside) && !rows.iter().any(|row| close(row.2, y + height)) {
        return fail("그림 아래에 붙은 줄이 없다");
    }
    Ok(())
}

#[test]
fn a_floating_picture_hangs_on_its_anchor_line_in_cells_and_text_boxes() {
    let mut failures = Vec::new();
    let mut checked = 0;
    for bytes in FIXTURES {
        let stored = DocumentCore::from_bytes(bytes).expect("한컴 저장본");
        let computed =
            DocumentCore::from_bytes(&without_stored_lines(bytes)).expect("저장 줄 없음");
        for area in hancom_areas(bytes) {
            for (doc, how) in [(&stored, "저장 줄"), (&computed, "새 줄")] {
                failures.extend(check(doc, &area, how).err());
                checked += 1;
            }
        }
    }
    assert!(checked > 100, "견본 {checked}");
    assert!(
        failures.is_empty(),
        "{}\n{}",
        failures.len(),
        failures.join("\n")
    );
}

/// 한/글은 떠 있는 그림이 걸린 자리에 친 글을 앵커 뒤에 둔다. 앞에 두면 줄이 늘 때 그림이 따라 내려간다.
#[test]
fn text_typed_at_a_floating_picture_goes_after_its_anchor() {
    const PNG: &[u8] = include_bytes!("../fixtures/float_anchor_line/dot.png");
    let anchor = |doc: &DocumentCore| {
        let para = &doc.document().sections[0].paragraphs[0];
        let at = para
            .controls
            .iter()
            .position(|control| matches!(control, rhwp::model::control::Control::Picture(_)))
            .expect("그림");
        (para.text.clone(), para.control_text_positions()[at])
    };
    for offset in [0, 3, 6] {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().expect("새 문서");
        doc.insert_text_native(0, 0, 0, "가나다라마바").expect("글");
        doc.insert_picture_native(
            0,
            0,
            offset,
            &[],
            PNG,
            6000,
            4800,
            1,
            1,
            "png",
            "그림",
            None,
            None,
        )
        .expect("그림 넣기");
        let long = "칸".repeat(110);
        doc.insert_text_native(0, 0, offset, &long).expect("입력");
        assert_eq!(anchor(&doc).1, offset, "{offset}번 자리에 친 글");

        // 조합 중인 글자를 바꿔도 앵커는 글 앞에 남는다.
        doc.replace_body_text_local_native(0, 0, offset, 1, "감")
            .expect("조합");
        assert_eq!(anchor(&doc).1, offset, "{offset}번 자리 조합");
        doc.delete_text_native(0, 0, offset, 110).expect("지우기");
        assert_eq!(anchor(&doc), ("가나다라마바".into(), offset));

        // 앵커 바로 앞 글자를 바꾼 글은 앵커 앞에 남는다.
        if offset > 0 {
            doc.replace_body_text_local_native(0, 0, offset - 1, 1, "둘둘")
                .expect("바꾸기");
            assert_eq!(anchor(&doc).1, offset + 1, "{offset}번 앞 글자");
        }
    }
}

/// 본문에 넣은 그림도 앵커 줄에 걸리고, 글을 한꺼번에 넣거나 저장했다 다시 열어도 글을 덮지 않는다.
#[test]
fn a_body_picture_stays_on_its_anchor_line_while_typing_and_after_reopening() {
    const PNG: &[u8] = include_bytes!("../fixtures/float_anchor_line/dot.png");
    const PITCH: i32 = 1600;
    let mut failures = Vec::new();
    // 한 줄은 43자, 그림 옆 줄은 37자다.
    for (wrap, before, typed, anchor_line, want) in [
        ("Square", 0, 110, 0, vec![(6000, 0), (6000, 1), (6000, 2)]),
        ("Square", 45, 45, 1, vec![(0, 0), (6000, 1), (6000, 2)]),
        ("TopAndBottom", 0, 110, 0, vec![(0, 3), (0, 4), (0, 5)]),
        ("TopAndBottom", 45, 45, 1, vec![(0, 0), (0, 4), (0, 5)]),
    ] {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().expect("새 문서");
        doc.insert_text_native(0, 0, 0, &"앞".repeat(before))
            .expect("앞 글");
        let inserted: Value = serde_json::from_str(
            &doc.insert_picture_native(
                0,
                0,
                before,
                &[],
                PNG,
                6000,
                4800,
                1,
                1,
                "png",
                "그림",
                None,
                None,
            )
            .expect("그림 넣기"),
        )
        .expect("JSON");
        let control = inserted["controlIdx"].as_u64().expect("개체 번호") as usize;
        doc.set_picture_properties_native(
            0,
            0,
            control,
            &format!(
                r#"{{"treatAsChar":false,"textWrap":"{wrap}","vertRelTo":"Para","horzRelTo":"Para","vertOffset":0,"horzOffset":0}}"#
            ),
        )
        .expect("배치");
        doc.insert_text_native(0, 0, before, &"뒤".repeat(typed))
            .expect("뒤 글");
        let hwpx =
            DocumentCore::from_bytes(&doc.export_hwpx_native().expect("HWPX")).expect("HWPX");
        let hwp = DocumentCore::from_bytes(&doc.export_hwp_native().expect("HWP")).expect("HWP");
        for (doc, how) in [(&doc, "편집"), (&hwpx, "HWPX"), (&hwp, "HWP")] {
            let parse = |json: String| serde_json::from_str::<Value>(&json).expect("JSON");
            let text = parse(doc.get_page_text_layout_native(0).expect("글 배치"));
            let layout = parse(doc.get_page_control_layout_native(0).expect("개체 배치"));
            let picture = layout["controls"]
                .as_array()
                .expect("개체")
                .iter()
                .find(|control| control["type"] == "image")
                .expect("그림");
            let (left, top) = (hu(picture, "x"), hu(picture, "y") - anchor_line * PITCH);
            let mut rows = Vec::new();
            for run in text["runs"].as_array().expect("글") {
                let row = (hu(run, "x") - left, hu(run, "y") - top);
                if rows.last().is_none_or(|last: &(i32, i32)| last.1 != row.1) {
                    rows.push(row);
                }
            }
            let same = rows.len() == want.len()
                && rows.iter().zip(&want).all(|(row, (x, line))| {
                    (row.0 - x).abs() <= 25 && (row.1 - line * PITCH).abs() <= 25
                });
            if !same {
                failures.push(format!(
                    "{wrap} {before}+{typed} {how}: {rows:?}, 한컴 줄 {want:?}"
                ));
            }
        }
        // 그림 옆 글을 모두 지울 수 있다.
        doc.delete_text_native(0, 0, 0, before + typed)
            .expect("모두 지우기");
    }
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// 문단 `para` 의 글 앞에 떠 있는 그림을 `at` 글자 자리에 둔다. 돌려주는 값은 개체 번호다.
fn put_picture(doc: &mut DocumentCore, para: usize, at: usize, props: &str) -> usize {
    const PNG: &[u8] = include_bytes!("../fixtures/float_anchor_line/dot.png");
    let inserted: Value = serde_json::from_str(
        &doc.insert_picture_native(
            0,
            para,
            at,
            &[],
            PNG,
            6000,
            4800,
            1,
            1,
            "png",
            "그림",
            None,
            None,
        )
        .expect("그림 넣기"),
    )
    .expect("JSON");
    let control = inserted["controlIdx"].as_u64().expect("개체 번호") as usize;
    doc.set_picture_properties_native(0, para, control, props)
        .expect("배치");
    control
}

/// 문단마다 (글, 그림의 가로 오프셋들).
fn paragraphs_with_pictures(doc: &DocumentCore) -> Vec<(String, Vec<u32>)> {
    use rhwp::model::control::Control;
    doc.document().sections[0]
        .paragraphs
        .iter()
        .map(|para| {
            let offsets = para
                .controls
                .iter()
                .filter_map(|control| match control {
                    Control::Picture(picture) => Some(picture.common.horizontal_offset),
                    _ => None,
                })
                .collect();
            (para.text.clone(), offsets)
        })
        .collect()
}

#[test]
fn enter_at_a_floating_picture_keeps_it_in_the_first_paragraph() {
    // 한/글 12.30 실측(verify-A/hc/out/vc/EA.hwpx·EB.hwpx): 그림은 앞 문단에 남고 오프셋도 그대로다.
    for tracked in [false, true] {
        let mut doc = DocumentCore::new_empty();
        doc.create_blank_document_native().expect("새 문서");
        doc.insert_text_native(0, 0, 0, "앞글뒷글").expect("글");
        put_picture(
            &mut doc,
            0,
            2,
            r#"{"treatAsChar":false,"textWrap":"Square","vertRelTo":"Para","horzRelTo":"Para","vertOffset":0,"horzOffset":20000}"#,
        );
        doc.split_paragraph_native(0, 0, 2, None).expect("Enter");
        if tracked {
            doc.record_paragraph_boundary(0, 0, &[], 2, None, "검토자", "2026-12-05T00:00:00Z")
                .expect("변경 기록");
        }
        let want = vec![
            ("앞글".to_string(), vec![20000]),
            ("뒷글".to_string(), vec![]),
        ];
        assert_eq!(paragraphs_with_pictures(&doc), want, "변경 기록 {tracked}");
        for bytes in [
            doc.export_hwp_native().expect("HWP"),
            doc.export_hwpx_native().expect("HWPX"),
        ] {
            let reopened = DocumentCore::from_bytes(&bytes).expect("다시 열기");
            assert_eq!(
                paragraphs_with_pictures(&reopened),
                want,
                "변경 기록 {tracked} 다시 열기"
            );
        }
    }
}

#[test]
fn a_body_paragraph_with_topbottom_and_another_object_opens_as_it_edits() {
    // 저장본(HWP, 저장 줄 없는 HWPX)을 연 배치와 글자 하나를 넣었다 지운 배치가 같아야 한다. 자리차지 그림만
    // 있을 때 낸 밴드 줄이 둘째 개체를 넣은 뒤에도 남으면 저장본이 밀린 줄로 열린다.
    let mut doc = DocumentCore::new_empty();
    doc.create_blank_document_native().expect("새 문서");
    doc.insert_text_native(0, 0, 0, &"가나다라마바사아자차".repeat(12))
        .expect("글");
    put_picture(
        &mut doc,
        0,
        70,
        r#"{"treatAsChar":false,"textWrap":"TopAndBottom","vertRelTo":"Para","horzRelTo":"Column","vertOffset":0,"horzOffset":0}"#,
    );
    put_picture(
        &mut doc,
        0,
        100,
        r#"{"treatAsChar":false,"textWrap":"Square","vertRelTo":"Para","horzRelTo":"Column","vertOffset":0,"horzOffset":30000}"#,
    );
    let layout = |doc: &DocumentCore| {
        let parse = |json: String| serde_json::from_str::<Value>(&json).expect("JSON");
        let text = parse(doc.get_page_text_layout_native(0).expect("글 배치"));
        let controls = parse(doc.get_page_control_layout_native(0).expect("개체 배치"));
        let rows: Vec<(i32, i32)> = text["runs"]
            .as_array()
            .expect("글")
            .iter()
            .map(|run| (hu(run, "x"), hu(run, "y")))
            .collect();
        let pictures: Vec<(i32, i32)> = controls["controls"]
            .as_array()
            .expect("개체")
            .iter()
            .filter(|control| control["type"] == "image")
            .map(|control| (hu(control, "x"), hu(control, "y")))
            .collect();
        (rows, pictures)
    };
    for (how, bytes) in [
        ("HWP", doc.export_hwp_native().expect("HWP")),
        (
            "저장 줄 없는 HWPX",
            without_stored_lines(&doc.export_hwpx_native().expect("HWPX")),
        ),
    ] {
        let mut opened = DocumentCore::from_bytes(&bytes).expect("열기");
        let before = layout(&opened);
        opened.insert_text_native(0, 0, 0, "A").expect("넣기");
        opened.delete_text_native(0, 0, 0, 1).expect("지우기");
        assert_eq!(layout(&opened), before, "{how}");
    }
}

/// 한/글 12.30은 칸·글상자 안 떠 있는 개체를 고른 채 붙인 글을 그 앵커 앞에 둔다(실측: 칸 그림 `그림칸붙인글<pic>`,
/// 칸 사각형 `도형칸붙인글<rect>`, 글상자 사각형 `상자붙인글<rect>`). 캐럿 자리에 친 글은 앵커 뒤로 간다.
#[test]
fn pasting_with_a_floating_picture_selected_in_a_cell_puts_the_text_before_its_anchor() {
    use rhwp::model::control::Control;
    let anchor = |doc: &DocumentCore| {
        let paragraphs = &doc.document().sections[0].paragraphs;
        paragraphs
            .iter()
            .enumerate()
            .find_map(|(index, para)| {
                let Some((control, Control::Table(table))) = para
                    .controls
                    .iter()
                    .enumerate()
                    .find(|(_, c)| matches!(c, Control::Table(_)))
                else {
                    return None;
                };
                let cell = &table.cells[0].paragraphs[0];
                let at = cell
                    .controls
                    .iter()
                    .position(|c| matches!(c, Control::Picture(_)))?;
                Some((
                    index,
                    control,
                    cell.text.clone(),
                    cell.control_text_positions()[at],
                ))
            })
            .expect("칸 그림")
    };
    // 머리말·꼬리말 표 칸은 글 붙이기를 글 넣기로 한다. 두 길 모두 고른 동안만 앵커 앞이다.
    for (selected, html) in [(true, true), (false, true), (true, false), (false, false)] {
        let mut doc = DocumentCore::from_bytes(FIXTURES[1]).expect("견본");
        let (para, control, text, at) = anchor(&doc);
        doc.set_paste_before_object(selected);
        if html {
            doc.paste_html_in_cell_by_path_native(0, para, &[(control, 0, 0)], at, "<p>붙인글</p>")
                .expect("붙이기");
        } else {
            doc.insert_text_in_cell_by_path(0, para, &[(control, 0, 0)], at, "붙인글")
                .expect("글 넣기");
        }
        doc.set_paste_before_object(false);
        let (_, _, pasted, moved) = anchor(&doc);
        let want: String = text
            .chars()
            .take(at)
            .chain("붙인글".chars())
            .chain(text.chars().skip(at))
            .collect();
        assert_eq!(pasted, want, "고름 {selected} HTML {html}");
        assert_eq!(
            moved,
            if selected { at + 3 } else { at },
            "고름 {selected} HTML {html}"
        );
    }
}
