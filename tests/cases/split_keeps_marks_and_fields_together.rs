//! 캐럿에서 문단을 나누는 명령은 캐럿 뒤의 보통 책갈피를 그 글과 함께 보내고, 뒤에 있는 필드가 덮은 글을 지킨다.
//! 앞 문단에 남는 컨트롤의 자리가 뒤 문단에 남으면 HWPX로 저장할 때 필드가 빈다.
#![cfg(not(target_arch = "wasm32"))]

use rhwp::document_core::hyperlink::HyperlinkTarget;
use rhwp::document_core::queries::{BookmarkHeaderFooter, BookmarkPlace};
use rhwp::document_core::DocumentCore;
use rhwp::model::control::Control;
use rhwp::model::paragraph::Paragraph;

/// 글에 책갈피(`|`)와 필드 시작·끝(`[`·`]`)을 넣은 모양. 빈 문단과 표도 적는다.
fn shape(paragraphs: &[Paragraph], out: &mut Vec<String>) {
    for para in paragraphs {
        let mut line = String::new();
        let positions = para.control_text_positions();
        let chars: Vec<char> = para.text.chars().collect();
        for at in 0..=chars.len() {
            for range in &para.field_ranges {
                if range.end_char_idx == at && range.start_char_idx < at {
                    line.push(']');
                }
            }
            for (control, &position) in para.controls.iter().zip(&positions) {
                if position != at {
                    continue;
                }
                match control {
                    Control::Bookmark(_) => line.push('|'),
                    Control::Header(_) => line.push('머'),
                    Control::Field(_) => line.push('['),
                    Control::Table(_) => line.push('표'),
                    _ => {}
                }
            }
            line.extend(chars.get(at));
        }
        out.push(line);
        for control in &para.controls {
            if let Control::Table(table) = control {
                for cell in &table.cells {
                    shape(&cell.paragraphs, out);
                }
            }
        }
    }
}

fn shown(core: &DocumentCore) -> Vec<String> {
    let mut out = Vec::new();
    shape(&core.document().sections[0].paragraphs, &mut out);
    out
}

/// `가나다라[마바]사아`의 `mark` 자리에 책갈피가 있는 문서. `cell`이면 표 칸 안이다.
fn document(
    field: &str,
    mark: usize,
    cell: bool,
) -> (DocumentCore, usize, Vec<(usize, usize, usize)>) {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.insert_text_native(0, 0, 0, "앞").unwrap();
    core.split_paragraph_native(0, 0, 1, None).unwrap();
    let (mut para, mut path) = (1, Vec::new());
    if cell {
        core.create_table_ex_native(0, 1, 0, 1, 1, false, None, None)
            .unwrap();
        let paragraphs = &core.document().sections[0].paragraphs;
        let is_table = |control: &Control| matches!(control, Control::Table(_));
        para = (paragraphs.iter())
            .position(|p| p.controls.iter().any(is_table))
            .unwrap();
        let control = paragraphs[para].controls.iter().position(is_table).unwrap();
        path = vec![(control, 0, 0)];
        core.insert_text_in_cell_by_path(0, para, &path, 0, "가나다라마바사아")
            .unwrap();
    } else {
        core.insert_text_native(0, 1, 0, "가나다라마바사아")
            .unwrap();
    }
    let place = BookmarkPlace {
        section: 0,
        para,
        cell_path: path.clone(),
        header_footer: None,
    };
    match field {
        "링크" => {
            let target = HyperlinkTarget {
                section: 0,
                para,
                cell_path: path.clone(),
            };
            core.insert_hyperlink_native(&target, 4, 6, "https://example.com")
                .unwrap();
        }
        "메모" if cell => {
            core.insert_memo_by_path(0, para, &path, 4, 6, "나", "메모")
                .unwrap();
        }
        "메모" => {
            core.insert_memo_at(0, para, 4, 6, "나", "메모").unwrap();
        }
        _ => {
            core.add_block_bookmark_native(&place, 4, if cell { 0 } else { para }, 6, "블록")
                .unwrap();
        }
    }
    core.add_bookmark_at_native(&place, mark, "점").unwrap();
    (core, para, path)
}

fn check(core: &DocumentCore, want: &[&str], case: &str, wrong: &mut Vec<String>) {
    let mut states = vec![("화면", shown(core))];
    for (name, bytes) in [
        ("HWP", core.export_hwp_native().unwrap()),
        ("HWPX", core.export_hwpx_native().unwrap()),
    ] {
        states.push((name, shown(&DocumentCore::from_bytes(&bytes).unwrap())));
    }
    for (name, state) in states {
        // 빈 줄은 명령마다 다르므로 글이나 표지가 있는 줄만 견준다.
        let state: Vec<_> = state.into_iter().filter(|line| !line.is_empty()).collect();
        if state != want {
            wrong.push(format!("{case} {name}: {state:?} != {want:?}"));
        }
    }
}

const TWO: &str = "<p>XX</p><p>YY</p>";
const TABLE: &str = "<table><tr><td>칸</td></tr></table>";

#[test]
fn text_after_the_caret_takes_its_marks_and_fields_along() {
    let mut wrong = Vec::new();
    // `가` 뒤에서 나눈다. 책갈피가 캐럿 앞·캐럿 자리·필드 앞뒤에 있을 때.
    for (mark, left, right) in [
        (0, "|가", "나다라[마바]사아"),
        (1, "가|", "나다라[마바]사아"),
        (3, "가", "나다|라[마바]사아"),
        (7, "가", "나다라[마바]사|아"),
    ] {
        for field in ["링크", "메모", "블록 책갈피"] {
            for command in ["쪽", "단", "문단 붙이기", "표 붙이기"] {
                let (mut core, para, _) = document(field, mark, false);
                let joined = (format!("{left}XX"), format!("YY{right}"));
                let want: Vec<&str> = match command {
                    "쪽" => {
                        core.insert_page_break_native(0, para, 1).unwrap();
                        vec!["앞", left, right]
                    }
                    "단" => {
                        core.insert_column_break_native(0, para, 1).unwrap();
                        vec!["앞", left, right]
                    }
                    "문단 붙이기" => {
                        core.paste_html_native(0, para, 1, TWO).unwrap();
                        vec!["앞", &joined.0, &joined.1]
                    }
                    _ => {
                        core.paste_html_native(0, para, 1, TABLE).unwrap();
                        vec!["앞", left, "표", "칸", right]
                    }
                };
                check(
                    &core,
                    &want,
                    &format!("{command} {field} {mark}"),
                    &mut wrong,
                );
            }
            let (mut core, para, path) = document(field, mark, true);
            core.paste_html_in_cell_by_path_native(0, para, &path, 1, TWO)
                .unwrap();
            let joined = (format!("{left}XX"), format!("YY{right}"));
            check(
                &core,
                &["앞", "표", &joined.0, &joined.1],
                &format!("칸 문단 붙이기 {field} {mark}"),
                &mut wrong,
            );
            // 합치기를 되돌리는 나누기.
            let (mut core, para, _) = document(field, mark, false);
            let meta = core.document().sections[0].paragraphs[para].capture_meta();
            core.split_paragraph_native(0, para, 1, Some(meta)).unwrap();
            check(
                &core,
                &["앞", left, right],
                &format!("합치기 되돌리기 {field} {mark}"),
                &mut wrong,
            );
        }
    }
    assert!(wrong.is_empty(), "{}개\n{}", wrong.len(), wrong.join("\n"));
}

/// 가린 이름과 채운 누름틀도 책갈피 뒤에서 온전하다. 다시 연 문서에서 이름을 되살릴 수 있다.
#[test]
fn a_masked_name_can_be_restored_after_the_split() {
    for command in ["쪽", "문단 붙이기", "표 붙이기"] {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가나다라마바사아")
            .unwrap();
        let range = serde_json::json!({"section": 0, "para": 0, "offset": 4, "length": 2});
        core.protect_private_info_native(&[serde_json::from_value(range).unwrap()], "12345", '*')
            .unwrap();
        core.insert_click_here_field_at(0, 0, 7, "안내", "", "틀", true)
            .unwrap();
        core.set_field_value_by_name("틀", "값").unwrap();
        core.add_bookmark_native(0, 0, 3, "점").unwrap();
        let (left, right) = match command {
            "쪽" => {
                core.insert_page_break_native(0, 0, 1).unwrap();
                ("가", "나다|라[**]사[값]아")
            }
            "문단 붙이기" => {
                core.paste_html_native(0, 0, 1, TWO).unwrap();
                ("가XX", "YY나다|라[**]사[값]아")
            }
            _ => {
                core.paste_html_native(0, 0, 1, TABLE).unwrap();
                ("가", "나다|라[**]사[값]아")
            }
        };
        for bytes in [
            core.export_hwp_native().unwrap(),
            core.export_hwpx_native().unwrap(),
        ] {
            let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
            let lines = shown(&reopened);
            assert_eq!(lines.first().map(String::as_str), Some(left), "{command}");
            assert_eq!(lines.last().map(String::as_str), Some(right), "{command}");
            assert_eq!(reopened.unprotect_private_info_native("12345").unwrap(), 1);
            let last = shown(&reopened).pop().unwrap();
            assert!(last.ends_with("나다|라마바사[값]아"), "{command}: {last}");
        }
    }
}

/// 머리말의 가린 이름 앞에 두 줄을 붙여도 뒤 책갈피가 이름과 함께 가서 이름을 되살릴 수 있다.
#[test]
fn a_masked_name_in_a_header_can_be_restored_after_pasting_lines_before_it() {
    let mut core = DocumentCore::new_empty();
    core.create_blank_document_native().unwrap();
    core.create_header_footer_native(0, true, 0).unwrap();
    core.insert_text_in_header_footer_native(0, true, 0, 0, 0, "가나다라마바사")
        .unwrap();
    let texts = |core: &DocumentCore| -> Vec<String> {
        (core.private_info_paragraphs_native().into_iter())
            .filter(|p| !p.path.is_empty())
            .map(|p| p.text)
            .collect()
    };
    let paragraphs = core.private_info_paragraphs_native();
    let header = paragraphs.iter().find(|p| !p.path.is_empty()).unwrap();
    let range = serde_json::json!({
        "section": 0, "para": header.para, "path": header.path, "offset": 2, "length": 3
    });
    core.protect_private_info_native(&[serde_json::from_value(range).unwrap()], "12345", '*')
        .unwrap();
    let place = BookmarkPlace {
        section: 0,
        para: 0,
        cell_path: Vec::new(),
        header_footer: Some(BookmarkHeaderFooter {
            is_header: true,
            apply_to: 0,
        }),
    };
    core.add_bookmark_at_native(&place, 6, "점").unwrap();
    core.replace_range_in_header_footer_native(0, true, 0, 0, 1, 0, 1, "XX\nYY")
        .unwrap();
    for bytes in [
        core.export_hwp_native().unwrap(),
        core.export_hwpx_native().unwrap(),
    ] {
        let mut reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(reopened.unprotect_private_info_native("12345").unwrap(), 1);
        assert_eq!(texts(&reopened), ["가XX", "YY나다라마바사"]);
    }
}

/// 구역 첫 문단의 머리말은 나누는 자리 뒤에 있어도 앞 문단에 남는다. 그 자리만 뒤 문단에 남으면 안 된다.
#[test]
fn a_header_left_behind_takes_its_slot_along() {
    let mut wrong = Vec::new();
    for command in ["엔터", "쪽", "단", "문단 붙이기"] {
        let mut core = DocumentCore::new_empty();
        core.create_blank_document_native().unwrap();
        core.insert_text_native(0, 0, 0, "가나다").unwrap();
        core.create_header_footer_native(0, true, 0).unwrap();
        // 문단을 나눠 이어 쓴 다음 합치면 머리말이 글 가운데 놓인다.
        core.split_paragraph_native(0, 0, 3, None).unwrap();
        core.insert_text_native(0, 1, 0, "라마바사아").unwrap();
        core.merge_paragraph_native(0, 1).unwrap();
        core.insert_hyperlink_native(&HyperlinkTarget::body(0, 0), 4, 6, "https://example.com")
            .unwrap();
        assert_eq!(shown(&core), ["가나다머라[마바]사아"]);
        let (left, right) = ("가머", "나다라[마바]사아");
        let want: Vec<&str> = match command {
            "엔터" => {
                core.split_paragraph_native(0, 0, 1, None).unwrap();
                vec![left, right]
            }
            "쪽" => {
                core.insert_page_break_native(0, 0, 1).unwrap();
                vec![left, right]
            }
            "단" => {
                core.insert_column_break_native(0, 0, 1).unwrap();
                vec![left, right]
            }
            _ => {
                core.paste_html_native(0, 0, 1, TWO).unwrap();
                vec!["가머XX", "YY나다라[마바]사아"]
            }
        };
        check(&core, &want, &format!("머리말 {command}"), &mut wrong);
    }
    assert!(wrong.is_empty(), "{}개\n{}", wrong.len(), wrong.join("\n"));
}

/// 주인 없는 8유닛이 남은 문단을 받아도 HWPX 저장은 필드를 비우지 않는다.
#[test]
fn a_stray_slot_does_not_empty_a_field_in_hwpx() {
    for field in ["링크", "메모", "블록 책갈피"] {
        let (core, para, _) = document(field, 2, false);
        let mut document = core.document().clone();
        let broken = &mut document.sections[0].paragraphs[para];
        for offset in &mut broken.char_offsets[3..] {
            *offset += 8;
        }
        for range in &mut broken.field_ranges {
            range.end_pos += 8;
        }
        broken.char_count += 8;
        let bytes = rhwp::serializer::hwpx::serialize_hwpx(&document).unwrap();
        let reopened = DocumentCore::from_bytes(&bytes).unwrap();
        assert_eq!(shown(&reopened), ["앞", "가나|다라[마바]사아"], "{field}");
    }
}
